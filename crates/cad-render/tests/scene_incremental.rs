//! SceneSnapshot 基于 ChangeSet 的增量更新测试。

use cad_core::{
    BlockComponent, BlockRef, Color, Document, EntityStyle, Geometry, LayerChange, LineType,
    Segment, Text, TextStyle, Transform2, Vector2, pt,
};
use cad_render::SceneSnapshot;

fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn apply(scene: &mut SceneSnapshot, doc: &mut Document) -> bool {
    let changes = doc.take_changes();
    scene.apply_incremental(doc, &changes, |text| text.to_string())
}

#[test]
fn incremental_entity_add_update_remove_and_multi_revision() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    let first = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 0.0), layer))
        .unwrap();
    let mut scene = SceneSnapshot::from_document(&doc);
    doc.take_changes();
    assert_eq!(scene.len(), 1);
    let initial_id = scene.id();

    // 更新几何：增量更新后快照 id 变化、几何与修订号同步
    doc.transact(|tx| tx.update_geometry(first, line(10.0, 0.0, 20.0, 0.0)))
        .unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_ne!(scene.id(), initial_id);
    assert_eq!(scene.revision(), doc.revision());
    assert_eq!(scene.len(), 1);
    match scene.entities()[0].geometry() {
        Geometry::Line(segment) => {
            assert!((segment.start.x - 10.0).abs() < 1e-9);
            assert!((segment.end.x - 20.0).abs() < 1e-9);
        }
        other => panic!("unexpected geometry: {other:?}"),
    }

    // 连续两个修订但中间未同步：Collect 到多个 ChangeSet 仍可一次增量应用
    let second = {
        doc.transact(|tx| tx.add_entity(line(100.0, 0.0, 110.0, 0.0), layer))
            .unwrap()
    };
    doc.transact(|tx| {
        tx.update_geometry(first, line(30.0, 0.0, 40.0, 0.0))?;
        tx.remove_entity(second)
    })
    .unwrap();
    let changes = doc.take_changes();
    assert_eq!(changes.len(), 2);
    assert!(scene.apply_incremental(&doc, &changes, |text| text.to_string()));
    assert_eq!(scene.len(), 1);
    match scene.entities()[0].geometry() {
        Geometry::Line(segment) => assert!((segment.start.x - 30.0).abs() < 1e-9),
        other => panic!("unexpected geometry: {other:?}"),
    }

    // 撤销后仍可增量同步
    doc.undo().unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_eq!(scene.len(), 2);
}

#[test]
fn incremental_text_block_and_layer_visibility_updates() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    let text_id = doc
        .transact(|tx| tx.add_entity(Geometry::Text(Text::new(pt(0.0, 0.0), 2.5, "A")), layer))
        .unwrap();
    let mut scene = SceneSnapshot::from_document(&doc);
    doc.take_changes();
    assert_eq!(scene.texts().len(), 1);
    assert_eq!(scene.texts()[0].content, "A");

    // 文本内容更新
    doc.transact(|tx| {
        tx.update_geometry(text_id, Geometry::Text(Text::new(pt(0.0, 0.0), 2.5, "B")))
    })
    .unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_eq!(scene.texts().len(), 1);
    assert_eq!(scene.texts()[0].content, "B");

    // 块定义变化：仅重算引用该块的块参照
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition(
                "B",
                pt(0.0, 0.0),
                vec![BlockComponent {
                    layer_name: "0".to_string(),
                    style: EntityStyle::default(),
                    geometry: line(0.0, 0.0, 1.0, 0.0),
                }],
            )
        })
        .unwrap();
    let insert = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(Vector2::new(10.0, 0.0)),
                    attributes: Vec::new(),
                }),
                layer,
            )
        })
        .unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_eq!(scene.len(), 2);
    let block_line_start = |scene: &SceneSnapshot| -> f64 {
        scene
            .entities()
            .iter()
            .find_map(|entity| match entity.geometry() {
                Geometry::Line(segment) if segment.start.y.abs() < 1e-9 => Some(segment.start.x),
                _ => None,
            })
            .expect("block line")
    };
    assert!((block_line_start(&scene) - 10.0).abs() < 1e-9);
    doc.transact(|tx| {
        tx.replace_block_definition(
            block_uuid,
            vec![BlockComponent {
                layer_name: "0".to_string(),
                style: EntityStyle::default(),
                geometry: line(50.0, 0.0, 51.0, 0.0),
            }],
        )
    })
    .unwrap();
    let changes = doc.take_changes();
    assert!(changes[0].blocks.contains(&block_uuid));
    assert!(scene.apply_incremental(&doc, &changes, |text| text.to_string()));
    assert!((block_line_start(&scene) - 60.0).abs() < 1e-9);
    let _ = insert;

    // 图层隐藏/显示：定向移除与恢复该图层实体（含层颜色/线型变化）
    let hidden_layer = doc
        .transact(|tx| tx.add_layer("Hidden", Color::rgb(255, 0, 0)))
        .unwrap();
    let hidden_entity = doc
        .transact(|tx| tx.add_entity(line(0.0, 100.0, 5.0, 100.0), hidden_layer))
        .unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_eq!(scene.len(), 3);

    doc.transact(|tx| tx.set_layer_visible(hidden_layer, false))
        .unwrap();
    let changes = doc.take_changes();
    assert!(
        changes[0]
            .layers
            .iter()
            .any(|change| matches!(change, LayerChange::Updated(id) if *id == hidden_layer))
    );
    assert!(scene.apply_incremental(&doc, &changes, |text| text.to_string()));
    assert_eq!(scene.len(), 2);

    doc.transact(|tx| {
        tx.set_layer_visible(hidden_layer, true)?;
        tx.set_layer_linetype(hidden_layer, LineType::Dashed)
    })
    .unwrap();
    assert!(apply(&mut scene, &mut doc));
    assert_eq!(scene.len(), 3);
    let _ = hidden_entity;
}

#[test]
fn incremental_falls_back_on_meta_change_and_missing_changes() {
    let mut doc = Document::new();
    let layer = doc.default_layer();
    doc.transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 0.0), layer))
        .unwrap();
    let mut scene = SceneSnapshot::from_document(&doc);
    doc.take_changes();
    let revision_before = scene.revision();

    // 元数据/样式变化（会影响文字样式/字段展开）返回 false，由调用方全量重建
    doc.transact(|tx| {
        tx.save_text_style(TextStyle {
            name: "Standard".to_string(),
            font_family: "Arial".to_string(),
            height: 0.0,
            width_factor: 0.8,
            oblique_angle: 0.0,
        })
    })
    .unwrap();
    let changes = doc.take_changes();
    assert!(changes[0].meta_changed);
    assert!(!scene.apply_incremental(&doc, &changes, |text| text.to_string()));
    assert_eq!(scene.revision(), revision_before);

    // 缺少变更集时拒绝增量更新
    let mut scene = SceneSnapshot::from_document(&doc);
    let changes = doc.take_changes();
    assert!(scene.apply_incremental(&doc, &changes, |text| text.to_string()));
    let entity_id = doc.entities().next().unwrap().0;
    doc.transact(|tx| tx.update_geometry(entity_id, line(0.0, 0.0, 2.0, 0.0)))
        .unwrap();
    assert!(!scene.apply_incremental(&doc, &[], |text| text.to_string()));
}
