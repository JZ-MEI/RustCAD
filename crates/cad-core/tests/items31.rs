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
        pattern: String::new(),
        islands: Vec::new(),
        island_mode: cad_core::IslandMode::Normal,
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
        pdf_page: None,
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

#[test]
fn hatch_pattern_library_and_island_modes() {
    use cad_core::{IslandMode, detect_hatch_islands};
    let outer = vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0), pt(0.0, 10.0)];
    let island = vec![pt(4.0, 4.0), pt(6.0, 4.0), pt(6.0, 6.0), pt(4.0, 6.0)];
    let nested = vec![pt(4.5, 4.5), pt(5.5, 4.5), pt(5.5, 5.5), pt(4.5, 5.5)];
    assert_eq!(
        detect_hatch_islands(&outer, std::slice::from_ref(&island)),
        vec![island.clone()]
    );
    // 与外边界相同或部分在外的多边形不算孤岛
    assert!(detect_hatch_islands(&outer, std::slice::from_ref(&outer)).is_empty());
    let crossing = vec![pt(9.0, 4.0), pt(12.0, 4.0), pt(12.0, 6.0), pt(9.0, 6.0)];
    assert!(detect_hatch_islands(&outer, &[crossing]).is_empty());

    let base = Hatch {
        boundary: outer.clone(),
        angle: 0.0,
        spacing: 1.0,
        double: false,
        pattern: String::new(),
        islands: vec![island.clone()],
        island_mode: IslandMode::Ignore,
    };
    let ignore_segments = base.segments();
    assert!(
        ignore_segments
            .iter()
            .any(|seg| (seg.start.y - 5.0).abs() < 1e-9 && seg.start.x < 1e-9 && seg.end.x > 9.9),
        "ignore mode should fill across island"
    );

    let mut normal = base.clone();
    normal.island_mode = IslandMode::Normal;
    let normal_segments = normal.segments();
    assert!(
        normal_segments.len() > ignore_segments.len() / 2,
        "normal mode should still draw hatch around island"
    );
    assert!(
        !normal_segments.iter().any(|seg| {
            let mx = (seg.start.x + seg.end.x) * 0.5;
            let my = (seg.start.y + seg.end.y) * 0.5;
            mx > 4.0 + 1e-9 && mx < 6.0 - 1e-9 && my > 4.0 && my < 6.0
                || (seg.start.x < 4.0 - 1e-9 && seg.end.x > 6.0 + 1e-9 && my > 4.0 && my < 6.0)
        }),
        "normal mode must not hatch inside island"
    );

    // 嵌套孤岛：Normal 奇偶交替，内岛内部重新填充；Outer 只扣除最外层孤岛
    let mut nested_hatch = base.clone();
    nested_hatch.islands = vec![island.clone(), nested.clone()];
    nested_hatch.island_mode = IslandMode::Normal;
    assert!(
        nested_hatch.segments().iter().any(|seg| {
            let mx = (seg.start.x + seg.end.x) * 0.5;
            (seg.start.y - 5.0).abs() < 1e-9 && mx > 4.5 && mx < 5.5
        }),
        "normal nested island should be refilled"
    );
    nested_hatch.island_mode = IslandMode::Outer;
    assert!(
        !nested_hatch
            .segments()
            .iter()
            .any(|seg| (seg.start.y - 5.0).abs() < 1e-9 && seg.start.x < 5.0 && seg.end.x > 5.0),
        "outer mode should only cut the outermost island"
    );

    // 命名图案库（多线族交叉图案）
    let mut cross = base.clone();
    cross.islands.clear();
    cross.pattern = "ANSI37".to_string();
    let cross_segments = cross.segments();
    let diagonal = cross_segments.iter().any(|seg| {
        let dx = seg.end.x - seg.start.x;
        let dy = seg.end.y - seg.start.y;
        dx * dy > 1e-9 && dx.abs() > 1e-9 && (dx.abs() - dy.abs()).abs() < 1e-6
    });
    let anti_diagonal = cross_segments.iter().any(|seg| {
        let dx = seg.end.x - seg.start.x;
        let dy = seg.end.y - seg.start.y;
        dx * dy < -1e-9 && (dx.abs() - dy.abs()).abs() < 1e-6
    });
    assert!(
        diagonal && anti_diagonal,
        "ANSI37 should produce crossing diagonals"
    );
    for name in [
        "ANSI31",
        "ANSI32",
        "ANSI33",
        "ANSI38",
        "CROSS",
        "NET",
        "HONEYCOMB",
        "TRIPLE",
        "DIAGONAL",
        "HORIZONTAL",
        "VERTICAL",
    ] {
        let mut patterned = base.clone();
        patterned.islands.clear();
        patterned.pattern = name.to_string();
        assert!(
            !patterned.segments().is_empty(),
            "pattern {name} should generate lines"
        );
    }

    // 变换保留图案与孤岛
    let moved = cad_core::Transform2::translation(cad_core::Vector2::new(5.0, 0.0));
    let transformed = normal.transformed(&moved).unwrap();
    assert_eq!(transformed.pattern, normal.pattern);
    assert_eq!(transformed.island_mode, IslandMode::Normal);
    assert_eq!(transformed.islands.len(), 1);
    assert!((transformed.islands[0][0].x - 9.0).abs() < 1e-9);

    // 持久化往返保留图案/孤岛/孤岛模式
    let mut doc = cad_core::Document::new();
    let layer = doc.default_layer();
    let id = doc
        .transact(|tx| tx.add_entity(Geometry::Hatch(normal.clone()), layer))
        .unwrap();
    let project = doc.to_project();
    assert_eq!(project.hatch_patterns.len(), 1);
    let loaded = cad_core::Document::from_project(project).unwrap();
    let loaded_id = loaded
        .entities()
        .find_map(|(eid, _)| (eid != id).then_some(eid).or(Some(eid)))
        .unwrap();
    match loaded.entity(loaded_id).unwrap().geometry() {
        Geometry::Hatch(h) => {
            assert_eq!(h.pattern, normal.pattern);
            assert_eq!(h.islands, normal.islands);
            assert_eq!(h.island_mode, normal.island_mode);
        }
        other => panic!("unexpected geometry: {other:?}"),
    }
}

#[test]
fn image_pdf_underlay_page_roundtrip() {
    let mut doc = cad_core::Document::new();
    let layer = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Image(Image {
                path: "underlay.pdf".to_string(),
                insertion: pt(0.0, 0.0),
                width: 100.0,
                height: 70.0,
                rotation: 0.0,
                opacity: 1.0,
                pdf_page: Some(2),
            }),
            layer,
        )
    })
    .unwrap();
    let project = doc.to_project();
    assert_eq!(project.pdf_underlay_pages.len(), 1);
    assert_eq!(project.pdf_underlay_pages[0].page, 2);
    let loaded = cad_core::Document::from_project(project).unwrap();
    let image = loaded
        .entities()
        .find_map(|(_, e)| match e.geometry() {
            Geometry::Image(i) => Some(i),
            _ => None,
        })
        .unwrap();
    assert!(image.is_pdf_underlay());
    assert_eq!(image.pdf_page_index(), 2);
}
