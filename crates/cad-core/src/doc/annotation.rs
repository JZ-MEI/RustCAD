//! 文字与尺寸标注实体（标注线 / 箭头 / 标签的几何展开在此统一计算）。

use super::entity::Geometry;
use crate::error::DocumentError;
use crate::geom::{Aabb, Arc, Point2, Segment, Transform2, Vector2, distance, pt, vec2};
use crate::snap::SnapType;
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

/// 估算单行文字宽度（世界单位）：ASCII 字符约 0.62 × 字高，非 ASCII（中文字符）约 1.0 × 字高。
pub fn estimate_text_width(content: &str, height: f64) -> f64 {
    content
        .chars()
        .map(|c| if c.is_ascii() { 0.62 } else { 1.0 })
        .sum::<f64>()
        * height
}

/// 单行文字实体；`position` 为文字框中心点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub position: Point2,
    /// 字高（世界单位）。
    pub height: f64,
    pub content: String,
}

impl Text {
    pub fn new(position: Point2, height: f64, content: impl Into<String>) -> Self {
        Self {
            position,
            height,
            content: content.into(),
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if !(self.position.x.is_finite() && self.position.y.is_finite()) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.height.is_finite() && self.height > 0.0) {
            return Err(DocumentError::InvalidAnnotation(
                "text height must be positive and finite",
            ));
        }
        if self.content.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation("text content is empty"));
        }
        Ok(())
    }

    pub fn bounding_box(&self) -> Aabb {
        let half_w = estimate_text_width(&self.content, self.height) * 0.5;
        let half_h = self.height * 0.65;
        Aabb::from_extents(
            pt(self.position.x - half_w, self.position.y - half_h),
            pt(self.position.x + half_w, self.position.y + half_h),
        )
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        distance_point_to_aabb(p, &self.bounding_box())
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let text = Self {
            position: transform.transform_point(self.position),
            height: self.height * sim.scale,
            content: self.content.clone(),
        };
        text.validate().ok()?;
        Some(text)
    }
}

/// 标注样式（长度类参数为世界单位）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DimensionStyle {
    pub text_height: f64,
    pub arrow_size: f64,
    /// 尺寸界线起点与被标注点的间隙。
    pub extension_offset: f64,
    /// 尺寸界线超出尺寸线的长度。
    pub extension_overshoot: f64,
    pub decimal_places: u8,
}

impl Default for DimensionStyle {
    fn default() -> Self {
        Self {
            text_height: 10.0,
            arrow_size: 6.0,
            extension_offset: 3.0,
            extension_overshoot: 4.0,
            decimal_places: 2,
        }
    }
}

impl DimensionStyle {
    pub fn validate(&self) -> Result<(), DocumentError> {
        let finite = self.text_height.is_finite()
            && self.arrow_size.is_finite()
            && self.extension_offset.is_finite()
            && self.extension_overshoot.is_finite();
        if !finite {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if self.text_height <= 0.0
            || self.arrow_size < 0.0
            || self.extension_offset < 0.0
            || self.extension_overshoot < 0.0
        {
            return Err(DocumentError::InvalidAnnotation(
                "dimension style sizes must be non-negative (text height positive)",
            ));
        }
        if self.decimal_places > 6 {
            return Err(DocumentError::InvalidAnnotation(
                "dimension decimal places must be <= 6",
            ));
        }
        Ok(())
    }

    pub fn scaled(&self, factor: f64) -> Option<Self> {
        let style = Self {
            text_height: self.text_height * factor,
            arrow_size: self.arrow_size * factor,
            extension_offset: self.extension_offset * factor,
            extension_overshoot: self.extension_overshoot * factor,
            decimal_places: self.decimal_places,
        };
        style.validate().ok()?;
        Some(style)
    }

    pub fn format_value(&self, value: f64) -> String {
        format!("{:.*}", self.decimal_places as usize, value)
    }
}

/// 命名标注样式（存放在文档元数据 / manifest 中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedDimensionStyle {
    pub name: String,
    #[serde(flatten)]
    pub style: DimensionStyle,
}

impl NamedDimensionStyle {
    pub fn standard() -> Self {
        Self {
            name: "Standard".to_string(),
            style: DimensionStyle::default(),
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() || self.name.chars().any(|c| c.is_control()) {
            return Err(DocumentError::InvalidAnnotation(
                "dimension style name must not be empty",
            ));
        }
        self.style.validate()
    }
}

/// 标注关联锚点在标注几何中的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DimensionLinkRole {
    #[default]
    Point1,
    Point2,
    Vertex,
    /// 整实体关联（半径 / 直径 / 弧长标注的目标圆或圆弧）。
    Target,
}

/// 标注与被标注实体的关联锚点（用于关联标注自动更新）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionLink {
    /// 被关联实体的持久化 UUID。
    pub entity: Uuid,
    /// 锚点在标注几何中的角色。
    #[serde(default)]
    pub role: DimensionLinkRole,
    /// 锚点类型（端点/中点/圆心；None 表示整实体关联，如半径/直径/弧长标注）。
    #[serde(default)]
    pub snap: Option<SnapType>,
    /// 最近一次解析得到的锚点世界坐标。
    pub point: Point2,
}

/// 标注关联记录的持久化表示（按标注实体 UUID 关联，存放在文档元数据中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionAssociationRecord {
    pub entity: Uuid,
    #[serde(default)]
    pub links: Vec<DimensionLink>,
}

/// 线性标注的测量方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinearAxis {
    Horizontal,
    Vertical,
    Aligned,
}

/// 坐标标注的坐标轴。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrdinateAxis {
    X,
    Y,
}

/// 标注类型。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DimensionKind {
    /// 线性 / 对齐标注：`p1`、`p2` 为被标注点，`line_point` 为尺寸线经过的点。
    Linear {
        p1: Point2,
        p2: Point2,
        line_point: Point2,
        axis: LinearAxis,
    },
    /// 角度标注：顶点 + 两条射线上的点 + 标注圆弧半径。
    Angular {
        vertex: Point2,
        p1: Point2,
        p2: Point2,
        radius: f64,
    },
    /// 半径标注：圆心 + 半径 + 引线方向角（弧度）。
    Radial {
        center: Point2,
        radius: f64,
        angle: f64,
    },
    /// 直径标注：圆心 + 半径 + 尺寸线方向角（弧度）。
    Diameter {
        center: Point2,
        radius: f64,
        angle: f64,
    },
    /// 弧长标注：源圆弧圆心/半径/起止参数 + 尺寸弧半径。
    ArcLength {
        center: Point2,
        radius: f64,
        start_angle: f64,
        sweep_angle: f64,
        dim_radius: f64,
    },
    /// 坐标标注：被标注点 + 引线终点 + 坐标轴。
    Ordinate {
        point: Point2,
        leader_point: Point2,
        axis: OrdinateAxis,
    },
}

/// 尺寸标注实体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub kind: DimensionKind,
    pub style: DimensionStyle,
    /// 关联标注锚点（运行时持久化到 manifest，不进入几何二进制载荷）。
    #[serde(skip)]
    pub associations: Vec<DimensionLink>,
}

/// 标注展开后的绘制图元（由核心统一计算，渲染器 / 拾取 / DXF 导出共用）。
#[derive(Debug, Clone, PartialEq)]
pub struct DimensionGraphics {
    pub segments: Vec<(Point2, Point2)>,
    pub arc: Option<Arc>,
    /// 标签文字中心点。
    pub text_anchor: Point2,
    pub text_height: f64,
    pub text: String,
}

fn push_arrow(segments: &mut Vec<(Point2, Point2)>, tip: Point2, direction: Vector2, size: f64) {
    let len = direction.norm();
    if !(size > 0.0 && len.is_finite() && len > 1e-12) {
        return;
    }
    let unit = direction / len;
    let perp = vec2(-unit.y, unit.x);
    let back = tip - unit * size;
    let wing = size * 0.28;
    segments.push((tip, back + perp * wing));
    segments.push((tip, back - perp * wing));
}

fn distance_point_to_aabb(p: Point2, bbox: &Aabb) -> f64 {
    let dx = if p.x < bbox.min.x {
        bbox.min.x - p.x
    } else if p.x > bbox.max.x {
        p.x - bbox.max.x
    } else {
        0.0
    };
    let dy = if p.y < bbox.min.y {
        bbox.min.y - p.y
    } else if p.y > bbox.max.y {
        p.y - bbox.max.y
    } else {
        0.0
    };
    dx.hypot(dy)
}

fn distance_to_arc(arc: &Arc, p: Point2) -> f64 {
    let center = arc.center();
    let d = distance(p, center);
    let angle = (p.y - center.y).atan2(p.x - center.x);
    if d > 0.0 && arc.contains_angle(angle) {
        (d - arc.radius()).abs()
    } else {
        distance(p, arc.start_point()).min(distance(p, arc.end_point()))
    }
}

impl Dimension {
    /// 标注测量值（线性/对齐/半径为长度，角度为度数）。
    pub fn value(&self) -> f64 {
        match self.kind {
            DimensionKind::Linear { p1, p2, axis, .. } => match axis {
                LinearAxis::Horizontal => (p2.x - p1.x).abs(),
                LinearAxis::Vertical => (p2.y - p1.y).abs(),
                LinearAxis::Aligned => distance(p1, p2),
            },
            DimensionKind::Angular { vertex, p1, p2, .. } => {
                let d1 = p1 - vertex;
                let d2 = p2 - vertex;
                let a1 = d1.y.atan2(d1.x);
                let a2 = d2.y.atan2(d2.x);
                let delta = (a2 - a1).rem_euclid(TAU);
                delta.min(TAU - delta).to_degrees()
            }
            DimensionKind::Radial { radius, .. } => radius,
            DimensionKind::Diameter { radius, .. } => radius * 2.0,
            DimensionKind::ArcLength {
                radius,
                sweep_angle,
                ..
            } => radius * sweep_angle.abs(),
            DimensionKind::Ordinate { point, axis, .. } => match axis {
                OrdinateAxis::X => point.x,
                OrdinateAxis::Y => point.y,
            },
        }
    }

    /// 标签文字（不含单位后缀以外的修饰）。
    pub fn label(&self) -> String {
        match self.kind {
            DimensionKind::Angular { .. } => format!("{}°", self.style.format_value(self.value())),
            DimensionKind::Radial { .. } => format!("R{}", self.style.format_value(self.value())),
            DimensionKind::Diameter { .. } => {
                format!("Ø{}", self.style.format_value(self.value()))
            }
            DimensionKind::ArcLength { .. } | DimensionKind::Ordinate { .. } => {
                self.style.format_value(self.value())
            }
            DimensionKind::Linear { .. } => self.style.format_value(self.value()),
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        self.style.validate()?;
        let finite = |p: Point2| p.x.is_finite() && p.y.is_finite();
        match self.kind {
            DimensionKind::Linear {
                p1, p2, line_point, ..
            } => {
                if !(finite(p1) && finite(p2) && finite(line_point)) {
                    return Err(DocumentError::NonFiniteGeometry);
                }
                if distance(p1, p2) <= 1e-12 {
                    return Err(DocumentError::InvalidAnnotation(
                        "linear dimension points must be distinct",
                    ));
                }
            }
            DimensionKind::Angular {
                vertex,
                p1,
                p2,
                radius,
            } => {
                if !(finite(vertex) && finite(p1) && finite(p2)) {
                    return Err(DocumentError::NonFiniteGeometry);
                }
                if !(radius.is_finite() && radius > 0.0) {
                    return Err(DocumentError::InvalidAnnotation(
                        "angular dimension radius must be positive",
                    ));
                }
                if distance(vertex, p1) <= 1e-12 || distance(vertex, p2) <= 1e-12 {
                    return Err(DocumentError::InvalidAnnotation(
                        "angular dimension rays must be non-degenerate",
                    ));
                }
                let d1 = p1 - vertex;
                let d2 = p2 - vertex;
                let delta = (d2.y.atan2(d2.x) - d1.y.atan2(d1.x)).rem_euclid(TAU);
                if delta <= 1e-9 || (TAU - delta) <= 1e-9 {
                    return Err(DocumentError::InvalidAnnotation(
                        "angular dimension rays must not be collinear",
                    ));
                }
            }
            DimensionKind::Radial {
                center,
                radius,
                angle,
            }
            | DimensionKind::Diameter {
                center,
                radius,
                angle,
            } => {
                if !finite(center) || !angle.is_finite() {
                    return Err(DocumentError::NonFiniteGeometry);
                }
                if !(radius.is_finite() && radius > 0.0) {
                    return Err(DocumentError::InvalidAnnotation(
                        "radial dimension radius must be positive",
                    ));
                }
            }
            DimensionKind::ArcLength {
                center,
                radius,
                start_angle,
                sweep_angle,
                dim_radius,
            } => {
                if !finite(center) || !start_angle.is_finite() {
                    return Err(DocumentError::NonFiniteGeometry);
                }
                if !(radius.is_finite() && radius > 0.0)
                    || !(dim_radius.is_finite() && dim_radius > 0.0)
                {
                    return Err(DocumentError::InvalidAnnotation(
                        "arc length dimension radii must be positive",
                    ));
                }
                if !(sweep_angle.is_finite() && sweep_angle != 0.0 && sweep_angle.abs() <= TAU) {
                    return Err(DocumentError::InvalidAnnotation(
                        "arc length dimension sweep is invalid",
                    ));
                }
            }
            DimensionKind::Ordinate {
                point,
                leader_point,
                ..
            } => {
                if !(finite(point) && finite(leader_point)) {
                    return Err(DocumentError::NonFiniteGeometry);
                }
                if distance(point, leader_point) <= 1e-12 {
                    return Err(DocumentError::InvalidAnnotation(
                        "ordinate dimension leader points must be distinct",
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn graphics(&self) -> DimensionGraphics {
        let style = self.style;
        match self.kind {
            DimensionKind::Linear {
                p1,
                p2,
                line_point,
                axis,
            } => linear_graphics(p1, p2, line_point, axis, style),
            DimensionKind::Angular {
                vertex,
                p1,
                p2,
                radius,
            } => angular_graphics(vertex, p1, p2, radius, style),
            DimensionKind::Radial {
                center,
                radius,
                angle,
            } => radial_graphics(center, radius, angle, style),
            DimensionKind::Diameter {
                center,
                radius,
                angle,
            } => diameter_graphics(center, radius, angle, style),
            DimensionKind::ArcLength {
                center,
                radius,
                start_angle,
                sweep_angle,
                dim_radius,
            } => arclength_graphics(center, radius, start_angle, sweep_angle, dim_radius, style),
            DimensionKind::Ordinate {
                point,
                leader_point,
                axis,
            } => ordinate_graphics(point, leader_point, axis, style),
        }
    }

    pub fn bounding_box(&self) -> Option<Aabb> {
        let g = self.graphics();
        let mut points: Vec<Point2> = Vec::new();
        for (a, b) in &g.segments {
            points.push(*a);
            points.push(*b);
        }
        let mut bbox = Aabb::from_points(points)?;
        if let Some(arc) = &g.arc {
            bbox = bbox.union(&arc.bounding_box());
        }
        let text_box = text_box_at(g.text_anchor, &g.text, g.text_height);
        Some(bbox.union(&text_box))
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        let g = self.graphics();
        let mut best = f64::INFINITY;
        for (a, b) in &g.segments {
            best = best.min(Segment::new(*a, *b).distance_to_point(p));
        }
        if let Some(arc) = &g.arc {
            best = best.min(distance_to_arc(arc, p));
        }
        best.min(distance_point_to_aabb(
            p,
            &text_box_at(g.text_anchor, &g.text, g.text_height),
        ))
    }

    pub fn grips(&self) -> Vec<Point2> {
        match self.kind {
            DimensionKind::Linear {
                p1, p2, line_point, ..
            } => vec![p1, p2, line_point],
            DimensionKind::Angular {
                vertex,
                p1,
                p2,
                radius,
            } => {
                let g = self.graphics();
                let arc_point = g
                    .arc
                    .map(|arc| {
                        let a = arc.start_angle() + arc.sweep_angle() * 0.5;
                        pt(vertex.x + radius * a.cos(), vertex.y + radius * a.sin())
                    })
                    .unwrap_or(vertex);
                vec![vertex, p1, p2, arc_point]
            }
            DimensionKind::Radial {
                center,
                radius,
                angle,
            }
            | DimensionKind::Diameter {
                center,
                radius,
                angle,
            } => vec![
                center,
                pt(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                ),
            ],
            DimensionKind::ArcLength {
                center,
                start_angle,
                sweep_angle,
                dim_radius,
                ..
            } => {
                let mid = start_angle + sweep_angle * 0.5;
                vec![
                    center,
                    pt(
                        center.x + dim_radius * mid.cos(),
                        center.y + dim_radius * mid.sin(),
                    ),
                ]
            }
            DimensionKind::Ordinate {
                point,
                leader_point,
                ..
            } => vec![point, leader_point],
        }
    }

    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Self> {
        if !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        let kind = match (self.kind, grip) {
            (
                DimensionKind::Linear {
                    p1: _,
                    p2,
                    line_point,
                    axis,
                },
                0,
            ) => DimensionKind::Linear {
                p1: target,
                p2,
                line_point,
                axis,
            },
            (
                DimensionKind::Linear {
                    p1,
                    p2: _,
                    line_point,
                    axis,
                },
                1,
            ) => DimensionKind::Linear {
                p1,
                p2: target,
                line_point,
                axis,
            },
            (
                DimensionKind::Linear {
                    p1,
                    p2,
                    line_point: _,
                    axis,
                },
                2,
            ) => DimensionKind::Linear {
                p1,
                p2,
                line_point: target,
                axis,
            },
            (
                DimensionKind::Angular {
                    vertex,
                    p1,
                    p2,
                    radius,
                },
                0,
            ) => {
                let delta = target - vertex;
                DimensionKind::Angular {
                    vertex: target,
                    p1: p1 + delta,
                    p2: p2 + delta,
                    radius,
                }
            }
            (
                DimensionKind::Angular {
                    vertex,
                    p1: _,
                    p2,
                    radius,
                },
                1,
            ) => DimensionKind::Angular {
                vertex,
                p1: target,
                p2,
                radius,
            },
            (
                DimensionKind::Angular {
                    vertex,
                    p1,
                    p2: _,
                    radius,
                },
                2,
            ) => DimensionKind::Angular {
                vertex,
                p1,
                p2: target,
                radius,
            },
            (DimensionKind::Angular { vertex, p1, p2, .. }, 3) => {
                let radius = distance(vertex, target);
                if radius <= 0.0 {
                    return None;
                }
                DimensionKind::Angular {
                    vertex,
                    p1,
                    p2,
                    radius,
                }
            }
            (
                DimensionKind::Radial {
                    center: _,
                    radius,
                    angle,
                },
                0,
            ) => DimensionKind::Radial {
                center: target,
                radius,
                angle,
            },
            (DimensionKind::Radial { center, .. }, 1) => {
                let v = target - center;
                let radius = v.norm();
                if radius <= 0.0 {
                    return None;
                }
                DimensionKind::Radial {
                    center,
                    radius,
                    angle: v.y.atan2(v.x),
                }
            }
            (
                DimensionKind::Diameter {
                    center: _,
                    radius,
                    angle,
                },
                0,
            ) => DimensionKind::Diameter {
                center: target,
                radius,
                angle,
            },
            (DimensionKind::Diameter { center, .. }, 1) => {
                let v = target - center;
                let radius = v.norm();
                if radius <= 0.0 {
                    return None;
                }
                DimensionKind::Diameter {
                    center,
                    radius,
                    angle: v.y.atan2(v.x),
                }
            }
            (
                DimensionKind::ArcLength {
                    center: _,
                    radius,
                    start_angle,
                    sweep_angle,
                    dim_radius,
                },
                0,
            ) => DimensionKind::ArcLength {
                center: target,
                radius,
                start_angle,
                sweep_angle,
                dim_radius,
            },
            (
                DimensionKind::ArcLength {
                    center,
                    radius,
                    start_angle,
                    sweep_angle,
                    ..
                },
                1,
            ) => {
                let dim_radius = distance(center, target);
                if dim_radius <= 0.0 {
                    return None;
                }
                DimensionKind::ArcLength {
                    center,
                    radius,
                    start_angle,
                    sweep_angle,
                    dim_radius,
                }
            }
            (
                DimensionKind::Ordinate {
                    point: _,
                    leader_point,
                    axis,
                },
                0,
            ) => DimensionKind::Ordinate {
                point: target,
                leader_point,
                axis,
            },
            (
                DimensionKind::Ordinate {
                    point,
                    leader_point: _,
                    axis,
                },
                1,
            ) => DimensionKind::Ordinate {
                point,
                leader_point: target,
                axis,
            },
            _ => return None,
        };
        let dim = Self {
            kind,
            style: self.style,
            associations: self.associations.clone(),
        };
        dim.validate().ok()?;
        Some(dim)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let style = self.style.scaled(sim.scale)?;
        let kind = match self.kind {
            DimensionKind::Linear {
                p1,
                p2,
                line_point,
                axis,
            } => DimensionKind::Linear {
                p1: transform.transform_point(p1),
                p2: transform.transform_point(p2),
                line_point: transform.transform_point(line_point),
                axis,
            },
            DimensionKind::Angular {
                vertex,
                p1,
                p2,
                radius,
            } => DimensionKind::Angular {
                vertex: transform.transform_point(vertex),
                p1: transform.transform_point(p1),
                p2: transform.transform_point(p2),
                radius: radius * sim.scale,
            },
            DimensionKind::Radial {
                center,
                radius,
                angle,
            } => {
                let dir = vec2(angle.cos(), angle.sin());
                let moved = transform.transform_vector(dir);
                DimensionKind::Radial {
                    center: transform.transform_point(center),
                    radius: radius * sim.scale,
                    angle: moved.y.atan2(moved.x),
                }
            }
            DimensionKind::Diameter {
                center,
                radius,
                angle,
            } => {
                let dir = vec2(angle.cos(), angle.sin());
                let moved = transform.transform_vector(dir);
                DimensionKind::Diameter {
                    center: transform.transform_point(center),
                    radius: radius * sim.scale,
                    angle: moved.y.atan2(moved.x),
                }
            }
            DimensionKind::ArcLength {
                center,
                radius,
                start_angle,
                sweep_angle,
                dim_radius,
            } => {
                let source = Arc::new(center, radius, start_angle, sweep_angle).ok()?;
                let mapped = source.transformed(transform)?;
                DimensionKind::ArcLength {
                    center: mapped.center(),
                    radius: mapped.radius(),
                    start_angle: mapped.start_angle(),
                    sweep_angle: mapped.sweep_angle(),
                    dim_radius: dim_radius * sim.scale,
                }
            }
            DimensionKind::Ordinate {
                point,
                leader_point,
                axis,
            } => DimensionKind::Ordinate {
                point: transform.transform_point(point),
                leader_point: transform.transform_point(leader_point),
                axis,
            },
        };
        let dim = Self {
            kind,
            style,
            associations: Vec::new(),
        };
        dim.validate().ok()?;
        Some(dim)
    }
}

fn text_box_at(anchor: Point2, text: &str, height: f64) -> Aabb {
    let half_w = estimate_text_width(text, height) * 0.5;
    let half_h = height * 0.65;
    Aabb::from_extents(
        pt(anchor.x - half_w, anchor.y - half_h),
        pt(anchor.x + half_w, anchor.y + half_h),
    )
}

fn linear_graphics(
    p1: Point2,
    p2: Point2,
    line_point: Point2,
    axis: LinearAxis,
    style: DimensionStyle,
) -> DimensionGraphics {
    let mut segments: Vec<(Point2, Point2)> = Vec::new();
    match axis {
        LinearAxis::Horizontal => {
            let y = line_point.y;
            for p in [p1, p2] {
                let delta = y - p.y;
                if delta.abs() > 1e-12 {
                    let sign = delta.signum();
                    let gap = style.extension_offset.min(delta.abs());
                    segments.push((
                        pt(p.x, p.y + sign * gap),
                        pt(p.x, y + sign * style.extension_overshoot),
                    ));
                }
            }
            let a = pt(p1.x, y);
            let b = pt(p2.x, y);
            segments.push((a, b));
            let direction = if b.x >= a.x { 1.0 } else { -1.0 };
            push_arrow(&mut segments, a, vec2(-direction, 0.0), style.arrow_size);
            push_arrow(&mut segments, b, vec2(direction, 0.0), style.arrow_size);
            DimensionGraphics {
                segments,
                arc: None,
                text_anchor: pt((a.x + b.x) * 0.5, y + style.text_height * 0.75),
                text_height: style.text_height,
                text: style.format_value((p2.x - p1.x).abs()),
            }
        }
        LinearAxis::Vertical => {
            let x = line_point.x;
            for p in [p1, p2] {
                let delta = x - p.x;
                if delta.abs() > 1e-12 {
                    let sign = delta.signum();
                    let gap = style.extension_offset.min(delta.abs());
                    segments.push((
                        pt(p.x + sign * gap, p.y),
                        pt(x + sign * style.extension_overshoot, p.y),
                    ));
                }
            }
            let a = pt(x, p1.y);
            let b = pt(x, p2.y);
            segments.push((a, b));
            let direction = if b.y >= a.y { 1.0 } else { -1.0 };
            push_arrow(&mut segments, a, vec2(0.0, -direction), style.arrow_size);
            push_arrow(&mut segments, b, vec2(0.0, direction), style.arrow_size);
            DimensionGraphics {
                segments,
                arc: None,
                text_anchor: pt(x + style.text_height * 1.2, (p1.y + p2.y) * 0.5),
                text_height: style.text_height,
                text: style.format_value((p2.y - p1.y).abs()),
            }
        }
        LinearAxis::Aligned => {
            let len = distance(p1, p2);
            let u = if len > 1e-12 {
                let v = p2 - p1;
                Vector2::new(v.x / len, v.y / len)
            } else {
                vec2(1.0, 0.0)
            };
            let n = vec2(-u.y, u.x);
            let offset = (line_point - p1).dot(&n);
            let sign = if offset >= 0.0 { 1.0 } else { -1.0 };
            let a = p1 + n * offset;
            let b = p2 + n * offset;
            for (p, q) in [(p1, a), (p2, b)] {
                let gap = style.extension_offset.min(distance(p, q).max(0.0));
                segments.push((
                    p + n * (sign * gap),
                    q + n * (sign * style.extension_overshoot),
                ));
            }
            segments.push((a, b));
            push_arrow(&mut segments, a, -u, style.arrow_size);
            push_arrow(&mut segments, b, u, style.arrow_size);
            let mid = a + (b - a) * 0.5;
            DimensionGraphics {
                segments,
                arc: None,
                text_anchor: mid + n * (sign * style.text_height * 0.75),
                text_height: style.text_height,
                text: style.format_value(len),
            }
        }
    }
}

fn angular_graphics(
    vertex: Point2,
    p1: Point2,
    p2: Point2,
    radius: f64,
    style: DimensionStyle,
) -> DimensionGraphics {
    let d1 = p1 - vertex;
    let d2 = p2 - vertex;
    let a1 = d1.y.atan2(d1.x);
    let a2 = d2.y.atan2(d2.x);
    let delta = (a2 - a1).rem_euclid(TAU);
    let (start, sweep) = if delta <= PI {
        (a1, delta)
    } else {
        (a2, TAU - delta)
    };
    let mut segments: Vec<(Point2, Point2)> = Vec::new();
    let ray_len1 = d1.norm();
    let ray_len2 = d2.norm();
    if ray_len1 > 0.0 && radius + style.extension_overshoot > ray_len1 {
        let dir = d1 / ray_len1;
        segments.push((p1, vertex + dir * (radius + style.extension_overshoot)));
    }
    if ray_len2 > 0.0 && radius + style.extension_overshoot > ray_len2 {
        let dir = d2 / ray_len2;
        segments.push((p2, vertex + dir * (radius + style.extension_overshoot)));
    }
    let arc = Arc::new(vertex, radius, start, sweep).ok();
    if let Some(arc) = &arc {
        let start_pt = arc.start_point();
        let end_pt = arc.end_point();
        let tangent_start = vec2(-(start).sin(), (start).cos());
        let end_angle = start + sweep;
        let tangent_end = vec2(-end_angle.sin(), end_angle.cos());
        push_arrow(&mut segments, start_pt, -tangent_start, style.arrow_size);
        push_arrow(&mut segments, end_pt, tangent_end, style.arrow_size);
    }
    let mid_angle = start + sweep * 0.5;
    let dir_mid = vec2(mid_angle.cos(), mid_angle.sin());
    let text_anchor = vertex + dir_mid * (radius + style.text_height * 1.0);
    DimensionGraphics {
        segments,
        arc,
        text_anchor,
        text_height: style.text_height,
        text: format!("{}°", style.format_value(sweep.to_degrees())),
    }
}

fn radial_graphics(
    center: Point2,
    radius: f64,
    angle: f64,
    style: DimensionStyle,
) -> DimensionGraphics {
    let dir = vec2(angle.cos(), angle.sin());
    let tip = center + dir * radius;
    let mut segments = vec![(center, tip)];
    push_arrow(&mut segments, tip, dir, style.arrow_size);
    let text_anchor = center + dir * (radius + style.text_height * 1.0);
    DimensionGraphics {
        segments,
        arc: None,
        text_anchor,
        text_height: style.text_height,
        text: format!("R{}", style.format_value(radius)),
    }
}

fn diameter_graphics(
    center: Point2,
    radius: f64,
    angle: f64,
    style: DimensionStyle,
) -> DimensionGraphics {
    let dir = vec2(angle.cos(), angle.sin());
    let perp = vec2(-dir.y, dir.x);
    let a = center - dir * radius;
    let b = center + dir * radius;
    let mut segments = vec![(a, b)];
    push_arrow(&mut segments, a, -dir, style.arrow_size);
    push_arrow(&mut segments, b, dir, style.arrow_size);
    let text_anchor = center + perp * (style.text_height * 0.9);
    DimensionGraphics {
        segments,
        arc: None,
        text_anchor,
        text_height: style.text_height,
        text: format!("Ø{}", style.format_value(radius * 2.0)),
    }
}

fn arclength_graphics(
    center: Point2,
    radius: f64,
    start_angle: f64,
    sweep_angle: f64,
    dim_radius: f64,
    style: DimensionStyle,
) -> DimensionGraphics {
    let mut segments: Vec<(Point2, Point2)> = Vec::new();
    let dim_arc = Arc::new(center, dim_radius, start_angle, sweep_angle).ok();
    let mut arc = None;
    if let Some(dim) = dim_arc {
        for angle in [start_angle, start_angle + sweep_angle] {
            let dir = vec2(angle.cos(), angle.sin());
            let source_point = center + dir * radius;
            let over = if dim_radius >= radius {
                style.extension_overshoot
            } else {
                0.0
            };
            let dim_point = center + dir * (dim_radius + over);
            if distance(source_point, dim_point) > 1e-12 {
                segments.push((source_point, dim_point));
            }
        }
        let sign = if sweep_angle >= 0.0 { 1.0 } else { -1.0 };
        let start_pt = dim.start_point();
        let end_pt = dim.end_point();
        let tangent_start = vec2(-start_angle.sin(), start_angle.cos()) * sign;
        let end_angle = start_angle + sweep_angle;
        let tangent_end = vec2(-end_angle.sin(), end_angle.cos()) * sign;
        push_arrow(&mut segments, start_pt, -tangent_start, style.arrow_size);
        push_arrow(&mut segments, end_pt, tangent_end, style.arrow_size);
        arc = Some(dim);
    }
    let mid_angle = start_angle + sweep_angle * 0.5;
    let text_anchor =
        center + vec2(mid_angle.cos(), mid_angle.sin()) * (dim_radius + style.text_height * 0.9);
    DimensionGraphics {
        segments,
        arc,
        text_anchor,
        text_height: style.text_height,
        text: style.format_value(radius * sweep_angle.abs()),
    }
}

fn ordinate_graphics(
    point: Point2,
    leader_point: Point2,
    axis: OrdinateAxis,
    style: DimensionStyle,
) -> DimensionGraphics {
    let h = style.text_height;
    let mut segments = vec![(point, leader_point)];
    let (shelf_end, text_anchor) = match axis {
        OrdinateAxis::X => {
            let sign = if leader_point.x >= point.x { 1.0 } else { -1.0 };
            let shelf = pt(leader_point.x + sign * h, leader_point.y);
            segments.push((leader_point, shelf));
            (shelf, pt(shelf.x + sign * h * 0.4, shelf.y + h * 0.75))
        }
        OrdinateAxis::Y => {
            let sign = if leader_point.y >= point.y { 1.0 } else { -1.0 };
            let shelf = pt(leader_point.x, leader_point.y + sign * h);
            segments.push((leader_point, shelf));
            (shelf, pt(shelf.x + h * 1.0, shelf.y + sign * h * 0.4))
        }
    };
    let _ = shelf_end;
    let value = match axis {
        OrdinateAxis::X => point.x,
        OrdinateAxis::Y => point.y,
    };
    DimensionGraphics {
        segments,
        arc: None,
        text_anchor,
        text_height: h,
        text: style.format_value(value),
    }
}

/// 便捷构造：为几何体（仅用于 DXF 导入等外部数据转文字实体）。
pub fn text_geometry(
    position: Point2,
    height: f64,
    content: impl Into<String>,
) -> Option<Geometry> {
    let text = Text::new(position, height, content);
    text.validate().ok().map(|()| Geometry::Text(text))
}
