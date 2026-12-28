//! 事务 / 撤销 / 重做 / 空间索引的属性测试。
//!
//! 核心性质：任意编辑序列都可以逐步撤销与重做并精确还原状态，
//! 且任意时刻派生空间索引与实体集合完全一致。

use cad_core::{
    Aabb, Arc, ChangeSource, Circle, Color, Document, EntityId, Geometry, Point2, Polyline,
    Segment, Transform2, pt, vec2,
};
use proptest::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::TAU;
use uuid::Uuid;

// ---------- 生成策略 ----------

fn coord() -> impl Strategy<Value = f64> {
    -1.0e4f64..1.0e4
}

fn point() -> impl Strategy<Value = Point2> {
    (coord(), coord()).prop_map(|(x, y)| pt(x, y))
}

fn geometry() -> impl Strategy<Value = Geometry> {
    prop_oneof![
        3 => (point(), point()).prop_map(|(a, b)| Geometry::Line(Segment::new(a, b))),
        1 => (point(), 0.5f64..500.0).prop_map(|(c, r)| Geometry::Circle(Circle::new(c, r).unwrap())),
        1 => (point(), 0.5f64..500.0, -TAU..TAU, prop_oneof![0.01f64..TAU, -TAU..-0.01f64])
            .prop_map(|(c, r, start, sweep)| Geometry::Arc(Arc::new(c, r, start, sweep).unwrap())),
        2 => (prop::collection::vec(point(), 2..6), any::<bool>())
            .prop_map(|(points, closed)| Geometry::Polyline(Polyline::new(points, closed))),
    ]
}

#[derive(Debug, Clone)]
enum EditOp {
    Add(Geometry),
    Remove(usize),
    Update(usize, Geometry),
}

fn edit_op() -> impl Strategy<Value = EditOp> {
    prop_oneof![
        4 => geometry().prop_map(EditOp::Add),
        2 => (0usize..100).prop_map(EditOp::Remove),
        3 => (0usize..100, geometry()).prop_map(|(i, g)| EditOp::Update(i, g)),
    ]
}

#[derive(Debug, Clone)]
enum MixedOp {
    Add(Geometry),
    Remove(usize),
    Update(usize, Geometry),
    Translate(usize, f64, f64),
    Undo,
    Redo,
}

fn mixed_op() -> impl Strategy<Value = MixedOp> {
    prop_oneof![
        3 => geometry().prop_map(MixedOp::Add),
        2 => (0usize..100).prop_map(MixedOp::Remove),
        2 => (0usize..100, geometry()).prop_map(|(i, g)| MixedOp::Update(i, g)),
        2 => (0usize..100, -500.0f64..500.0, -500.0f64..500.0)
            .prop_map(|(i, dx, dy)| MixedOp::Translate(i, dx, dy)),
        3 => Just(MixedOp::Undo),
        2 => Just(MixedOp::Redo),
    ]
}

// ---------- 状态快照与索引一致性校验 ----------

#[derive(Debug, Clone, PartialEq)]
struct DocState {
    entities: Vec<(Uuid, Uuid, Geometry)>,
    layers: Vec<(Uuid, String, Color, bool, bool)>,
    default_layer: Uuid,
}

fn state_of(doc: &Document) -> DocState {
    let mut entities: Vec<(Uuid, Uuid, Geometry)> = doc
        .entities()
        .map(|(_, e)| {
            let layer_uuid = doc.layer(e.layer()).unwrap().persistent_id();
            (e.persistent_id(), layer_uuid, e.geometry().clone())
        })
        .collect();
    entities.sort_by_key(|(uuid, _, _)| *uuid);

    let mut layers: Vec<(Uuid, String, Color, bool, bool)> = doc
        .layers()
        .map(|(_, l)| {
            (
                l.persistent_id(),
                l.name().to_string(),
                l.color(),
                l.is_visible(),
                l.is_locked(),
            )
        })
        .collect();
    layers.sort_by_key(|(uuid, ..)| *uuid);

    DocState {
        entities,
        layers,
        default_layer: doc.layer(doc.default_layer()).unwrap().persistent_id(),
    }
}

fn bbox_distance(bb: Aabb, p: Point2) -> f64 {
    let dx = if p.x < bb.min.x {
        bb.min.x - p.x
    } else if p.x > bb.max.x {
        p.x - bb.max.x
    } else {
        0.0
    };
    let dy = if p.y < bb.min.y {
        bb.min.y - p.y
    } else if p.y > bb.max.y {
        p.y - bb.max.y
    } else {
        0.0
    };
    dx.hypot(dy)
}

/// 空间索引与文档实体集合的全量一致性（与暴力扫描逐一比对）。
fn assert_index_consistent(doc: &Document) {
    let index = doc.spatial_index();
    assert_eq!(index.revision(), doc.revision());
    assert_eq!(index.len(), doc.entity_count());
    assert_eq!(index.is_empty(), doc.entity_count() == 0);

    let alive: Vec<(EntityId, Aabb)> = doc
        .entities()
        .map(|(id, e)| (id, e.bounding_box().unwrap()))
        .collect();

    let mut rects: Vec<Aabb> = Vec::new();
    for (_, bb) in &alive {
        rects.push(*bb);
        rects.push(bb.expanded(1.0));
    }
    if let Some((_, first)) = alive.first() {
        let mut union = *first;
        for (_, bb) in &alive[1..] {
            union = union.union(bb);
        }
        rects.push(union);
        rects.push(union.expanded(5.0));
        rects.push(union.expanded(-0.01));
    }
    rects.push(Aabb::new(pt(-1.0e9, -1.0e9), pt(1.0e9, 1.0e9)).unwrap());
    rects.push(Aabb::new(pt(0.0, 0.0), pt(10.0, 10.0)).unwrap());

    for rect in &rects {
        let mut expected: Vec<EntityId> = alive
            .iter()
            .filter(|(_, bb)| bb.intersects(rect))
            .map(|(id, _)| *id)
            .collect();
        expected.sort_unstable();
        assert_eq!(index.query_rect(rect), expected);
    }

    for (id, bb) in &alive {
        assert!(index.query_point(bb.center()).contains(id));
        assert!(index.query_point(bb.min).contains(id));
        assert!(index.query_point(bb.max).contains(id));
    }

    let probe = pt(3.0, -7.0);
    match index.nearest(probe) {
        Some((id, dist)) => {
            let brute = alive
                .iter()
                .map(|(_, bb)| bbox_distance(*bb, probe))
                .fold(f64::INFINITY, f64::min);
            assert!((dist - brute).abs() <= 1e-9 * (1.0 + brute));
            let chosen = alive.iter().find(|(eid, _)| *eid == id).unwrap().1;
            assert!((bbox_distance(chosen, probe) - brute).abs() <= 1e-9 * (1.0 + brute));
        }
        None => assert!(alive.is_empty()),
    }
}

fn resolve(seen: &[Uuid], idx: usize, alive: &BTreeMap<Uuid, (Uuid, Geometry)>) -> Option<Uuid> {
    if seen.is_empty() {
        return None;
    }
    let uuid = seen[idx % seen.len()];
    alive.contains_key(&uuid).then_some(uuid)
}

// ---------- 性质 1：任意编辑序列可完整撤销 / 重做 ----------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn edits_can_be_fully_undone_and_redone(ops in prop::collection::vec(edit_op(), 1..14)) {
        let mut doc = Document::new();
        let default = doc.default_layer();

        let mut seen: Vec<Uuid> = Vec::new();
        let mut handles: HashMap<Uuid, EntityId> = HashMap::new();
        let mut alive: BTreeMap<Uuid, (Uuid, Geometry)> = BTreeMap::new();
        let default_uuid = doc.layer(default).unwrap().persistent_id();

        let mut history: Vec<DocState> = vec![state_of(&doc)];
        assert_index_consistent(&doc);

        for op in &ops {
            let rev_before = doc.revision();
            match op {
                EditOp::Add(geom) => {
                    let id = doc.transact(|tx| tx.add_entity(geom.clone(), default)).unwrap();
                    let uuid = doc.entity(id).unwrap().persistent_id();
                    seen.push(uuid);
                    handles.insert(uuid, id);
                    alive.insert(uuid, (default_uuid, geom.clone()));
                }
                EditOp::Remove(i) => {
                    if let Some(uuid) = resolve(&seen, *i, &alive) {
                        doc.transact(|tx| tx.remove_entity(handles[&uuid])).unwrap();
                        alive.remove(&uuid);
                    }
                }
                EditOp::Update(i, geom) => {
                    if let Some(uuid) = resolve(&seen, *i, &alive) {
                        doc.transact(|tx| tx.update_geometry(handles[&uuid], geom.clone())).unwrap();
                        alive.insert(uuid, (default_uuid, geom.clone()));
                    }
                }
            }
            if doc.revision() != rev_before {
                let snapshot = state_of(&doc);
                // 快照与独立维护的实体表一致
                let model: Vec<(Uuid, Uuid, Geometry)> =
                    alive.iter().map(|(u, (l, g))| (*u, *l, g.clone())).collect();
                prop_assert_eq!(&snapshot.entities, &model);
                history.push(snapshot);
            }
            assert_index_consistent(&doc);
            for (uuid, (_, _)) in &alive {
                prop_assert_eq!(doc.entity_by_uuid(*uuid), Some(handles[uuid]));
                prop_assert_eq!(doc.entity(handles[uuid]).unwrap().persistent_id(), *uuid);
            }
            doc.take_changes();
        }

        let versions = history.len() - 1;
        // 全部撤销：每一步都精确还原中间状态
        for expected in history[..versions].iter().rev() {
            let cs = doc.undo().unwrap();
            prop_assert_eq!(cs.source, ChangeSource::Undo);
            prop_assert!(!cs.is_empty());
            prop_assert_eq!(&state_of(&doc), expected);
            assert_index_consistent(&doc);
        }
        prop_assert!(doc.undo().is_none());
        prop_assert!(!doc.can_undo());
        prop_assert_eq!(doc.entity_count(), 0);
        prop_assert!(doc.spatial_index().is_empty());
        prop_assert_eq!(&state_of(&doc), &history[0]);

        // 全部重做：每一步精确还原
        for expected in &history[1..] {
            let cs = doc.redo().unwrap();
            prop_assert_eq!(cs.source, ChangeSource::Redo);
            prop_assert!(!cs.is_empty());
            prop_assert_eq!(&state_of(&doc), expected);
            assert_index_consistent(&doc);
        }
        prop_assert!(doc.redo().is_none());
        prop_assert_eq!(&state_of(&doc), &history[versions]);

        // 再做一轮完整撤销
        for expected in history[..versions].iter().rev() {
            doc.undo().unwrap();
            prop_assert_eq!(&state_of(&doc), expected);
            assert_index_consistent(&doc);
        }
    }
}

// ---------- 性质 2：混合 编辑 / 撤销 / 重做 与参考模型一致 ----------

#[derive(Default)]
struct Model {
    entities: BTreeMap<Uuid, (Uuid, Geometry)>,
    past: Vec<BTreeMap<Uuid, (Uuid, Geometry)>>,
    future: Vec<BTreeMap<Uuid, (Uuid, Geometry)>>,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn mixed_edits_undo_redo_match_reference_model(ops in prop::collection::vec(mixed_op(), 1..24)) {
        let mut doc = Document::new();
        let default = doc.default_layer();
        let default_uuid = doc.layer(default).unwrap().persistent_id();
        let mut model = Model::default();
        let mut seen: Vec<Uuid> = Vec::new();
        let mut handles: HashMap<Uuid, EntityId> = HashMap::new();

        for op in &ops {
            match op {
                MixedOp::Add(geom) => {
                    let id = doc.transact(|tx| tx.add_entity(geom.clone(), default)).unwrap();
                    let uuid = doc.entity(id).unwrap().persistent_id();
                    seen.push(uuid);
                    handles.insert(uuid, id);
                    model.past.push(model.entities.clone());
                    model.future.clear();
                    model.entities.insert(uuid, (default_uuid, geom.clone()));
                }
                MixedOp::Remove(i) => {
                    if let Some(uuid) = resolve(&seen, *i, &model.entities) {
                        doc.transact(|tx| tx.remove_entity(handles[&uuid])).unwrap();
                        model.past.push(model.entities.clone());
                        model.future.clear();
                        model.entities.remove(&uuid);
                    }
                }
                MixedOp::Update(i, geom) => {
                    if let Some(uuid) = resolve(&seen, *i, &model.entities) {
                        doc.transact(|tx| tx.update_geometry(handles[&uuid], geom.clone())).unwrap();
                        if model.entities[&uuid].1 != *geom {
                            model.past.push(model.entities.clone());
                            model.future.clear();
                            model.entities.insert(uuid, (default_uuid, geom.clone()));
                        }
                    }
                }
                MixedOp::Translate(i, dx, dy) => {
                    if let Some(uuid) = resolve(&seen, *i, &model.entities) {
                        let offset = vec2(*dx, *dy);
                        let transform = Transform2::translation(offset);
                        let old = model.entities[&uuid].1.clone();
                        let new = old.try_transformed(&transform).unwrap();
                        doc.transact(|tx| tx.translate_entity(handles[&uuid], offset)).unwrap();
                        if new != old {
                            model.past.push(model.entities.clone());
                            model.future.clear();
                            model.entities.insert(uuid, (default_uuid, new));
                        }
                    }
                }
                MixedOp::Undo => match model.past.pop() {
                    Some(prev) => {
                        model.future.push(model.entities.clone());
                        model.entities = prev;
                        let cs = doc.undo().unwrap();
                        prop_assert_eq!(cs.source, ChangeSource::Undo);
                    }
                    None => prop_assert!(doc.undo().is_none()),
                },
                MixedOp::Redo => match model.future.pop() {
                    Some(next) => {
                        model.past.push(model.entities.clone());
                        model.entities = next;
                        let cs = doc.redo().unwrap();
                        prop_assert_eq!(cs.source, ChangeSource::Redo);
                    }
                    None => prop_assert!(doc.redo().is_none()),
                },
            }

            // 文档实体（含持久化 ID、所属图层、几何）与模型完全一致
            let doc_entities: BTreeMap<Uuid, (Uuid, Geometry)> = doc
                .entities()
                .map(|(_, e)| {
                    (
                        e.persistent_id(),
                        (doc.layer(e.layer()).unwrap().persistent_id(), e.geometry().clone()),
                    )
                })
                .collect();
            prop_assert_eq!(&doc_entities, &model.entities);
            // 撤销 / 重做栈深度一致
            prop_assert_eq!(doc.undo_depth(), model.past.len());
            prop_assert_eq!(doc.redo_depth(), model.future.len());
            // 运行时句柄在整个生命周期（含删除后的 undo / redo）保持稳定
            for uuid in model.entities.keys() {
                prop_assert_eq!(doc.entity_by_uuid(*uuid), Some(handles[uuid]));
            }
            assert_index_consistent(&doc);
        }
    }
}
