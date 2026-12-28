//! 打印预览与矢量 PDF 输出（A4，不依赖额外 crate）。

#[cfg(windows)]
mod win;

use cad_core::{Aabb, Document, Geometry, Point2, estimate_text_width};
use cad_render::tessellate_geometry;
use std::path::Path;
use std::sync::OnceLock;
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

static VECTOR_FONT: OnceLock<Option<VectorFont>> = OnceLock::new();

fn vector_font() -> Option<&'static VectorFont> {
    VECTOR_FONT
        .get_or_init(|| {
            let candidates: &[(&str, u32)] = if cfg!(windows) {
                &[
                    ("C:/Windows/Fonts/msyh.ttc", 0),
                    ("C:/Windows/Fonts/msyh.ttf", 0),
                    ("C:/Windows/Fonts/simhei.ttf", 0),
                    ("C:/Windows/Fonts/simsun.ttc", 0),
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
            };
            for (path, index) in candidates {
                if let Ok(data) = std::fs::read(path) {
                    if Face::parse(&data, *index).is_ok() {
                        return Some(VectorFont {
                            data,
                            index: *index,
                        });
                    }
                }
            }
            None
        })
        .as_ref()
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
    current: Option<(f64, f64)>,
}

impl PdfOutline<'_> {
    fn map(&self, x: f32, y: f32) -> (f64, f64) {
        (
            self.pen_x + x as f64 * self.scale,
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

/// 把含非 ASCII 的文字用系统字体的字形轮廓绘制为 PDF 矢量路径（无需嵌入字体）。
fn emit_vector_text(
    content: &mut String,
    fit: &PrintFit,
    position: Point2,
    height: f64,
    text: &str,
) -> bool {
    let Some(font) = vector_font() else {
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
    let start_x = px - total_units * scale * 0.5;
    let baseline_y = py - font_size * 0.35;
    content.push_str("0 0 0 rg\n");
    let mut pen_units = 0.0;
    for (gid, advance) in glyphs {
        if let Some(gid) = gid {
            let mut outline = PdfOutline {
                out: content,
                pen_x: start_x + pen_units * scale,
                baseline_y,
                scale,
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

fn emit_text(content: &mut String, fit: &PrintFit, position: Point2, height: f64, text: &str) {
    let font_size = height * fit.scale;
    if !(font_size.is_finite() && font_size >= 1.0) || text.is_empty() {
        return;
    }
    // 含中文等非 ASCII 字符时优先转曲，确保 PDF 显示正确
    if !text.is_ascii() && emit_vector_text(content, fit, position, height, text) {
        return;
    }
    let escaped = escape_pdf_text(text);
    let width = estimate_text_width(&escaped, font_size);
    let (px, py) = fit.map(position);
    let x = px - width * 0.5;
    let y = py - font_size * 0.35;
    content.push_str(&format!(
        "BT /F1 {font_size:.2} Tf {x:.2} {y:.2} Td ({escaped}) Tj ET\n"
    ));
}

struct PdfImage {
    data: Vec<u8>,
    width: u32,
    height: u32,
}

/// 读取并编码为 PDF 内嵌 JPEG（透明区域合成到白色背景）。
fn encode_pdf_image(path: &str) -> Option<PdfImage> {
    let decoded = image::ImageReader::open(path).ok()?.decode().ok()?;
    let rgba = decoded.to_rgba8();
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

fn build_pdf_bytes(content: &str, page: (f64, f64), images: &[PdfImage]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let object_count = 5 + images.len();
    let mut offsets = vec![0usize; object_count + 1];
    let mut push_obj = |num: usize, body: &[u8]| {
        offsets[num] = out.len();
        out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    push_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let xobjects = if images.is_empty() {
        String::new()
    } else {
        let entries: Vec<String> = images
            .iter()
            .enumerate()
            .map(|(index, _)| format!("/Im{index} {} 0 R", 6 + index))
            .collect();
        format!(" /XObject << {} >>", entries.join(" "))
    };
    let page_obj = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 5 0 R >>{} >> /Contents 4 0 R >>",
        page.0, page.1, xobjects
    );
    push_obj(3, page_obj.as_bytes());
    let content_bytes = content.as_bytes();
    let mut stream_obj = format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
    stream_obj.extend_from_slice(content_bytes);
    stream_obj.extend_from_slice(b"endstream");
    push_obj(4, &stream_obj);
    push_obj(5, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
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
        push_obj(6 + index, &body);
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

/// 生成当前文档的矢量 PDF 字节（A4，线框 + 文本/标注标签）。
pub(crate) fn build_pdf(doc: &Document, setup: &PrintSetup) -> Vec<u8> {
    let geometries = collect_geometries(doc);
    let page = setup.page_size();
    let Some(bounds) = bounds_of(&geometries) else {
        return build_pdf_bytes("", page, &[]);
    };
    let fit = fit_bounds(&bounds, setup);
    let density = (fit.scale * 2.0).max(1.0);
    let mut content = String::new();
    let mut images: Vec<PdfImage> = Vec::new();
    content.push_str("0.6 w 0 0 0 RG 0 0 0 rg\n");
    for geometry in &geometries {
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
                    &mut content,
                    &fit,
                    text.position,
                    text.height,
                    &text.content,
                );
            }
            Geometry::Dimension(dimension) => {
                let graphics = dimension.graphics();
                emit_text(
                    &mut content,
                    &fit,
                    graphics.text_anchor,
                    graphics.text_height,
                    &graphics.text,
                );
            }
            Geometry::Leader(leader) => {
                emit_text(
                    &mut content,
                    &fit,
                    leader.text_anchor(),
                    leader.text_height,
                    &leader.text,
                );
            }
            Geometry::Table(table) => {
                for row in 0..table.rows {
                    for col in 0..table.cols {
                        let text = table.cell(row, col);
                        if !text.is_empty() {
                            emit_text(
                                &mut content,
                                &fit,
                                table.cell_center(row, col),
                                table.text_height,
                                text,
                            );
                        }
                    }
                }
            }
            Geometry::Image(image) => {
                if let Some(pdf_image) = encode_pdf_image(&image.path) {
                    let corners = image.corners();
                    let mapped: Vec<(f64, f64)> =
                        corners.iter().map(|&corner| fit.map(corner)).collect();
                    let (bl, br, _tr, tl) = (mapped[0], mapped[1], mapped[2], mapped[3]);
                    let a = br.0 - bl.0;
                    let b = br.1 - bl.1;
                    let c = tl.0 - bl.0;
                    let d = tl.1 - bl.1;
                    let name = images.len();
                    images.push(pdf_image);
                    content.push_str(&format!(
                        "q {a:.2} {b:.2} {c:.2} {d:.2} {:.2} {:.2} cm /Im{name} Do Q\n",
                        bl.0, bl.1
                    ));
                }
            }
            _ => {}
        }
    }
    build_pdf_bytes(&content, page, &images)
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

/// 构建打印预览缓存：把当前文档按页面设置一次性栅格化到纹理（长边约 1200px），
/// 之后预览窗口每帧只绘制一张纹理和少量可见文字。大图纸下也不会逐帧重复离散与分配。
pub(crate) fn build_preview_cache(
    ctx: &eframe::egui::Context,
    doc: &Document,
    setup: &PrintSetup,
    key: PreviewKey,
) -> PreviewCache {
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
    let image = eframe::egui::ColorImage::from_rgba_unmultiplied([width, height], &pixels);
    let texture = ctx.load_texture(
        "rustcad_print_preview",
        image,
        eframe::egui::TextureOptions::LINEAR,
    );
    PreviewCache {
        key,
        texture,
        fitted: fit_opt.is_some(),
        geometry_count,
        page,
        texts,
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
                out.push((
                    leader.text_anchor(),
                    leader.text_height,
                    leader.text.clone(),
                ));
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
