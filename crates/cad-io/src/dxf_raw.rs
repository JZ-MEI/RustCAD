//! 原始 DXF 组码扫描：解析 `dxf` crate 不支持的实体（HATCH）与 R12 无子类标记的 DIMENSION，
//! 以及圆弧段（bulge）与 NURBS 采样等几何辅助。

use cad_core::{Point2, pt};
use std::collections::HashMap;

/// 原始实体公共属性（从组码直接读取）。
#[derive(Debug, Default, Clone)]
pub(crate) struct RawCommon {
    pub layer: String,
    pub handle: String,
    pub linetype: String,
    pub color_index: Option<i16>,
    pub color_true: Option<[u8; 3]>,
    pub lineweight: Option<i32>,
    pub transparency: Option<i32>,
    pub paper_space: bool,
}

/// 单个原始实体记录（`0` 组码类型 + 其余组码序列）。
#[derive(Debug, Clone)]
pub(crate) struct RawEntityRecord {
    pub pairs: Vec<(i32, String)>,
}

impl RawEntityRecord {
    /// 提取实体公共属性（图层、句柄、颜色、线型、线宽、透明度等）。
    pub fn common(&self) -> RawCommon {
        let mut common = RawCommon::default();
        let mut seen: Vec<i32> = Vec::new();
        for (code, value) in &self.pairs {
            if seen.contains(code) {
                continue;
            }
            let trimmed = value.trim();
            match code {
                5 => {
                    common.handle = trimmed.to_ascii_uppercase();
                    seen.push(*code);
                }
                6 => {
                    common.linetype = trimmed.to_string();
                    seen.push(*code);
                }
                8 => {
                    common.layer = trimmed.to_string();
                    seen.push(*code);
                }
                62 => {
                    common.color_index = trimmed.parse::<i16>().ok();
                    seen.push(*code);
                }
                67 => {
                    common.paper_space = trimmed.parse::<i32>().map(|v| v != 0).unwrap_or(false);
                    seen.push(*code);
                }
                370 => {
                    common.lineweight = trimmed.parse::<i32>().ok();
                    seen.push(*code);
                }
                420 => {
                    if let Ok(rgb) = trimmed.parse::<i32>() {
                        let v = rgb as u32 & 0x00FF_FFFF;
                        common.color_true = Some([
                            ((v >> 16) & 0xFF) as u8,
                            ((v >> 8) & 0xFF) as u8,
                            (v & 0xFF) as u8,
                        ]);
                    }
                    seen.push(*code);
                }
                440 => {
                    common.transparency = trimmed.parse::<i32>().ok();
                    seen.push(*code);
                }
                _ => {}
            }
        }
        common
    }

    pub fn first(&self, code: i32) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, v)| v.as_str())
    }

    pub fn f64(&self, code: i32) -> Option<f64> {
        self.first(code)?.trim().parse::<f64>().ok()
    }

    pub fn i32(&self, code: i32) -> Option<i32> {
        self.first(code)?.trim().parse::<i32>().ok()
    }

    pub fn point(&self, x_code: i32) -> Option<Point2> {
        let x = self.f64(x_code)?;
        let y = self.f64(x_code + 10)?;
        (x.is_finite() && y.is_finite()).then_some(pt(x, y))
    }

    /// 解析 MLEADER 原始组码：提取各引线折线（`304 LEADER_LINE{` … `305 }`）与文字内容。
    pub fn parse_mleader(&self) -> RawMLeaderData {
        let mut data = RawMLeaderData::default();
        let pairs = &self.pairs;
        let mut in_context = false;
        let mut in_leader = false;
        let mut in_line = false;
        let mut current: Vec<Point2> = Vec::new();
        let mut pending_x: Option<f64> = None;
        let mut pending_context_x: Option<f64> = None;
        for (code, value) in pairs {
            let trimmed = value.trim();
            match *code {
                300 => {
                    if value.contains("CONTEXT_DATA") {
                        in_context = true;
                    }
                }
                301 => {
                    if trimmed == "}" {
                        in_context = false;
                    }
                }
                302 => {
                    if value.contains("LEADER") {
                        in_leader = true;
                    }
                }
                303 => {
                    if trimmed == "}" {
                        in_leader = false;
                    }
                }
                304 => {
                    if value.contains("LEADER_LINE") {
                        in_line = true;
                        current.clear();
                        pending_x = None;
                    } else if in_context && !in_leader && !in_line {
                        let content = value.trim();
                        if !content.is_empty() {
                            if !data.text.is_empty() {
                                data.text.push('\n');
                            }
                            data.text.push_str(content);
                        }
                    }
                }
                305 => {
                    if trimmed == "}" {
                        in_line = false;
                        pending_x = None;
                        if current.len() >= 2 {
                            data.lines.push(std::mem::take(&mut current));
                        } else {
                            current.clear();
                        }
                    }
                }
                40 if in_context && !in_leader && !in_line => {
                    if let Ok(v) = trimmed.parse::<f64>() {
                        if v.is_finite() && v > 0.0 {
                            data.text_height = Some(v);
                        }
                    }
                }
                10 => {
                    if in_line {
                        pending_x = trimmed.parse::<f64>().ok();
                    } else if in_context && !in_leader {
                        pending_context_x = trimmed.parse::<f64>().ok();
                    }
                }
                20 => {
                    if in_line {
                        if let (Some(x), Ok(y)) = (pending_x.take(), trimmed.parse::<f64>()) {
                            if x.is_finite() && y.is_finite() {
                                current.push(pt(x, y));
                            }
                        }
                    } else if in_context && !in_leader {
                        if let (Some(x), Ok(y)) = (pending_context_x.take(), trimmed.parse::<f64>())
                        {
                            if data.text_position.is_none() && x.is_finite() && y.is_finite() {
                                data.text_position = Some(pt(x, y));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        data
    }

    pub fn table_block_name(&self) -> Option<String> {
        let name = self.first(2)?.trim();
        (!name.is_empty()).then_some(name.to_string())
    }

    /// 解析 HATCH 实体的图案、角度与边界环（已完成 bulge / 圆弧边的离散化）。
    pub fn parse_hatch(&self) -> Option<RawHatchData> {
        let pairs = &self.pairs;
        let mut i = 0usize;
        let mut pattern = String::new();
        let mut solid = false;
        let mut extrusion = [0.0f64, 0.0, 1.0];
        let mut elevation = 0.0f64;
        for (code, value) in pairs {
            match *code {
                210 => {
                    if let Ok(v) = value.trim().parse::<f64>() {
                        extrusion[0] = v;
                    }
                }
                220 => {
                    if let Ok(v) = value.trim().parse::<f64>() {
                        extrusion[1] = v;
                    }
                }
                230 => {
                    if let Ok(v) = value.trim().parse::<f64>() {
                        extrusion[2] = v;
                    }
                }
                30 => {
                    if let Ok(v) = value.trim().parse::<f64>() {
                        elevation = v;
                    }
                }
                _ => {}
            }
        }
        while i < pairs.len() && pairs[i].0 != 91 {
            match pairs[i].0 {
                2 => pattern = pairs[i].1.trim().to_string(),
                70 => {
                    solid = pairs[i]
                        .1
                        .trim()
                        .parse::<i32>()
                        .map(|v| v & 1 != 0)
                        .unwrap_or(false);
                }
                210 => {
                    if let Ok(v) = pairs[i].1.trim().parse::<f64>() {
                        extrusion[0] = v;
                    }
                }
                220 => {
                    if let Ok(v) = pairs[i].1.trim().parse::<f64>() {
                        extrusion[1] = v;
                    }
                }
                230 => {
                    if let Ok(v) = pairs[i].1.trim().parse::<f64>() {
                        extrusion[2] = v;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let path_count = if i < pairs.len() {
            let count = pairs[i].1.trim().parse::<usize>().unwrap_or(0);
            i += 1;
            count
        } else {
            0
        };
        let mut loops: Vec<RawHatchLoop> = Vec::new();
        for _ in 0..path_count.min(512) {
            while i < pairs.len() && pairs[i].0 != 92 && !is_post_path_code(pairs[i].0) {
                i += 1;
            }
            if i >= pairs.len() || pairs[i].0 != 92 {
                break;
            }
            let flags = pairs[i].1.trim().parse::<i32>().unwrap_or(0);
            i += 1;
            let points = if flags & 2 != 0 {
                parse_polyline_path(pairs, &mut i)
            } else {
                parse_edge_path(pairs, &mut i)
            };
            if flags & 8 == 0 && points.len() >= 3 {
                let mut points = points;
                if let (Some(first), Some(last)) = (points.first().copied(), points.last().copied())
                {
                    if (first.x - last.x).abs() <= 1e-9 && (first.y - last.y).abs() <= 1e-9 {
                        points.pop();
                    }
                }
                if points.len() >= 3 {
                    loops.push(RawHatchLoop { flags, points });
                }
            }
        }
        // 跳过边界路径后的顶层字段：样式 / 图案定义 / 种子点 / 渐变数据
        let mut style = 0i32;
        let mut angle_deg = 0.0f64;
        let mut scale = 1.0f64;
        let mut double = false;
        let mut lines: Vec<RawPatternLine> = Vec::new();
        while i < pairs.len() {
            let code = pairs[i].0;
            match code {
                75 => {
                    style = pairs[i].1.trim().parse::<i32>().unwrap_or(0);
                    i += 1;
                }
                52 => {
                    angle_deg = pairs[i].1.trim().parse::<f64>().unwrap_or(0.0);
                    i += 1;
                }
                41 => {
                    scale = pairs[i].1.trim().parse::<f64>().unwrap_or(1.0);
                    i += 1;
                }
                77 => {
                    double = pairs[i]
                        .1
                        .trim()
                        .parse::<i32>()
                        .map(|v| v != 0)
                        .unwrap_or(false);
                    i += 1;
                }
                78 => {
                    i += 1;
                    let mut current: Option<RawPatternLine> = None;
                    while i < pairs.len() {
                        let c = pairs[i].0;
                        if matches!(c, 91 | 92 | 75 | 76 | 98 | 450 | 47) {
                            break;
                        }
                        match c {
                            53 => {
                                if let Some(line) = current.take() {
                                    lines.push(line);
                                }
                                current = Some(RawPatternLine {
                                    angle_deg: pairs[i].1.trim().parse::<f64>().unwrap_or(0.0),
                                    offset: (0.0, 0.0),
                                });
                            }
                            45 => {
                                if let Some(line) = current.as_mut() {
                                    line.offset.0 = pairs[i].1.trim().parse().unwrap_or(0.0);
                                }
                            }
                            46 => {
                                if let Some(line) = current.as_mut() {
                                    line.offset.1 = pairs[i].1.trim().parse().unwrap_or(0.0);
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    if let Some(line) = current.take() {
                        lines.push(line);
                    }
                }
                _ => i += 1,
            }
        }
        Some(RawHatchData {
            pattern,
            solid,
            style,
            angle_deg,
            scale,
            double,
            lines,
            loops,
            extrusion,
            elevation,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RawPatternLine {
    pub angle_deg: f64,
    pub offset: (f64, f64),
}

#[derive(Debug, Clone)]
pub(crate) struct RawHatchLoop {
    pub flags: i32,
    pub points: Vec<Point2>,
}

#[derive(Debug, Clone)]
pub(crate) struct RawHatchData {
    pub pattern: String,
    pub solid: bool,
    pub style: i32,
    pub angle_deg: f64,
    pub scale: f64,
    pub double: bool,
    pub lines: Vec<RawPatternLine>,
    pub loops: Vec<RawHatchLoop>,
    pub extrusion: [f64; 3],
    pub elevation: f64,
}

fn is_post_path_code(code: i32) -> bool {
    matches!(code, 75 | 76 | 52 | 41 | 77 | 78 | 47 | 98 | 450)
}

fn push_unique(points: &mut Vec<Point2>, p: Point2) {
    if !(p.x.is_finite() && p.y.is_finite()) {
        return;
    }
    if let Some(last) = points.last() {
        if (last.x - p.x).abs() <= 1e-9 && (last.y - p.y).abs() <= 1e-9 {
            return;
        }
    }
    points.push(p);
}

fn parse_polyline_path(pairs: &[(i32, String)], i: &mut usize) -> Vec<Point2> {
    let mut closed = true;
    let mut vertices: Vec<(f64, f64, f64)> = Vec::new();
    while *i < pairs.len() {
        let code = pairs[*i].0;
        if code == 92 || is_post_path_code(code) {
            break;
        }
        match code {
            73 => {
                closed = pairs[*i]
                    .1
                    .trim()
                    .parse::<i32>()
                    .map(|v| v != 0)
                    .unwrap_or(true);
            }
            10 => {
                let x = pairs[*i].1.trim().parse::<f64>().unwrap_or(f64::NAN);
                vertices.push((x, f64::NAN, 0.0));
            }
            20 => {
                let y = pairs[*i].1.trim().parse::<f64>().unwrap_or(f64::NAN);
                if let Some(last) = vertices.last_mut() {
                    last.1 = y;
                }
            }
            42 => {
                let bulge = pairs[*i].1.trim().parse::<f64>().unwrap_or(0.0);
                if let Some(last) = vertices.last_mut() {
                    last.2 = bulge;
                }
            }
            _ => {}
        }
        *i += 1;
    }
    let verts: Vec<(Point2, f64)> = vertices
        .into_iter()
        .filter(|(x, y, _)| x.is_finite() && y.is_finite())
        .map(|(x, y, bulge)| (pt(x, y), bulge))
        .collect();
    tessellate_polyline(&verts, closed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
    Line,
    Arc,
    EllipseArc,
    Spline,
}

impl From<i32> for EdgeKind {
    fn from(value: i32) -> Self {
        match value {
            2 => Self::Arc,
            3 => Self::EllipseArc,
            4 => Self::Spline,
            _ => Self::Line,
        }
    }
}

fn parse_edge_path(pairs: &[(i32, String)], i: &mut usize) -> Vec<Point2> {
    let mut edges: Vec<(EdgeKind, Vec<(i32, String)>)> = Vec::new();
    while *i < pairs.len() {
        let code = pairs[*i].0;
        if code == 92 || is_post_path_code(code) {
            break;
        }
        if code == 72 {
            let kind = EdgeKind::from(pairs[*i].1.trim().parse::<i32>().unwrap_or(1));
            *i += 1;
            let mut data: Vec<(i32, String)> = Vec::new();
            while *i < pairs.len() {
                let c = pairs[*i].0;
                if c == 72 || c == 92 || is_post_path_code(c) {
                    break;
                }
                data.push(pairs[*i].clone());
                *i += 1;
            }
            edges.push((kind, data));
        } else {
            *i += 1;
        }
    }
    let mut points: Vec<Point2> = Vec::new();
    for (kind, data) in edges {
        let edge_points = sample_edge(kind, &data);
        for p in edge_points {
            push_unique(&mut points, p);
        }
    }
    points
}

fn data_f64(data: &[(i32, String)], code: i32) -> Option<f64> {
    data.iter()
        .find(|(c, _)| *c == code)
        .and_then(|(_, v)| v.trim().parse::<f64>().ok())
}

fn data_i32(data: &[(i32, String)], code: i32) -> Option<i32> {
    data.iter()
        .find(|(c, _)| *c == code)
        .and_then(|(_, v)| v.trim().parse::<i32>().ok())
}

fn data_point(data: &[(i32, String)], x_code: i32) -> Option<Point2> {
    let x = data_f64(data, x_code)?;
    let y = data_f64(data, x_code + 10)?;
    (x.is_finite() && y.is_finite()).then_some(pt(x, y))
}

fn sample_edge(kind: EdgeKind, data: &[(i32, String)]) -> Vec<Point2> {
    match kind {
        EdgeKind::Line => {
            let mut out = Vec::new();
            if let Some(start) = data_point(data, 10) {
                out.push(start);
            }
            if let Some(end) = data_point(data, 11) {
                out.push(end);
            }
            out
        }
        EdgeKind::Arc => {
            let Some(center) = data_point(data, 10) else {
                return Vec::new();
            };
            let radius = data_f64(data, 40).unwrap_or(0.0);
            if !(radius.is_finite() && radius > 0.0) {
                return Vec::new();
            }
            let start = data_f64(data, 50).unwrap_or(0.0).to_radians();
            let end = data_f64(data, 51).unwrap_or(360.0).to_radians();
            let ccw = data_i32(data, 73).unwrap_or(1) != 0;
            let sweep = if ccw {
                (end - start).rem_euclid(std::f64::consts::TAU)
            } else {
                -(start - end).rem_euclid(std::f64::consts::TAU)
            };
            let sweep = if sweep.abs() < 1e-9 {
                if ccw {
                    std::f64::consts::TAU
                } else {
                    -std::f64::consts::TAU
                }
            } else {
                sweep
            };
            let steps =
                ((sweep.abs() / (std::f64::consts::PI / 12.0)).ceil() as usize).clamp(2, 128);
            (0..=steps)
                .map(|k| {
                    let a = start + sweep * (k as f64 / steps as f64);
                    pt(center.x + radius * a.cos(), center.y + radius * a.sin())
                })
                .collect()
        }
        EdgeKind::EllipseArc => {
            let Some(center) = data_point(data, 10) else {
                return Vec::new();
            };
            let Some(major_end) = data_point(data, 11) else {
                return Vec::new();
            };
            let major = cad_core::vec2(major_end.x - center.x, major_end.y - center.y);
            let ratio = data_f64(data, 40).unwrap_or(1.0);
            if !(ratio.is_finite() && ratio > 0.0) {
                return Vec::new();
            }
            let minor = cad_core::vec2(-major.y * ratio, major.x * ratio);
            let start = data_f64(data, 50).unwrap_or(0.0).to_radians();
            let end = data_f64(data, 51).unwrap_or(360.0).to_radians();
            let ccw = data_i32(data, 73).unwrap_or(1) != 0;
            let sweep = if ccw {
                (end - start).rem_euclid(std::f64::consts::TAU)
            } else {
                -(start - end).rem_euclid(std::f64::consts::TAU)
            };
            let sweep = if sweep.abs() < 1e-9 {
                if ccw {
                    std::f64::consts::TAU
                } else {
                    -std::f64::consts::TAU
                }
            } else {
                sweep
            };
            let steps =
                ((sweep.abs() / (std::f64::consts::PI / 12.0)).ceil() as usize).clamp(2, 128);
            (0..=steps)
                .map(|k| {
                    let t = start + sweep * (k as f64 / steps as f64);
                    pt(
                        center.x + major.x * t.cos() + minor.x * t.sin(),
                        center.y + major.y * t.cos() + minor.y * t.sin(),
                    )
                })
                .collect()
        }
        EdgeKind::Spline => {
            let degree = data_i32(data, 94).unwrap_or(3).clamp(1, 10) as usize;
            let control = collect_points(data, 10);
            let knots: Vec<f64> = data
                .iter()
                .filter(|(c, _)| *c == 40)
                .filter_map(|(_, v)| v.trim().parse::<f64>().ok())
                .collect();
            let weights: Vec<f64> = data
                .iter()
                .filter(|(c, _)| *c == 42)
                .filter_map(|(_, v)| v.trim().parse::<f64>().ok())
                .collect();
            if control.len() >= 2 {
                sample_bspline(degree, &control, &knots, &weights, 8)
            } else {
                collect_points(data, 11)
            }
        }
    }
}

fn collect_points(pairs: &[(i32, String)], x_code: i32) -> Vec<Point2> {
    let mut out = Vec::new();
    let mut current_x: Option<f64> = None;
    for (code, value) in pairs {
        if *code == x_code {
            current_x = value.trim().parse::<f64>().ok();
        } else if *code == x_code + 10 {
            if let (Some(x), Ok(y)) = (current_x.take(), value.trim().parse::<f64>()) {
                if x.is_finite() && y.is_finite() {
                    out.push(pt(x, y));
                }
            }
        }
    }
    out
}

/// 把带 bulge 的多段线顶点展开为点列（圆弧段按约 15° 步长离散）。
pub(crate) fn tessellate_polyline(vertices: &[(Point2, f64)], closed: bool) -> Vec<Point2> {
    if vertices.is_empty() {
        return Vec::new();
    }
    let n = vertices.len();
    let mut out: Vec<Point2> = Vec::new();
    push_unique(&mut out, vertices[0].0);
    let segment_count = if closed { n } else { n.saturating_sub(1) };
    for idx in 0..segment_count {
        let (p1, bulge) = vertices[idx];
        let p2 = vertices[(idx + 1) % n].0;
        if !bulge.is_finite() || bulge.abs() <= 1e-9 {
            push_unique(&mut out, p2);
            continue;
        }
        let dx = p2.x - p1.x;
        let dy = p2.y - p1.y;
        let chord = dx.hypot(dy);
        if chord <= 1e-12 {
            continue;
        }
        let theta = 4.0 * bulge.atan();
        let half_tan = (theta / 2.0).tan();
        let offset = if half_tan.abs() < 1e-12 {
            0.0
        } else {
            (chord / 2.0) / half_tan
        };
        let nx = -dy / chord;
        let ny = dx / chord;
        let cx = (p1.x + p2.x) / 2.0 + nx * offset;
        let cy = (p1.y + p2.y) / 2.0 + ny * offset;
        let radius = ((p1.x - cx).powi(2) + (p1.y - cy).powi(2)).sqrt();
        if !(radius.is_finite() && radius > 0.0) {
            push_unique(&mut out, p2);
            continue;
        }
        let start_angle = (p1.y - cy).atan2(p1.x - cx);
        let steps = ((theta.abs() / (std::f64::consts::PI / 12.0)).ceil() as usize).clamp(2, 96);
        for k in 1..=steps {
            if k == steps {
                push_unique(&mut out, p2);
            } else {
                let angle = start_angle + theta * (k as f64 / steps as f64);
                push_unique(
                    &mut out,
                    pt(cx + radius * angle.cos(), cy + radius * angle.sin()),
                );
            }
        }
    }
    out
}

/// 非有理/有理 B 样条（NURBS）采样：de Boor 算法，每跨默认采样若干点。
pub(crate) fn sample_bspline(
    degree: usize,
    control: &[Point2],
    knots: &[f64],
    weights: &[f64],
    per_span: usize,
) -> Vec<Point2> {
    let n = control.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![control[0]];
    }
    let p = degree.min(n - 1);
    let required = n + p + 1;
    if knots.len() < required || knots.iter().any(|k| !k.is_finite()) {
        return control.to_vec();
    }
    let u0 = knots[p];
    let u1 = knots[n];
    if !(u1.is_finite() && u0.is_finite() && u1 > u0 + 1e-12) {
        return control.to_vec();
    }
    let mut interior = 0usize;
    let mut last = f64::NAN;
    for &k in &knots[p + 1..n] {
        if k > u0 + 1e-12 && k < u1 - 1e-12 && (last.is_nan() || (k - last).abs() > 1e-12) {
            interior += 1;
            last = k;
        }
    }
    let spans = interior + 1;
    let total = (spans * per_span.max(2)).clamp(2, 1024);
    let homogeneous: Vec<[f64; 3]> = control
        .iter()
        .enumerate()
        .map(|(index, c)| {
            let w = weights
                .get(index)
                .copied()
                .filter(|w| w.is_finite() && *w > 0.0)
                .unwrap_or(1.0);
            [c.x * w, c.y * w, w]
        })
        .collect();
    let mut out = Vec::with_capacity(total + 1);
    for index in 0..=total {
        let u = u0 + (u1 - u0) * (index as f64 / total as f64);
        let value = eval_de_boor(p, knots, &homogeneous, u);
        if value[2].abs() > 1e-12 {
            let point = pt(value[0] / value[2], value[1] / value[2]);
            if point.x.is_finite() && point.y.is_finite() {
                push_unique(&mut out, point);
            }
        }
    }
    if out.len() < 2 {
        return control.to_vec();
    }
    out
}

fn eval_de_boor(p: usize, knots: &[f64], homogeneous: &[[f64; 3]], u: f64) -> [f64; 3] {
    let n = homogeneous.len();
    let u_clamped = u.clamp(knots[p], knots[n]);
    let mut k = p;
    while k + 1 < n && knots[k + 1] <= u_clamped {
        k += 1;
    }
    if k >= n {
        k = n - 1;
    }
    let mut d: Vec<[f64; 3]> = (0..=p).map(|j| homogeneous[k + j - p]).collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = j + k - p;
            let denom = knots[i + p + 1 - r] - knots[i];
            let alpha = if denom.abs() < 1e-15 {
                0.0
            } else {
                (u_clamped - knots[i]) / denom
            };
            let prev = d[j - 1];
            let curr = d[j];
            d[j] = [
                (1.0 - alpha) * prev[0] + alpha * curr[0],
                (1.0 - alpha) * prev[1] + alpha * curr[1],
                (1.0 - alpha) * prev[2] + alpha * curr[2],
            ];
        }
    }
    d[p]
}

/// 图层表扩展信息（dxf crate 未暴露的冻结/锁定/透明度/真彩色字段）。
#[derive(Debug, Clone, Default)]
pub(crate) struct RawLayerExtra {
    pub frozen: bool,
    pub locked: bool,
    pub transparency: Option<i32>,
    pub true_color: Option<[u8; 3]>,
}

/// DIMSTYLE 表原始记录（按标准 DXF 组码读取）。
#[derive(Debug, Clone)]
pub(crate) struct RawDimStyle {
    pub name: String,
    pub scale_factor: Option<f64>,
    pub arrow_size: Option<f64>,
    pub extension_offset: Option<f64>,
    pub extension_overshoot: Option<f64>,
    pub text_height: Option<f64>,
    pub measurement_scale: Option<f64>,
    pub decimals: Option<i32>,
}

/// MLEADER 解析结果。
#[derive(Debug, Clone, Default)]
pub(crate) struct RawMLeaderData {
    pub lines: Vec<Vec<Point2>>,
    pub text: String,
    pub text_position: Option<Point2>,
    pub text_height: Option<f64>,
}

/// 解析出的原始记录集合。
#[derive(Debug, Default)]
pub(crate) struct RawDxf {
    pub dimension_records: Vec<RawEntityRecord>,
    pub hatch_records: Vec<RawEntityRecord>,
    pub mleader_records: Vec<RawEntityRecord>,
    pub acad_table_records: Vec<RawEntityRecord>,
    /// 块定义内的 DIMENSION / HATCH / MLEADER / ACAD_TABLE（按小写块名索引）。
    pub block_dimensions: HashMap<String, Vec<RawEntityRecord>>,
    pub block_hatches: HashMap<String, Vec<RawEntityRecord>>,
    pub block_mleaders: HashMap<String, Vec<RawEntityRecord>>,
    pub block_acad_tables: HashMap<String, Vec<RawEntityRecord>>,
    /// 图层表扩展与标注样式表。
    pub layer_extras: HashMap<String, RawLayerExtra>,
    pub dim_styles: Vec<RawDimStyle>,
    /// 被静默丢弃的实体类型统计（类型标签, 数量）。
    pub dropped: Vec<(&'static str, usize)>,
}

/// 扫描归一化后的 DXF 文本：提取模型空间的 HATCH / DIMENSION 原始记录，并统计未解析实体。
pub(crate) fn parse_raw_dxf(normalized: &str) -> RawDxf {
    let pairs = tokenize_pairs(normalized);
    let mut result = RawDxf::default();
    let mut dropped: std::collections::HashMap<&'static str, usize> =
        std::collections::HashMap::new();
    let mut i = 0usize;
    while i < pairs.len() {
        if pairs[i].0 == 0 && pairs[i].1.trim() == "SECTION" {
            let section_name = if i + 1 < pairs.len() && pairs[i + 1].0 == 2 {
                pairs[i + 1].1.trim().to_ascii_uppercase()
            } else {
                String::new()
            };
            let start = i + 2;
            let mut end = start;
            while end < pairs.len() && !(pairs[end].0 == 0 && pairs[end].1.trim() == "ENDSEC") {
                end += 1;
            }
            let section = &pairs[start.min(end)..end];
            if section_name == "ENTITIES" {
                scan_entities_section(section, &mut result, &mut dropped);
            } else if section_name == "BLOCKS" {
                scan_blocks_section(section, &mut result, &mut dropped);
            } else if section_name == "TABLES" {
                scan_tables_section(section, &mut result);
            } else {
                for (code, value) in section {
                    if *code == 0 {
                        match value.trim() {
                            "MLEADER" => {
                                *dropped.entry("MLEADER（已忽略，可改用引线）").or_insert(0) += 1;
                            }
                            "ACAD_TABLE" => {
                                *dropped
                                    .entry("ACAD_TABLE（已忽略，可改用表格）")
                                    .or_insert(0) += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    result.dropped = dropped.into_iter().collect();
    result.dropped.sort_unstable_by_key(|(label, _)| *label);
    result
}

fn scan_blocks_section(
    section: &[(i32, String)],
    result: &mut RawDxf,
    dropped: &mut HashMap<&'static str, usize>,
) {
    let mut i = 0usize;
    let mut current_block: Option<String> = None;
    while i < section.len() {
        if section[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = section[i].1.trim().to_string();
        let start = i + 1;
        let mut end = start;
        while end < section.len() && section[end].0 != 0 {
            end += 1;
        }
        let body = &section[start..end];
        match kind.as_str() {
            "BLOCK" => {
                let name = body
                    .iter()
                    .find(|(c, _)| *c == 2)
                    .map(|(_, v)| crate::dxf_io::decode_text_codes(v.trim()).to_ascii_lowercase())
                    .unwrap_or_default();
                current_block = (!name.is_empty()).then_some(name);
            }
            "ENDBLK" => current_block = None,
            "HATCH" | "DIMENSION" => {
                if let Some(block_name) = &current_block {
                    let record = RawEntityRecord {
                        pairs: body.to_vec(),
                    };
                    let map = if kind == "HATCH" {
                        &mut result.block_hatches
                    } else {
                        &mut result.block_dimensions
                    };
                    map.entry(block_name.clone()).or_default().push(record);
                }
            }
            "MLEADER" | "ACAD_TABLE" => {
                if let Some(block_name) = &current_block {
                    let record = RawEntityRecord {
                        pairs: body.to_vec(),
                    };
                    let map = if kind == "MLEADER" {
                        &mut result.block_mleaders
                    } else {
                        &mut result.block_acad_tables
                    };
                    map.entry(block_name.clone()).or_default().push(record);
                } else {
                    *dropped
                        .entry("MLEADER/ACAD_TABLE（块外未识别）")
                        .or_insert(0) += 1;
                }
            }
            _ => {}
        }
        i = end;
    }
}

fn scan_tables_section(section: &[(i32, String)], result: &mut RawDxf) {
    let mut i = 0usize;
    let mut table_name: Option<String> = None;
    while i < section.len() {
        if section[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = section[i].1.trim().to_string();
        let start = i + 1;
        let mut end = start;
        while end < section.len() && section[end].0 != 0 {
            end += 1;
        }
        let body = &section[start..end];
        match kind.as_str() {
            "TABLE" => {
                table_name = body
                    .iter()
                    .find(|(c, _)| *c == 2)
                    .map(|(_, v)| v.trim().to_ascii_uppercase());
            }
            "ENDTAB" => table_name = None,
            _ => {
                if let Some(name) = &table_name {
                    match (name.as_str(), kind.as_str()) {
                        ("LAYER", "LAYER") => parse_layer_extra(body, result),
                        ("DIMSTYLE", "DIMSTYLE") => {
                            if let Some(style) = parse_dim_style(body) {
                                result.dim_styles.push(style);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        i = end;
    }
}

fn pair_f64(body: &[(i32, String)], code: i32) -> Option<f64> {
    body.iter()
        .find(|(c, _)| *c == code)
        .and_then(|(_, v)| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn parse_layer_extra(body: &[(i32, String)], result: &mut RawDxf) {
    let Some(name) = body
        .iter()
        .find(|(c, _)| *c == 2)
        .map(|(_, v)| crate::dxf_io::decode_text_codes(v.trim()).to_string())
    else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let flags = body
        .iter()
        .find(|(c, _)| *c == 70)
        .and_then(|(_, v)| v.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let transparency = body
        .iter()
        .find(|(c, _)| *c == 440)
        .and_then(|(_, v)| v.trim().parse::<i32>().ok());
    let true_color = body
        .iter()
        .find(|(c, _)| *c == 420)
        .and_then(|(_, v)| v.trim().parse::<i32>().ok())
        .map(|raw| {
            let v = raw as u32 & 0x00FF_FFFF;
            [
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ]
        });
    result.layer_extras.insert(
        name.to_ascii_lowercase(),
        RawLayerExtra {
            frozen: flags & 1 != 0,
            locked: flags & 4 != 0,
            transparency,
            true_color,
        },
    );
}

fn parse_dim_style(body: &[(i32, String)]) -> Option<RawDimStyle> {
    let name = body
        .iter()
        .find(|(c, _)| *c == 2)
        .map(|(_, v)| crate::dxf_io::decode_text_codes(v.trim()).to_string())?;
    if name.is_empty() {
        return None;
    }
    let decimals = body
        .iter()
        .find(|(c, _)| *c == 271)
        .or_else(|| body.iter().find(|(c, _)| *c == 276))
        .and_then(|(_, v)| v.trim().parse::<i32>().ok());
    Some(RawDimStyle {
        name,
        scale_factor: pair_f64(body, 40),
        arrow_size: pair_f64(body, 41),
        extension_offset: pair_f64(body, 42),
        extension_overshoot: pair_f64(body, 44),
        text_height: pair_f64(body, 140),
        measurement_scale: pair_f64(body, 144),
        decimals,
    })
}

fn scan_entities_section(
    section: &[(i32, String)],
    result: &mut RawDxf,
    _dropped: &mut std::collections::HashMap<&'static str, usize>,
) {
    let mut i = 0usize;
    while i < section.len() {
        if section[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = section[i].1.trim().to_string();
        let start = i + 1;
        let mut end = start;
        while end < section.len() && section[end].0 != 0 {
            end += 1;
        }
        let body = &section[start..end];
        let paper_space = body
            .iter()
            .find(|(c, _)| *c == 67)
            .and_then(|(_, v)| v.trim().parse::<i32>().ok())
            .map(|v| v != 0)
            .unwrap_or(false);
        if !paper_space {
            match kind.as_str() {
                "DIMENSION" => result.dimension_records.push(RawEntityRecord {
                    pairs: body.to_vec(),
                }),
                "HATCH" => result.hatch_records.push(RawEntityRecord {
                    pairs: body.to_vec(),
                }),
                "MLEADER" => result.mleader_records.push(RawEntityRecord {
                    pairs: body.to_vec(),
                }),
                "ACAD_TABLE" => result.acad_table_records.push(RawEntityRecord {
                    pairs: body.to_vec(),
                }),
                _ => {}
            }
        }
        i = end;
    }
}

fn tokenize_pairs(normalized: &str) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let mut lines = normalized.lines();
    while let Some(code_line) = lines.next() {
        let Some(value_line) = lines.next() else {
            break;
        };
        let Ok(code) = code_line.trim().parse::<i32>() else {
            continue;
        };
        out.push((code, value_line.trim_end_matches('\r').to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulge_semicircle_is_tessellated_below_chord() {
        let pts = tessellate_polyline(&[(pt(0.0, 0.0), 1.0), (pt(1.0, 0.0), 0.0)], false);
        assert!(pts.len() > 4);
        // 正 bulge 逆时针圆弧从 (0,0) 到 (1,0) 经过弦下方
        assert!(pts.iter().any(|p| p.y < -0.4));
        assert!((pts.last().unwrap().x - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bspline_samples_endpoints() {
        let control = vec![pt(0.0, 0.0), pt(1.0, 2.0), pt(2.0, 0.0), pt(3.0, 2.0)];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let sampled = sample_bspline(3, &control, &knots, &[], 8);
        assert!(sampled.len() >= 8);
        assert!((sampled[0].x - 0.0).abs() < 1e-9 && (sampled[0].y - 0.0).abs() < 1e-9);
        let last = sampled.last().unwrap();
        assert!((last.x - 3.0).abs() < 1e-9 && (last.y - 2.0).abs() < 1e-9);
    }
}
