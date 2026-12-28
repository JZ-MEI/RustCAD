//! 拾取与框选：基于派生空间索引粗筛 + 精确几何距离判定。
//!
//! 隐藏图层与锁定图层上的实体不参与拾取（不可见 / 不可编辑）。

use crate::doc::{Document, Entity, EntityId, Geometry};
use crate::geom::{Aabb, Point2, Segment, distance, intersect_segment_arc, intersect_segments, pt};

/// 框选模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RectSelectMode {
    /// 窗选：实体完全落在矩形内才选中。
    Window,
    /// 交叉选：实体与矩形（含边界）有任何接触即选中。
    Crossing,
}

fn entity_selectable(doc: &Document, entity: &Entity) -> bool {
    doc.layer(entity.layer())
        .is_some_and(|layer| layer.is_visible() && !layer.is_locked())
}

/// 点选：返回距离 `point` 不超过 `tolerance` 的最近实体（等距时取较小 `EntityId`）。
pub fn pick_topmost(doc: &Document, point: Point2, tolerance: f64) -> Option<EntityId> {
    if !(tolerance.is_finite() && tolerance >= 0.0) || !(point.x.is_finite() && point.y.is_finite())
    {
        return None;
    }
    let search = Aabb::new(
        pt(point.x - tolerance, point.y - tolerance),
        pt(point.x + tolerance, point.y + tolerance),
    )
    .ok()?;
    let mut best: Option<(f64, EntityId)> = None;
    for id in doc.spatial_index().query_rect(&search) {
        let Some(entity) = doc.entity(id) else {
            continue;
        };
        if !entity_selectable(doc, entity) {
            continue;
        }
        let d = doc.distance_to_geometry(entity.geometry(), point);
        if d > tolerance {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_d, best_id)) => d < best_d || (d == best_d && id < best_id),
        };
        if better {
            best = Some((d, id));
        }
    }
    best.map(|(_, id)| id)
}

/// 框选：返回满足 `mode` 条件的实体（按 `EntityId` 排序）。
pub fn pick_in_rect(doc: &Document, rect: &Aabb, mode: RectSelectMode) -> Vec<EntityId> {
    let mut ids: Vec<EntityId> = doc
        .spatial_index()
        .query_rect(rect)
        .into_iter()
        .filter(|&id| {
            let Some(entity) = doc.entity(id) else {
                return false;
            };
            if !entity_selectable(doc, entity) {
                return false;
            }
            let Some(bbox) = doc.geometry_bounds(entity.geometry()) else {
                return false;
            };
            match mode {
                RectSelectMode::Window => {
                    doc.flatten_geometry(entity.geometry()).iter().all(|part| {
                        part.bounding_box().is_some_and(|b| {
                            rect.contains_point(b.min) && rect.contains_point(b.max)
                        })
                    })
                }
                RectSelectMode::Crossing => {
                    bbox.intersects(rect)
                        && doc
                            .flatten_geometry(entity.geometry())
                            .iter()
                            .any(|part| geometry_intersects_rect(part, rect))
                }
            }
        })
        .collect();
    ids.sort_unstable();
    ids
}

fn rect_edges(rect: &Aabb) -> [Segment; 4] {
    let bl = pt(rect.min.x, rect.min.y);
    let br = pt(rect.max.x, rect.min.y);
    let tr = pt(rect.max.x, rect.max.y);
    let tl = pt(rect.min.x, rect.max.y);
    [
        Segment::new(bl, br),
        Segment::new(br, tr),
        Segment::new(tr, tl),
        Segment::new(tl, bl),
    ]
}

/// 几何是否与矩形区域有公共点（含边界；用于交叉选）。
pub(crate) fn geometry_intersects_rect(geometry: &Geometry, rect: &Aabb) -> bool {
    let Some(bbox) = geometry.bounding_box() else {
        return false;
    };
    if !bbox.intersects(rect) {
        return false;
    }
    if rect.contains_point(bbox.min) && rect.contains_point(bbox.max) {
        return true;
    }
    let edges = rect_edges(rect);
    match geometry {
        Geometry::Line(segment) => segment_intersects_rect(segment, rect, &edges),
        Geometry::Circle(circle) => {
            // 圆周与矩形区域相交 ⇔ 圆心到矩形的最近距离 ≤ r ≤ 圆心到矩形角点的最远距离
            let center = circle.center();
            let r = circle.radius();
            let nearest = distance_point_to_rect(center, rect);
            let farthest = [
                rect.min,
                pt(rect.max.x, rect.min.y),
                rect.max,
                pt(rect.min.x, rect.max.y),
            ]
            .into_iter()
            .map(|corner| distance(center, corner))
            .fold(0.0_f64, f64::max);
            let eps = 1e-9 * (1.0 + r + farthest);
            nearest <= r + eps && r <= farthest + eps
        }
        Geometry::Arc(arc) => {
            if rect.contains_point(arc.start_point()) || rect.contains_point(arc.end_point()) {
                return true;
            }
            edges
                .iter()
                .any(|edge| !intersect_segment_arc(edge, arc).is_empty())
        }
        Geometry::Polyline(polyline) => polyline
            .segments()
            .iter()
            .any(|segment| segment_intersects_rect(segment, rect, &edges)),
        // 文字与标注按包围盒近似判定（包围盒已判相交）
        Geometry::Text(_) | Geometry::Dimension(_) => true,
        // 块参照由调用方先展开为基本几何
        Geometry::Block(_) => false,
        Geometry::Point(point) => rect.contains_point(*point),
        Geometry::Ellipse(ellipse) => ellipse
            .segments(96)
            .iter()
            .any(|segment| segment_intersects_rect(segment, rect, &edges)),
        Geometry::Spline(spline) => spline
            .segments(12)
            .iter()
            .any(|segment| segment_intersects_rect(segment, rect, &edges)),
        Geometry::Leader(_) => true,
        Geometry::Table(table) => table
            .segments()
            .iter()
            .any(|segment| segment_intersects_rect(segment, rect, &edges)),
        Geometry::Hatch(hatch) => {
            hatch
                .segments()
                .iter()
                .any(|segment| segment_intersects_rect(segment, rect, &edges))
                || hatch
                    .boundary_segments()
                    .iter()
                    .any(|segment| segment_intersects_rect(segment, rect, &edges))
        }
        Geometry::Image(image) => image
            .outline_segments()
            .iter()
            .any(|segment| segment_intersects_rect(segment, rect, &edges)),
    }
}

fn segment_intersects_rect(segment: &Segment, rect: &Aabb, edges: &[Segment; 4]) -> bool {
    rect.contains_point(segment.start)
        || rect.contains_point(segment.end)
        || edges
            .iter()
            .any(|edge| !intersect_segments(segment, edge).is_empty())
}

fn distance_point_to_rect(p: Point2, rect: &Aabb) -> f64 {
    let dx = if p.x < rect.min.x {
        rect.min.x - p.x
    } else if p.x > rect.max.x {
        p.x - rect.max.x
    } else {
        0.0
    };
    let dy = if p.y < rect.min.y {
        rect.min.y - p.y
    } else if p.y > rect.max.y {
        p.y - rect.max.y
    } else {
        0.0
    };
    dx.hypot(dy)
}
