use super::{Point2, ensure_finite_point};
use crate::error::GeomError;

/// 轴对齐包围盒（min ≤ max，闭区间）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Point2,
    pub max: Point2,
}

impl Aabb {
    /// 构造并校验：坐标有限且 `min <= max`。
    pub fn new(min: Point2, max: Point2) -> Result<Self, GeomError> {
        ensure_finite_point(min)?;
        ensure_finite_point(max)?;
        if min.x > max.x {
            return Err(GeomError::InvalidAabb("x"));
        }
        if min.y > max.y {
            return Err(GeomError::InvalidAabb("y"));
        }
        Ok(Self { min, max })
    }

    /// 由点集构造；空点集返回 `None`。
    pub fn from_points<I>(points: I) -> Option<Self>
    where
        I: IntoIterator<Item = Point2>,
    {
        let mut iter = points.into_iter();
        let first = iter.next()?;
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (first.x, first.y, first.x, first.y);
        for p in iter {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        Some(Self {
            min: Point2::new(min_x, min_y),
            max: Point2::new(max_x, max_y),
        })
    }

    /// crate 内部使用：已知 `min <= max` 且有限，跳过校验。
    pub(crate) fn from_extents(min: Point2, max: Point2) -> Self {
        Self { min, max }
    }

    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }

    pub fn center(&self) -> Point2 {
        Point2::new(
            (self.min.x + self.max.x) * 0.5,
            (self.min.y + self.max.y) * 0.5,
        )
    }

    /// 同时包含两个盒子的最小包围盒。
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: Point2::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Point2::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    /// 点是否在盒内或边界上（闭区间）。
    pub fn contains_point(&self, p: Point2) -> bool {
        self.min.x <= p.x && p.x <= self.max.x && self.min.y <= p.y && p.y <= self.max.y
    }

    /// 两个盒子是否有交集（边界接触算相交）。
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && other.min.x <= self.max.x
            && self.min.y <= other.max.y
            && other.min.y <= self.max.y
    }

    /// 向外扩张 `margin`（负值或非有限值按 0 处理）。
    pub fn expanded(&self, margin: f64) -> Self {
        let m = if margin.is_finite() && margin > 0.0 {
            margin
        } else {
            0.0
        };
        Self {
            min: Point2::new(self.min.x - m, self.min.y - m),
            max: Point2::new(self.max.x + m, self.max.y + m),
        }
    }
}
