//! DXF 增强能力测试：HATCH / DIMENSION / ELLIPSE / SPLINE / LEADER / IMAGE /
//! 嵌套 INSERT / XREF / R2000 导出（块、属性、线宽、透明度）。

use cad_core::{
    BlockAttributeValue, BlockComponent, BlockRef, Color, Dimension, DimensionKind, DimensionStyle,
    Ellipse, EntityStyle, Geometry, Hatch, IslandMode, LengthUnit, LineType, LinearAxis,
    NamedDimensionStyle, OrdinateAxis, Spline, TextStyle, Transform2, UnitSettings, pt, vec2,
};
use cad_io::{export_dxf_string, import_dxf_bytes, import_dxf_file, import_dxf_str};
use std::path::PathBuf;

fn dxf(pairs: &[(i32, &str)]) -> String {
    let mut out = String::new();
    for (code, value) in pairs {
        out.push_str(&format!("{code}\n{value}\n"));
    }
    out
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * (1.0 + a.abs().max(b.abs()))
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rustcad-dxf-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn raw_hatch_pattern_and_solid_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "HATCH"),
        (5, "A1"),
        (8, "0"),
        (2, "ANSI31"),
        (70, "0"),
        (71, "0"),
        (91, "2"),
        // 外边界：polyline 路径（带闭合标志）
        (92, "3"),
        (72, "0"),
        (73, "1"),
        (93, "4"),
        (10, "0"),
        (20, "0"),
        (10, "10"),
        (20, "0"),
        (10, "10"),
        (20, "10"),
        (10, "0"),
        (20, "10"),
        // 孤岛：内部矩形
        (92, "2"),
        (72, "0"),
        (73, "1"),
        (93, "4"),
        (10, "4"),
        (20, "4"),
        (10, "6"),
        (20, "4"),
        (10, "6"),
        (20, "6"),
        (10, "4"),
        (20, "6"),
        (75, "0"),
        (76, "1"),
        (52, "0"),
        (41, "1"),
        (77, "0"),
        (78, "1"),
        (53, "45"),
        (43, "0"),
        (44, "0"),
        (45, "0"),
        (46, "3.175"),
        (79, "0"),
        (98, "1"),
        (10, "5"),
        (20, "5"),
        // 实体填充：edge 路径（4 条线边）
        (0, "HATCH"),
        (5, "A2"),
        (8, "0"),
        (2, "SOLID"),
        (70, "1"),
        (71, "0"),
        (91, "1"),
        (92, "1"),
        (93, "4"),
        (72, "1"),
        (10, "20"),
        (20, "20"),
        (11, "30"),
        (21, "20"),
        (72, "1"),
        (10, "30"),
        (20, "20"),
        (11, "30"),
        (21, "30"),
        (72, "1"),
        (10, "30"),
        (20, "30"),
        (11, "20"),
        (21, "30"),
        (72, "1"),
        (10, "20"),
        (20, "30"),
        (11, "20"),
        (21, "20"),
        (75, "0"),
        (76, "1"),
        (52, "0"),
        (41, "1"),
        (77, "0"),
        (78, "0"),
        (98, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    let hatches: Vec<_> = imported
        .document
        .entities()
        .filter_map(|(_, entity)| match entity.geometry() {
            Geometry::Hatch(hatch) => Some(hatch.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(hatches.len(), 2, "warnings: {:?}", imported.warnings);
    let pattern = &hatches[0];
    assert_eq!(pattern.pattern, "ANSI31");
    assert_eq!(pattern.boundary.len(), 4);
    assert_eq!(pattern.islands.len(), 1);
    assert!(pattern.islands[0].len() == 4);
    assert!(close(pattern.spacing, 3.175));
    assert!(!pattern.segments().is_empty());
    let solid = &hatches[1];
    assert!(solid.is_solid_fill());
    assert_eq!(solid.pattern, "SOLID");
    assert_eq!(solid.boundary.len(), 4);
    assert!(solid.spacing > 0.0);
    assert!(solid.segments().is_empty());
}

#[test]
fn raw_dimensions_import_without_subclass_markers() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "DIMSTYLE"),
        (5, "10"),
        (70, "1"),
        (0, "DIMSTYLE"),
        (2, "STANDARD"),
        (140, "2.5"),
        (41, "1.5"),
        (42, "1.0"),
        (44, "2.0"),
        (271, "2"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        // 线性（水平）标注
        (0, "DIMENSION"),
        (5, "D1"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "0"),
        (10, "5"),
        (20, "10"),
        (11, "5"),
        (20, "12"),
        (13, "0"),
        (23, "0"),
        (14, "10"),
        (24, "0"),
        (50, "0"),
        // 对齐标注
        (0, "DIMENSION"),
        (5, "D2"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "1"),
        (10, "0"),
        (20, "5"),
        (11, "0"),
        (21, "6"),
        (13, "0"),
        (23, "0"),
        (14, "3"),
        (24, "4"),
        (50, "53.13"),
        // 半径标注
        (0, "DIMENSION"),
        (5, "D3"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "4"),
        (10, "20"),
        (20, "10"),
        (15, "25"),
        (25, "10"),
        (11, "26"),
        (21, "12"),
        // 直径标注
        (0, "DIMENSION"),
        (5, "D4"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "3"),
        (10, "40"),
        (20, "10"),
        (15, "43"),
        (25, "10"),
        (11, "44"),
        (21, "12"),
        // 三点角度标注
        (0, "DIMENSION"),
        (5, "D5"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "5"),
        (10, "65"),
        (20, "2"),
        (13, "70"),
        (23, "0"),
        (14, "60"),
        (24, "10"),
        (15, "60"),
        (25, "0"),
        (16, "65"),
        (26, "2"),
        // 坐标标注（X 型）
        (0, "DIMENSION"),
        (5, "D6"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "70"),
        (13, "100"),
        (23, "20"),
        (14, "110"),
        (24, "20"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    let dims: Vec<_> = imported
        .document
        .entities()
        .filter_map(|(_, entity)| match entity.geometry() {
            Geometry::Dimension(dimension) => Some(dimension.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(dims.len(), 6, "warnings: {:?}", imported.warnings);
    assert!(matches!(
        dims[0].kind,
        DimensionKind::Linear {
            axis: LinearAxis::Horizontal,
            ..
        }
    ));
    assert!(
        close(dims[0].style.text_height, 2.5),
        "dimstyle text height preserved"
    );
    assert!(close(dims[0].style.arrow_size, 1.5));
    assert!(matches!(dims[0].value(), v if close(v, 10.0)));
    assert!(matches!(
        dims[1].kind,
        DimensionKind::Linear {
            axis: LinearAxis::Aligned,
            ..
        }
    ));
    assert!(close(dims[1].value(), 5.0));
    assert!(matches!(dims[2].kind, DimensionKind::Radial { .. }));
    assert!(close(dims[2].value(), 5.0));
    assert!(matches!(dims[3].kind, DimensionKind::Diameter { .. }));
    assert!(close(dims[3].value(), 6.0));
    assert!(matches!(dims[4].kind, DimensionKind::Angular { .. }));
    assert!(matches!(
        dims[5].kind,
        DimensionKind::Ordinate {
            axis: OrdinateAxis::X,
            ..
        }
    ));
    assert!(close(dims[5].value(), 100.0));
}

#[test]
fn ellipse_spline_and_leader_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "ENTITIES"),
        // 完整椭圆（长轴 (10,0)，短轴比 0.5）
        (0, "ELLIPSE"),
        (5, "E1"),
        (8, "0"),
        (10, "50"),
        (20, "50"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (40, "0.5"),
        (41, "0"),
        (42, "6.283185307179586"),
        // 部分椭圆（四分之一）
        (0, "ELLIPSE"),
        (5, "E2"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "5"),
        (21, "0"),
        (31, "0"),
        (40, "0.5"),
        (41, "0"),
        (42, "1.5707963267948966"),
        // NURBS 样条（4 控制点，3 次，clamped 节点）
        (0, "SPLINE"),
        (5, "C1"),
        (8, "0"),
        (70, "8"),
        (71, "3"),
        (72, "8"),
        (73, "4"),
        (74, "0"),
        (40, "0"),
        (40, "0"),
        (40, "0"),
        (40, "0"),
        (40, "1"),
        (40, "1"),
        (40, "1"),
        (40, "1"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (10, "2"),
        (20, "3"),
        (30, "0"),
        (10, "4"),
        (20, "3"),
        (30, "0"),
        (10, "6"),
        (20, "0"),
        (30, "0"),
        // LEADER（无文字）
        (0, "LEADER"),
        (5, "D1"),
        (8, "0"),
        (3, "STANDARD"),
        (71, "1"),
        (72, "0"),
        (73, "0"),
        (75, "0"),
        (40, "3.5"),
        (76, "3"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (10, "5"),
        (20, "5"),
        (30, "0"),
        (10, "10"),
        (20, "5"),
        (30, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    let mut ellipse_full = None;
    let mut partial_polyline = None;
    let mut spline_seen = None;
    let mut leader_seen = None;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Ellipse(ellipse)
                if close(ellipse.center().x, 50.0) && close(ellipse.center().y, 50.0) =>
            {
                ellipse_full = Some(*ellipse);
            }
            Geometry::Polyline(polyline) => partial_polyline = Some(polyline.clone()),
            Geometry::Spline(spline) => spline_seen = Some(spline.clone()),
            Geometry::Leader(leader) => leader_seen = Some(leader.clone()),
            _ => {}
        }
    }
    let ellipse = ellipse_full.expect("full ellipse should stay Ellipse");
    assert!(close(ellipse.rx(), 10.0));
    assert!(close(ellipse.ry(), 5.0));
    assert!(close(ellipse.rotation(), 0.0));

    let partial = partial_polyline.expect("partial ellipse should become Polyline");
    assert!(partial.point_count() >= 8);
    assert!(!partial.closed);
    assert!(close(partial.points[0].x, 5.0) && close(partial.points[0].y, 0.0));
    let last = *partial.points.last().unwrap();
    assert!(close(last.x, 0.0) && close(last.y, 2.5));

    let spline = spline_seen.expect("spline should be imported");
    assert!(spline.points.len() >= 8);
    assert!(close(spline.points[0].x, 0.0) && close(spline.points[0].y, 0.0));
    let spline_last = *spline.points.last().unwrap();
    assert!(close(spline_last.x, 6.0) && close(spline_last.y, 0.0));

    let leader = leader_seen.expect("leader should be imported");
    assert_eq!(leader.points.len(), 3);
    assert!(close(leader.text_height, 3.5));
    assert!(leader.text.is_empty());
}

#[test]
fn image_import_resolves_relative_path() {
    let dir = temp_dir("image");
    std::fs::write(dir.join("plan.png"), b"not-a-real-png").unwrap();
    let text = dxf(&[
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1015"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "OBJECTS"),
        (0, "IMAGEDEF"),
        (5, "3A"),
        (100, "AcDbRasterImageDef"),
        (1, "plan.png"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "IMAGE"),
        (5, "40"),
        (8, "0"),
        (10, "100"),
        (20, "200"),
        (30, "0"),
        (11, "0.5"),
        (21, "0"),
        (31, "0"),
        (12, "0"),
        (22, "0.5"),
        (32, "0"),
        (13, "200"),
        (23, "100"),
        (340, "3A"),
        (283, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let dxf_path = dir.join("main.dxf");
    std::fs::write(&dxf_path, text).unwrap();
    let imported = import_dxf_file(&dxf_path).unwrap();
    let image = imported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Image(image) => Some(image.clone()),
            _ => None,
        })
        .expect("image entity");
    assert!(image.path.ends_with("plan.png"), "path = {}", image.path);
    assert!(PathBuf::from(&image.path).is_file());
    assert!(close(image.insertion.x, 100.0) && close(image.insertion.y, 200.0));
    assert!(close(image.width, 100.0) && close(image.height, 50.0));
    assert!(close(image.rotation, 0.0));
    assert!(!imported.warnings.iter().any(|w| w.contains("不存在")));

    // 缺失图像文件应告警但仍保留 IMAGE 实体
    std::fs::remove_file(dir.join("plan.png")).unwrap();
    let missing = import_dxf_file(&dxf_path).unwrap();
    assert!(
        missing
            .warnings
            .iter()
            .any(|w| w.contains("图像文件不存在"))
    );
    assert!(
        missing
            .document
            .entities()
            .any(|(_, e)| matches!(e.geometry(), Geometry::Image(_)))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_insert_and_non_uniform_insert_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        // 基础块：一条从 (0,0) 到 (10,0) 的线
        (0, "BLOCK"),
        (8, "0"),
        (2, "BASE"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        // 嵌套块：内部 INSERT BASE，位于 (1, 2)
        (0, "BLOCK"),
        (8, "0"),
        (2, "NESTED"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "INSERT"),
        (8, "0"),
        (2, "BASE"),
        (10, "1"),
        (20, "2"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        // 顶层嵌套 INSERT：平移 (100, 0) 并旋转 90°
        (0, "INSERT"),
        (5, "B1"),
        (8, "0"),
        (2, "NESTED"),
        (10, "100"),
        (20, "0"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "90"),
        // 非等比缩放 INSERT（sx=2, sy=1），应烘焙为展开几何
        (0, "INSERT"),
        (5, "B2"),
        (8, "0"),
        (2, "BASE"),
        (10, "0"),
        (20, "50"),
        (30, "0"),
        (41, "2"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(
        !imported
            .warnings
            .iter()
            .any(|w| w.contains("嵌套 INSERT") || w.contains("非等比缩放")),
        "warnings: {:?}",
        imported.warnings
    );
    let nested_block = imported.document.block_by_name("NESTED").unwrap();
    assert!(
        nested_block
            .components()
            .iter()
            .any(|component| matches!(component.geometry, Geometry::Block(_))),
        "nested block should keep nested block reference"
    );
    let mut refs = 0;
    let mut baked_lines = Vec::new();
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Block(_block_ref) => {
                refs += 1;
                let flattened = imported.document.flatten_geometry(entity.geometry());
                let bounds = flattened
                    .iter()
                    .filter_map(|geometry| geometry.bounding_box())
                    .fold(None::<cad_core::Aabb>, |acc, bbox| match acc {
                        Some(current) => Some(current.union(&bbox)),
                        None => Some(bbox),
                    })
                    .expect("flattened bounds");
                // NESTED 世界坐标：(1,2)-(11,2) 旋转 90° => (-2,1)-(-2,11)，平移到 (100,0) => x=98, y=1..11
                assert!(close(bounds.min.x, 98.0), "{bounds:?}");
                assert!(close(bounds.max.x, 98.0), "{bounds:?}");
                assert!(close(bounds.min.y, 1.0), "{bounds:?}");
                assert!(close(bounds.max.y, 11.0), "{bounds:?}");
            }
            Geometry::Line(segment) => baked_lines.push(*segment),
            other => panic!("unexpected geometry: {other:?}"),
        }
    }
    assert_eq!(refs, 1);
    assert_eq!(baked_lines.len(), 1);
    assert!(close(baked_lines[0].start.x, 0.0) && close(baked_lines[0].start.y, 50.0));
    assert!(close(baked_lines[0].end.x, 20.0) && close(baked_lines[0].end.y, 50.0));
}

#[test]
fn xref_dxf_loads_relative_external_file() {
    let dir = temp_dir("xref");
    let external = dxf(&[
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    std::fs::write(dir.join("external.dxf"), external).unwrap();
    let main = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "XREF1"),
        (70, "4"),
        (1, "external.dxf"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "INSERT"),
        (5, "E1"),
        (8, "0"),
        (2, "XREF1"),
        (10, "100"),
        (20, "0"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let main_path = dir.join("main.dxf");
    std::fs::write(&main_path, main).unwrap();
    let imported = import_dxf_file(&main_path).unwrap();
    assert!(
        !imported
            .warnings
            .iter()
            .any(|w| w.contains("未加载") || w.contains("不存在")),
        "warnings: {:?}",
        imported.warnings
    );
    let definition = imported
        .document
        .block_by_name("XREF1")
        .expect("xref block definition");
    assert_eq!(imported.document.xrefs().len(), 1);
    let xref = &imported.document.xrefs()[0];
    assert_eq!(xref.name, "XREF1");
    assert_eq!(xref.block, definition.persistent_id());
    assert!(PathBuf::from(&xref.path).ends_with("external.dxf"));
    let insert = imported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(block_ref) => Some((entity, block_ref.clone())),
            _ => None,
        })
        .expect("insert");
    let flattened = imported.document.flatten_geometry(insert.0.geometry());
    assert!(flattened.iter().any(|geometry| matches!(
        geometry,
        Geometry::Line(segment)
            if close(segment.start.x, 100.0) && close(segment.end.x, 110.0)
    )));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_r2000_writes_blocks_attributes_lineweight_and_transparency() {
    let mut doc = cad_core::Document::new();
    let walls = doc
        .transact(|tx| {
            let walls = tx.add_layer("Walls", Color::rgb(255, 0, 0))?;
            tx.set_layer_lineweight(walls, 0.35)?;
            Ok(walls)
        })
        .unwrap();
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition_with_attributes(
                "TAG",
                cad_core::pt(0.0, 0.0),
                vec![BlockComponent {
                    layer_name: "0".to_string(),
                    style: EntityStyle::default(),
                    geometry: Geometry::Line(cad_core::Segment::new(
                        cad_core::pt(0.0, 0.0),
                        cad_core::pt(10.0, 0.0),
                    )),
                }],
                vec![cad_core::AttributeDefinition {
                    tag: "TITLE".to_string(),
                    prompt: "Title".to_string(),
                    default_value: "Default".to_string(),
                    position: cad_core::pt(1.0, 2.0),
                    height: 2.5,
                    visible: true,
                }],
            )
        })
        .unwrap();
    doc.transact(|tx| {
        let transform = Transform2::scaling(2.0, 2.0)
            .then(&Transform2::rotation(std::f64::consts::FRAC_PI_2))
            .then(&Transform2::translation(vec2(100.0, 50.0)));
        tx.add_entity(
            Geometry::Block(BlockRef {
                block: block_uuid,
                transform,
                attributes: vec![BlockAttributeValue {
                    tag: "TITLE".to_string(),
                    value: "Hello".to_string(),
                }],
            }),
            walls,
        )?;
        let line_id = tx.add_entity(
            Geometry::Line(cad_core::Segment::new(
                cad_core::pt(0.0, 0.0),
                cad_core::pt(5.0, 5.0),
            )),
            walls,
        )?;
        tx.set_entity_style(
            line_id,
            EntityStyle {
                color: Some(Color::rgb(12, 34, 56)),
                linetype: Some(LineType::Dashed),
                lineweight: Some(0.7),
                transparency: Some(0.4),
            },
        )?;
        Ok(())
    })
    .unwrap();

    let export = export_dxf_string(&doc);
    let text = &export.text;
    assert!(text.contains("AC1015"));
    assert!(text.contains("\nBLOCKS\n") || text.contains("\r\nBLOCKS\r\n"));
    assert!(text.contains("TAG"));
    assert!(text.contains("ATTDEF"));
    assert!(text.contains("INSERT"));
    assert!(text.contains("ATTRIB"));
    assert!(text.contains("Hello"));
    assert!(text.contains("370"));
    assert!(text.contains("440"));

    let imported = import_dxf_str(text).unwrap();
    let imported_doc = &imported.document;
    let definition = imported_doc
        .block_by_name("TAG")
        .expect("block definition reimported");
    assert_eq!(definition.components().len(), 1);
    assert_eq!(definition.attributes().len(), 1);
    assert_eq!(definition.attributes()[0].tag, "TITLE");
    let block_ref = imported_doc
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(block_ref) => Some(block_ref.clone()),
            _ => None,
        })
        .expect("insert reimported");
    assert_eq!(block_ref.attribute_value("TITLE"), Some("Hello"));
    let origin = block_ref.insertion_point();
    assert!(
        close(origin.x, 100.0) && close(origin.y, 50.0),
        "{origin:?}"
    );
    let axis_x = block_ref.transform.transform_vector(vec2(1.0, 0.0));
    assert!(close(axis_x.x, 0.0) && close(axis_x.y, 2.0), "{axis_x:?}");
    let flattened = imported_doc.flatten_geometry(
        imported_doc
            .entities()
            .find_map(|(_, e)| matches!(e.geometry(), Geometry::Block(_)).then_some(e.geometry()))
            .unwrap(),
    );
    assert!(flattened.iter().any(|geometry| match geometry {
        Geometry::Text(text) => text.content == "Hello",
        _ => false,
    }));
    let styled_line = imported_doc
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Line(segment) if close(segment.end.x, 5.0) => Some(entity.style()),
            _ => None,
        })
        .expect("line reimported");
    assert_eq!(styled_line.color, Some(Color::rgb(12, 34, 56)));
    assert_eq!(styled_line.linetype, Some(LineType::Dashed));
    assert_eq!(styled_line.lineweight, Some(0.7));
    let transparency = styled_line.transparency.expect("transparency preserved");
    assert!(
        (transparency - 0.4).abs() <= 1.0 / 255.0 + 1e-3,
        "{transparency}"
    );
    let walls_layer = imported_doc
        .layer(imported_doc.layer_by_name("Walls").unwrap())
        .unwrap();
    assert!(close(f64::from(walls_layer.lineweight()), 0.35));
}

#[test]
fn raw_hatch_and_dimension_inside_block_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "HB"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "HATCH"),
        (5, "A1"),
        (8, "0"),
        (2, "ANSI31"),
        (70, "0"),
        (71, "0"),
        (91, "1"),
        (92, "3"),
        (72, "0"),
        (73, "1"),
        (93, "4"),
        (10, "0"),
        (20, "0"),
        (10, "10"),
        (20, "0"),
        (10, "10"),
        (20, "10"),
        (10, "0"),
        (20, "10"),
        (75, "0"),
        (76, "1"),
        (52, "0"),
        (41, "1"),
        (77, "0"),
        (78, "1"),
        (53, "45"),
        (43, "0"),
        (44, "0"),
        (45, "0"),
        (46, "3.175"),
        (79, "0"),
        (98, "0"),
        (0, "DIMENSION"),
        (5, "A2"),
        (8, "0"),
        (3, "STANDARD"),
        (70, "0"),
        (10, "0"),
        (20, "5"),
        (13, "0"),
        (23, "0"),
        (14, "10"),
        (24, "0"),
        (50, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "INSERT"),
        (5, "B1"),
        (8, "0"),
        (2, "HB"),
        (10, "100"),
        (20, "0"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let definition = imported.document.block_by_name("HB").expect("block");
    let hatch = definition
        .components()
        .iter()
        .find_map(|component| match component.geometry {
            Geometry::Hatch(ref hatch) => Some(hatch.clone()),
            _ => None,
        })
        .expect("hatch in block");
    assert_eq!(hatch.pattern, "ANSI31");
    let dimension = definition
        .components()
        .iter()
        .find_map(|component| match component.geometry {
            Geometry::Dimension(ref dimension) => Some(dimension.clone()),
            _ => None,
        })
        .expect("dimension in block");
    assert!(close(dimension.value(), 10.0));
    let insert = imported
        .document
        .entities()
        .find(|(_, entity)| matches!(entity.geometry(), Geometry::Block(_)))
        .expect("insert");
    let flattened = imported.document.flatten_geometry(insert.1.geometry());
    assert!(
        flattened
            .iter()
            .any(|geometry| matches!(geometry, Geometry::Dimension(_)))
    );
    assert!(
        flattened
            .iter()
            .any(|geometry| matches!(geometry, Geometry::Hatch(_)))
    );
}

#[test]
fn native_export_roundtrip_ellipse_spline_hatch_dimension_styles() {
    let mut doc = cad_core::Document::new();
    let layer = doc.default_layer();
    doc.transact(|tx| {
        tx.set_units(UnitSettings {
            unit: LengthUnit::Centimeter,
            decimals: 2,
        })?;
        tx.save_text_style(TextStyle {
            name: "MyStyle".to_string(),
            font_family: "SimHei".to_string(),
            height: 0.0,
            width_factor: 0.8,
            oblique_angle: 10.0,
        })?;
        tx.save_dimension_style(NamedDimensionStyle {
            name: "MyDim".to_string(),
            style: DimensionStyle {
                text_height: 3.5,
                arrow_size: 2.0,
                extension_offset: 1.5,
                extension_overshoot: 2.5,
                decimal_places: 3,
            },
        })?;
        tx.set_current_text_style("MyStyle")?;
        tx.set_current_dimension_style("MyDim")?;
        Ok(())
    })
    .unwrap();
    let dim_style = DimensionStyle {
        text_height: 3.5,
        arrow_size: 2.0,
        extension_offset: 1.5,
        extension_overshoot: 2.5,
        decimal_places: 3,
    };
    let hatch_boundary = vec![pt(0.0, 30.0), pt(20.0, 30.0), pt(20.0, 50.0), pt(0.0, 50.0)];
    let island = vec![pt(5.0, 35.0), pt(10.0, 35.0), pt(10.0, 40.0), pt(5.0, 40.0)];
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Ellipse(Ellipse::new(pt(50.0, 50.0), 10.0, 5.0, 0.3).unwrap()),
            layer,
        )?;
        tx.add_entity(
            Geometry::Ellipse(Ellipse::new(pt(80.0, 50.0), 4.0, 8.0, 0.0).unwrap()),
            layer,
        )?;
        tx.add_entity(
            Geometry::Spline(Spline::new(
                vec![pt(0.0, 0.0), pt(5.0, 5.0), pt(10.0, 0.0)],
                false,
            )),
            layer,
        )?;
        tx.add_entity(
            Geometry::Hatch(Hatch {
                boundary: hatch_boundary.clone(),
                angle: 0.5,
                spacing: 4.0,
                double: false,
                pattern: "ANSI31".to_string(),
                islands: vec![island.clone()],
                island_mode: IslandMode::Normal,
            }),
            layer,
        )?;
        tx.add_entity(
            Geometry::Hatch(Hatch {
                boundary: vec![pt(0.0, 60.0), pt(10.0, 60.0), pt(10.0, 70.0), pt(0.0, 70.0)],
                angle: 0.0,
                spacing: 1.0,
                double: false,
                pattern: "SOLID".to_string(),
                islands: Vec::new(),
                island_mode: IslandMode::Outer,
            }),
            layer,
        )?;
        tx.add_entity(
            Geometry::Text(cad_core::Text::new(pt(0.0, -10.0), 2.5, "中文 Ø 100° ±")),
            layer,
        )?;
        for kind in [
            DimensionKind::Linear {
                p1: pt(0.0, 0.0),
                p2: pt(100.0, 0.0),
                line_point: pt(50.0, 20.0),
                axis: LinearAxis::Horizontal,
            },
            DimensionKind::Linear {
                p1: pt(0.0, 0.0),
                p2: pt(3.0, 4.0),
                line_point: pt(0.0, 5.0),
                axis: LinearAxis::Aligned,
            },
            DimensionKind::Angular {
                vertex: pt(0.0, 0.0),
                p1: pt(10.0, 0.0),
                p2: pt(0.0, 10.0),
                radius: 5.0,
            },
            DimensionKind::Radial {
                center: pt(20.0, 20.0),
                radius: 8.0,
                angle: 0.5,
            },
            DimensionKind::Diameter {
                center: pt(40.0, 20.0),
                radius: 4.0,
                angle: 1.0,
            },
            DimensionKind::Ordinate {
                point: pt(10.0, 20.0),
                leader_point: pt(15.0, 20.0),
                axis: OrdinateAxis::X,
            },
        ] {
            tx.add_entity(
                Geometry::Dimension(Dimension {
                    kind,
                    style: dim_style,
                    associations: Vec::new(),
                }),
                layer,
            )?;
        }
        Ok(())
    })
    .unwrap();

    let export = export_dxf_string(&doc);
    let text = &export.text;
    for marker in [
        "VPORT",
        "LTYPE",
        "LAYER",
        "STYLE",
        "VIEW",
        "UCS",
        "APPID",
        "DIMSTYLE",
        "BLOCK_RECORD",
        "OBJECTS",
        "ELLIPSE",
        "SPLINE",
        "HATCH",
        "DIMENSION",
        "MyStyle",
        "MyDim",
        "simhei.ttf",
    ] {
        assert!(text.contains(marker), "missing {marker}");
    }
    assert!(text.contains("$INSUNITS"));
    // 句柄图：owner 330、匿名标注块 *D、动态 $HANDSEED
    assert!(text.contains("\r\n330\r\n"));
    assert!(text.contains("*D1"));
    assert!(text.contains("$HANDSEED"));
    assert!(!text.contains("HANDSEED\r\n  5\r\nFFFF"));
    let handseed = text
        .split("$HANDSEED\r\n  5\r\n")
        .nth(1)
        .and_then(|rest| rest.split("\r\n").next())
        .expect("handseed value");
    let seed_value = u64::from_str_radix(handseed.trim(), 16).expect("hex handseed");
    assert!(seed_value > 0x100);

    let imported = import_dxf_str(text).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "roundtrip warnings: {:?}",
        imported.warnings
    );
    let imported_doc = &imported.document;
    assert_eq!(imported_doc.units().unit, LengthUnit::Centimeter);

    let mut ellipses = Vec::new();
    let mut splines = Vec::new();
    let mut hatches = Vec::new();
    let mut dimensions = Vec::new();
    let mut texts = Vec::new();
    for (_, entity) in imported_doc.entities() {
        match entity.geometry() {
            Geometry::Ellipse(ellipse) => ellipses.push(*ellipse),
            Geometry::Spline(spline) => splines.push(spline.clone()),
            Geometry::Hatch(hatch) => hatches.push(hatch.clone()),
            Geometry::Dimension(dimension) => dimensions.push(dimension.clone()),
            Geometry::Text(t) => texts.push(t.clone()),
            other => panic!("unexpected entity: {other:?}"),
        }
    }
    assert_eq!(ellipses.len(), 2);
    // 椭圆按几何参数还原（长轴/短轴可交换，旋转角相差 90° 视为同一椭圆）
    let ellipse_ok = |ellipse: &Ellipse, rx: f64, ry: f64, rot: f64| {
        let same_axes = (ellipse.rx() - rx).abs() < 1e-6 && (ellipse.ry() - ry).abs() < 1e-6;
        let swapped = (ellipse.rx() - ry).abs() < 1e-6 && (ellipse.ry() - rx).abs() < 1e-6;
        let same_rot = (ellipse.rotation() - rot).abs() < 1e-6;
        let swapped_rot = ((ellipse.rotation() - rot - std::f64::consts::FRAC_PI_2).abs() < 1e-6)
            || ((ellipse.rotation() - rot + std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        (same_axes && same_rot) || (swapped && swapped_rot)
    };
    assert!(ellipse_ok(&ellipses[0], 10.0, 5.0, 0.3));
    assert!(ellipse_ok(&ellipses[1], 4.0, 8.0, 0.0));

    assert_eq!(splines.len(), 1);
    assert_eq!(splines[0].points.len(), 3);
    assert!(close(splines[0].points[1].x, 5.0) && close(splines[0].points[1].y, 5.0));

    assert_eq!(hatches.len(), 2);
    let pattern = hatches
        .iter()
        .find(|hatch| hatch.pattern == "ANSI31")
        .expect("pattern hatch");
    assert_eq!(pattern.boundary.len(), 4);
    assert_eq!(pattern.islands.len(), 1);
    assert!(close(pattern.spacing, 4.0));
    assert!(close(pattern.angle, 0.5));
    let solid = hatches
        .iter()
        .find(|hatch| hatch.is_solid_fill())
        .expect("solid hatch");
    assert_eq!(solid.island_mode, IslandMode::Outer);
    assert_eq!(solid.boundary.len(), 4);

    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].content, "中文 Ø 100° ±");

    assert_eq!(dimensions.len(), 6);
    let values: Vec<f64> = dimensions
        .iter()
        .map(|dimension| dimension.value())
        .collect();
    for expected in [100.0, 5.0, 90.0, 8.0, 8.0, 10.0] {
        assert!(
            values.iter().any(|value| close(*value, expected)),
            "missing dimension value {expected}: {values:?}"
        );
    }
    assert!(
        dimensions
            .iter()
            .all(|dimension| dimension.style == dim_style)
    );

    let styles: Vec<&TextStyle> = imported_doc
        .text_styles()
        .iter()
        .filter(|style| style.name == "MyStyle")
        .collect();
    assert_eq!(styles.len(), 1);
    assert_eq!(styles[0].font_family, "SimHei");
    assert!(close(styles[0].width_factor, 0.8));
    assert!(close(styles[0].oblique_angle, 10.0));
    let named_dim = imported_doc
        .dimension_styles()
        .iter()
        .find(|style| style.name == "MyDim")
        .expect("custom dimstyle");
    assert_eq!(named_dim.style, dim_style);
    assert_eq!(
        imported_doc
            .current_text_style()
            .map(|style| style.name.as_str()),
        Some("MyStyle")
    );
    assert_eq!(
        imported_doc
            .current_dimension_style()
            .map(|style| style.name.as_str()),
        Some("MyDim")
    );
    // 匿名标注显示块 *D 不进入文档块定义
    assert_eq!(imported_doc.block_count(), 0);

    // 以字节方式重新导入（纯 ASCII 导出文件）不应触发旧代码页告警，中文由 \U+XXXX 还原
    let imported_bytes = import_dxf_bytes(text.as_bytes()).unwrap();
    assert!(
        !imported_bytes
            .warnings
            .iter()
            .any(|warning| warning.contains("代码页")),
        "unexpected decode warning: {:?}",
        imported_bytes.warnings
    );
    assert!(
        imported_bytes
            .document
            .entities()
            .any(|(_, entity)| matches!(
                entity.geometry(),
                Geometry::Text(text) if text.content == "中文 Ø 100° ±"
            ))
    );
}

#[test]
fn gbk_encoded_dxf_text_is_decoded() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1009"),
        (9, "$DWGCODEPAGE"),
        (3, "ANSI_936"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "TEXT"),
        (5, "A1"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (40, "2.5"),
        (1, "中文标注"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let (bytes, _, _) = encoding_rs::GBK.encode(&text);
    let imported = import_dxf_bytes(bytes.as_ref()).unwrap();
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("GBK")),
        "expected GBK decode warning: {:?}",
        imported.warnings
    );
    let content = imported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Text(text) => Some(text.content.clone()),
            _ => None,
        })
        .expect("text entity");
    assert_eq!(content, "中文标注");
}

#[test]
fn insunits_frozen_locked_and_layer_extras_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1015"),
        (9, "$INSUNITS"),
        (70, "6"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "LAYER"),
        (5, "20"),
        (70, "3"),
        (0, "LAYER"),
        (5, "21"),
        (2, "0"),
        (70, "0"),
        (62, "7"),
        (6, "CONTINUOUS"),
        (0, "LAYER"),
        (5, "22"),
        (2, "FROZEN"),
        (70, "1"),
        (62, "1"),
        (420, "1122867"),
        (440, "33554559"),
        (6, "CONTINUOUS"),
        (0, "LAYER"),
        (5, "23"),
        (2, "LOCKED"),
        (70, "4"),
        (62, "3"),
        (6, "CONTINUOUS"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (5, "30"),
        (8, "FROZEN"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    let doc = &imported.document;
    assert_eq!(doc.units().unit, LengthUnit::Meter);
    let frozen_id = doc.layer_by_name("FROZEN").unwrap();
    let frozen = doc.layer(frozen_id).unwrap();
    assert!(!frozen.is_visible());
    assert_eq!(frozen.color(), Color::rgb(0x11, 0x22, 0x33));
    let expected_transparency = 1.0 - (33554559.0_f64 - 33554432.0) as f32 / 255.0;
    assert!((frozen.transparency() - expected_transparency).abs() < 1e-3);
    let locked_id = doc.layer_by_name("LOCKED").unwrap();
    assert!(doc.layer(locked_id).unwrap().is_locked());
    let exported = export_dxf_string(doc);
    assert!(exported.text.contains("$INSUNITS"));
    let reimported = import_dxf_str(&exported.text).unwrap();
    assert_eq!(reimported.document.units().unit, LengthUnit::Meter);
}

#[test]
fn ocs_extrusion_transform_applies_to_circle_insert_and_hatch() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "B1"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        // 法向 -Z 的圆：OCS (10,20) → WCS (-10,20)
        (0, "CIRCLE"),
        (5, "A1"),
        (8, "0"),
        (10, "10"),
        (20, "20"),
        (30, "0"),
        (40, "5"),
        (210, "0"),
        (220, "0"),
        (230, "-1"),
        // 法向 -Z 的 INSERT：插入点 (100,0) → (-100,0)，块内 x 方向翻转
        (0, "INSERT"),
        (5, "A2"),
        (8, "0"),
        (2, "B1"),
        (10, "100"),
        (20, "0"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (210, "0"),
        (220, "0"),
        (230, "-1"),
        // 法向 -Z 的 HATCH：边界 x 0..10 翻转为 -10..0
        (0, "HATCH"),
        (5, "A3"),
        (8, "0"),
        (2, "SOLID"),
        (70, "1"),
        (71, "0"),
        (91, "1"),
        (210, "0"),
        (220, "0"),
        (230, "-1"),
        (92, "3"),
        (72, "0"),
        (73, "1"),
        (93, "4"),
        (10, "0"),
        (20, "0"),
        (10, "10"),
        (20, "0"),
        (10, "10"),
        (20, "5"),
        (10, "0"),
        (20, "5"),
        (75, "0"),
        (76, "1"),
        (98, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    let mut circle_center = None;
    let mut insert_bounds = None;
    let mut hatch_bounds = None;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Circle(circle) => circle_center = Some(circle.center()),
            Geometry::Block(_) => {
                let mut bounds: Option<cad_core::Aabb> = None;
                for part in imported.document.flatten_geometry(entity.geometry()) {
                    if let Some(bbox) = part.bounding_box() {
                        bounds = Some(match bounds {
                            Some(current) => current.union(&bbox),
                            None => bbox,
                        });
                    }
                }
                insert_bounds = bounds;
            }
            Geometry::Hatch(hatch) => hatch_bounds = hatch.bounding_box(),
            other => panic!("unexpected entity: {other:?}"),
        }
    }
    let center = circle_center.expect("circle");
    assert!(
        close(center.x, -10.0) && close(center.y, 20.0),
        "{center:?}"
    );
    let ib = insert_bounds.expect("insert bounds");
    assert!(close(ib.min.x, -110.0) && close(ib.max.x, -100.0), "{ib:?}");
    assert!(close(ib.min.y, 0.0) && close(ib.max.y, 0.0), "{ib:?}");
    let hb = hatch_bounds.expect("hatch bounds");
    assert!(close(hb.min.x, -10.0) && close(hb.max.x, 0.0), "{hb:?}");
    assert!(close(hb.min.y, 0.0) && close(hb.max.y, 5.0), "{hb:?}");
}

#[test]
fn mleader_and_acad_table_import() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "*T1"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "30"),
        (21, "0"),
        (31, "0"),
        (0, "TEXT"),
        (8, "0"),
        (10, "5"),
        (20, "2"),
        (30, "0"),
        (40, "2.5"),
        (1, "Cell"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "MLEADER"),
        (5, "B1"),
        (8, "0"),
        (300, "CONTEXT_DATA{"),
        (304, "Hello\\PWorld"),
        (40, "3.5"),
        (10, "50"),
        (20, "80"),
        (30, "0"),
        (302, "LEADER{"),
        (304, "LEADER_LINE{"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (10, "10"),
        (20, "10"),
        (30, "0"),
        (10, "20"),
        (20, "10"),
        (30, "0"),
        (305, "}"),
        (303, "}"),
        (301, "}"),
        (0, "ACAD_TABLE"),
        (5, "B2"),
        (8, "0"),
        (2, "*T1"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    let mut leaders = Vec::new();
    let mut texts = Vec::new();
    let mut table_refs = 0;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Leader(leader) => leaders.push(leader.clone()),
            Geometry::Text(t) => texts.push(t.clone()),
            Geometry::Block(_) => {
                table_refs += 1;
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
    assert_eq!(leaders.len(), 1);
    assert_eq!(leaders[0].points.len(), 3);
    assert!(leaders[0].text.is_empty());
    assert!(close(leaders[0].text_height, 3.5));
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].content, "Hello\nWorld");
    assert!(close(texts[0].position.x, 50.0) && close(texts[0].position.y, 80.0));
    assert_eq!(table_refs, 1);
}

#[test]
fn dwg_xref_creates_placeholder_for_manual_rebind() {
    let dir = temp_dir("xref-dwg");
    std::fs::write(dir.join("ref.dwg"), b"dwg-placeholder").unwrap();
    let main = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "XREFDWG"),
        (70, "4"),
        (1, "ref.dwg"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let main_path = dir.join("main.dxf");
    std::fs::write(&main_path, main).unwrap();
    let imported = import_dxf_file(&main_path).unwrap();
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("占位块"))
    );
    let definition = imported
        .document
        .block_by_name("XREFDWG")
        .expect("placeholder block");
    assert!(!definition.components().is_empty());
    let record = imported
        .document
        .xrefs()
        .iter()
        .find(|record| record.name == "XREFDWG")
        .expect("xref record");
    assert!(PathBuf::from(&record.path).ends_with("ref.dwg"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_export_mtext_leader_and_image_roundtrip() {
    let dir = temp_dir("image-export");
    let png_path = dir.join("raster.png");
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&200u32.to_be_bytes());
    png.extend_from_slice(&100u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0]);
    std::fs::write(&png_path, png).unwrap();
    let image_path = png_path.to_string_lossy().to_string();

    let mut doc = cad_core::Document::new();
    let layer = doc.default_layer();
    let long_text = format!("Line1\nLine2 中文\n{}", "ABC ".repeat(79) + "ABC");
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Text(cad_core::Text::new(pt(0.0, 0.0), 2.5, long_text.clone())),
            layer,
        )?;
        tx.add_entity(
            Geometry::Leader(cad_core::Leader {
                points: vec![pt(0.0, 10.0), pt(5.0, 15.0), pt(10.0, 15.0)],
                text: "引线注释".to_string(),
                text_height: 3.5,
                arrow_size: 2.0,
            }),
            layer,
        )?;
        tx.add_entity(
            Geometry::Leader(cad_core::Leader {
                points: vec![pt(20.0, 10.0), pt(25.0, 15.0)],
                text: String::new(),
                text_height: 2.0,
                arrow_size: 0.0,
            }),
            layer,
        )?;
        tx.add_entity(
            Geometry::Image(cad_core::Image {
                path: image_path.clone(),
                insertion: pt(10.0, 20.0),
                width: 100.0,
                height: 50.0,
                rotation: 0.3,
                opacity: 0.7,
                pdf_page: None,
            }),
            layer,
        )?;
        Ok(())
    })
    .unwrap();

    let export = export_dxf_string(&doc);
    for marker in [
        "MTEXT",
        "LEADER",
        "IMAGE",
        "AcDbRasterImage",
        "AcDbRasterImageDef",
        "IMAGEDEF",
        "ACAD_IMAGE_DICT",
    ] {
        assert!(export.text.contains(marker), "missing {marker}");
    }
    let imported = import_dxf_str(&export.text).unwrap();
    assert!(
        !imported
            .warnings
            .iter()
            .any(|warning| warning.contains("不存在") || warning.contains("IMAGEDEF")),
        "warnings: {:?}",
        imported.warnings
    );
    let mut texts = Vec::new();
    let mut leaders = Vec::new();
    let mut images = Vec::new();
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Text(text) => texts.push(text.clone()),
            Geometry::Leader(leader) => leaders.push(leader.clone()),
            Geometry::Image(image) => images.push(image.clone()),
            other => panic!("unexpected entity: {other:?}"),
        }
    }
    // 关联 MTEXT 通过 LEADER 的组码 340 合并回 Leader.text，不再作为独立文字导入
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].content, long_text);
    assert_eq!(leaders.len(), 2);
    assert_eq!(leaders[0].text, "引线注释");
    assert!(leaders[1].text.is_empty());
    assert_eq!(leaders[0].points.len(), 3);
    assert!(close(leaders[0].text_height, 3.5));
    assert!(close(leaders[0].arrow_size, 2.0));
    assert!(close(leaders[1].arrow_size, 0.0));

    assert_eq!(images.len(), 1);
    let image = &images[0];
    assert!(
        std::path::Path::new(&image.path).is_file(),
        "{}",
        image.path
    );
    assert!(close(image.insertion.x, 10.0) && close(image.insertion.y, 20.0));
    assert!(close(image.width, 100.0) && close(image.height, 50.0));
    assert!(close(image.rotation, 0.3));
    assert!((image.opacity - 0.7).abs() < 0.01);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_details_invisible_text_alignment_mtext_attachment_and_elevation() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1015"),
        (9, "$TEXTSTYLE"),
        (7, "MyStyle"),
        (9, "$DIMSTYLE"),
        (2, "MyDim"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "STYLE"),
        (5, "30"),
        (70, "1"),
        (0, "STYLE"),
        (5, "31"),
        (2, "MyStyle"),
        (70, "0"),
        (40, "0"),
        (41, "1"),
        (50, "0"),
        (3, "arial.ttf"),
        (4, ""),
        (0, "ENDTAB"),
        (0, "TABLE"),
        (2, "DIMSTYLE"),
        (5, "40"),
        (70, "1"),
        (0, "DIMSTYLE"),
        (105, "41"),
        (2, "MyDim"),
        (140, "4"),
        (41, "2"),
        (42, "1"),
        (44, "2"),
        (271, "3"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        // 不可见实体（组码 60=1）应跳过
        (0, "LINE"),
        (5, "D1"),
        (8, "0"),
        (60, "1"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        // 居中对齐 TEXT：应使用第二对齐点 11/21
        (0, "TEXT"),
        (5, "D2"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (40, "2.5"),
        (1, "Centered"),
        (72, "1"),
        (11, "50"),
        (21, "60"),
        (31, "0"),
        // MTEXT 附着点 TopCenter(2)：画布中心为插入点下移半行高
        (0, "MTEXT"),
        (5, "D3"),
        (8, "0"),
        (10, "10"),
        (20, "20"),
        (30, "0"),
        (40, "5"),
        (71, "2"),
        (1, "Top"),
        // MTEXT 附着点 MiddleCenter(5)：位置不变
        (0, "MTEXT"),
        (5, "D4"),
        (8, "0"),
        (10, "30"),
        (20, "40"),
        (30, "0"),
        (40, "5"),
        (71, "5"),
        (1, "Middle"),
        // 倾斜法向 + 高程：OCS x 轴翻转，高程沿法向并入 XY 偏移
        (0, "LWPOLYLINE"),
        (5, "D5"),
        (8, "0"),
        (90, "2"),
        (70, "0"),
        (38, "5"),
        (10, "0"),
        (20, "0"),
        (10, "10"),
        (20, "0"),
        (210, "0"),
        (220, "1"),
        (230, "1"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("跳过不可见实体 × 1"))
    );
    let mut texts = Vec::new();
    let mut polylines = Vec::new();
    let mut lines = 0;
    for (_, entity) in imported.document.entities() {
        match entity.geometry() {
            Geometry::Text(t) => texts.push(t.clone()),
            Geometry::Polyline(p) => polylines.push(p.clone()),
            Geometry::Line(_) => lines += 1,
            other => panic!("unexpected entity: {other:?}"),
        }
    }
    assert_eq!(lines, 0, "invisible LINE should be skipped");
    let centered = texts.iter().find(|t| t.content == "Centered").unwrap();
    assert!(close(centered.position.x, 50.0) && close(centered.position.y, 60.0));
    let top = texts.iter().find(|t| t.content == "Top").unwrap();
    assert!(
        close(top.position.x, 10.0) && close(top.position.y, 17.5),
        "{:?}",
        top.position
    );
    let middle = texts.iter().find(|t| t.content == "Middle").unwrap();
    assert!(close(middle.position.x, 30.0) && close(middle.position.y, 40.0));
    assert_eq!(polylines.len(), 1);
    assert_eq!(polylines[0].points.len(), 2);
    let elevated_y = 5.0 / 2.0_f64.sqrt();
    assert!(
        close(polylines[0].points[0].x, 0.0) && close(polylines[0].points[0].y, elevated_y),
        "{:?}",
        polylines[0].points
    );
    assert!(
        close(polylines[0].points[1].x, -10.0) && close(polylines[0].points[1].y, elevated_y),
        "{:?}",
        polylines[0].points
    );
    assert_eq!(
        imported
            .document
            .current_text_style()
            .map(|style| style.name.as_str()),
        Some("MyStyle")
    );
    assert_eq!(
        imported
            .document
            .current_dimension_style()
            .map(|style| style.name.as_str()),
        Some("MyDim")
    );
}

#[test]
fn xref_native_export_and_relative_path_strategy() {
    let root = temp_dir("xref-export");
    let refs = root.join("refs");
    let out = root.join("out");
    let src = root.join("src");
    std::fs::create_dir_all(&refs).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    let external = dxf(&[
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (8, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "10"),
        (21, "0"),
        (31, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    std::fs::write(refs.join("external.dxf"), external).unwrap();
    let main = dxf(&[
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "XREF1"),
        (70, "4"),
        (1, "../refs/external.dxf"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "INSERT"),
        (5, "E1"),
        (8, "0"),
        (2, "XREF1"),
        (10, "100"),
        (20, "0"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let main_path = src.join("main.dxf");
    std::fs::write(&main_path, main).unwrap();
    let imported = import_dxf_file(&main_path).unwrap();
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    let doc = imported.document;
    assert_eq!(doc.xrefs().len(), 1);

    // 默认 Preserve：写出原生 XREF 块定义（flags=4 + 路径），不内嵌外部图元
    let preserved = export_dxf_string(&doc);
    assert!(preserved.text.contains("\r\n  1\r\n"));
    assert!(preserved.text.contains("external.dxf"));
    assert!(preserved.text.contains("\r\n 70\r\n4\r\n"));
    assert!(
        !preserved.text.contains("\r\nAcDbLine\r\n"),
        "xref block should be exported as a reference, not embedded geometry"
    );

    // Relative 策略：相对于输出目录计算 ../refs/external.dxf
    let relative = cad_io::export_dxf_string_with_options(
        &doc,
        &cad_io::DxfExportOptions {
            xref_path_mode: cad_io::XrefPathMode::Relative,
            output_dir: Some(out.clone()),
        },
    );
    assert!(
        relative.text.contains("../refs/external.dxf"),
        "expected relative xref path in export"
    );

    // export_dxf_file 默认使用相对路径；导出文件重新导入时应能按相对路径加载外部参照
    let exported_path = out.join("main_export.dxf");
    cad_io::export_dxf_file(&doc, &exported_path).unwrap();
    let exported_text = std::fs::read_to_string(&exported_path).unwrap();
    assert!(exported_text.contains("../refs/external.dxf"));
    let reimported = import_dxf_file(&exported_path).unwrap();
    assert!(
        !reimported.warnings.iter().any(|w| w.contains("占位块")),
        "warnings: {:?}",
        reimported.warnings
    );
    assert_eq!(reimported.document.xrefs().len(), 1);
    let flattened = reimported
        .document
        .entities()
        .find_map(|(_, entity)| match entity.geometry() {
            Geometry::Block(_) => Some(reimported.document.flatten_geometry(entity.geometry())),
            _ => None,
        })
        .expect("xref insert");
    assert!(flattened.iter().any(|geometry| matches!(
        geometry,
        Geometry::Line(segment) if close(segment.end.x - segment.start.x, 10.0)
    )));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn non_ascii_layer_and_block_names_roundtrip() {
    let text = dxf(&[
        (0, "SECTION"),
        (2, "TABLES"),
        (0, "TABLE"),
        (2, "LAYER"),
        (5, "20"),
        (70, "2"),
        (0, "LAYER"),
        (5, "21"),
        (2, "0"),
        (70, "0"),
        (62, "7"),
        (6, "CONTINUOUS"),
        (0, "LAYER"),
        (5, "22"),
        (2, "墙体"),
        (70, "0"),
        (62, "1"),
        (6, "CONTINUOUS"),
        (0, "ENDTAB"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "BLOCKS"),
        (0, "BLOCK"),
        (8, "0"),
        (2, "门窗"),
        (70, "0"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (0, "LINE"),
        (8, "墙体"),
        (10, "0"),
        (20, "0"),
        (30, "0"),
        (11, "5"),
        (21, "0"),
        (31, "0"),
        (0, "ENDBLK"),
        (8, "0"),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "INSERT"),
        (5, "E1"),
        (8, "墙体"),
        (2, "门窗"),
        (10, "10"),
        (20, "20"),
        (30, "0"),
        (41, "1"),
        (42, "1"),
        (43, "1"),
        (50, "0"),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]);
    let imported = import_dxf_str(&text).unwrap();
    assert!(imported.document.layer_by_name("墙体").is_some());
    assert!(imported.document.block_by_name("门窗").is_some());
    let export = export_dxf_string(&imported.document);
    // 导出符号名使用 Unicode 转义，避免声明 ANSI_1252 的 R2000 文件出现非 ASCII 原名
    assert!(!export.text.contains("墙体"));
    assert!(!export.text.contains("门窗"));
    let reimported = import_dxf_str(&export.text).unwrap();
    assert!(
        reimported.warnings.is_empty(),
        "warnings: {:?}",
        reimported.warnings
    );
    assert!(reimported.document.layer_by_name("墙体").is_some());
    assert!(reimported.document.block_by_name("门窗").is_some());
}
