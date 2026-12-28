//! 开源线性图标（Tabler Icons / Lucide，经 Iconify 获取，MIT / ISC 许可）。
//!
//! SVG 源文件位于 `crates/cad-app/assets/icons/`，编译期通过 `include_str!` 内嵌，
//! 运行时用一个极简 SVG path 解析器（M/L/H/V/C/S/Q/T/A/Z 及相对命令）展平为折线，
//! 再通过 egui `Painter` 矢量绘制（无位图、任意 DPI 清晰）。

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Logo,
    Ai,
    New,
    Open,
    Save,
    Export,
    Print,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Line,
    Poly,
    Rect,
    Circle,
    Arc,
    Text,
    Dim,
    DimAligned,
    DimAngular,
    DimRadius,
    Move,
    Rot,
    Scale,
    Trim,
    Extend,
    Mirror,
    Offset,
    Linetype,
    Lineweight,
    Osnap,
    Polar,
    Layers,
    Block,
    Match,
    Select,
    Measure,
    Hand,
    Zoom,
    Gear,
    Eye,
    EyeOff,
    Lock,
    Unlock,
    Plus,
    Trash,
    Dots,
    Pin,
    Bolt,
    ZoomIn,
    ZoomOut,
    Extents,
    SelRect,
    Spline,
    Ellipse,
    Hatch,
    Point,
    Cloud,
    Table,
    Leader,
    Fillet,
    Chamfer,
    Array,
    Stretch,
    Join,
    Break,
    DimDiameter,
    DimOrdinate,
    DimContinuous,
    Xref,
    Image,
    Pdf,
    Field,
    NamedView,
    Viewport,
    Regen,
    LayerStates,
    Units,
    Purge,
    Audit,
    Publish,
    ExportImage,
    SheetSet,
    Compare,
    Markup,
    Params,
    Activity,
}

/// 所有图标统一使用 24×24 viewBox、1.6px 圆头描边（比标准 2px 略细）。
const VIEW_BOX: f32 = 24.0;
const STROKE_WIDTH: f32 = 1.6;

struct IconDef {
    /// 每个子路径在 24×24 坐标系下的展平折线。
    paths: Vec<Vec<[f32; 2]>>,
}

impl Icon {
    fn svg(self) -> &'static str {
        match self {
            Icon::Logo => include_str!("../assets/icons/logo.svg"),
            Icon::Ai => include_str!("../assets/icons/ai.svg"),
            Icon::New => include_str!("../assets/icons/new.svg"),
            Icon::Open => include_str!("../assets/icons/open.svg"),
            Icon::Save => include_str!("../assets/icons/save.svg"),
            Icon::Export => include_str!("../assets/icons/export.svg"),
            Icon::Print => include_str!("../assets/icons/print.svg"),
            Icon::Undo => include_str!("../assets/icons/undo.svg"),
            Icon::Redo => include_str!("../assets/icons/redo.svg"),
            Icon::Cut => include_str!("../assets/icons/cut.svg"),
            Icon::Copy => include_str!("../assets/icons/copy.svg"),
            Icon::Paste => include_str!("../assets/icons/paste.svg"),
            Icon::Line => include_str!("../assets/icons/line.svg"),
            Icon::Poly => include_str!("../assets/icons/poly.svg"),
            Icon::Rect => include_str!("../assets/icons/rect.svg"),
            Icon::Circle => include_str!("../assets/icons/circle.svg"),
            Icon::Arc => include_str!("../assets/icons/arc.svg"),
            Icon::Text => include_str!("../assets/icons/text.svg"),
            Icon::Dim => include_str!("../assets/icons/dim.svg"),
            Icon::DimAligned => include_str!("../assets/icons/dim_aligned.svg"),
            Icon::DimAngular => include_str!("../assets/icons/dim_angular.svg"),
            Icon::DimRadius => include_str!("../assets/icons/dim_radius.svg"),
            Icon::Move => include_str!("../assets/icons/move.svg"),
            Icon::Rot => include_str!("../assets/icons/rot.svg"),
            Icon::Scale => include_str!("../assets/icons/scale.svg"),
            Icon::Trim => include_str!("../assets/icons/trim.svg"),
            Icon::Extend => include_str!("../assets/icons/extend.svg"),
            Icon::Mirror => include_str!("../assets/icons/mirror.svg"),
            Icon::Offset => include_str!("../assets/icons/offset.svg"),
            Icon::Linetype => include_str!("../assets/icons/linetype.svg"),
            Icon::Lineweight => include_str!("../assets/icons/lineweight.svg"),
            Icon::Osnap => include_str!("../assets/icons/osnap.svg"),
            Icon::Polar => include_str!("../assets/icons/polar.svg"),
            Icon::Layers => include_str!("../assets/icons/layers.svg"),
            Icon::Block => include_str!("../assets/icons/block.svg"),
            Icon::Match => include_str!("../assets/icons/match.svg"),
            Icon::Select => include_str!("../assets/icons/select.svg"),
            Icon::Measure => include_str!("../assets/icons/measure.svg"),
            Icon::Hand => include_str!("../assets/icons/hand.svg"),
            Icon::Zoom => include_str!("../assets/icons/zoom.svg"),
            Icon::Gear => include_str!("../assets/icons/gear.svg"),
            Icon::Eye => include_str!("../assets/icons/eye.svg"),
            Icon::EyeOff => include_str!("../assets/icons/eye_off.svg"),
            Icon::Lock => include_str!("../assets/icons/lock.svg"),
            Icon::Unlock => include_str!("../assets/icons/unlock.svg"),
            Icon::Plus => include_str!("../assets/icons/plus.svg"),
            Icon::Trash => include_str!("../assets/icons/trash.svg"),
            Icon::Dots => include_str!("../assets/icons/dots.svg"),
            Icon::Pin => include_str!("../assets/icons/pin.svg"),
            Icon::Bolt => include_str!("../assets/icons/bolt.svg"),
            Icon::ZoomIn => include_str!("../assets/icons/zoom_in.svg"),
            Icon::ZoomOut => include_str!("../assets/icons/zoom_out.svg"),
            Icon::Extents => include_str!("../assets/icons/extents.svg"),
            Icon::SelRect => include_str!("../assets/icons/sel_rect.svg"),
            Icon::Spline => include_str!("../assets/icons/spline.svg"),
            Icon::Ellipse => include_str!("../assets/icons/ellipse.svg"),
            Icon::Hatch => include_str!("../assets/icons/hatch.svg"),
            Icon::Point => include_str!("../assets/icons/point.svg"),
            Icon::Cloud => include_str!("../assets/icons/cloud.svg"),
            Icon::Table => include_str!("../assets/icons/table.svg"),
            Icon::Leader => include_str!("../assets/icons/leader.svg"),
            Icon::Fillet => include_str!("../assets/icons/fillet.svg"),
            Icon::Chamfer => include_str!("../assets/icons/chamfer.svg"),
            Icon::Array => include_str!("../assets/icons/array.svg"),
            Icon::Stretch => include_str!("../assets/icons/stretch.svg"),
            Icon::Join => include_str!("../assets/icons/join.svg"),
            Icon::Break => include_str!("../assets/icons/break.svg"),
            Icon::DimDiameter => include_str!("../assets/icons/dim_diameter.svg"),
            Icon::DimOrdinate => include_str!("../assets/icons/dim_ordinate.svg"),
            Icon::DimContinuous => include_str!("../assets/icons/dim_continuous.svg"),
            Icon::Xref => include_str!("../assets/icons/xref.svg"),
            Icon::Image => include_str!("../assets/icons/image.svg"),
            Icon::Pdf => include_str!("../assets/icons/pdf.svg"),
            Icon::Field => include_str!("../assets/icons/field.svg"),
            Icon::NamedView => include_str!("../assets/icons/named_view.svg"),
            Icon::Viewport => include_str!("../assets/icons/viewport.svg"),
            Icon::Regen => include_str!("../assets/icons/regen.svg"),
            Icon::LayerStates => include_str!("../assets/icons/layer_states.svg"),
            Icon::Units => include_str!("../assets/icons/units.svg"),
            Icon::Purge => include_str!("../assets/icons/purge.svg"),
            Icon::Audit => include_str!("../assets/icons/audit.svg"),
            Icon::Publish => include_str!("../assets/icons/publish.svg"),
            Icon::ExportImage => include_str!("../assets/icons/export_image.svg"),
            Icon::SheetSet => include_str!("../assets/icons/sheet_set.svg"),
            Icon::Compare => include_str!("../assets/icons/compare.svg"),
            Icon::Markup => include_str!("../assets/icons/markup.svg"),
            Icon::Params => include_str!("../assets/icons/params.svg"),
            Icon::Activity => include_str!("../assets/icons/activity.svg"),
        }
    }
}

fn cache() -> &'static Mutex<HashMap<Icon, Arc<IconDef>>> {
    static CACHE: OnceLock<Mutex<HashMap<Icon, Arc<IconDef>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parsed(icon: Icon) -> Arc<IconDef> {
    if let Some(def) = cache().lock().unwrap().get(&icon) {
        return Arc::clone(def);
    }
    let def = Arc::new(IconDef {
        paths: parse_svg(icon.svg()),
    });
    cache().lock().unwrap().insert(icon, Arc::clone(&def));
    def
}

/// 在给定矩形内绘制图标（矢量描边）。
pub fn draw(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let def = parsed(icon);
    let scale = rect.width().min(rect.height()) / VIEW_BOX;
    let origin = rect.left_top();
    let stroke = Stroke::new((STROKE_WIDTH * scale).max(0.8), color);
    for path in &def.paths {
        let pts: Vec<Pos2> = path
            .iter()
            .map(|p| pos2(origin.x + p[0] * scale, origin.y + p[1] * scale))
            .collect();
        if pts.len() >= 2 {
            painter.add(Shape::line(pts, stroke));
        }
    }
}

/// 便捷函数：在给定矩形内绘制图标并返回点击响应（无边框透明按钮）。
pub fn icon_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    icon: Icon,
    color: Color32,
    hover_bg: Option<Color32>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let hover_t = if crate::settings::animations_enabled() {
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover_t"), hovered, 0.12)
    } else if hovered {
        1.0
    } else {
        0.0
    };
    if hover_t > 0.001 {
        if let Some(bg) = hover_bg {
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(3),
                bg.gamma_multiply(hover_t),
            );
        }
    }
    draw(ui.painter(), rect.shrink(3.0), icon, color);
    response
}

// ---------- SVG path 解析 ----------

fn parse_svg(svg: &str) -> Vec<Vec<[f32; 2]>> {
    let mut paths = Vec::new();
    let mut rest = svg;
    while let Some(idx) = rest.find("<path") {
        let after = &rest[idx + 5..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let tag = &after[..tag_end];
        if let Some(dpos) = tag.find("d=\"") {
            let ds = &tag[dpos + 3..];
            if let Some(q) = ds.find('"') {
                parse_path(&ds[..q], &mut paths);
            }
        }
        rest = &after[tag_end + 1..];
    }
    paths
}

fn skip_sep(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r' | b',') {
        *i += 1;
    }
}

fn read_num(b: &[u8], i: &mut usize) -> Option<f32> {
    skip_sep(b, i);
    if *i >= b.len() {
        return None;
    }
    let start = *i;
    if matches!(b[*i], b'+' | b'-') {
        *i += 1;
    }
    let mut digits = false;
    while *i < b.len() && b[*i].is_ascii_digit() {
        *i += 1;
        digits = true;
    }
    if *i < b.len() && b[*i] == b'.' {
        *i += 1;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
            digits = true;
        }
    }
    if !digits {
        *i = start;
        return None;
    }
    if *i < b.len() && matches!(b[*i], b'e' | b'E') {
        let save = *i;
        *i += 1;
        if *i < b.len() && matches!(b[*i], b'+' | b'-') {
            *i += 1;
        }
        let mut exp_digits = false;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
            exp_digits = true;
        }
        if !exp_digits {
            *i = save;
        }
    }
    std::str::from_utf8(&b[start..*i]).ok()?.parse::<f32>().ok()
}

fn finish_subpath(current: &mut Vec<[f32; 2]>, paths: &mut Vec<Vec<[f32; 2]>>) {
    if current.len() >= 2 {
        paths.push(std::mem::take(current));
    } else {
        current.clear();
    }
}

fn push_quad(current: &mut Vec<[f32; 2]>, p0: (f32, f32), c: (f32, f32), p1: (f32, f32)) {
    let approx = dist(p0, c) + dist(c, p1);
    let n = ((approx * 0.8).ceil() as usize).clamp(6, 28);
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let x = u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0;
        let y = u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1;
        current.push([x, y]);
    }
}

fn push_cubic(
    current: &mut Vec<[f32; 2]>,
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p1: (f32, f32),
) {
    let approx = dist(p0, c1) + dist(c1, c2) + dist(c2, p1);
    let n = ((approx * 0.8).ceil() as usize).clamp(8, 32);
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let x =
            u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p1.0;
        let y =
            u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p1.1;
        current.push([x, y]);
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn angle_between(u: (f32, f32), v: (f32, f32)) -> f32 {
    let cross = u.0 * v.1 - u.1 * v.0;
    let dot = u.0 * v.0 + u.1 * v.1;
    cross.atan2(dot)
}

#[allow(clippy::too_many_arguments)]
fn push_arc(
    current: &mut Vec<[f32; 2]>,
    from: (f32, f32),
    mut rx: f32,
    mut ry: f32,
    rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: (f32, f32),
) {
    if (from.0 - to.0).abs() < 1e-6 && (from.1 - to.1).abs() < 1e-6 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-6 || ry < 1e-6 {
        current.push([to.0, to.1]);
        return;
    }
    let phi = rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (from.0 - to.0) * 0.5;
    let dy = (from.1 - to.1) * 0.5;
    let x1 = cos_phi * dx + sin_phi * dy;
    let y1 = -sin_phi * dx + cos_phi * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1_2 = x1 * x1;
    let y1_2 = y1 * y1;
    let num = rx2 * ry2 - rx2 * y1_2 - ry2 * x1_2;
    let den = rx2 * y1_2 + ry2 * x1_2;
    let sign = if large_arc != sweep { 1.0 } else { -1.0 };
    let coef = if den > 0.0 {
        sign * (num.max(0.0) / den).sqrt()
    } else {
        0.0
    };
    let cxp = coef * rx * y1 / ry;
    let cyp = coef * -ry * x1 / rx;
    let cx = cos_phi * cxp - sin_phi * cyp + (from.0 + to.0) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (from.1 + to.1) * 0.5;
    let u = ((x1 - cxp) / rx, (y1 - cyp) / ry);
    let v = ((-x1 - cxp) / rx, (-y1 - cyp) / ry);
    let theta1 = angle_between((1.0, 0.0), u);
    let mut delta = angle_between(u, v);
    if !sweep && delta > 0.0 {
        delta -= 2.0 * PI;
    } else if sweep && delta < 0.0 {
        delta += 2.0 * PI;
    }
    let n = ((delta.abs() / (PI / 16.0)).ceil() as usize).max(2);
    for k in 1..=n {
        let t = theta1 + delta * k as f32 / n as f32;
        let (sin_t, cos_t) = t.sin_cos();
        let x = cos_phi * rx * cos_t - sin_phi * ry * sin_t + cx;
        let y = sin_phi * rx * cos_t + cos_phi * ry * sin_t + cy;
        current.push([x, y]);
    }
    if let Some(last) = current.last_mut() {
        *last = [to.0, to.1];
    }
}

fn parse_path(d: &str, paths: &mut Vec<Vec<[f32; 2]>>) {
    let b = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = 0u8;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_curve = 0u8;
    let mut current: Vec<[f32; 2]> = Vec::new();

    while i < b.len() {
        skip_sep(b, &mut i);
        if i >= b.len() {
            break;
        }
        let ch = b[i];
        if ch.is_ascii_alphabetic() {
            if !matches!(
                ch,
                b'M' | b'm'
                    | b'L'
                    | b'l'
                    | b'H'
                    | b'h'
                    | b'V'
                    | b'v'
                    | b'C'
                    | b'c'
                    | b'S'
                    | b's'
                    | b'Q'
                    | b'q'
                    | b'T'
                    | b't'
                    | b'A'
                    | b'a'
                    | b'Z'
                    | b'z'
            ) {
                break;
            }
            cmd = ch;
            i += 1;
            skip_sep(b, &mut i);
            if matches!(cmd, b'Z' | b'z') {
                if current.len() >= 2 && current.last() != Some(&[start.0, start.1]) {
                    current.push([start.0, start.1]);
                }
                finish_subpath(&mut current, paths);
                cur = start;
                last_ctrl = None;
                last_curve = 0;
                cmd = 0;
                continue;
            }
            if i >= b.len() || b[i].is_ascii_alphabetic() {
                continue;
            }
        } else if cmd == 0 {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (Some(x), Some(y)) = (read_num(b, &mut i), read_num(b, &mut i)) else {
                    break;
                };
                finish_subpath(&mut current, paths);
                cur = (base.0 + x, base.1 + y);
                start = cur;
                current.push([cur.0, cur.1]);
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
                last_curve = 0;
            }
            b'L' => {
                let (Some(x), Some(y)) = (read_num(b, &mut i), read_num(b, &mut i)) else {
                    break;
                };
                cur = (base.0 + x, base.1 + y);
                current.push([cur.0, cur.1]);
                last_ctrl = None;
                last_curve = 0;
            }
            b'H' => {
                let Some(x) = read_num(b, &mut i) else { break };
                cur = (base.0 + x, cur.1);
                current.push([cur.0, cur.1]);
                last_ctrl = None;
                last_curve = 0;
            }
            b'V' => {
                let Some(y) = read_num(b, &mut i) else { break };
                cur = (cur.0, base.1 + y);
                current.push([cur.0, cur.1]);
                last_ctrl = None;
                last_curve = 0;
            }
            b'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                ) else {
                    break;
                };
                let c1 = (base.0 + x1, base.1 + y1);
                let c2 = (base.0 + x2, base.1 + y2);
                let p1 = (base.0 + x, base.1 + y);
                push_cubic(&mut current, cur, c1, c2, p1);
                cur = p1;
                last_ctrl = Some(c2);
                last_curve = b'C';
            }
            b'S' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                ) else {
                    break;
                };
                let c1 = if last_curve == b'C' || last_curve == b'S' {
                    last_ctrl
                        .map(|c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1))
                        .unwrap_or(cur)
                } else {
                    cur
                };
                let c2 = (base.0 + x2, base.1 + y2);
                let p1 = (base.0 + x, base.1 + y);
                push_cubic(&mut current, cur, c1, c2, p1);
                cur = p1;
                last_ctrl = Some(c2);
                last_curve = b'S';
            }
            b'Q' => {
                let (Some(cx), Some(cy), Some(x), Some(y)) = (
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                ) else {
                    break;
                };
                let c = (base.0 + cx, base.1 + cy);
                let p1 = (base.0 + x, base.1 + y);
                push_quad(&mut current, cur, c, p1);
                cur = p1;
                last_ctrl = Some(c);
                last_curve = b'Q';
            }
            b'T' => {
                let (Some(x), Some(y)) = (read_num(b, &mut i), read_num(b, &mut i)) else {
                    break;
                };
                let c = if last_curve == b'Q' || last_curve == b'T' {
                    last_ctrl
                        .map(|c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1))
                        .unwrap_or(cur)
                } else {
                    cur
                };
                let p1 = (base.0 + x, base.1 + y);
                push_quad(&mut current, cur, c, p1);
                cur = p1;
                last_ctrl = Some(c);
                last_curve = b'T';
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                    read_num(b, &mut i),
                ) else {
                    break;
                };
                let to = (base.0 + x, base.1 + y);
                push_arc(
                    &mut current,
                    cur,
                    rx,
                    ry,
                    rot,
                    large != 0.0,
                    sweep != 0.0,
                    to,
                );
                cur = to;
                last_ctrl = None;
                last_curve = 0;
            }
            _ => break,
        }
    }
    finish_subpath(&mut current, paths);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_icons() -> Vec<Icon> {
        vec![
            Icon::Logo,
            Icon::New,
            Icon::Open,
            Icon::Save,
            Icon::Export,
            Icon::Print,
            Icon::Undo,
            Icon::Redo,
            Icon::Cut,
            Icon::Copy,
            Icon::Paste,
            Icon::Line,
            Icon::Poly,
            Icon::Rect,
            Icon::Circle,
            Icon::Arc,
            Icon::Text,
            Icon::Dim,
            Icon::DimAligned,
            Icon::DimAngular,
            Icon::DimRadius,
            Icon::Move,
            Icon::Rot,
            Icon::Scale,
            Icon::Trim,
            Icon::Extend,
            Icon::Mirror,
            Icon::Offset,
            Icon::Linetype,
            Icon::Lineweight,
            Icon::Osnap,
            Icon::Polar,
            Icon::Layers,
            Icon::Block,
            Icon::Match,
            Icon::Select,
            Icon::Measure,
            Icon::Hand,
            Icon::Zoom,
            Icon::Gear,
            Icon::Eye,
            Icon::EyeOff,
            Icon::Lock,
            Icon::Unlock,
            Icon::Plus,
            Icon::Trash,
            Icon::Dots,
            Icon::Pin,
            Icon::Bolt,
            Icon::ZoomIn,
            Icon::ZoomOut,
            Icon::Extents,
            Icon::SelRect,
            Icon::Spline,
            Icon::Ellipse,
            Icon::Hatch,
            Icon::Point,
            Icon::Cloud,
            Icon::Table,
            Icon::Leader,
            Icon::Fillet,
            Icon::Chamfer,
            Icon::Array,
            Icon::Stretch,
            Icon::Join,
            Icon::Break,
            Icon::DimDiameter,
            Icon::DimOrdinate,
            Icon::DimContinuous,
            Icon::Xref,
            Icon::Image,
            Icon::Pdf,
            Icon::Field,
            Icon::NamedView,
            Icon::Viewport,
            Icon::Regen,
            Icon::LayerStates,
            Icon::Units,
            Icon::Purge,
            Icon::Audit,
            Icon::Publish,
            Icon::ExportImage,
            Icon::SheetSet,
            Icon::Compare,
            Icon::Markup,
            Icon::Params,
            Icon::Activity,
        ]
    }

    #[test]
    fn all_icons_parse_and_stay_in_viewbox() {
        for icon in all_icons() {
            let def = parsed(icon);
            assert!(!def.paths.is_empty(), "{icon:?} 没有可绘制路径");
            for path in &def.paths {
                assert!(path.len() >= 2, "{icon:?} 路径点数不足");
                for pt in path {
                    assert!(
                        (-0.5..=VIEW_BOX + 0.5).contains(&pt[0])
                            && (-0.5..=VIEW_BOX + 0.5).contains(&pt[1]),
                        "{icon:?} 坐标越界: {pt:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_icons_are_embedded_svgs() {
        for icon in all_icons() {
            let svg = icon.svg();
            assert!(svg.contains("<svg"), "{icon:?} 不是有效 SVG");
            assert!(svg.contains("<path"), "{icon:?} 缺少 path");
        }
    }
}
