//! 对象捕捉：端点、中点、圆心、交点、象限点（基础集合）。
//!
//! 先用派生空间索引按捕捉半径粗筛可见图层上的实体，再计算精确捕捉点；
//! 取离光标最近的候选，距离相同按 [`SnapType`] 优先级裁决。

use crate::doc::{Document, EntityId, Geometry};
use crate::geom::{Aabb, Point2, distance, pt};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, PI};

/// 捕捉类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapType {
    Endpoint,
    Midpoint,
    Center,
    Intersection,
    /// 圆 / 圆弧 / 椭圆的四个象限点（0°、90°、180°、270°）。
    Quadrant,
}

impl SnapType {
    /// 同等距离下的优先级（数值越小越优先）。
    pub fn priority(self) -> u8 {
        match self {
            SnapType::Endpoint => 0,
            SnapType::Intersection => 1,
            SnapType::Midpoint => 2,
            SnapType::Quadrant => 3,
            SnapType::Center => 4,
        }
    }
}

/// 启用的捕捉类型开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapOptions {
    pub endpoint: bool,
    pub midpoint: bool,
    pub center: bool,
    pub intersection: bool,
    pub quadrant: bool,
}

impl SnapOptions {
    pub const ALL: Self = Self {
        endpoint: true,
        midpoint: true,
        center: true,
        intersection: true,
        quadrant: true,
    };
    pub const NONE: Self = Self {
        endpoint: false,
        midpoint: false,
        center: false,
        intersection: false,
        quadrant: false,
    };

    /// 指定捕捉类型是否启用（便于新增捕捉类型时统一判断）。
    pub fn enabled(&self, kind: SnapType) -> bool {
        match kind {
            SnapType::Endpoint => self.endpoint,
            SnapType::Midpoint => self.midpoint,
            SnapType::Center => self.center,
            SnapType::Intersection => self.intersection,
            SnapType::Quadrant => self.quadrant,
        }
    }
}

/// 捕捉结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapResult {
    pub point: Point2,
    pub kind: SnapType,
    /// 捕捉点所属实体（用于创建关联标注；交点捕捉可能为空）。
    pub entity: Option<EntityId>,
}

/// 参与交点计算的最大候选实体数（避免光标附近实体过多时组合爆炸）。
const MAX_INTERSECTION_CANDIDATES: usize = 32;

/// 在 `cursor` 的 `tolerance` 世界半径内寻找最近的对象捕捉点。
pub fn snap(
    doc: &Document,
    cursor: Point2,
    tolerance: f64,
    options: SnapOptions,
) -> Option<SnapResult> {
    if !(tolerance.is_finite() && tolerance > 0.0)
        || !(cursor.x.is_finite() && cursor.y.is_finite())
        || options == SnapOptions::NONE
    {
        return None;
    }
    let search = Aabb::new(
        pt(cursor.x - tolerance, cursor.y - tolerance),
        pt(cursor.x + tolerance, cursor.y + tolerance),
    )
    .ok()?;

    let mut candidates: Vec<(EntityId, Geometry)> = doc
        .spatial_index()
        .query_rect(&search)
        .into_iter()
        .filter_map(|id| {
            let entity = doc.entity(id)?;
            let layer = doc.layer(entity.layer())?;
            layer.is_visible().then(|| {
                doc.flatten_geometry(entity.geometry())
                    .into_iter()
                    .map(move |geometry| (id, geometry))
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    if candidates.is_empty() {
        return None;
    }
    if candidates.len() > MAX_INTERSECTION_CANDIDATES {
        candidates.sort_by(|(id_a, geom_a), (id_b, geom_b)| {
            geom_a
                .distance_to_point(cursor)
                .total_cmp(&geom_b.distance_to_point(cursor))
                .then(id_a.cmp(id_b))
        });
        candidates.truncate(MAX_INTERSECTION_CANDIDATES);
    }

    let mut best: Option<(f64, SnapType, Point2, Option<EntityId>)> = None;
    let tie_eps = 1e-9 * (1.0 + tolerance);
    let current_entity: std::cell::Cell<Option<EntityId>> = std::cell::Cell::new(None);
    let mut consider = |point: Point2, kind: SnapType| {
        if !(point.x.is_finite() && point.y.is_finite()) {
            return;
        }
        let d = distance(point, cursor);
        if d > tolerance {
            return;
        }
        let replace = match best {
            None => true,
            Some((best_d, best_kind, _, _)) => {
                if d + tie_eps < best_d {
                    true
                } else if (d - best_d).abs() <= tie_eps {
                    kind.priority() < best_kind.priority()
                } else {
                    false
                }
            }
        };
        if replace {
            best = Some((d, kind, point, current_entity.get()));
        }
    };

    for (entity_id, geometry) in &candidates {
        current_entity.set(Some(*entity_id));
        match geometry {
            Geometry::Line(segment) => {
                if options.endpoint {
                    consider(segment.start, SnapType::Endpoint);
                    consider(segment.end, SnapType::Endpoint);
                }
                if options.midpoint {
                    consider(segment.midpoint(), SnapType::Midpoint);
                }
            }
            Geometry::Circle(circle) => {
                if options.center {
                    consider(circle.center(), SnapType::Center);
                }
                if options.quadrant {
                    for angle in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                        consider(circle.point_at_angle(angle), SnapType::Quadrant);
                    }
                }
            }
            Geometry::Arc(arc) => {
                if options.center {
                    consider(arc.center(), SnapType::Center);
                }
                if options.endpoint {
                    consider(arc.start_point(), SnapType::Endpoint);
                    consider(arc.end_point(), SnapType::Endpoint);
                }
                if options.midpoint {
                    consider(arc.point_at(0.5), SnapType::Midpoint);
                }
                if options.quadrant {
                    for angle in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                        if arc.contains_angle(angle) {
                            consider(arc.point_at_angle(angle), SnapType::Quadrant);
                        }
                    }
                }
            }
            Geometry::Polyline(polyline) => {
                if options.endpoint {
                    for &vertex in &polyline.points {
                        consider(vertex, SnapType::Endpoint);
                    }
                }
                if options.midpoint {
                    for segment in polyline.segments() {
                        consider(segment.midpoint(), SnapType::Midpoint);
                    }
                }
            }
            Geometry::Point(point) => {
                if options.endpoint {
                    consider(*point, SnapType::Endpoint);
                }
            }
            Geometry::Ellipse(ellipse) => {
                if options.center {
                    consider(ellipse.center(), SnapType::Center);
                }
                if options.quadrant {
                    for t in [0.0, 0.25, 0.5, 0.75] {
                        consider(ellipse.point_at(t), SnapType::Quadrant);
                    }
                }
            }
            Geometry::Spline(spline) => {
                if options.endpoint {
                    if let Some(&first) = spline.points.first() {
                        consider(first, SnapType::Endpoint);
                    }
                    if let Some(&last) = spline.points.last() {
                        consider(last, SnapType::Endpoint);
                    }
                }
            }
            Geometry::Leader(leader) => {
                if options.endpoint {
                    for &point in &leader.points {
                        consider(point, SnapType::Endpoint);
                    }
                }
                if options.midpoint {
                    for pair in leader.points.windows(2) {
                        let (a, b) = (&pair[0], &pair[1]);
                        consider(pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5), SnapType::Midpoint);
                    }
                }
            }
            Geometry::Table(table) => {
                if options.endpoint {
                    for grip in table.grips() {
                        consider(grip, SnapType::Endpoint);
                    }
                }
                if options.center {
                    let center = table
                        .local_to_world(pt(table.total_width() * 0.5, table.total_height() * 0.5));
                    consider(center, SnapType::Center);
                }
            }
            Geometry::Hatch(hatch) => {
                if options.endpoint {
                    for &vertex in &hatch.boundary {
                        consider(vertex, SnapType::Endpoint);
                    }
                }
                if options.midpoint {
                    for segment in hatch.boundary_segments() {
                        consider(segment.midpoint(), SnapType::Midpoint);
                    }
                }
            }
            Geometry::Image(image) => {
                if options.endpoint {
                    for corner in image.corners() {
                        consider(corner, SnapType::Endpoint);
                    }
                }
                if options.center {
                    let bbox = image.bounding_box();
                    consider(bbox.center(), SnapType::Center);
                }
            }
            Geometry::Text(_) | Geometry::Dimension(_) | Geometry::Block(_) => {}
        }
    }

    if options.intersection {
        current_entity.set(None);
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let (_, a) = &candidates[i];
                let (_, b) = &candidates[j];
                for point in a.intersect_with(b) {
                    consider(point, SnapType::Intersection);
                }
            }
        }
    }

    best.map(|(_, kind, point, entity)| SnapResult {
        point,
        kind,
        entity,
    })
}
