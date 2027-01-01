//! 0.5.0 核心能力测试：求交、距离、夹点编辑、拾取/框选、对象捕捉。

use cad_core::{
    Aabb, Arc, Circle, Color, Document, Geometry, Polyline, RectSelectMode, Segment, SnapOptions,
    SnapType, distance, intersect_circle_circle, intersect_segments, pick_in_rect, pick_topmost,
    pt, snap,
};
use proptest::prelude::*;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1)))
}

fn add(doc: &mut Document, geom: Geometry) -> cad_core::EntityId {
    let layer = doc.default_layer();
    doc.transact(|tx| tx.add_entity(geom, layer)).unwrap()
}

// ---------- 求交 ----------

#[test]
fn segment_segment_intersections() {
    // 真交叉
    let a = Segment::new(pt(0.0, 0.0), pt(10.0, 10.0));
    let b = Segment::new(pt(0.0, 10.0), pt(10.0, 0.0));
    let pts = intersect_segments(&a, &b);
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 5.0, 1e-12) && close(pts[0].y, 5.0, 1e-12));

    // 平行不交
    assert!(
        intersect_segments(
            &Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)),
            &Segment::new(pt(0.0, 1.0), pt(10.0, 1.0))
        )
        .is_empty()
    );

    // T 形接触（端点落在另一线段上）
    let t = intersect_segments(
        &Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)),
        &Segment::new(pt(5.0, 0.0), pt(5.0, 5.0)),
    );
    assert_eq!(t.len(), 1);
    assert_eq!(t[0], pt(5.0, 0.0));

    // 共线不重叠 → 空
    assert!(
        intersect_segments(
            &Segment::new(pt(0.0, 0.0), pt(5.0, 0.0)),
            &Segment::new(pt(6.0, 0.0), pt(10.0, 0.0))
        )
        .is_empty()
    );

    // 共线重叠 → 返回重叠区间端点
    let overlap = intersect_segments(
        &Segment::new(pt(0.0, 0.0), pt(6.0, 0.0)),
        &Segment::new(pt(4.0, 0.0), pt(10.0, 0.0)),
    );
    assert_eq!(overlap.len(), 2);
    assert!(overlap.contains(&pt(4.0, 0.0)) && overlap.contains(&pt(6.0, 0.0)));

    // 延长线相交但线段本身不相交 → 空
    assert!(
        intersect_segments(
            &Segment::new(pt(0.0, 0.0), pt(1.0, 1.0)),
            &Segment::new(pt(0.0, 10.0), pt(10.0, 0.0))
        )
        .is_empty()
    );
}

#[test]
fn segment_circle_and_circle_circle_intersections() {
    let circle = Circle::new(pt(0.0, 0.0), 5.0).unwrap();
    // 过圆心的水平弦
    let pts =
        cad_core::intersect_segment_circle(&Segment::new(pt(-10.0, 0.0), pt(10.0, 0.0)), &circle);
    assert_eq!(pts.len(), 2);
    // 相切：y = 5 的切线
    let tangent =
        cad_core::intersect_segment_circle(&Segment::new(pt(-10.0, 5.0), pt(10.0, 5.0)), &circle);
    assert_eq!(tangent.len(), 1);
    assert!(close(tangent[0].x, 0.0, 1e-9) && close(tangent[0].y, 5.0, 1e-9));
    // 线段太短够不到圆
    assert!(
        cad_core::intersect_segment_circle(&Segment::new(pt(-10.0, 0.0), pt(-6.0, 0.0)), &circle)
            .is_empty()
    );
    // 穿过圆内部的线段（端点在圆内）：
    let pts =
        cad_core::intersect_segment_circle(&Segment::new(pt(-10.0, 0.0), pt(0.0, 0.0)), &circle);
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, -5.0, 1e-12));

    // 两圆交于两点：(0,0) r5 与 (8,0) r5 → x=4, y=±3
    let other = Circle::new(pt(8.0, 0.0), 5.0).unwrap();
    let pts = intersect_circle_circle(&circle, &other);
    assert_eq!(pts.len(), 2);
    assert!(
        pts.iter()
            .any(|p| close(p.x, 4.0, 1e-12) && close(p.y, 3.0, 1e-12))
    );
    assert!(
        pts.iter()
            .any(|p| close(p.x, 4.0, 1e-12) && close(p.y, -3.0, 1e-12))
    );

    // 外切于一点
    let tangent = Circle::new(pt(10.0, 0.0), 5.0).unwrap();
    let pts = intersect_circle_circle(&circle, &tangent);
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 5.0, 1e-12) && close(pts[0].y, 0.0, 1e-12));

    // 相离 / 内含 / 同心
    assert!(intersect_circle_circle(&circle, &Circle::new(pt(20.0, 0.0), 5.0).unwrap()).is_empty());
    assert!(intersect_circle_circle(&circle, &Circle::new(pt(1.0, 0.0), 1.0).unwrap()).is_empty());
    assert!(intersect_circle_circle(&circle, &Circle::new(pt(0.0, 0.0), 5.0).unwrap()).is_empty());
}

#[test]
fn geometry_intersections_with_arcs_and_polylines() {
    // 弧 (0,0) r5 从 0° 逆时针 90°：位于第一象限
    let arc = Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, FRAC_PI_2).unwrap());
    // 水平线 y=3 与完整圆交于 (4,3) 和 (-4,3)，但只有 (4,3) 在弧上
    let pts = arc.intersect_with(&line(-10.0, 3.0, 10.0, 3.0));
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 4.0, 1e-9) && close(pts[0].y, 3.0, 1e-9));

    // 竖直线 x=3 交弧于 (3,4)
    let pts = arc.intersect_with(&line(3.0, -10.0, 3.0, 10.0));
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 3.0, 1e-9) && close(pts[0].y, 4.0, 1e-9));

    // 圆与弧
    let circle = Geometry::Circle(Circle::new(pt(5.0, 0.0), 5.0).unwrap());
    let pts = arc.intersect_with(&circle);
    // 两圆：(0,0) r5 与 (5,0) r5 → (2.5, ±4.330...)；仅第一象限点在弧上
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 2.5, 1e-9));
    assert!(close(pts[0].y, 5.0 * 3.0_f64.sqrt() / 2.0, 1e-9));

    // 多段线与线段有两个交点（多段线为 U 形穿过直线两次）
    let polyline = Geometry::Polyline(Polyline::new(
        vec![pt(0.0, 0.0), pt(0.0, 4.0), pt(6.0, 4.0), pt(6.0, 0.0)],
        false,
    ));
    let pts = polyline.intersect_with(&line(-1.0, 2.0, 7.0, 2.0));
    assert_eq!(pts.len(), 2);
    assert!(
        pts.iter()
            .any(|p| close(p.x, 0.0, 1e-12) && close(p.y, 2.0, 1e-12))
    );
    assert!(
        pts.iter()
            .any(|p| close(p.x, 6.0, 1e-12) && close(p.y, 2.0, 1e-12))
    );

    // 弧与弧
    let arc2 = Geometry::Arc(Arc::new(pt(5.0, 0.0), 5.0, FRAC_PI_2, FRAC_PI_2).unwrap());
    let pts = arc.intersect_with(&arc2);
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].x, 2.5, 1e-9) && close(pts[0].y, 5.0 * 3.0_f64.sqrt() / 2.0, 1e-9));
}

#[test]
fn distance_to_point_for_all_geometries() {
    // 线段
    let g = line(0.0, 0.0, 10.0, 0.0);
    assert_eq!(g.distance_to_point(pt(5.0, 3.0)), 3.0);
    assert_eq!(g.distance_to_point(pt(-3.0, 4.0)), 5.0);

    // 圆
    let g = Geometry::Circle(Circle::new(pt(0.0, 0.0), 5.0).unwrap());
    assert!(close(g.distance_to_point(pt(0.0, 8.0)), 3.0, 1e-12));
    assert!(close(g.distance_to_point(pt(0.0, 2.0)), 3.0, 1e-12)); // 圆内
    assert!(close(g.distance_to_point(pt(0.0, 0.0)), 5.0, 1e-12));

    // 弧：只在前 90°
    let arc = Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, FRAC_PI_2).unwrap());
    // (3,4) 在弧上 → 距离 0
    assert!(arc.distance_to_point(pt(3.0, 4.0)) < 1e-9);
    // (-4,-3) 方向不在弧区间 → 取到最近端点 (0,5)/(5,0) 的距离
    let expected =
        distance(pt(-4.0, -3.0), pt(5.0, 0.0)).min(distance(pt(-4.0, -3.0), pt(0.0, 5.0)));
    assert!(close(
        arc.distance_to_point(pt(-4.0, -3.0)),
        expected,
        1e-12
    ));

    // 多段线（开口）
    let pl = Geometry::Polyline(Polyline::new(
        vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0)],
        false,
    ));
    assert!(close(pl.distance_to_point(pt(2.0, 2.0)), 2.0, 1e-12));
    assert!(close(pl.distance_to_point(pt(12.0, 5.0)), 2.0, 1e-12));
}

// ---------- 夹点编辑 ----------

#[test]
fn grips_and_move_grip_for_each_geometry() {
    // 线段
    let g = line(0.0, 0.0, 10.0, 0.0);
    assert_eq!(g.grips(), vec![pt(0.0, 0.0), pt(10.0, 0.0)]);
    assert_eq!(
        g.move_grip(0, pt(-5.0, 1.0)),
        Some(line(-5.0, 1.0, 10.0, 0.0))
    );
    assert_eq!(
        g.move_grip(1, pt(20.0, 0.0)),
        Some(line(0.0, 0.0, 20.0, 0.0))
    );
    assert_eq!(g.move_grip(2, pt(0.0, 0.0)), None);

    // 圆：圆心移动 / 象限点改半径 / 半径 0 拒绝
    let g = Geometry::Circle(Circle::new(pt(1.0, 2.0), 3.0).unwrap());
    let grips = g.grips();
    assert_eq!(grips.len(), 5);
    assert_eq!(grips[0], pt(1.0, 2.0));
    assert!(close(grips[1].x, 4.0, 1e-12) && close(grips[1].y, 2.0, 1e-12));
    assert!(close(grips[2].x, 1.0, 1e-12) && close(grips[2].y, 5.0, 1e-12));
    let moved = g.move_grip(0, pt(5.0, 6.0)).unwrap();
    let Geometry::Circle(c) = moved else { panic!() };
    assert_eq!(c.center(), pt(5.0, 6.0));
    assert_eq!(c.radius(), 3.0);
    let resized = g.move_grip(1, pt(11.0, 2.0)).unwrap();
    let Geometry::Circle(c) = resized else {
        panic!()
    };
    assert!(close(c.radius(), 10.0, 1e-12));
    assert_eq!(c.center(), pt(1.0, 2.0));
    assert_eq!(g.move_grip(2, pt(1.0, 2.0)), None); // 半径 0

    // 圆弧：移动圆心 / 起点 / 终点
    let g = Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, FRAC_PI_2).unwrap());
    let grips = g.grips();
    assert_eq!(grips[0], pt(0.0, 0.0));
    assert!(close(grips[1].x, 5.0, 1e-12) && close(grips[1].y, 0.0, 1e-12));
    assert!(close(grips[2].x, 0.0, 1e-12) && close(grips[2].y, 5.0, 1e-12));
    let Geometry::Arc(moved) = g.move_grip(0, pt(10.0, 10.0)).unwrap() else {
        panic!()
    };
    assert_eq!(moved.center(), pt(10.0, 10.0));
    assert_eq!(moved.radius(), 5.0);
    // 终点拖到 180°：0° → 180° 逆时针 = 半圆
    let Geometry::Arc(half) = g.move_grip(2, pt(-5.0, 0.0)).unwrap() else {
        panic!()
    };
    assert!(close(half.sweep_angle(), PI, 1e-12));
    assert!(close(half.start_angle(), 0.0, 1e-12));
    // 起点拖到 90°，终点仍在 90° → 零扫描无效
    assert_eq!(g.move_grip(1, pt(0.0, 5.0)), None);
    // 起点拖到 45°：扫描角从 90° 缩到 45°
    let Geometry::Arc(shrunk) = g
        .move_grip(1, pt(5.0 * FRAC_PI_4.cos(), 5.0 * FRAC_PI_4.sin()))
        .unwrap()
    else {
        panic!()
    };
    assert!(close(shrunk.start_angle(), FRAC_PI_4, 1e-9));
    assert!(close(shrunk.sweep_angle(), FRAC_PI_4, 1e-9));

    // 顺时针弧拖终点：0° 顺时针到 -90°
    let cw = Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, -FRAC_PI_2).unwrap());
    let Geometry::Arc(cw_quarter) = cw.move_grip(2, pt(0.0, -5.0)).unwrap() else {
        panic!()
    };
    // 顺时针方向保持：0° 顺时针到 -90°
    assert!(close(cw_quarter.sweep_angle(), -FRAC_PI_2, 1e-12));

    // 多段线：移动顶点保持闭合标志
    let pl = Geometry::Polyline(Polyline::new(
        vec![pt(0.0, 0.0), pt(5.0, 0.0), pt(5.0, 5.0)],
        true,
    ));
    assert_eq!(pl.grips().len(), 3);
    let Geometry::Polyline(edited) = pl.move_grip(1, pt(6.0, 1.0)).unwrap() else {
        panic!()
    };
    assert_eq!(edited.points[1], pt(6.0, 1.0));
    assert!(edited.closed);
    assert_eq!(pl.move_grip(3, pt(0.0, 0.0)), None);
}

// ---------- 拾取 ----------

#[test]
fn pick_topmost_and_rect_selection() {
    let mut doc = Document::new();
    let a = add(&mut doc, line(0.0, 0.0, 10.0, 0.0));
    let b = add(&mut doc, line(0.0, 5.0, 10.0, 5.0));
    let c = add(
        &mut doc,
        Geometry::Circle(Circle::new(pt(50.0, 50.0), 5.0).unwrap()),
    );
    let d = add(&mut doc, line(20.0, 20.0, 30.0, 30.0));
    assert_eq!(pick_topmost(&doc, pt(25.0, 25.0), 0.5), Some(d));

    // 点选：线段上
    assert_eq!(pick_topmost(&doc, pt(5.0, 0.2), 1.0), Some(a));
    assert_eq!(pick_topmost(&doc, pt(5.0, 4.8), 1.0), Some(b));
    // 等距优先较小 EntityId（(5, 2.5) 距两条线均为 2.5）
    assert_eq!(pick_topmost(&doc, pt(5.0, 2.5), 3.0), Some(a.min(b)));
    // 容差外 → None
    assert_eq!(pick_topmost(&doc, pt(5.0, 2.5), 2.0), None);
    // 圆的圆周上
    assert_eq!(pick_topmost(&doc, pt(55.0, 50.0), 0.5), Some(c));
    // 圆心处距圆周 5 → 容差 1 不命中
    assert_eq!(pick_topmost(&doc, pt(50.0, 50.0), 1.0), None);

    // 窗选：完全包含 d 与 a、b 的矩形
    let rect = Aabb::new(pt(-1.0, -1.0), pt(11.0, 6.0)).unwrap();
    let mut expected = vec![a, b];
    expected.sort_unstable();
    assert_eq!(pick_in_rect(&doc, &rect, RectSelectMode::Window), expected);
    // 部分相交（rect 只切到线段一端）→ 窗选不含，交叉选含
    let partial = Aabb::new(pt(5.0, -1.0), pt(15.0, 1.0)).unwrap();
    assert!(pick_in_rect(&doc, &partial, RectSelectMode::Window).is_empty());
    assert_eq!(
        pick_in_rect(&doc, &partial, RectSelectMode::Crossing),
        vec![a]
    );
    // 交叉选：矩形完全在圆内部（不碰圆周）→ 不选
    let inside_circle = Aabb::new(pt(49.0, 49.0), pt(51.0, 51.0)).unwrap();
    assert!(pick_in_rect(&doc, &inside_circle, RectSelectMode::Crossing).is_empty());
    // 交叉选：圆周穿过矩形
    let cross_circle = Aabb::new(pt(54.0, 44.0), pt(60.0, 56.0)).unwrap();
    assert_eq!(
        pick_in_rect(&doc, &cross_circle, RectSelectMode::Crossing),
        vec![c]
    );

    // 隐藏 / 锁定图层上的实体不可拾取
    let hidden = doc
        .transact(|tx| tx.add_layer("Hidden", Color::WHITE))
        .unwrap();
    let locked = doc
        .transact(|tx| tx.add_layer("Locked", Color::WHITE))
        .unwrap();
    let h_ent = doc
        .transact(|tx| tx.add_entity(line(-50.0, -50.0, -40.0, -50.0), hidden))
        .unwrap();
    let l_ent = doc
        .transact(|tx| tx.add_entity(line(-50.0, -60.0, -40.0, -60.0), locked))
        .unwrap();
    doc.transact(|tx| {
        tx.set_layer_visible(hidden, false)?;
        tx.set_layer_locked(locked, true)
    })
    .unwrap();
    assert_eq!(pick_topmost(&doc, pt(-45.0, -50.0), 1.0), None);
    assert_eq!(pick_topmost(&doc, pt(-45.0, -60.0), 1.0), None);
    let all = Aabb::new(pt(-100.0, -100.0), pt(100.0, 100.0)).unwrap();
    let picked = pick_in_rect(&doc, &all, RectSelectMode::Window);
    assert!(!picked.contains(&h_ent) && !picked.contains(&l_ent));
}

// ---------- 对象捕捉 ----------

#[test]
fn snap_endpoints_midpoints_centers() {
    let mut doc = Document::new();
    add(&mut doc, line(0.0, 0.0, 10.0, 0.0));
    add(
        &mut doc,
        Geometry::Circle(Circle::new(pt(50.0, 50.0), 10.0).unwrap()),
    );
    add(
        &mut doc,
        Geometry::Arc(Arc::new(pt(-50.0, 0.0), 10.0, 0.0, FRAC_PI_2).unwrap()),
    );
    add(
        &mut doc,
        Geometry::Polyline(Polyline::new(
            vec![pt(0.0, 30.0), pt(10.0, 30.0), pt(10.0, 40.0)],
            false,
        )),
    );

    // 端点
    let r = snap(&doc, pt(0.3, 0.2), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Endpoint);
    assert_eq!(r.point, pt(0.0, 0.0));
    let r = snap(&doc, pt(9.9, -0.2), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Endpoint);
    assert_eq!(r.point, pt(10.0, 0.0));

    // 中点
    let r = snap(&doc, pt(5.1, 0.4), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Midpoint);
    assert_eq!(r.point, pt(5.0, 0.0));

    // 圆心
    let r = snap(&doc, pt(50.4, 49.7), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Center);
    assert_eq!(r.point, pt(50.0, 50.0));

    // 圆弧中点（45° 处）
    let arc_mid = pt(-50.0 + 10.0 * (PI / 4.0).cos(), 10.0 * (PI / 4.0).sin());
    let r = snap(
        &doc,
        arc_mid + (pt(0.3, 0.2) - pt(0.0, 0.0)),
        2.0,
        SnapOptions::ALL,
    )
    .unwrap();
    assert_eq!(r.kind, SnapType::Midpoint);
    assert!(close(r.point.x, arc_mid.x, 1e-9) && close(r.point.y, arc_mid.y, 1e-9));

    // 多段线顶点与段中点
    let r = snap(&doc, pt(10.2, 30.1), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Endpoint);
    assert_eq!(r.point, pt(10.0, 30.0));
    let r = snap(&doc, pt(10.2, 35.1), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Midpoint);
    assert_eq!(r.point, pt(10.0, 35.0));

    // 关闭某类捕捉后不再生效
    let no_center = SnapOptions {
        center: false,
        ..SnapOptions::ALL
    };
    assert!(snap(&doc, pt(50.2, 50.2), 2.0, no_center).is_none());
    assert!(snap(&doc, pt(0.0, 0.0), 2.0, SnapOptions::NONE).is_none());
    // 容差外 → None
    assert!(snap(&doc, pt(5.0, 5.0), 2.0, SnapOptions::ALL).is_none());
}

#[test]
fn snap_intersection_wins_priority_and_respects_tolerance() {
    let mut doc = Document::new();
    add(&mut doc, line(0.0, 0.0, 10.0, 10.0));
    add(&mut doc, line(0.0, 10.0, 10.0, 0.0));

    // 交点 (5,5)
    let r = snap(&doc, pt(5.3, 4.8), 0.5, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Intersection);
    assert!(close(r.point.x, 5.0, 1e-12) && close(r.point.y, 5.0, 1e-12));

    // 关闭交点捕捉 → 光标附近没有其他捕捉点 → None
    let no_intersection = SnapOptions {
        intersection: false,
        ..SnapOptions::ALL
    };
    // 容差 0.3 时交点（距光标约 0.36）不在范围内 → None
    assert!(snap(&doc, pt(5.3, 4.8), 0.3, no_intersection).is_none());
    // 放宽容差后命中的是两条线的中点 (5,5)，而不是交点
    let r = snap(&doc, pt(5.3, 4.8), 0.5, no_intersection).unwrap();
    assert_eq!(r.kind, SnapType::Midpoint);

    // 端点与交点等距（光标放在两候选正中）→ 端点优先
    let mut doc = Document::new();
    add(&mut doc, line(0.0, 0.0, 10.0, 0.0));
    add(&mut doc, line(5.0, -5.0, 5.0, 5.0)); // 竖线与水平线在中点 (5,0) 相交，也是水平线中点
    // 光标放在端点 (0,0) 和附近无交点处，验证端点优先于其它更远类型不会发生：直接验证最近者胜出
    let r = snap(&doc, pt(0.2, 0.0), 5.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Endpoint);
    assert_eq!(r.point, pt(0.0, 0.0));

    // 距离相同：线端点 (5,5) 与另一条线中点 (5,5)? 构造等距端点 vs 中点：
    // 线段 A: (0,0)-(4,0) 中点 (2,0)；光标 (1,0) 距端点 (0,0) 与中点 (2,0) 各 1 → 端点优先
    let mut doc = Document::new();
    add(&mut doc, line(0.0, 0.0, 4.0, 0.0));
    let r = snap(&doc, pt(1.0, 0.0), 2.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Endpoint);
    assert_eq!(r.point, pt(0.0, 0.0));
}

// ---------- 属性测试 ----------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn segment_intersections_lie_on_both_segments(
        a0 in -100.0f64..100.0, a1 in -100.0f64..100.0,
        b0 in -100.0f64..100.0, b1 in -100.0f64..100.0,
        c0 in -100.0f64..100.0, c1 in -100.0f64..100.0,
        d0 in -100.0f64..100.0, d1 in -100.0f64..100.0,
    ) {
        let a = Segment::new(pt(a0, a1), pt(b0, b1));
        let b = Segment::new(pt(c0, c1), pt(d0, d1));
        for p in intersect_segments(&a, &b) {
            prop_assert!(a.distance_to_point(p) <= 1e-7 * (1.0 + p.x.abs().max(p.y.abs())));
            prop_assert!(b.distance_to_point(p) <= 1e-7 * (1.0 + p.x.abs().max(p.y.abs())));
        }
    }

    #[test]
    fn circle_circle_intersections_lie_on_both_circles(
        cx in -50.0f64..50.0, cy in -50.0f64..50.0, r1 in 0.5f64..50.0,
        dx in -50.0f64..50.0, dy in -50.0f64..50.0, r2 in 0.5f64..50.0,
    ) {
        let a = Circle::new(pt(cx, cy), r1).unwrap();
        let b = Circle::new(pt(cx + dx, cy + dy), r2).unwrap();
        for p in intersect_circle_circle(&a, &b) {
            prop_assert!(close(distance(p, a.center()), r1, 1e-7));
            prop_assert!(close(distance(p, b.center()), r2, 1e-7));
        }
    }

    #[test]
    fn pick_finds_nearest_entity(
        px in -50.0f64..50.0,
        py in -50.0f64..50.0,
        tolerance in 0.5f64..20.0,
    ) {
        let mut doc = Document::new();
        let geoms = [
            line(0.0, 0.0, 40.0, 0.0),
            line(10.0, -20.0, 10.0, 20.0),
            Geometry::Circle(Circle::new(pt(25.0, 15.0), 6.0).unwrap()),
            Geometry::Arc(Arc::new(pt(-10.0, 10.0), 8.0, 0.0, TAU * 0.6).unwrap()),
            Geometry::Polyline(Polyline::new(vec![pt(-20.0, -20.0), pt(-5.0, -15.0), pt(-15.0, -5.0)], false)),
        ];
        let ids: Vec<_> = geoms.iter().map(|g| add(&mut doc, g.clone())).collect();
        let cursor = pt(px, py);
        let picked = pick_topmost(&doc, cursor, tolerance);
        let mut best: Option<(f64, usize)> = None;
        for (i, g) in geoms.iter().enumerate() {
            let d = g.distance_to_point(cursor);
            if d <= tolerance && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, i));
            }
        }
        match (picked, best) {
            (None, None) => {}
            (Some(id), Some((_, i))) => prop_assert_eq!(id, ids[i]),
            other => prop_assert!(false, "pick mismatch: {:?}", other),
        }
    }
}

#[test]
fn snap_quadrant_points_and_option_semantics() {
    use cad_core::Ellipse;

    let mut doc = Document::new();
    add(
        &mut doc,
        Geometry::Ellipse(Ellipse::new(pt(0.0, 0.0), 10.0, 5.0, 0.0).unwrap()),
    );
    add(
        &mut doc,
        Geometry::Circle(Circle::new(pt(100.0, 100.0), 10.0).unwrap()),
    );
    add(
        &mut doc,
        Geometry::Arc(Arc::new(pt(-100.0, 0.0), 10.0, 0.0, 2.0).unwrap()),
    );

    // 椭圆四个象限点语义为 Quadrant，而不是 Endpoint
    let r = snap(&doc, pt(10.1, 0.2), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Quadrant);
    assert!(close(r.point.x, 10.0, 1e-9) && close(r.point.y, 0.0, 1e-9));
    let r = snap(&doc, pt(0.1, 5.1), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Quadrant);
    assert!(close(r.point.x, 0.0, 1e-9) && close(r.point.y, 5.0, 1e-9));

    // 关闭象限捕捉后，椭圆象限点不再被当作 Endpoint 命中
    let no_quadrant = SnapOptions {
        quadrant: false,
        ..SnapOptions::ALL
    };
    assert!(snap(&doc, pt(10.1, 0.2), 1.0, no_quadrant).is_none());
    let endpoint_only = SnapOptions {
        endpoint: true,
        ..SnapOptions::NONE
    };
    assert!(snap(&doc, pt(10.1, 0.2), 1.0, endpoint_only).is_none());

    // 圆与圆弧的象限点（圆弧仅包含落在角度区间内的象限点）
    let r = snap(&doc, pt(110.1, 100.2), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Quadrant);
    assert!(close(r.point.x, 110.0, 1e-9) && close(r.point.y, 100.0, 1e-9));
    let r = snap(&doc, pt(-100.1, 10.1), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Quadrant);
    assert!(close(r.point.x, -100.0, 1e-9) && close(r.point.y, 10.0, 1e-9));

    assert!(SnapOptions::ALL.enabled(SnapType::Quadrant));
    assert!(!SnapOptions::NONE.enabled(SnapType::Quadrant));
}

#[test]
fn snap_dense_intersections_respect_candidate_limit() {
    // 40 条过同一点的直线：候选数超过 32 上限，截断后仍应捕捉到公共交点
    let mut doc = Document::new();
    for index in 0..40 {
        let angle = PI * (index as f64 + 0.5) / 40.0;
        let dx = 10.0 * angle.cos();
        let dy = 10.0 * angle.sin();
        add(&mut doc, line(-dx, -dy, dx, dy));
    }
    let r = snap(&doc, pt(0.05, 0.02), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Intersection);
    assert!(close(r.point.x, 0.0, 1e-9) && close(r.point.y, 0.0, 1e-9));

    // 18 条水平 + 18 条垂直网格线（共 36 个候选）：光标靠近原点交点时应命中
    let mut doc = Document::new();
    for index in 0..18 {
        let offset = -0.9 + index as f64 * 0.1;
        add(&mut doc, line(-5.0, offset, 5.0, offset));
        add(&mut doc, line(offset, -5.0, offset, 5.0));
    }
    let r = snap(&doc, pt(0.02, 0.04), 1.0, SnapOptions::ALL).unwrap();
    assert_eq!(r.kind, SnapType::Intersection);
    assert!(close(r.point.x, 0.0, 1e-9) && close(r.point.y, 0.0, 1e-9));
}
