//! 参数化约束：几何约束、尺寸约束、命名参数与表达式、数值求解器（Levenberg-Marquardt）。

use super::entity::Geometry;
use crate::error::DocumentError;
use crate::geom::{Arc, Circle, Point2, Polyline, Segment, cross, distance, dot, pt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

/// 约束引用的几何点类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PointPart {
    Start,
    End,
    Center,
    Vertex(usize),
}

/// 几何点引用（实体 UUID + 点类型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PointRef {
    pub entity: Uuid,
    pub part: PointPart,
}

/// 约束类型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintKind {
    Horizontal { entity: Uuid },
    Vertical { entity: Uuid },
    Parallel { a: Uuid, b: Uuid },
    Perpendicular { a: Uuid, b: Uuid },
    Collinear { a: Uuid, b: Uuid },
    Concentric { a: Uuid, b: Uuid },
    Equal { a: Uuid, b: Uuid },
    Tangent { a: Uuid, b: Uuid },
    Coincident { a: PointRef, b: PointRef },
    Distance { a: PointRef, b: PointRef },
    HorizontalDistance { a: PointRef, b: PointRef },
    VerticalDistance { a: PointRef, b: PointRef },
    Radius { entity: Uuid },
    Diameter { entity: Uuid },
    Angle { a: Uuid, b: Uuid },
}

impl ConstraintKind {
    pub fn is_dimensional(&self) -> bool {
        matches!(
            self,
            Self::Distance { .. }
                | Self::HorizontalDistance { .. }
                | Self::VerticalDistance { .. }
                | Self::Radius { .. }
                | Self::Diameter { .. }
                | Self::Angle { .. }
        )
    }

    pub fn uses_entity(&self, uuid: Uuid) -> bool {
        match self {
            Self::Horizontal { entity }
            | Self::Vertical { entity }
            | Self::Radius { entity }
            | Self::Diameter { entity } => *entity == uuid,
            Self::Parallel { a, b }
            | Self::Perpendicular { a, b }
            | Self::Collinear { a, b }
            | Self::Concentric { a, b }
            | Self::Equal { a, b }
            | Self::Tangent { a, b }
            | Self::Angle { a, b } => *a == uuid || *b == uuid,
            Self::Coincident { a, b }
            | Self::Distance { a, b }
            | Self::HorizontalDistance { a, b }
            | Self::VerticalDistance { a, b } => a.entity == uuid || b.entity == uuid,
        }
    }
}

/// 文档中的一条约束；尺寸约束使用 `expression` 作为驱动值表达式（数字或参数表达式）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub kind: ConstraintKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
}

impl Constraint {
    pub fn geometric(kind: ConstraintKind) -> Self {
        Self {
            kind,
            expression: None,
        }
    }

    pub fn dimensional(kind: ConstraintKind, expression: impl Into<String>) -> Self {
        Self {
            kind,
            expression: Some(expression.into()),
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.kind.is_dimensional()
            && self
                .expression
                .as_deref()
                .is_none_or(|e| e.trim().is_empty())
        {
            return Err(DocumentError::InvalidAnnotation(
                "dimensional constraint requires an expression",
            ));
        }
        Ok(())
    }
}

/// 命名参数（表达式可引用其他参数）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub expression: String,
}

impl Parameter {
    pub fn validate(&self) -> Result<(), DocumentError> {
        let name = self.name.trim();
        if !is_valid_identifier(name) || is_reserved(name) {
            return Err(DocumentError::InvalidAnnotation("invalid parameter name"));
        }
        if self.expression.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "parameter expression must not be empty",
            ));
        }
        Ok(())
    }
}

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "pi" | "sin" | "cos" | "tan" | "sqrt" | "abs" | "ceil" | "floor" | "round"
    )
}

// ---------- 表达式解析与参数求值 ----------

struct ExprParser<'a> {
    chars: Vec<char>,
    pos: usize,
    resolver: &'a mut dyn FnMut(&str) -> Result<f64, String>,
}

impl<'a> ExprParser<'a> {
    fn skip(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.skip();
        self.chars.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut value = self.parse_term()?;
        loop {
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    value += self.parse_term()?;
                }
                Some('-') => {
                    self.pos += 1;
                    value -= self.parse_term()?;
                }
                _ => return Ok(value),
            }
        }
    }

    fn parse_term(&mut self) -> Result<f64, String> {
        let mut value = self.parse_unary()?;
        loop {
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    value *= self.parse_unary()?;
                }
                Some('/') => {
                    self.pos += 1;
                    let divisor = self.parse_unary()?;
                    if divisor.abs() < 1e-15 {
                        return Err("division by zero".to_string());
                    }
                    value /= divisor;
                }
                _ => return Ok(value),
            }
        }
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some('+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some('-') => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        self.skip();
        let Some(c) = self.chars.get(self.pos).copied() else {
            return Err("unexpected end of expression".to_string());
        };
        if c == '(' {
            self.pos += 1;
            let value = self.parse_expr()?;
            if self.peek() != Some(')') {
                return Err("missing ')'".to_string());
            }
            self.pos += 1;
            return Ok(value);
        }
        if c.is_ascii_digit() || c == '.' {
            let start = self.pos;
            while self.pos < self.chars.len()
                && (self.chars[self.pos].is_ascii_digit() || self.chars[self.pos] == '.')
            {
                self.pos += 1;
            }
            if self.pos < self.chars.len() && matches!(self.chars[self.pos], 'e' | 'E') {
                let save = self.pos;
                self.pos += 1;
                if self.pos < self.chars.len() && matches!(self.chars[self.pos], '+' | '-') {
                    self.pos += 1;
                }
                let exp_start = self.pos;
                while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                if self.pos == exp_start {
                    self.pos = save;
                }
            }
            let text: String = self.chars[start..self.pos].iter().collect();
            return text
                .parse::<f64>()
                .map_err(|_| format!("invalid number: {text}"));
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = self.pos;
            while self.pos < self.chars.len()
                && (self.chars[self.pos].is_ascii_alphanumeric() || self.chars[self.pos] == '_')
            {
                self.pos += 1;
            }
            let name: String = self.chars[start..self.pos].iter().collect();
            if self.peek() == Some('(') {
                self.pos += 1;
                let arg = self.parse_expr()?;
                if self.peek() != Some(')') {
                    return Err("missing ')'".to_string());
                }
                self.pos += 1;
                return match name.as_str() {
                    "sin" => Ok(arg.to_radians().sin()),
                    "cos" => Ok(arg.to_radians().cos()),
                    "tan" => Ok(arg.to_radians().tan()),
                    "sqrt" => {
                        if arg < 0.0 {
                            Err("sqrt of negative value".to_string())
                        } else {
                            Ok(arg.sqrt())
                        }
                    }
                    "abs" => Ok(arg.abs()),
                    "ceil" => Ok(arg.ceil()),
                    "floor" => Ok(arg.floor()),
                    "round" => Ok(arg.round()),
                    _ => Err(format!("unknown function: {name}")),
                };
            }
            if name == "pi" {
                return Ok(PI);
            }
            return (self.resolver)(&name);
        }
        Err(format!("unexpected character: {c}"))
    }
}

fn parse_expression(
    expression: &str,
    resolver: &mut dyn FnMut(&str) -> Result<f64, String>,
) -> Result<f64, String> {
    let mut parser = ExprParser {
        chars: expression.chars().collect(),
        pos: 0,
        resolver,
    };
    let value = parser.parse_expr()?;
    parser.skip();
    if parser.pos != parser.chars.len() {
        return Err("unexpected trailing input in expression".to_string());
    }
    if !value.is_finite() {
        return Err("expression result is not finite".to_string());
    }
    Ok(value)
}

/// 对全部命名参数求值（支持互相引用，检测循环依赖）。
pub fn evaluate_parameters(parameters: &[Parameter]) -> Result<HashMap<String, f64>, String> {
    let mut raw: HashMap<&str, &str> = HashMap::new();
    for param in parameters {
        param.validate().map_err(|e| e.to_string())?;
        raw.insert(param.name.trim(), param.expression.trim());
    }
    fn eval_name(
        name: &str,
        raw: &HashMap<&str, &str>,
        cache: &mut HashMap<String, f64>,
        visiting: &mut Vec<String>,
    ) -> Result<f64, String> {
        if let Some(value) = cache.get(name) {
            return Ok(*value);
        }
        if visiting.iter().any(|n| n == name) {
            return Err(format!("circular parameter reference: {name}"));
        }
        let Some(expr) = raw.get(name).copied() else {
            return Err(format!("unknown parameter: {name}"));
        };
        visiting.push(name.to_string());
        let mut resolver =
            |dep: &str| -> Result<f64, String> { eval_name(dep, raw, &mut *cache, visiting) };
        let value = parse_expression(expr, &mut resolver)?;
        visiting.pop();
        cache.insert(name.to_string(), value);
        Ok(value)
    }
    let mut cache: HashMap<String, f64> = HashMap::new();
    for param in parameters {
        let name = param.name.trim();
        let mut visiting = Vec::new();
        eval_name(name, &raw, &mut cache, &mut visiting)?;
    }
    Ok(cache)
}

/// 使用当前参数表对单个表达式求值。
pub fn evaluate_expression(expression: &str, parameters: &[Parameter]) -> Result<f64, String> {
    let raw: HashMap<&str, &str> = parameters
        .iter()
        .map(|p| (p.name.trim(), p.expression.trim()))
        .collect();
    let mut visiting = Vec::new();
    let mut resolver =
        |name: &str| -> Result<f64, String> { eval_expr_with_raw(name, &raw, &mut visiting) };
    parse_expression(expression.trim(), &mut resolver)
}

fn eval_expr_with_raw(
    name: &str,
    raw: &HashMap<&str, &str>,
    visiting: &mut Vec<String>,
) -> Result<f64, String> {
    if visiting.iter().any(|n| n == name) {
        return Err(format!("circular parameter reference: {name}"));
    }
    let Some(expr) = raw.get(name).copied() else {
        return Err(format!("unknown parameter: {name}"));
    };
    visiting.push(name.to_string());
    let mut resolver =
        |dep: &str| -> Result<f64, String> { eval_expr_with_raw(dep, raw, visiting) };
    let result = parse_expression(expr, &mut resolver);
    visiting.pop();
    result
}

// ---------- 数值求解器 ----------

#[derive(Debug, Clone, Default)]
pub struct SolveReport {
    pub converged: bool,
    pub iterations: usize,
    pub max_residual: f64,
    pub updated: Vec<Uuid>,
}

#[derive(Clone, Copy)]
enum VarKind {
    Line,
    Circle,
    Arc,
    Polyline(usize),
    Point,
}

struct VarEntity {
    uuid: Uuid,
    kind: VarKind,
    offset: usize,
    len: usize,
    original: Geometry,
}

fn variable_len(geometry: &Geometry) -> Option<(VarKind, usize)> {
    match geometry {
        Geometry::Line(_) => Some((VarKind::Line, 4)),
        Geometry::Circle(_) => Some((VarKind::Circle, 3)),
        Geometry::Arc(_) => Some((VarKind::Arc, 5)),
        Geometry::Polyline(polyline) => Some((
            VarKind::Polyline(polyline.points.len()),
            polyline.points.len() * 2,
        )),
        Geometry::Point(_) => Some((VarKind::Point, 2)),
        _ => None,
    }
}

fn initial_vars(geometry: &Geometry) -> Option<Vec<f64>> {
    match geometry {
        Geometry::Line(seg) => Some(vec![seg.start.x, seg.start.y, seg.end.x, seg.end.y]),
        Geometry::Circle(c) => Some(vec![c.center().x, c.center().y, c.radius()]),
        Geometry::Arc(a) => Some(vec![
            a.center().x,
            a.center().y,
            a.radius(),
            a.start_angle(),
            a.sweep_angle(),
        ]),
        Geometry::Polyline(p) => {
            let mut out = Vec::with_capacity(p.points.len() * 2);
            for point in &p.points {
                out.push(point.x);
                out.push(point.y);
            }
            Some(out)
        }
        Geometry::Point(p) => Some(vec![p.x, p.y]),
        _ => None,
    }
}

fn reconstruct(var: &VarEntity, q: &[f64]) -> Option<Geometry> {
    let vals = &q[var.offset..var.offset + var.len];
    match var.kind {
        VarKind::Line => Some(Geometry::Line(Segment::new(
            pt(vals[0], vals[1]),
            pt(vals[2], vals[3]),
        ))),
        VarKind::Circle => Circle::new(pt(vals[0], vals[1]), vals[2])
            .ok()
            .map(Geometry::Circle),
        VarKind::Arc => Arc::new(pt(vals[0], vals[1]), vals[2], vals[3], vals[4])
            .ok()
            .map(Geometry::Arc),
        VarKind::Polyline(count) => {
            let mut points = Vec::with_capacity(count);
            for i in 0..count {
                points.push(pt(vals[i * 2], vals[i * 2 + 1]));
            }
            if points.len() < 2 {
                return None;
            }
            let closed = match &var.original {
                Geometry::Polyline(p) => p.closed,
                _ => false,
            };
            Some(Geometry::Polyline(Polyline::new(points, closed)))
        }
        VarKind::Point => Some(Geometry::Point(pt(vals[0], vals[1]))),
    }
}

fn valid_q(vars: &[VarEntity], q: &[f64]) -> bool {
    if q.iter().any(|v| !v.is_finite()) {
        return false;
    }
    for var in vars {
        let vals = &q[var.offset..var.offset + var.len];
        match var.kind {
            VarKind::Circle => {
                if vals[2] <= 1e-6 {
                    return false;
                }
            }
            VarKind::Line => {
                let dx = vals[2] - vals[0];
                let dy = vals[3] - vals[1];
                if dx.hypot(dy) < 1e-6 {
                    return false;
                }
            }
            VarKind::Arc => {
                if vals[2] <= 1e-6 || vals[4].abs() < 1e-6 || vals[4].abs() > TAU + 1e-6 {
                    return false;
                }
            }
            VarKind::Polyline(_) | VarKind::Point => {}
        }
    }
    true
}

fn find_var(vars: &[VarEntity], uuid: Uuid) -> Option<&VarEntity> {
    vars.iter().find(|v| v.uuid == uuid)
}

fn point_from_q(vars: &[VarEntity], q: &[f64], pref: PointRef) -> Option<Point2> {
    let var = find_var(vars, pref.entity)?;
    let v = &q[var.offset..var.offset + var.len];
    match (var.kind, pref.part) {
        (VarKind::Line, PointPart::Start) => Some(pt(v[0], v[1])),
        (VarKind::Line, PointPart::End) => Some(pt(v[2], v[3])),
        (VarKind::Line, PointPart::Center) => Some(pt((v[0] + v[2]) * 0.5, (v[1] + v[3]) * 0.5)),
        (VarKind::Circle, PointPart::Center) => Some(pt(v[0], v[1])),
        (VarKind::Arc, PointPart::Center) => Some(pt(v[0], v[1])),
        (VarKind::Arc, PointPart::Start) => {
            Some(pt(v[0] + v[2] * v[3].cos(), v[1] + v[2] * v[3].sin()))
        }
        (VarKind::Arc, PointPart::End) => {
            let a = v[3] + v[4];
            Some(pt(v[0] + v[2] * a.cos(), v[1] + v[2] * a.sin()))
        }
        (VarKind::Polyline(count), PointPart::Vertex(i)) if i < count => {
            Some(pt(v[i * 2], v[i * 2 + 1]))
        }
        (VarKind::Polyline(_), PointPart::Start) => Some(pt(v[0], v[1])),
        (VarKind::Polyline(count), PointPart::End) if count > 0 => {
            Some(pt(v[(count - 1) * 2], v[(count - 1) * 2 + 1]))
        }
        (VarKind::Point, _) => Some(pt(v[0], v[1])),
        _ => None,
    }
}

fn line_endpoints(vars: &[VarEntity], q: &[f64], uuid: Uuid) -> Option<(Point2, Point2)> {
    let var = find_var(vars, uuid)?;
    if !matches!(var.kind, VarKind::Line) {
        return None;
    }
    let v = &q[var.offset..var.offset + 4];
    Some((pt(v[0], v[1]), pt(v[2], v[3])))
}

fn circle_like(vars: &[VarEntity], q: &[f64], uuid: Uuid) -> Option<(Point2, f64)> {
    let var = find_var(vars, uuid)?;
    let v = &q[var.offset..var.offset + var.len];
    match var.kind {
        VarKind::Circle | VarKind::Arc => Some((pt(v[0], v[1]), v[2])),
        _ => None,
    }
}

fn angle_between_lines(a: (Point2, Point2), b: (Point2, Point2)) -> Option<f64> {
    let d1 = a.1 - a.0;
    let d2 = b.1 - b.0;
    let l1 = d1.norm();
    let l2 = d2.norm();
    if l1 <= 1e-12 || l2 <= 1e-12 {
        return None;
    }
    let cos = (dot(d1, d2) / (l1 * l2)).clamp(-1.0, 1.0);
    Some(cos.acos())
}

fn residuals(
    vars: &[VarEntity],
    q: &[f64],
    constraints: &[Constraint],
    values: &[Option<f64>],
) -> Vec<f64> {
    let mut out = Vec::new();
    for (index, constraint) in constraints.iter().enumerate() {
        let value = values.get(index).copied().flatten();
        match &constraint.kind {
            ConstraintKind::Horizontal { entity } => {
                let r = line_endpoints(vars, q, *entity)
                    .map(|(a, b)| b.y - a.y)
                    .unwrap_or(0.0);
                out.push(r);
            }
            ConstraintKind::Vertical { entity } => {
                let r = line_endpoints(vars, q, *entity)
                    .map(|(a, b)| b.x - a.x)
                    .unwrap_or(0.0);
                out.push(r);
            }
            ConstraintKind::Parallel { a, b } => {
                let r = match (line_endpoints(vars, q, *a), line_endpoints(vars, q, *b)) {
                    (Some(la), Some(lb)) => {
                        let d1 = la.1 - la.0;
                        let d2 = lb.1 - lb.0;
                        let n1 = d1.norm();
                        let n2 = d2.norm();
                        if n1 <= 1e-12 || n2 <= 1e-12 {
                            0.0
                        } else {
                            cross(d1 / n1, d2 / n2) * 10.0
                        }
                    }
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::Perpendicular { a, b } => {
                let r = match (line_endpoints(vars, q, *a), line_endpoints(vars, q, *b)) {
                    (Some(la), Some(lb)) => {
                        let d1 = la.1 - la.0;
                        let d2 = lb.1 - lb.0;
                        let n1 = d1.norm();
                        let n2 = d2.norm();
                        if n1 <= 1e-12 || n2 <= 1e-12 {
                            0.0
                        } else {
                            dot(d1 / n1, d2 / n2) * 10.0
                        }
                    }
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::Collinear { a, b } => {
                if let (Some(la), Some(lb)) =
                    (line_endpoints(vars, q, *a), line_endpoints(vars, q, *b))
                {
                    let d = la.1 - la.0;
                    let len = d.norm();
                    if len <= 1e-12 {
                        out.push(0.0);
                        out.push(0.0);
                    } else {
                        let unit = d / len;
                        out.push(cross(unit, lb.0 - la.0));
                        out.push(cross(unit, lb.1 - la.0));
                    }
                } else {
                    out.push(0.0);
                    out.push(0.0);
                }
            }
            ConstraintKind::Concentric { a, b } => {
                if let (Some((ca, _)), Some((cb, _))) =
                    (circle_like(vars, q, *a), circle_like(vars, q, *b))
                {
                    out.push(ca.x - cb.x);
                    out.push(ca.y - cb.y);
                } else {
                    out.push(0.0);
                    out.push(0.0);
                }
            }
            ConstraintKind::Equal { a, b } => {
                let r = if let (Some(la), Some(lb)) =
                    (line_endpoints(vars, q, *a), line_endpoints(vars, q, *b))
                {
                    distance(la.0, la.1) - distance(lb.0, lb.1)
                } else if let (Some((_, ra)), Some((_, rb))) =
                    (circle_like(vars, q, *a), circle_like(vars, q, *b))
                {
                    ra - rb
                } else {
                    0.0
                };
                out.push(r);
            }
            ConstraintKind::Tangent { a, b } => {
                let tangent_line_circle = |line: (Point2, Point2), center: Point2, radius: f64| {
                    let d = line.1 - line.0;
                    let len = d.norm();
                    if len <= 1e-12 {
                        0.0
                    } else {
                        (cross(d, center - line.0) / len).abs() - radius
                    }
                };
                let r = if let (Some(line), Some((center, radius))) =
                    (line_endpoints(vars, q, *a), circle_like(vars, q, *b))
                {
                    tangent_line_circle(line, center, radius)
                } else if let (Some((center, radius)), Some(line)) =
                    (circle_like(vars, q, *a), line_endpoints(vars, q, *b))
                {
                    tangent_line_circle(line, center, radius)
                } else if let (Some((c1, r1)), Some((c2, r2))) =
                    (circle_like(vars, q, *a), circle_like(vars, q, *b))
                {
                    let dist = distance(c1, c2);
                    let external = dist - (r1 + r2);
                    let internal = dist - (r1 - r2).abs();
                    if external.abs() <= internal.abs() {
                        external
                    } else {
                        internal
                    }
                } else {
                    0.0
                };
                out.push(r);
            }
            ConstraintKind::Coincident { a, b } => {
                if let (Some(pa), Some(pb)) = (point_from_q(vars, q, *a), point_from_q(vars, q, *b))
                {
                    out.push(pa.x - pb.x);
                    out.push(pa.y - pb.y);
                } else {
                    out.push(0.0);
                    out.push(0.0);
                }
            }
            ConstraintKind::Distance { a, b } => {
                let r = match (point_from_q(vars, q, *a), point_from_q(vars, q, *b), value) {
                    (Some(pa), Some(pb), Some(v)) => distance(pa, pb) - v,
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::HorizontalDistance { a, b } => {
                let r = match (point_from_q(vars, q, *a), point_from_q(vars, q, *b), value) {
                    (Some(pa), Some(pb), Some(v)) => (pb.x - pa.x).abs() - v,
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::VerticalDistance { a, b } => {
                let r = match (point_from_q(vars, q, *a), point_from_q(vars, q, *b), value) {
                    (Some(pa), Some(pb), Some(v)) => (pb.y - pa.y).abs() - v,
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::Radius { entity } => {
                let r = match (circle_like(vars, q, *entity), value) {
                    (Some((_, radius)), Some(v)) => radius - v,
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::Diameter { entity } => {
                let r = match (circle_like(vars, q, *entity), value) {
                    (Some((_, radius)), Some(v)) => 2.0 * radius - v,
                    _ => 0.0,
                };
                out.push(r);
            }
            ConstraintKind::Angle { a, b } => {
                let r = match (
                    line_endpoints(vars, q, *a),
                    line_endpoints(vars, q, *b),
                    value,
                ) {
                    (Some(la), Some(lb), Some(v)) => {
                        let Some(angle) = angle_between_lines(la, lb) else {
                            out.push(0.0);
                            continue;
                        };
                        (angle - v.to_radians()) * 10.0
                    }
                    _ => 0.0,
                };
                out.push(r);
            }
        }
    }
    out
}

fn norm_sq(values: &[f64]) -> f64 {
    values.iter().map(|v| v * v).sum()
}

fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let mut pivot = col;
        for row in col + 1..n {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < 1e-14 {
            return None;
        }
        if pivot != col {
            a.swap(pivot, col);
            b.swap(pivot, col);
        }
        let diag = a[col][col];
        let pivot_row = a[col].clone();
        for row in col + 1..n {
            let factor = a[row][col] / diag;
            if factor == 0.0 {
                continue;
            }
            for (k, pivot_val) in pivot_row.iter().enumerate().skip(col) {
                a[row][k] -= factor * pivot_val;
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let mut sum = b[row];
        for col in row + 1..n {
            sum -= a[row][col] * x[col];
        }
        x[row] = sum / a[row][row];
    }
    Some(x)
}

/// 对几何集合应用约束求解；成功求解后写回 `geometries` 中被修改的几何。
pub fn solve_constraints(
    geometries: &mut BTreeMap<Uuid, Geometry>,
    constraints: &[Constraint],
    parameters: &[Parameter],
) -> SolveReport {
    let mut report = SolveReport::default();
    if constraints.is_empty() {
        report.converged = true;
        return report;
    }
    let values: Vec<Option<f64>> = constraints
        .iter()
        .map(|constraint| {
            if constraint.kind.is_dimensional() {
                constraint
                    .expression
                    .as_deref()
                    .and_then(|expr| evaluate_expression(expr, parameters).ok())
            } else {
                Some(0.0)
            }
        })
        .collect();
    let mut referenced: Vec<Uuid> = Vec::new();
    for constraint in constraints {
        let mut add = |uuid: Uuid| {
            if !referenced.contains(&uuid) {
                referenced.push(uuid);
            }
        };
        match &constraint.kind {
            ConstraintKind::Horizontal { entity }
            | ConstraintKind::Vertical { entity }
            | ConstraintKind::Radius { entity }
            | ConstraintKind::Diameter { entity } => add(*entity),
            ConstraintKind::Parallel { a, b }
            | ConstraintKind::Perpendicular { a, b }
            | ConstraintKind::Collinear { a, b }
            | ConstraintKind::Concentric { a, b }
            | ConstraintKind::Equal { a, b }
            | ConstraintKind::Tangent { a, b }
            | ConstraintKind::Angle { a, b } => {
                add(*a);
                add(*b);
            }
            ConstraintKind::Coincident { a, b }
            | ConstraintKind::Distance { a, b }
            | ConstraintKind::HorizontalDistance { a, b }
            | ConstraintKind::VerticalDistance { a, b } => {
                add(a.entity);
                add(b.entity);
            }
        }
    }
    referenced.sort_unstable();
    let mut vars: Vec<VarEntity> = Vec::new();
    let mut q: Vec<f64> = Vec::new();
    for uuid in &referenced {
        let Some(geometry) = geometries.get(uuid) else {
            continue;
        };
        let Some((kind, len)) = variable_len(geometry) else {
            continue;
        };
        let Some(initial) = initial_vars(geometry) else {
            continue;
        };
        let offset = q.len();
        q.extend(initial);
        vars.push(VarEntity {
            uuid: *uuid,
            kind,
            offset,
            len,
            original: geometry.clone(),
        });
    }
    if vars.is_empty() {
        report.converged = true;
        return report;
    }
    let n = q.len();
    let mut r = residuals(&vars, &q, constraints, &values);
    if r.is_empty() {
        report.converged = true;
        return report;
    }
    let mut cost = norm_sq(&r);
    let mut max_residual = r.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let tolerance = 1e-5;
    let mut lambda = 1e-4_f64;
    let mut converged = max_residual <= tolerance;
    let mut iterations = 0usize;
    if !converged {
        for iter in 1..=120usize {
            iterations = iter;
            let m = r.len();
            let mut jac = vec![vec![0.0_f64; n]; m];
            for j in 0..n {
                let h = 1e-6 * (1.0 + q[j].abs());
                let saved = q[j];
                q[j] = saved + h;
                let r_plus = residuals(&vars, &q, constraints, &values);
                q[j] = saved;
                for i in 0..m {
                    jac[i][j] = (r_plus[i] - r[i]) / h;
                }
            }
            let mut jtj = vec![vec![0.0_f64; n]; n];
            let mut jtr = vec![0.0_f64; n];
            for i in 0..m {
                for a in 0..n {
                    let ja = jac[i][a];
                    if ja == 0.0 {
                        continue;
                    }
                    jtr[a] += ja * r[i];
                    for b in 0..n {
                        jtj[a][b] += ja * jac[i][b];
                    }
                }
            }
            let mut accepted = false;
            for _ in 0..12 {
                let mut lhs = jtj.clone();
                for a in 0..n {
                    lhs[a][a] += lambda * jtj[a][a].max(1e-6) + lambda * 1e-9;
                }
                let rhs: Vec<f64> = jtr.iter().map(|g| -g).collect();
                let Some(delta) = solve_linear(lhs, rhs) else {
                    lambda *= 10.0;
                    continue;
                };
                let candidate: Vec<f64> = q.iter().zip(delta.iter()).map(|(v, d)| v + d).collect();
                if !valid_q(&vars, &candidate) {
                    lambda *= 10.0;
                    continue;
                }
                let r_new = residuals(&vars, &candidate, constraints, &values);
                let cost_new = norm_sq(&r_new);
                if cost_new < cost {
                    q = candidate;
                    r = r_new;
                    cost = cost_new;
                    lambda = (lambda * 0.3).max(1e-12);
                    accepted = true;
                    break;
                }
                lambda *= 10.0;
            }
            max_residual = r.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            if max_residual <= tolerance {
                converged = true;
                break;
            }
            if !accepted {
                break;
            }
        }
    }
    report.converged = converged;
    report.iterations = iterations;
    report.max_residual = max_residual;
    for var in &vars {
        let Some(geometry) = reconstruct(var, &q) else {
            continue;
        };
        if geometry.validate().is_err() {
            continue;
        }
        if geometry != var.original {
            geometries.insert(var.uuid, geometry);
            report.updated.push(var.uuid);
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(uuid: Uuid, x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
        let _ = uuid;
        Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
    }

    fn line_pts(geometries: &BTreeMap<Uuid, Geometry>, uuid: Uuid) -> (Point2, Point2) {
        match geometries[&uuid] {
            Geometry::Line(seg) => (seg.start, seg.end),
            _ => panic!("expected line"),
        }
    }

    #[test]
    fn expression_parser_and_parameter_cycles() {
        let params = vec![
            Parameter {
                name: "w".into(),
                expression: "10".into(),
            },
            Parameter {
                name: "h".into(),
                expression: "w * 2 + sqrt(16)".into(),
            },
        ];
        let evaluated = evaluate_parameters(&params).unwrap();
        assert!((evaluated["h"] - 24.0).abs() < 1e-9);
        assert!((evaluate_expression("h/2 - abs(-1)", &params).unwrap() - 11.0).abs() < 1e-9);
        let cycle = vec![
            Parameter {
                name: "a".into(),
                expression: "b+1".into(),
            },
            Parameter {
                name: "b".into(),
                expression: "a+1".into(),
            },
        ];
        assert!(evaluate_parameters(&cycle).is_err());
    }

    #[test]
    fn solves_horizontal_parallel_and_coincident() {
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let mut geoms = BTreeMap::new();
        geoms.insert(a, line(a, 0.0, 0.0, 10.0, 1.0));
        geoms.insert(b, line(b, 10.5, 0.5, 20.0, 3.0));
        let constraints = vec![
            Constraint::geometric(ConstraintKind::Horizontal { entity: a }),
            Constraint::geometric(ConstraintKind::Parallel { a, b }),
            Constraint::geometric(ConstraintKind::Coincident {
                a: PointRef {
                    entity: a,
                    part: PointPart::End,
                },
                b: PointRef {
                    entity: b,
                    part: PointPart::Start,
                },
            }),
        ];
        let report = solve_constraints(&mut geoms, &constraints, &[]);
        assert!(report.converged, "residual {}", report.max_residual);
        let (a1, a2) = line_pts(&geoms, a);
        let (b1, b2) = line_pts(&geoms, b);
        assert!((a2.y - a1.y).abs() < 1e-4);
        assert!(distance(a2, b1) < 1e-4);
        assert!((b2.y - b1.y).abs() < 1e-4);
    }

    #[test]
    fn solves_dimension_and_radius_with_parameters() {
        let a = Uuid::now_v7();
        let circle = Uuid::now_v7();
        let mut geoms = BTreeMap::new();
        geoms.insert(a, line(a, 0.0, 0.0, 10.0, 0.0));
        geoms.insert(
            circle,
            Geometry::Circle(Circle::new(pt(0.0, 0.0), 5.0).unwrap()),
        );
        let params = vec![Parameter {
            name: "len".into(),
            expression: "12.5".into(),
        }];
        let constraints = vec![
            Constraint::dimensional(
                ConstraintKind::Distance {
                    a: PointRef {
                        entity: a,
                        part: PointPart::Start,
                    },
                    b: PointRef {
                        entity: a,
                        part: PointPart::End,
                    },
                },
                "len",
            ),
            Constraint::dimensional(ConstraintKind::Radius { entity: circle }, "8"),
        ];
        let report = solve_constraints(&mut geoms, &constraints, &params);
        assert!(report.converged, "residual {}", report.max_residual);
        let (a1, a2) = line_pts(&geoms, a);
        assert!((distance(a1, a2) - 12.5).abs() < 1e-4);
        match geoms[&circle] {
            Geometry::Circle(c) => assert!((c.radius() - 8.0).abs() < 1e-4),
            _ => panic!("expected circle"),
        }
    }

    #[test]
    fn solves_angle_and_tangent() {
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let c = Uuid::now_v7();
        let mut geoms = BTreeMap::new();
        geoms.insert(a, line(a, 0.0, 0.0, 10.0, 0.0));
        geoms.insert(b, line(b, 0.0, 0.0, 8.0, 6.0));
        geoms.insert(c, Geometry::Circle(Circle::new(pt(5.0, 7.0), 2.0).unwrap()));
        let constraints = vec![
            Constraint::geometric(ConstraintKind::Horizontal { entity: a }),
            Constraint::dimensional(ConstraintKind::Angle { a, b }, "60"),
            Constraint::geometric(ConstraintKind::Tangent { a, b: c }),
        ];
        let report = solve_constraints(&mut geoms, &constraints, &[]);
        assert!(report.converged, "residual {}", report.max_residual);
        let (b1, b2) = line_pts(&geoms, b);
        let angle = angle_between_lines((pt(0.0, 0.0), pt(10.0, 0.0)), (b1, b2)).unwrap();
        assert!((angle.to_degrees() - 60.0).abs() < 0.1);
    }
}
