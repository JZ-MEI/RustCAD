//! 基本图元求交：线段、圆、圆弧两两组合。
//!
//! 所有结果点按几何位置去重；相切、端点接触、共线重叠均给出确定结果。

use super::{Arc, Circle, Point2, Segment, cross, distance, dot, orient2d, pt, vec2};

fn is_finite(p: Point2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn push_unique(out: &mut Vec<Point2>, p: Point2) {
    if !is_finite(p) {
        return;
    }
    let eps = 1e-9 * (1.0 + p.x.abs().max(p.y.abs()));
    if out.iter().all(|&q| distance(q, p) > eps) {
        out.push(p);
    }
}

/// 点是否在线段上（稳健方向谓词共线 + 包围盒判定）。
fn point_on_segment(seg: &Segment, p: Point2) -> bool {
    orient2d(seg.start, seg.end, p) == 0.0
        && p.x >= seg.start.x.min(seg.end.x)
        && p.x <= seg.start.x.max(seg.end.x)
        && p.y >= seg.start.y.min(seg.end.y)
        && p.y <= seg.start.y.max(seg.end.y)
}

fn same_point(a: Point2, b: Point2) -> bool {
    let eps = 1e-12 * (1.0 + a.x.abs().max(a.y.abs()).max(b.x.abs()).max(b.y.abs()));
    distance(a, b) <= eps
}

/// 两线段求交。
///
/// 真交叉返回一个交点；端点接触 / T 形接触返回接触点；
/// 共线重叠返回重叠区间的端点（去重）；不相交返回空。
pub fn intersect_segments(a: &Segment, b: &Segment) -> Vec<Point2> {
    let mut out = Vec::new();
    let ra = a.vector();
    let rb = b.vector();
    let a_degenerate = ra.x == 0.0 && ra.y == 0.0;
    let b_degenerate = rb.x == 0.0 && rb.y == 0.0;
    if a_degenerate && b_degenerate {
        if same_point(a.start, b.start) {
            push_unique(&mut out, a.start);
        }
        return out;
    }
    if a_degenerate {
        if point_on_segment(b, a.start) {
            push_unique(&mut out, a.start);
        }
        return out;
    }
    if b_degenerate {
        if point_on_segment(a, b.start) {
            push_unique(&mut out, b.start);
        }
        return out;
    }

    let o1 = orient2d(a.start, a.end, b.start);
    let o2 = orient2d(a.start, a.end, b.end);
    let o3 = orient2d(b.start, b.end, a.start);
    let o4 = orient2d(b.start, b.end, a.end);
    let s = |v: f64| -> i8 {
        if v > 0.0 {
            1
        } else if v < 0.0 {
            -1
        } else {
            0
        }
    };
    if s(o1) * s(o2) < 0 && s(o3) * s(o4) < 0 {
        // 真交叉：参数方程求解
        let denom = cross(ra, rb);
        let qp = b.start - a.start;
        let t = cross(qp, rb) / denom;
        push_unique(&mut out, a.point_at(t));
        return out;
    }
    // 端点接触 / 共线重叠 / T 接触
    for p in [a.start, a.end] {
        if point_on_segment(b, p) {
            push_unique(&mut out, p);
        }
    }
    for p in [b.start, b.end] {
        if point_on_segment(a, p) {
            push_unique(&mut out, p);
        }
    }
    out
}

/// 线段与圆求交（含相切，结果为 1 个点）。
pub fn intersect_segment_circle(seg: &Segment, circle: &Circle) -> Vec<Point2> {
    let mut out = Vec::new();
    let c = circle.center();
    let r = circle.radius();
    let d = seg.vector();
    let f = seg.start - c;
    let a = dot(d, d);
    if a == 0.0 {
        if (distance(seg.start, c) - r).abs() <= 1e-12 * (1.0 + r) {
            push_unique(&mut out, seg.start);
        }
        return out;
    }
    let b = 2.0 * dot(f, d);
    let cc = dot(f, f) - r * r;
    let disc = b * b - 4.0 * a * cc;
    let eps = 1e-12 * (b * b + (4.0 * a * cc).abs() + 1.0);
    if disc < -eps {
        return out;
    }
    if disc <= eps {
        let t = (-b / (2.0 * a)).clamp(0.0, 1.0);
        // 只有根确实落在（含容差的）线段参数范围内才计入
        if (-1e-9..=1.0 + 1e-9).contains(&(-b / (2.0 * a))) {
            push_unique(&mut out, seg.point_at(t));
        }
        return out;
    }
    let sqrt_disc = disc.sqrt();
    for t in [(-b - sqrt_disc) / (2.0 * a), (-b + sqrt_disc) / (2.0 * a)] {
        if (-1e-9..=1.0 + 1e-9).contains(&t) {
            push_unique(&mut out, seg.point_at(t.clamp(0.0, 1.0)));
        }
    }
    out
}

/// 两圆求交（含外切 / 内切；同心或重合返回空）。
pub fn intersect_circle_circle(a: &Circle, b: &Circle) -> Vec<Point2> {
    let mut out = Vec::new();
    let dv = b.center() - a.center();
    let d = dv.x.hypot(dv.y);
    let (r1, r2) = (a.radius(), b.radius());
    let scale = 1.0 + d + r1 + r2;
    if d == 0.0 {
        return out;
    }
    if d > r1 + r2 + 1e-12 * scale || d < (r1 - r2).abs() - 1e-12 * scale {
        return out;
    }
    let along = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
    let h_sq = r1 * r1 - along * along;
    let base = pt(
        a.center().x + dv.x * along / d,
        a.center().y + dv.y * along / d,
    );
    if h_sq <= 0.0 {
        if h_sq >= -1e-9 * r1 * r1 - 1e-12 * scale * scale {
            push_unique(&mut out, base);
        }
        return out;
    }
    let h = h_sq.sqrt();
    let offset = vec2(-dv.y / d * h, dv.x / d * h);
    push_unique(&mut out, base + offset);
    push_unique(&mut out, base - offset);
    out
}

fn angle_on_arc(arc: &Arc, p: Point2) -> bool {
    let c = arc.center();
    let angle = (p.y - c.y).atan2(p.x - c.x);
    arc.contains_angle(angle)
}

fn filter_arc(points: Vec<Point2>, arc: &Arc) -> Vec<Point2> {
    points
        .into_iter()
        .filter(|&p| angle_on_arc(arc, p))
        .collect()
}

/// 线段与圆弧求交（只保留落在圆弧角度区间内的交点）。
pub fn intersect_segment_arc(seg: &Segment, arc: &Arc) -> Vec<Point2> {
    let Ok(circle) = Circle::new(arc.center(), arc.radius()) else {
        return Vec::new();
    };
    filter_arc(intersect_segment_circle(seg, &circle), arc)
}

/// 圆与圆弧求交。
pub fn intersect_circle_arc(circle: &Circle, arc: &Arc) -> Vec<Point2> {
    let Ok(arc_circle) = Circle::new(arc.center(), arc.radius()) else {
        return Vec::new();
    };
    filter_arc(intersect_circle_circle(circle, &arc_circle), arc)
}

/// 两圆弧求交（必须同时落在两段弧的角度区间内）。
pub fn intersect_arc_arc(a: &Arc, b: &Arc) -> Vec<Point2> {
    let (Ok(ca), Ok(cb)) = (
        Circle::new(a.center(), a.radius()),
        Circle::new(b.center(), b.radius()),
    ) else {
        return Vec::new();
    };
    let points = intersect_circle_circle(&ca, &cb);
    points
        .into_iter()
        .filter(|&p| angle_on_arc(a, p) && angle_on_arc(b, p))
        .collect()
}
