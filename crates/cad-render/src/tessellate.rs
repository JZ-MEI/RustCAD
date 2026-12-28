//! CPU 几何离散：把实体几何转为线段集合（全程 f64），由线段着色器扩展为屏幕空间四边形。
//!
//! 圆 / 圆弧的分段数按当前缩放下的弦高误差（物理像素）自适应。

use cad_core::{Arc, Geometry, Segment};

/// 弦高误差容限（物理像素）。
pub const CHORD_TOLERANCE_PX: f64 = 0.25;
/// 单个圆 / 圆弧的分段数上限。
pub const MAX_ARC_SEGMENTS: usize = 4096;

/// 按半径像素 `radius_px` 与扫描角 `sweep_angle` 计算分段数。
///
/// 弦高 `s ≈ r_px · Δθ² / 8 ≤ tol`，取 `n = ceil(|sweep| / sqrt(8·tol / r_px))`。
pub fn arc_segment_count(radius_px: f64, sweep_angle: f64) -> usize {
    let sweep = sweep_angle.abs();
    if !(radius_px.is_finite() && radius_px > 0.0) || !(sweep.is_finite() && sweep > 0.0) {
        return 1;
    }
    let step = (8.0 * CHORD_TOLERANCE_PX / radius_px).sqrt();
    let n = (sweep / step).ceil();
    if !n.is_finite() || n < 1.0 {
        1
    } else {
        (n as usize).min(MAX_ARC_SEGMENTS)
    }
}

fn push_arc(arc: &Arc, zoom_phys: f64, out: &mut Vec<Segment>) {
    let n = arc_segment_count(arc.radius() * zoom_phys, arc.sweep_angle());
    let mut prev = arc.start_point();
    for i in 1..=n {
        let cur = arc.point_at(i as f64 / n as f64);
        out.push(Segment::new(prev, cur));
        prev = cur;
    }
}

/// 把单个实体几何离散为线段（世界坐标 f64）并追加到 `out`。
///
/// `zoom_phys` 为「物理像素 / 世界单位」，决定圆与圆弧的分段密度。
/// 文字不产生线段（由 glyphon 文字管线绘制）；标注展开为标注线 + 圆弧。
pub fn tessellate_geometry(geometry: &Geometry, zoom_phys: f64, out: &mut Vec<Segment>) {
    match geometry {
        Geometry::Line(segment) => out.push(*segment),
        Geometry::Circle(circle) => {
            let n = arc_segment_count(circle.radius() * zoom_phys, std::f64::consts::TAU);
            let mut prev = circle.point_at_angle(0.0);
            for i in 1..=n {
                let angle = std::f64::consts::TAU * (i as f64) / (n as f64);
                let cur = circle.point_at_angle(angle);
                out.push(Segment::new(prev, cur));
                prev = cur;
            }
        }
        Geometry::Arc(arc) => push_arc(arc, zoom_phys, out),
        Geometry::Polyline(polyline) => out.extend(polyline.segments()),
        Geometry::Dimension(dimension) => {
            let graphics = dimension.graphics();
            for (a, b) in graphics.segments {
                out.push(Segment::new(a, b));
            }
            if let Some(arc) = &graphics.arc {
                push_arc(arc, zoom_phys, out);
            }
        }
        Geometry::Text(_) => {}
        // 块参照需先由文档展开为基本几何再离散
        Geometry::Block(_) => {}
        Geometry::Ellipse(ellipse) => {
            let n = arc_segment_count(
                ellipse.rx().max(ellipse.ry()) * zoom_phys,
                std::f64::consts::TAU,
            );
            let mut prev = ellipse.point_at(0.0);
            for i in 1..=n {
                let cur = ellipse.point_at(i as f64 / n as f64);
                out.push(Segment::new(prev, cur));
                prev = cur;
            }
        }
        Geometry::Spline(spline) => out.extend(spline.segments(12)),
        Geometry::Leader(leader) => {
            for (a, b) in leader.segments() {
                out.push(Segment::new(a, b));
            }
        }
        Geometry::Table(table) => out.extend(table.segments()),
        Geometry::Hatch(hatch) => out.extend(hatch.segments()),
        Geometry::Image(image) => out.extend(image.outline_segments()),
        Geometry::Point(point) => {
            // 点实体绘制为屏幕空间固定大小的十字标记（约半径 3px）
            let half = 3.0 / zoom_phys.max(1e-9);
            out.push(Segment::new(
                cad_core::pt(point.x - half, point.y),
                cad_core::pt(point.x + half, point.y),
            ));
            out.push(Segment::new(
                cad_core::pt(point.x, point.y - half),
                cad_core::pt(point.x, point.y + half),
            ));
        }
    }
}
