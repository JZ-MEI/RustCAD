//! 块定义 / 块参照与透明度测试。

use cad_core::{
    BlockComponent, BlockRef, Color, Document, DocumentError, EntityStyle, Geometry, LineType,
    Segment, SnapOptions, SnapType, Transform2, pick_topmost, pt, snap,
};
use std::f64::consts::FRAC_PI_2;

fn line_geom(x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn component(geometry: Geometry) -> BlockComponent {
    BlockComponent {
        layer_name: "0".to_string(),
        style: EntityStyle::BY_LAYER,
        geometry,
    }
}

#[test]
fn block_definition_insert_flatten_pick_snap_undo() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let line = doc
        .transact(|tx| tx.add_entity(line_geom(0.0, 0.0, 10.0, 0.0), default))
        .unwrap();
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition(
                "B1",
                pt(0.0, 0.0),
                vec![component(line_geom(0.0, 0.0, 10.0, 0.0))],
            )
        })
        .unwrap();
    assert_eq!(doc.block_count(), 1);
    assert_eq!(doc.block_by_name("b1").unwrap().persistent_id(), block_uuid);

    // 块名重复（大小写不敏感）
    let dup = doc
        .transact(|tx| {
            tx.add_block_definition(
                "b1",
                pt(0.0, 0.0),
                vec![component(line_geom(0.0, 0.0, 1.0, 0.0))],
            )
        })
        .unwrap_err();
    assert_eq!(dup, DocumentError::DuplicateBlockName("b1".to_string()));

    // 嵌套块被支持：块定义可包含块参照，展开时递归解析
    let nested = Geometry::Block(BlockRef {
        block: block_uuid,
        transform: Transform2::identity(),
        attributes: Vec::new(),
    });
    let nested_uuid = doc
        .transact(|tx| tx.add_block_definition("Nested", pt(0.0, 0.0), vec![component(nested)]))
        .unwrap();
    let nested_insert = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: nested_uuid,
                    transform: Transform2::translation(pt(200.0, 0.0) - pt(0.0, 0.0)),
                    attributes: Vec::new(),
                }),
                default,
            )
        })
        .unwrap();
    let nested_flat = doc.flatten_geometry(doc.entity(nested_insert).unwrap().geometry());
    assert_eq!(nested_flat.len(), 1);
    match &nested_flat[0] {
        Geometry::Line(segment) => {
            assert!((segment.start.x - 200.0).abs() < 1e-9);
            assert!((segment.end.x - 210.0).abs() < 1e-9);
        }
        other => panic!("unexpected nested geometry: {other:?}"),
    }
    // 撤销嵌套块插入与定义，保持后续块数量断言不变
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.block_count(), 1);

    // 插入块参照（平移 100）
    let insert = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(pt(100.0, 0.0) - pt(0.0, 0.0)),
                    attributes: Vec::new(),
                }),
                default,
            )
        })
        .unwrap();
    let flattened = doc.flatten_geometry(doc.entity(insert).unwrap().geometry());
    assert_eq!(flattened.len(), 1);
    match &flattened[0] {
        Geometry::Line(segment) => {
            assert!((segment.start.x - 100.0).abs() < 1e-9);
            assert!((segment.end.x - 110.0).abs() < 1e-9);
        }
        other => panic!("unexpected flattened geometry: {other:?}"),
    }
    assert_eq!(pick_topmost(&doc, pt(105.0, 0.0), 1.0), Some(insert));
    let snap_result = snap(&doc, pt(100.0, 0.4), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(snap_result.kind, SnapType::Endpoint);
    assert!((snap_result.point.x - 100.0).abs() < 1e-9);
    assert!(
        doc.spatial_index()
            .query_point(pt(105.0, 0.0))
            .contains(&insert)
    );

    // 被引用的块不可删除
    let in_use = doc
        .transact(|tx| tx.remove_block_definition(block_uuid))
        .unwrap_err();
    assert_eq!(in_use, DocumentError::BlockInUse(block_uuid));

    // 持久化往返
    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.block_count(), 1);

    // 撤销插入 → 删除块 → 撤销恢复块
    doc.undo().unwrap();
    assert!(doc.entity(insert).is_none());
    doc.transact(|tx| tx.remove_block_definition(block_uuid))
        .unwrap();
    assert_eq!(doc.block_count(), 0);
    doc.undo().unwrap();
    assert_eq!(doc.block_count(), 1);

    // 旋转块参照
    let rotated = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::rotation_about(pt(0.0, 0.0), FRAC_PI_2),
                    attributes: Vec::new(),
                }),
                default,
            )
        })
        .unwrap();
    let flat = doc.flatten_geometry(doc.entity(rotated).unwrap().geometry());
    match &flat[0] {
        Geometry::Line(segment) => {
            assert!(segment.start.x.abs() < 1e-9 && segment.start.y.abs() < 1e-9);
            assert!(segment.end.x.abs() < 1e-9 && (segment.end.y - 10.0).abs() < 1e-9);
        }
        other => panic!("unexpected rotated geometry: {other:?}"),
    }
    let _ = line;
}

#[test]
fn block_reference_missing_definition_is_rejected() {
    let doc = Document::new();
    let project = doc.to_project();
    let block_uuid = uuid::Uuid::now_v7();
    let mut project = project;
    project.blocks.push(cad_core::BlockData {
        id: block_uuid,
        name: "Ghost".to_string(),
        base_point: pt(0.0, 0.0),
        components: vec![component(line_geom(0.0, 0.0, 1.0, 0.0))],
    });
    project.entities.push(cad_core::EntityData {
        id: uuid::Uuid::now_v7(),
        layer: project.default_layer,
        geometry: Geometry::Block(BlockRef {
            block: uuid::Uuid::now_v7(),
            transform: Transform2::identity(),
            attributes: Vec::new(),
        }),
    });
    assert!(matches!(
        Document::from_project(project),
        Err(DocumentError::BlockNotFound(_))
    ));
}

#[test]
fn layer_and_entity_transparency_roundtrip() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let layer = doc
        .transact(|tx| {
            let layer = tx.add_layer("Glass", Color::rgb(120, 180, 220))?;
            tx.set_layer_transparency(layer, 0.5)?;
            tx.set_layer_linetype(layer, LineType::Dashed)?;
            let id = tx.add_entity(line_geom(0.0, 0.0, 5.0, 0.0), layer)?;
            tx.set_entity_transparency(id, Some(0.25))?;
            Ok((layer, id))
        })
        .unwrap();
    let (layer, entity) = layer;
    assert!((doc.layer(layer).unwrap().transparency() - 0.5).abs() < 1e-6);
    let resolved = doc.resolved_style(entity).unwrap();
    assert!((resolved.transparency - 0.25).abs() < 1e-6);
    assert_eq!(resolved.linetype, LineType::Dashed);

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    let loaded_layer = loaded.layer_by_name("Glass").unwrap();
    assert!((loaded.layer(loaded_layer).unwrap().transparency() - 0.5).abs() < 1e-6);

    // 非法透明度
    let err = doc
        .transact(|tx| tx.set_layer_transparency(layer, 1.5))
        .unwrap_err();
    assert_eq!(err, DocumentError::InvalidTransparency(1.5));
    let mut project = doc.to_project();
    project.layers[0].transparency = f32::NAN;
    assert!(matches!(
        Document::from_project(project),
        Err(DocumentError::InvalidTransparency(_))
    ));
    let _ = default;
}

#[test]
fn point_geometry_and_metadata_roundtrip() {
    use cad_core::{LengthUnit, UnitSettings};
    let mut doc = Document::new();
    let default = doc.default_layer();
    let point_id = doc
        .transact(|tx| tx.add_entity(Geometry::Point(pt(3.0, 4.0)), default))
        .unwrap();
    // 点几何：拾取 / 变换 / 夹点
    assert_eq!(pick_topmost(&doc, pt(3.2, 4.1), 0.5), Some(point_id));
    let grips = doc.entity(point_id).unwrap().geometry().grips();
    assert_eq!(grips, vec![pt(3.0, 4.0)]);
    let moved = doc
        .entity(point_id)
        .unwrap()
        .geometry()
        .move_grip(0, pt(5.0, 6.0))
        .unwrap();
    assert_eq!(moved, Geometry::Point(pt(5.0, 6.0)));

    // 单位 / 命名视图 / 图层状态元数据
    doc.transact(|tx| {
        tx.set_units(UnitSettings {
            unit: LengthUnit::Centimeter,
            decimals: 2,
        })?;
        tx.save_named_view("总览", pt(10.0, 20.0), 2.5)?;
        tx.save_layer_state("默认状态")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(doc.units().unit, LengthUnit::Centimeter);
    assert_eq!(doc.units().decimals, 2);
    assert_eq!(doc.named_views().len(), 1);
    assert_eq!(doc.layer_states().len(), 1);

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.named_views()[0].name, "总览");

    // 修改图层后恢复状态
    doc.transact(|tx| {
        let id = tx.add_layer("Temp", Color::rgb(10, 20, 30))?;
        tx.set_layer_color(id, Color::rgb(200, 0, 0))?;
        tx.set_layer_visible(id, false)
    })
    .unwrap();
    let restored = doc
        .transact(|tx| tx.restore_layer_state("默认状态"))
        .unwrap();
    assert!(restored >= 1);

    // 撤销恢复操作后仍可继续撤销元数据
    doc.undo().unwrap();
    doc.undo().unwrap(); // 撤销添加 Temp 图层
    assert!(doc.layer_by_name("Temp").is_none());
}

#[test]
fn diameter_dimension_label_and_value() {
    use cad_core::{Dimension, DimensionKind, DimensionStyle};
    let dim = Dimension {
        kind: DimensionKind::Diameter {
            center: pt(0.0, 0.0),
            radius: 5.0,
            angle: 0.0,
        },
        style: DimensionStyle::default(),
        associations: Vec::new(),
    };
    dim.validate().unwrap();
    assert!((dim.value() - 10.0).abs() < 1e-9);
    assert_eq!(dim.label(), "Ø10.00");
    let graphics = dim.graphics();
    assert!(!graphics.segments.is_empty());
    assert_eq!(graphics.text, "Ø10.00");
}

#[test]
fn block_attributes_render_edit_and_roundtrip() {
    use cad_core::{AttributeDefinition, BlockAttributeValue, Text};
    let mut doc = Document::new();
    let default = doc.default_layer();
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition_with_attributes(
                "TitleBlock",
                pt(0.0, 0.0),
                vec![component(line_geom(0.0, 0.0, 10.0, 0.0))],
                vec![
                    AttributeDefinition {
                        tag: "TITLE".to_string(),
                        prompt: "图名".to_string(),
                        default_value: "默认标题".to_string(),
                        position: pt(2.0, 4.0),
                        height: 2.5,
                        visible: true,
                    },
                    AttributeDefinition {
                        tag: "HIDDEN".to_string(),
                        prompt: String::new(),
                        default_value: "不可见".to_string(),
                        position: pt(0.0, 0.0),
                        height: 2.5,
                        visible: false,
                    },
                ],
            )
        })
        .unwrap();
    let insert = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(cad_core::Vector2::new(100.0, 0.0)),
                    attributes: vec![BlockAttributeValue {
                        tag: "TITLE".to_string(),
                        value: "我的图纸".to_string(),
                    }],
                }),
                default,
            )
        })
        .unwrap();
    let flattened = doc.flatten_geometry(doc.entity(insert).unwrap().geometry());
    let title = flattened
        .iter()
        .find_map(|g| match g {
            Geometry::Text(text) => Some(text),
            _ => None,
        })
        .expect("attribute text must be expanded");
    assert_eq!(title.content, "我的图纸");
    assert!((title.position.x - 102.0).abs() < 1e-9);
    assert!((title.height - 2.5).abs() < 1e-9);
    assert!(
        !flattened
            .iter()
            .any(|g| matches!(g, Geometry::Text(t) if t.content == "不可见"))
    );

    // 编辑属性值后立即反映到展开结果
    doc.transact(|tx| tx.set_block_attribute_value(insert, "title", "新标题"))
        .unwrap();
    let flattened = doc.flatten_geometry(doc.entity(insert).unwrap().geometry());
    assert!(
        flattened
            .iter()
            .any(|g| matches!(g, Geometry::Text(t) if t.content == "新标题"))
    );

    // 编辑属性定义：新增标签并切换可见性
    doc.transact(|tx| {
        tx.set_block_definition_attributes(
            block_uuid,
            vec![
                AttributeDefinition {
                    tag: "TITLE".to_string(),
                    prompt: "图名".to_string(),
                    default_value: "默认标题".to_string(),
                    position: pt(2.0, 4.0),
                    height: 2.5,
                    visible: true,
                },
                AttributeDefinition {
                    tag: "STATUS".to_string(),
                    prompt: String::new(),
                    default_value: "草稿".to_string(),
                    position: pt(0.0, 2.0),
                    height: 1.5,
                    visible: true,
                },
            ],
        )
    })
    .unwrap();
    let flattened = doc.flatten_geometry(doc.entity(insert).unwrap().geometry());
    assert!(
        flattened
            .iter()
            .any(|g| matches!(g, Geometry::Text(t) if t.content == "草稿"))
    );

    // 持久化往返保留属性定义与实例值
    let project = doc.to_project();
    assert_eq!(project.block_definition_attributes.len(), 1);
    assert_eq!(project.block_ref_attributes.len(), 1);
    let loaded = Document::from_project(project.clone()).unwrap();
    assert_eq!(loaded.to_project(), project);
    let loaded_insert = loaded
        .entities()
        .find_map(|(id, e)| matches!(e.geometry(), Geometry::Block(_)).then_some(id))
        .unwrap();
    let loaded_flat = loaded.flatten_geometry(loaded.entity(loaded_insert).unwrap().geometry());
    assert!(
        loaded_flat
            .iter()
            .any(|g| matches!(g, Geometry::Text(t) if t.content == "新标题"))
    );
    assert!(
        loaded_flat
            .iter()
            .any(|g| matches!(g, Geometry::Text(t) if t.content == "草稿"))
    );
    let _ = Text::new(pt(0.0, 0.0), 1.0, "");
}
