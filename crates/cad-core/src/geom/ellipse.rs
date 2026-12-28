//! 椭圆（中心 + 长/短半轴 + 旋转角）。

use super::{Aabb, Point2, Segment, Transform2, Vector2, distance, ensure_finite_point, pt};
use crate::error::GeomError;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// 椭圆：`rx` / `ry` 为沿旋转后 x / y 轴的半轴长度。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "EllipseData")]
pub struct Ellipse {
    center: Point2,
    rx: f64,
    ry: f64,
    rotation: f64,
}

#[derive(Deserialize)]
struct EllipseData {
    center: Point2,
    rx: f64,
    ry: f64,
    rotation: f64,
}

impl TryFrom<EllipseData> for Ellipse {
    type Error = GeomError;

    fn try_from(data: EllipseData) -> Result<Self, Self::Error> {
        Self::new(data.center, data.rx, data.ry, data.rotation)
    }
}

impl Ellipse {
    pub fn new(center: Point2, rx: f64, ry: f64, rotation: f64) -> Result<Self, GeomError> {
        ensure_finite_point(center)?;
        if !(rx.is_finite() && rx > 0.0) {
            return Err(GeomError::InvalidRadius(rx));
        }
        if !(ry.is_finite() && ry > 0.0) {
            return Err(GeomError::InvalidRadius(ry));
        }
        if !rotation.is_finite() {
            return Err(GeomError::NonFinite);
        }
        Ok(Self {
            center,
            rx,
            ry,
            rotation,
        })
    }

    pub const fn center(&self) -> Point2 {
        self.center
    }
    pub const fn rx(&self) -> f64 {
        self.rx
    }
    pub const fn ry(&self) -> f64 {
        self.ry
    }
    pub const fn rotation(&self) -> f64 {
        self.rotation
    }

    /// 参数 `angle` 处的点（参数角，非极角）。
    pub fn point_at_angle(&self, angle: f64) -> Point2 {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let x = self.rx * angle.cos();
        let y = self.ry * angle.sin();
        pt(
            self.center.x + cos_r * x - sin_r * y,
            self.center.y + sin_r * x + cos_r * y,
        )
    }

    pub fn point_at(&self, t: f64) -> Point2 {
        self.point_at_angle(TAU * t)
    }

    pub fn bounding_box(&self) -> Aabb {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let half_w = ((self.rx * cos_r).powi(2) + (self.ry * sin_r).powi(2)).sqrt();
        let half_h = ((self.rx * sin_r).powi(2) + (self.ry * cos_r).powi(2)).sqrt();
        Aabb::from_extents(
            pt(self.center.x - half_w, self.center.y - half_h),
            pt(self.center.x + half_w, self.center.y + half_h),
        )
    }

    /// 采样为折线线段（闭合）。
    pub fn segments(&self, count: usize) -> Vec<Segment> {
        let n = count.max(8);
        let mut out = Vec::with_capacity(n);
        let mut prev = self.point_at(0.0);
        for i in 1..=n {
            let cur = self.point_at(i as f64 / n as f64);
            out.push(Segment::new(prev, cur));
            prev = cur;
        }
        out
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        self.segments(96)
            .iter()
            .map(|seg| seg.distance_to_point(p))
            .fold(f64::INFINITY, f64::min)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let center = transform.transform_point(self.center);
        let dir = Vector2::new(self.rotation.cos(), self.rotation.sin());
        let mapped = transform.transform_vector(dir);
        let rotation = mapped.y.atan2(mapped.x);
        Self::new(center, self.rx * sim.scale, self.ry * sim.scale, rotation).ok()
    }

    /// 点是否在椭圆内部（用于偏移判断）。
    pub fn contains_point(&self, p: Point2) -> bool {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let dx = p.x - self.center.x;
        let dy = p.y - self.center.y;
        let lx = cos_r * dx + sin_r * dy;
        let ly = -sin_r * dx + cos_r * dy;
        (lx * lx) / (self.rx * self.rx) + (ly * ly) / (self.ry * self.ry) <= 1.0
    }

    /// 椭圆周长近似（Ramanujan）。
    pub fn circumference(&self) -> f64 {
        let a = self.rx.max(self.ry);
        let b = self.rx.min(self.ry);
        let h = ((a - b) / (a + b)).powi(2);
        std::f64::consts::PI * (a + b) * (1.0 + 3.0 * h / (10.0 + (4.0 - 3.0 * h).sqrt()))
    }

    /// 点到中心距离（辅助）。
    pub fn center_distance(&self, p: Point2) -> f64 {
        distance(p, self.center)
    }
}
