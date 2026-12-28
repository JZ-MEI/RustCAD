//! 确定性的单元测试：已知值、边界与错误校验。

use cad_core::{
    Aabb, Arc, Circle, GeomError, Point2, Polyline, Segment, Transform2, cross, distance,
    distance_squared, dot, incircle, lerp, midpoint, orient2d, pt, vec2,
};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

fn assert_close(a: f64, b: f64, tol: f64) {
    assert!(close(a, b, tol), "expected {a} ≈ {b} (tol {tol})");
}

fn assert_point_close(a: Point2, b: Point2, tol: f64) {
    assert_close(a.x, b.x, tol);
    assert_close(a.y, b.y, tol);
}

#[test]
fn helpers_basics() {
    let a = pt(1.0, 2.0);
    let b = pt(4.0, 6.0);
    assert_eq!(distance(a, b), 5.0);
    assert_eq!(distance_squared(a, b), 25.0);
    assert_eq!(midpoint(a, b), pt(2.5, 4.0));
    assert_eq!(lerp(a, b, 0.5), pt(2.5, 4.0));
    assert_eq!(cross(vec2(1.0, 0.0), vec2(0.0, 1.0)), 1.0);
    assert_eq!(dot(vec2(1.0, 2.0), vec2(3.0, 4.0)), 11.0);
}

#[test]
fn predicates_known_cases() {
    // Shewchuk 经典反例：朴素浮点计算会得到非零值，稳健谓词必须精确返回 0。
    assert_eq!(orient2d(pt(0.5, 0.5), pt(12.0, 12.0), pt(24.0, 24.0)), 0.0);

    assert!(orient2d(pt(0.0, 0.0), pt(1.0, 0.0), pt(0.0, 1.0)) > 0.0);
    assert!(orient2d(pt(0.0, 0.0), pt(1.0, 0.0), pt(0.0, -1.0)) < 0.0);
    assert_eq!(orient2d(pt(0.0, 0.0), pt(2.0, 2.0), pt(5.0, 5.0)), 0.0);

    // 单位直角三角形 (0,0),(1,0),(0,1)：外接圆圆心 (0.5,0.5)，半径 √0.5。
    let (a, b, c) = (pt(0.0, 0.0), pt(1.0, 0.0), pt(0.0, 1.0));
    assert!(incircle(a, b, c, pt(0.5, 0.5)) > 0.0);
    assert!(incircle(a, b, c, pt(2.0, 2.0)) < 0.0);
    assert_eq!(incircle(a, b, c, pt(1.0, 1.0)), 0.0);
    // 顺时针三角形符号相反。
    assert!(incircle(a, c, b, pt(0.5, 0.5)) < 0.0);
}

#[test]
fn segment_basics() {
    let s = Segment::new(pt(0.0, 0.0), pt(3.0, 4.0));
    assert_eq!(s.length(), 5.0);
    assert_eq!(s.length_squared(), 25.0);
    assert_eq!(s.midpoint(), pt(1.5, 2.0));
    assert_eq!(s.vector(), vec2(3.0, 4.0));
    assert_point_close(s.point_at(0.5), pt(1.5, 2.0), 1e-12);
    // 投影超出终点时钳制到终点。
    assert_point_close(s.closest_point(pt(10.0, 0.0)), pt(3.0, 4.0), 1e-12);
    // (0,4) 到直线距离 = |cross| / |v| = 12/5。
    assert_close(s.distance_to_point(pt(0.0, 4.0)), 12.0 / 5.0, 1e-12);

    let degenerate = Segment::new(pt(1.0, 1.0), pt(1.0, 1.0));
    assert!(degenerate.is_degenerate());
    assert!(degenerate.direction().is_none());
    assert_eq!(degenerate.length(), 0.0);
    assert_eq!(degenerate.closest_point(pt(5.0, 5.0)), pt(1.0, 1.0));
}

#[test]
fn circle_validation() {
    let c = pt(0.0, 0.0);
    assert_eq!(
        Circle::new(c, 0.0).unwrap_err(),
        GeomError::InvalidRadius(0.0)
    );
    assert_eq!(
        Circle::new(c, -2.0).unwrap_err(),
        GeomError::InvalidRadius(-2.0)
    );
    assert_eq!(
        Circle::new(c, f64::INFINITY).unwrap_err(),
        GeomError::InvalidRadius(f64::INFINITY)
    );
    assert!(matches!(
        Circle::new(c, f64::NAN),
        Err(GeomError::InvalidRadius(r)) if r.is_nan()
    ));
    assert_eq!(
        Circle::new(pt(f64::NAN, 0.0), 1.0).unwrap_err(),
        GeomError::NonFinite
    );

    let circle = Circle::new(pt(1.0, 2.0), 2.0).unwrap();
    assert_eq!(circle.diameter(), 4.0);
    assert_close(circle.circumference(), 4.0 * PI, 1e-12);
    assert_close(circle.area(), 4.0 * PI, 1e-12);
    assert!(circle.contains_point(pt(1.0, 2.0)));
    assert!(circle.contains_point(pt(3.0, 2.0)));
    assert!(!circle.contains_point(pt(3.000_001, 2.0)));
}

#[test]
fn arc_validation() {
    let c = pt(0.0, 0.0);
    assert_eq!(
        Arc::new(c, 0.0, 0.0, 1.0).unwrap_err(),
        GeomError::InvalidRadius(0.0)
    );
    assert_eq!(
        Arc::new(c, -1.0, 0.0, 1.0).unwrap_err(),
        GeomError::InvalidRadius(-1.0)
    );
    assert_eq!(
        Arc::new(c, 1.0, 0.0, 0.0).unwrap_err(),
        GeomError::InvalidSweep(0.0)
    );
    assert_eq!(
        Arc::new(c, 1.0, 0.0, TAU + 0.1).unwrap_err(),
        GeomError::InvalidSweep(TAU + 0.1)
    );
    assert_eq!(
        Arc::new(c, 1.0, 0.0, -TAU - 0.1).unwrap_err(),
        GeomError::InvalidSweep(-TAU - 0.1)
    );
    assert_eq!(
        Arc::new(c, 1.0, f64::NAN, 1.0).unwrap_err(),
        GeomError::NonFinite
    );
    assert_eq!(
        Arc::new(pt(f64::INFINITY, 0.0), 1.0, 0.0, 1.0).unwrap_err(),
        GeomError::NonFinite
    );
    assert!(Arc::new(c, 1.0, 0.0, TAU).is_ok());
    assert!(Arc::new(c, 1.0, 0.0, -TAU).is_ok());
}

#[test]
fn arc_quarter_bounding_box() {
    // 逆时针 0 → π/2：第一象限。
    let arc = Arc::new(pt(0.0, 0.0), 1.0, 0.0, FRAC_PI_2).unwrap();
    let bb = arc.bounding_box();
    assert_close(bb.min.x, 0.0, 1e-12);
    assert_close(bb.min.y, 0.0, 1e-12);
    assert_close(bb.max.x, 1.0, 1e-12);
    assert_close(bb.max.y, 1.0, 1e-12);

    // 顺时针 0 → -π/2：第四象限。
    let cw = Arc::new(pt(0.0, 0.0), 1.0, 0.0, -FRAC_PI_2).unwrap();
    let bb = cw.bounding_box();
    assert_close(bb.min.x, 0.0, 1e-12);
    assert_close(bb.max.x, 1.0, 1e-12);
    assert_close(bb.min.y, -1.0, 1e-12);
    assert_close(bb.max.y, 0.0, 1e-12);

    // 跨过 +x 轴：起点 -π/4，扫描 +π/2，包含方向角 0，因此 max.x 达到 1。
    let cross = Arc::new(pt(0.0, 0.0), 1.0, -FRAC_PI_4, FRAC_PI_2).unwrap();
    let bb = cross.bounding_box();
    assert_close(bb.max.x, 1.0, 1e-12);
    assert_close(bb.min.x, FRAC_PI_4.cos(), 1e-12);
    assert_close(bb.max.y, FRAC_PI_4.sin(), 1e-12);
    assert_close(bb.min.y, -FRAC_PI_4.sin(), 1e-12);
}

#[test]
fn arc_contains_angle_directions() {
    let ccw = Arc::new(pt(0.0, 0.0), 1.0, 0.0, FRAC_PI_2).unwrap();
    assert!(ccw.contains_angle(0.0));
    assert!(ccw.contains_angle(FRAC_PI_2));
    assert!(ccw.contains_angle(FRAC_PI_4));
    assert!(!ccw.contains_angle(PI));
    assert!(!ccw.contains_angle(-FRAC_PI_4));

    let cw = Arc::new(pt(0.0, 0.0), 1.0, 0.0, -FRAC_PI_2).unwrap();
    assert!(cw.contains_angle(0.0));
    assert!(cw.contains_angle(-FRAC_PI_2));
    assert!(cw.contains_angle(-FRAC_PI_4));
    assert!(!cw.contains_angle(FRAC_PI_4));
    assert!(!cw.contains_angle(PI));
}

#[test]
fn circle_and_arc_reject_non_similarity_transforms() {
    let non_sim = Transform2::scaling(2.0, 1.0);
    assert!(!non_sim.is_similarity());
    let circle = Circle::new(pt(0.0, 0.0), 1.0).unwrap();
    assert!(circle.transformed(&non_sim).is_none());
    let arc = Arc::new(pt(0.0, 0.0), 1.0, 0.0, FRAC_PI_2).unwrap();
    assert!(arc.transformed(&non_sim).is_none());

    assert!(Transform2::uniform_scaling(0.0).similarity().is_none());
    // 负统一缩放 = 旋转 π + 正缩放，仍是相似变换。
    let flipped = Transform2::uniform_scaling(-2.0).similarity().unwrap();
    assert_close(flipped.scale, 2.0, 1e-12);
    assert!(!flipped.reflected);
    // 镜像：det < 0。
    let mirrored = Transform2::mirror_x().similarity().unwrap();
    assert_close(mirrored.scale, 1.0, 1e-12);
    assert!(mirrored.reflected);
}

#[test]
fn arc_transform_flips_sweep_on_mirror() {
    let arc = Arc::new(pt(0.0, 0.0), 2.0, 0.0, FRAC_PI_2).unwrap();
    let mirror_x = arc.transformed(&Transform2::mirror_x()).unwrap();
    assert!(!mirror_x.is_ccw());
    assert_close(mirror_x.sweep_angle(), -FRAC_PI_2, 1e-12);
    assert_point_close(mirror_x.start_point(), pt(2.0, 0.0), 1e-12);
    assert_point_close(mirror_x.end_point(), pt(0.0, -2.0), 1e-12);

    let moved = arc
        .transformed(&Transform2::translation(vec2(10.0, -5.0)))
        .unwrap();
    assert!(moved.is_ccw());
    assert_point_close(moved.center(), pt(10.0, -5.0), 1e-12);
    assert_point_close(moved.start_point(), pt(12.0, -5.0), 1e-12);
}

#[test]
fn polyline_triangle() {
    let tri = Polyline::new(vec![pt(0.0, 0.0), pt(3.0, 0.0), pt(0.0, 4.0)], true);
    assert_eq!(tri.point_count(), 3);
    assert_eq!(tri.segments().len(), 3);
    assert_eq!(tri.length(), 12.0);

    let open = Polyline::new(tri.points.clone(), false);
    assert_eq!(open.segments().len(), 2);
    assert_eq!(open.length(), 8.0);

    assert!(Polyline::new(vec![], false).bounding_box().is_none());
    assert!(Polyline::new(vec![], false).is_empty());
    // 两个点的“闭合”多段线不再追加首尾段。
    let two = Polyline::new(vec![pt(0.0, 0.0), pt(1.0, 0.0)], true);
    assert_eq!(two.segments().len(), 1);
}

#[test]
fn aabb_validation_and_basics() {
    assert_eq!(
        Aabb::new(pt(2.0, 0.0), pt(1.0, 0.0)).unwrap_err(),
        GeomError::InvalidAabb("x")
    );
    assert_eq!(
        Aabb::new(pt(0.0, 2.0), pt(0.0, 1.0)).unwrap_err(),
        GeomError::InvalidAabb("y")
    );
    assert_eq!(
        Aabb::new(pt(f64::NAN, 0.0), pt(1.0, 1.0)).unwrap_err(),
        GeomError::NonFinite
    );
    assert!(Aabb::new(pt(1.0, 1.0), pt(1.0, 1.0)).is_ok());
    assert!(Aabb::from_points(Vec::new()).is_none());

    let bb = Aabb::new(pt(0.0, 0.0), pt(4.0, 2.0)).unwrap();
    assert_eq!(bb.width(), 4.0);
    assert_eq!(bb.height(), 2.0);
    assert_eq!(bb.center(), pt(2.0, 1.0));
    assert!(bb.contains_point(pt(4.0, 2.0)));
    assert!(!bb.contains_point(pt(4.0, 2.000_001)));
    let expanded = bb.expanded(1.0);
    assert_eq!(expanded.min, pt(-1.0, -1.0));
    assert_eq!(expanded.max, pt(5.0, 3.0));
    assert_eq!(bb.expanded(-5.0), bb);
}

#[test]
fn transform_constructors_and_inverse() {
    let t = Transform2::translation(vec2(3.0, -4.0));
    assert_point_close(t.transform_point(pt(1.0, 2.0)), pt(4.0, -2.0), 1e-12);

    let r = Transform2::rotation(FRAC_PI_2);
    assert_point_close(r.transform_point(pt(1.0, 0.0)), pt(0.0, 1.0), 1e-12);

    assert_point_close(
        Transform2::mirror_x().transform_point(pt(1.0, 2.0)),
        pt(1.0, -2.0),
        1e-12,
    );
    assert_point_close(
        Transform2::mirror_y().transform_point(pt(1.0, 2.0)),
        pt(-1.0, 2.0),
        1e-12,
    );
    assert_eq!(Transform2::mirror_x().determinant(), -1.0);
    assert_eq!(Transform2::identity().determinant(), 1.0);

    assert!(Transform2::scaling(2.0, 0.0).try_inverse().is_none());
    assert!(Transform2::identity().try_inverse().is_some());

    let inv = t.try_inverse().unwrap();
    assert_point_close(
        inv.transform_point(t.transform_point(pt(7.0, -3.0))),
        pt(7.0, -3.0),
        1e-12,
    );

    // 向量不受平移影响。
    assert_eq!(t.transform_vector(vec2(1.0, 2.0)), vec2(1.0, 2.0));
}
