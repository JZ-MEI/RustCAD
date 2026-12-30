//! DXF 兼容性矩阵回归样本测试。
//!
//! 样例位于 `tests/fixtures/dxf/`，覆盖主流 CAD 常见输出特征：
//! - `ac1009_r12_basic.dxf`：R12 / AC1009 基础实体、图层、线型
//! - `ac1015_lwpolyline_mtext.dxf`：R2000 / AC1015 LWPOLYLINE（含 bulge）、MTEXT 格式码、实体样式与线宽
//! - `blocks_attdef_attrib.dxf`：块定义、ATTDEF 属性定义、INSERT 与 ATTRIB 属性值
//! - `unsupported_hatch_dimension_ellipse.dxf`：当前不支持的 HATCH / DIMENSION / ELLIPSE（必须告警而非静默丢失）

use cad_core::{Color, Geometry, LineType};
use cad_io::{export_dxf_string, import_dxf_str};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn fixture_ac1009_r12_basic_imports() {
    let dxf = include_str!("fixtures/dxf/ac1009_r12_basic.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let doc = &imported.document;
    assert_eq!(doc.entity_count(), 6);
    assert_eq!(doc.layer_count(), 2);

    let walls = doc.layer(doc.layer_by_name("WALLS").unwrap()).unwrap();
    assert_eq!(walls.color(), Color::rgb(255, 0, 0));
    assert_eq!(walls.linetype(), LineType::Continuous);

    let mut lines = 0;
    let mut circles = 0;
    let mut arcs = 0;
    let mut texts = 0;
    let mut points = 0;
    let mut polylines = 0;
    for (_, entity) in doc.entities() {
        match entity.geometry() {
            Geometry::Line(seg) => {
                lines += 1;
                assert!(close(seg.start.x, 0.0) && close(seg.start.y, 0.0));
                assert!(close(seg.end.x, 100.0) && close(seg.end.y, 0.0));
            }
            Geometry::Circle(c) => {
                circles += 1;
                assert!(close(c.radius(), 8.0));
            }
            Geometry::Arc(a) => {
                arcs += 1;
                assert!(close(a.radius(), 5.0));
            }
            Geometry::Text(t) => {
                texts += 1;
                assert_eq!(t.content, "R12 Text");
                assert!(close(t.height, 2.5));
            }
            Geometry::Point(p) => {
                points += 1;
                assert!(close(p.x, 1.0) && close(p.y, 2.0));
            }
            Geometry::Polyline(p) => {
                polylines += 1;
                assert!(p.closed);
                assert_eq!(p.point_count(), 3);
            }
            other => panic!("unexpected geometry: {other:?}"),
        }
    }
    assert_eq!(
        (lines, circles, arcs, texts, points, polylines),
        (1, 1, 1, 1, 1, 1)
    );
}

#[test]
fn fixture_ac1015_lwpolyline_mtext_and_styles_import() {
    let dxf = include_str!("fixtures/dxf/ac1015_lwpolyline_mtext.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    let doc = &imported.document;
    assert_eq!(doc.entity_count(), 3);
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("bulge")),
        "bulge should be reported: {:?}",
        imported.warnings
    );
    let walls = doc.layer(doc.layer_by_name("WALLS").unwrap()).unwrap();
    assert_eq!(walls.color(), Color::rgb(0, 0, 255));
    assert_eq!(walls.linetype(), LineType::Dashed);
    assert!(close(walls.lineweight() as f64, 0.5));

    let mut saw_dashed_style = false;
    let mut saw_mtext = false;
    let mut saw_polyline = false;
    for (_, entity) in doc.entities() {
        match entity.geometry() {
            Geometry::Polyline(polyline) => {
                saw_polyline = true;
                assert!(polyline.closed);
                assert_eq!(polyline.point_count(), 4);
            }
            Geometry::Text(text) if text.content == "Hello\nWorld" => {
                saw_mtext = true;
            }
            Geometry::Line(segment) => {
                let style = entity.style();
                assert_eq!(style.color, Some(Color::rgb(0, 255, 0)));
                assert_eq!(style.linetype, Some(LineType::Dashed));
                assert_eq!(style.lineweight, Some(0.35));
                assert!(close(segment.end.x, 40.0));
                saw_dashed_style = true;
            }
            other => panic!("unexpected geometry: {other:?}"),
        }
    }
    assert!(saw_polyline && saw_mtext && saw_dashed_style);
}

#[test]
fn fixture_blocks_attdef_attrib_imports() {
    let dxf = include_str!("fixtures/dxf/blocks_attdef_attrib.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let definition = imported.document.block_by_name("ATBLK").unwrap();
    assert_eq!(definition.attributes().len(), 1);
    let attr = &definition.attributes()[0];
    assert_eq!(attr.tag, "TITLE");
    assert_eq!(attr.prompt, "TitlePrompt");
    assert_eq!(attr.default_value, "DefaultTitle");
    let insert = imported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(block) => Some(block),
            _ => None,
        })
        .expect("insert block");
    assert_eq!(insert.attribute_value("TITLE"), Some("ActualTitle"));
}

#[test]
fn fixture_unsupported_entities_warn_and_keep_supported_ones() {
    let dxf = include_str!("fixtures/dxf/unsupported_hatch_dimension_ellipse.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    assert_eq!(
        imported.document.entity_count(),
        1,
        "only LINE should be imported"
    );
    let joined = imported.warnings.join("\n");
    assert!(joined.contains("HATCH"), "{joined}");
    assert!(joined.contains("DIMENSION"), "{joined}");
    // ELLIPSE 当前归入“其他实体”告警；兼容性矩阵中明确列为不支持
    assert!(
        joined.contains("其他实体") || joined.contains("ELLIPSE"),
        "{joined}"
    );
}

#[test]
fn fixture_insert_edge_cases_warn_clearly() {
    let dxf = include_str!("fixtures/dxf/insert_edge_cases.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    let joined = imported.warnings.join("\n");
    assert!(joined.contains("嵌套 INSERT"), "{joined}");
    assert!(joined.contains("非等比缩放"), "{joined}");
    assert!(joined.contains("缺少块定义"), "{joined}");
    assert!(joined.contains("外部参照"), "{joined}");
    assert!(joined.contains("不在支持范围"), "{joined}");
    // 正常 NESTED 块的普通 LINE 组件仍应被导入为一个块参照；非等比/缺失块不产生实体
    let blocks: Vec<_> = imported
        .document
        .entities()
        .filter_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(block) => Some(block),
            _ => None,
        })
        .collect();
    assert_eq!(blocks.len(), 1);
    // 外部参照块不应创建块定义
    assert!(imported.document.block_by_name("XREFB").is_none());
}

#[test]
fn export_matrix_flattens_complex_geometry_to_r12_primitives() {
    let mut doc = cad_core::Document::new();
    let layer = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Text(cad_core::Text::new(cad_core::pt(0.0, 0.0), 2.5, "matrix")),
            layer,
        )?;
        tx.add_entity(
            Geometry::Ellipse(
                cad_core::Ellipse::new(cad_core::pt(20.0, 20.0), 10.0, 5.0, 0.0).unwrap(),
            ),
            layer,
        )?;
        tx.add_entity(
            Geometry::Spline(cad_core::Spline::new(
                vec![
                    cad_core::pt(50.0, 0.0),
                    cad_core::pt(55.0, 5.0),
                    cad_core::pt(60.0, 0.0),
                ],
                false,
            )),
            layer,
        )?;
        tx.add_entity(
            Geometry::Hatch(cad_core::Hatch {
                boundary: vec![
                    cad_core::pt(0.0, 30.0),
                    cad_core::pt(10.0, 30.0),
                    cad_core::pt(10.0, 40.0),
                    cad_core::pt(0.0, 40.0),
                ],
                angle: 0.0,
                spacing: 2.0,
                double: false,
                pattern: "ANSI31".to_string(),
                islands: Vec::new(),
                island_mode: cad_core::IslandMode::Normal,
            }),
            layer,
        )
    })
    .unwrap();
    let export = export_dxf_string(&doc);
    assert!(export.text.contains("AC1009"));
    assert!(export.text.contains("TEXT"));
    assert!(export.text.contains("POLYLINE"));
    assert!(export.text.contains("LINE"));
    // R12 导出为平面图元，不写出 ELLIPSE/SPLINE/HATCH 实体
    assert!(!export.text.contains("\r\nELLIPSE\r\n"));
    assert!(!export.text.contains("\r\nSPLINE\r\n"));
    assert!(!export.text.contains("\r\nHATCH\r\n"));
    let reimported = import_dxf_str(&export.text).unwrap();
    assert!(reimported.document.entity_count() > 0);
    assert!(
        !reimported
            .warnings
            .iter()
            .any(|warning| warning.contains("HATCH") || warning.contains("ELLIPSE")),
        "flattened export should import cleanly: {:?}",
        reimported.warnings
    );
}
