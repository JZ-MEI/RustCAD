//! 属性测试：任意随机文档经原生格式保存 / 加载后无损，且加载后的派生状态自洽。

use cad_core::{
    Arc, Circle, Color, Document, EntityStyle, Geometry, LINE_WEIGHT_PRESETS, LineType, Point2,
    Polyline, Revision, Segment, pt,
};
use cad_io::{load_from_bytes, save_to_bytes};
use proptest::prelude::*;
use std::f64::consts::TAU;

fn coord() -> impl Strategy<Value = f64> {
    -1.0e5f64..1.0e5
}

fn point() -> impl Strategy<Value = Point2> {
    (coord(), coord()).prop_map(|(x, y)| pt(x, y))
}

fn geometry() -> impl Strategy<Value = Geometry> {
    prop_oneof![
        3 => (point(), point()).prop_map(|(a, b)| Geometry::Line(Segment::new(a, b))),
        1 => (point(), 0.5f64..500.0)
            .prop_map(|(c, r)| Geometry::Circle(Circle::new(c, r).unwrap())),
        1 => (point(), 0.5f64..500.0, -TAU..TAU, prop_oneof![0.01f64..TAU, -TAU..-0.01f64])
            .prop_map(|(c, r, start, sweep)| Geometry::Arc(Arc::new(c, r, start, sweep).unwrap())),
        2 => (prop::collection::vec(point(), 2..6), any::<bool>())
            .prop_map(|(points, closed)| Geometry::Polyline(Polyline::new(points, closed))),
    ]
}

fn color() -> impl Strategy<Value = Color> {
    (0u8..=255, 0u8..=255, 0u8..=255).prop_map(|(r, g, b)| Color::rgb(r, g, b))
}

fn linetype() -> impl Strategy<Value = LineType> {
    prop::sample::select(LineType::ALL.to_vec())
}

fn lineweight() -> impl Strategy<Value = f32> {
    prop::sample::select(LINE_WEIGHT_PRESETS.to_vec())
}

#[derive(Debug, Clone)]
struct LayerSpec {
    color: Color,
    linetype: LineType,
    lineweight: f32,
    visible: bool,
    locked: bool,
}

fn layer_spec() -> impl Strategy<Value = LayerSpec> {
    (
        color(),
        linetype(),
        lineweight(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(color, linetype, lineweight, visible, locked)| LayerSpec {
            color,
            linetype,
            lineweight,
            visible,
            locked,
        })
}

fn entity_style() -> impl Strategy<Value = EntityStyle> {
    (
        prop::option::of(color()),
        prop::option::of(linetype()),
        prop::option::of(lineweight()),
    )
        .prop_map(|(color, linetype, lineweight)| EntityStyle {
            color,
            linetype,
            lineweight,
            transparency: None,
        })
}

fn build_doc(layers: &[LayerSpec], entities: &[(Geometry, usize, EntityStyle)]) -> Document {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let mut layer_ids = vec![tx.default_layer()];
        for (i, spec) in layers.iter().enumerate() {
            let layer = tx.add_layer(format!("L{i}"), spec.color)?;
            tx.set_layer_linetype(layer, spec.linetype)?;
            tx.set_layer_lineweight(layer, spec.lineweight)?;
            layer_ids.push(layer);
        }
        for (geom, layer_index, style) in entities {
            let layer = layer_ids[*layer_index % layer_ids.len()];
            let id = tx.add_entity(geom.clone(), layer)?;
            tx.set_entity_style(id, *style)?;
        }
        for (i, spec) in layers.iter().enumerate() {
            tx.set_layer_visible(layer_ids[i + 1], spec.visible)?;
            tx.set_layer_locked(layer_ids[i + 1], spec.locked)?;
        }
        Ok(())
    })
    .unwrap();
    doc
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn save_load_is_lossless_for_any_document(
        layers in prop::collection::vec(layer_spec(), 0..5),
        entities in prop::collection::vec((geometry(), 0usize..6, entity_style()), 0..16),
    ) {
        let doc = build_doc(&layers, &entities);
        let original = doc.to_project();

        let bytes = save_to_bytes(&doc).unwrap();
        let loaded = load_from_bytes(&bytes).unwrap();

        // 持久化快照逐字段相等（UUID、图层属性、几何）
        prop_assert_eq!(&loaded.to_project(), &original);

        // 加载后的派生状态自洽
        prop_assert_eq!(loaded.revision(), Revision::INITIAL);
        prop_assert!(!loaded.can_undo());
        prop_assert!(!loaded.can_redo());
        prop_assert_eq!(loaded.entity_count(), entities.len());
        prop_assert_eq!(loaded.layer_count(), layers.len() + 1);
        prop_assert_eq!(loaded.spatial_index().revision(), loaded.revision());
        prop_assert_eq!(loaded.spatial_index().len(), loaded.entity_count());
        for (id, entity) in loaded.entities() {
            let bb = entity.bounding_box().unwrap();
            prop_assert!(loaded.spatial_index().query_point(bb.center()).contains(&id));
            let layer = loaded.layer(entity.layer()).unwrap();
            prop_assert!(original.layers.iter().any(|l| l.id == layer.persistent_id()));
        }

        // 再次保存 / 加载仍幂等
        let bytes2 = save_to_bytes(&loaded).unwrap();
        let loaded2 = load_from_bytes(&bytes2).unwrap();
        prop_assert_eq!(loaded2.to_project(), original);
    }
}
