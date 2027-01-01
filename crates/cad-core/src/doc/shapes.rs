//! 样条曲线与多重引线实体。

use crate::error::DocumentError;
use crate::geom::{Aabb, Point2, Segment, Transform2, pt, vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 样条曲线：按 Catmull-Rom 插值通过所有拟合点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spline {
    pub points: Vec<Point2>,
    pub closed: bool,
}

impl Spline {
    pub fn new(points: Vec<Point2>, closed: bool) -> Self {
        Self { points, closed }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.points.len() < 2 {
            return Err(DocumentError::InvalidAnnotation(
                "spline needs at least 2 points",
            ));
        }
        if self
            .points
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite()))
        {
            return Err(DocumentError::NonFiniteGeometry);
        }
        Ok(())
    }

    /// 采样为折线点（每段固定采样数）。
    pub fn sampled_points(&self, steps_per_span: usize) -> Vec<Point2> {
        let n = self.points.len();
        if n < 2 {
            return self.points.clone();
        }
        let steps = steps_per_span.max(2);
        let mut out: Vec<Point2> = Vec::new();
        if self.closed && n > 2 {
            for i in 0..n {
                let p0 = self.points[(i + n - 1) % n];
                let p1 = self.points[i];
                let p2 = self.points[(i + 1) % n];
                let p3 = self.points[(i + 2) % n];
                for k in 0..steps {
                    let t = k as f64 / steps as f64;
                    out.push(catmull_rom(p0, p1, p2, p3, t));
                }
            }
        } else {
            for i in 0..n - 1 {
                let p0 = if i == 0 {
                    self.points[0]
                } else {
                    self.points[i - 1]
                };
                let p1 = self.points[i];
                let p2 = self.points[i + 1];
                let p3 = if i + 2 < n {
                    self.points[i + 2]
                } else {
                    self.points[n - 1]
                };
                for k in 0..steps {
                    let t = k as f64 / steps as f64;
                    out.push(catmull_rom(p0, p1, p2, p3, t));
                }
            }
            out.push(self.points[n - 1]);
        }
        out
    }

    pub fn segments(&self, steps_per_span: usize) -> Vec<Segment> {
        let sampled = self.sampled_points(steps_per_span);
        let mut segs = Vec::new();
        for w in sampled.windows(2) {
            segs.push(Segment::new(w[0], w[1]));
        }
        if self.closed && self.points.len() > 2 {
            if let (Some(first), Some(last)) = (sampled.first(), sampled.last()) {
                segs.push(Segment::new(*last, *first));
            }
        }
        segs
    }

    pub fn bounding_box(&self) -> Option<Aabb> {
        Aabb::from_points(self.sampled_points(8))
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        self.segments(12)
            .iter()
            .map(|seg| seg.distance_to_point(p))
            .fold(f64::INFINITY, f64::min)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        transform.similarity()?;
        Some(Self {
            points: self
                .points
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
            closed: self.closed,
        })
    }
}

fn catmull_rom(p0: Point2, p1: Point2, p2: Point2, p3: Point2, t: f64) -> Point2 {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1.x)
            + (-p0.x + p2.x) * t
            + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2
            + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3);
    let y = 0.5
        * ((2.0 * p1.y)
            + (-p0.y + p2.y) * t
            + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
            + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
    pt(x, y)
}

/// 多重引线：`points[0]` 为箭头尖端，后续为引线折点，文字锚定在最后一点附近。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leader {
    pub points: Vec<Point2>,
    pub text: String,
    pub text_height: f64,
    /// 箭头大小；0 表示按字高自动推导。
    #[serde(default)]
    pub arrow_size: f64,
}

impl Leader {
    pub fn new(points: Vec<Point2>, text: impl Into<String>, text_height: f64) -> Self {
        Self {
            points,
            text: text.into(),
            text_height,
            arrow_size: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.points.len() < 2 {
            return Err(DocumentError::InvalidAnnotation(
                "leader needs at least 2 points",
            ));
        }
        if self
            .points
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite()))
        {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.text_height.is_finite() && self.text_height > 0.0) {
            return Err(DocumentError::InvalidAnnotation(
                "leader text height must be positive",
            ));
        }
        if !self.arrow_size.is_finite() || self.arrow_size < 0.0 {
            return Err(DocumentError::InvalidAnnotation(
                "leader arrow size must be non-negative",
            ));
        }
        // 允许空文字：DXF LEADER 通常不携带文字，注释由关联的 MTEXT 单独导入。
        Ok(())
    }

    pub fn text_anchor(&self) -> Point2 {
        let last = *self.points.last().unwrap_or(&pt(0.0, 0.0));
        pt(
            last.x + self.text_height * 0.5,
            last.y + self.text_height * 0.65,
        )
    }

    pub fn arrow_size(&self) -> f64 {
        if self.arrow_size > 0.0 {
            self.arrow_size
        } else {
            (self.text_height * 0.4).max(1e-6)
        }
    }

    /// 组成线段：引线折线 + 首端箭头两翼。
    pub fn segments(&self) -> Vec<(Point2, Point2)> {
        let mut out: Vec<(Point2, Point2)> = self.points.windows(2).map(|w| (w[0], w[1])).collect();
        if self.points.len() >= 2 {
            let tip = self.points[0];
            let next = self.points[1];
            let dir = tip - next;
            let len = dir.x.hypot(dir.y);
            if len > 1e-12 {
                let u = vec2(dir.x / len, dir.y / len);
                let perp = vec2(-u.y, u.x);
                let size = self.arrow_size();
                let back = tip - u * size;
                let wing = size * 0.28;
                out.push((tip, back + perp * wing));
                out.push((tip, back - perp * wing));
            }
        }
        out
    }

    pub fn bounding_box(&self) -> Aabb {
        let mut points: Vec<Point2> = self.points.clone();
        for (a, b) in self.segments() {
            points.push(a);
            points.push(b);
        }
        let anchor = self.text_anchor();
        let width = self.text.chars().count() as f64
            * if self.text.is_ascii() { 0.62 } else { 1.0 }
            * self.text_height;
        let half_w = width * 0.5;
        let half_h = self.text_height * 0.65;
        points.push(pt(anchor.x - half_w, anchor.y - half_h));
        points.push(pt(anchor.x + half_w, anchor.y + half_h));
        points.push(anchor);
        Aabb::from_points(points).unwrap_or_else(|| Aabb::from_extents(anchor, anchor))
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        let mut best = self
            .segments()
            .iter()
            .map(|(a, b)| Segment::new(*a, *b).distance_to_point(p))
            .fold(f64::INFINITY, f64::min);
        let anchor = self.text_anchor();
        let width = self.text.chars().count() as f64
            * if self.text.is_ascii() { 0.62 } else { 1.0 }
            * self.text_height;
        let half_w = width * 0.5;
        let half_h = self.text_height * 0.65;
        let dx = (p.x - anchor.x).abs() - half_w;
        let dy = (p.y - anchor.y).abs() - half_h;
        let d = dx.max(0.0).hypot(dy.max(0.0));
        best = best.min(d);
        best
    }

    pub fn grips(&self) -> Vec<Point2> {
        self.points.clone()
    }

    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Self> {
        if grip >= self.points.len() || !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        let mut points = self.points.clone();
        points[grip] = target;
        Some(Self {
            points,
            text: self.text.clone(),
            text_height: self.text_height,
            arrow_size: self.arrow_size,
        })
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let points = self
            .points
            .iter()
            .map(|&p| transform.transform_point(p))
            .collect::<Vec<_>>();
        let leader = Self {
            points,
            text: self.text.clone(),
            text_height: self.text_height * sim.scale,
            arrow_size: if self.arrow_size > 0.0 {
                self.arrow_size * sim.scale
            } else {
                0.0
            },
        };
        leader.validate().ok()?;
        Some(leader)
    }
}

/// 表格：以 `origin` 为左下角、按逆时针排列 `rows × cols` 个单元格（第 0 行为顶行）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub origin: Point2,
    pub rotation: f64,
    pub rows: usize,
    pub cols: usize,
    pub row_height: f64,
    pub col_width: f64,
    pub text_height: f64,
    pub cells: Vec<String>,
}

impl Table {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !(self.origin.x.is_finite() && self.origin.y.is_finite() && self.rotation.is_finite()) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if self.rows == 0 || self.cols == 0 || self.rows.saturating_mul(self.cols) > 10_000 {
            return Err(DocumentError::InvalidAnnotation("invalid table size"));
        }
        if self.cells.len() != self.rows * self.cols {
            return Err(DocumentError::InvalidAnnotation(
                "table cells count mismatch",
            ));
        }
        if !(self.row_height.is_finite()
            && self.row_height > 0.0
            && self.col_width.is_finite()
            && self.col_width > 0.0
            && self.text_height.is_finite()
            && self.text_height > 0.0)
        {
            return Err(DocumentError::InvalidAnnotation(
                "table dimensions must be positive",
            ));
        }
        Ok(())
    }

    pub fn total_width(&self) -> f64 {
        self.cols as f64 * self.col_width
    }

    pub fn total_height(&self) -> f64 {
        self.rows as f64 * self.row_height
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        self.cells
            .get(row * self.cols + col)
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    pub fn local_to_world(&self, local: Point2) -> Point2 {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        pt(
            self.origin.x + cos_r * local.x - sin_r * local.y,
            self.origin.y + sin_r * local.x + cos_r * local.y,
        )
    }

    pub fn world_to_local(&self, world: Point2) -> Point2 {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let dx = world.x - self.origin.x;
        let dy = world.y - self.origin.y;
        pt(cos_r * dx + sin_r * dy, -sin_r * dx + cos_r * dy)
    }

    /// 单元格中心（世界坐标）。
    pub fn cell_center(&self, row: usize, col: usize) -> Point2 {
        let x = (col as f64 + 0.5) * self.col_width;
        let y = (self.rows as f64 - row as f64 - 0.5) * self.row_height;
        self.local_to_world(pt(x, y))
    }

    pub fn segments(&self) -> Vec<Segment> {
        let w = self.total_width();
        let h = self.total_height();
        let mut out = Vec::new();
        for c in 0..=self.cols {
            let x = c as f64 * self.col_width;
            out.push(Segment::new(
                self.local_to_world(pt(x, 0.0)),
                self.local_to_world(pt(x, h)),
            ));
        }
        for r in 0..=self.rows {
            let y = r as f64 * self.row_height;
            out.push(Segment::new(
                self.local_to_world(pt(0.0, y)),
                self.local_to_world(pt(w, y)),
            ));
        }
        out
    }

    pub fn bounding_box(&self) -> Aabb {
        let w = self.total_width();
        let h = self.total_height();
        let corners = [
            self.local_to_world(pt(0.0, 0.0)),
            self.local_to_world(pt(w, 0.0)),
            self.local_to_world(pt(w, h)),
            self.local_to_world(pt(0.0, h)),
        ];
        Aabb::from_points(corners).expect("table corners are finite")
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        let mut best = self
            .segments()
            .iter()
            .map(|seg| seg.distance_to_point(p))
            .fold(f64::INFINITY, f64::min);
        for row in 0..self.rows {
            for col in 0..self.cols {
                let content = self.cell(row, col);
                if content.is_empty() {
                    continue;
                }
                let center = self.cell_center(row, col);
                let width = content.chars().count() as f64
                    * if content.is_ascii() { 0.62 } else { 1.0 }
                    * self.text_height;
                let dx = (p.x - center.x).abs() - width * 0.5;
                let dy = (p.y - center.y).abs() - self.text_height * 0.65;
                let d = dx.max(0.0).hypot(dy.max(0.0));
                best = best.min(d);
            }
        }
        best
    }

    pub fn grips(&self) -> Vec<Point2> {
        vec![
            self.origin,
            self.local_to_world(pt(self.total_width(), 0.0)),
            self.local_to_world(pt(0.0, self.total_height())),
        ]
    }

    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Self> {
        if !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        let mut table = self.clone();
        match grip {
            0 => {
                let delta = target - self.origin;
                table.origin = target;
                let _ = delta;
            }
            1 => {
                let local = self.world_to_local(target);
                let width = local.x;
                if width <= 1e-9 {
                    return None;
                }
                table.col_width = width / self.cols as f64;
            }
            2 => {
                let local = self.world_to_local(target);
                let height = local.y;
                if height <= 1e-9 {
                    return None;
                }
                table.row_height = height / self.rows as f64;
            }
            _ => return None,
        }
        table.validate().ok()?;
        Some(table)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let dir = vec2(self.rotation.cos(), self.rotation.sin());
        let mapped = transform.transform_vector(dir);
        Some(Self {
            origin: transform.transform_point(self.origin),
            rotation: mapped.y.atan2(mapped.x),
            rows: self.rows,
            cols: self.cols,
            row_height: self.row_height * sim.scale,
            col_width: self.col_width * sim.scale,
            text_height: self.text_height * sim.scale,
            cells: self.cells.clone(),
        })
    }
}

/// 孤岛检测模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IslandMode {
    /// 普通：识别所有内部闭合边界，嵌套孤岛按奇偶交替填充。
    #[default]
    Normal,
    /// 外部：仅将最外层孤岛作为孔洞，忽略嵌套孤岛。
    Outer,
    /// 忽略：不扣除任何孤岛。
    Ignore,
}

impl IslandMode {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Outer, Self::Ignore];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "普通（全部孤岛）",
            Self::Outer => "外部（仅最外层孤岛）",
            Self::Ignore => "忽略孤岛",
        }
    }
}

/// 填充图案持久化侧车记录（按实体 UUID 关联，存放在文档元数据中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HatchPatternRecord {
    pub entity: Uuid,
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub islands: Vec<Vec<Point2>>,
    #[serde(default)]
    pub island_mode: IslandMode,
}

/// PDF 底图页码持久化侧车记录（按实体 UUID 关联）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfUnderlayPageRecord {
    pub entity: Uuid,
    pub page: u32,
}

/// 图案填充（单一边界多边形，支持命名图案库、平行线/交叉线与孤岛检测）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hatch {
    pub boundary: Vec<Point2>,
    /// 填充线角度（弧度）。
    pub angle: f64,
    /// 填充线间距（世界单位）。
    pub spacing: f64,
    /// 是否绘制交叉双向线（传统平行线模式）。
    pub double: bool,
    /// 命名图案（空字符串表示传统平行线/交叉线模式）。
    #[serde(skip)]
    pub pattern: String,
    /// 检测到的内部孤岛边界多边形。
    #[serde(skip)]
    pub islands: Vec<Vec<Point2>>,
    /// 孤岛检测模式。
    #[serde(skip)]
    pub island_mode: IslandMode,
}

impl Hatch {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.boundary.len() < 3 {
            return Err(DocumentError::InvalidAnnotation(
                "hatch boundary needs at least 3 points",
            ));
        }
        if self
            .boundary
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite()))
        {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !self.angle.is_finite() {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.spacing.is_finite() && self.spacing > 0.0) {
            return Err(DocumentError::InvalidAnnotation(
                "hatch spacing must be positive",
            ));
        }
        if self.pattern.chars().any(|c| c.is_control()) || self.pattern.len() > 64 {
            return Err(DocumentError::InvalidAnnotation(
                "hatch pattern name is invalid",
            ));
        }
        for island in &self.islands {
            if island.len() < 3 {
                return Err(DocumentError::InvalidAnnotation(
                    "hatch island boundary needs at least 3 points",
                ));
            }
            if island.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
                return Err(DocumentError::NonFiniteGeometry);
            }
        }
        Ok(())
    }

    /// 是否为实心填充（约定图案名为 `SOLID`，渲染器按多边形填充绘制）。
    pub fn is_solid_fill(&self) -> bool {
        self.pattern.trim().eq_ignore_ascii_case("SOLID")
    }

    /// 参与填充/挖孔的孤岛（按孤岛模式筛选；Outer 模式忽略嵌套在其它孤岛内的孤岛）。
    pub fn active_islands(&self) -> Vec<&[Point2]> {
        self.effective_islands()
    }

    /// 根据孤岛模式筛选参与挖孔的孤岛（Outer 模式忽略嵌套在其它孤岛内的孤岛）。
    fn effective_islands(&self) -> Vec<&[Point2]> {
        if self.island_mode == IslandMode::Ignore {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (index, island) in self.islands.iter().enumerate() {
            if island.len() < 3 {
                continue;
            }
            if self.island_mode == IslandMode::Outer {
                let nested = self.islands.iter().enumerate().any(|(other_index, other)| {
                    other_index != index && other.len() >= 3 && point_in_polygon(island[0], other)
                });
                if nested {
                    continue;
                }
            }
            out.push(island.as_slice());
        }
        out
    }

    pub fn boundary_segments(&self) -> Vec<Segment> {
        let n = self.boundary.len();
        (0..n)
            .map(|i| Segment::new(self.boundary[i], self.boundary[(i + 1) % n]))
            .collect()
    }

    pub fn segments(&self) -> Vec<Segment> {
        let pattern = self.pattern.trim();
        if self.is_solid_fill() {
            // 实心填充由渲染器 / PDF 按多边形面填充，不生成填充线
            return Vec::new();
        }
        if !pattern.is_empty() {
            if let Some(families) = pattern_families(pattern, self.angle, self.spacing) {
                let mut out = Vec::new();
                let islands: Vec<&[Point2]> = self.effective_islands();
                for (angle, spacing, phase) in families {
                    out.extend(hatch_lines_masked(
                        &self.boundary,
                        &islands,
                        self.island_mode,
                        angle,
                        spacing,
                        phase,
                    ));
                }
                return out;
            }
        }
        let islands: Vec<&[Point2]> = self.effective_islands();
        let mut out = hatch_lines_masked(
            &self.boundary,
            &islands,
            self.island_mode,
            self.angle,
            self.spacing,
            0.0,
        );
        if self.double {
            out.extend(hatch_lines_masked(
                &self.boundary,
                &islands,
                self.island_mode,
                self.angle + std::f64::consts::FRAC_PI_2,
                self.spacing,
                0.0,
            ));
        }
        out
    }

    pub fn bounding_box(&self) -> Option<Aabb> {
        Aabb::from_points(self.boundary.iter().copied())
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        let mut best = self
            .segments()
            .iter()
            .map(|seg| seg.distance_to_point(p))
            .fold(f64::INFINITY, f64::min);
        for seg in self.boundary_segments() {
            best = best.min(seg.distance_to_point(p));
        }
        best
    }

    pub fn grips(&self) -> Vec<Point2> {
        self.boundary.clone()
    }

    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Self> {
        if grip >= self.boundary.len() || !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        let mut hatch = self.clone();
        hatch.boundary[grip] = target;
        hatch.validate().ok()?;
        Some(hatch)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let dir = vec2(self.angle.cos(), self.angle.sin());
        let mapped = transform.transform_vector(dir);
        Some(Self {
            boundary: self
                .boundary
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
            angle: mapped.y.atan2(mapped.x),
            spacing: self.spacing * sim.scale,
            double: self.double,
            pattern: self.pattern.clone(),
            islands: self
                .islands
                .iter()
                .map(|island| {
                    island
                        .iter()
                        .map(|&p| transform.transform_point(p))
                        .collect()
                })
                .collect(),
            island_mode: self.island_mode,
        })
    }
}

/// 内置命名图案库：返回 (绝对角度, 行距, 垂向相位) 的线族列表。
/// `pattern` 不区分大小写；未知名称返回 `None`（调用方回退到传统平行线模式）。
fn pattern_families(pattern: &str, base_angle: f64, spacing: f64) -> Option<Vec<(f64, f64, f64)>> {
    let name = pattern.trim().to_ascii_uppercase();
    // (角度偏移(°), 行距倍率, 垂向相位倍率)
    let specs: &[(f64, f64, f64)] = match name.as_str() {
        "ANSI31" => &[(45.0, 1.0, 0.0)],
        "ANSI32" => &[(45.0, 1.0, 0.0), (45.0, 1.0, 0.2)],
        "ANSI33" => &[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0)],
        "ANSI37" => &[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0)],
        "ANSI38" => &[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0), (45.0, 1.0, 0.25)],
        "CROSS" => &[(0.0, 1.0, 0.0), (90.0, 1.0, 0.0)],
        "NET" => &[(0.0, 0.5, 0.0), (90.0, 0.5, 0.0)],
        "HONEYCOMB" | "HEX" => &[(0.0, 1.0, 0.0), (60.0, 1.0, 0.0), (120.0, 1.0, 0.0)],
        "TRIPLE" => &[(0.0, 1.0, 0.0), (60.0, 1.0, 0.0), (120.0, 1.0, 0.0)],
        "DIAGONAL" => &[(45.0, 1.0, 0.0), (-45.0, 1.0, 0.0)],
        "VERTICAL" => &[(90.0, 1.0, 0.0)],
        "HORIZONTAL" => &[(0.0, 1.0, 0.0)],
        _ => return None,
    };
    Some(
        specs
            .iter()
            .map(|&(offset_deg, ratio, phase)| {
                (
                    base_angle + offset_deg.to_radians(),
                    spacing * ratio,
                    spacing * phase,
                )
            })
            .collect(),
    )
}

/// 点是否在多边形内（射线法，供填充孤岛检测等复用）。
pub fn point_in_polygon(point: Point2, polygon: &[Point2]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[j];
        let cross = (a.y > point.y) != (b.y > point.y);
        if cross {
            let x = a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if point.x < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// 从候选闭合多边形中筛选完全位于外边界内部、且不与外边界重合的孤岛。
pub fn detect_hatch_islands(outer: &[Point2], candidates: &[Vec<Point2>]) -> Vec<Vec<Point2>> {
    if outer.len() < 3 {
        return Vec::new();
    }
    let same_polygon = |polygon: &[Point2]| -> bool {
        polygon.len() == outer.len()
            && polygon
                .iter()
                .zip(outer.iter())
                .all(|(a, b)| (a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9)
    };
    let mut out = Vec::new();
    for candidate in candidates {
        if candidate.len() < 3 || same_polygon(candidate) {
            continue;
        }
        let inside = candidate
            .iter()
            .all(|&point| point_in_polygon(point, outer));
        if inside {
            out.push(candidate.clone());
        }
    }
    out
}

/// 计算扫描线 y 与多边形的交点 x 列表（已排序）。
fn scanline_xs(rotated: &[Point2], y: f64) -> Vec<f64> {
    let n = rotated.len();
    let mut xs = Vec::new();
    for i in 0..n {
        let a = rotated[i];
        let b = rotated[(i + 1) % n];
        let crosses = (a.y <= y && b.y > y) || (b.y <= y && a.y > y);
        if crosses {
            let t = (y - a.y) / (b.y - a.y);
            xs.push(a.x + (b.x - a.x) * t);
        }
    }
    xs.sort_by(f64::total_cmp);
    xs
}

fn pair_xs(xs: &[f64]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < xs.len() {
        let x0 = xs[i];
        let x1 = xs[i + 1];
        if x1 - x0 > 1e-12 {
            out.push((x0, x1));
        }
        i += 2;
    }
    out
}

/// 从外边界区间中扣除孔洞区间。
fn subtract_intervals(outer: Vec<(f64, f64)>, holes: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut current = outer;
    for &(h0, h1) in holes {
        let mut next = Vec::new();
        for &(a, b) in &current {
            if h1 <= a || h0 >= b {
                next.push((a, b));
                continue;
            }
            if h0 > a + 1e-12 {
                next.push((a, h0));
            }
            if h1 < b - 1e-12 {
                next.push((h1, b));
            }
        }
        current = next;
    }
    current
}

fn rotate_polygon(polygon: &[Point2], sin_a: f64, cos_a: f64) -> Vec<Point2> {
    polygon
        .iter()
        .map(|&p| pt(cos_a * p.x + sin_a * p.y, -sin_a * p.x + cos_a * p.y))
        .collect()
}

/// 生成带孤岛裁剪的平行填充线。
fn hatch_lines_masked(
    boundary: &[Point2],
    islands: &[&[Point2]],
    island_mode: IslandMode,
    angle: f64,
    spacing: f64,
    phase: f64,
) -> Vec<Segment> {
    let n = boundary.len();
    if n < 3 || !spacing.is_finite() || spacing <= 0.0 {
        return Vec::new();
    }
    let (sin_a, cos_a) = angle.sin_cos();
    let rotated = rotate_polygon(boundary, sin_a, cos_a);
    let Some(bbox) = Aabb::from_points(rotated.iter().copied()) else {
        return Vec::new();
    };
    let rotated_islands: Vec<Vec<Point2>> = islands
        .iter()
        .filter(|island| island.len() >= 3)
        .map(|island| rotate_polygon(island, sin_a, cos_a))
        .collect();
    let k_start = ((bbox.min.y - phase) / spacing).ceil() as i64;
    let k_end = ((bbox.max.y - phase) / spacing).floor() as i64;
    if k_end < k_start || k_end - k_start > 5000 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for k in k_start..=k_end {
        let y = k as f64 * spacing + phase;
        if y <= bbox.min.y + 1e-9 || y >= bbox.max.y - 1e-9 {
            continue;
        }
        let intervals = match island_mode {
            IslandMode::Normal => {
                // 合并外边界与所有孤岛的穿越点，按奇偶规则处理嵌套孤岛
                let mut xs = scanline_xs(&rotated, y);
                for island in &rotated_islands {
                    xs.extend(scanline_xs(island, y));
                }
                xs.sort_by(f64::total_cmp);
                pair_xs(&xs)
            }
            IslandMode::Ignore => pair_xs(&scanline_xs(&rotated, y)),
            IslandMode::Outer => {
                let outer = pair_xs(&scanline_xs(&rotated, y));
                if rotated_islands.is_empty() {
                    outer
                } else {
                    let mut hole_intervals = Vec::new();
                    for island in &rotated_islands {
                        hole_intervals.extend(pair_xs(&scanline_xs(island, y)));
                    }
                    subtract_intervals(outer, &hole_intervals)
                }
            }
        };
        for (x0, x1) in intervals {
            let world0 = pt(cos_a * x0 - sin_a * y, sin_a * x0 + cos_a * y);
            let world1 = pt(cos_a * x1 - sin_a * y, sin_a * x1 + cos_a * y);
            out.push(Segment::new(world0, world1));
        }
    }
    out
}

/// 光栅图像参照（PNG/JPEG 等，渲染时从磁盘读取）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub path: String,
    /// 左下角插入点。
    pub insertion: Point2,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    /// 不透明度 0..=1。
    pub opacity: f32,
    /// PDF 底图页码（0 起）；普通光栅图像为 `None`。运行时持久化到 manifest。
    #[serde(skip)]
    pub pdf_page: Option<u32>,
}

impl Image {
    /// 是否为 PDF 底图参照（按扩展名或页码字段判断）。
    pub fn is_pdf_underlay(&self) -> bool {
        self.pdf_page.is_some()
            || std::path::Path::new(&self.path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    }

    /// PDF 底图页码（0 起，普通图像视为 0）。
    pub fn pdf_page_index(&self) -> u32 {
        self.pdf_page.unwrap_or(0)
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.path.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "image path must not be empty",
            ));
        }
        if !(self.insertion.x.is_finite()
            && self.insertion.y.is_finite()
            && self.rotation.is_finite())
        {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.width.is_finite()
            && self.width > 0.0
            && self.height.is_finite()
            && self.height > 0.0)
        {
            return Err(DocumentError::InvalidAnnotation(
                "image size must be positive",
            ));
        }
        if !(self.opacity.is_finite() && (0.0..=1.0).contains(&self.opacity)) {
            return Err(DocumentError::InvalidAnnotation(
                "image opacity must be within [0, 1]",
            ));
        }
        Ok(())
    }

    pub fn local_to_world(&self, local: Point2) -> Point2 {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        pt(
            self.insertion.x + cos_r * local.x - sin_r * local.y,
            self.insertion.y + sin_r * local.x + cos_r * local.y,
        )
    }

    pub fn world_to_local(&self, world: Point2) -> Point2 {
        let (sin_r, cos_r) = self.rotation.sin_cos();
        let dx = world.x - self.insertion.x;
        let dy = world.y - self.insertion.y;
        pt(cos_r * dx + sin_r * dy, -sin_r * dx + cos_r * dy)
    }

    /// 四角：左下、右下、右上、左上。
    pub fn corners(&self) -> [Point2; 4] {
        [
            self.insertion,
            self.local_to_world(pt(self.width, 0.0)),
            self.local_to_world(pt(self.width, self.height)),
            self.local_to_world(pt(0.0, self.height)),
        ]
    }

    pub fn outline_segments(&self) -> Vec<Segment> {
        let c = self.corners();
        vec![
            Segment::new(c[0], c[1]),
            Segment::new(c[1], c[2]),
            Segment::new(c[2], c[3]),
            Segment::new(c[3], c[0]),
        ]
    }

    pub fn bounding_box(&self) -> Aabb {
        Aabb::from_points(self.corners()).expect("image corners are finite")
    }

    pub fn distance_to_point(&self, p: Point2) -> f64 {
        self.outline_segments()
            .iter()
            .map(|seg| seg.distance_to_point(p))
            .fold(f64::INFINITY, f64::min)
    }

    pub fn grips(&self) -> Vec<Point2> {
        self.corners().to_vec()
    }

    pub fn move_grip(&self, grip: usize, target: Point2) -> Option<Self> {
        if !(target.x.is_finite() && target.y.is_finite()) {
            return None;
        }
        let mut image = self.clone();
        match grip {
            0 => image.insertion = target,
            1 => {
                let local = self.world_to_local(target);
                if local.x <= 1e-9 {
                    return None;
                }
                image.width = local.x;
            }
            2 => {
                let local = self.world_to_local(target);
                let dx = local.x;
                let dy = local.y;
                if dx <= 1e-9 || dy <= 1e-9 {
                    return None;
                }
                image.width = dx;
                image.height = dy;
            }
            3 => {
                let local = self.world_to_local(target);
                if local.y <= 1e-9 {
                    return None;
                }
                image.height = local.y;
            }
            _ => return None,
        }
        image.validate().ok()?;
        Some(image)
    }

    pub fn transformed(&self, transform: &Transform2) -> Option<Self> {
        let sim = transform.similarity()?;
        let dir = vec2(self.rotation.cos(), self.rotation.sin());
        let mapped = transform.transform_vector(dir);
        Some(Self {
            path: self.path.clone(),
            insertion: transform.transform_point(self.insertion),
            width: self.width * sim.scale,
            height: self.height * sim.scale,
            rotation: mapped.y.atan2(mapped.x),
            opacity: self.opacity,
            pdf_page: self.pdf_page,
        })
    }
}
