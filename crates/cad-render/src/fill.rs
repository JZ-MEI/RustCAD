//! 实心填充三角化：按顶点 y 轴扫描线做梯形分解（even-odd 规则，支持凹多边形与孤岛）。
//!
//! 输出模型坐标三角形，供 wgpu 画布填充管线与 PDF/打印复用。

use cad_core::{Hatch, Point2};

fn sanitize(points: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for &point in points {
        if !(point.x.is_finite() && point.y.is_finite()) {
            continue;
        }
        if let Some(last) = out.last() {
            if (last.x - point.x).abs() <= 1e-9 && (last.y - point.y).abs() <= 1e-9 {
                continue;
            }
        }
        out.push(point);
    }
    if out.len() > 1 {
        let first = out[0];
        let last = out[out.len() - 1];
        if (first.x - last.x).abs() <= 1e-9 && (first.y - last.y).abs() <= 1e-9 {
            out.pop();
        }
    }
    out
}

#[derive(Clone, Copy)]
struct ScanEdge {
    low_y: f64,
    high_y: f64,
    low_x: f64,
    inv_slope: f64,
}

fn triangulate_even_odd(loops: &[Vec<Point2>]) -> Vec<[Point2; 3]> {
    let mut ys: Vec<f64> = loops
        .iter()
        .flat_map(|points| points.iter().map(|p| p.y))
        .filter(|y| y.is_finite())
        .collect();
    ys.sort_by(f64::total_cmp);
    let mut levels: Vec<f64> = Vec::new();
    for y in ys {
        if let Some(last) = levels.last().copied() {
            let tolerance = 1e-9 * (1.0 + y.abs().max(last.abs()));
            if (y - last).abs() <= tolerance {
                continue;
            }
        }
        levels.push(y);
    }
    if levels.len() < 2 {
        return Vec::new();
    }
    let mut edges: Vec<ScanEdge> = Vec::new();
    for points in loops {
        let n = points.len();
        if n < 3 {
            continue;
        }
        for index in 0..n {
            let a = points[index];
            let b = points[(index + 1) % n];
            if (a.y - b.y).abs() <= 1e-12 {
                continue;
            }
            let (low, high) = if a.y < b.y { (a, b) } else { (b, a) };
            edges.push(ScanEdge {
                low_y: low.y,
                high_y: high.y,
                low_x: low.x,
                inv_slope: (high.x - low.x) / (high.y - low.y),
            });
        }
    }
    edges.sort_by(|a, b| a.low_y.total_cmp(&b.low_y));
    let mut active: Vec<usize> = Vec::new();
    let mut next_edge = 0usize;
    let mut xs: Vec<f64> = Vec::new();
    let mut out: Vec<[Point2; 3]> = Vec::new();
    for window in levels.windows(2) {
        let y0 = window[0];
        let y1 = window[1];
        if y1 - y0 <= 1e-12 {
            continue;
        }
        let mid_y = 0.5 * (y0 + y1);
        while next_edge < edges.len() && edges[next_edge].low_y <= mid_y {
            active.push(next_edge);
            next_edge += 1;
        }
        active.retain(|&index| edges[index].high_y > mid_y);
        if active.len() < 2 {
            continue;
        }
        xs.clear();
        for &index in &active {
            let edge = &edges[index];
            xs.push(edge.low_x + edge.inv_slope * (mid_y - edge.low_y));
        }
        xs.sort_by(f64::total_cmp);
        let mut index = 0usize;
        while index + 1 < xs.len() {
            let x0 = xs[index];
            let x1 = xs[index + 1];
            if x1 - x0 > 1e-12 {
                let bl = Point2::new(x0, y0);
                let br = Point2::new(x1, y0);
                let tr = Point2::new(x1, y1);
                let tl = Point2::new(x0, y1);
                out.push([bl, br, tr]);
                out.push([bl, tr, tl]);
            }
            index += 2;
        }
    }
    out
}

/// 把实心填充（`Hatch::is_solid_fill()`）三角化为模型坐标三角形列表。
pub fn solid_hatch_triangles(hatch: &Hatch) -> Vec<[Point2; 3]> {
    if !hatch.is_solid_fill() {
        return Vec::new();
    }
    let boundary = sanitize(&hatch.boundary);
    if boundary.len() < 3 {
        return Vec::new();
    }
    let mut loops = vec![boundary];
    for island in hatch.active_islands() {
        let cleaned = sanitize(island);
        if cleaned.len() >= 3 {
            loops.push(cleaned);
        }
    }
    triangulate_even_odd(&loops)
}

/// 实心填充参与 even-odd 填充的多边形环（外边界 + 生效孤岛），供 PDF / 打印栅格化使用。
pub fn solid_hatch_loops(hatch: &Hatch) -> Vec<Vec<Point2>> {
    if !hatch.is_solid_fill() {
        return Vec::new();
    }
    let boundary = sanitize(&hatch.boundary);
    if boundary.len() < 3 {
        return Vec::new();
    }
    let mut loops = vec![boundary];
    for island in hatch.active_islands() {
        let cleaned = sanitize(island);
        if cleaned.len() >= 3 {
            loops.push(cleaned);
        }
    }
    loops
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{IslandMode, pt};

    fn square(min: f64, max: f64) -> Vec<Point2> {
        vec![pt(min, min), pt(max, min), pt(max, max), pt(min, max)]
    }

    #[test]
    fn square_fills_expected_area() {
        let hatch = Hatch {
            boundary: square(0.0, 10.0),
            angle: 0.0,
            spacing: 1.0,
            double: false,
            pattern: "SOLID".to_string(),
            islands: Vec::new(),
            island_mode: IslandMode::Normal,
        };
        let triangles = solid_hatch_triangles(&hatch);
        assert!(!triangles.is_empty());
        let area: f64 = triangles
            .iter()
            .map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() * 0.5)
            .sum();
        assert!((area - 100.0).abs() < 1e-6, "area = {area}");
    }

    #[test]
    fn island_is_cut_out() {
        let hatch = Hatch {
            boundary: square(0.0, 10.0),
            angle: 0.0,
            spacing: 1.0,
            double: false,
            pattern: "SOLID".to_string(),
            islands: vec![square(3.0, 7.0)],
            island_mode: IslandMode::Normal,
        };
        let triangles = solid_hatch_triangles(&hatch);
        let area: f64 = triangles
            .iter()
            .map(|[a, b, c]| ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() * 0.5)
            .sum();
        assert!((area - 84.0).abs() < 1e-6, "area = {area}");
    }

    #[test]
    fn non_solid_hatch_returns_no_triangles() {
        let hatch = Hatch {
            boundary: square(0.0, 10.0),
            angle: 0.0,
            spacing: 1.0,
            double: false,
            pattern: "ANSI31".to_string(),
            islands: Vec::new(),
            island_mode: IslandMode::Normal,
        };
        assert!(solid_hatch_triangles(&hatch).is_empty());
    }
}
