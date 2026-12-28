use super::{Aabb, Point2, Transform2, Vector2};
use serde::{Deserialize, Serialize};

/// 线段（坐标须为有限值；允许退化为零长度）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: Point2,
    pub end: Point2,
}

impl Segment {
    pub const fn new(start: Point2, end: Point2) -> Self {
        Self { start, end }
    }

    /// `end - start`。
    pub fn vector(&self) -> Vector2 {
        self.end - self.start
    }

    pub fn length_squared(&self) -> f64 {
        let v = self.vector();
        v.x * v.x + v.y * v.y
    }

    pub fn length(&self) -> f64 {
        let v = self.vector();
        v.x.hypot(v.y)
    }

    pub fn midpoint(&self) -> Point2 {
        Point2::new(
            (self.start.x + self.end.x) * 0.5,
            (self.start.y + self.end.y) * 0.5,
        )
    }

    /// 单位方向向量；零长度线段返回 `None`。
    pub fn direction(&self) -> Option<Vector2> {
        let v = self.vector();
        let len = v.x.hypot(v.y);
        if len == 0.0 || !len.is_finite() {
            None
        } else {
            Some(Vector2::new(v.x / len, v.y / len))
        }
    }

    /// 参数方程点：`t = 0` 为起点，`t = 1` 为终点；`t` 可超出 `[0, 1]` 表示延长线。
    pub fn point_at(&self, t: f64) -> Point2 {
        // 端点精确返回，避免大坐标下 `start + (end - start) * 1.0` 的舍入误差
        if t == 0.0 {
            return self.start;
        }
        if t == 1.0 {
            return self.end;
        }
        Point2::new(
            self.start.x + (self.end.x - self.start.x) * t,
            self.start.y + (self.end.y - self.start.y) * t,
        )
    }

    /// 线段上离 `p` 最近的点（投影参数钳制在 `[0, 1]`）。
    pub fn closest_point(&self, p: Point2) -> Point2 {
        let v = self.vector();
        let len_sq = v.x * v.x + v.y * v.y;
        if len_sq == 0.0 {
            return self.start;
        }
        let t =
            (((p.x - self.start.x) * v.x + (p.y - self.start.y) * v.y) / len_sq).clamp(0.0, 1.0);
        self.point_at(t)
    }

    /// 点到线段的最短距离。
    pub fn distance_to_point(&self, p: Point2) -> f64 {
        let c = self.closest_point(p);
        (p.x - c.x).hypot(p.y - c.y)
    }

    pub fn bounding_box(&self) -> Aabb {
        Aabb::from_extents(
            Point2::new(self.start.x.min(self.end.x), self.start.y.min(self.end.y)),
            Point2::new(self.start.x.max(self.end.x), self.start.y.max(self.end.y)),
        )
    }

    pub fn transformed(&self, transform: &Transform2) -> Self {
        Self::new(
            transform.transform_point(self.start),
            transform.transform_point(self.end),
        )
    }

    pub fn reversed(&self) -> Self {
        Self::new(self.end, self.start)
    }

    pub fn is_degenerate(&self) -> bool {
        self.start == self.end
    }
}
