//! 19–30 新功能核心测试：椭圆 / 样条 / 多重引线 / 标注类型 / 样式与批注元数据。

use cad_core::{
    Dimension, DimensionKind, DimensionStyle, Document, DocumentError, Ellipse, EntityStyle,
    Geometry, Leader, LeaderStyle, OrdinateAxis, Point2, Spline, TableStyle, TextStyle, Transform2,
    chamfer_lines, distance, fillet_lines, offset_geometry, pt,
};

#[test]
fn ellipse_geometry_validate_transform_and_roundtrip() {
    let ellipse = Ellipse::new(pt(1.0, 2.0), 6.0, 3.0, 0.5).unwrap();
    let geometry = Geometry::Ellipse(ellipse);
    geometry.validate().unwrap();
    let bbox = geometry.bounding_box().unwrap();
    assert!(bbox.width() > 0.0 && bbox.height() > 0.0);
    assert!(ellipse.distance_to_point(ellipse.point_at(0.25)) < 1e-6);
    let transformed = geometry
        .try_transformed(&Transform2::rotation_about(pt(0.0, 0.0), 0.3))
        .unwrap();
    match transformed {
        Geometry::Ellipse(e) => {
            assert!((e.rx() - 6.0).abs() < 1e-9);
            assert!((e.ry() - 3.0).abs() < 1e-9);
        }
        _ => panic!("expected ellipse"),
    }
    let grip_moved = geometry.move_grip(0, pt(5.0, 5.0)).unwrap();
    assert!(matches!(grip_moved, Geometry::Ellipse(_)));

    // 椭圆偏移：按真实等距法向曲线采样为闭合多段线，而非简单增加半轴
    let approx_ellipse_distance = |target: Ellipse, p: Point2| -> f64 {
        (0..4096)
            .map(|i| distance(target.point_at(i as f64 / 4096.0), p))
            .fold(f64::INFINITY, f64::min)
    };
    let offset = offset_geometry(&geometry, 1.0, pt(100.0, 100.0)).unwrap();
    match offset {
        Geometry::Polyline(poly) => {
            assert!(poly.closed);
            assert!(poly.points.len() > 32);
            for &point in &poly.points {
                let d = approx_ellipse_distance(ellipse, point);
                assert!((d - 1.0).abs() < 2e-3, "offset point distance {d}");
            }
        }
        other => panic!("expected offset polyline, got {other:?}"),
    }
    // 向内偏移 1 同样满足等距
    let inner = offset_geometry(&geometry, 1.0, pt(1.0, 2.0)).unwrap();
    match inner {
        Geometry::Polyline(poly) => {
            assert!(poly.closed);
            for &point in &poly.points {
                let d = approx_ellipse_distance(ellipse, point);
                assert!((d - 1.0).abs() < 2e-3, "inner offset point distance {d}");
                assert!(ellipse.contains_point(point));
            }
        }
        other => panic!("expected inner offset polyline, got {other:?}"),
    }
    // 向内偏移超过最小曲率半径时无法保持简单等距曲线
    assert!(offset_geometry(&geometry, 3.0, pt(1.0, 2.0)).is_none());
    // 旋转 + 平移后的椭圆偏移
    let rotated = Ellipse::new(pt(5.0, -2.0), 10.0, 5.0, 0.7).unwrap();
    let rotated_geometry = Geometry::Ellipse(rotated);
    let outer = offset_geometry(&rotated_geometry, 1.5, pt(100.0, 100.0)).unwrap();
    match outer {
        Geometry::Polyline(poly) => {
            assert!(poly.closed);
            for &point in &poly.points {
                let d = approx_ellipse_distance(rotated, point);
                assert!((d - 1.5).abs() < 2e-3, "rotated offset distance {d}");
            }
        }
        other => panic!("expected rotated offset polyline, got {other:?}"),
    }
}

#[test]
fn spline_and_leader_geometry_and_project_roundtrip() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let ids = doc
        .transact(|tx| {
            let spline = tx.add_entity(
                Geometry::Spline(Spline::new(
                    vec![pt(0.0, 0.0), pt(5.0, 5.0), pt(10.0, 0.0)],
                    false,
                )),
                default,
            )?;
            let leader = tx.add_entity(
                Geometry::Leader(Leader {
                    points: vec![pt(1.0, 1.0), pt(4.0, 4.0), pt(8.0, 4.0)],
                    text: "引线说明".to_string(),
                    text_height: 2.5,
                    arrow_size: 1.0,
                }),
                default,
            )?;
            Ok((spline, leader))
        })
        .unwrap();
    let spline_geom = doc.entity(ids.0).unwrap().geometry().clone();
    assert!(spline_geom.bounding_box().is_some());
    assert!(spline_geom.distance_to_point(pt(5.0, 5.0)) < 1.0);
    let grip_moved = spline_geom.move_grip(1, pt(5.0, 8.0)).unwrap();
    assert!(matches!(grip_moved, Geometry::Spline(_)));

    let leader_geom = doc.entity(ids.1).unwrap().geometry().clone();
    assert!(leader_geom.distance_to_point(pt(4.0, 4.0)) < 0.2);
    assert!(leader_geom.bounding_box().unwrap().width() > 4.0);
    let moved = leader_geom.move_grip(0, pt(0.0, 0.0)).unwrap();
    assert!(matches!(moved, Geometry::Leader(_)));

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
}

#[test]
fn arclength_and_ordinate_dimensions() {
    let arc_dim = Dimension {
        kind: DimensionKind::ArcLength {
            center: pt(0.0, 0.0),
            radius: 10.0,
            start_angle: 0.0,
            sweep_angle: std::f64::consts::FRAC_PI_2,
            dim_radius: 12.0,
        },
        style: DimensionStyle::default(),
        associations: Vec::new(),
    };
    arc_dim.validate().unwrap();
    assert!((arc_dim.value() - 10.0 * std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    let g = arc_dim.graphics();
    assert!(g.arc.is_some());
    assert!(!g.segments.is_empty());
    let moved = arc_dim.move_grip(1, pt(0.0, 20.0)).unwrap();
    match moved.graphics().arc {
        Some(arc) => assert!((arc.radius() - 20.0).abs() < 1e-6),
        None => panic!("expected dim arc"),
    }
    let transformed = arc_dim
        .transformed(&Transform2::translation(pt(5.0, 2.0) - pt(0.0, 0.0)))
        .unwrap();
    assert!(matches!(transformed.kind, DimensionKind::ArcLength { .. }));

    let ord_x = Dimension {
        kind: DimensionKind::Ordinate {
            point: pt(3.0, 4.0),
            leader_point: pt(8.0, 5.0),
            axis: OrdinateAxis::X,
        },
        style: DimensionStyle::default(),
        associations: Vec::new(),
    };
    ord_x.validate().unwrap();
    assert!((ord_x.value() - 3.0).abs() < 1e-9);
    assert_eq!(ord_x.label(), "3.00");
    assert!(!ord_x.graphics().segments.is_empty());

    let ord_y = Dimension {
        kind: DimensionKind::Ordinate {
            point: pt(3.0, 4.0),
            leader_point: pt(4.0, 8.0),
            axis: OrdinateAxis::Y,
        },
        style: DimensionStyle::default(),
        associations: Vec::new(),
    };
    assert!((ord_y.value() - 4.0).abs() < 1e-9);
}

#[test]
fn markups_and_style_metadata_transactions() {
    let mut doc = Document::new();
    doc.transact(|tx| {
        tx.add_markup(pt(1.0, 2.0), "检查门窗尺寸")?;
        tx.save_text_style(TextStyle {
            name: "标题".to_string(),
            font_family: String::new(),
            height: 8.0,
            width_factor: 1.2,
            oblique_angle: 0.0,
        })?;
        tx.set_current_text_style("标题")?;
        tx.save_leader_style(LeaderStyle {
            name: "标注引线".to_string(),
            arrow_size: 2.0,
            text_height: 3.0,
        })?;
        tx.set_current_leader_style("标注引线")?;
        tx.save_table_style(TableStyle {
            name: "明细表".to_string(),
            row_height: 10.0,
            col_width: 40.0,
            text_height: 4.0,
        })?;
        tx.set_current_table_style("明细表")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(doc.markups().len(), 1);
    assert_eq!(doc.current_text_style().unwrap().name, "标题");
    assert_eq!(doc.current_leader_style().unwrap().name, "标注引线");
    assert_eq!(doc.current_table_style().unwrap().name, "明细表");

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());

    // Standard 不可删、当前样式不可删
    assert!(matches!(
        doc.transact(|tx| tx.remove_text_style("Standard")),
        Err(DocumentError::InvalidAnnotation(_))
    ));
    assert!(matches!(
        doc.transact(|tx| tx.remove_text_style("标题")),
        Err(DocumentError::InvalidAnnotation(_))
    ));
    doc.transact(|tx| tx.set_current_text_style("Standard"))
        .unwrap();
    doc.transact(|tx| tx.remove_text_style("标题")).unwrap();
    assert_eq!(doc.text_styles().len(), 1);
    doc.transact(|tx| tx.remove_markup(0)).unwrap();
    assert!(doc.markups().is_empty());
}

#[test]
fn fillet_and_chamfer_remain_distinct() {
    use cad_core::Segment;
    let l1 = Segment::new(pt(0.0, 0.0), pt(10.0, 0.0));
    let l2 = Segment::new(pt(0.0, 0.0), pt(0.0, 10.0));
    let f = fillet_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, true).unwrap();
    assert!(f.arc.radius() > 0.0);
    let c = chamfer_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, 2.0, true).unwrap();
    assert!(c.chamfer.length() > 0.0);
    let _ = EntityStyle::BY_LAYER;
}
