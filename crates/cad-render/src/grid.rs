//! 自适应网格：按当前缩放选择 1 / 2 / 5 × 10^k 的世界间距，生成可视范围内的网格线。

use cad_core::{Point2, Segment, pt};

/// 每条网格线之间的目标逻辑像素间距（实际间距落在 [目标, 2×目标) 之间）。
pub const TARGET_GRID_SPACING_PX: f64 = 20.0;
/// 单轴最多生成的网格线数，超过则认为输入异常并放弃绘制网格。
pub const MAX_GRID_LINES_PER_AXIS: i64 = 512;
/// 每多少条细网格线出现一条主网格线（世界坐标 0 所在线为主网格线）。
pub const MAJOR_GRID_EVERY: i64 = 5;

struct GridExtent {
    step: f64,
    i0: i64,
    i1: i64,
    j0: i64,
    j1: i64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

fn grid_extent(
    camera_center: Point2,
    canvas_phys: [f64; 2],
    zoom_phys: f64,
    target_px: f64,
) -> Option<GridExtent> {
    if !(canvas_phys[0] > 0.0 && canvas_phys[1] > 0.0 && zoom_phys.is_finite() && zoom_phys > 0.0) {
        return None;
    }
    let step = nice_grid_step(target_px, zoom_phys);
    if !(step.is_finite() && step > 0.0) {
        return None;
    }
    let half_w = canvas_phys[0] * 0.5 / zoom_phys;
    let half_h = canvas_phys[1] * 0.5 / zoom_phys;
    let min_x = camera_center.x - half_w;
    let max_x = camera_center.x + half_w;
    let min_y = camera_center.y - half_h;
    let max_y = camera_center.y + half_h;
    if !(min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite()) {
        return None;
    }
    let i0 = (min_x / step).floor();
    let i1 = (max_x / step).ceil();
    let j0 = (min_y / step).floor();
    let j1 = (max_y / step).ceil();
    if !(i0.is_finite() && i1.is_finite() && j0.is_finite() && j1.is_finite()) {
        return None;
    }
    if i1 - i0 > MAX_GRID_LINES_PER_AXIS as f64 || j1 - j0 > MAX_GRID_LINES_PER_AXIS as f64 {
        return None;
    }
    Some(GridExtent {
        step,
        i0: i0 as i64,
        i1: i1 as i64,
        j0: j0 as i64,
        j1: j1 as i64,
        min_x,
        max_x,
        min_y,
        max_y,
    })
}

/// 选择不小于 `target_px` 物理像素的「好看」世界间距（1 / 2 / 2.5 / 5 × 10^k）。
///
/// 使用 2.5 档位让可选间距更细：相邻档位倍数不超过 2，实际像素间距始终落在
/// `[target_px, 2 × target_px)` 内，缩放时网格疏密变化更均匀。
pub fn nice_grid_step(target_px: f64, zoom_phys: f64) -> f64 {
    if !(target_px.is_finite() && target_px > 0.0 && zoom_phys.is_finite() && zoom_phys > 0.0) {
        return 1.0;
    }
    let raw = target_px / zoom_phys;
    let exponent = raw.log10().floor();
    let base = 10f64.powf(exponent);
    for multiple in [1.0, 2.0, 2.5, 5.0] {
        if raw <= multiple * base {
            return multiple * base;
        }
    }
    10.0 * base
}

/// 生成覆盖相机可视范围的网格线段（世界坐标 f64）。
///
/// `canvas_phys` 为画布物理像素尺寸，`zoom_phys` 为物理像素 / 世界单位。
pub fn grid_segments(
    camera_center: Point2,
    canvas_phys: [f64; 2],
    zoom_phys: f64,
    target_px: f64,
) -> Vec<Segment> {
    let Some(extent) = grid_extent(camera_center, canvas_phys, zoom_phys, target_px) else {
        return Vec::new();
    };
    let capacity = ((extent.i1 - extent.i0 + 1) + (extent.j1 - extent.j0 + 1)) as usize;
    let mut segments = Vec::with_capacity(capacity);
    for i in extent.i0..=extent.i1 {
        let x = i as f64 * extent.step;
        segments.push(Segment::new(pt(x, extent.min_y), pt(x, extent.max_y)));
    }
    for j in extent.j0..=extent.j1 {
        let y = j as f64 * extent.step;
        segments.push(Segment::new(pt(extent.min_x, y), pt(extent.max_x, y)));
    }
    segments
}

/// 生成分层网格：返回 `(minor, major)` 线段。
///
/// 网格线按整数索引能被 [`MAJOR_GRID_EVERY`] 整除（含世界坐标 0 轴）归入主网格，
/// 其余归入细网格，供渲染器用两种亮度绘制。
pub fn grid_segments_tiered(
    camera_center: Point2,
    canvas_phys: [f64; 2],
    zoom_phys: f64,
    target_px: f64,
) -> (Vec<Segment>, Vec<Segment>) {
    let Some(extent) = grid_extent(camera_center, canvas_phys, zoom_phys, target_px) else {
        return (Vec::new(), Vec::new());
    };
    let mut minor = Vec::new();
    let mut major = Vec::new();
    for i in extent.i0..=extent.i1 {
        let x = i as f64 * extent.step;
        let segment = Segment::new(pt(x, extent.min_y), pt(x, extent.max_y));
        if i.rem_euclid(MAJOR_GRID_EVERY) == 0 {
            major.push(segment);
        } else {
            minor.push(segment);
        }
    }
    for j in extent.j0..=extent.j1 {
        let y = j as f64 * extent.step;
        let segment = Segment::new(pt(extent.min_x, y), pt(extent.max_x, y));
        if j.rem_euclid(MAJOR_GRID_EVERY) == 0 {
            major.push(segment);
        } else {
            minor.push(segment);
        }
    }
    (minor, major)
}
