//! 2D 相机：f64 世界坐标 ↔ 屏幕逻辑坐标（逻辑像素 / point）。
//!
//! 所有坐标运算都在 f64 下完成；渲染时才通过浮动原点转换为 f32。

use cad_core::{Aabb, Point2, pt};

/// 二维正交相机。`zoom` 为每个世界单位对应的逻辑像素数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera2d {
    /// 画布中心对应的世界坐标。
    pub center: Point2,
    /// 逻辑像素 / 世界单位。
    pub zoom: f64,
}

impl Camera2d {
    pub const MIN_ZOOM: f64 = 1e-6;
    pub const MAX_ZOOM: f64 = 1e9;

    pub fn new(center: Point2, zoom: f64) -> Self {
        Self {
            center,
            zoom: zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM),
        }
    }

    /// 世界坐标 → 画布逻辑像素（原点在画布左上角，y 向下）。
    pub fn world_to_screen(&self, world: Point2, canvas_size: [f64; 2]) -> [f64; 2] {
        [
            canvas_size[0] * 0.5 + (world.x - self.center.x) * self.zoom,
            canvas_size[1] * 0.5 - (world.y - self.center.y) * self.zoom,
        ]
    }

    /// 画布逻辑像素 → 世界坐标。
    pub fn screen_to_world(&self, screen: [f64; 2], canvas_size: [f64; 2]) -> Point2 {
        pt(
            self.center.x + (screen[0] - canvas_size[0] * 0.5) / self.zoom,
            self.center.y - (screen[1] - canvas_size[1] * 0.5) / self.zoom,
        )
    }

    /// 按屏幕逻辑像素拖动平移视图（内容跟随光标移动）。
    pub fn pan_by_screen(&mut self, delta: [f64; 2]) {
        self.center.x -= delta[0] / self.zoom;
        self.center.y += delta[1] / self.zoom;
    }

    /// 以画布上 `anchor_screen`（逻辑像素）为锚点缩放：锚点下的世界坐标保持不动。
    pub fn zoom_at_screen(&mut self, factor: f64, anchor_screen: [f64; 2], canvas_size: [f64; 2]) {
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let world = self.screen_to_world(anchor_screen, canvas_size);
        self.zoom = (self.zoom * factor).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        self.center.x = world.x - (anchor_screen[0] - canvas_size[0] * 0.5) / self.zoom;
        self.center.y = world.y + (anchor_screen[1] - canvas_size[1] * 0.5) / self.zoom;
    }

    /// 当前可视世界范围（最小 / 最大角点）。
    pub fn visible_world_rect(&self, canvas_size: [f64; 2]) -> Aabb {
        let tl = self.screen_to_world([0.0, 0.0], canvas_size);
        let br = self.screen_to_world([canvas_size[0], canvas_size[1]], canvas_size);
        let (min_x, max_x) = if tl.x <= br.x {
            (tl.x, br.x)
        } else {
            (br.x, tl.x)
        };
        let (min_y, max_y) = if br.y <= tl.y {
            (br.y, tl.y)
        } else {
            (tl.y, br.y)
        };
        Aabb::new(pt(min_x, min_y), pt(max_x, max_y)).expect("visible rect is finite and ordered")
    }

    /// 缩放并居中，使 `bounds` 完整显示在画布内（四周留约 10% 边距）。
    pub fn fit_bounds(&mut self, bounds: &Aabb, canvas_size: [f64; 2]) {
        if !(canvas_size[0] > 0.0 && canvas_size[1] > 0.0) {
            return;
        }
        self.center = bounds.center();
        let width = bounds.width();
        let height = bounds.height();
        if width <= 1e-9 && height <= 1e-9 {
            // 退化包围盒（单点）：保持一个可读的默认缩放
            self.zoom = 50.0;
            return;
        }
        let zoom_x = if width > 1e-9 {
            0.9 * canvas_size[0] / width
        } else {
            f64::INFINITY
        };
        let zoom_y = if height > 1e-9 {
            0.9 * canvas_size[1] / height
        } else {
            f64::INFINITY
        };
        self.zoom = zoom_x.min(zoom_y).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
    }
}

impl Default for Camera2d {
    fn default() -> Self {
        Self::new(pt(0.0, 0.0), 1.0)
    }
}
