use super::annotation::{Dimension, Text};
use super::block::{BlockRef, validate_block_transform};
use super::layer::{Color, LayerId, LineType};
use super::shapes::{Hatch, Image, Leader, Spline, Table};
use crate::error::DocumentError;
use crate::geom::{
    Aabb, Arc, Circle, Ellipse, Point2, Polyline, Segment, Transform2, distance, intersect_arc_arc,
    intersect_circle_arc, intersect_circle_circle, intersect_segment_arc, intersect_segment_circle,
    intersect_segments,
};
use serde::{Deserialize, Serialize};
use slotmap::new_key_type;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use uuid::Uuid;

new_key_type! {
    /// 实体运行时句柄（slotmap 泛型键），在 undo/redo 中保持稳定。
    pub struct EntityId;
}

/// 实体几何类型（坐标全程 f64）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Geometry {
    Line(Segment),
    Circle(Circle),
    Arc(Arc),
    Polyline(Polyline),
    Text(Text),
    Dimension(Dimension),
    Block(BlockRef),
    /// 点实体（世界坐标）。
    Point(Point2),
    Ellipse(Ellipse),
    Leader(Leader),
    Spline(Spline),
    Table(Table),
    Hatch(Hatch),
    Image(Image),
}

fn ensure_finite(p: Point2) -> Result<(), DocumentError> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(())
    } else {
        Err(DocumentError::NonFiniteGeometry)
    }
}

impl Geometry {
    /// 包围盒；空多段线返回 `None`（实体模型不允许空多段线，见 [`Geometry::validate`]）。
    pub fn bounding_box(&self) -> Option<Aabb> {
        match self {
            Geometry::Line(segment) => Some(segment.bounding_box()),
            Geometry::Circle(circle) => Some(circle.bounding_box()),
            Geometry::Arc(arc) => Some(arc.bounding_box()),
            Geometry::Polyline(polyline) => polyline.bounding_box(),
            Geometry::Text(text) => Some(text.bounding_box()),
            Geometry::Dimension(dimension) => dimension.bounding_box(),
            Geometry::Block(_) => None,
            Geometry::Point(p) => Aabb::new(*p, *p).ok(),
            Geometry::Ellipse(ellipse) => Some(ellipse.bounding_box()),
            Geometry::Leader(leader) => Some(leader.bounding_box()),
            Geometry::Spline(spline) => spline.bounding_box(),
            Geometry::Table(table) => Some(table.bounding_box()),
            Geometry::Hatch(hatch) => hatch.bounding_box(),
            Geometry::Image(image) => Some(image.bounding_box()),
        }
    }

    /// 经相似变换得到新几何；圆 / 圆弧遇到非相似变换返回 `None`。
    pub fn try_transformed(&self, transform: &Transform2) -> Option<Geometry> {
        match self {
            Geometry::Line(segment) => Some(Geometry::Line(segment.transformed(transform))),
            Geometry::Circle(circle) => circle.transformed(transform).map(Geometry::Circle),
            Geometry::Arc(arc) => arc.transformed(transform).map(Geometry::Arc),
            Geometry::Polyline(polyline) => {
                Some(Geometry::Polyline(polyline.transformed(transform)))
            }
            Geometry::Text(text) => text.transformed(transform).map(Geometry::Text),
            Geometry::Dimension(dimension) => {
                dimension.transformed(transform).map(Geometry::Dimension)
            }
            Geometry::Block(block_ref) => {
                let combined = block_ref.transform.then(transform);
                if combined.is_similarity() {
                    Some(Geometry::Block(BlockRef {
                        block: block_ref.block,
                        transform: combined,
                        attributes: block_ref.attributes.clone(),
                    }))
                } else {
                    None
                }
            }
            Geometry::Point(point) => Some(Geometry::Point(transform.transform_point(*point))),
            Geometry::Ellipse(ellipse) => ellipse.transformed(transform).map(Geometry::Ellipse),
            Geometry::Leader(leader) => leader.transformed(transform).map(Geometry::Leader),
            Geometry::Spline(spline) => spline.transformed(transform).map(Geometry::Spline),
            Geometry::Table(table) => table.transformed(transform).map(Geometry::Table),
            Geometry::Hatch(hatch) => hatch.transformed(transform).map(Geometry::Hatch),
            Geometry::Image(image) => image.transformed(transform).map(Geometry::Image),
        }
    }

    /// 校验实体几何：坐标必须有限，多段线至少 2 个点。
    pub fn validate(&self) -> Result<(), DocumentError> {
        match self {
            Geometry::Line(segment) => {
                ensure_finite(segment.start)?;
                ensure_finite(segment.end)
            }
            Geometry::Circle(circle) => ensure_finite(circle.center()),
            Geometry::Arc(arc) => ensure_finite(arc.center()),
            Geometry::Polyline(polyline) => {
                if polyline.points.len() < 2 {
                    return Err(DocumentError::PolylineTooShort);
                }
                for &p in &polyline.points {
                    ensure_finite(p)?;
                }
                Ok(())
            }
            Geometry::Text(text) => text.validate(),
            Geometry::Dimension(dimension) => dimension.validate(),
            Geometry::Block(block_ref) => validate_block_transform(&block_ref.transform),
            Geometry::Point(point) => ensure_finite(*point),
            Geometry::Ellipse(ellipse) => ensure_finite(ellipse.center()),
            Geometry::Leader(leader) => leader.validate(),
            Geometry::Spline(spline) => spline.validate(),
            Geometry::Table(table) => table.validate(),
            Geometry::Hatch(hatch) => hatch.validate(),
            Geometry::Image(image) => image.validate(),
        }
    }

    /// 点 `p` 到几何边界的最短距离（拾取用）。
    pub fn distance_to_point(&self, p: Point2) -> f64 {
        match self {
            Geometry::Line(segment) => segment.distance_to_point(p),
            Geometry::Circle(circle) => (distance(p, circle.center()) - circle.radius()).abs(),
            Geometry::Arc(arc) => {
                let center = arc.center();
                let d = distance(p, center);
                let angle = (p.y - center.y).atan2(p.x - center.x);
                if d > 0.0 && arc.contains_angle(angle) {
                    (d - arc.radius()).abs()
                } else {
                    distance(p, arc.start_point()).min(distance(p, arc.end_point()))
                }
            }
            Geometry::Polyline(polyline) => polyline
                .segments()
                .iter()
                .map(|segment| segment.distance_to_point(p))
                .fold(f64::INFINITY, f64::min),
            Geometry::Text(text) => text.distance_to_point(p),
            Geometry::Dimension(dimension) => dimension.distance_to_point(p),
            // 块参照需要解析块定义后才能求距离，由 Document::distance_to_geometry 展开处理。
            Geometry::Block(_) => f64::INFINITY,
            Geometry::Point(point) => distance(p, *point),
            Geometry::Ellipse(ellipse) => ellipse.distance_to_point(p),
            Geometry::Leader(leader) => leader.distance_to_point(p),
            Geometry::Spline(spline) => spline.distance_to_point(p),
            Geometry::Table(table) => table.distance_to_point(p),
            Geometry::Hatch(hatch) => hatch.distance_to_point(p),
            Geometry::Image(image) => image.distance_to_point(p),
        }
    }

    /// 与另一几何求交（交点去重）。多段线拆成线段逐段求交。
    pub fn intersect_with(&self, other: &Geometry) -> Vec<Point2> {
        let a = primitive_parts(self);
        let b = primitive_parts(other);
        let mut out: Vec<Point2> = Vec::new();
        for pa in &a {
            for pb in &b {
                let points = match (pa, pb) {
                    (Primitive::Seg(s1), Primitive::Seg(s2)) => intersect_segments(s1, s2),
                    (Primitive::Seg(s), Primitive::Circle(c))
                    | (Primitive::Circle(c), Primitive::Seg(s)) => intersect_segment_circle(s, c),
                    (Primitive::Seg(s), Primitive::Arc(arc))
                    | (Primitive::Arc(arc), Primitive::Seg(s)) => intersect_segment_arc(s, arc),
                    (Primitive::Circle(c1), Primitive::Circle(c2)) => {
                        intersect_circle_circle(c1, c2)
                    }
                    (Primitive::Circle(c), Primitive::Arc(arc))
                    | (Primitive::Arc(arc), Primitive::Circle(c)) => intersect_circle_arc(c, arc),
                    (Primitive::Arc(a1), Primitive::Arc(a2)) => intersect_arc_arc(a1, a2),
                };
                for p in points {
                    if p.x.is_finite() && p.y.is_finite() {
                        let eps = 1e-9 * (1.0 + p.x.abs().max(p.y.abs()));
                        if out.iter().all(|&q| distance(q, p) > eps) {
                            out.push(p);
                        }
                    }
                }
            }
        }
        out
    }

    /// 夹点位置列表（下标即 [`Geometry::move_grip`] 的 `grip` 参数）：
    /// - Line：`[起点, 终点]`
    /// - Circle：`[圆心, 0°, 90°, 180°, 270° 象限点]`
    /// - Arc：`[圆心, 起点, 终点]`
    /// - Polyline：每个顶点
    pub fn grips(&self) -> Vec<Point2> {
        match self {
            Geometry::Line(segment) => vec![segment.start, segment.end],
            Geometry::Circle(circle) => vec![
                circle.center(),
                circle.point_at_angle(0.0),
                circle.point_at_angle(FRAC_PI_2),
                circle.point_at_angle(PI),
                circle.point_at_angle(3.0 * FRAC_PI_2),
            ],
            Geometry::Arc(arc) => vec![arc.center(), arc.start_point(), arc.end_point()],
            Geometry::Polyline(polyline) => polyline.points.clone(),
            Geometry::Text(text) => vec![text.position],
            Geometry::Dimension(dimension) => dimension.grips(),
            Geometry::Block(block_ref) => vec![block_ref.insertion_point()],
            Geometry::Point(point) => vec![*point],
            Geometry::Ellipse(ellipse) => vec![
                ellipse.center(),
                ellipse.point_at(0.0),
                ellipse.point_at(0.25),
                ellipse.point_at(0.5),
                ellipse.point_at(0.75),
            ],
            Geometry::Leader(leader) => leader.grips(),
            Geometry::Spline(spline) => spline.points.clone(),
            Geometry::Table(table) => table.grips(),
            Geometry::Hatch(hatch) => hatch.grips(),
            Geometry::Image(image) => image.grips(),
        }
    }

    /// 把第 `grip` 个夹点拖到 `target`，返回编辑后的几何；无效操作返回 `None`。
    ///
    /// - Line：拖动端点。
    /// - Circle：圆心移动圆；象限点改变半径（半径必须 > 0）。
    /// - Arc：圆心移动弧；起点 / 终点改变对应角度（保持绕向与另一端不动）。
    /// - Polyline：移动对应顶点。
    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Geometry> {
        if !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        match self {
            Geometry::Line(segment) => match grip {
                0 => Some(Geometry::Line(Segment::new(target, segment.end))),
                1 => Some(Geometry::Line(Segment::new(segment.start, target))),
                _ => None,
            },
            Geometry::Circle(circle) => match grip {
                0 => Circle::new(target, circle.radius())
                    .ok()
                    .map(Geometry::Circle),
                1..=4 => {
                    let radius = distance(target, circle.center());
                    Circle::new(circle.center(), radius)
                        .ok()
                        .map(Geometry::Circle)
                }
                _ => None,
            },
            Geometry::Arc(arc) => match grip {
                0 => Arc::new(target, arc.radius(), arc.start_angle(), arc.sweep_angle())
                    .ok()
                    .map(Geometry::Arc),
                1 => {
                    let center = arc.center();
                    let new_start = (target.y - center.y).atan2(target.x - center.x);
                    let end = arc.end_angle();
                    let sweep = if arc.is_ccw() {
                        (end - new_start).rem_euclid(TAU)
                    } else {
                        -((new_start - end).rem_euclid(TAU))
                    };
                    if sweep == 0.0 {
                        None
                    } else {
                        Arc::new(center, arc.radius(), new_start, sweep)
                            .ok()
                            .map(Geometry::Arc)
                    }
                }
                2 => {
                    let center = arc.center();
                    let new_end = (target.y - center.y).atan2(target.x - center.x);
                    let start = arc.start_angle();
                    let sweep = if arc.is_ccw() {
                        (new_end - start).rem_euclid(TAU)
                    } else {
                        -((start - new_end).rem_euclid(TAU))
                    };
                    if sweep == 0.0 {
                        None
                    } else {
                        Arc::new(center, arc.radius(), start, sweep)
                            .ok()
                            .map(Geometry::Arc)
                    }
                }
                _ => None,
            },
            Geometry::Polyline(polyline) => {
                if grip >= polyline.points.len() {
                    return None;
                }
                let mut points = polyline.points.clone();
                points[grip] = target;
                Some(Geometry::Polyline(Polyline::new(points, polyline.closed)))
            }
            Geometry::Text(text) => (grip == 0)
                .then(|| Geometry::Text(Text::new(target, text.height, text.content.clone()))),
            Geometry::Dimension(dimension) => {
                dimension.move_grip(grip, target).map(Geometry::Dimension)
            }
            Geometry::Block(block_ref) => {
                if grip != 0 {
                    return None;
                }
                let delta = target - block_ref.insertion_point();
                let transform = block_ref.transform.then(&Transform2::translation(delta));
                if transform.is_similarity() {
                    Some(Geometry::Block(BlockRef {
                        block: block_ref.block,
                        transform,
                        attributes: block_ref.attributes.clone(),
                    }))
                } else {
                    None
                }
            }
            Geometry::Point(_) => (grip == 0).then_some(Geometry::Point(target)),
            Geometry::Ellipse(ellipse) => {
                if !(target.x.is_finite() && target.y.is_finite()) {
                    return None;
                }
                match grip {
                    0 => Ellipse::new(target, ellipse.rx(), ellipse.ry(), ellipse.rotation())
                        .ok()
                        .map(Geometry::Ellipse),
                    1 | 3 => {
                        let d = target - ellipse.center();
                        let rx = d.norm();
                        if rx <= 0.0 {
                            return None;
                        }
                        Ellipse::new(ellipse.center(), rx, ellipse.ry(), d.y.atan2(d.x))
                            .ok()
                            .map(Geometry::Ellipse)
                    }
                    2 | 4 => {
                        let d = target - ellipse.center();
                        let ry = d.norm();
                        if ry <= 0.0 {
                            return None;
                        }
                        Ellipse::new(
                            ellipse.center(),
                            ellipse.rx(),
                            ry,
                            d.y.atan2(d.x) - FRAC_PI_2,
                        )
                        .ok()
                        .map(Geometry::Ellipse)
                    }
                    _ => None,
                }
            }
            Geometry::Leader(leader) => leader.move_grip(grip, target).map(Geometry::Leader),
            Geometry::Spline(spline) => {
                if grip >= spline.points.len() {
                    return None;
                }
                let mut spline = spline.clone();
                spline.points[grip] = target;
                Some(Geometry::Spline(spline))
            }
            Geometry::Table(table) => table.move_grip(grip, target).map(Geometry::Table),
            Geometry::Hatch(hatch) => hatch.move_grip(grip, target).map(Geometry::Hatch),
            Geometry::Image(image) => image.move_grip(grip, target).map(Geometry::Image),
        }
    }
}

/// 几何拆分出的基本图元（用于两两求交）。
#[derive(Clone, Copy)]
enum Primitive<'a> {
    Seg(Segment),
    Circle(&'a Circle),
    Arc(&'a Arc),
}

fn primitive_parts(geometry: &Geometry) -> Vec<Primitive<'_>> {
    match geometry {
        Geometry::Line(segment) => vec![Primitive::Seg(*segment)],
        Geometry::Circle(circle) => vec![Primitive::Circle(circle)],
        Geometry::Arc(arc) => vec![Primitive::Arc(arc)],
        Geometry::Polyline(polyline) => polyline
            .segments()
            .into_iter()
            .map(Primitive::Seg)
            .collect(),
        Geometry::Ellipse(ellipse) => ellipse
            .segments(96)
            .into_iter()
            .map(Primitive::Seg)
            .collect(),
        Geometry::Spline(spline) => spline
            .segments(12)
            .into_iter()
            .map(Primitive::Seg)
            .collect(),
        Geometry::Leader(leader) => leader
            .segments()
            .into_iter()
            .map(|(a, b)| Primitive::Seg(Segment::new(a, b)))
            .collect(),
        Geometry::Table(table) => table.segments().into_iter().map(Primitive::Seg).collect(),
        Geometry::Hatch(hatch) => hatch
            .boundary_segments()
            .into_iter()
            .map(Primitive::Seg)
            .collect(),
        Geometry::Image(image) => image
            .outline_segments()
            .into_iter()
            .map(Primitive::Seg)
            .collect(),
        Geometry::Text(_) | Geometry::Dimension(_) | Geometry::Block(_) | Geometry::Point(_) => {
            Vec::new()
        }
    }
}

/// 实体样式覆盖：每一项 `None` 表示“随层”（使用所在图层的对应属性）。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct EntityStyle {
    #[serde(default)]
    pub color: Option<Color>,
    #[serde(default)]
    pub linetype: Option<LineType>,
    #[serde(default)]
    pub lineweight: Option<f32>,
    /// 透明度覆盖：0 = 不透明，1 = 完全透明；`None` 表示随层。
    #[serde(default)]
    pub transparency: Option<f32>,
}

impl EntityStyle {
    /// 全部随层（默认样式）。
    pub const BY_LAYER: Self = Self {
        color: None,
        linetype: None,
        lineweight: None,
        transparency: None,
    };

    /// 是否所有属性都随层。
    pub fn is_by_layer(&self) -> bool {
        self.color.is_none()
            && self.linetype.is_none()
            && self.lineweight.is_none()
            && self.transparency.is_none()
    }
}

/// 文档实体：持久化 ID + 所属图层 + 样式覆盖 + 几何。
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub(crate) persistent_id: Uuid,
    pub(crate) layer: LayerId,
    pub(crate) style: EntityStyle,
    pub(crate) geometry: Geometry,
}

impl Entity {
    pub(crate) fn new(layer: LayerId, geometry: Geometry) -> Self {
        Self {
            persistent_id: Uuid::now_v7(),
            layer,
            style: EntityStyle::BY_LAYER,
            geometry,
        }
    }

    /// 实体的样式覆盖（逐项 `None` 表示随层）。
    pub fn style(&self) -> EntityStyle {
        self.style
    }

    /// 持久化 ID（UUID v7）；与运行时句柄 `EntityId` 相互独立。
    pub fn persistent_id(&self) -> Uuid {
        self.persistent_id
    }

    /// 所属图层的运行时句柄。
    pub fn layer(&self) -> LayerId {
        self.layer
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// 包围盒（合法实体的几何非空，正常总是 `Some`）。
    pub fn bounding_box(&self) -> Option<Aabb> {
        self.geometry.bounding_box()
    }
}
