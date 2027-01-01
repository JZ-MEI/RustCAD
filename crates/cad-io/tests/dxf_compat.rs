//! DXF 兼容性矩阵回归样本测试。
//!
//! 样例位于 `tests/fixtures/dxf/`，覆盖主流 CAD 常见输出特征：
//! - `ac1009_r12_basic.dxf`：R12 / AC1009 基础实体、图层、线型
//! - `ac1015_lwpolyline_mtext.dxf`：R2000 / AC1015 LWPOLYLINE（含 bulge 离散）、MTEXT 格式码、实体样式与线宽
//! - `blocks_attdef_attrib.dxf`：块定义、ATTDEF 属性定义、INSERT 与 ATTRIB 属性值
//! - `hatch_dimension_ellipse.dxf`：HATCH（SOLID）/ DIMENSION / ELLIPSE 导入回归
//! - `gbk_text.dxf`：旧代码页（ANSI_936/GBK）中文与 `%%c` 控制码解码
//! - `mleader_acad_table.dxf`：MLEADER 与 ACAD_TABLE（内嵌显示块）导入

use cad_core::{Color, Geometry, LineType};
use cad_io::{export_dxf_string, import_dxf_bytes, import_dxf_str};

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
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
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
                // bulge 圆弧段已离散为多段线折点
                assert!(polyline.point_count() > 4);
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
fn fixture_hatch_dimension_ellipse_import() {
    let dxf = include_str!("fixtures/dxf/hatch_dimension_ellipse.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    assert_eq!(
        imported.document.entity_count(),
        4,
        "LINE / HATCH / DIMENSION / ELLIPSE should all be imported; warnings: {:?}",
        imported.warnings
    );
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let mut line = 0;
    let mut hatch = 0;
    let mut dimension = 0;
    let mut ellipse = 0;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Line(_) => line += 1,
            Geometry::Hatch(_) => hatch += 1,
            Geometry::Dimension(_) => dimension += 1,
            Geometry::Ellipse(_) => ellipse += 1,
            other => panic!("unexpected geometry: {other:?}"),
        }
    }
    assert_eq!((line, hatch, dimension, ellipse), (1, 1, 1, 1));
}

#[test]
fn fixture_insert_edge_cases_import() {
    let dxf = include_str!("fixtures/dxf/insert_edge_cases.dxf");
    let imported = import_dxf_str(dxf).unwrap();
    let joined = imported.warnings.join("\n");
    // 嵌套 INSERT 与非等比缩放已支持，不再告警
    assert!(!joined.contains("嵌套 INSERT"), "{joined}");
    assert!(!joined.contains("非等比缩放"), "{joined}");
    assert!(joined.contains("缺少块定义"), "{joined}");
    assert!(joined.contains("外部参照"), "{joined}");
    assert!(joined.contains("ZIGZAG"), "{joined}");
    let definition = imported
        .document
        .block_by_name("NESTED")
        .expect("nested block definition");
    assert!(
        definition
            .components()
            .iter()
            .any(|component| matches!(component.geometry, Geometry::Block(_)))
    );
    // 顶层 NESTED 块参照保留为块；非等比 BASE 被烘焙为展开的 LINE 实体
    let blocks: Vec<_> = imported
        .document
        .entities()
        .filter_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(block) => Some(block),
            _ => None,
        })
        .collect();
    assert_eq!(blocks.len(), 1);
    let baked_line = imported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Line(segment) if (segment.start.x - 50.0).abs() < 1e-6 => Some(*segment),
            _ => None,
        })
        .expect("non-uniform insert should bake BASE line at x=50..60");
    assert!((baked_line.end.x - 60.0).abs() < 1e-6);
    // 外部参照未解析时创建占位块与 XrefRecord，供应用内重新绑定
    let placeholder = imported
        .document
        .block_by_name("XREFB")
        .expect("placeholder xref block");
    assert!(!placeholder.components().is_empty());
    assert!(
        imported
            .document
            .xrefs()
            .iter()
            .any(|record| record.name == "XREFB")
    );
    assert!(joined.contains("占位块"), "{joined}");
}

#[test]
fn export_matrix_flattens_complex_geometry_to_primitives() {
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
    assert!(export.text.contains("AC1015"));
    assert!(export.text.contains("TEXT"));
    // 原生写出 ELLIPSE / SPLINE / HATCH 与完整表结构
    assert!(export.text.contains("ELLIPSE"));
    assert!(export.text.contains("SPLINE"));
    assert!(export.text.contains("HATCH"));
    assert!(export.text.contains("DIMSTYLE"));
    assert!(export.text.contains("STYLE"));
    assert!(export.text.contains("VPORT"));
    assert!(export.text.contains("APPID"));
    assert!(export.text.contains("OBJECTS"));
    let reimported = import_dxf_str(&export.text).unwrap();
    assert!(
        reimported.warnings.is_empty(),
        "native export should import cleanly: {:?}",
        reimported.warnings
    );
    let mut ellipse = 0;
    let mut spline = 0;
    let mut hatch = 0;
    let mut text = 0;
    for (_, entity) in reimported.document.entities() {
        match entity.geometry() {
            Geometry::Ellipse(_) => ellipse += 1,
            Geometry::Spline(_) => spline += 1,
            Geometry::Hatch(_) => hatch += 1,
            Geometry::Text(_) => text += 1,
            _ => {}
        }
    }
    assert_eq!((ellipse, spline, hatch, text), (1, 1, 1, 1));
}

#[test]
fn fixture_gbk_text_decodes_legacy_code_page() {
    let imported = import_dxf_bytes(include_bytes!("fixtures/dxf/gbk_text.dxf")).unwrap();
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("GBK")),
        "warnings: {:?}",
        imported.warnings
    );
    let mut texts: Vec<String> = imported
        .document
        .entities()
        .filter_map(|(_, entity)| match entity.geometry() {
            Geometry::Text(text) => Some(text.content.clone()),
            _ => None,
        })
        .collect();
    texts.sort();
    assert_eq!(texts, vec!["中文标注", "直径Ø100"]);
}

#[test]
fn fixture_mleader_and_acad_table_import() {
    let imported = import_dxf_str(include_str!("fixtures/dxf/mleader_acad_table.dxf")).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    let mut leaders = 0;
    let mut texts = 0;
    let mut table_blocks = 0;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Leader(leader) => {
                leaders += 1;
                assert_eq!(leader.points.len(), 3);
            }
            Geometry::Text(text) => {
                texts += 1;
                assert_eq!(text.content, "Hello\nWorld");
            }
            Geometry::Block(_) => {
                table_blocks += 1;
                let flattened = imported.document.flatten_geometry(entity.geometry());
                assert!(
                    flattened
                        .iter()
                        .any(|geometry| matches!(geometry, Geometry::Line(_)))
                );
            }
            other => panic!("unexpected entity: {other:?}"),
        }
    }
    assert_eq!((leaders, texts, table_blocks), (1, 1, 1));
}
