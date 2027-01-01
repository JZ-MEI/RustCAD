//! 几何修改算法：偏移、修剪、延伸（纯几何，不依赖文档与撤销栈）。

use super::entity::Geometry;
use crate::geom::{
    Aabb, Arc, Circle, Ellipse, Point2, Polyline, Segment, Transform2, Vector2, cross, distance,
    dot, pt,
};
use std::f64::consts::TAU;

const EPS: f64 = 1e-9;
const PARAM_EPS: f64 = 1e-7;
const ELLIPSE_OFFSET_MAX_DEPTH: u32 = 12;
const ELLIPSE_OFFSET_MAX_POINTS: usize = 8192;

fn left_normal(seg: &Segment) -> Option<Vector2> {
    let dir = seg.direction()?;
    Some(Vector2::new(-dir.y, dir.x))
}

/// 按 `distance` 把几何向 `side` 点所在的一侧偏移；不支持的几何返回 `None`。
pub fn offset_geometry(
    geometry: &Geometry,
    offset_distance: f64,
    side: Point2,
) -> Option<Geometry> {
    if !(offset_distance.is_finite() && offset_distance > 0.0)
        || !(side.x.is_finite() && side.y.is_finite())
    {
        return None;
    }
    match geometry {
        Geometry::Line(segment) => {
            let normal = left_normal(segment)?;
            let side_vec = side - segment.start;
            let sign = if dot(side_vec, normal) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let offset = normal * (offset_distance * sign);
            Some(Geometry::Line(Segment::new(
                segment.start + offset,
                segment.end + offset,
            )))
        }
        Geometry::Circle(circle) => {
            let outside = distance(side, circle.center()) >= circle.radius();
            let radius = if outside {
                circle.radius() + offset_distance
            } else {
                circle.radius() - offset_distance
            };
            if radius <= EPS {
                return None;
            }
            Circle::new(circle.center(), radius)
                .ok()
                .map(Geometry::Circle)
        }
        Geometry::Arc(arc) => {
            let outside = distance(side, arc.center()) >= arc.radius();
            let radius = if outside {
                arc.radius() + offset_distance
            } else {
                arc.radius() - offset_distance
            };
            if radius <= EPS {
                return None;
            }
            Arc::new(arc.center(), radius, arc.start_angle(), arc.sweep_angle())
                .ok()
                .map(Geometry::Arc)
        }
        Geometry::Polyline(polyline) => {
            offset_polyline(polyline, offset_distance, side).map(Geometry::Polyline)
        }
        Geometry::Ellipse(ellipse) => offset_ellipse(ellipse, offset_distance, side),
        Geometry::Text(_)
        | Geometry::Dimension(_)
        | Geometry::Block(_)
        | Geometry::Point(_)
        | Geometry::Leader(_)
        | Geometry::Spline(_)
        | Geometry::Table(_)
        | Geometry::Hatch(_)
        | Geometry::Image(_) => None,
    }
}

/// 椭圆等距偏移：沿椭圆法线方向按真实法向距离采样，再以自适应弦高容差生成闭合多段线。
///
/// 椭圆偏移曲线一般不是椭圆（仅长/短轴端点处法向距离等于半轴增量），因此不再简单
/// 修改 `rx`/`ry`。向内偏移距离达到最小曲率半径 `min(rx,ry)^2 / max(rx,ry)` 时，
/// 内偏移会出现尖点/自交，无法用简单闭合曲线表示，返回 `None`。
fn offset_ellipse(ellipse: &Ellipse, offset_distance: f64, side: Point2) -> Option<Geometry> {
    let inside = ellipse.contains_point(side);
    let (rx, ry) = (ellipse.rx(), ellipse.ry());
    let minor = rx.min(ry);
    let major = rx.max(ry);
    let min_curvature_radius = minor * minor / major;
    if inside && offset_distance >= min_curvature_radius * (1.0 - 1e-9) {
        return None;
    }
    let signed = if inside {
        -offset_distance
    } else {
        offset_distance
    };
    let center = ellipse.center();
    let (sin_r, cos_r) = ellipse.rotation().sin_cos();
    let offset_point = |t: f64| -> Point2 {
        let (sin_t, cos_t) = t.sin_cos();
        // 参数点 (rx cos t, ry sin t) 的外法线方向 ∝ (ry cos t, rx sin t)
        let denom = ((ry * cos_t).powi(2) + (rx * sin_t).powi(2)).sqrt();
        let nx = ry * cos_t / denom;
        let ny = rx * sin_t / denom;
        let lx = rx * cos_t + signed * nx;
        let ly = ry * sin_t + signed * ny;
        pt(
            center.x + cos_r * lx - sin_r * ly,
            center.y + sin_r * lx + cos_r * ly,
        )
    };
    let scale = major.max(offset_distance).max(1.0);
    let tolerance = (scale * 1e-4).max(1e-7);
    const INITIAL_SEGMENTS: usize = 32;
    let mut points: Vec<Point2> = Vec::new();
    let first = offset_point(0.0);
    points.push(first);
    let mut prev_t = 0.0;
    let mut prev_p = first;
    for index in 1..=INITIAL_SEGMENTS {
        let t1 = TAU * index as f64 / INITIAL_SEGMENTS as f64;
        let p1 = offset_point(t1);
        emit_ellipse_offset_points(
            &offset_point,
            tolerance,
            prev_t,
            t1,
            prev_p,
            p1,
            0,
            &mut points,
        );
        if points.len() < ELLIPSE_OFFSET_MAX_POINTS {
            points.push(p1);
        }
        prev_t = t1;
        prev_p = p1;
    }
    if points.len() > 3 {
        let last = *points.last().unwrap_or(&first);
        if distance(first, last) <= tolerance && (last.x != first.x || last.y != first.y) {
            points.pop();
        }
    }
    if points.len() < 3 {
        return None;
    }
    Some(Geometry::Polyline(Polyline::new(points, true)))
}

#[allow(clippy::too_many_arguments)]
fn emit_ellipse_offset_points<F: Fn(f64) -> Point2>(
    curve: &F,
    tolerance: f64,
    t0: f64,
    t1: f64,
    p0: Point2,
    p1: Point2,
    depth: u32,
    points: &mut Vec<Point2>,
) {
    if depth >= ELLIPSE_OFFSET_MAX_DEPTH || points.len() >= ELLIPSE_OFFSET_MAX_POINTS {
        return;
    }
    let tm = 0.5 * (t0 + t1);
    let pm = curve(tm);
    let deviation = Segment::new(p0, p1).distance_to_point(pm);
    if deviation > tolerance {
        let next_depth = depth + 1;
        emit_ellipse_offset_points(curve, tolerance, t0, tm, p0, pm, next_depth, points);
        if points.len() < ELLIPSE_OFFSET_MAX_POINTS {
            points.push(pm);
        }
        emit_ellipse_offset_points(curve, tolerance, tm, t1, pm, p1, next_depth, points);
    }
}

fn offset_polyline(polyline: &Polyline, distance: f64, side: Point2) -> Option<Polyline> {
    let points = &polyline.points;
    let n = points.len();
    if n < 2 {
        return None;
    }
    let segments = polyline.segments();
    let seg_count = segments.len();
    if seg_count == 0 {
        return None;
    }
    let mut normals: Vec<Vector2> = Vec::with_capacity(seg_count);
    for seg in &segments {
        normals.push(left_normal(seg)?);
    }
    // 以离 side 点最近的线段判断偏移方向（左正右负）
    let mut best_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for (i, seg) in segments.iter().enumerate() {
        let d = seg.distance_to_point(side);
        if d < best_dist {
            best_dist = d;
            best_idx = i;
        }
    }
    let side_sign = {
        let seg = &segments[best_idx];
        let v = seg.vector();
        let rel = side - seg.start;
        if v.x * rel.y - v.y * rel.x < 0.0 {
            -1.0
        } else {
            1.0
        }
    };
    let closed_geom = polyline.closed && n > 2;
    let mut out = Vec::with_capacity(n);
    for (i, &point) in points.iter().enumerate() {
        let prev_idx = if closed_geom {
            Some((i + seg_count - 1) % seg_count)
        } else if i > 0 {
            Some(i - 1)
        } else {
            None
        };
        let next_idx = if closed_geom {
            Some(i % seg_count)
        } else if i < seg_count {
            Some(i)
        } else {
            None
        };
        let offset = match (prev_idx, next_idx) {
            (Some(p), Some(q)) => {
                let n1 = normals[p];
                let n2 = normals[q];
                let denom = 1.0 + dot(n1, n2);
                if denom.abs() < 1e-6 {
                    n2 * (distance * side_sign)
                } else {
                    (n1 + n2) * (distance * side_sign / denom)
                }
            }
            (Some(p), None) => normals[p] * (distance * side_sign),
            (None, Some(q)) => normals[q] * (distance * side_sign),
            (None, None) => return None,
        };
        out.push(point + offset);
    }
    Some(Polyline::new(out, polyline.closed))
}

fn sort_dedup(mut values: Vec<f64>, tol: f64) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::with_capacity(values.len());
    for v in values {
        if out.last().is_none_or(|&last| (v - last).abs() > tol) {
            out.push(v);
        }
    }
    out
}

fn normalize_angle(angle: f64) -> f64 {
    angle.rem_euclid(TAU)
}

/// 用边界几何修剪 `geometry`：移除包含 `pick` 的那一段，返回剩余几何片段；
/// `Some(vec![])` 表示整段被删除，`None` 表示未发生修剪。
pub fn trim_geometry(
    geometry: &Geometry,
    pick: Point2,
    boundaries: &[Geometry],
) -> Option<Vec<Geometry>> {
    if boundaries.is_empty() {
        return None;
    }
    match geometry {
        Geometry::Line(segment) => trim_line(*segment, pick, boundaries),
        Geometry::Circle(circle) => trim_circle(circle, pick, boundaries),
        Geometry::Arc(arc) => trim_arc(arc, pick, boundaries),
        Geometry::Polyline(polyline) => trim_polyline(polyline, pick, boundaries),
        Geometry::Text(_)
        | Geometry::Dimension(_)
        | Geometry::Block(_)
        | Geometry::Point(_)
        | Geometry::Ellipse(_)
        | Geometry::Leader(_)
        | Geometry::Spline(_)
        | Geometry::Table(_)
        | Geometry::Hatch(_)
        | Geometry::Image(_) => None,
    }
}

fn intersection_points(geometry: &Geometry, boundaries: &[Geometry]) -> Vec<Point2> {
    let mut points = Vec::new();
    for boundary in boundaries {
        for p in geometry.intersect_with(boundary) {
            if p.x.is_finite()
                && p.y.is_finite()
                && points
                    .iter()
                    .all(|&q| distance(p, q) > 1e-9 * (1.0 + p.x.abs().max(p.y.abs())))
            {
                points.push(p);
            }
        }
    }
    points
}

fn trim_line(segment: Segment, pick: Point2, boundaries: &[Geometry]) -> Option<Vec<Geometry>> {
    let len_sq = segment.length_squared();
    if len_sq <= EPS * EPS {
        return None;
    }
    let v = segment.vector();
    let params = |p: Point2| dot(p - segment.start, v) / len_sq;
    let mut cuts: Vec<f64> = Vec::new();
    let geom = Geometry::Line(segment);
    for p in intersection_points(&geom, boundaries) {
        let t = params(p);
        if t > PARAM_EPS && t < 1.0 - PARAM_EPS {
            cuts.push(t);
        }
    }
    if cuts.is_empty() {
        return None;
    }
    let cuts = sort_dedup(cuts, PARAM_EPS);
    let click_t = params(pick).clamp(0.0, 1.0);
    let mut bounds = vec![0.0];
    bounds.extend(cuts);
    bounds.push(1.0);
    let mut kept = Vec::new();
    let mut removed = false;
    for w in bounds.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a <= PARAM_EPS {
            continue;
        }
        if !removed && click_t >= a - PARAM_EPS && click_t <= b + PARAM_EPS {
            removed = true;
            continue;
        }
        kept.push(Geometry::Line(Segment::new(
            segment.point_at(a),
            segment.point_at(b),
        )));
    }
    removed.then_some(kept)
}

fn trim_circle(circle: &Circle, pick: Point2, boundaries: &[Geometry]) -> Option<Vec<Geometry>> {
    let geom = Geometry::Circle(*circle);
    let center = circle.center();
    let radius = circle.radius();
    let mut cuts: Vec<f64> = intersection_points(&geom, boundaries)
        .into_iter()
        .map(|p| normalize_angle((p.y - center.y).atan2(p.x - center.x)))
        .collect();
    if cuts.len() < 2 {
        return None;
    }
    cuts = sort_dedup(cuts, 1e-7);
    if cuts.len() < 2 {
        return None;
    }
    let n = cuts.len();
    let click_angle = normalize_angle((pick.y - center.y).atan2(pick.x - center.x));
    let mut chosen: Option<(f64, f64)> = None;
    for i in 0..n {
        let start = cuts[i];
        let end = if i + 1 < n {
            cuts[i + 1]
        } else {
            cuts[0] + TAU
        };
        let sweep = end - start;
        if sweep <= 0.0 {
            continue;
        }
        let delta = normalize_angle(click_angle - start);
        if delta <= sweep + 1e-9 {
            chosen = Some((start, sweep));
            break;
        }
    }
    let (removed_start, removed_sweep) = chosen?;
    let remaining_sweep = TAU - removed_sweep;
    if remaining_sweep <= PARAM_EPS {
        return Some(Vec::new());
    }
    let remaining_start = normalize_angle(removed_start + removed_sweep);
    Arc::new(center, radius, remaining_start, remaining_sweep)
        .ok()
        .map(|arc| vec![Geometry::Arc(arc)])
}

fn trim_arc(arc: &Arc, pick: Point2, boundaries: &[Geometry]) -> Option<Vec<Geometry>> {
    let sweep = arc.sweep_angle();
    if sweep == 0.0 {
        return None;
    }
    let start = arc.start_angle();
    let center = arc.center();
    let param_of_angle = |angle: f64| -> f64 {
        let delta = if sweep > 0.0 {
            (angle - start).rem_euclid(TAU)
        } else {
            -(start - angle).rem_euclid(TAU)
        };
        delta / sweep
    };
    let geom = Geometry::Arc(*arc);
    let mut cuts: Vec<f64> = Vec::new();
    for p in intersection_points(&geom, boundaries) {
        let angle = (p.y - center.y).atan2(p.x - center.x);
        let t = param_of_angle(angle);
        if t > PARAM_EPS && t < 1.0 - PARAM_EPS {
            cuts.push(t);
        }
    }
    if cuts.is_empty() {
        return None;
    }
    let cuts = sort_dedup(cuts, PARAM_EPS);
    let click_angle = (pick.y - center.y).atan2(pick.x - center.x);
    let click_t = param_of_angle(click_angle).clamp(0.0, 1.0);
    let mut bounds = vec![0.0];
    bounds.extend(cuts);
    bounds.push(1.0);
    let mut kept = Vec::new();
    let mut removed = false;
    for w in bounds.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a <= PARAM_EPS {
            continue;
        }
        if !removed && click_t >= a - PARAM_EPS && click_t <= b + PARAM_EPS {
            removed = true;
            continue;
        }
        let new_sweep = sweep * (b - a);
        if let Ok(piece) = Arc::new(center, arc.radius(), start + sweep * a, new_sweep) {
            kept.push(Geometry::Arc(piece));
        }
    }
    removed.then_some(kept)
}

fn points_eq(a: Point2, b: Point2) -> bool {
    distance(a, b) <= 1e-7 * (1.0 + a.x.abs().max(a.y.abs()).max(b.x.abs()).max(b.y.abs()))
}

fn assemble_polylines(segments: Vec<Segment>, closed_hint: bool) -> Vec<Polyline> {
    let mut remaining: Vec<Segment> = segments.into_iter().filter(|s| s.length() > 1e-9).collect();
    let mut out = Vec::new();
    while !remaining.is_empty() {
        let start_idx = (0..remaining.len())
            .find(|&i| {
                !remaining
                    .iter()
                    .enumerate()
                    .any(|(j, s)| j != i && points_eq(s.end, remaining[i].start))
            })
            .unwrap_or(0);
        let first = remaining.remove(start_idx);
        let chain_start = first.start;
        let mut points = vec![first.start, first.end];
        let mut last = first;
        while let Some(pos) = remaining.iter().position(|s| points_eq(s.start, last.end)) {
            last = remaining.remove(pos);
            points.push(last.end);
        }
        let closed = closed_hint
            && remaining.is_empty()
            && points.len() > 2
            && points_eq(last.end, chain_start);
        if closed {
            points.pop();
        }
        let mut cleaned: Vec<Point2> = Vec::with_capacity(points.len());
        for p in points {
            if cleaned.last().is_none_or(|&q| !points_eq(q, p)) {
                cleaned.push(p);
            }
        }
        if closed && cleaned.len() > 2 {
            if let (Some(first), Some(last)) = (cleaned.first(), cleaned.last()) {
                if points_eq(*first, *last) {
                    cleaned.pop();
                }
            }
        }
        if cleaned.len() >= 2 {
            out.push(Polyline::new(cleaned, closed));
        }
    }
    out
}

fn trim_polyline(
    polyline: &Polyline,
    pick: Point2,
    boundaries: &[Geometry],
) -> Option<Vec<Geometry>> {
    let segments = polyline.segments();
    if segments.is_empty() {
        return None;
    }
    let mut best_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for (i, seg) in segments.iter().enumerate() {
        let d = seg.distance_to_point(pick);
        if d < best_dist {
            best_dist = d;
            best_idx = i;
        }
    }
    let target = segments[best_idx];
    let len_sq = target.length_squared();
    if len_sq <= EPS * EPS {
        return None;
    }
    let v = target.vector();
    let params = |p: Point2| dot(p - target.start, v) / len_sq;
    let geom = Geometry::Line(target);
    let mut cuts: Vec<f64> = Vec::new();
    for p in intersection_points(&geom, boundaries) {
        let t = params(p);
        if t > PARAM_EPS && t < 1.0 - PARAM_EPS {
            cuts.push(t);
        }
    }
    if cuts.is_empty() {
        return None;
    }
    let cuts = sort_dedup(cuts, PARAM_EPS);
    let click_t = params(pick).clamp(0.0, 1.0);
    let mut bounds = vec![0.0];
    bounds.extend(cuts);
    bounds.push(1.0);
    let mut kept_subsegments: Vec<Segment> = Vec::new();
    let mut removed = false;
    for w in bounds.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a <= PARAM_EPS {
            continue;
        }
        if !removed && click_t >= a - PARAM_EPS && click_t <= b + PARAM_EPS {
            removed = true;
            continue;
        }
        let sub = Segment::new(target.point_at(a), target.point_at(b));
        if sub.length() > 1e-9 {
            kept_subsegments.push(sub);
        }
    }
    if !removed {
        return None;
    }
    let mut kept_segments: Vec<Segment> = Vec::new();
    for (i, seg) in segments.iter().enumerate() {
        if i == best_idx {
            kept_segments.extend(kept_subsegments.iter().copied());
        } else {
            kept_segments.push(*seg);
        }
    }
    let closed_hint = polyline.closed && polyline.points.len() > 2;
    let pieces = assemble_polylines(kept_segments, closed_hint);
    Some(pieces.into_iter().map(Geometry::Polyline).collect())
}

/// 沿离 `pick` 最近的端点方向延伸 `geometry` 到最近边界交点。
/// 无可延伸交点或类型不支持返回 `None`。
pub fn extend_geometry(
    geometry: &Geometry,
    pick: Point2,
    boundaries: &[Geometry],
) -> Option<Geometry> {
    match geometry {
        Geometry::Line(segment) => {
            let extend_start = distance(pick, segment.start) <= distance(pick, segment.end);
            let (endpoint, other) = if extend_start {
                (segment.start, segment.end)
            } else {
                (segment.end, segment.start)
            };
            let out = endpoint - other;
            let len = out.x.hypot(out.y);
            if len <= EPS {
                return None;
            }
            let dir = Vector2::new(out.x / len, out.y / len);
            let t = nearest_ray_hit(endpoint, dir, boundaries)?;
            let target = pt(endpoint.x + dir.x * t, endpoint.y + dir.y * t);
            Some(Geometry::Line(if extend_start {
                Segment::new(target, segment.end)
            } else {
                Segment::new(segment.start, target)
            }))
        }
        Geometry::Arc(arc) => extend_arc(arc, pick, boundaries),
        Geometry::Polyline(polyline) => {
            if polyline.closed || polyline.points.len() < 2 {
                return None;
            }
            let first = *polyline.points.first()?;
            let last = *polyline.points.last()?;
            let extend_first = distance(pick, first) <= distance(pick, last);
            let (endpoint, neighbor) = if extend_first {
                (first, polyline.points[1])
            } else {
                (last, polyline.points[polyline.points.len() - 2])
            };
            let out = endpoint - neighbor;
            let len = out.x.hypot(out.y);
            if len <= EPS {
                return None;
            }
            let dir = Vector2::new(out.x / len, out.y / len);
            let t = nearest_ray_hit(endpoint, dir, boundaries)?;
            let target = pt(endpoint.x + dir.x * t, endpoint.y + dir.y * t);
            let mut points = polyline.points.clone();
            if extend_first {
                points[0] = target;
            } else {
                let last_idx = points.len() - 1;
                points[last_idx] = target;
            }
            Some(Geometry::Polyline(Polyline::new(points, polyline.closed)))
        }
        Geometry::Circle(_)
        | Geometry::Text(_)
        | Geometry::Dimension(_)
        | Geometry::Block(_)
        | Geometry::Point(_)
        | Geometry::Ellipse(_)
        | Geometry::Leader(_)
        | Geometry::Spline(_)
        | Geometry::Table(_)
        | Geometry::Hatch(_)
        | Geometry::Image(_) => None,
    }
}

fn extend_arc(arc: &Arc, pick: Point2, boundaries: &[Geometry]) -> Option<Geometry> {
    let sweep = arc.sweep_angle();
    let abs_sweep = sweep.abs();
    let center = arc.center();
    let radius = arc.radius();
    let sign = if sweep > 0.0 { 1.0 } else { -1.0 };
    let extend_end = distance(pick, arc.end_point()) <= distance(pick, arc.start_point());
    let circle_geom = Geometry::Circle(Circle::new(center, radius).ok()?);
    let points = intersection_points(&circle_geom, boundaries);
    if points.is_empty() {
        return None;
    }
    let max_travel = TAU - abs_sweep;
    if max_travel <= PARAM_EPS {
        return None;
    }
    let start_angle = arc.start_angle();
    let end_angle = arc.end_angle();
    let mut best_travel = f64::INFINITY;
    for p in points {
        let angle = (p.y - center.y).atan2(p.x - center.x);
        let travel = if extend_end {
            if sweep > 0.0 {
                (angle - end_angle).rem_euclid(TAU)
            } else {
                (end_angle - angle).rem_euclid(TAU)
            }
        } else if sweep > 0.0 {
            (start_angle - angle).rem_euclid(TAU)
        } else {
            (angle - start_angle).rem_euclid(TAU)
        };
        if travel > PARAM_EPS && travel < max_travel - PARAM_EPS && travel < best_travel {
            best_travel = travel;
        }
    }
    if !best_travel.is_finite() {
        return None;
    }
    let new_sweep = sweep + sign * best_travel;
    let new_start = if extend_end {
        start_angle
    } else {
        start_angle - sign * best_travel
    };
    Arc::new(center, radius, new_start, new_sweep)
        .ok()
        .map(Geometry::Arc)
}

fn nearest_ray_hit(from: Point2, dir: Vector2, boundaries: &[Geometry]) -> Option<f64> {
    let mut hits: Vec<f64> = Vec::new();
    for boundary in boundaries {
        match boundary {
            Geometry::Line(segment) => ray_segment_hit(from, dir, segment, &mut hits),
            Geometry::Polyline(polyline) => {
                for segment in polyline.segments() {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Circle(circle) => {
                ray_circle_hits(from, dir, circle.center(), circle.radius(), None, &mut hits)
            }
            Geometry::Arc(arc) => {
                ray_circle_hits(from, dir, arc.center(), arc.radius(), Some(arc), &mut hits)
            }
            Geometry::Ellipse(ellipse) => {
                for segment in ellipse.segments(96) {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Spline(spline) => {
                for segment in spline.segments(12) {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Leader(leader) => {
                for (a, b) in leader.segments() {
                    ray_segment_hit(from, dir, &Segment::new(a, b), &mut hits);
                }
            }
            Geometry::Table(table) => {
                for segment in table.segments() {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Hatch(hatch) => {
                for segment in hatch.boundary_segments() {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Image(image) => {
                for segment in image.outline_segments() {
                    ray_segment_hit(from, dir, &segment, &mut hits);
                }
            }
            Geometry::Text(_)
            | Geometry::Dimension(_)
            | Geometry::Block(_)
            | Geometry::Point(_) => {}
        }
    }
    hits.into_iter()
        .filter(|t| t.is_finite() && *t > 1e-9)
        .min_by(f64::total_cmp)
}

fn ray_segment_hit(from: Point2, dir: Vector2, segment: &Segment, hits: &mut Vec<f64>) {
    let e = segment.vector();
    let denom = cross(dir, e);
    if denom.abs() <= 1e-12 {
        return;
    }
    let rel = segment.start - from;
    let t = cross(rel, e) / denom;
    let u = cross(rel, dir) / denom;
    if t > 1e-9 && (-1e-9..=1.0 + 1e-9).contains(&u) {
        hits.push(t);
    }
}

fn ray_circle_hits(
    from: Point2,
    dir: Vector2,
    center: Point2,
    radius: f64,
    arc: Option<&Arc>,
    hits: &mut Vec<f64>,
) {
    let f = from - center;
    let b = 2.0 * dot(f, dir);
    let c = dot(f, f) - radius * radius;
    let disc = b * b - 4.0 * c;
    if disc < -1e-9 {
        return;
    }
    let sqrt_disc = disc.max(0.0).sqrt();
    for t in [(-b - sqrt_disc) * 0.5, (-b + sqrt_disc) * 0.5] {
        if t <= 1e-9 {
            continue;
        }
        let point = pt(from.x + dir.x * t, from.y + dir.y * t);
        if let Some(arc) = arc {
            let angle = (point.y - center.y).atan2(point.x - center.x);
            if !arc.contains_angle(angle) {
                continue;
            }
        }
        hits.push(t);
    }
}

// ---------- 打断 / 合并 / 拉伸 / 倒角 / 修订云线 ----------

fn polyline_segments_with_cum(polyline: &Polyline) -> (Vec<Segment>, Vec<f64>) {
    let segments = polyline.segments();
    let mut cum = Vec::with_capacity(segments.len() + 1);
    cum.push(0.0);
    for seg in &segments {
        let last = *cum.last().unwrap_or(&0.0);
        cum.push(last + seg.length());
    }
    (segments, cum)
}

fn nearest_on_polyline(polyline: &Polyline, p: Point2) -> Option<(usize, f64, Point2, f64)> {
    let (segments, cum) = polyline_segments_with_cum(polyline);
    let mut best: Option<(f64, usize, f64, Point2, f64)> = None;
    for (i, seg) in segments.iter().enumerate() {
        let closest = seg.closest_point(p);
        let d = distance(closest, p);
        if best.as_ref().is_none_or(|(bd, ..)| d < *bd) {
            let len = seg.length();
            let t = if len > 0.0 {
                distance(seg.start, closest) / len
            } else {
                0.0
            };
            let s = cum[i] + len * t;
            best = Some((d, i, t, closest, s));
        }
    }
    best.map(|(_, i, t, point, s)| (i, t, point, s))
}

fn dedup_polyline_points(points: Vec<Point2>) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for p in points {
        if out
            .last()
            .is_none_or(|&q| distance(q, p) > 1e-9 * (1.0 + p.x.abs().max(p.y.abs())))
        {
            out.push(p);
        }
    }
    out
}

/// 在 `p1`（以及可选的 `p2`）处打断几何，返回剩余片段。
/// 两点打断会移除两点之间的部分（沿几何走向）；单点打断把几何分成两段。
pub fn break_geometry(
    geometry: &Geometry,
    p1: Point2,
    p2: Option<Point2>,
) -> Option<Vec<Geometry>> {
    if !(p1.x.is_finite() && p1.y.is_finite()) {
        return None;
    }
    if let Some(p2) = p2 {
        if !(p2.x.is_finite() && p2.y.is_finite()) {
            return None;
        }
    }
    match geometry {
        Geometry::Line(segment) => {
            let len_sq = segment.length_squared();
            if len_sq <= EPS * EPS {
                return None;
            }
            let v = segment.vector();
            let param = |p: Point2| (dot(p - segment.start, v) / len_sq).clamp(0.0, 1.0);
            let t1 = param(p1);
            if let Some(p2) = p2 {
                let t2 = param(p2);
                let (a, b) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
                if b - a <= PARAM_EPS {
                    // 视为单点打断
                    if t1 <= PARAM_EPS || t1 >= 1.0 - PARAM_EPS {
                        return None;
                    }
                    return Some(vec![
                        Geometry::Line(Segment::new(segment.start, segment.point_at(t1))),
                        Geometry::Line(Segment::new(segment.point_at(t1), segment.end)),
                    ]);
                }
                let mut pieces = Vec::new();
                if a > PARAM_EPS {
                    pieces.push(Geometry::Line(Segment::new(
                        segment.start,
                        segment.point_at(a),
                    )));
                }
                if b < 1.0 - PARAM_EPS {
                    pieces.push(Geometry::Line(Segment::new(
                        segment.point_at(b),
                        segment.end,
                    )));
                }
                return Some(pieces);
            }
            if t1 <= PARAM_EPS || t1 >= 1.0 - PARAM_EPS {
                return None;
            }
            Some(vec![
                Geometry::Line(Segment::new(segment.start, segment.point_at(t1))),
                Geometry::Line(Segment::new(segment.point_at(t1), segment.end)),
            ])
        }
        Geometry::Circle(circle) => {
            let center = circle.center();
            let angle1 = (p1.y - center.y).atan2(p1.x - center.x);
            if let Some(p2) = p2 {
                let angle2 = (p2.y - center.y).atan2(p2.x - center.x);
                let removed = normalize_angle(angle2 - angle1);
                if removed > PARAM_EPS && removed < TAU - PARAM_EPS {
                    let remaining = TAU - removed;
                    return Arc::new(center, circle.radius(), angle2, remaining)
                        .ok()
                        .map(|arc| vec![Geometry::Arc(arc)]);
                }
            }
            Arc::new(center, circle.radius(), angle1, TAU)
                .ok()
                .map(|arc| vec![Geometry::Arc(arc)])
        }
        Geometry::Arc(arc) => {
            let sweep = arc.sweep_angle();
            let center = arc.center();
            let param = |p: Point2| -> f64 {
                let angle = (p.y - center.y).atan2(p.x - center.x);
                let delta = if sweep > 0.0 {
                    (angle - arc.start_angle()).rem_euclid(TAU)
                } else {
                    -(arc.start_angle() - angle).rem_euclid(TAU)
                };
                (delta / sweep).clamp(0.0, 1.0)
            };
            let t1 = param(p1);
            let make = |a: f64, b: f64| -> Option<Geometry> {
                if b - a <= PARAM_EPS {
                    return None;
                }
                Arc::new(
                    center,
                    arc.radius(),
                    arc.start_angle() + sweep * a,
                    sweep * (b - a),
                )
                .ok()
                .map(Geometry::Arc)
            };
            if let Some(p2) = p2 {
                let t2 = param(p2);
                let (a, b) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
                if b - a > PARAM_EPS {
                    let mut pieces = Vec::new();
                    if let Some(piece) = make(0.0, a) {
                        pieces.push(piece);
                    }
                    if let Some(piece) = make(b, 1.0) {
                        pieces.push(piece);
                    }
                    return Some(pieces);
                }
            }
            if t1 <= PARAM_EPS || t1 >= 1.0 - PARAM_EPS {
                return None;
            }
            let mut pieces = Vec::new();
            if let Some(piece) = make(0.0, t1) {
                pieces.push(piece);
            }
            if let Some(piece) = make(t1, 1.0) {
                pieces.push(piece);
            }
            Some(pieces)
        }
        Geometry::Polyline(polyline) => break_polyline(polyline, p1, p2),
        _ => None,
    }
}

fn break_polyline(polyline: &Polyline, p1: Point2, p2: Option<Point2>) -> Option<Vec<Geometry>> {
    let (seg1, _t1, bp1, s1) = nearest_on_polyline(polyline, p1)?;
    let points = &polyline.points;
    let n = points.len();
    if n < 2 {
        return None;
    }
    let closed = polyline.closed && n > 2;
    let two = p2.and_then(|p2| nearest_on_polyline(polyline, p2));
    if closed {
        if let Some((seg2, _t2, bp2, s2)) = two {
            if (s1 - s2).abs() <= PARAM_EPS {
                // 单点打断
                let mut out = vec![bp1];
                for j in 1..=n {
                    out.push(points[(seg1 + j) % n]);
                }
                out.push(bp1);
                let out = dedup_polyline_points(out);
                return (out.len() >= 2)
                    .then(|| vec![Geometry::Polyline(Polyline::new(out, false))]);
            }
            let (s_a, bp_a, seg_a, _s_b, bp_b, seg_b) = if s1 <= s2 {
                (s1, bp1, seg1, s2, bp2, seg2)
            } else {
                (s2, bp2, seg2, s1, bp1, seg1)
            };
            let _ = s_a;
            let mut out = vec![bp_b];
            let mut idx = (seg_b + 1) % n;
            loop {
                out.push(points[idx]);
                if idx == seg_a {
                    break;
                }
                idx = (idx + 1) % n;
            }
            out.push(bp_a);
            let out = dedup_polyline_points(out);
            return (out.len() >= 2).then(|| vec![Geometry::Polyline(Polyline::new(out, false))]);
        }
        // 闭合多段线单点打断 → 打开为一条首尾为断点的开放多段线
        let mut out = vec![bp1];
        for j in 1..=n {
            out.push(points[(seg1 + j) % n]);
        }
        out.push(bp1);
        let out = dedup_polyline_points(out);
        return (out.len() >= 2).then(|| vec![Geometry::Polyline(Polyline::new(out, false))]);
    }
    // 开放多段线
    let make_piece = |pts: Vec<Point2>| -> Option<Geometry> {
        let pts = dedup_polyline_points(pts);
        (pts.len() >= 2).then(|| Geometry::Polyline(Polyline::new(pts, false)))
    };
    if let Some((seg2, _t2, bp2, s2)) = two {
        let (seg_a, bp_a, s_a, seg_b, bp_b, s_b) = if s1 <= s2 {
            (seg1, bp1, s1, seg2, bp2, s2)
        } else {
            (seg2, bp2, s2, seg1, bp1, s1)
        };
        if (s_b - s_a).abs() <= PARAM_EPS {
            let mut left: Vec<Point2> = points[..=seg_a].to_vec();
            left.push(bp_a);
            let mut right: Vec<Point2> = vec![bp_a];
            right.extend_from_slice(&points[seg_a + 1..]);
            let mut pieces = Vec::new();
            if let Some(piece) = make_piece(left) {
                pieces.push(piece);
            }
            if let Some(piece) = make_piece(right) {
                pieces.push(piece);
            }
            return Some(pieces);
        }
        let mut pieces = Vec::new();
        let mut left: Vec<Point2> = points[..=seg_a].to_vec();
        left.push(bp_a);
        if let Some(piece) = make_piece(left) {
            pieces.push(piece);
        }
        let mut right: Vec<Point2> = vec![bp_b];
        right.extend_from_slice(&points[seg_b + 1..]);
        if let Some(piece) = make_piece(right) {
            pieces.push(piece);
        }
        return Some(pieces);
    }
    let mut left: Vec<Point2> = points[..=seg1].to_vec();
    left.push(bp1);
    let mut right: Vec<Point2> = vec![bp1];
    right.extend_from_slice(&points[seg1 + 1..]);
    let mut pieces = Vec::new();
    if let Some(piece) = make_piece(left) {
        pieces.push(piece);
    }
    if let Some(piece) = make_piece(right) {
        pieces.push(piece);
    }
    if pieces.is_empty() {
        None
    } else {
        Some(pieces)
    }
}

/// 合并同类型且首尾相连的几何（共线直线 / 同圆心同半径圆弧 / 首尾相接开放多段线）。
pub fn join_geometries(geometries: &[Geometry]) -> Option<Geometry> {
    if geometries.len() < 2 {
        return None;
    }
    match &geometries[0] {
        Geometry::Line(_) => join_lines(geometries),
        Geometry::Arc(_) => join_arcs(geometries),
        Geometry::Polyline(_) => join_polylines(geometries),
        _ => None,
    }
}

fn join_lines(geometries: &[Geometry]) -> Option<Geometry> {
    let mut lines = Vec::with_capacity(geometries.len());
    for geometry in geometries {
        match geometry {
            Geometry::Line(segment) => lines.push(*segment),
            _ => return None,
        }
    }
    let first = lines[0];
    let dir = first.direction()?;
    let normal = Vector2::new(-dir.y, dir.x);
    let scale = 1.0
        + first.start.x.abs().max(first.start.y.abs())
        + first.end.x.abs().max(first.end.y.abs());
    for line in &lines {
        for p in [line.start, line.end] {
            let dist = dot(p - first.start, normal).abs();
            if dist > 1e-7 * scale {
                return None;
            }
        }
    }
    let mut intervals: Vec<(f64, f64)> = lines
        .iter()
        .map(|line| {
            let t0 = dot(line.start - first.start, dir);
            let t1 = dot(line.end - first.start, dir);
            if t0 <= t1 { (t0, t1) } else { (t1, t0) }
        })
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged = intervals[0];
    for (start, end) in intervals.into_iter().skip(1) {
        if start > merged.1 + 1e-7 * scale {
            return None;
        }
        merged.1 = merged.1.max(end);
    }
    if merged.1 - merged.0 <= 1e-9 * scale {
        return None;
    }
    let a = first.start + dir * merged.0;
    let b = first.start + dir * merged.1;
    Some(Geometry::Line(Segment::new(a, b)))
}

fn join_arcs(geometries: &[Geometry]) -> Option<Geometry> {
    let mut arcs = Vec::with_capacity(geometries.len());
    for geometry in geometries {
        match geometry {
            Geometry::Arc(arc) => arcs.push(*arc),
            _ => return None,
        }
    }
    let first = arcs[0];
    let ccw = first.is_ccw();
    if arcs.iter().any(|arc| arc.is_ccw() != ccw) {
        return None;
    }
    let center = first.center();
    let radius = first.radius();
    let tol = 1e-6 * (1.0 + radius);
    for arc in &arcs {
        if distance(arc.center(), center) > tol || (arc.radius() - radius).abs() > tol {
            return None;
        }
    }
    let mut intervals: Vec<(f64, f64)> = arcs
        .iter()
        .map(|arc| {
            if arc.is_ccw() {
                let start = normalize_angle(arc.start_angle());
                (start, start + arc.sweep_angle())
            } else {
                let start = normalize_angle(arc.end_angle());
                (start, start + arc.sweep_angle().abs())
            }
        })
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged = intervals[0];
    for (start, end) in intervals.into_iter().skip(1) {
        // 允许跨越 2π 的圆弧区间首尾衔接
        let start = if start < merged.0 && end <= merged.1 + TAU {
            start + TAU
        } else {
            start
        };
        if start > merged.1 + 1e-9 {
            return None;
        }
        merged.1 = merged.1.max(end);
    }
    let sweep = merged.1 - merged.0;
    if sweep <= 1e-9 || sweep > TAU + 1e-9 {
        return None;
    }
    let sweep = sweep.min(TAU);
    let arc = if ccw {
        Arc::new(center, radius, merged.0, sweep).ok()?
    } else {
        Arc::new(center, radius, merged.0 + sweep, -sweep).ok()?
    };
    Some(Geometry::Arc(arc))
}

fn join_polylines(geometries: &[Geometry]) -> Option<Geometry> {
    let mut remaining: Vec<Vec<Point2>> = Vec::with_capacity(geometries.len());
    for geometry in geometries {
        match geometry {
            Geometry::Polyline(polyline) => {
                if polyline.closed || polyline.points.len() < 2 {
                    return None;
                }
                remaining.push(polyline.points.clone());
            }
            _ => return None,
        }
    }
    let mut chain = remaining.remove(0);
    while !remaining.is_empty() {
        let mut joined = false;
        let mut i = 0;
        while i < remaining.len() {
            let candidate = &remaining[i];
            let c_start = *candidate.first()?;
            let c_end = *candidate.last()?;
            let e_start = *chain.first()?;
            let e_end = *chain.last()?;
            let eq =
                |a: Point2, b: Point2| distance(a, b) <= 1e-8 * (1.0 + a.x.abs().max(a.y.abs()));
            if eq(c_start, e_end) {
                chain.extend_from_slice(&candidate[1..]);
                remaining.remove(i);
                joined = true;
                break;
            }
            if eq(c_end, e_end) {
                chain.extend(candidate[..candidate.len() - 1].iter().rev().copied());
                remaining.remove(i);
                joined = true;
                break;
            }
            if eq(c_end, e_start) {
                let mut reversed = candidate[..candidate.len() - 1].to_vec();
                reversed.reverse();
                reversed.extend_from_slice(&chain);
                chain = reversed;
                remaining.remove(i);
                joined = true;
                break;
            }
            if eq(c_start, e_start) {
                let mut new_chain = candidate[1..].to_vec();
                new_chain.extend_from_slice(&chain);
                chain = new_chain;
                remaining.remove(i);
                joined = true;
                break;
            }
            i += 1;
        }
        if !joined {
            return None;
        }
    }
    let first = *chain.first()?;
    let last = *chain.last()?;
    let closed =
        chain.len() > 3 && distance(first, last) <= 1e-8 * (1.0 + first.x.abs().max(first.y.abs()));
    if closed {
        chain.pop();
    }
    (chain.len() >= 2).then(|| Geometry::Polyline(Polyline::new(chain, closed)))
}

/// 拉伸：把落在 `window` 内的夹点/端点/顶点按 `delta` 移动。
pub fn stretch_geometry(geometry: &Geometry, window: &Aabb, delta: Vector2) -> Option<Geometry> {
    if !(delta.x.is_finite() && delta.y.is_finite()) {
        return None;
    }
    if delta.x == 0.0 && delta.y == 0.0 {
        return None;
    }
    let translate = Transform2::translation(delta);
    match geometry {
        Geometry::Circle(circle) => {
            if window.contains_point(circle.center()) {
                Circle::new(circle.center() + delta, circle.radius())
                    .ok()
                    .map(Geometry::Circle)
                    .map(|g| if g == *geometry { geometry.clone() } else { g })
            } else {
                None
            }
        }
        Geometry::Arc(arc) => {
            if window.contains_point(arc.center()) {
                return geometry.try_transformed(&translate);
            }
            let mut current = geometry.clone();
            let grips = geometry.grips();
            for (i, grip) in grips.iter().enumerate().skip(1) {
                if window.contains_point(*grip) {
                    let target = Point2::new(grip.x + delta.x, grip.y + delta.y);
                    if let Some(next) = current.move_grip(i, target) {
                        current = next;
                    }
                }
            }
            if current == *geometry {
                None
            } else {
                Some(current)
            }
        }
        _ => {
            let mut current = geometry.clone();
            let grips = geometry.grips();
            for (i, grip) in grips.iter().enumerate() {
                if window.contains_point(*grip) {
                    let target = Point2::new(grip.x + delta.x, grip.y + delta.y);
                    if let Some(next) = current.move_grip(i, target) {
                        current = next;
                    }
                }
            }
            if current == *geometry {
                None
            } else {
                Some(current)
            }
        }
    }
}

/// 两直线倒角结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChamferResult {
    pub line1: Segment,
    pub line2: Segment,
    pub chamfer: Segment,
}

/// 两直线倒角：`d1` / `d2` 为距交点的倒角距离，`trim` 为是否修剪原直线。
pub fn chamfer_lines(
    line1: Segment,
    pick1: Point2,
    line2: Segment,
    pick2: Point2,
    d1: f64,
    d2: f64,
    trim: bool,
) -> Option<ChamferResult> {
    if !(d1.is_finite() && d2.is_finite() && d1 > 0.0 && d2 > 0.0) {
        return None;
    }
    let v1 = line1.vector();
    let v2 = line2.vector();
    let len1 = v1.norm();
    let len2 = v2.norm();
    if len1 <= EPS || len2 <= EPS {
        return None;
    }
    let denom = cross(v1, v2);
    if denom.abs() <= 1e-12 * len1 * len2 {
        return None;
    }
    let t = cross(line2.start - line1.start, v2) / denom;
    let intersection = Point2::new(line1.start.x + v1.x * t, line1.start.y + v1.y * t);
    let side1 = dot(pick1 - intersection, v1);
    let side2 = dot(pick2 - intersection, v2);
    if side1.abs() <= EPS || side2.abs() <= EPS {
        return None;
    }
    let u1 = v1 * (side1.signum() / len1);
    let u2 = v2 * (side2.signum() / len2);
    let c1 = intersection + u1 * d1;
    let c2 = intersection + u2 * d2;
    if distance(c1, c2) <= 1e-9 {
        return None;
    }
    let chamfer = Segment::new(c1, c2);
    if !trim {
        return Some(ChamferResult {
            line1,
            line2,
            chamfer,
        });
    }
    let trim_line = |line: Segment, direction: Vector2, chamfer_point: Point2| -> Option<Segment> {
        let p_start = dot(line.start - intersection, direction);
        let p_end = dot(line.end - intersection, direction);
        let (far, far_proj) = if p_start >= p_end {
            (line.start, p_start)
        } else {
            (line.end, p_end)
        };
        let d = if direction == u1 { d1 } else { d2 };
        if far_proj <= d + 1e-9 {
            return None;
        }
        Some(Segment::new(chamfer_point, far))
    };
    let new_line1 = trim_line(line1, u1, c1)?;
    let new_line2 = trim_line(line2, u2, c2)?;
    Some(ChamferResult {
        line1: new_line1,
        line2: new_line2,
        chamfer,
    })
}

/// 由路径点生成修订云线（连续圆弧波纹）。闭合路径按逆时针方向向外鼓起。
pub fn revision_cloud(points: &[Point2], closed: bool, arc_radius: f64) -> Option<Geometry> {
    if points.len() < 2 || !(arc_radius.is_finite() && arc_radius > 0.0) {
        return None;
    }
    if points.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
        return None;
    }
    let mut path = points.to_vec();
    if closed && path.len() >= 3 {
        // 计算面积方向，保证逆时针使外凸方向正确
        let mut area2 = 0.0;
        for i in 0..path.len() {
            let a = path[i];
            let b = path[(i + 1) % path.len()];
            area2 += a.x * b.y - b.x * a.y;
        }
        if area2 < 0.0 {
            path.reverse();
        }
    }
    let seg_count = if closed && path.len() >= 3 {
        path.len()
    } else {
        path.len() - 1
    };
    let mut out: Vec<Point2> = Vec::new();
    let samples = 8usize;
    for i in 0..seg_count {
        let a = path[i];
        let b = path[(i + 1) % path.len()];
        let chord = distance(a, b);
        if chord <= 1e-9 {
            continue;
        }
        let dir = Segment::new(a, b).direction()?;
        let right_normal = Vector2::new(dir.y, -dir.x);
        let bumps = ((chord / (arc_radius * 1.5)).ceil() as usize).max(1);
        for k in 0..bumps {
            let t0 = k as f64 / bumps as f64;
            let t1 = (k + 1) as f64 / bumps as f64;
            let p0 = pt(a.x + (b.x - a.x) * t0, a.y + (b.y - a.y) * t0);
            let p1 = pt(a.x + (b.x - a.x) * t1, a.y + (b.y - a.y) * t1);
            let sub_chord = distance(p0, p1);
            if sub_chord <= 1e-9 {
                continue;
            }
            let radius = arc_radius.max(sub_chord * 0.5 + 1e-9);
            let half = sub_chord * 0.5;
            let sagitta = radius - (radius * radius - half * half).max(0.0).sqrt();
            let mid = pt((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);
            let center = pt(
                mid.x - right_normal.x * sagitta,
                mid.y - right_normal.y * sagitta,
            );
            let v0 = p0 - center;
            let v1 = p1 - center;
            let start_angle = v0.y.atan2(v0.x);
            let sweep = (v0.x * v1.y - v0.y * v1.x).atan2(dot(v0, v1));
            if out.is_empty() {
                out.push(p0);
            }
            for j in 1..=samples {
                let angle = start_angle + sweep * j as f64 / samples as f64;
                out.push(pt(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                ));
            }
        }
    }
    if out.len() < 2 {
        return None;
    }
    if closed && out.len() > 2 {
        let first = out[0];
        let last = *out.last().unwrap();
        if distance(first, last) <= 1e-7 * (1.0 + first.x.abs().max(first.y.abs())) {
            out.pop();
        }
        Some(Geometry::Polyline(Polyline::new(out, true)))
    } else {
        Some(Geometry::Polyline(Polyline::new(out, false)))
    }
}

/// 两直线圆角结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilletResult {
    pub line1: Segment,
    pub line2: Segment,
    pub arc: Arc,
}

/// 两直线圆角：`radius` 为圆角半径，`trim` 为是否修剪/延伸原直线。
pub fn fillet_lines(
    line1: Segment,
    pick1: Point2,
    line2: Segment,
    pick2: Point2,
    radius: f64,
    trim: bool,
) -> Option<FilletResult> {
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let v1 = line1.vector();
    let v2 = line2.vector();
    let len1 = v1.norm();
    let len2 = v2.norm();
    if len1 <= EPS || len2 <= EPS {
        return None;
    }
    let denom = cross(v1, v2);
    if denom.abs() <= 1e-12 * len1 * len2 {
        return None;
    }
    let t = cross(line2.start - line1.start, v2) / denom;
    let intersection = Point2::new(line1.start.x + v1.x * t, line1.start.y + v1.y * t);
    let side1 = dot(pick1 - intersection, v1);
    let side2 = dot(pick2 - intersection, v2);
    if side1.abs() <= EPS || side2.abs() <= EPS {
        return None;
    }
    let u1 = v1 * (side1.signum() / len1);
    let u2 = v2 * (side2.signum() / len2);
    let cos_theta = dot(u1, u2).clamp(-1.0, 1.0);
    let theta = cos_theta.acos();
    if theta <= 1e-6 || (std::f64::consts::PI - theta) <= 1e-6 {
        return None;
    }
    let half = theta * 0.5;
    let tangent_dist = radius / half.tan();
    if !(tangent_dist.is_finite() && tangent_dist > 0.0) {
        return None;
    }
    let bisector = u1 + u2;
    let bis_len = bisector.norm();
    if bis_len <= 1e-12 {
        return None;
    }
    let center = intersection + (bisector / bis_len) * (radius / half.sin());
    let t1 = intersection + u1 * tangent_dist;
    let t2 = intersection + u2 * tangent_dist;
    let a1 = (t1.y - center.y).atan2(t1.x - center.x);
    let a2 = (t2.y - center.y).atan2(t2.x - center.x);
    let raw = (a2 - a1).rem_euclid(TAU);
    let sweep = if raw <= std::f64::consts::PI + 1e-9 {
        raw
    } else {
        -(TAU - raw)
    };
    let arc = Arc::new(center, radius, a1, sweep).ok()?;
    if !trim {
        return Some(FilletResult { line1, line2, arc });
    }
    let trim_line = |line: Segment, direction: Vector2, point: Point2| -> Option<Segment> {
        let p_start = dot(line.start - intersection, direction);
        let p_end = dot(line.end - intersection, direction);
        let (far, far_proj) = if p_start >= p_end {
            (line.start, p_start)
        } else {
            (line.end, p_end)
        };
        if far_proj <= tangent_dist + 1e-9 {
            return None;
        }
        Some(Segment::new(point, far))
    };
    let new_line1 = trim_line(line1, u1, t1)?;
    let new_line2 = trim_line(line2, u2, t2)?;
    Some(FilletResult {
        line1: new_line1,
        line2: new_line2,
        arc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Circle;

    #[test]
    fn offset_line_to_requested_side() {
        let line = Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)));
        let up = offset_geometry(&line, 2.0, pt(5.0, 5.0)).unwrap();
        match up {
            Geometry::Line(seg) => {
                assert!((seg.start.y - 2.0).abs() < 1e-9);
                assert!((seg.end.y - 2.0).abs() < 1e-9);
            }
            _ => panic!("expected line"),
        }
        let down = offset_geometry(&line, 2.0, pt(5.0, -5.0)).unwrap();
        match down {
            Geometry::Line(seg) => assert!((seg.start.y + 2.0).abs() < 1e-9),
            _ => panic!("expected line"),
        }
    }

    #[test]
    fn offset_circle_outward_and_inward() {
        let circle = Geometry::Circle(Circle::new(pt(0.0, 0.0), 5.0).unwrap());
        match offset_geometry(&circle, 1.0, pt(10.0, 0.0)).unwrap() {
            Geometry::Circle(c) => assert!((c.radius() - 6.0).abs() < 1e-9),
            _ => panic!("expected circle"),
        }
        match offset_geometry(&circle, 1.0, pt(0.0, 0.0)).unwrap() {
            Geometry::Circle(c) => assert!((c.radius() - 4.0).abs() < 1e-9),
            _ => panic!("expected circle"),
        }
    }

    #[test]
    fn offset_polyline_parallel_shift() {
        let poly = Geometry::Polyline(Polyline::new(
            vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0)],
            false,
        ));
        let out = offset_geometry(&poly, 1.0, pt(0.0, 10.0)).unwrap();
        match out {
            Geometry::Polyline(p) => {
                assert!((p.points[0].y - 1.0).abs() < 1e-9);
                assert!((p.points[1].y - 1.0).abs() < 1e-9);
                assert!((p.points[1].x - 9.0).abs() < 1e-9);
                assert!((p.points[2].x - 9.0).abs() < 1e-9);
            }
            _ => panic!("expected polyline"),
        }
    }

    #[test]
    fn trim_line_between_two_boundaries() {
        let target = Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)));
        let boundaries = vec![
            Geometry::Line(Segment::new(pt(3.0, -5.0), pt(3.0, 5.0))),
            Geometry::Line(Segment::new(pt(7.0, -5.0), pt(7.0, 5.0))),
        ];
        let pieces = trim_geometry(&target, pt(5.0, 0.0), &boundaries).unwrap();
        assert_eq!(pieces.len(), 2);
        match (&pieces[0], &pieces[1]) {
            (Geometry::Line(a), Geometry::Line(b)) => {
                assert!((a.end.x - 3.0).abs() < 1e-9);
                assert!((b.start.x - 7.0).abs() < 1e-9);
            }
            _ => panic!("expected lines"),
        }
    }

    #[test]
    fn extend_line_to_boundary() {
        let target = Geometry::Line(Segment::new(pt(0.0, 0.0), pt(5.0, 0.0)));
        let boundary = Geometry::Line(Segment::new(pt(8.0, -5.0), pt(8.0, 5.0)));
        let extended = extend_geometry(&target, pt(5.0, 0.0), &[boundary]).unwrap();
        match extended {
            Geometry::Line(seg) => assert!((seg.end.x - 8.0).abs() < 1e-9),
            _ => panic!("expected line"),
        }
    }

    #[test]
    fn extend_arc_to_boundary() {
        let arc = Arc::new(pt(0.0, 0.0), 5.0, 0.0, std::f64::consts::FRAC_PI_2).unwrap();
        // 半径 5 的圆在 x = -4.9 处与竖线相交（角度约 > 90°），用于延伸圆弧终点
        let boundary = Geometry::Line(Segment::new(pt(-4.9, -100.0), pt(-4.9, 100.0)));
        let extended = extend_geometry(&Geometry::Arc(arc), pt(0.0, 5.0), &[boundary]).unwrap();
        match extended {
            Geometry::Arc(a) => assert!(a.sweep_angle() > arc.sweep_angle()),
            _ => panic!("expected arc"),
        }
    }
    #[test]
    fn trim_circle_removes_clicked_quadrant() {
        let circle = Geometry::Circle(Circle::new(pt(0.0, 0.0), 10.0).unwrap());
        let boundaries = vec![
            Geometry::Line(Segment::new(pt(-20.0, 0.0), pt(20.0, 0.0))),
            Geometry::Line(Segment::new(pt(0.0, -20.0), pt(0.0, 20.0))),
        ];
        let click = pt(
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
        );
        let pieces = trim_geometry(&circle, click, &boundaries).unwrap();
        assert_eq!(pieces.len(), 1);
        match &pieces[0] {
            Geometry::Arc(arc) => {
                assert!((arc.radius() - 10.0).abs() < 1e-9);
                assert!((arc.sweep_angle() - 1.5 * std::f64::consts::PI).abs() < 1e-6);
            }
            other => panic!("expected arc, got {other:?}"),
        }
    }

    #[test]
    fn trim_arc_and_polyline() {
        let arc = Geometry::Arc(Arc::new(pt(0.0, 0.0), 10.0, 0.0, std::f64::consts::PI).unwrap());
        let boundary = vec![Geometry::Line(Segment::new(pt(0.0, -20.0), pt(0.0, 20.0)))];
        let click = pt(
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
        );
        let pieces = trim_geometry(&arc, click, &boundary).unwrap();
        assert_eq!(pieces.len(), 1);
        match &pieces[0] {
            Geometry::Arc(piece) => {
                assert!((piece.start_angle() - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
                assert!((piece.sweep_angle() - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
            }
            other => panic!("expected arc, got {other:?}"),
        }

        let polyline = Geometry::Polyline(Polyline::new(
            vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0)],
            false,
        ));
        let boundaries = vec![
            Geometry::Line(Segment::new(pt(3.0, -5.0), pt(3.0, 5.0))),
            Geometry::Line(Segment::new(pt(7.0, -5.0), pt(7.0, 5.0))),
        ];
        let pieces = trim_geometry(&polyline, pt(5.0, 0.0), &boundaries).unwrap();
        assert_eq!(pieces.len(), 2);
        for piece in pieces {
            assert!(matches!(piece, Geometry::Polyline(_)));
        }
    }

    #[test]
    fn extend_line_at_start_endpoint() {
        let target = Geometry::Line(Segment::new(pt(5.0, 0.0), pt(10.0, 0.0)));
        let boundary = Geometry::Line(Segment::new(pt(2.0, -5.0), pt(2.0, 5.0)));
        let extended = extend_geometry(&target, pt(5.0, 0.0), &[boundary]).unwrap();
        match extended {
            Geometry::Line(seg) => {
                assert!((seg.start.x - 2.0).abs() < 1e-9);
                assert!((seg.end.x - 10.0).abs() < 1e-9);
            }
            _ => panic!("expected line"),
        }
    }

    #[test]
    fn break_line_and_arc_and_join_lines() {
        let line = Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)));
        let pieces = break_geometry(&line, pt(4.0, 0.0), Some(pt(6.0, 0.0))).unwrap();
        assert_eq!(pieces.len(), 2);
        let joined = join_geometries(&[
            Geometry::Line(Segment::new(pt(0.0, 0.0), pt(4.0, 0.0))),
            Geometry::Line(Segment::new(pt(4.0, 0.0), pt(10.0, 0.0))),
        ])
        .unwrap();
        assert_eq!(joined, line);

        // 单点打断直线成两段，再合并回来
        let split = break_geometry(&line, pt(5.0, 0.0), None).unwrap();
        assert_eq!(split.len(), 2);
        assert_eq!(join_geometries(&split).unwrap(), line);

        // 圆弧单点打断
        let arc = Geometry::Arc(Arc::new(pt(0.0, 0.0), 10.0, 0.0, std::f64::consts::PI).unwrap());
        let (seg1, _, _, s1) = nearest_on_polyline(
            &Polyline::new(vec![pt(0.0, 0.0), pt(10.0, 0.0)], false),
            pt(5.0, 0.0),
        )
        .unwrap();
        let _ = (seg1, s1);
        let arc_pieces = break_geometry(&arc, pt(10.0, 0.0), Some(pt(0.0, 10.0))).unwrap();
        assert_eq!(arc_pieces.len(), 1);
    }

    #[test]
    fn break_and_join_polyline() {
        let poly = Polyline::new(vec![pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0)], false);
        let geom = Geometry::Polyline(poly.clone());
        let split = break_geometry(&geom, pt(5.0, 0.0), None).unwrap();
        assert_eq!(split.len(), 2);
        let joined = join_geometries(&split).unwrap();
        match joined {
            Geometry::Polyline(joined) => {
                assert_eq!(joined.point_count(), 4);
                assert!(joined.points.contains(&pt(5.0, 0.0)));
            }
            _ => panic!("expected polyline"),
        }
        let _ = poly;
    }

    #[test]
    fn stretch_moves_only_vertices_in_window() {
        let line = Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0)));
        let window = Aabb::new(pt(9.0, -1.0), pt(11.0, 1.0)).unwrap();
        let stretched = stretch_geometry(&line, &window, Vector2::new(5.0, 2.0)).unwrap();
        match stretched {
            Geometry::Line(seg) => {
                assert_eq!(seg.start, pt(0.0, 0.0));
                assert_eq!(seg.end, pt(15.0, 2.0));
            }
            _ => panic!("expected line"),
        }
        let poly = Geometry::Polyline(Polyline::new(
            vec![pt(0.0, 0.0), pt(5.0, 0.0), pt(10.0, 0.0)],
            false,
        ));
        let stretched = stretch_geometry(&poly, &window, Vector2::new(0.0, 3.0)).unwrap();
        match stretched {
            Geometry::Polyline(p) => {
                assert_eq!(p.points[0], pt(0.0, 0.0));
                assert_eq!(p.points[1], pt(5.0, 0.0));
                assert_eq!(p.points[2], pt(10.0, 3.0));
            }
            _ => panic!("expected polyline"),
        }
    }

    #[test]
    fn chamfer_two_lines() {
        let l1 = Segment::new(pt(0.0, 0.0), pt(10.0, 0.0));
        let l2 = Segment::new(pt(0.0, 0.0), pt(0.0, 10.0));
        let result = chamfer_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, 3.0, true).unwrap();
        assert!((result.chamfer.start.x - 2.0).abs() < 1e-9);
        assert!((result.chamfer.end.y - 3.0).abs() < 1e-9);
        assert!((result.line1.start.x - 2.0).abs() < 1e-9);
        assert!((result.line2.start.y - 3.0).abs() < 1e-9);
        // 不修剪时保留原线
        let keep = chamfer_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, 3.0, false).unwrap();
        assert_eq!(keep.line1, l1);
        assert_eq!(keep.line2, l2);
    }

    #[test]
    fn revision_cloud_generates_closed_polyline() {
        let pts = vec![pt(0.0, 0.0), pt(20.0, 0.0), pt(20.0, 10.0), pt(0.0, 10.0)];
        let cloud = revision_cloud(&pts, true, 3.0).unwrap();
        match cloud {
            Geometry::Polyline(poly) => {
                assert!(poly.closed);
                assert!(poly.point_count() > 8);
                assert!(poly.bounding_box().unwrap().height() > 10.0);
            }
            _ => panic!("expected polyline"),
        }
    }

    #[test]
    fn fillet_two_lines() {
        let l1 = Segment::new(pt(0.0, 0.0), pt(10.0, 0.0));
        let l2 = Segment::new(pt(0.0, 0.0), pt(0.0, 10.0));
        let result = fillet_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, true).unwrap();
        assert!((result.arc.radius() - 2.0).abs() < 1e-9);
        assert!((result.line1.start.x - 2.0).abs() < 1e-9);
        assert!((result.line1.start.y).abs() < 1e-9);
        assert!((result.line2.start.y - 2.0).abs() < 1e-9);
        let keep = fillet_lines(l1, pt(8.0, 0.0), l2, pt(0.0, 8.0), 2.0, false).unwrap();
        assert_eq!(keep.line1, l1);
        assert_eq!(keep.line2, l2);
    }
}
