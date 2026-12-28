use super::{Aabb, Point2, Transform2, Vector2, ensure_finite_point};
use crate::error::GeomError;
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// 角度区间判定的端点容差（仅用于角度归一化，不用于几何退化判断）。
const ANGLE_EPS: f64 = 1e-12;

/// 圆弧（半径恒为有限正数；`sweep_angle` 非零且 `|sweep_angle| <= 2π`）。
///
/// 角度以弧度计，逆时针为正：`sweep_angle > 0` 为逆时针弧，`< 0` 为顺时针弧。
/// 反序列化时经 [`Arc::new`] 校验，非法参数会被拒绝。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ArcData")]
pub struct Arc {
    center: Point2,
    radius: f64,
    start_angle: f64,
    sweep_angle: f64,
}

#[derive(Deserialize)]
struct ArcData {
    center: Point2,
    radius: f64,
    start_angle: f64,
    sweep_angle: f64,
}

impl TryFrom<ArcData> for Arc {
    type Error = GeomError;

    fn try_from(data: ArcData) -> Result<Self, Self::Error> {
        Self::new(data.center, data.radius, data.start_angle, data.sweep_angle)
    }
}

impl Arc {
    /// 构造并校验：圆心有限，半径有限且 `> 0`，起始角有限，
    /// `sweep_angle` 有限、非零且 `|sweep_angle| <= 2π`。
    pub fn new(
        center: Point2,
        radius: f64,
        start_angle: f64,
        sweep_angle: f64,
    ) -> Result<Self, GeomError> {
        ensure_finite_point(center)?;
        if !radius.is_finite() || radius <= 0.0 {
            return Err(GeomError::InvalidRadius(radius));
        }
        if !start_angle.is_finite() {
            return Err(GeomError::NonFinite);
        }
        if !sweep_angle.is_finite() || sweep_angle == 0.0 || sweep_angle.abs() > TAU {
            return Err(GeomError::InvalidSweep(sweep_angle));
        }
        Ok(Self {
            center,
            radius,
            start_angle,
            sweep_angle,
        })
    }

    pub const fn center(&self) -> Point2 {
        self.center
    }

    pub const fn radius(&self) -> f64 {
        self.radius
    }

    pub const fn start_angle(&self) -> f64 {
        self.start_angle
    }

    pub const fn sweep_angle(&self) -> f64 {
        self.sweep_angle
    }

    /// 终止角 `start_angle + sweep_angle`（未归一化）。
    pub fn end_angle(&self) -> f64 {
        self.start_angle + self.sweep_angle
    }

    /// 是否为逆时针弧。
    pub fn is_ccw(&self) -> bool {
        self.sweep_angle > 0.0
    }

    /// 圆上方向角为 `angle` 的点。
    pub fn point_at_angle(&self, angle: f64) -> Point2 {
        Point2::new(
            self.center.x + self.radius * angle.cos(),
            self.center.y + self.radius * angle.sin(),
        )
    }

    /// 参数 `t ∈ [0, 1]`：`0` 为起点，`1` 为终点。
    pub fn point_at(&self, t: f64) -> Point2 {
        self.point_at_angle(self.start_angle + self.sweep_angle * t)
    }

    pub fn start_point(&self) -> Point2 {
        self.point_at(0.0)
    }

    pub fn end_point(&self) -> Point2 {
        self.point_at(1.0)
    }

    /// 弧长 `radius * |sweep_angle|`。
    pub fn length(&self) -> f64 {
        self.radius * self.sweep_angle.abs()
    }

    /// 方向角 `angle` 是否落在弧的角度区间内（端点包含）。
    pub fn contains_angle(&self, angle: f64) -> bool {
        let raw = (angle - self.start_angle).rem_euclid(TAU);
        let delta = if TAU - raw <= ANGLE_EPS { 0.0 } else { raw };
        if self.sweep_angle > 0.0 {
            delta <= self.sweep_angle + ANGLE_EPS
        } else {
            delta <= ANGLE_EPS || delta >= TAU + self.sweep_angle - ANGLE_EPS
        }
    }

    /// 弧的紧包围盒：端点 + 落在弧内的四个坐标轴方向极值点。
    pub fn bounding_box(&self) -> Aabb {
        let mut points = vec![self.start_point(), self.end_point()];
        for angle in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
            if self.contains_angle(angle) {
                points.push(self.point_at_angle(angle));
            }
        }
        Aabb::from_points(points).expect("points is never empty")
    }

    /// 经相似变换得到新弧；镜像会翻转绕向（`sweep_angle` 取反）。
    /// 非相似变换（如非均匀缩放）或退化变换返回 `None`。
    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let center = transform.transform_point(self.center);
        let radius = self.radius * sim.scale;
        let dir = Vector2::new(self.start_angle.cos(), self.start_angle.sin());
        let transformed_dir = transform.transform_vector(dir);
        let start_angle = transformed_dir.y.atan2(transformed_dir.x);
        let sweep_angle = if sim.reflected {
            -self.sweep_angle
        } else {
            self.sweep_angle
        };
        Self::new(center, radius, start_angle, sweep_angle).ok()
    }
}
