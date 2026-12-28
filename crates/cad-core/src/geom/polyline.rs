use super::{Aabb, Point2, Segment, Transform2};
use serde::{Deserialize, Serialize};

/// 多段线（坐标须为有限值）。
///
/// `closed == true` 且点数 `> 2` 时，隐式追加最后一点到第一点的闭合段。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Polyline {
    pub points: Vec<Point2>,
    pub closed: bool,
}

impl Polyline {
    pub fn new(points: Vec<Point2>, closed: bool) -> Self {
        Self { points, closed }
    }

    /// 拆分为线段：非闭合为 `n - 1` 段；闭合且 `n > 2` 时为 `n` 段。
    pub fn segments(&self) -> Vec<Segment> {
        let mut segs: Vec<Segment> = self
            .points
            .windows(2)
            .map(|w| Segment::new(w[0], w[1]))
            .collect();
        if self.closed && self.points.len() > 2 {
            if let (Some(first), Some(last)) = (self.points.first(), self.points.last()) {
                segs.push(Segment::new(*last, *first));
            }
        }
        segs
    }

    /// 折线总长度。
    pub fn length(&self) -> f64 {
        self.segments().iter().map(Segment::length).sum()
    }

    /// 包围盒；无顶点时返回 `None`。
    pub fn bounding_box(&self) -> Option<Aabb> {
        Aabb::from_points(self.points.iter().copied())
    }

    pub fn transformed(&self, transform: &Transform2) -> Self {
        Self {
            points: self
                .points
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
            closed: self.closed,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }
}
