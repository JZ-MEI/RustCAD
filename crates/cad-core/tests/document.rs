//! 文档模型、事务、撤销/重做、图层与空间索引的确定性测试。

use cad_core::{
    Aabb, ChangeSet, ChangeSource, Circle, Color, Document, DocumentError, EntityChange, EntityId,
    Geometry, LayerChange, LayerId, Polyline, Revision, Segment, Transform2, pt, vec2,
};

fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn circle(cx: f64, cy: f64, r: f64) -> Geometry {
    Geometry::Circle(Circle::new(pt(cx, cy), r).unwrap())
}

fn rect(x1: f64, y1: f64, x2: f64, y2: f64) -> Aabb {
    Aabb::new(pt(x1, y1), pt(x2, y2)).unwrap()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn new_document_defaults() {
    let mut doc = Document::new();
    assert_eq!(doc.revision(), Revision::INITIAL);
    assert_eq!(doc.entity_count(), 0);
    assert_eq!(doc.layer_count(), 1);
    assert!(!doc.can_undo());
    assert!(!doc.can_redo());

    let default = doc.default_layer();
    let layer = doc.layer(default).unwrap();
    assert_eq!(layer.name(), "0");
    assert_eq!(layer.color(), Color::WHITE);
    assert!(layer.is_visible());
    assert!(!layer.is_locked());
    assert_eq!(layer.persistent_id().get_version_num(), 7);
    assert_eq!(doc.layer_by_name("0"), Some(default));
    assert_eq!(doc.layer_by_uuid(layer.persistent_id()), Some(default));

    assert!(doc.spatial_index().is_empty());
    assert_eq!(doc.spatial_index().revision(), Revision::INITIAL);
    assert!(doc.take_changes().is_empty());
}

#[test]
fn add_entity_updates_index_and_emits_notification() {
    let mut doc = Document::new();
    let layer = doc.default_layer();

    let id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 10.0, 0.0), layer))
        .unwrap();

    assert_eq!(doc.revision().value(), 1);
    assert_eq!(doc.entity_count(), 1);
    assert_eq!(doc.undo_depth(), 1);
    assert!(doc.can_undo());
    assert!(!doc.can_redo());

    let entity = doc.entity(id).unwrap();
    assert_eq!(entity.layer(), layer);
    assert_eq!(entity.persistent_id().get_version_num(), 7);
    assert_eq!(doc.entity_by_uuid(entity.persistent_id()), Some(id));

    let index = doc.spatial_index();
    assert_eq!(index.revision(), doc.revision());
    assert_eq!(index.len(), 1);
    assert_eq!(index.query_rect(&rect(-1.0, -1.0, 1.0, 1.0)), vec![id]);
    assert_eq!(index.query_point(pt(5.0, 0.0)), vec![id]);
    assert!(
        index
            .query_rect(&rect(100.0, 100.0, 200.0, 200.0))
            .is_empty()
    );

    let changes = doc.take_changes();
    assert_eq!(changes.len(), 1);
    let cs = &changes[0];
    assert_eq!(cs.revision.value(), 1);
    assert_eq!(cs.source, ChangeSource::Edit);
    assert_eq!(cs.entities, vec![EntityChange::Added(id)]);
    assert!(cs.layers.is_empty());
    assert!(!cs.is_empty());
    assert!(doc.take_changes().is_empty());
}

#[test]
fn failed_transaction_rolls_back_everything() {
    let mut doc = Document::new();
    let layer = doc.default_layer();

    let err = doc
        .transact(|tx| {
            tx.add_entity(line(0.0, 0.0, 1.0, 1.0), layer)?;
            tx.add_layer("Temp", Color::BLACK)?;
            tx.add_entity(line(0.0, 0.0, 2.0, 2.0), layer)?;
            Err::<(), _>(DocumentError::PolylineTooShort)
        })
        .unwrap_err();
    assert_eq!(err, DocumentError::PolylineTooShort);

    assert_eq!(doc.entity_count(), 0);
    assert_eq!(doc.layer_count(), 1);
    assert_eq!(doc.revision(), Revision::INITIAL);
    assert!(!doc.can_undo());
    assert!(doc.spatial_index().is_empty());
    assert!(doc.take_changes().is_empty());
    assert!(doc.layer_by_name("Temp").is_none());
}

#[test]
fn dropped_transaction_rolls_back() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    {
        let mut tx = doc.begin_transaction();
        tx.add_entity(line(0.0, 0.0, 1.0, 1.0), layer).unwrap();
        tx.add_layer("Walls", Color::rgb(255, 0, 0)).unwrap();
        // 未调用 commit 即丢弃
    }
    assert_eq!(doc.entity_count(), 0);
    assert_eq!(doc.layer_count(), 1);
    assert_eq!(doc.revision(), Revision::INITIAL);
    assert!(doc.take_changes().is_empty());
}

#[test]
fn explicit_commit_returns_change_set() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    let mut tx = doc.begin_transaction();
    let id = tx.add_entity(line(0.0, 0.0, 1.0, 1.0), layer).unwrap();
    let cs = tx.commit().unwrap();
    assert_eq!(cs.source, ChangeSource::Edit);
    assert_eq!(cs.entities, vec![EntityChange::Added(id)]);
    assert!(doc.entity(id).is_some());
    assert_eq!(doc.revision().value(), 1);

    // 空事务提交：不递增修订号、不出通知
    let tx = doc.begin_transaction();
    assert!(tx.commit().is_none());
    assert_eq!(doc.revision().value(), 1);
    assert_eq!(doc.take_changes().len(), 1);
}

#[test]
fn add_update_remove_undo_redo_cycle_keeps_handles_and_index_consistent() {
    let mut doc = Document::new();
    let layer = doc.default_layer();

    let id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 10.0, 0.0), layer))
        .unwrap();
    let uuid = doc.entity(id).unwrap().persistent_id();

    doc.transact(|tx| tx.update_geometry(id, line(0.0, 0.0, 20.0, 0.0)))
        .unwrap();
    assert_eq!(
        doc.entity(id).unwrap().geometry(),
        &line(0.0, 0.0, 20.0, 0.0)
    );
    assert_eq!(doc.spatial_index().query_point(pt(15.0, 0.0)), vec![id]);
    assert!(doc.spatial_index().query_point(pt(25.0, 0.0)).is_empty());

    doc.transact(|tx| tx.remove_entity(id)).unwrap();
    assert!(doc.entity(id).is_none());
    assert!(doc.entity_by_uuid(uuid).is_none());
    assert_eq!(doc.entity_count(), 0);
    assert!(doc.spatial_index().is_empty());
    doc.take_changes();

    // undo 删除：句柄与持久化 ID 原样恢复
    let cs = doc.undo().unwrap();
    assert_eq!(cs.source, ChangeSource::Undo);
    assert_eq!(cs.entities, vec![EntityChange::Added(id)]);
    let entity = doc.entity(id).unwrap();
    assert_eq!(entity.persistent_id(), uuid);
    assert_eq!(entity.geometry(), &line(0.0, 0.0, 20.0, 0.0));
    assert_eq!(doc.entity_by_uuid(uuid), Some(id));
    assert_eq!(doc.entity_count(), 1);
    assert_eq!(doc.spatial_index().query_point(pt(15.0, 0.0)), vec![id]);

    // undo 更新
    let cs = doc.undo().unwrap();
    assert_eq!(cs.entities, vec![EntityChange::Updated(id)]);
    assert_eq!(
        doc.entity(id).unwrap().geometry(),
        &line(0.0, 0.0, 10.0, 0.0)
    );

    // undo 新增
    let cs = doc.undo().unwrap();
    assert_eq!(cs.entities, vec![EntityChange::Removed(id)]);
    assert!(doc.entity(id).is_none());
    assert_eq!(doc.entity_count(), 0);
    assert!(doc.spatial_index().is_empty());

    assert!(doc.undo().is_none());
    assert!(!doc.can_undo());
    assert!(doc.can_redo());
    assert_eq!(doc.redo_depth(), 3);

    // redo 全部
    let cs = doc.redo().unwrap();
    assert_eq!(cs.source, ChangeSource::Redo);
    assert_eq!(cs.entities, vec![EntityChange::Added(id)]);
    assert_eq!(doc.entity(id).unwrap().persistent_id(), uuid);
    assert_eq!(doc.spatial_index().query_point(pt(5.0, 0.0)), vec![id]);

    let cs = doc.redo().unwrap();
    assert_eq!(cs.entities, vec![EntityChange::Updated(id)]);
    assert_eq!(
        doc.entity(id).unwrap().geometry(),
        &line(0.0, 0.0, 20.0, 0.0)
    );

    let cs = doc.redo().unwrap();
    assert_eq!(cs.entities, vec![EntityChange::Removed(id)]);
    assert!(doc.entity(id).is_none());
    assert!(doc.redo().is_none());

    let changes = doc.take_changes();
    assert_eq!(changes.len(), 6);
    let sources: Vec<ChangeSource> = changes.iter().map(|c| c.source).collect();
    assert_eq!(
        sources,
        vec![
            ChangeSource::Undo,
            ChangeSource::Undo,
            ChangeSource::Undo,
            ChangeSource::Redo,
            ChangeSource::Redo,
            ChangeSource::Redo,
        ]
    );
    // 修订号严格递增：提交 3 次 + 撤销/重做 6 次
    let revisions: Vec<u64> = changes.iter().map(|c| c.revision.value()).collect();
    assert_eq!(revisions, vec![4, 5, 6, 7, 8, 9]);
    assert_eq!(doc.revision().value(), 9);

    // 新编辑清空重做栈
    doc.undo().unwrap();
    assert!(doc.can_redo());
    doc.transact(|tx| tx.add_entity(line(1.0, 1.0, 2.0, 2.0), layer))
        .unwrap();
    assert!(!doc.can_redo());
}

#[test]
fn no_op_edits_do_not_bump_revision() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    let id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 1.0), layer))
        .unwrap();
    let rev = doc.revision();
    doc.take_changes();

    doc.transact(|tx| tx.update_geometry(id, line(0.0, 0.0, 1.0, 1.0)))
        .unwrap();
    doc.transact(|tx| tx.set_entity_layer(id, layer)).unwrap();
    doc.transact(|tx| tx.rename_layer(layer, "0")).unwrap();
    doc.transact(|tx| tx.set_layer_color(layer, Color::WHITE))
        .unwrap();
    doc.transact(|tx| tx.set_layer_visible(layer, true))
        .unwrap();
    doc.transact(|tx| tx.set_layer_locked(layer, false))
        .unwrap();

    assert_eq!(doc.revision(), rev);
    assert_eq!(doc.undo_depth(), 1);
    assert!(doc.take_changes().is_empty());
}

#[test]
fn layer_crud_and_undo() {
    let mut doc = Document::new();
    let default = doc.default_layer();

    let walls = doc
        .transact(|tx| tx.add_layer(" Walls ", Color::rgb(255, 0, 0)))
        .unwrap();
    assert_eq!(doc.layer(walls).unwrap().name(), "Walls");
    assert_eq!(doc.layer(walls).unwrap().color(), Color::rgb(255, 0, 0));
    assert_eq!(doc.layer_by_name("walls"), Some(walls));
    assert_eq!(doc.layer_count(), 2);

    // 名称校验
    assert_eq!(
        doc.transact(|tx| tx.add_layer("WALLS", Color::BLACK))
            .unwrap_err(),
        DocumentError::DuplicateLayerName("WALLS".to_string())
    );
    assert_eq!(
        doc.transact(|tx| tx.add_layer("   ", Color::BLACK))
            .unwrap_err(),
        DocumentError::EmptyLayerName
    );

    // 重命名
    doc.transact(|tx| tx.rename_layer(walls, "Structure"))
        .unwrap();
    assert_eq!(doc.layer(walls).unwrap().name(), "Structure");
    assert_eq!(
        doc.transact(|tx| tx.rename_layer(walls, "0")).unwrap_err(),
        DocumentError::DuplicateLayerName("0".to_string())
    );
    assert_eq!(
        doc.transact(|tx| tx.rename_layer(walls, "")).unwrap_err(),
        DocumentError::EmptyLayerName
    );
    assert_eq!(
        doc.transact(|tx| tx.rename_layer(LayerId::default(), "X"))
            .unwrap_err(),
        DocumentError::LayerNotFound(LayerId::default())
    );

    // 同一事务内多次修改同一图层：合并为一条 Updated
    doc.take_changes();
    doc.transact(|tx| {
        tx.set_layer_color(walls, Color::BLACK)?;
        tx.set_layer_visible(walls, false)?;
        tx.set_layer_locked(walls, true)
    })
    .unwrap();
    let changes = doc.take_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].layers, vec![LayerChange::Updated(walls)]);
    let layer = doc.layer(walls).unwrap();
    assert_eq!(layer.color(), Color::BLACK);
    assert!(!layer.is_visible());
    assert!(layer.is_locked());

    // 默认图层不可删除
    assert_eq!(
        doc.transact(|tx| tx.remove_layer(default)).unwrap_err(),
        DocumentError::CannotRemoveDefaultLayer
    );

    // 逐步撤销
    doc.undo().unwrap();
    let layer = doc.layer(walls).unwrap();
    assert_eq!(layer.color(), Color::rgb(255, 0, 0));
    assert!(layer.is_visible());
    assert!(!layer.is_locked());

    doc.undo().unwrap();
    assert_eq!(doc.layer(walls).unwrap().name(), "Walls");

    doc.undo().unwrap();
    assert!(doc.layer(walls).is_none());
    assert_eq!(doc.layer_by_name("Walls"), None);
    assert_eq!(doc.layer_count(), 1);

    // 重做恢复：句柄保持稳定
    doc.redo().unwrap();
    assert_eq!(doc.layer(walls).unwrap().name(), "Walls");
}

#[test]
fn layer_in_use_cannot_be_removed() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let walls = doc
        .transact(|tx| tx.add_layer("Walls", Color::WHITE))
        .unwrap();
    let a = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 0.0), walls))
        .unwrap();

    assert_eq!(
        doc.transact(|tx| tx.remove_layer(walls)).unwrap_err(),
        DocumentError::LayerInUse {
            layer: walls,
            count: 1
        }
    );

    // 移走实体后可删；撤销删图层 + 撤销移层后实体仍在原图层
    doc.transact(|tx| tx.set_entity_layer(a, default)).unwrap();
    doc.transact(|tx| tx.remove_layer(walls)).unwrap();
    assert!(doc.layer(walls).is_none());

    doc.undo().unwrap();
    assert!(doc.layer(walls).is_some());
    doc.undo().unwrap();
    assert_eq!(doc.entity(a).unwrap().layer(), walls);
}

#[test]
fn locked_layer_rejects_entity_edits() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let walls = doc
        .transact(|tx| tx.add_layer("Walls", Color::WHITE))
        .unwrap();
    let other = doc
        .transact(|tx| tx.add_layer("Other", Color::WHITE))
        .unwrap();
    let a = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 0.0), walls))
        .unwrap();
    let b = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 2.0, 0.0), default))
        .unwrap();

    doc.transact(|tx| tx.set_layer_locked(walls, true)).unwrap();
    doc.transact(|tx| tx.set_layer_locked(other, true)).unwrap();

    assert_eq!(
        doc.transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 1.0), walls))
            .unwrap_err(),
        DocumentError::LayerLocked(walls)
    );
    assert_eq!(
        doc.transact(|tx| tx.update_geometry(a, line(0.0, 0.0, 9.0, 9.0)))
            .unwrap_err(),
        DocumentError::LayerLocked(walls)
    );
    assert_eq!(
        doc.transact(|tx| tx.remove_entity(a)).unwrap_err(),
        DocumentError::LayerLocked(walls)
    );
    assert_eq!(
        doc.transact(|tx| tx.set_entity_layer(a, default))
            .unwrap_err(),
        DocumentError::LayerLocked(walls)
    );
    assert_eq!(
        doc.transact(|tx| tx.set_entity_layer(b, other))
            .unwrap_err(),
        DocumentError::LayerLocked(other)
    );
    // 未锁定的默认图层上的实体不受影响
    doc.transact(|tx| tx.update_geometry(b, line(0.0, 0.0, 3.0, 0.0)))
        .unwrap();
}

#[test]
fn undo_reverts_edit_and_lock_inside_same_transaction() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let id = doc
        .transact(|tx| {
            let id = tx.add_entity(line(0.0, 0.0, 1.0, 1.0), default)?;
            tx.set_layer_locked(default, true)?;
            Ok(id)
        })
        .unwrap();
    assert!(doc.layer(default).unwrap().is_locked());

    doc.undo().unwrap();
    assert!(doc.entity(id).is_none());
    assert!(!doc.layer(default).unwrap().is_locked());
}

#[test]
fn entity_move_and_transform() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let layer2 = doc
        .transact(|tx| tx.add_layer("L2", Color::rgb(0, 255, 0)))
        .unwrap();

    let line_id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 3.0, 4.0), default))
        .unwrap();
    doc.transact(|tx| tx.set_entity_layer(line_id, layer2))
        .unwrap();
    assert_eq!(doc.entity(line_id).unwrap().layer(), layer2);
    doc.undo().unwrap();
    assert_eq!(doc.entity(line_id).unwrap().layer(), default);

    // 平移
    doc.transact(|tx| tx.translate_entity(line_id, vec2(10.0, 20.0)))
        .unwrap();
    assert_eq!(
        doc.entity(line_id).unwrap().geometry(),
        &line(10.0, 20.0, 13.0, 24.0)
    );

    // 圆经相似变换：仍是圆
    let c_id = doc
        .transact(|tx| tx.add_entity(circle(0.0, 0.0, 5.0), default))
        .unwrap();
    let transform = Transform2::rotation_about(pt(1.0, 1.0), 0.5);
    doc.transact(|tx| tx.transform_entity(c_id, &transform))
        .unwrap();
    let Geometry::Circle(c) = doc.entity(c_id).unwrap().geometry() else {
        panic!("circle entity must stay a circle");
    };
    assert!(close(c.radius(), 5.0, 1e-12));
    let expected_center = transform.transform_point(pt(0.0, 0.0));
    assert!(close(c.center().x, expected_center.x, 1e-12));
    assert!(close(c.center().y, expected_center.y, 1e-12));

    // 圆经非相似变换：拒绝且不改动文档
    let rev = doc.revision();
    assert_eq!(
        doc.transact(|tx| tx.transform_entity(c_id, &Transform2::scaling(2.0, 1.0)))
            .unwrap_err(),
        DocumentError::InvalidTransform
    );
    assert_eq!(doc.revision(), rev);

    // 多段线允许非相似变换
    let pl_id = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Polyline(Polyline::new(
                    vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0)],
                    false,
                )),
                default,
            )
        })
        .unwrap();
    doc.transact(|tx| tx.transform_entity(pl_id, &Transform2::scaling(2.0, 1.0)))
        .unwrap();
    assert_eq!(
        doc.entity(pl_id).unwrap().geometry(),
        &Geometry::Polyline(Polyline::new(
            vec![pt(0.0, 0.0), pt(2.0, 0.0), pt(2.0, 1.0)],
            false
        ))
    );
}

#[test]
fn invalid_inputs_are_rejected() {
    let mut doc = Document::new();
    let default = doc.default_layer();

    // 多段线至少 2 个点
    assert_eq!(
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Polyline(Polyline::new(vec![pt(0.0, 0.0)], false)),
                default,
            )
        })
        .unwrap_err(),
        DocumentError::PolylineTooShort
    );
    assert_eq!(
        doc.transact(|tx| tx.add_entity(Geometry::Polyline(Polyline::new(vec![], true)), default))
            .unwrap_err(),
        DocumentError::PolylineTooShort
    );
    // 非有限坐标
    assert_eq!(
        doc.transact(|tx| tx.add_entity(line(f64::NAN, 0.0, 1.0, 1.0), default))
            .unwrap_err(),
        DocumentError::NonFiniteGeometry
    );
    assert_eq!(
        doc.transact(|tx| {
            let ok = tx.add_entity(line(0.0, 0.0, 1.0, 1.0), default)?;
            tx.update_geometry(ok, line(0.0, 0.0, f64::INFINITY, 1.0))
        })
        .unwrap_err(),
        DocumentError::NonFiniteGeometry
    );
    // 不存在的句柄
    let ghost_entity = EntityId::default();
    let ghost_layer = LayerId::default();
    assert_eq!(
        doc.transact(|tx| tx.remove_entity(ghost_entity))
            .unwrap_err(),
        DocumentError::EntityNotFound(ghost_entity)
    );
    assert_eq!(
        doc.transact(|tx| tx.update_geometry(ghost_entity, line(0.0, 0.0, 1.0, 1.0)))
            .unwrap_err(),
        DocumentError::EntityNotFound(ghost_entity)
    );
    assert_eq!(
        doc.transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 1.0), ghost_layer))
            .unwrap_err(),
        DocumentError::LayerNotFound(ghost_layer)
    );
    // 失败的校验不留下任何痕迹
    assert_eq!(doc.entity_count(), 0);
    assert_eq!(doc.revision(), Revision::INITIAL);
    assert!(doc.take_changes().is_empty());
}

#[test]
fn spatial_index_queries() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let a = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 10.0, 0.0), default))
        .unwrap();
    let b = doc
        .transact(|tx| tx.add_entity(circle(100.0, 100.0, 5.0), default))
        .unwrap();
    let c = doc
        .transact(|tx| tx.add_entity(line(50.0, 50.0, 60.0, 60.0), default))
        .unwrap();

    let mut abc = vec![a, b, c];
    abc.sort_unstable();

    let index = doc.spatial_index();
    assert_eq!(index.revision(), doc.revision());
    assert_eq!(index.len(), 3);
    assert!(!index.is_empty());
    assert_eq!(index.query_rect(&rect(-1.0, -1.0, 11.0, 1.0)), vec![a]);
    assert_eq!(index.query_rect(&rect(0.0, 0.0, 100.0, 100.0)), abc);
    assert!(index.query_rect(&rect(20.0, 20.0, 40.0, 40.0)).is_empty());
    assert_eq!(index.query_point(pt(5.0, 0.0)), vec![a]);
    assert_eq!(index.query_point(pt(100.0, 100.0)), vec![b]);
    assert!(index.query_point(pt(30.0, 30.0)).is_empty());

    // 最近包围盒：(70,55) 到 c 的包围盒距离为 10，到 b 为 30，到 a 为 55
    let (nearest, dist) = index.nearest(pt(70.0, 55.0)).unwrap();
    assert_eq!(nearest, c);
    assert!(close(dist, 10.0, 1e-12));

    // 几何更新后索引重建
    doc.transact(|tx| tx.update_geometry(a, line(1000.0, 1000.0, 1010.0, 1000.0)))
        .unwrap();
    assert!(
        doc.spatial_index()
            .query_rect(&rect(-1.0, -1.0, 11.0, 1.0))
            .is_empty()
    );
    assert_eq!(doc.spatial_index().query_point(pt(1005.0, 1000.0)), vec![a]);

    // 删除与撤销都反映到索引
    doc.transact(|tx| tx.remove_entity(b)).unwrap();
    assert!(doc.spatial_index().query_point(pt(100.0, 100.0)).is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.spatial_index().query_point(pt(100.0, 100.0)), vec![b]);
    assert_eq!(doc.spatial_index().revision(), doc.revision());
}

#[test]
fn change_set_merges_multiple_ops_in_one_transaction() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let existing = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 1.0), default))
        .unwrap();
    doc.take_changes();

    let layer = doc
        .transact(|tx| {
            let layer = tx.add_layer("Temp", Color::WHITE)?;
            let ephemeral = tx.add_entity(line(0.0, 0.0, 2.0, 2.0), default)?;
            tx.update_geometry(existing, line(0.0, 0.0, 5.0, 5.0))?;
            tx.update_geometry(ephemeral, line(0.0, 0.0, 3.0, 3.0))?;
            tx.remove_entity(ephemeral)?;
            Ok(layer)
        })
        .unwrap();

    let changes = doc.take_changes();
    assert_eq!(changes.len(), 1);
    let cs: &ChangeSet = &changes[0];
    // ephemeral 先增后删 = 净无变化；existing 两次更新合并为 Updated
    assert_eq!(cs.entities, vec![EntityChange::Updated(existing)]);
    assert_eq!(cs.layers, vec![LayerChange::Added(layer)]);

    // 一步撤销回到事务之前
    doc.undo().unwrap();
    assert_eq!(
        doc.entity(existing).unwrap().geometry(),
        &line(0.0, 0.0, 1.0, 1.0)
    );
    assert!(doc.layer(layer).is_none());
    assert_eq!(doc.entity_count(), 1);
}
