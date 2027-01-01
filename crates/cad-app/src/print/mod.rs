//! 打印预览与矢量 PDF 输出（A4，不依赖额外 crate）。

#[cfg(windows)]
mod win;

use cad_core::{Aabb, Document, Geometry, Point2, TextStyle, estimate_text_width};
use cad_render::tessellate_geometry;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use ttf_parser::{Face, OutlineBuilder};

/// 支持的纸张规格（尺寸单位：pt）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaperSize {
    A3,
    A4,
    A5,
    Letter,
}

impl PaperSize {
    pub const ALL: [Self; 4] = [Self::A3, Self::A4, Self::A5, Self::Letter];

    pub fn label(self) -> &'static str {
        match self {
            Self::A3 => "A3",
            Self::A4 => "A4",
            Self::A5 => "A5",
            Self::Letter => "Letter",
        }
    }

    /// 纵向尺寸（pt）。
    pub fn portrait_size(self) -> (f64, f64) {
        match self {
            Self::A3 => (841.8898, 1190.5512),
            Self::A4 => (595.2756, 841.8898),
            Self::A5 => (419.5276, 595.2756),
            Self::Letter => (612.0, 792.0),
        }
    }
}

/// 打印 / 发布设置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PrintSetup {
    pub paper: PaperSize,
    pub landscape: bool,
    /// 页边距（毫米）。
    pub margin_mm: f64,
}

impl Default for PrintSetup {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            landscape: true,
            margin_mm: 10.0,
        }
    }
}

impl PrintSetup {
    pub fn page_size(&self) -> (f64, f64) {
        let (w, h) = self.paper.portrait_size();
        if self.landscape { (h, w) } else { (w, h) }
    }

    pub fn margin_pt(&self) -> f64 {
        self.margin_mm.max(0.0) * 72.0 / 25.4
    }
}

/// 收集可见图层上的全部几何（块参照已展开）。
pub(crate) fn collect_geometries(doc: &Document) -> Vec<Geometry> {
    let mut out = Vec::new();
    let ctx = crate::field::context_for(doc, None);
    for (id, entity) in doc.entities() {
        let Some(layer) = doc.layer(entity.layer()) else {
            continue;
        };
        if !layer.is_visible() {
            continue;
        }
        let Some(style) = doc.resolved_style(id) else {
            continue;
        };
        for (geometry, _) in doc.flatten_styled(entity.geometry(), style) {
            let geometry = match geometry {
                Geometry::Text(mut text) => {
                    text.content = crate::field::expand(&text.content, &ctx);
                    Geometry::Text(text)
                }
                Geometry::Leader(mut leader) => {
                    leader.text = crate::field::expand(&leader.text, &ctx);
                    Geometry::Leader(leader)
                }
                other => other,
            };
            out.push(geometry);
        }
    }
    out
}

pub(crate) fn bounds_of(geometries: &[Geometry]) -> Option<Aabb> {
    let mut bounds: Option<Aabb> = None;
    for geometry in geometries {
        if let Some(bbox) = geometry.bounding_box() {
            bounds = Some(match bounds {
                Some(current) => current.union(&bbox),
                None => bbox,
            });
        }
    }
    bounds
}

/// 世界坐标 → 页面坐标（原点在页面左下角，y 向上，单位 pt）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct PrintFit {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub min: Point2,
}

impl PrintFit {
    pub fn map(&self, p: Point2) -> (f64, f64) {
        (
            self.offset_x + (p.x - self.min.x) * self.scale,
            self.offset_y + (p.y - self.min.y) * self.scale,
        )
    }
}

pub(crate) fn fit_bounds(bounds: &Aabb, setup: &PrintSetup) -> PrintFit {
    let page = setup.page_size();
    let margin = setup.margin_pt();
    let avail_w = (page.0 - 2.0 * margin).max(1.0);
    let avail_h = (page.1 - 2.0 * margin).max(1.0);
    let bw = bounds.width();
    let bh = bounds.height();
    let scale = if bw <= 1e-9 && bh <= 1e-9 {
        1.0
    } else {
        let sx = if bw > 1e-9 {
            avail_w / bw
        } else {
            f64::INFINITY
        };
        let sy = if bh > 1e-9 {
            avail_h / bh
        } else {
            f64::INFINITY
        };
        let s = sx.min(sy);
        if s.is_finite() { s } else { 1.0 }
    };
    let offset_x = margin + (avail_w - bw * scale) * 0.5;
    let offset_y = margin + (avail_h - bh * scale) * 0.5;
    PrintFit {
        scale,
        offset_x,
        offset_y,
        min: bounds.min,
    }
}

fn escape_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let ch = if ch.is_ascii_graphic() || ch == ' ' {
            ch
        } else {
            '?'
        };
        match ch {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// 用于 PDF 文字转曲的系统字体（Windows 优先微软雅黑，其次黑体/宋体）。
struct VectorFont {
    data: Vec<u8>,
    index: u32,
}

static VECTOR_FONT: OnceLock<Option<Arc<VectorFont>>> = OnceLock::new();
static FAMILY_FONTS: OnceLock<Mutex<HashMap<String, Option<Arc<VectorFont>>>>> = OnceLock::new();

fn default_font_candidates() -> &'static [(&'static str, u32)] {
    if cfg!(windows) {
        &[
            ("C:/Windows/Fonts/msyh.ttc", 0),
            ("C:/Windows/Fonts/msyh.ttf", 0),
            ("C:/Windows/Fonts/simhei.ttf", 0),
            ("C:/Windows/Fonts/simsun.ttc", 0),
        ]
    } else if cfg!(target_os = "macos") {
        &[
            ("/System/Library/Fonts/PingFang.ttc", 0),
            ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
            ("/System/Library/Fonts/STHeiti Light.ttc", 0),
            ("/System/Library/Fonts/Supplemental/Songti.ttc", 0),
            ("/Library/Fonts/Arial Unicode.ttf", 0),
        ]
    } else {
        &[
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
            (
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                0,
            ),
            ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
            ("/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            (
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                0,
            ),
            ("/usr/share/fonts/truetype/arphic/uming.ttc", 0),
        ]
    }
}

fn load_vector_font(candidates: &[(&str, u32)]) -> Option<Arc<VectorFont>> {
    for (path, index) in candidates {
        if let Ok(data) = std::fs::read(path) {
            if Face::parse(&data, *index).is_ok() {
                return Some(Arc::new(VectorFont {
                    data,
                    index: *index,
                }));
            }
        }
    }
    None
}

/// 根据字体族名称给出候选字体文件路径；找不到时回退到系统默认字体。
fn family_font_candidates(family: &str) -> Vec<(&'static str, u32)> {
    let lower = family.trim().to_lowercase();
    let mut out: Vec<(&'static str, u32)> = Vec::new();
    if cfg!(windows) {
        if lower.contains("yahei") || lower.contains("微软雅黑") {
            out.extend([
                ("C:/Windows/Fonts/msyh.ttc", 0),
                ("C:/Windows/Fonts/msyh.ttf", 0),
            ]);
        } else if lower.contains("simhei") || lower.contains("黑体") {
            out.extend([
                ("C:/Windows/Fonts/simhei.ttf", 0),
                ("C:/Windows/Fonts/msyh.ttc", 0),
            ]);
        } else if lower.contains("simsun") || lower.contains("宋体") {
            out.extend([
                ("C:/Windows/Fonts/simsun.ttc", 0),
                ("C:/Windows/Fonts/msyh.ttc", 0),
            ]);
        } else if lower.contains("kaiti") || lower.contains("楷体") {
            out.extend([
                ("C:/Windows/Fonts/simkai.ttf", 0),
                ("C:/Windows/Fonts/simsun.ttc", 0),
            ]);
        } else if lower.contains("fangsong") || lower.contains("仿宋") {
            out.extend([
                ("C:/Windows/Fonts/simfang.ttf", 0),
                ("C:/Windows/Fonts/simsun.ttc", 0),
            ]);
        } else if lower.contains("arial") {
            out.extend([
                ("C:/Windows/Fonts/arial.ttf", 0),
                ("C:/Windows/Fonts/msyh.ttc", 0),
            ]);
        } else if lower.contains("times") {
            out.extend([
                ("C:/Windows/Fonts/times.ttf", 0),
                ("C:/Windows/Fonts/msyh.ttc", 0),
            ]);
        } else if lower.contains("courier") {
            out.extend([
                ("C:/Windows/Fonts/cour.ttf", 0),
                ("C:/Windows/Fonts/msyh.ttc", 0),
            ]);
        }
    } else if cfg!(target_os = "macos") {
        if lower.contains("arial") || lower.contains("helvetica") {
            out.extend([
                ("/System/Library/Fonts/Supplemental/Arial.ttf", 0),
                ("/System/Library/Fonts/Helvetica.ttc", 0),
            ]);
        } else if lower.contains("times") || (lower.contains("serif") && !lower.contains("sans")) {
            out.extend([
                ("/System/Library/Fonts/Supplemental/Times New Roman.ttf", 0),
                ("/System/Library/Fonts/Times.ttc", 0),
            ]);
        } else if lower.contains("courier") || lower.contains("mono") {
            out.extend([
                ("/System/Library/Fonts/Supplemental/Courier New.ttf", 0),
                ("/System/Library/Fonts/Menlo.ttc", 0),
            ]);
        } else if lower.contains("pingfang")
            || lower.contains("heiti")
            || lower.contains("songti")
            || lower.contains("hiragino")
        {
            out.extend([
                ("/System/Library/Fonts/PingFang.ttc", 0),
                ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
                ("/System/Library/Fonts/Supplemental/Songti.ttc", 0),
            ]);
        }
    } else {
        if lower.contains("serif") && !lower.contains("sans") {
            out.extend([
                ("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf", 0),
                ("/usr/share/fonts/dejavu/DejaVuSerif.ttf", 0),
            ]);
        } else if lower.contains("mono") || lower.contains("courier") {
            out.extend([
                ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
                ("/usr/share/fonts/dejavu/DejaVuSansMono.ttf", 0),
            ]);
        } else if lower.contains("dejavu")
            || lower.contains("sans")
            || lower.contains("arial")
            || lower.contains("helvetica")
        {
            out.extend([
                ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
                ("/usr/share/fonts/dejavu/DejaVuSans.ttf", 0),
            ]);
        }
    }
    out.extend_from_slice(default_font_candidates());
    out
}

fn vector_font() -> Option<Arc<VectorFont>> {
    VECTOR_FONT
        .get_or_init(|| load_vector_font(default_font_candidates()))
        .clone()
}

fn vector_font_for(family: &str) -> Option<Arc<VectorFont>> {
    let family = family.trim();
    if family.is_empty() {
        return vector_font();
    }
    let cache = FAMILY_FONTS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = family.to_lowercase();
    if let Ok(guard) = cache.lock() {
        if let Some(existing) = guard.get(&key) {
            return existing.clone();
        }
    }
    let candidates = family_font_candidates(family);
    let loaded = load_vector_font(&candidates);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, loaded.clone());
    }
    loaded
}

/// 是否具备 PDF 中文转曲字体（测试 / 诊断用）。
#[cfg(test)]
pub(crate) fn vector_text_available() -> bool {
    vector_font().is_some()
}

struct PdfOutline<'a> {
    out: &'a mut String,
    pen_x: f64,
    baseline_y: f64,
    scale: f64,
    width_factor: f64,
    shear: f64,
    current: Option<(f64, f64)>,
}

impl PdfOutline<'_> {
    fn map(&self, x: f32, y: f32) -> (f64, f64) {
        let gx = x as f64 * self.width_factor + y as f64 * self.shear;
        (
            self.pen_x + gx * self.scale,
            self.baseline_y + y as f64 * self.scale,
        )
    }

    fn push_line(&mut self, x: f32, y: f32, op: &str) {
        let (px, py) = self.map(x, y);
        self.out.push_str(&format!("{px:.2} {py:.2} {op}\n"));
        self.current = Some((x as f64, y as f64));
    }
}

impl OutlineBuilder for PdfOutline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (px, py) = self.map(x, y);
        self.out.push_str(&format!("{px:.2} {py:.2} m\n"));
        self.current = Some((x as f64, y as f64));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push_line(x, y, "l");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let Some((x0, y0)) = self.current else {
            self.move_to(x, y);
            return;
        };
        // 二次贝塞尔 → PDF 三次贝塞尔
        let c1x = x0 + 2.0 / 3.0 * (x1 as f64 - x0);
        let c1y = y0 + 2.0 / 3.0 * (y1 as f64 - y0);
        let c2x = x as f64 + 2.0 / 3.0 * (x1 as f64 - x as f64);
        let c2y = y as f64 + 2.0 / 3.0 * (y1 as f64 - y as f64);
        let (p1x, p1y) = self.map(c1x as f32, c1y as f32);
        let (p2x, p2y) = self.map(c2x as f32, c2y as f32);
        let (px, py) = self.map(x, y);
        self.out.push_str(&format!(
            "{p1x:.2} {p1y:.2} {p2x:.2} {p2y:.2} {px:.2} {py:.2} c\n"
        ));
        self.current = Some((x as f64, y as f64));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (p1x, p1y) = self.map(x1, y1);
        let (p2x, p2y) = self.map(x2, y2);
        let (px, py) = self.map(x, y);
        self.out.push_str(&format!(
            "{p1x:.2} {p1y:.2} {p2x:.2} {p2y:.2} {px:.2} {py:.2} c\n"
        ));
        self.current = Some((x as f64, y as f64));
    }

    fn close(&mut self) {
        if self.current.is_some() {
            self.out.push_str("h\n");
            self.current = None;
        }
    }
}

/// 文字样式参数：宽度因子与倾斜切变（PDF 文本矩阵 / 矢量路径都使用）。
fn text_style_params(style: &TextStyle) -> (f64, f64) {
    let width_factor = if style.width_factor.is_finite() && style.width_factor > 0.0 {
        style.width_factor
    } else {
        1.0
    };
    let shear = if style.oblique_angle.is_finite() {
        style.oblique_angle.to_radians().tan()
    } else {
        0.0
    };
    (width_factor, shear.clamp(-20.0, 20.0))
}

/// 把文字用系统字体的字形轮廓绘制为 PDF 矢量路径（无需嵌入字体），
/// 同时应用文字样式中的字体族、宽度因子与倾斜角。
fn emit_vector_text(
    content: &mut String,
    fit: &PrintFit,
    position: Point2,
    height: f64,
    text: &str,
    style: &TextStyle,
) -> bool {
    let Some(font) = vector_font_for(&style.font_family) else {
        return false;
    };
    let Ok(face) = Face::parse(&font.data, font.index) else {
        return false;
    };
    let font_size = height * fit.scale;
    if !(font_size.is_finite() && font_size >= 1.0) || text.is_empty() {
        return false;
    }
    let units = face.units_per_em() as f64;
    if !(units.is_finite() && units > 0.0) {
        return false;
    }
    let (width_factor, shear) = text_style_params(style);
    let scale = font_size / units;
    let glyphs: Vec<(Option<ttf_parser::GlyphId>, f64)> = text
        .chars()
        .map(|ch| {
            let gid = face.glyph_index(ch);
            let advance = gid
                .and_then(|gid| face.glyph_hor_advance(gid))
                .map(|advance| advance as f64)
                .unwrap_or_else(|| if ch.is_ascii() { units * 0.5 } else { units });
            (gid, advance)
        })
        .collect();
    let total_units: f64 = glyphs.iter().map(|(_, advance)| *advance).sum();
    let (px, py) = fit.map(position);
    let start_x = px - total_units * scale * width_factor * 0.5;
    let baseline_y = py - font_size * 0.35;
    content.push_str("0 0 0 rg\n");
    let mut pen_units = 0.0;
    for (gid, advance) in glyphs {
        if let Some(gid) = gid {
            let mut outline = PdfOutline {
                out: content,
                pen_x: start_x + pen_units * scale * width_factor,
                baseline_y,
                scale,
                width_factor,
                shear,
                current: None,
            };
            if face.outline_glyph(gid, &mut outline).is_some() {
                content.push_str("f\n");
            }
        }
        pen_units += advance;
    }
    true
}

fn emit_text(
    content: &mut String,
    fit: &PrintFit,
    position: Point2,
    height: f64,
    text: &str,
    style: &TextStyle,
) {
    let font_size = height * fit.scale;
    if !(font_size.is_finite() && font_size >= 1.0) || text.is_empty() {
        return;
    }
    let (width_factor, shear) = text_style_params(style);
    let custom_style = (width_factor - 1.0).abs() > 1e-6 || shear.abs() > 1e-6;
    // 含中文等非 ASCII 字符或使用非默认宽度/倾斜样式时优先转曲，确保 PDF 显示正确
    if (!text.is_ascii() || custom_style)
        && emit_vector_text(content, fit, position, height, text, style)
    {
        return;
    }
    let escaped = escape_pdf_text(text);
    let width = estimate_text_width(&escaped, font_size) * width_factor;
    let (px, py) = fit.map(position);
    let x = px - width * 0.5;
    let y = py - font_size * 0.35;
    if custom_style {
        content.push_str(&format!(
            "BT /F1 {font_size:.2} Tf {width_factor:.4} 0 {shear:.4} 1 {x:.2} {y:.2} Tm ({escaped}) Tj ET\n"
        ));
    } else {
        content.push_str(&format!(
            "BT /F1 {font_size:.2} Tf {x:.2} {y:.2} Td ({escaped}) Tj ET\n"
        ));
    }
}

struct PdfImage {
    data: Vec<u8>,
    width: u32,
    height: u32,
}

#[derive(Default)]
struct PdfImages {
    list: Vec<PdfImage>,
    by_path: HashMap<String, usize>,
}

impl PdfImages {
    fn insert(&mut self, key: &str, image: PdfImage) -> usize {
        if let Some(index) = self.by_path.get(key) {
            return *index;
        }
        let index = self.list.len();
        self.list.push(image);
        self.by_path.insert(key.to_string(), index);
        index
    }
}

/// 把 RGBA 像素（按白底合成透明度后）编码为 PDF 内嵌 JPEG。
fn encode_rgba_to_pdf_image(pixels: &[u8], width: u32, height: u32) -> Option<PdfImage> {
    if width == 0 || height == 0 || pixels.len() < width as usize * height as usize * 4 {
        return None;
    }
    let mut rgb = image::RgbImage::new(width, height);
    for (index, chunk) in pixels
        .chunks_exact(4)
        .take((width * height) as usize)
        .enumerate()
    {
        let alpha = chunk[3] as f64 / 255.0;
        let blend = |channel: u8| ((channel as f64 * alpha + 255.0 * (1.0 - alpha)).round()) as u8;
        let x = (index as u32) % width;
        let y = (index as u32) / width;
        rgb.put_pixel(
            x,
            y,
            image::Rgb([blend(chunk[0]), blend(chunk[1]), blend(chunk[2])]),
        );
    }
    let mut data = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 88);
    encoder.encode_image(&rgb).ok()?;
    Some(PdfImage {
        data,
        width,
        height,
    })
}

/// 单张光栅图像解码上限（防止超大图片/解压炸弹耗尽内存）。
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

fn decode_rgba_limited(path: &str) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|error| format!("打开图像失败：{error}"))?
        .with_guessed_format()
        .map_err(|error| format!("识别图像格式失败：{error}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|error| format!("图像解码失败或超出大小限制：{error}"))?;
    Ok(decoded.to_rgba8())
}

/// 读取并编码为 PDF 内嵌 JPEG（透明区域合成到白色背景）。
fn encode_pdf_image(path: &str) -> Option<PdfImage> {
    let rgba = match decode_rgba_limited(path) {
        Ok(rgba) => rgba,
        Err(error) => {
            tracing::warn!(path, %error, "failed to decode image for PDF embedding");
            return None;
        }
    };
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let mut rgb = image::RgbImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels() {
        let alpha = pixel[3] as f64 / 255.0;
        let blend = |channel: u8| ((channel as f64 * alpha + 255.0 * (1.0 - alpha)).round()) as u8;
        rgb.put_pixel(
            x,
            y,
            image::Rgb([blend(pixel[0]), blend(pixel[1]), blend(pixel[2])]),
        );
    }
    let mut data = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 88);
    encoder.encode_image(&rgb).ok()?;
    Some(PdfImage {
        data,
        width,
        height,
    })
}

fn build_pdf_pages_bytes(pages: &[(String, (f64, f64))], images: &[PdfImage]) -> Vec<u8> {
    let page_count = pages.len().max(1);
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    // 对象编号：1 Catalog, 2 Pages, 3 Font, 图片从 4 开始，之后每页 Page + Contents 两个对象。
    let image_base = 4usize;
    let page_base = image_base + images.len();
    let object_count = page_base + page_count * 2 - 1;
    let mut offsets = vec![0usize; object_count + 1];
    let mut push_obj = |num: usize, body: &[u8]| {
        offsets[num] = out.len();
        out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    push_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..page_count)
        .map(|index| format!("{} 0 R", page_base + index * 2))
        .collect();
    let pages_obj = format!(
        "<< /Type /Pages /Kids [{}] /Count {page_count} >>",
        kids.join(" ")
    );
    push_obj(2, pages_obj.as_bytes());
    push_obj(3, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let xobjects = if images.is_empty() {
        String::new()
    } else {
        let entries: Vec<String> = images
            .iter()
            .enumerate()
            .map(|(index, _)| format!("/Im{index} {} 0 R", image_base + index))
            .collect();
        format!(" /XObject << {} >>", entries.join(" "))
    };
    for (index, image) in images.iter().enumerate() {
        let header = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            image.width,
            image.height,
            image.data.len()
        );
        let mut body = header.into_bytes();
        body.extend_from_slice(&image.data);
        body.extend_from_slice(b"\nendstream");
        push_obj(image_base + index, &body);
    }
    for index in 0..page_count {
        let (content, page) = pages
            .get(index)
            .map(|(content, page)| (content.as_str(), *page))
            .unwrap_or(("", (595.2756, 841.8898)));
        let page_num = page_base + index * 2;
        let content_num = page_num + 1;
        let page_obj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 3 0 R >>{} >> /Contents {} 0 R >>",
            page.0, page.1, xobjects, content_num
        );
        push_obj(page_num, page_obj.as_bytes());
        let content_bytes = content.as_bytes();
        let mut stream_obj =
            format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        stream_obj.extend_from_slice(content_bytes);
        stream_obj.extend_from_slice(b"endstream");
        push_obj(content_num, &stream_obj);
    }

    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", object_count + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets[1..] {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            object_count + 1
        )
        .as_bytes(),
    );
    out
}

fn build_pdf_bytes(content: &str, page: (f64, f64), images: &[PdfImage]) -> Vec<u8> {
    build_pdf_pages_bytes(&[(content.to_string(), page)], images)
}

/// 把一组几何按映射绘制到一页 PDF 内容流中（共享 `images` 资源表）。
fn emit_geometries(
    content: &mut String,
    geometries: &[Geometry],
    fit: &PrintFit,
    text_style: &TextStyle,
    images: &mut PdfImages,
) {
    let density = (fit.scale * 2.0).max(1.0);
    content.push_str("0.6 w 0 0 0 RG 0 0 0 rg\n");
    for geometry in geometries {
        if let Geometry::Hatch(hatch) = geometry {
            if hatch.is_solid_fill() {
                let loops = cad_render::solid_hatch_loops(hatch);
                if !loops.is_empty() {
                    content.push_str("0 0 0 rg\n");
                    for points in &loops {
                        for (index, point) in points.iter().enumerate() {
                            let (x, y) = fit.map(*point);
                            if index == 0 {
                                content.push_str(&format!("{x:.2} {y:.2} m "));
                            } else {
                                content.push_str(&format!("{x:.2} {y:.2} l "));
                            }
                        }
                        content.push_str("h\n");
                    }
                    // PDF 奇偶填充规则自动扣除孤岛
                    content.push_str("f*\n");
                    content.push_str("0 0 0 RG\n");
                }
            }
        }
        let mut segments = Vec::new();
        tessellate_geometry(geometry, density, &mut segments);
        for segment in segments {
            let (x1, y1) = fit.map(segment.start);
            let (x2, y2) = fit.map(segment.end);
            content.push_str(&format!("{x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S\n"));
        }
        match geometry {
            Geometry::Text(text) => {
                emit_text(
                    content,
                    fit,
                    text.position,
                    text.height,
                    &text.content,
                    text_style,
                );
            }
            Geometry::Dimension(dimension) => {
                let graphics = dimension.graphics();
                emit_text(
                    content,
                    fit,
                    graphics.text_anchor,
                    graphics.text_height,
                    &graphics.text,
                    text_style,
                );
            }
            Geometry::Leader(leader) => {
                if !leader.text.trim().is_empty() {
                    emit_text(
                        content,
                        fit,
                        leader.text_anchor(),
                        leader.text_height,
                        &leader.text,
                        text_style,
                    );
                }
            }
            Geometry::Table(table) => {
                for row in 0..table.rows {
                    for col in 0..table.cols {
                        let text = table.cell(row, col);
                        if !text.is_empty() {
                            emit_text(
                                content,
                                fit,
                                table.cell_center(row, col),
                                table.text_height,
                                text,
                                text_style,
                            );
                        }
                    }
                }
            }
            Geometry::Image(image) => {
                let (key, pdf_image) = if image.is_pdf_underlay() {
                    let page = image.pdf_page_index();
                    let key = format!("{}#page{page}", image.path);
                    let encoded =
                        cad_render::render_pdf_page(&image.path, page, 2000).and_then(|raster| {
                            encode_rgba_to_pdf_image(&raster.pixels, raster.width, raster.height)
                        });
                    (key, encoded)
                } else {
                    (image.path.clone(), encode_pdf_image(&image.path))
                };
                if pdf_image.is_none() {
                    tracing::warn!(path = %image.path, page = image.pdf_page_index(), "failed to rasterize image/PDF underlay for PDF output");
                }
                let name = pdf_image.map(|pdf_image| images.insert(&key, pdf_image));
                if let Some(name) = name {
                    let corners = image.corners();
                    let mapped: Vec<(f64, f64)> =
                        corners.iter().map(|&corner| fit.map(corner)).collect();
                    let (bl, br, _tr, tl) = (mapped[0], mapped[1], mapped[2], mapped[3]);
                    let a = br.0 - bl.0;
                    let b = br.1 - bl.1;
                    let c = tl.0 - bl.0;
                    let d = tl.1 - bl.1;
                    content.push_str(&format!(
                        "q {a:.2} {b:.2} {c:.2} {d:.2} {:.2} {:.2} cm /Im{name} Do Q\n",
                        bl.0, bl.1
                    ));
                }
            }
            _ => {}
        }
    }
}

fn current_text_style(doc: &Document) -> TextStyle {
    doc.current_text_style()
        .cloned()
        .unwrap_or_else(TextStyle::standard)
}

/// 生成当前文档的矢量 PDF 字节（模型空间单页，按页面设置自动适配）。
pub(crate) fn build_pdf(doc: &Document, setup: &PrintSetup) -> Vec<u8> {
    let geometries = collect_geometries(doc);
    let page = setup.page_size();
    let text_style = current_text_style(doc);
    let Some(bounds) = bounds_of(&geometries) else {
        return build_pdf_bytes("", page, &[]);
    };
    let fit = fit_bounds(&bounds, setup);
    let mut content = String::new();
    let mut images = PdfImages::default();
    emit_geometries(&mut content, &geometries, &fit, &text_style, &mut images);
    build_pdf_bytes(&content, page, &images.list)
}

/// 毫米 → PDF 点。
const MM_TO_PT: f64 = 72.0 / 25.4;

/// 由布局与视口构造视口映射：世界坐标 → 页面 pt（原点左下）。
fn viewport_fit(viewport: &cad_core::Viewport) -> PrintFit {
    let scale = viewport.scale * MM_TO_PT;
    PrintFit {
        scale,
        offset_x: (viewport.center.x - viewport.model_center.x * viewport.scale) * MM_TO_PT,
        offset_y: (viewport.center.y - viewport.model_center.y * viewport.scale) * MM_TO_PT,
        min: Point2::new(0.0, 0.0),
    }
}

/// 按文档中的全部布局生成多页 PDF（每个布局一页，每个视口按比例映射并裁剪到视口范围）。
/// 文档没有布局时回退到模型空间单页打印结果。
pub(crate) fn build_layouts_pdf(doc: &Document) -> Vec<u8> {
    let layouts = doc.layouts();
    if layouts.is_empty() {
        return build_pdf(doc, &PrintSetup::default());
    }
    let geometries = collect_geometries(doc);
    let text_style = current_text_style(doc);
    let mut images = PdfImages::default();
    let mut pages: Vec<(String, (f64, f64))> = Vec::with_capacity(layouts.len());
    for layout in layouts {
        let page_w_mm = if layout.paper_width.is_finite() && layout.paper_width > 0.0 {
            layout.paper_width
        } else {
            297.0
        };
        let page_h_mm = if layout.paper_height.is_finite() && layout.paper_height > 0.0 {
            layout.paper_height
        } else {
            210.0
        };
        let page_pt = (page_w_mm * MM_TO_PT, page_h_mm * MM_TO_PT);
        let mut content = String::new();
        for viewport in &layout.viewports {
            if viewport.validate().is_err() {
                continue;
            }
            let left = (viewport.center.x - viewport.width * 0.5) * MM_TO_PT;
            let bottom = (viewport.center.y - viewport.height * 0.5) * MM_TO_PT;
            let width = viewport.width * MM_TO_PT;
            let height = viewport.height * MM_TO_PT;
            if !(left.is_finite()
                && bottom.is_finite()
                && width.is_finite()
                && height.is_finite()
                && width > 0.0
                && height > 0.0)
            {
                continue;
            }
            let fit = viewport_fit(viewport);
            content.push_str(&format!(
                "q {left:.2} {bottom:.2} {width:.2} {height:.2} re W n\n"
            ));
            emit_geometries(&mut content, &geometries, &fit, &text_style, &mut images);
            content.push_str("Q\n");
        }
        pages.push((content, page_pt));
    }
    build_pdf_pages_bytes(&pages, &images.list)
}

/// 输出按布局分页的多页 PDF 文件。
pub(crate) fn write_layouts_pdf_file(doc: &Document, path: &Path) -> Result<(), String> {
    let bytes = build_layouts_pdf(doc);
    std::fs::write(path, bytes).map_err(|error| format!("写入 PDF 失败: {error}"))
}

/// 打印预览窗口的最大逻辑尺寸（px）。
pub(crate) const PREVIEW_MAX_W: f64 = 520.0;
pub(crate) const PREVIEW_MAX_H: f64 = 360.0;

/// 预览逻辑缩放（逻辑像素 / pt）。
pub(crate) fn preview_scale(setup: &PrintSetup) -> f64 {
    let page = setup.page_size();
    (PREVIEW_MAX_W / page.0)
        .min(PREVIEW_MAX_H / page.1)
        .max(1e-6)
}

/// 打印预览缓存失效判断键（文档、页面设置或关联路径变化时重建）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PreviewKey {
    generation: u64,
    revision: u64,
    paper: PaperSize,
    landscape: bool,
    margin_bits: u64,
    path: Option<std::path::PathBuf>,
}

impl PreviewKey {
    pub(crate) fn new(
        generation: u64,
        revision: u64,
        setup: &PrintSetup,
        path: Option<&Path>,
    ) -> Self {
        Self {
            generation,
            revision,
            paper: setup.paper,
            landscape: setup.landscape,
            margin_bits: setup.margin_mm.to_bits(),
            path: path.map(|p| p.to_path_buf()),
        }
    }
}

/// 预览中叠加绘制的文字（页面坐标，单位 pt，原点左下、y 向上）。
pub(crate) struct PreviewText {
    pub x_pt: f64,
    pub y_pt: f64,
    pub font_size_pt: f64,
    pub content: String,
}

/// 打印预览缓存：几何一次性光栅化到纹理，避免每帧重新收集/离散十万级实体。
pub(crate) struct PreviewCache {
    pub key: PreviewKey,
    pub texture: eframe::egui::TextureHandle,
    pub fitted: bool,
    pub geometry_count: usize,
    pub page: (f64, f64),
    pub texts: Vec<PreviewText>,
}

/// 后台线程计算出的预览位图数据（尚未上传为 egui 纹理，可安全跨线程传递）。
pub(crate) struct PreviewRaw {
    pub key: PreviewKey,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub fitted: bool,
    pub geometry_count: usize,
    pub page: (f64, f64),
    pub texts: Vec<PreviewText>,
}

/// 在 RGBA 像素缓冲上绘制一条 1px 直线（Bresenham，坐标已映射到纹理像素）。
fn raster_line(pixels: &mut [u8], width: usize, height: usize, x0: f64, y0: f64, x1: f64, y1: f64) {
    if width == 0
        || height == 0
        || !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite())
    {
        return;
    }
    let max_x = width as i32 - 1;
    let max_y = height as i32 - 1;
    let clamp_x = |v: i32| v.clamp(0, max_x);
    let clamp_y = |v: i32| v.clamp(0, max_y);
    let mut x0 = clamp_x(x0.round() as i32);
    let mut y0 = clamp_y(y0.round() as i32);
    let x1 = clamp_x(x1.round() as i32);
    let y1 = clamp_y(y1.round() as i32);
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        if x0 >= 0 && y0 >= 0 && (x0 as usize) < width && (y0 as usize) < height {
            let index = ((y0 as usize) * width + (x0 as usize)) * 4;
            pixels[index] = 30;
            pixels[index + 1] = 30;
            pixels[index + 2] = 30;
            pixels[index + 3] = 255;
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

/// 把一张光栅图像/PDF 底图按映射四边形绘制到预览像素缓冲（透明混合到白底）。
#[allow(clippy::too_many_arguments)]
fn blit_preview_image(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    page: (f64, f64),
    tex_scale: f64,
    fit: &PrintFit,
    image: &cad_core::Image,
    raster: &cad_render::ImageRaster,
    max_texels: usize,
) {
    if width == 0 || height == 0 || raster.width == 0 || raster.height == 0 {
        return;
    }
    let corners = image.corners();
    let mapped: Vec<(f64, f64)> = corners.iter().map(|&p| fit.map(p)).collect();
    let (bl, br, _tr, tl) = (mapped[0], mapped[1], mapped[2], mapped[3]);
    let ax = br.0 - bl.0;
    let ay = br.1 - bl.1;
    let bx = tl.0 - bl.0;
    let by = tl.1 - bl.1;
    let det = ax * by - ay * bx;
    if det.abs() < 1e-12 {
        return;
    }
    let opacity = image.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }
    let min_x = mapped
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min)
        .max(0.0);
    let max_x = mapped
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .min(page.0);
    let min_y = mapped
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min)
        .max(0.0);
    let max_y = mapped
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .min(page.1);
    if max_x <= min_x || max_y <= min_y {
        return;
    }
    let px0 = ((min_x * tex_scale).floor() as i64).clamp(0, width as i64 - 1) as usize;
    let px1 = ((max_x * tex_scale).ceil() as i64).clamp(0, width as i64) as usize;
    let py0 = (((page.1 - max_y) * tex_scale).floor() as i64).clamp(0, height as i64 - 1) as usize;
    let py1 = (((page.1 - min_y) * tex_scale).ceil() as i64).clamp(0, height as i64) as usize;
    let area = (px1.saturating_sub(px0)).saturating_mul(py1.saturating_sub(py0));
    // 超大图像按步长采样，避免预览构建占用过多时间
    let step = if area > max_texels {
        ((area as f64 / max_texels as f64).sqrt().ceil() as usize).max(1)
    } else {
        1
    };
    let rw = raster.width as f64;
    let rh = raster.height as f64;
    for py in (py0..py1).step_by(step) {
        for px in (px0..px1).step_by(step) {
            let x_pt = (px as f64 + 0.5) / tex_scale;
            let y_pt = page.1 - (py as f64 + 0.5) / tex_scale;
            let dx = x_pt - bl.0;
            let dy = y_pt - bl.1;
            let u = (dx * by - dy * bx) / det;
            let v = (ax * dy - ay * dx) / det;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let sx = ((u * rw) as usize).min(raster.width as usize - 1);
            let sy = (((1.0 - v) * rh) as usize).min(raster.height as usize - 1);
            let src = (sy * raster.width as usize + sx) * 4;
            if src + 3 >= raster.pixels.len() {
                continue;
            }
            let sa = raster.pixels[src + 3] as f64 / 255.0 * opacity as f64;
            let dst = (py * width + px) * 4;
            for channel in 0..3 {
                let value = pixels[dst + channel] as f64 * (1.0 - sa)
                    + raster.pixels[src + channel] as f64 * sa;
                pixels[dst + channel] = value.round().clamp(0.0, 255.0) as u8;
            }
            pixels[dst + 3] = 255;
        }
    }
}

fn load_preview_raster(image: &cad_core::Image) -> Option<cad_render::ImageRaster> {
    if image.is_pdf_underlay() {
        cad_render::render_pdf_page(&image.path, image.pdf_page_index(), 1000)
    } else {
        let rgba = decode_rgba_limited(&image.path).ok()?;
        let (width, height) = rgba.dimensions();
        if width == 0 || height == 0 {
            return None;
        }
        Some(cad_render::ImageRaster {
            width,
            height,
            pixels: rgba.into_raw(),
        })
    }
}

fn rasterize_solid_fill_preview(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    page: (f64, f64),
    tex_scale: f64,
    fit: &PrintFit,
    hatch: &cad_core::Hatch,
) {
    if width == 0 || height == 0 {
        return;
    }
    let loops = cad_render::solid_hatch_loops(hatch);
    if loops.is_empty() {
        return;
    }
    let mapped: Vec<Vec<(f64, f64)>> = loops
        .iter()
        .map(|points| {
            points
                .iter()
                .map(|&p| {
                    let (x, y) = fit.map(p);
                    (x * tex_scale, (page.1 - y) * tex_scale)
                })
                .collect()
        })
        .collect();
    let min_y = mapped
        .iter()
        .flatten()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min);
    let max_y = mapped
        .iter()
        .flatten()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max);
    if !(min_y.is_finite() && max_y.is_finite()) {
        return;
    }
    let py_start = (min_y.floor() as i64).clamp(0, height as i64 - 1) as usize;
    let py_end = (max_y.ceil() as i64).clamp(1, height as i64) as usize;
    let mut xs: Vec<f64> = Vec::new();
    for py in py_start..py_end {
        let yc = py as f64 + 0.5;
        xs.clear();
        for points in &mapped {
            let n = points.len();
            for index in 0..n {
                let a = points[index];
                let b = points[(index + 1) % n];
                if (a.1 <= yc && b.1 > yc) || (b.1 <= yc && a.1 > yc) {
                    let t = (yc - a.1) / (b.1 - a.1);
                    xs.push(a.0 + (b.0 - a.0) * t);
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        let mut index = 0usize;
        while index + 1 < xs.len() {
            let x0 = xs[index].floor().max(0.0) as i64;
            let x1 = xs[index + 1].ceil().min(width as f64) as i64;
            if x1 > x0 {
                for px in x0 as usize..x1 as usize {
                    let offset = (py * width + px) * 4;
                    if offset + 3 < pixels.len() {
                        pixels[offset] = 0;
                        pixels[offset + 1] = 0;
                        pixels[offset + 2] = 0;
                        pixels[offset + 3] = 255;
                    }
                }
            }
            index += 2;
        }
    }
}

/// 构建打印预览缓存：把当前文档按页面设置一次性栅格化到纹理（长边约 1200px），
/// 之后预览窗口每帧只绘制一张纹理和少量可见文字。大图纸下也不会逐帧重复离散与分配。
pub(crate) fn compute_preview(doc: &Document, setup: &PrintSetup, key: PreviewKey) -> PreviewRaw {
    let geometries = collect_geometries(doc);
    let geometry_count = geometries.len();
    let page = setup.page_size();
    let fit_opt = preview_fit(&geometries, setup);
    let preview_k = preview_scale(setup);
    let tex_scale = 1200.0 / page.0.max(page.1).max(1e-6);
    let width = (page.0 * tex_scale).ceil().max(1.0) as usize;
    let height = (page.1 * tex_scale).ceil().max(1.0) as usize;
    // 白色不透明背景
    let mut pixels = vec![255u8; width * height * 4];
    let mut texts: Vec<PreviewText> = Vec::new();
    if let Some(fit) = fit_opt {
        let density = (fit.scale * tex_scale).max(1e-6);
        // 先绘制底图（光栅图像 / PDF 底图），再叠加矢量线条
        for geometry in &geometries {
            if let Geometry::Image(image) = geometry {
                if let Some(raster) = load_preview_raster(image) {
                    blit_preview_image(
                        &mut pixels,
                        width,
                        height,
                        page,
                        tex_scale,
                        &fit,
                        image,
                        &raster,
                        2_000_000,
                    );
                }
            }
        }
        // 实心填充先于线条栅格化（奇偶规则扣除孤岛）
        for geometry in &geometries {
            if let Geometry::Hatch(hatch) = geometry {
                if hatch.is_solid_fill() {
                    rasterize_solid_fill_preview(
                        &mut pixels,
                        width,
                        height,
                        page,
                        tex_scale,
                        &fit,
                        hatch,
                    );
                }
            }
        }
        let mut segments: Vec<cad_core::Segment> = Vec::new();
        for geometry in &geometries {
            segments.clear();
            tessellate_geometry(geometry, density, &mut segments);
            for segment in &segments {
                if segment.start == segment.end {
                    continue;
                }
                let (px0, py0) = fit.map(segment.start);
                let (px1, py1) = fit.map(segment.end);
                raster_line(
                    &mut pixels,
                    width,
                    height,
                    px0 * tex_scale,
                    (page.1 - py0) * tex_scale,
                    px1 * tex_scale,
                    (page.1 - py1) * tex_scale,
                );
            }
        }
        for (position, height_world, content) in collect_texts(&geometries) {
            if content.is_empty() {
                continue;
            }
            let font_size_pt = height_world * fit.scale;
            if font_size_pt * preview_k < 1.0 {
                continue;
            }
            let (px, py) = fit.map(position);
            texts.push(PreviewText {
                x_pt: px,
                y_pt: py,
                font_size_pt,
                content,
            });
            if texts.len() >= 4000 {
                break;
            }
        }
    }
    PreviewRaw {
        key,
        width,
        height,
        pixels,
        fitted: fit_opt.is_some(),
        geometry_count,
        page,
        texts,
    }
}

/// 在主线程把后台计算好的预览位图上传为 egui 纹理。
pub(crate) fn upload_preview_cache(ctx: &eframe::egui::Context, raw: PreviewRaw) -> PreviewCache {
    let image =
        eframe::egui::ColorImage::from_rgba_unmultiplied([raw.width, raw.height], &raw.pixels);
    let texture = ctx.load_texture(
        "rustcad_print_preview",
        image,
        eframe::egui::TextureOptions::LINEAR,
    );
    PreviewCache {
        key: raw.key,
        texture,
        fitted: raw.fitted,
        geometry_count: raw.geometry_count,
        page: raw.page,
        texts: raw.texts,
    }
}

pub(crate) fn write_pdf_file(
    doc: &Document,
    setup: &PrintSetup,
    path: &Path,
) -> Result<(), String> {
    let bytes = build_pdf(doc, setup);
    std::fs::write(path, bytes).map_err(|error| format!("写入 PDF 失败: {error}"))
}

/// 后台导出入口：从 `ProjectData` 快照重建文档并输出单页或多页布局 PDF。
pub(crate) fn write_pdf_snapshot(
    project: cad_core::ProjectData,
    setup: PrintSetup,
    path: &Path,
    layouts: bool,
) -> Result<(), String> {
    let doc =
        Document::from_project(project).map_err(|error| format!("重建文档快照失败: {error}"))?;
    if layouts {
        write_layouts_pdf_file(&doc, path)
    } else {
        write_pdf_file(&doc, &setup, path)
    }
}

/// 批量发布 PDF 的结果。
#[derive(Debug, Default)]
pub(crate) struct BatchPublishReport {
    pub success: usize,
    pub failures: Vec<String>,
}

/// 批量发布 PDF（后台线程调用）：逐个读取 .rcad/.dxf 并输出单页模型空间 PDF。
pub(crate) fn publish_pdfs_batch(
    paths: &[String],
    dir: &Path,
    setup: &PrintSetup,
) -> BatchPublishReport {
    let mut report = BatchPublishReport::default();
    for path_string in paths {
        let path = Path::new(path_string);
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let document = if ext == "dxf" {
            cad_io::import_dxf_file(path)
                .map(|import| import.document)
                .map_err(|error| error.to_string())
        } else {
            cad_io::load_from_file(path).map_err(|error| error.to_string())
        };
        let document = match document {
            Ok(doc) => doc,
            Err(error) => {
                report.failures.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let bytes = build_pdf(&document, setup);
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("drawing");
        let out_path = dir.join(format!("{stem}.pdf"));
        match std::fs::write(&out_path, bytes) {
            Ok(()) => report.success += 1,
            Err(error) => report.failures.push(format!("{}: {error}", path.display())),
        }
    }
    report
}

/// 预览用：映射函数（与 PDF 页坐标一致，界面绘制时再翻转 y）。
pub(crate) fn preview_fit(geometries: &[Geometry], setup: &PrintSetup) -> Option<PrintFit> {
    let bounds = bounds_of(geometries)?;
    Some(fit_bounds(&bounds, setup))
}

/// 从已展开的几何中提取需要打印的文字（实体文字、标注、引线与表格）。
pub(crate) fn collect_texts(geometries: &[Geometry]) -> Vec<(Point2, f64, String)> {
    let mut out = Vec::new();
    for geometry in geometries {
        match geometry {
            Geometry::Text(text) => {
                out.push((text.position, text.height, text.content.clone()));
            }
            Geometry::Dimension(dimension) => {
                let graphics = dimension.graphics();
                out.push((graphics.text_anchor, graphics.text_height, graphics.text));
            }
            Geometry::Leader(leader) => {
                if !leader.text.trim().is_empty() {
                    out.push((
                        leader.text_anchor(),
                        leader.text_height,
                        leader.text.clone(),
                    ));
                }
            }
            Geometry::Table(table) => {
                for row in 0..table.rows {
                    for col in 0..table.cols {
                        let content = table.cell(row, col);
                        if !content.is_empty() {
                            out.push((
                                table.cell_center(row, col),
                                table.text_height,
                                content.to_string(),
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// 直接打印的结果。
#[allow(dead_code)] // Linux 回退路径不会产生 Cancelled
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrintOutcome {
    /// 已提交到打印机队列。
    Printed,
    /// 用户在打印对话框中取消。
    Cancelled,
}

/// 唤起系统打印并打印当前文档：Windows 下弹出系统打印对话框（选择打印机/份数/属性）后
/// 通过 GDI 直接打印；其他平台尝试调用 `lp` 打印临时 PDF。
#[cfg(windows)]
pub(crate) fn print_document(doc: &Document, setup: &PrintSetup) -> Result<PrintOutcome, String> {
    win::print_document(doc, setup)
}

#[cfg(not(windows))]
pub(crate) fn print_document(doc: &Document, setup: &PrintSetup) -> Result<PrintOutcome, String> {
    let geometries = collect_geometries(doc);
    if preview_fit(&geometries, setup).is_none() {
        return Err("当前没有可见图形可打印".to_string());
    }
    let bytes = build_pdf(doc, setup);
    let path = std::env::temp_dir().join(format!("rustcad-print-{}.pdf", std::process::id()));
    std::fs::write(&path, bytes).map_err(|error| format!("写入临时 PDF 失败: {error}"))?;
    let result = std::process::Command::new("lp").arg(&path).status();
    let _ = std::fs::remove_file(&path);
    match result {
        Ok(status) if status.success() => Ok(PrintOutcome::Printed),
        Ok(_) => Err("lp 打印命令返回失败".to_string()),
        Err(error) => Err(format!(
            "当前平台未找到打印命令 lp：{error}；可改用“输出 PDF”"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{Point2, Text, pt};

    #[test]
    fn collect_texts_extracts_entities_and_tables() {
        let text = Geometry::Text(Text::new(pt(1.0, 2.0), 10.0, "标题"));
        let mut table = cad_core::Table {
            origin: pt(0.0, 0.0),
            rotation: 0.0,
            rows: 2,
            cols: 2,
            row_height: 10.0,
            col_width: 20.0,
            text_height: 5.0,
            cells: vec![String::new(); 4],
        };
        table.cells[0] = "A1".to_string();
        let texts = collect_texts(&[text, Geometry::Table(table)]);
        assert!(texts.iter().any(|(pos, height, content)| {
            *pos == pt(1.0, 2.0) && (*height - 10.0).abs() < 1e-9 && content == "标题"
        }));
        assert!(texts.iter().any(|(_, _, content)| content == "A1"));
    }

    #[test]
    fn empty_document_print_reports_no_visible_geometry() {
        let doc = Document::new();
        let error = print_document(&doc, &PrintSetup::default()).unwrap_err();
        assert!(error.contains("没有可见图形"), "{error}");
    }

    #[test]
    fn pdf_embeds_cjk_text_as_vector_outlines() {
        if !vector_text_available() {
            return;
        }
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Text(Text::new(pt(0.0, 0.0), 10.0, "中文测试")),
                tx.default_layer(),
            )
        })
        .unwrap();
        let bytes = build_pdf(&doc, &PrintSetup::default());
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            text.contains(" c\n") || text.contains(" l\n"),
            "expected vector outline operators for CJK text"
        );
        assert!(
            !text.contains("(?) Tj"),
            "CJK text must not fall back to '?'"
        );
    }

    #[test]
    fn text_style_params_apply_width_and_oblique() {
        let mut style = TextStyle::standard();
        let (width, shear) = text_style_params(&style);
        assert!((width - 1.0).abs() < 1e-9 && shear.abs() < 1e-9);
        style.width_factor = 1.75;
        style.oblique_angle = 15.0;
        let (width, shear) = text_style_params(&style);
        assert!((width - 1.75).abs() < 1e-9);
        assert!((shear - 15f64.to_radians().tan()).abs() < 1e-6);
        // 非法值回退到默认参数，避免生成坏 PDF
        style.width_factor = -1.0;
        style.oblique_angle = f64::NAN;
        let (width, shear) = text_style_params(&style);
        assert!((width - 1.0).abs() < 1e-9 && shear.abs() < 1e-9);
    }

    #[test]
    fn pdf_applies_custom_text_style() {
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.save_text_style(TextStyle {
                name: "Wide".to_string(),
                font_family: "Arial".to_string(),
                height: 0.0,
                width_factor: 2.0,
                oblique_angle: 12.0,
            })?;
            tx.set_current_text_style("Wide")
        })
        .unwrap();
        doc.transact(|tx| {
            let layer = tx.default_layer();
            tx.add_entity(
                Geometry::Text(Text::new(pt(0.0, 0.0), 10.0, "Wide Text")),
                layer,
            )
        })
        .unwrap();
        let styled = build_pdf(&doc, &PrintSetup::default());
        let mut plain_doc = Document::new();
        plain_doc
            .transact(|tx| {
                let layer = tx.default_layer();
                tx.add_entity(
                    Geometry::Text(Text::new(pt(0.0, 0.0), 10.0, "Wide Text")),
                    layer,
                )
            })
            .unwrap();
        let plain = build_pdf(&plain_doc, &PrintSetup::default());
        assert_ne!(
            styled, plain,
            "custom text style must change the generated PDF"
        );
    }

    #[test]
    fn pdf_snapshot_export_and_batch_publish_partial_failures() {
        let dir = std::env::temp_dir().join(format!(
            "rustcad-batch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir).unwrap();
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Line(cad_core::Segment::new(pt(0.0, 0.0), pt(50.0, 20.0))),
                tx.default_layer(),
            )
        })
        .unwrap();
        let good = dir.join("good.rcad");
        cad_io::save_to_file(&doc, &good).unwrap();
        let bad = dir.join("bad.rcad");
        std::fs::write(&bad, b"not a zip archive").unwrap();

        let direct = dir.join("snapshot.pdf");
        write_pdf_snapshot(doc.to_project(), PrintSetup::default(), &direct, false).unwrap();
        let bytes = std::fs::read(&direct).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));

        let paths = vec![
            good.to_string_lossy().to_string(),
            bad.to_string_lossy().to_string(),
            dir.join("missing.rcad").to_string_lossy().to_string(),
        ];
        let report = publish_pdfs_batch(&paths, &out_dir, &PrintSetup::default());
        assert_eq!(report.success, 1);
        assert_eq!(report.failures.len(), 2);
        assert!(report.failures[0].contains("bad.rcad"));
        assert!(out_dir.join("good.pdf").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_decode_limits_reject_oversized_dimensions() {
        let dir = std::env::temp_dir().join(format!(
            "rustcad-img-limit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wide.png");
        let img = image::RgbImage::from_pixel(17_000, 1, image::Rgb([255, 0, 0]));
        img.save(&path).unwrap();
        let error = decode_rgba_limited(&path.to_string_lossy()).unwrap_err();
        assert!(error.contains("超出大小限制"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_preview_produces_bitmap_and_texts() {
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Text(Text::new(pt(10.0, 10.0), 5.0, "预览")),
                tx.default_layer(),
            )
        })
        .unwrap();
        let setup = PrintSetup::default();
        let key = PreviewKey::new(1, doc.revision().value(), &setup, None);
        let raw = compute_preview(&doc, &setup, key);
        assert!(raw.width > 0 && raw.height > 0);
        assert!(raw.fitted);
        assert_eq!(raw.geometry_count, 1);
        assert!(raw.texts.iter().any(|text| text.content == "预览"));
        assert!(raw.pixels.len() == raw.width * raw.height * 4);
    }

    #[test]
    fn write_pdf_snapshot_supports_multiple_layouts() {
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Line(cad_core::Segment::new(pt(0.0, 0.0), pt(10.0, 10.0))),
                tx.default_layer(),
            )?;
            tx.save_layout(cad_core::Layout {
                name: "A4".to_string(),
                paper_width: 297.0,
                paper_height: 210.0,
                viewports: vec![cad_core::Viewport {
                    center: pt(148.5, 105.0),
                    width: 200.0,
                    height: 120.0,
                    model_center: pt(5.0, 5.0),
                    scale: 1.0,
                }],
            })
        })
        .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "rustcad-snapshot-pdf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("layouts.pdf");
        write_pdf_snapshot(doc.to_project(), PrintSetup::default(), &path, true).unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).to_string();
        assert!(text.contains("/Count 1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_exports_all_layouts_as_multipage() {
        let mut doc = Document::new();
        doc.transact(|tx| {
            let layer = tx.default_layer();
            tx.add_entity(
                Geometry::Line(cad_core::Segment::new(pt(0.0, 0.0), pt(100.0, 50.0))),
                layer,
            )?;
            tx.save_layout(cad_core::Layout {
                name: "A4".to_string(),
                paper_width: 297.0,
                paper_height: 210.0,
                viewports: vec![cad_core::Viewport {
                    center: pt(148.5, 105.0),
                    width: 200.0,
                    height: 120.0,
                    model_center: pt(50.0, 25.0),
                    scale: 1.0,
                }],
            })?;
            tx.save_layout(cad_core::Layout {
                name: "A3".to_string(),
                paper_width: 420.0,
                paper_height: 297.0,
                viewports: vec![cad_core::Viewport {
                    center: pt(210.0, 148.5),
                    width: 300.0,
                    height: 200.0,
                    model_center: pt(50.0, 25.0),
                    scale: 0.5,
                }],
            })
        })
        .unwrap();
        let bytes = build_layouts_pdf(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 2"), "expected two layout pages");
        assert!(text.contains("/MediaBox [0 0 841.89 595.28]"));
        assert!(text.contains("/MediaBox [0 0 1190.55 841.89]"));
        assert!(text.contains("re W n"), "viewports must clip content");
        assert!(text.contains(" l S"), "geometry must be emitted");
    }

    #[test]
    fn pdf_underlay_renders_and_embeds() {
        // 先生成一个包含线条的 PDF 作为底图文件
        let dir = std::env::temp_dir().join(format!("rustcad-pdf-underlay-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pdf_path = dir.join("underlay.pdf");
        let mut source = Document::new();
        source
            .transact(|tx| {
                let layer = tx.default_layer();
                tx.add_entity(
                    Geometry::Line(cad_core::Segment::new(pt(10.0, 10.0), pt(200.0, 150.0))),
                    layer,
                )?;
                tx.add_entity(
                    Geometry::Text(Text::new(pt(100.0, 100.0), 24.0, "PDF")),
                    layer,
                )
            })
            .unwrap();
        std::fs::write(&pdf_path, build_pdf(&source, &PrintSetup::default())).unwrap();
        let path_string = pdf_path.to_string_lossy().to_string();
        let info = cad_render::pdf_page_info(&path_string, 0).expect("pdf info");
        assert_eq!(info.page_count, 1);
        assert!(info.width_pt > 100.0 && info.height_pt > 100.0);
        let raster = cad_render::render_pdf_page(&path_string, 0, 400).expect("render pdf");
        assert!(raster.width > 0 && raster.height > 0);
        let non_white = raster
            .pixels
            .chunks_exact(4)
            .any(|p| p[0] < 240 || p[1] < 240 || p[2] < 240);
        assert!(non_white, "rendered underlay should contain ink");

        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Image(cad_core::Image {
                    path: path_string.clone(),
                    insertion: pt(0.0, 0.0),
                    width: 200.0,
                    height: 150.0,
                    rotation: 0.0,
                    opacity: 0.6,
                    pdf_page: Some(0),
                }),
                tx.default_layer(),
            )
        })
        .unwrap();
        let bytes = build_pdf(&doc, &PrintSetup::default());
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("/Im0 Do"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_embeds_raster_images() {
        let dir = std::env::temp_dir().join(format!("rustcad-pdf-img-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("img.png");
        let img = image::RgbImage::from_pixel(4, 3, image::Rgb([255, 0, 0]));
        img.save(&path).unwrap();
        let mut doc = Document::new();
        doc.transact(|tx| {
            tx.add_entity(
                Geometry::Image(cad_core::Image {
                    path: path.display().to_string(),
                    insertion: pt(0.0, 0.0),
                    width: 10.0,
                    height: 8.0,
                    rotation: 0.0,
                    opacity: 1.0,
                    pdf_page: None,
                }),
                tx.default_layer(),
            )
        })
        .unwrap();
        let bytes = build_pdf(&doc, &PrintSetup::default());
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("/Filter /DCTDecode"));
        assert!(text.contains("/Width 4 /Height 3"));
        assert!(text.contains("/Im0 Do"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_image_and_bad_pdf_underlay_do_not_panic() {
        let dir = std::env::temp_dir().join(format!(
            "rustcad-print-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let bad_pdf = dir.join("bad.pdf");
        std::fs::write(&bad_pdf, b"not a pdf").unwrap();
        let mut doc = Document::new();
        doc.transact(|tx| {
            let layer = tx.default_layer();
            tx.add_entity(
                Geometry::Image(cad_core::Image {
                    path: dir.join("missing.png").to_string_lossy().to_string(),
                    insertion: pt(0.0, 0.0),
                    width: 10.0,
                    height: 10.0,
                    rotation: 0.0,
                    opacity: 1.0,
                    pdf_page: None,
                }),
                layer,
            )?;
            tx.add_entity(
                Geometry::Image(cad_core::Image {
                    path: bad_pdf.to_string_lossy().to_string(),
                    insertion: pt(20.0, 0.0),
                    width: 10.0,
                    height: 10.0,
                    rotation: 0.0,
                    opacity: 1.0,
                    pdf_page: Some(0),
                }),
                layer,
            )
        })
        .unwrap();
        let bytes = build_pdf(&doc, &PrintSetup::default());
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(!text.contains("/Subtype /Image"));
        // 预览底图加载失败也不应 panic
        for geometry in collect_geometries(&doc) {
            if let Geometry::Image(image) = geometry {
                assert!(load_preview_raster(&image).is_none());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raster_line_draws_pixels_and_clips_safely() {
        let mut pixels = vec![255u8; 4 * 4 * 4];
        raster_line(&mut pixels, 4, 4, 0.0, 0.0, 3.0, 3.0);
        let dark = pixels.chunks_exact(4).filter(|p| p[0] < 128).count();
        assert!(dark >= 4, "diagonal should darken pixels: {dark}");
        // 超出范围的坐标不应 panic
        raster_line(&mut pixels, 4, 4, -100.0, -100.0, 100.0, 100.0);
        raster_line(&mut pixels, 4, 4, f64::NAN, 0.0, 3.0, 3.0);
        // 0 尺寸缓冲直接返回
        let mut empty = Vec::new();
        raster_line(&mut empty, 0, 0, 0.0, 0.0, 1.0, 1.0);
    }

    #[test]
    fn preview_key_changes_with_setup_and_path() {
        let setup = PrintSetup::default();
        let a = PreviewKey::new(1, 2, &setup, Some(Path::new("a.rcad")));
        let b = PreviewKey::new(1, 2, &setup, Some(Path::new("a.rcad")));
        assert_eq!(a, b);
        let mut changed = setup;
        changed.landscape = !changed.landscape;
        assert_ne!(
            a,
            PreviewKey::new(1, 2, &changed, Some(Path::new("a.rcad")))
        );
        assert_ne!(a, PreviewKey::new(1, 3, &setup, Some(Path::new("a.rcad"))));
        assert_ne!(a, PreviewKey::new(1, 2, &setup, None));
    }

    #[test]
    fn bounds_and_fit_handle_points() {
        let point = Geometry::Point(Point2::new(5.0, -3.0));
        let geometries = vec![point];
        let fit = preview_fit(&geometries, &PrintSetup::default()).expect("fit");
        let (x, y) = fit.map(pt(5.0, -3.0));
        assert!(x.is_finite() && y.is_finite());
    }
}
