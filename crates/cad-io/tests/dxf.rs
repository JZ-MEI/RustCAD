//! 0.7.0 DXF 导入导出测试：R12 子集导出 + `dxf` crate 导入往返、句柄映射、不支持实体告警。

use cad_core::{
    Arc, Circle, Color, Dimension, DimensionKind, DimensionStyle, Document, EntityStyle, Geometry,
    LineType, LinearAxis, Polyline, Segment, Text, distance, pt,
};
use cad_io::{
    aci_to_rgb, export_dxf_file, export_dxf_string, import_dxf_file, import_dxf_str, rgb_to_aci,
};
use std::f64::consts::{FRAC_PI_2, PI};

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1)))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn aci_color_mapping_basics() {
    assert_eq!(aci_to_rgb(1), Some(Color::rgb(255, 0, 0)));
    assert_eq!(aci_to_rgb(2), Some(Color::rgb(255, 255, 0)));
    assert_eq!(aci_to_rgb(3), Some(Color::rgb(0, 255, 0)));
    assert_eq!(aci_to_rgb(4), Some(Color::rgb(0, 255, 255)));
    assert_eq!(aci_to_rgb(5), Some(Color::rgb(0, 0, 255)));
    assert_eq!(aci_to_rgb(7), Some(Color::WHITE));
    assert_eq!(aci_to_rgb(0), None);
    assert_eq!(aci_to_rgb(256), None);
    assert_eq!(rgb_to_aci(Color::rgb(255, 0, 0)), 1);
    assert_eq!(rgb_to_aci(Color::rgb(0, 0, 255)), 5);
    assert_eq!(rgb_to_aci(Color::WHITE), 7);
    // 任意颜色都能映射到 1..=255
    let idx = rgb_to_aci(Color::rgb(37, 199, 123));
    assert!((1..=255).contains(&idx));
    assert!(aci_to_rgb(idx).is_some());
}

#[test]
fn roundtrip_document_through_r2000_dxf() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let (walls, furniture, notes) = doc
        .transact(|tx| {
            let walls = tx.add_layer("Walls", Color::rgb(255, 0, 0))?;
            tx.set_layer_linetype(walls, LineType::Dashed)?;
            let furniture = tx.add_layer("Furniture", Color::rgb(255, 255, 0))?;
            let notes = tx.add_layer("Notes", Color::rgb(192, 192, 192))?;
            tx.set_layer_visible(notes, false)?;
            Ok((walls, furniture, notes))
        })
        .unwrap();
    let line_id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 100.0, 0.0), walls))
        .unwrap();
    doc.transact(|tx| tx.add_entity(line(0.0, 10.0, 50.0, 10.0), default))
        .unwrap();
    let circle_id = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Circle(Circle::new(pt(20.0, 30.0), 8.0).unwrap()),
                furniture,
            )
        })
        .unwrap();
    doc.transact(|tx| {
        tx.set_entity_style(
            circle_id,
            EntityStyle {
                color: Some(Color::rgb(0, 0, 255)),
                linetype: Some(LineType::Dotted),
                lineweight: None,
                transparency: None,
            },
        )
    })
    .unwrap();
    // 顺时针圆弧、闭合与开口多段线、备注图层上的线段
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, -FRAC_PI_2).unwrap()),
            default,
        )?;
        tx.add_entity(
            Geometry::Polyline(Polyline::new(
                vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 5.0)],
                true,
            )),
            default,
        )?;
        tx.add_entity(
            Geometry::Polyline(Polyline::new(vec![pt(1.0, 1.0), pt(2.0, 3.0)], false)),
            default,
        )?;
        tx.add_entity(line(500.0, 500.0, 510.0, 500.0), notes)
    })
    .unwrap();

    let export = export_dxf_string(&doc);
    assert!(export.text.contains("AC1015"));
    assert!(export.text.contains("ENTITIES"));
    assert!(export.text.contains("POLYLINE"));
    assert!(export.text.contains("EOF"));
    assert_eq!(export.handles.entity_to_handle.len(), doc.entity_count());
    assert_eq!(export.handles.layer_to_handle.len(), doc.layer_count());

    let imported = import_dxf_str(&export.text).unwrap();
    let imported_doc = &imported.document;
    assert_eq!(imported_doc.entity_count(), doc.entity_count());
    assert_eq!(imported_doc.layer_count(), doc.layer_count());

    // 图层属性（颜色 / 线型 / 可见性往返一致）
    for (_, original) in doc.layers() {
        let id = imported_doc.layer_by_name(original.name()).unwrap();
        let layer = imported_doc.layer(id).unwrap();
        assert_eq!(layer.color(), original.color(), "layer {}", original.name());
        assert_eq!(layer.linetype(), original.linetype());
        assert_eq!(layer.is_visible(), original.is_visible());
    }

    // 几何集合往返一致（按实体类型逐项比对）
    let orig_geoms: Vec<&Geometry> = doc.entities().map(|(_, e)| e.geometry()).collect();
    let imp_geoms: Vec<&Geometry> = imported_doc.entities().map(|(_, e)| e.geometry()).collect();
    assert_eq!(orig_geoms.len(), imp_geoms.len());
    let count_kind = |geoms: &[&Geometry], pred: fn(&Geometry) -> bool| -> usize {
        geoms.iter().filter(|g| pred(g)).count()
    };
    assert_eq!(
        count_kind(&orig_geoms, |g| matches!(g, Geometry::Line(_))),
        count_kind(&imp_geoms, |g| matches!(g, Geometry::Line(_)))
    );
    // 圆弧：双向端点集合一致（DXF 圆弧恒为逆时针）
    let orig_arc = orig_geoms
        .iter()
        .find_map(|g| match g {
            Geometry::Arc(a) => Some(*a),
            _ => None,
        })
        .unwrap();
    let imp_arc = imp_geoms
        .iter()
        .find_map(|g| match g {
            Geometry::Arc(a) => Some(*a),
            _ => None,
        })
        .unwrap();
    assert!(close(imp_arc.radius(), orig_arc.radius()));
    let ends_match = (distance(imp_arc.start_point(), orig_arc.start_point()) < 1e-6
        && distance(imp_arc.end_point(), orig_arc.end_point()) < 1e-6)
        || (distance(imp_arc.start_point(), orig_arc.end_point()) < 1e-6
            && distance(imp_arc.end_point(), orig_arc.start_point()) < 1e-6);
    assert!(ends_match, "arc endpoints must match after roundtrip");

    // 多段线闭合标志与点数保持一致
    let mut orig_pl: Vec<(usize, bool)> = orig_geoms
        .iter()
        .filter_map(|g| match g {
            Geometry::Polyline(p) => Some((p.point_count(), p.closed)),
            _ => None,
        })
        .collect();
    let mut imp_pl: Vec<(usize, bool)> = imp_geoms
        .iter()
        .filter_map(|g| match g {
            Geometry::Polyline(p) => Some((p.point_count(), p.closed)),
            _ => None,
        })
        .collect();
    orig_pl.sort_unstable();
    imp_pl.sort_unstable();
    assert_eq!(orig_pl, imp_pl);

    // 实体样式覆盖往返：覆盖蓝色的圆仍为圆且颜色/线型保留
    let imported_circle = imported_doc
        .entities()
        .find_map(|(_, e)| match e.geometry() {
            Geometry::Circle(_) => Some(e),
            _ => None,
        })
        .unwrap();
    let style = imported_circle.style();
    assert_eq!(style.color, Some(Color::rgb(0, 0, 255)));
    assert_eq!(style.linetype, Some(LineType::Dotted));

    // 句柄映射：导出的每个实体句柄都能反查到导入后的实体
    assert_eq!(imported.handles.handle_to_entity.len(), doc.entity_count());
    for handle in export.handles.entity_to_handle.values() {
        assert!(
            imported.handles.handle_to_entity.contains_key(handle),
            "missing handle {handle}"
        );
    }
    // 图层句柄同样可反查
    for (layer_id, handle) in &export.handles.layer_to_handle {
        let name = doc.layer(*layer_id).unwrap().name().to_ascii_lowercase();
        let imported_layer = imported
            .handles
            .handle_to_layer
            .get(handle)
            .copied()
            .unwrap();
        let imported_name = imported_doc
            .layer(imported_layer)
            .unwrap()
            .name()
            .to_ascii_lowercase();
        assert_eq!(name, imported_name);
    }
    let _ = line_id;
}

#[test]
fn imports_lwpolyline_and_warns_about_unsupported_entities() {
    let dxf = "0\r\nSECTION\r\n2\r\nENTITIES\r\n\
0\r\nLWPOLYLINE\r\n5\r\n1A\r\n8\r\n0\r\n90\r\n3\r\n70\r\n1\r\n\
10\r\n0\r\n20\r\n0\r\n10\r\n4\r\n20\r\n0\r\n10\r\n4\r\n20\r\n3\r\n\
0\r\nPOINT\r\n8\r\n0\r\n10\r\n1\r\n20\r\n2\r\n\
0\r\nENDSEC\r\n0\r\nEOF\r\n";
    let imported = import_dxf_str(dxf).unwrap();
    assert_eq!(imported.document.entity_count(), 2);
    let polyline_id = imported
        .handles
        .handle_to_entity
        .get("1A")
        .copied()
        .unwrap();
    let entity = imported.document.entity(polyline_id).unwrap();
    let Geometry::Polyline(polyline) = entity.geometry() else {
        panic!("expected polyline");
    };
    assert_eq!(polyline.point_count(), 3);
    assert!(polyline.closed);
    assert_eq!(polyline.points[1], pt(4.0, 0.0));
    let has_point = imported
        .document
        .entities()
        .any(|(_, entity)| *entity.geometry() == Geometry::Point(pt(1.0, 2.0)));
    assert!(has_point, "POINT 实体应被导入");
    assert!(
        !imported.warnings.iter().any(|w| w.contains("POINT")),
        "POINT 已支持，不应再告警：{:?}",
        imported.warnings
    );
}

#[test]
fn dxf_file_roundtrip_and_error_handling() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 20.0, 5.0), default))
        .unwrap();
    let _ = id;
    let path = std::env::temp_dir().join(format!("rustcad-dxf-{}.dxf", std::process::id()));
    let handles = export_dxf_file(&doc, &path).unwrap();
    assert_eq!(handles.entity_to_handle.len(), 1);
    let imported = import_dxf_file(&path).unwrap();
    assert_eq!(imported.document.entity_count(), 1);
    std::fs::remove_file(&path).unwrap();

    // 非法 DXF 文本返回 Dxf 错误
    let err = import_dxf_str("this is not a dxf file").unwrap_err();
    assert!(matches!(err, cad_io::IoError::Dxf(_)));
    let _ = (FRAC_PI_2, PI);
}

#[test]
fn tolerates_redundant_carriage_returns_and_bom() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| tx.add_entity(line(0.0, 0.0, 12.0, 4.0), default))
        .unwrap();
    let export = export_dxf_string(&doc);
    // 模拟带 BOM 且换行为 \r\r\n 的第三方 DXF
    let mangled = format!("\u{feff}{}", export.text.replace("\r\n", "\r\r\n"));
    let imported = import_dxf_str(&mangled).unwrap();
    assert_eq!(imported.document.entity_count(), 1);
}

#[test]
fn text_and_dimension_export_as_dxf_primitives_and_text_reimports() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Text(Text::new(pt(10.0, 20.0), 5.0, "RustCAD 0.8")),
            default,
        )?;
        tx.add_entity(
            Geometry::Dimension(Dimension {
                kind: DimensionKind::Linear {
                    p1: pt(0.0, 0.0),
                    p2: pt(100.0, 0.0),
                    line_point: pt(50.0, 20.0),
                    axis: LinearAxis::Horizontal,
                },
                style: DimensionStyle {
                    text_height: 10.0,
                    ..DimensionStyle::default()
                },
                associations: Vec::new(),
            }),
            default,
        )
    })
    .unwrap();
    let export = export_dxf_string(&doc);
    assert!(export.text.contains("TEXT"));
    assert!(export.text.contains("RustCAD 0.8"));
    assert!(export.text.contains("DIMENSION"));
    assert!(export.text.contains("DIMSTYLE"));
    assert!(export.text.contains("STYLE"));
    let imported = import_dxf_str(&export.text).unwrap();
    assert!(
        !imported.warnings.iter().any(|w| w.contains("TEXT")),
        "TEXT should now be supported: {:?}",
        imported.warnings
    );
    let texts: Vec<&Text> = imported
        .document
        .entities()
        .filter_map(|(_, e)| match e.geometry() {
            Geometry::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.content == "RustCAD 0.8"));
    let dimension = imported
        .document
        .entities()
        .find_map(|(_, e)| match e.geometry() {
            Geometry::Dimension(dimension) => Some(dimension.clone()),
            _ => None,
        })
        .expect("native DIMENSION should be reimported");
    assert!((dimension.value() - 100.0).abs() < 1e-6);
    assert!((dimension.style.text_height - 10.0).abs() < 1e-6);
    // 导入后的文档通过事务继续编辑
    let mut imported_doc = imported.document;
    imported_doc
        .transact(|tx| {
            let id = tx.add_entity(Geometry::Text(Text::new(pt(0.0, 0.0), 2.0, "ok")), default)?;
            Ok(id)
        })
        .unwrap();
}

#[test]
fn imports_blocks_insert_and_mtext() {
    let dxf = "0\r\nSECTION\r\n2\r\nBLOCKS\r\n\
0\r\nBLOCK\r\n8\r\n0\r\n2\r\nTESTBLK\r\n70\r\n0\r\n10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n\
0\r\nLINE\r\n8\r\n0\r\n10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n11\r\n10\r\n21\r\n0\r\n31\r\n0\r\n\
0\r\nENDBLK\r\n0\r\nENDSEC\r\n\
0\r\nSECTION\r\n2\r\nENTITIES\r\n\
0\r\nINSERT\r\n5\r\n20\r\n8\r\n0\r\n2\r\nTESTBLK\r\n10\r\n100\r\n20\r\n50\r\n30\r\n0\r\n41\r\n1\r\n42\r\n1\r\n43\r\n1\r\n50\r\n0\r\n\
0\r\nMTEXT\r\n5\r\n21\r\n8\r\n0\r\n10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n40\r\n5\r\n1\r\n{\\fArial|b0;Hello}\\PWorld\r\n\
0\r\nENDSEC\r\n0\r\nEOF\r\n";
    let imported = import_dxf_str(dxf).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    assert!(imported.document.block_by_name("TESTBLK").is_some());
    let mut blocks = 0;
    let mut texts = 0;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            cad_core::Geometry::Block(block_ref) => {
                blocks += 1;
                assert_eq!(
                    block_ref.insertion_point().x.round() as i64,
                    100,
                    "insertion x"
                );
                assert_eq!(
                    block_ref.insertion_point().y.round() as i64,
                    50,
                    "insertion y"
                );
            }
            cad_core::Geometry::Text(text) => {
                texts += 1;
                assert_eq!(text.content, "Hello\nWorld");
                assert!((text.height - 5.0).abs() < 1e-9);
            }
            _ => {}
        }
    }
    assert_eq!(blocks, 1, "insert entity count");
    assert_eq!(texts, 1, "mtext entity count");
    assert_eq!(imported.document.entity_count(), 2);

    // 块定义展开后应落在插入点附近
    let bounds = imported
        .document
        .entities()
        .find_map(|(_, e)| imported.document.geometry_bounds(e.geometry()))
        .expect("bounds");
    assert!(bounds.min.x <= 101.0 && bounds.max.x >= 109.0, "{bounds:?}");
}

#[test]
fn imports_block_attribute_definitions_and_values() {
    let dxf = "0\r\nSECTION\r\n2\r\nBLOCKS\r\n\
0\r\nBLOCK\r\n8\r\n0\r\n2\r\nATBLK\r\n70\r\n0\r\n10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n\
0\r\nLINE\r\n8\r\n0\r\n10\r\n0\r\n20\r\n0\r\n30\r\n0\r\n11\r\n10\r\n21\r\n0\r\n31\r\n0\r\n\
0\r\nATTDEF\r\n8\r\n0\r\n10\r\n1\r\n20\r\n2\r\n30\r\n0\r\n40\r\n2.5\r\n1\r\nDefaultTitle\r\n3\r\nTitlePrompt\r\n2\r\nTITLE\r\n70\r\n0\r\n\
0\r\nENDBLK\r\n0\r\nENDSEC\r\n\
0\r\nSECTION\r\n2\r\nENTITIES\r\n\
0\r\nINSERT\r\n5\r\n30\r\n8\r\n0\r\n2\r\nATBLK\r\n66\r\n1\r\n10\r\n100\r\n20\r\n50\r\n30\r\n0\r\n\
0\r\nATTRIB\r\n8\r\n0\r\n10\r\n101\r\n20\r\n52\r\n30\r\n0\r\n40\r\n2.5\r\n1\r\nActualTitle\r\n2\r\nTITLE\r\n70\r\n0\r\n\
0\r\nSEQEND\r\n8\r\n0\r\n\
0\r\nENDSEC\r\n0\r\nEOF\r\n";
    let imported = import_dxf_str(dxf).unwrap();
    let definition = imported
        .document
        .block_by_name("ATBLK")
        .expect("block definition");
    assert_eq!(definition.attributes().len(), 1);
    let attr = &definition.attributes()[0];
    assert_eq!(attr.tag, "TITLE");
    assert_eq!(attr.prompt, "TitlePrompt");
    assert_eq!(attr.default_value, "DefaultTitle");
    assert!((attr.position.x - 1.0).abs() < 1e-9 && (attr.position.y - 2.0).abs() < 1e-9);
    assert!(attr.visible);
    let mut found = false;
    for (_, entity) in imported.document.entities() {
        if let cad_core::Geometry::Block(block_ref) = entity.geometry() {
            assert_eq!(block_ref.attribute_value("TITLE"), Some("ActualTitle"));
            found = true;
        }
    }
    assert!(found, "insert entity with attributes");
    // 展开后属性文字应位于插入点附近
    let flattened = imported
        .document
        .entities()
        .find_map(|(_, e)| {
            matches!(e.geometry(), cad_core::Geometry::Block(_))
                .then_some(imported.document.flatten_geometry(e.geometry()))
        })
        .unwrap();
    let attr_text = flattened
        .iter()
        .find_map(|g| match g {
            cad_core::Geometry::Text(t) => Some(t),
            _ => None,
        })
        .expect("attribute text");
    assert_eq!(attr_text.content, "ActualTitle");
    assert!((attr_text.position.x - 101.0).abs() < 1e-9);
    assert!((attr_text.position.y - 52.0).abs() < 1e-9);
}
