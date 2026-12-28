use super::{Aabb, Point2, Transform2, ensure_finite_point};
use crate::error::GeomError;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

/// 圆（半径恒为有限正数）。
///
/// 反序列化时经 [`Circle::new`] 校验，非法半径/坐标会被拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "CircleData")]
pub struct Circle {
    center: Point2,
    radius: f64,
}

#[derive(Deserialize)]
struct CircleData {
    center: Point2,
    radius: f64,
}

impl TryFrom<CircleData> for Circle {
    type Error = GeomError;

    fn try_from(data: CircleData) -> Result<Self, Self::Error> {
        Self::new(data.center, data.radius)
    }
}

impl Circle {
    /// 构造并校验：圆心有限，半径有限且 `> 0`。
    pub fn new(center: Point2, radius: f64) -> Result<Self, GeomError> {
        ensure_finite_point(center)?;
        if !radius.is_finite() || radius <= 0.0 {
            return Err(GeomError::InvalidRadius(radius));
        }
        Ok(Self { center, radius })
    }

    pub const fn center(&self) -> Point2 {
        self.center
    }

    pub const fn radius(&self) -> f64 {
        self.radius
    }

    pub fn diameter(&self) -> f64 {
        self.radius * 2.0
    }

    pub fn circumference(&self) -> f64 {
        TAU * self.radius
    }

    pub fn area(&self) -> f64 {
        PI * self.radius * self.radius
    }

    /// 圆上方向角为 `angle`（弧度）的点。
    pub fn point_at_angle(&self, angle: f64) -> Point2 {
        Point2::new(
            self.center.x + self.radius * angle.cos(),
            self.center.y + self.radius * angle.sin(),
        )
    }

    /// 点是否在圆内或圆上。
    pub fn contains_point(&self, p: Point2) -> bool {
        (p.x - self.center.x).hypot(p.y - self.center.y) <= self.radius
    }

    pub fn bounding_box(&self) -> Aabb {
        Aabb::from_extents(
            Point2::new(self.center.x - self.radius, self.center.y - self.radius),
            Point2::new(self.center.x + self.radius, self.center.y + self.radius),
        )
    }

    /// 经相似变换得到新圆；非相似变换（如非均匀缩放）或退化变换返回 `None`。
    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        Self::new(
            transform.transform_point(self.center),
            self.radius * sim.scale,
        )
        .ok()
    }
}
