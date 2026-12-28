//! 31–38 核心测试：表格、图案填充、图像、布局/图纸集/外部参照元数据、文档比较与块替换。

use cad_core::{
    BlockComponent, Color, Document, DocumentError, EntityStyle, Geometry, Hatch, Image, Layout,
    Segment, SheetEntry, Table, Transform2, Viewport, XrefRecord, compare_documents, pt,
};
use uuid::Uuid;

#[test]
fn table_geometry_edit_and_transform() {
    let table = Table {
        origin: pt(0.0, 0.0),
        rotation: 0.0,
        rows: 2,
        cols: 2,
        row_height: 5.0,
        col_width: 10.0,
        text_height: 2.0,
        cells: vec!["A1".into(), "B1".into(), "A2".into(), "B2".into()],
    };
    let geometry = Geometry::Table(table.clone());
    geometry.validate().unwrap();
    let bbox = geometry.bounding_box().unwrap();
    assert!((bbox.width() - 20.0).abs() < 1e-9);
    assert!((bbox.height() - 10.0).abs() < 1e-9);
    // 第 0 行为顶行
    let top_center = table.cell_center(0, 0);
    assert!((top_center.x - 5.0).abs() < 1e-9);
    assert!((top_center.y - 7.5).abs() < 1e-9);
    let moved = geometry.move_grip(1, pt(40.0, 0.0)).unwrap();
    match moved {
        Geometry::Table(t) => assert!((t.col_width - 20.0).abs() < 1e-9),
        _ => panic!("expected table"),
    }
    let rotated = geometry
        .try_transformed(&Transform2::rotation_about(
            pt(0.0, 0.0),
            std::f64::consts::FRAC_PI_2,
        ))
        .unwrap();
    assert!(rotated.bounding_box().is_some());
}

#[test]
fn hatch_generates_clipped_lines_and_transforms() {
    let hatch = Hatch {
        boundary: vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0), pt(0.0, 10.0)],
        angle: 0.0,
        spacing: 2.0,
        double: false,
    };
    let geometry = Geometry::Hatch(hatch);
    geometry.validate().unwrap();
    let segments = match &geometry {
        Geometry::Hatch(h) => h.segments(),
        _ => unreachable!(),
    };
    assert_eq!(segments.len(), 4); // y = 2,4,6,8
    for seg in &segments {
        assert!((seg.start.y - seg.end.y).abs() < 1e-9);
        assert!((seg.length() - 10.0).abs() < 1e-9);
    }
    let scaled = geometry
        .try_transformed(&Transform2::uniform_scaling(2.0))
        .unwrap();
    match scaled {
        Geometry::Hatch(h) => {
            assert!((h.spacing - 4.0).abs() < 1e-9);
            assert_eq!(h.boundary[1], pt(20.0, 0.0));
        }
        _ => panic!("expected hatch"),
    }
}

#[test]
fn image_geometry_bounds_transform_and_grips() {
    let image = Image {
        path: "photo.png".to_string(),
        insertion: pt(1.0, 2.0),
        width: 10.0,
        height: 5.0,
        rotation: 0.0,
        opacity: 0.8,
    };
    let geometry = Geometry::Image(image);
    geometry.validate().unwrap();
    let bbox = geometry.bounding_box().unwrap();
    assert!((bbox.width() - 10.0).abs() < 1e-9);
    assert!((bbox.height() - 5.0).abs() < 1e-9);
    assert!(geometry.distance_to_point(pt(1.0, 2.0)) < 1e-9);
    let stretched = geometry.move_grip(2, pt(21.0, 12.0)).unwrap();
    match stretched {
        Geometry::Image(img) => {
            assert!((img.width - 20.0).abs() < 1e-9);
            assert!((img.height - 10.0).abs() < 1e-9);
        }
        _ => panic!("expected image"),
    }
    let moved = geometry
        .try_transformed(&Transform2::translation(pt(5.0, 0.0) - pt(0.0, 0.0)))
        .unwrap();
    match moved {
        Geometry::Image(img) => assert_eq!(img.insertion, pt(6.0, 2.0)),
        _ => panic!("expected image"),
    }
}

#[test]
fn layouts_sheets_xrefs_and_block_replace_roundtrip() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition(
                "EXT",
                pt(0.0, 0.0),
                vec![BlockComponent {
                    layer_name: "0".to_string(),
                    style: EntityStyle::BY_LAYER,
                    geometry: Geometry::Line(Segment::new(pt(0.0, 0.0), pt(1.0, 0.0))),
                }],
            )
        })
        .unwrap();
    doc.transact(|tx| {
        tx.save_layout(Layout {
            name: "布局 1".to_string(),
            paper_width: 297.0,
            paper_height: 210.0,
            viewports: vec![Viewport {
                center: pt(148.5, 105.0),
                width: 277.0,
                height: 190.0,
                model_center: pt(0.0, 0.0),
                scale: 0.2,
            }],
        })?;
        tx.set_current_layout("布局 1")?;
        tx.save_sheet_set_title("项目图纸")?;
        tx.add_sheet(SheetEntry {
            number: "01".to_string(),
            title: "总平面".to_string(),
            path: "a.rcad".to_string(),
        })?;
        tx.save_xref_record(XrefRecord {
            name: "EXT".to_string(),
            path: "ext.rcad".to_string(),
            block: block_uuid,
        })?;
        tx.add_entity(
            Geometry::Line(Segment::new(pt(0.0, 0.0), pt(2.0, 0.0))),
            default,
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(doc.layouts().len(), 1);
    assert_eq!(doc.current_layout(), "布局 1");
    assert_eq!(doc.sheets().len(), 1);
    assert_eq!(doc.xrefs().len(), 1);

    // 外部参照重载替换块定义
    doc.transact(|tx| {
        tx.replace_block_definition(
            block_uuid,
            vec![BlockComponent {
                layer_name: "0".to_string(),
                style: EntityStyle::BY_LAYER,
                geometry: Geometry::Line(Segment::new(pt(0.0, 0.0), pt(5.0, 0.0))),
            }],
        )
    })
    .unwrap();
    let block = doc.block_by_uuid(block_uuid).unwrap();
    assert_eq!(block.components().len(), 1);

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    // 撤销块替换
    doc.undo().unwrap();
    // 删除块被引用时拒绝（此处无引用，可删）
    doc.transact(|tx| tx.remove_block_definition(block_uuid))
        .unwrap();
    assert!(matches!(
        doc.transact(|tx| tx.remove_layout("不存在的布局")),
        Ok(())
    ));
    let _ = (
        Color::WHITE,
        DocumentError::InvalidAnnotation("x"),
        Uuid::nil(),
    );
}

#[test]
fn compare_documents_reports_added_removed_and_layers() {
    let line = |x2: f64| Geometry::Line(Segment::new(pt(0.0, 0.0), pt(x2, 0.0)));
    let mut a = Document::new();
    let da = a.default_layer();
    let mut b = Document::new();
    let db = b.default_layer();
    a.transact(|tx| {
        tx.add_entity(line(1.0), da)?;
        let layer = tx.add_layer("Extra", Color::rgb(255, 0, 0))?;
        tx.set_layer_visible(layer, false)?;
        Ok(())
    })
    .unwrap();
    b.transact(|tx| {
        tx.add_entity(line(1.0), db)?;
        tx.add_entity(line(2.0), db)?;
        Ok(())
    })
    .unwrap();
    let diff = compare_documents(&a, &b);
    assert_eq!(diff.added.len(), 1);
    assert!(diff.removed.is_empty());
    assert!(diff.layer_changes.iter().any(|c| c.contains("Extra")));
    assert!(compare_documents(&a, &a).is_identical());
}
