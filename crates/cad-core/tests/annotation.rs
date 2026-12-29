//! 0.8.0 文字与标注实体测试。

use cad_core::{
    Dimension, DimensionKind, DimensionStyle, Document, Geometry, LinearAxis, Segment, Text,
    Transform2, distance, pt, vec2,
};
use std::f64::consts::FRAC_PI_2;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

#[test]
fn text_geometry_bbox_grips_and_transform() {
    let text = Text::new(pt(10.0, 20.0), 5.0, "AB中");
    let geometry = Geometry::Text(text.clone());
    geometry.validate().unwrap();
    let bbox = geometry.bounding_box().unwrap();
    let width = (0.62 + 0.62 + 1.0) * 5.0;
    assert!(close(bbox.width(), width));
    assert!(geometry.distance_to_point(pt(10.0, 20.0)) == 0.0);
    assert_eq!(geometry.grips(), vec![pt(10.0, 20.0)]);
    let moved = geometry.move_grip(0, pt(1.0, 2.0)).unwrap();
    let Geometry::Text(moved_text) = moved else {
        panic!()
    };
    assert_eq!(moved_text.position, pt(1.0, 2.0));
    assert_eq!(moved_text.content, "AB中");
    // 平移
    let t = Transform2::translation(vec2(5.0, -5.0));
    let Geometry::Text(shifted) = geometry.try_transformed(&t).unwrap() else {
        panic!()
    };
    assert_eq!(shifted.position, pt(15.0, 15.0));
    assert!(close(shifted.height, 5.0));
    // 非相似变换拒绝
    assert!(
        geometry
            .try_transformed(&Transform2::scaling(2.0, 1.0))
            .is_none()
    );
    // 非法文字拒绝
    let mut bad = geometry.clone();
    if let Geometry::Text(t) = &mut bad {
        t.content = "  ".into();
    }
    assert!(bad.validate().is_err());
}

#[test]
fn dimension_values_graphics_and_editing() {
    let style = DimensionStyle::default();
    // 水平线性标注
    let horizontal = Dimension {
        kind: DimensionKind::Linear {
            p1: pt(0.0, 0.0),
            p2: pt(30.0, 0.0),
            line_point: pt(15.0, 10.0),
            axis: LinearAxis::Horizontal,
        },
        style,
        associations: Vec::new(),
    };
    horizontal.validate().unwrap();
    assert!(close(horizontal.value(), 30.0));
    assert_eq!(horizontal.label(), "30.00");
    let g = horizontal.graphics();
    assert_eq!(g.text, "30.00");
    assert!(g.text_anchor.y > 10.0);
    assert!(g.segments.len() >= 3); // 两条尺寸界线 + 尺寸线 + 箭头
    // 垂直
    let vertical = Dimension {
        kind: DimensionKind::Linear {
            p1: pt(0.0, 0.0),
            p2: pt(0.0, 40.0),
            line_point: pt(-8.0, 20.0),
            axis: LinearAxis::Vertical,
        },
        style,
        associations: Vec::new(),
    };
    assert!(close(vertical.value(), 40.0));
    // 对齐
    let aligned = Dimension {
        kind: DimensionKind::Linear {
            p1: pt(0.0, 0.0),
            p2: pt(3.0, 4.0),
            line_point: pt(1.0, 3.0),
            axis: LinearAxis::Aligned,
        },
        style,
        associations: Vec::new(),
    };
    assert!(close(aligned.value(), 5.0));
    assert_eq!(aligned.label(), "5.00");
    // 角度 90°
    let angular = Dimension {
        kind: DimensionKind::Angular {
            vertex: pt(0.0, 0.0),
            p1: pt(10.0, 0.0),
            p2: pt(0.0, 10.0),
            radius: 5.0,
        },
        style,
        associations: Vec::new(),
    };
    angular.validate().unwrap();
    assert!(close(angular.value(), 90.0));
    let g = angular.graphics();
    assert_eq!(g.text, "90.00°");
    assert!(g.arc.is_some());
    assert!(close(g.arc.unwrap().sweep_angle(), FRAC_PI_2));
    // 半径
    let radial = Dimension {
        kind: DimensionKind::Radial {
            center: pt(1.0, 2.0),
            radius: 6.0,
            angle: 0.0,
        },
        style,
        associations: Vec::new(),
    };
    radial.validate().unwrap();
    assert!(close(radial.value(), 6.0));
    assert_eq!(radial.label(), "R6.00");
    // 夹点与移动
    let grips = horizontal.grips();
    assert_eq!(grips.len(), 3);
    let moved = horizontal.move_grip(2, pt(15.0, 20.0)).unwrap();
    assert!(close(moved.value(), 30.0));
    let scaled = horizontal
        .transformed(&Transform2::uniform_scaling(2.0))
        .unwrap();
    assert!(close(scaled.value(), 60.0));
    assert!(close(scaled.style.text_height, 20.0));
    // 非法：重复点 / 退化角度
    let bad = Dimension {
        kind: DimensionKind::Linear {
            p1: pt(1.0, 1.0),
            p2: pt(1.0, 1.0),
            line_point: pt(0.0, 0.0),
            axis: LinearAxis::Aligned,
        },
        style,
        associations: Vec::new(),
    };
    assert!(bad.validate().is_err());
    let bad_angle = Dimension {
        kind: DimensionKind::Angular {
            vertex: pt(0.0, 0.0),
            p1: pt(1.0, 0.0),
            p2: pt(2.0, 0.0),
            radius: 1.0,
        },
        style,
        associations: Vec::new(),
    };
    assert!(bad_angle.validate().is_err());
}

#[test]
fn annotations_survive_transactions_project_and_undo() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let (text_id, dim_id) = doc
        .transact(|tx| {
            let text = tx.add_entity(
                Geometry::Text(Text::new(pt(0.0, 0.0), 3.0, "说明")),
                default,
            )?;
            let dim = tx.add_entity(
                Geometry::Dimension(Dimension {
                    kind: DimensionKind::Radial {
                        center: pt(0.0, 0.0),
                        radius: 5.0,
                        angle: 0.5,
                    },
                    style: DimensionStyle::default(),
                    associations: Vec::new(),
                }),
                default,
            )?;
            Ok((text, dim))
        })
        .unwrap();
    // 事务变换 / 删除 / 撤销
    doc.transact(|tx| tx.translate_entity(text_id, vec2(4.0, 5.0)))
        .unwrap();
    let Geometry::Text(t) = doc.entity(text_id).unwrap().geometry() else {
        panic!()
    };
    assert_eq!(t.position, pt(4.0, 5.0));
    doc.transact(|tx| tx.remove_entity(dim_id)).unwrap();
    assert!(doc.entity(dim_id).is_none());
    doc.undo().unwrap();
    assert!(doc.entity(dim_id).is_some());

    // 持久化快照往返
    let project = doc.to_project();
    let loaded = Document::from_project(project.clone()).unwrap();
    assert_eq!(loaded.to_project(), project);
    assert_eq!(loaded.entity_count(), 2);
    // 拾取最近距离用包围盒/图元计算
    let text_uuid = doc.entity(text_id).unwrap().persistent_id();
    let loaded_text = loaded.entity_by_uuid(text_uuid).unwrap();
    assert!(
        loaded
            .entity(loaded_text)
            .unwrap()
            .geometry()
            .distance_to_point(pt(4.0, 5.0))
            <= 1e-9
    );
    let _ = Segment::new(pt(0.0, 0.0), pt(1.0, 0.0));
    let _ = distance(pt(0.0, 0.0), pt(1.0, 0.0));
}

#[test]
fn associative_dimensions_follow_geometry_and_roundtrip() {
    use cad_core::{DimensionLink, DimensionLinkRole, NamedDimensionStyle, SnapType};
    let mut doc = Document::new();
    let default = doc.default_layer();
    let line = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0))),
                default,
            )
        })
        .unwrap();
    let circle = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Circle(cad_core::Circle::new(pt(0.0, 0.0), 5.0).unwrap()),
                default,
            )
        })
        .unwrap();
    let line_uuid = doc.entity(line).unwrap().persistent_id();
    let circle_uuid = doc.entity(circle).unwrap().persistent_id();
    let dim = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Dimension(Dimension {
                    kind: DimensionKind::Linear {
                        p1: pt(0.0, 0.0),
                        p2: pt(10.0, 0.0),
                        line_point: pt(5.0, 5.0),
                        axis: LinearAxis::Horizontal,
                    },
                    style: DimensionStyle::default(),
                    associations: vec![
                        DimensionLink {
                            entity: line_uuid,
                            role: DimensionLinkRole::Point1,
                            snap: Some(SnapType::Endpoint),
                            point: pt(0.0, 0.0),
                        },
                        DimensionLink {
                            entity: line_uuid,
                            role: DimensionLinkRole::Point2,
                            snap: Some(SnapType::Endpoint),
                            point: pt(10.0, 0.0),
                        },
                    ],
                }),
                default,
            )
        })
        .unwrap();
    let radial = doc
        .transact(|tx| {
            tx.add_entity(
                Geometry::Dimension(Dimension {
                    kind: DimensionKind::Radial {
                        center: pt(0.0, 0.0),
                        radius: 5.0,
                        angle: 0.0,
                    },
                    style: DimensionStyle::default(),
                    associations: vec![DimensionLink {
                        entity: circle_uuid,
                        role: DimensionLinkRole::Target,
                        snap: None,
                        point: pt(0.0, 0.0),
                    }],
                }),
                default,
            )
        })
        .unwrap();

    // 平移直线 → 线性标注两个测量点自动跟随（保留尺寸线位置）
    doc.transact(|tx| tx.translate_entity(line, pt(3.0, 4.0) - pt(0.0, 0.0)))
        .unwrap();
    let Geometry::Dimension(updated) = doc.entity(dim).unwrap().geometry() else {
        panic!("dimension missing");
    };
    match updated.kind {
        DimensionKind::Linear {
            p1, p2, line_point, ..
        } => {
            assert!(
                (p1.x - 3.0).abs() < 1e-9 && (p1.y - 4.0).abs() < 1e-9,
                "{p1:?}"
            );
            assert!(
                (p2.x - 13.0).abs() < 1e-9 && (p2.y - 4.0).abs() < 1e-9,
                "{p2:?}"
            );
            assert!((line_point.x - 5.0).abs() < 1e-9 && (line_point.y - 5.0).abs() < 1e-9);
        }
        other => panic!("unexpected kind: {other:?}"),
    }

    // 修改圆半径 → 半径标注自动更新
    doc.transact(|tx| {
        tx.update_geometry(
            circle,
            Geometry::Circle(cad_core::Circle::new(pt(1.0, 1.0), 8.0).unwrap()),
        )
    })
    .unwrap();
    let Geometry::Dimension(updated_radial) = doc.entity(radial).unwrap().geometry() else {
        panic!("radial dimension missing");
    };
    match updated_radial.kind {
        DimensionKind::Radial { center, radius, .. } => {
            assert!((center.x - 1.0).abs() < 1e-9 && (center.y - 1.0).abs() < 1e-9);
            assert!((radius - 8.0).abs() < 1e-9);
        }
        other => panic!("unexpected kind: {other:?}"),
    }

    // 撤销平移应同时恢复标注
    doc.undo().unwrap(); // undo circle change
    doc.undo().unwrap(); // undo translate + dimension sync
    let Geometry::Dimension(after_undo) = doc.entity(dim).unwrap().geometry() else {
        panic!("dimension missing");
    };
    match after_undo.kind {
        DimensionKind::Linear { p1, p2, .. } => {
            assert!((p1.x - 0.0).abs() < 1e-9, "{p1:?}");
            assert!((p2.x - 10.0).abs() < 1e-9, "{p2:?}");
        }
        other => panic!("unexpected kind: {other:?}"),
    }

    // 命名标注样式持久化
    doc.transact(|tx| {
        tx.save_dimension_style(NamedDimensionStyle {
            name: "ISO-25".to_string(),
            style: DimensionStyle {
                text_height: 4.0,
                arrow_size: 2.5,
                extension_offset: 1.0,
                extension_overshoot: 2.0,
                decimal_places: 3,
            },
        })?;
        tx.set_current_dimension_style("ISO-25")
    })
    .unwrap();
    let loaded = Document::from_project(doc.to_project()).unwrap();
    let current = loaded.current_dimension_style().unwrap();
    assert_eq!(current.name, "ISO-25");
    assert_eq!(current.style.decimal_places, 3);
    assert_eq!(loaded.to_project(), doc.to_project());
}
