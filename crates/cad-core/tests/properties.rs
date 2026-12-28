//! proptest 属性测试：几何原语、稳健谓词、变换。

use cad_core::{
    Aabb, Arc, Circle, Point2, Polyline, Segment, Transform2, distance, incircle, orient2d, pt,
};
use proptest::prelude::*;
use std::f64::consts::TAU;

fn sign(x: f64) -> i8 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

fn assert_point_close(a: Point2, b: Point2, tol: f64) {
    assert!(
        close(a.x, b.x, tol) && close(a.y, b.y, tol),
        "expected ({}, {}) ≈ ({}, {}) (tol {tol})",
        a.x,
        a.y,
        b.x,
        b.y
    );
}

// ---------- 生成策略 ----------

fn point() -> impl Strategy<Value = Point2> {
    (-1.0e6f64..1.0e6, -1.0e6f64..1.0e6).prop_map(|(x, y)| pt(x, y))
}

fn int_point() -> impl Strategy<Value = Point2> {
    (-500i32..500, -500i32..500).prop_map(|(x, y)| pt(x as f64, y as f64))
}

fn small_offset() -> impl Strategy<Value = Point2> {
    (-100.0f64..100.0, -100.0f64..100.0).prop_map(|(x, y)| pt(x, y))
}

fn angle() -> impl Strategy<Value = f64> {
    -TAU..TAU
}

fn positive() -> impl Strategy<Value = f64> {
    1e-3f64..1e4
}

fn sweep() -> impl Strategy<Value = f64> {
    prop_oneof![1e-3f64..TAU, -TAU..-1e-3f64]
}

fn segment() -> impl Strategy<Value = Segment> {
    (point(), point()).prop_map(|(a, b)| Segment::new(a, b))
}

/// 随机相似变换：平移 → 旋转 → 统一缩放 → 可选镜像。
fn similarity_transform() -> impl Strategy<Value = Transform2> {
    (point(), angle(), 0.1f64..10.0, any::<bool>()).prop_map(|(offset, rot, scale, reflect)| {
        let t = Transform2::translation(offset.coords)
            .then(&Transform2::rotation(rot))
            .then(&Transform2::uniform_scaling(scale));
        if reflect {
            t.then(&Transform2::mirror_x())
        } else {
            t
        }
    })
}

fn transformed(p: Point2, offset: Point2) -> Point2 {
    pt(p.x + offset.x, p.y + offset.y)
}

/// 以坐标量级为基准的绝对容差：坐标很大时 f64 的 ulp 也随之变大（约 `|coord| * 2.2e-16`）。
fn abs_tol(scale: f64) -> f64 {
    1e-9 * (1.0 + scale)
}

fn coord_scale(p: Point2) -> f64 {
    p.x.abs().max(p.y.abs())
}

proptest! {
    // ---------- 稳健谓词 ----------

    #[test]
    fn orient2d_is_antisymmetric(a in point(), b in point(), c in point()) {
        prop_assert_eq!(sign(orient2d(a, b, c)), -sign(orient2d(a, c, b)));
    }

    #[test]
    fn orient2d_matches_naive_on_small_integers(
        a in int_point(),
        b in int_point(),
        c in int_point(),
    ) {
        let naive = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        prop_assert_eq!(sign(orient2d(a, b, c)), sign(naive));
    }

    #[test]
    fn orient2d_collinear_integer_points_are_exact_zero(
        a in int_point(),
        dir in (-10i32..=10, -10i32..=10),
        t1 in -100i32..=100,
        t2 in -100i32..=100,
    ) {
        let b = pt(a.x + (dir.0 * t1) as f64, a.y + (dir.1 * t1) as f64);
        let c = pt(a.x + (dir.0 * t2) as f64, a.y + (dir.1 * t2) as f64);
        prop_assert_eq!(orient2d(a, b, c), 0.0);
    }

    #[test]
    fn orient2d_is_translation_invariant_on_integers(
        a in int_point(),
        b in int_point(),
        c in int_point(),
        shift in int_point(),
    ) {
        let expected = sign(orient2d(a, b, c));
        let actual = sign(orient2d(
            transformed(a, shift),
            transformed(b, shift),
            transformed(c, shift),
        ));
        prop_assert_eq!(expected, actual);
    }

    #[test]
    fn incircle_is_cyclic_invariant(
        a in int_point(),
        b in int_point(),
        c in int_point(),
        d in int_point(),
    ) {
        let s = sign(incircle(a, b, c, d));
        prop_assert_eq!(s, sign(incircle(b, c, a, d)));
        prop_assert_eq!(s, sign(incircle(c, a, b, d)));
    }

    #[test]
    fn incircle_is_translation_invariant_on_integers(
        a in int_point(),
        b in int_point(),
        c in int_point(),
        d in int_point(),
        shift in int_point(),
    ) {
        let expected = sign(incircle(a, b, c, d));
        let actual = sign(incircle(
            transformed(a, shift),
            transformed(b, shift),
            transformed(c, shift),
            transformed(d, shift),
        ));
        prop_assert_eq!(expected, actual);
    }

    // ---------- 线段 ----------

    #[test]
    fn segment_length_properties(a in point(), b in point()) {
        let s = Segment::new(a, b);
        prop_assert!(s.length() >= 0.0);
        prop_assert!(close(s.length(), s.reversed().length(), 1e-12));
        prop_assert!(close(s.length() * s.length(), s.length_squared(), 1e-9));
    }

    #[test]
    fn segment_point_at_endpoints(a in point(), b in point()) {
        let s = Segment::new(a, b);
        assert_point_close(s.point_at(0.0), a, 1e-12);
        assert_point_close(s.point_at(1.0), b, 1e-12);
    }

    #[test]
    fn segment_closest_point_is_no_farther_than_endpoints(s in segment(), p in point()) {
        let c = s.closest_point(p);
        let d = s.distance_to_point(p);
        let d_start = distance(p, s.start);
        let d_end = distance(p, s.end);
        prop_assert!(d <= d_start + 1e-9 * (1.0 + d_start));
        prop_assert!(d <= d_end + 1e-9 * (1.0 + d_end));

        let scale = 1.0
            + s.start.x.abs().max(s.start.y.abs()).max(s.end.x.abs()).max(s.end.y.abs());
        prop_assert!(s.bounding_box().expanded(1e-12 * scale).contains_point(c));
    }

    #[test]
    fn segment_translation_preserves_length(a in point(), b in point(), offset in small_offset()) {
        let s = Segment::new(a, b);
        let moved = s.transformed(&Transform2::translation(offset.coords));
        prop_assert!(close(s.length(), moved.length(), 1e-6));
    }

    #[test]
    fn segment_direction_is_unit(a in point(), b in point()) {
        let s = Segment::new(a, b);
        match s.direction() {
            Some(dir) => prop_assert!(close(dir.norm(), 1.0, 1e-12)),
            None => prop_assert_eq!(a, b),
        }
    }

    // ---------- 圆 ----------

    #[test]
    fn circle_point_at_angle_is_on_circle(c in point(), r in positive(), a in angle()) {
        let circle = Circle::new(c, r).unwrap();
        let p = circle.point_at_angle(a);
        let tol = abs_tol(coord_scale(c).max(r));
        prop_assert!((distance(c, p) - r).abs() <= tol);
        prop_assert!(circle.bounding_box().expanded(tol).contains_point(p));
        prop_assert!(circle.contains_point(c));
        prop_assert!(!circle.contains_point(pt(c.x + 2.0 * r + 1.0, c.y)));
    }

    #[test]
    fn circle_similarity_transform(c in point(), r in positive(), t in similarity_transform()) {
        let circle = Circle::new(c, r).unwrap();
        let sim = t.similarity().unwrap();
        let moved = circle.transformed(&t).unwrap();
        assert_point_close(moved.center(), t.transform_point(c), 1e-9);
        prop_assert!(close(moved.radius(), r * sim.scale, 1e-9));
    }

    // ---------- 圆弧 ----------

    #[test]
    fn arc_point_at_is_on_circle(
        c in point(),
        r in positive(),
        start in angle(),
        sw in sweep(),
        t in 0.0f64..=1.0,
    ) {
        let arc = Arc::new(c, r, start, sw).unwrap();
        let p = arc.point_at(t);
        let tol = abs_tol(coord_scale(c).max(r));
        prop_assert!((distance(c, p) - r).abs() <= tol);
        prop_assert!((p - arc.point_at_angle(start + sw * t)).norm() <= tol);
    }

    #[test]
    fn arc_length_and_bounding_box(
        c in point(),
        r in positive(),
        start in angle(),
        sw in sweep(),
        t in 0.0f64..=1.0,
    ) {
        let arc = Arc::new(c, r, start, sw).unwrap();
        prop_assert!(close(arc.length(), r * sw.abs(), 1e-12));
        let bb = arc.bounding_box().expanded(abs_tol(coord_scale(c).max(r)));
        prop_assert!(bb.contains_point(arc.point_at(t)));
        prop_assert!(bb.contains_point(arc.start_point()));
        prop_assert!(bb.contains_point(arc.end_point()));
    }

    #[test]
    fn arc_similarity_transform_maps_points(
        c in point(),
        r in positive(),
        start in angle(),
        sw in sweep(),
        t in similarity_transform(),
        u in 0.0f64..=1.0,
    ) {
        let arc = Arc::new(c, r, start, sw).unwrap();
        let sim = t.similarity().unwrap();
        let moved = arc.transformed(&t).unwrap();
        let tol = abs_tol(coord_scale(moved.center()).max(moved.radius()));
        prop_assert!((moved.point_at(u) - t.transform_point(arc.point_at(u))).norm() <= tol);
        prop_assert!(close(moved.length(), arc.length() * sim.scale, 1e-9));
    }

    #[test]
    fn full_circle_arc_matches_circle(
        c in point(),
        r in positive(),
        start in angle(),
    ) {
        for sw in [TAU, -TAU] {
            let arc = Arc::new(c, r, start, sw).unwrap();
            let circle = Circle::new(c, r).unwrap();
            let a = arc.bounding_box();
            let b = circle.bounding_box();
            let tol = abs_tol(coord_scale(c) + r);
            for (pa, pb) in [(a.min, b.min), (a.max, b.max), (arc.start_point(), arc.end_point())] {
                prop_assert!((pa - pb).norm() <= tol);
            }
        }
    }

    // ---------- 多段线 ----------

    #[test]
    fn polyline_invariants(
        points in prop::collection::vec(point(), 0..12),
        closed in any::<bool>(),
        offset in small_offset(),
    ) {
        let pl = Polyline::new(points.clone(), closed);
        let segs = pl.segments();
        let expected = if points.len() < 2 {
            0
        } else if closed && points.len() > 2 {
            points.len()
        } else {
            points.len() - 1
        };
        prop_assert_eq!(segs.len(), expected);

        let sum: f64 = segs.iter().map(Segment::length).sum();
        prop_assert!(close(pl.length(), sum, 1e-12));

        let moved = pl.transformed(&Transform2::translation(offset.coords));
        prop_assert!(close(pl.length(), moved.length(), 1e-6));

        match pl.bounding_box() {
            Some(bb) => {
                for p in &points {
                    prop_assert!(bb.contains_point(*p));
                }
            }
            None => prop_assert!(points.is_empty()),
        }
    }

    // ---------- 包围盒 ----------

    #[test]
    fn aabb_properties(
        points in prop::collection::vec(point(), 1..20),
        other in prop::collection::vec(point(), 1..20),
    ) {
        let a = Aabb::from_points(points.iter().copied()).unwrap();
        for p in &points {
            prop_assert!(a.contains_point(*p));
        }
        let b = Aabb::from_points(other.iter().copied()).unwrap();
        let u = a.union(&b);
        prop_assert!(u.contains_point(a.min));
        prop_assert!(u.contains_point(a.max));
        prop_assert!(u.contains_point(b.min));
        prop_assert!(u.contains_point(b.max));
        prop_assert_eq!(a.intersects(&b), b.intersects(&a));
        let expanded = a.expanded(10.0);
        prop_assert!(expanded.contains_point(a.min));
        prop_assert!(expanded.contains_point(a.max));
    }

    // ---------- 变换 ----------

    #[test]
    fn transform_then_matches_sequential(
        p in point(),
        t1 in similarity_transform(),
        t2 in similarity_transform(),
    ) {
        let combined = t1.then(&t2);
        assert_point_close(
            combined.transform_point(p),
            t2.transform_point(t1.transform_point(p)),
            1e-8,
        );
    }

    #[test]
    fn transform_inverse_roundtrip(p in point(), t in similarity_transform()) {
        let inv = t.try_inverse().unwrap();
        assert_point_close(inv.transform_point(t.transform_point(p)), p, 1e-8);
        assert_point_close(t.transform_point(inv.transform_point(p)), p, 1e-8);
    }

    #[test]
    fn rotation_preserves_distance(a in point(), b in point(), ang in angle()) {
        let t = Transform2::rotation(ang);
        prop_assert!(close(
            distance(a, b),
            distance(t.transform_point(a), t.transform_point(b)),
            1e-9
        ));
    }

    #[test]
    fn about_transforms_fix_center(
        center in point(),
        ang in angle(),
        s in 0.1f64..10.0,
    ) {
        let r = Transform2::rotation_about(center, ang);
        assert_point_close(r.transform_point(center), center, 1e-9);

        let sc = Transform2::scaling_about(center, s, s * 2.0);
        assert_point_close(sc.transform_point(center), center, 1e-9);
        prop_assert!(!sc.is_similarity());
    }

    #[test]
    fn similarity_transform_contains_scale_and_translation(
        offset in point(),
        rot in angle(),
        scale in 0.1f64..10.0,
        reflect in any::<bool>(),
    ) {
        let t = Transform2::translation(offset.coords)
            .then(&Transform2::rotation(rot))
            .then(&Transform2::uniform_scaling(scale))
            .then(&if reflect {
                Transform2::mirror_x()
            } else {
                Transform2::identity()
            });
        let sim = t.similarity().unwrap();
        prop_assert!(close(sim.scale, scale, 1e-9));
        prop_assert_eq!(sim.reflected, reflect);
    }

    #[test]
    fn transform_aabb_contains_transformed_points(
        t in similarity_transform(),
        raw in prop::collection::vec(point(), 1..10),
    ) {
        let bb = Aabb::from_points(raw.iter().copied()).unwrap();
        let moved = t.transform_aabb(&bb);
        let eps = 1e-9 * (1.0 + moved.width().max(moved.height()));
        let padded = moved.expanded(eps);
        for p in &raw {
            prop_assert!(padded.contains_point(t.transform_point(*p)));
        }
    }
}
