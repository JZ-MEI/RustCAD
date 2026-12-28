//! 二维几何原语（全程 f64）。
//!
//! 约定：
//! - 所有坐标必须为有限值；`Segment`、`Polyline` 不校验，`Circle`、`Arc`、`Aabb` 在构造时校验。
//! - 方向/共圆判断使用 [`orient2d`]、[`incircle`] 稳健谓词，禁止用裸 epsilon 判断退化。

pub mod aabb;
pub mod arc;
pub mod circle;
pub mod ellipse;
pub mod intersect;
pub mod polyline;
pub mod predicates;
pub mod segment;
pub mod transform;

pub use aabb::Aabb;
pub use arc::Arc;
pub use circle::Circle;
pub use ellipse::Ellipse;
pub use intersect::{
    intersect_arc_arc, intersect_circle_arc, intersect_circle_circle, intersect_segment_arc,
    intersect_segment_circle, intersect_segments,
};
pub use polyline::Polyline;
pub use predicates::{incircle, orient2d};
pub use segment::Segment;
pub use transform::{Similarity, Transform2};

use crate::error::GeomError;

/// 二维点（f64）。
pub type Point2 = nalgebra::Point2<f64>;
/// 二维向量（f64）。
pub type Vector2 = nalgebra::Vector2<f64>;

/// 构造点。
pub const fn pt(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

/// 构造向量。
pub const fn vec2(x: f64, y: f64) -> Vector2 {
    Vector2::new(x, y)
}

/// 二维叉积（z 分量）：`a.x * b.y - a.y * b.x`。
pub fn cross(a: Vector2, b: Vector2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// 二维点积。
pub fn dot(a: Vector2, b: Vector2) -> f64 {
    a.x * b.x + a.y * b.y
}

/// 两点欧氏距离（内部用 hypot，避免中间溢出）。
pub fn distance(a: Point2, b: Point2) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// 两点距离的平方。
pub fn distance_squared(a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dx * dx + dy * dy
}

/// 两点中点。
pub fn midpoint(a: Point2, b: Point2) -> Point2 {
    Point2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

/// 线性插值：`t = 0` 为 `a`，`t = 1` 为 `b`。
pub fn lerp(a: Point2, b: Point2, t: f64) -> Point2 {
    Point2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

pub(crate) fn ensure_finite_point(p: Point2) -> Result<(), GeomError> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(())
    } else {
        Err(GeomError::NonFinite)
    }
}
