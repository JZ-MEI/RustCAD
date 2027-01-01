//! DXF 交换：导入基于 `dxf` crate + 原始组码扫描（HATCH / DIMENSION），导出为 R2000（AC1015）ASCII。
//!
//! 导入支持范围：
//! - 几何：LINE / CIRCLE / ARC / LWPOLYLINE / POLYLINE（含 bulge 圆弧离散）/ TEXT / MTEXT / POINT
//! - 曲线：ELLIPSE（整椭圆保留为 Ellipse，部分椭圆离散为多段线）、SPLINE（拟合点或 NURBS 采样）
//! - 注释：DIMENSION（线性/对齐/角度/半径/直径/坐标）、LEADER（引线）
//! - 填充：HATCH（SOLID 密集线近似；内置图案库；边界 polyline / edge 路径含圆弧、椭圆弧、样条边）
//! - 图像：IMAGE + IMAGEDEF（相对 DXF 目录解析路径，缺失时告警）
//! - 块：嵌套 INSERT、非等比缩放（烘焙展开）、块属性 ATTDEF / ATTRIB
//! - 外部参照：XREF 块按相对路径加载 .dxf / .rcad，并写入 XrefRecord（缺失时告警）
//! - 样式：ACI / 真彩色、线型、线宽（组码 370）、透明度（组码 440）
//!
//! 导出为 R2000 子集：写出 BLOCKS / INSERT / ATTDEF / ATTRIB、图层与实体线宽和透明度；
//! 标注、填充、图像等仍展开为 LINE / LWPOLYLINE / ARC / TEXT 基本图元。

use crate::dxf_raw::{self, RawCommon, RawDimStyle, RawEntityRecord, RawHatchData, RawLayerExtra};
use crate::error::IoError;
use cad_core::doc::point_in_polygon;
use cad_core::{
    Arc, AttributeDefinition, BlockAttributeValue, BlockComponent, BlockDefinition, BlockRef,
    Circle, Color, DEFAULT_LINE_WEIGHT, Dimension, DimensionKind, DimensionStyle, Document,
    DocumentError, Ellipse, EntityId, EntityStyle, Geometry, Hatch, IslandMode, LayerId, Leader,
    LengthUnit, LineType, LinearAxis, NamedDimensionStyle, OrdinateAxis, Point2, Polyline, Segment,
    Spline, Text, TextStyle, Transform2, UnitSettings, Vector2, XrefRecord, distance,
    estimate_text_width, is_valid_lineweight, pt, vec2,
};
use std::collections::HashMap;
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use uuid::Uuid;

/// 单次导入 DXF 文件的最大字节数，防止超大文件占用过多内存。
pub const DXF_IMPORT_MAX_BYTES: usize = 256 * 1024 * 1024;

/// 外部参照最大递归深度。
const MAX_XREF_DEPTH: usize = 4;
/// 块展开/烘焙最大递归深度。
const MAX_BLOCK_DEPTH: usize = 8;

fn ensure_dxf_size(len: usize) -> Result<(), IoError> {
    if len > DXF_IMPORT_MAX_BYTES {
        return Err(IoError::LimitExceeded {
            entry: "DXF".to_string(),
            limit: DXF_IMPORT_MAX_BYTES as u64,
        });
    }
    Ok(())
}

/// DXF 句柄与内部运行时句柄的映射（导入时主要用 `handle_to_*`，导出时主要用 `*_to_handle`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DxfHandleMap {
    pub entity_to_handle: HashMap<EntityId, String>,
    pub handle_to_entity: HashMap<String, EntityId>,
    pub layer_to_handle: HashMap<LayerId, String>,
    pub handle_to_layer: HashMap<String, LayerId>,
}

/// DXF 导入结果。
#[derive(Debug)]
pub struct DxfImport {
    pub document: Document,
    pub handles: DxfHandleMap,
    /// 不支持或被忽略内容的提示（去重汇总）。
    pub warnings: Vec<String>,
}

/// DXF 导出结果。
#[derive(Debug)]
pub struct DxfExport {
    pub text: String,
    pub handles: DxfHandleMap,
}

// ---------- ACI 索引色（近似标准调色板）----------

fn hsv_to_rgb(hue_deg: f64, saturation: f64, value: f64) -> [u8; 3] {
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let c = value * saturation;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = value - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to_u8(r), to_u8(g), to_u8(b)]
}

/// 生成 ACI 1..=255 调色板（10..=249 按 24 色相 × 5 明度 × 2 饱和度近似生成）。
fn aci_palette() -> &'static [[u8; 3]; 256] {
    static PALETTE: OnceLock<[[u8; 3]; 256]> = OnceLock::new();
    PALETTE.get_or_init(|| {
        let mut table = [[0u8; 3]; 256];
        let basics: [[u8; 3]; 9] = [
            [255, 0, 0],
            [255, 255, 0],
            [0, 255, 0],
            [0, 255, 255],
            [0, 0, 255],
            [255, 0, 255],
            [255, 255, 255],
            [128, 128, 128],
            [192, 192, 192],
        ];
        for (i, rgb) in basics.iter().enumerate() {
            table[i + 1] = *rgb;
        }
        let levels = [1.0, 0.65, 0.5, 0.3, 0.15];
        for (index, slot) in table[10..=249].iter_mut().enumerate() {
            let group = index / 10;
            let offset = index % 10;
            let hue = group as f64 * 15.0;
            let value = levels[offset / 2];
            let saturation = if offset % 2 == 0 { 1.0 } else { 0.5 };
            *slot = hsv_to_rgb(hue, saturation, value);
        }
        for (k, gray) in [51u8, 91, 132, 173, 214, 255].iter().enumerate() {
            table[250 + k] = [*gray; 3];
        }
        table
    })
}

/// ACI 索引色 → RGB；索引需在 `1..=255`（负值按绝对值处理）。
pub fn aci_to_rgb(index: i16) -> Option<Color> {
    let idx = index.unsigned_abs() as usize;
    (1..=255)
        .contains(&idx)
        .then(|| Color::from_rgb_array(aci_palette()[idx]))
}

/// RGB → 最接近的 ACI 索引色（`1..=255`）。
pub fn rgb_to_aci(color: Color) -> i16 {
    let target = color.to_rgb_array();
    let mut best = 7i16;
    let mut best_dist = i64::MAX;
    for idx in 1..=255usize {
        let candidate = aci_palette()[idx];
        let d = (0..3)
            .map(|c| {
                let diff = i64::from(target[c]) - i64::from(candidate[c]);
                diff * diff
            })
            .sum::<i64>();
        if d < best_dist {
            best_dist = d;
            best = idx as i16;
        }
    }
    best
}

// ---------- 线型映射 ----------

fn linetype_to_dxf_name(linetype: LineType) -> &'static str {
    match linetype {
        LineType::Continuous => "CONTINUOUS",
        LineType::Dashed => "DASHED",
        LineType::DashDot => "DASHDOT",
        LineType::Dotted => "DOT",
    }
}

fn parse_linetype_name(name: &str) -> Option<LineType> {
    let upper = name.trim().to_ascii_uppercase();
    if upper.is_empty() || upper == "BYLAYER" || upper == "BYBLOCK" {
        return None;
    }
    if upper.contains("DASHDOT") || upper.contains("CENTER") || upper.contains("PHANTOM") {
        Some(LineType::DashDot)
    } else if upper.contains("DASH") || upper.contains("HIDDEN") {
        Some(LineType::Dashed)
    } else if upper.contains("DOT") {
        Some(LineType::Dotted)
    } else if upper.contains("CONTINUOUS") || upper.contains("SOLID") {
        Some(LineType::Continuous)
    } else {
        None
    }
}

// ---------- 通用工具 ----------

fn to_point2(p: &dxf::Point) -> Option<Point2> {
    (p.x.is_finite() && p.y.is_finite()).then(|| pt(p.x, p.y))
}

/// 归一化换行：把 `\r\n`、`\r\r\n`、孤立 `\r` 统一成 `\n`，并去掉开头的 UTF-8 BOM。
fn normalize_dxf_text(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            while matches!(chars.peek(), Some('\r')) {
                chars.next();
            }
            if chars.peek() != Some(&'\n') {
                out.push('\n');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 从字节头部扫描 `$DWGCODEPAGE`（仅按 ASCII 读取组码，不依赖整文件编码）。
fn find_codepage_hint(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(128 * 1024)];
    let text = String::from_utf8_lossy(head);
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim().eq_ignore_ascii_case("$DWGCODEPAGE") {
            while let Some(code_line) = lines.next() {
                let code = code_line.trim();
                if code.is_empty() {
                    continue;
                }
                if code == "3" {
                    if let Some(value) = lines.next() {
                        return Some(value.trim().to_ascii_uppercase());
                    }
                }
                if code == "9" {
                    break;
                }
            }
        }
    }
    None
}

fn encoding_for_codepage(name: &str) -> Option<&'static encoding_rs::Encoding> {
    let upper = name.trim().to_ascii_uppercase();
    let label = match upper.as_str() {
        "ANSI_936" | "GBK" | "GB2312" | "DOS936" => "gbk",
        "ANSI_950" | "BIG5" => "big5",
        "ANSI_932" | "SHIFT_JIS" | "SJIS" => "shift_jis",
        "ANSI_949" | "EUC-KR" => "euc-kr",
        "ANSI_1250" => "windows-1250",
        "ANSI_1251" => "windows-1251",
        "ANSI_1252" => "windows-1252",
        "ANSI_1253" => "windows-1253",
        "ANSI_1254" => "windows-1254",
        "ANSI_1255" => "windows-1255",
        "ANSI_1256" => "windows-1256",
        "ANSI_1257" => "windows-1257",
        "ANSI_1258" => "windows-1258",
        "UTF-8" | "UTF8" => "utf-8",
        _ => return None,
    };
    encoding_rs::Encoding::for_label(label.as_bytes())
}

/// 是否包含 UTF-8 三字节 CJK 字符序列（用于区分旧代码页与 UTF-8 中文）。
fn contains_utf8_cjk(bytes: &[u8]) -> bool {
    let mut index = 0usize;
    while index + 2 < bytes.len() {
        if (0xE4..=0xE9).contains(&bytes[index])
            && (0x80..=0xBF).contains(&bytes[index + 1])
            && (0x80..=0xBF).contains(&bytes[index + 2])
        {
            return true;
        }
        index += 1;
    }
    false
}

/// 解码 DXF 字节：声明了旧代码页（非 UTF-8）时按代码页解码；
/// 否则优先严格 UTF-8，失败后按 `$DWGCODEPAGE`（缺省回退 GBK）解码。
fn decode_dxf_bytes(bytes: &[u8]) -> (String, Vec<String>) {
    let mut warnings = Vec::new();
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(rest).into_owned(), warnings);
    }
    if bytes.iter().all(|byte| *byte < 0x80) {
        return (String::from_utf8_lossy(bytes).into_owned(), warnings);
    }
    let code_page = find_codepage_hint(bytes);
    let declared = code_page.as_deref().and_then(encoding_for_codepage);
    if let (Some(name), None) = (&code_page, declared) {
        warnings.push(format!(
            "未知的 DXF 代码页 {name}，将按 GBK 回退解码（可在导出端另存为 UTF-8）"
        ));
    }
    if let Some(encoding) = declared {
        if encoding != encoding_rs::UTF_8 {
            let valid_utf8 = std::str::from_utf8(bytes).is_ok();
            let prefer_utf8 = valid_utf8 && contains_utf8_cjk(bytes);
            if !prefer_utf8 {
                let (decoded, actual_encoding, had_errors) = encoding.decode(bytes);
                let name = actual_encoding.name().to_ascii_uppercase();
                if had_errors {
                    warnings.push(format!(
                        "检测到旧代码页 DXF，已按 {name} 解码（存在无法识别的字节，已替换为占位符）"
                    ));
                } else {
                    warnings.push(format!("检测到旧代码页 DXF，已按 {name} 解码"));
                }
                return (decoded.into_owned(), warnings);
            }
        }
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_string(), warnings);
    }
    let encoding = declared.unwrap_or(encoding_rs::GBK);
    let (decoded, actual_encoding, had_errors) = encoding.decode(bytes);
    let name = actual_encoding.name().to_ascii_uppercase();
    if had_errors {
        warnings.push(format!(
            "检测到非 UTF-8 编码的 DXF，已按 {name} 解码（存在无法识别的字节，已替换为占位符）"
        ));
    } else {
        warnings.push(format!("检测到非 UTF-8 编码的 DXF，已按 {name} 解码"));
    }
    (decoded.into_owned(), warnings)
}

fn normalize_vec3(x: f64, y: f64, z: f64) -> Option<(f64, f64, f64)> {
    let len = (x * x + y * y + z * z).sqrt();
    (len.is_finite() && len > 1e-12).then_some((x / len, y / len, z / len))
}

fn cross3(a: (f64, f64, f64), b: (f64, f64, f64)) -> (f64, f64, f64) {
    (
        a.1 * b.2 - a.2 * b.1,
        a.2 * b.0 - a.0 * b.2,
        a.0 * b.1 - a.1 * b.0,
    )
}

/// 由 2×2 线性矩阵的两列构造 `Transform2`（SVD 分解为旋转 / 缩放 / 旋转）。
fn transform_from_columns(u: (f64, f64), v: (f64, f64)) -> Transform2 {
    let (ux, uy) = u;
    let (vx, vy) = v;
    let uu = ux * ux + uy * uy;
    let vv = vx * vx + vy * vy;
    let uv = ux * vx + uy * vy;
    if !(uu.is_finite() && vv.is_finite() && uv.is_finite()) || uu <= 1e-24 || vv <= 1e-24 {
        return Transform2::identity();
    }
    let theta = 0.5 * (2.0 * uv).atan2(uu - vv);
    let (sin_t, cos_t) = theta.sin_cos();
    let px = ux * cos_t + vx * sin_t;
    let py = uy * cos_t + vy * sin_t;
    let qx = -ux * sin_t + vx * cos_t;
    let qy = -uy * sin_t + vy * cos_t;
    let sx = px.hypot(py);
    if !(sx.is_finite() && sx > 1e-12) {
        return Transform2::identity();
    }
    let alpha = py.atan2(px);
    let perp_x = -alpha.sin();
    let perp_y = alpha.cos();
    let sy = qx * perp_x + qy * perp_y;
    if !(sy.is_finite() && sy.abs() > 1e-12) {
        return Transform2::identity();
    }
    Transform2::rotation(-theta)
        .then(&Transform2::scaling(sx, sy))
        .then(&Transform2::rotation(alpha))
}

/// OCS→WCS 二维投影变换（AutoCAD 任意轴算法）。
fn ocs_transform_from_normal(normal: &dxf::Vector) -> Transform2 {
    let Some(n) = normalize_vec3(normal.x, normal.y, normal.z) else {
        return Transform2::identity();
    };
    if n.0.abs() < 1e-9 && n.1.abs() < 1e-9 && n.2 > 0.0 {
        return Transform2::identity();
    }
    let ax = if n.0.abs() < 1.0 / 64.0 && n.1.abs() < 1.0 / 64.0 {
        cross3((0.0, 1.0, 0.0), n)
    } else {
        cross3((0.0, 0.0, 1.0), n)
    };
    let Some(ax) = normalize_vec3(ax.0, ax.1, ax.2) else {
        return Transform2::identity();
    };
    let ay = cross3(n, ax);
    transform_from_columns((ax.0, ax.1), (ay.0, ay.1))
}

fn ocs_transform_from_tuple(normal: (f64, f64, f64)) -> Transform2 {
    let v = dxf::Vector::new(normal.0, normal.1, normal.2);
    ocs_transform_from_normal(&v)
}

/// 带高程（组码 38 / 3D 点的 Z）的 OCS→WCS 二维投影：高程沿法向在 XY 上的分量并入偏移。
fn ocs_transform_with_elevation_normal(normal: &dxf::Vector, elevation: f64) -> Transform2 {
    let base = ocs_transform_from_normal(normal);
    if !elevation.is_finite() || elevation == 0.0 {
        return base;
    }
    let Some(n) = normalize_vec3(normal.x, normal.y, normal.z) else {
        return base;
    };
    let shift = vec2(n.0 * elevation, n.1 * elevation);
    if shift.x == 0.0 && shift.y == 0.0 {
        base
    } else {
        base.then(&Transform2::translation(shift))
    }
}

fn ocs_transform_from_tuple_with_elevation(extrusion: [f64; 3], elevation: f64) -> Transform2 {
    let base = ocs_transform_from_tuple((extrusion[0], extrusion[1], extrusion[2]));
    if !elevation.is_finite() || elevation == 0.0 {
        return base;
    }
    let normal = dxf::Vector::new(extrusion[0], extrusion[1], extrusion[2]);
    let Some(n) = normalize_vec3(normal.x, normal.y, normal.z) else {
        return base;
    };
    let shift = vec2(n.0 * elevation, n.1 * elevation);
    if shift.x == 0.0 && shift.y == 0.0 {
        base
    } else {
        base.then(&Transform2::translation(shift))
    }
}

/// 文字样式字体的 DXF 文件名（如 `simsun.ttf`）→ RustCAD 字体族名。
fn font_family_from_dxf(file: &str) -> String {
    let raw = file.trim().trim_matches('"');
    if raw.is_empty() {
        return String::new();
    }
    let lower = raw.to_ascii_lowercase();
    if lower == "txt" || lower.ends_with(".shx") {
        if lower.contains("gbcbig")
            || lower.contains("chineset")
            || lower.contains("hztxt")
            || lower.contains("hzdx")
        {
            return "SimSun".to_string();
        }
        return String::new();
    }
    let file_name = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = file_name
        .rsplit_once('.')
        .map(|(left, _)| left)
        .unwrap_or(file_name);
    match stem.to_ascii_lowercase().as_str() {
        "simsun" => "SimSun".to_string(),
        "simhei" => "SimHei".to_string(),
        "simkai" | "simkai_gb2312" => "KaiTi".to_string(),
        "simfang" => "FangSong".to_string(),
        "msyh" | "msyhbd" => "Microsoft YaHei".to_string(),
        "arial" | "arialbd" | "arialbi" | "ariali" => "Arial".to_string(),
        "times" | "timesbd" | "timesbi" | "timesi" => "Times New Roman".to_string(),
        "cour" | "courbd" | "courbi" | "couri" => "Courier New".to_string(),
        "romans" => String::new(),
        _ => stem.to_string(),
    }
}

fn font_file_from_family(family: &str) -> String {
    let lower = family.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return "txt".to_string();
    }
    if lower.contains("yahei") || lower.contains("微软雅黑") {
        "msyh.ttc".to_string()
    } else if lower.contains("simhei") || lower.contains("黑体") {
        "simhei.ttf".to_string()
    } else if lower.contains("simsun") || lower.contains("宋体") {
        "simsun.ttf".to_string()
    } else if lower.contains("kaiti") || lower.contains("楷体") {
        "simkai.ttf".to_string()
    } else if lower.contains("fangsong") || lower.contains("仿宋") {
        "simfang.ttf".to_string()
    } else if lower.contains("arial") {
        "arial.ttf".to_string()
    } else if lower.contains("times") {
        "times.ttf".to_string()
    } else if lower.contains("courier") {
        "cour.ttf".to_string()
    } else {
        format!("{}.ttf", family.trim())
    }
}

fn collect_text_styles(drawing: &dxf::Drawing) -> Vec<TextStyle> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for style in drawing.styles() {
        let name = style.name.trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let height = if style.text_height.is_finite() && style.text_height >= 0.0 {
            style.text_height
        } else {
            0.0
        };
        let width_factor = if style.width_factor.is_finite() && style.width_factor > 0.0 {
            style.width_factor
        } else {
            1.0
        };
        let oblique_angle = if style.oblique_angle.is_finite() && style.oblique_angle.abs() < 90.0 {
            style.oblique_angle
        } else {
            0.0
        };
        let text_style = TextStyle {
            name: name.to_string(),
            font_family: font_family_from_dxf(&style.primary_font_file_name),
            height,
            width_factor,
            oblique_angle,
        };
        if text_style.validate().is_ok() {
            out.push(text_style);
        }
    }
    out
}

struct DimStylesBundle {
    map: HashMap<String, DimensionStyle>,
    named: Vec<(String, DimensionStyle)>,
}

fn sanitize_raw_dim_style(raw: &RawDimStyle) -> DimensionStyle {
    let scale = raw
        .scale_factor
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let text_height = raw
        .text_height
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v * scale)
        .unwrap_or(10.0)
        .clamp(0.01, 1_000_000.0);
    let arrow_size = raw
        .arrow_size
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| (v * scale).max(0.0))
        .unwrap_or(6.0);
    let extension_offset = raw
        .extension_offset
        .filter(|v| v.is_finite())
        .map(|v| (v * scale).max(0.0))
        .unwrap_or(3.0);
    let extension_overshoot = raw
        .extension_overshoot
        .filter(|v| v.is_finite())
        .map(|v| (v * scale).max(0.0))
        .unwrap_or(4.0);
    let decimal_places = raw.decimals.filter(|d| (0..=6).contains(d)).unwrap_or(2) as u8;
    DimensionStyle {
        text_height,
        arrow_size,
        extension_offset,
        extension_overshoot,
        decimal_places,
    }
}

fn build_dim_styles_bundle(
    drawing: &dxf::Drawing,
    raw_styles: &[RawDimStyle],
    warnings: &mut Vec<String>,
) -> DimStylesBundle {
    let mut bundle = DimStylesBundle {
        map: HashMap::new(),
        named: Vec::new(),
    };
    let mut insert_style = |name: &str, style: DimensionStyle| {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let key = name.to_ascii_lowercase();
        if bundle.map.contains_key(&key) {
            return;
        }
        bundle.map.insert(key, style);
        bundle.named.push((name.to_string(), style));
    };
    if !raw_styles.is_empty() {
        for raw in raw_styles {
            let style = sanitize_raw_dim_style(raw);
            if raw
                .measurement_scale
                .is_some_and(|v| v.is_finite() && (v - 1.0).abs() > 1e-6)
            {
                let scale = raw.measurement_scale.unwrap_or(1.0);
                warnings.push(format!(
                    "DIMSTYLE「{}」的测量比例因子 (DIMLFAC={scale}) 暂不应用到标注数值",
                    raw.name
                ));
            }
            insert_style(&raw.name, style);
        }
    } else {
        // 回退：使用 dxf crate 解析出的 DIMSTYLE
        for style in drawing.dim_styles() {
            let name = style.name.trim();
            if name.is_empty() {
                continue;
            }
            let scale = if style.dimensioning_scale_factor.is_finite()
                && style.dimensioning_scale_factor > 0.0
            {
                style.dimensioning_scale_factor
            } else {
                1.0
            };
            let pick = |value: f64, fallback: f64| {
                if value.is_finite() && value > 0.0 {
                    value * scale
                } else {
                    fallback
                }
            };
            let style = DimensionStyle {
                text_height: pick(style.dimensioning_text_height, 10.0),
                arrow_size: pick(style.dimensioning_arrow_size, 6.0),
                extension_offset: pick(style.dimension_extension_line_offset, 3.0),
                extension_overshoot: pick(style.dimension_extension_line_extension, 4.0),
                decimal_places: 2,
            };
            insert_style(name, style);
        }
    }
    bundle
}

fn is_layout_block(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("*model_space") || lower.starts_with("*paper_space")
}

fn is_dimension_block(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("*d") && lower.len() > 2 && lower[2..].chars().all(|ch| ch.is_ascii_digit())
}

fn linear_axis_from_rotation(
    rotation_deg: f64,
    p1: Point2,
    p2: Point2,
    warnings: &mut Vec<String>,
) -> LinearAxis {
    if !rotation_deg.is_finite() {
        return LinearAxis::Aligned;
    }
    let rot = rotation_deg.to_radians();
    let (sin_r, cos_r) = rot.sin_cos();
    if sin_r.abs() <= 1e-6 {
        return LinearAxis::Horizontal;
    }
    if cos_r.abs() <= 1e-6 {
        return LinearAxis::Vertical;
    }
    let d = vec2(p2.x - p1.x, p2.y - p1.y);
    let len = d.x.hypot(d.y);
    if len > 1e-12 {
        let ux = d.x / len;
        let uy = d.y / len;
        if (ux * cos_r + uy * sin_r).abs() > 1.0 - 1e-4 {
            return LinearAxis::Aligned;
        }
    }
    warnings.push("旋转 DIMENSION 的方向无法精确表示，已按对齐标注近似".to_string());
    LinearAxis::Aligned
}

fn build_dimension(kind: DimensionKind, style: DimensionStyle) -> Option<Geometry> {
    let geometry = Geometry::Dimension(Dimension {
        kind,
        style,
        associations: Vec::new(),
    });
    geometry.validate().ok().map(|()| geometry)
}

fn line_intersection(p1: Point2, p2: Point2, p3: Point2, p4: Point2) -> Option<Point2> {
    let d1x = p2.x - p1.x;
    let d1y = p2.y - p1.y;
    let d2x = p4.x - p3.x;
    let d2y = p4.y - p3.y;
    let denom = d1x * d2y - d1y * d2x;
    if denom.abs() <= 1e-12 {
        return None;
    }
    let t = ((p3.x - p1.x) * d2y - (p3.y - p1.y) * d2x) / denom;
    let p = pt(p1.x + d1x * t, p1.y + d1y * t);
    (p.x.is_finite() && p.y.is_finite()).then_some(p)
}

// ---------- 导入 ----------

struct LayerSpec {
    name: String,
    color: Color,
    linetype: LineType,
    lineweight: f32,
    visible: bool,
    locked: bool,
    transparency: Option<f32>,
}

fn extract_dxf_layers(
    drawing: &dxf::Drawing,
    extras: &HashMap<String, RawLayerExtra>,
) -> (Vec<LayerSpec>, Vec<String>) {
    let mut layers = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for layer in drawing.layers() {
        let name = decode_text_codes(layer.name.trim());
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            warnings.push(format!("重复的图层定义已忽略：{name}"));
            continue;
        }
        let extra = extras.get(&key);
        let color = extra
            .and_then(|item| item.true_color)
            .map(|rgb| Color::rgb(rgb[0], rgb[1], rgb[2]))
            .or_else(|| {
                layer
                    .color
                    .index()
                    .and_then(|idx| aci_to_rgb(i16::from(idx)))
            })
            .unwrap_or(Color::WHITE);
        let linetype = match parse_linetype_name(&layer.line_type_name) {
            Some(lt) => lt,
            None if layer.line_type_name.trim().is_empty() => LineType::Continuous,
            None => {
                warnings.push(format!(
                    "图层 {name} 的线型 '{}' 不在支持范围内，按实线处理",
                    layer.line_type_name
                ));
                LineType::Continuous
            }
        };
        let raw_weight = layer.line_weight.raw_value();
        let lineweight = if raw_weight > 0 && is_valid_lineweight(raw_weight as f32 / 100.0) {
            raw_weight as f32 / 100.0
        } else {
            DEFAULT_LINE_WEIGHT
        };
        let frozen = extra.is_some_and(|item| item.frozen);
        let locked = extra.is_some_and(|item| item.locked);
        let transparency = extra
            .and_then(|item| item.transparency)
            .and_then(parse_dxf_transparency);
        layers.push(LayerSpec {
            name,
            color,
            linetype,
            lineweight,
            visible: layer.is_layer_on && !frozen,
            locked,
            transparency,
        });
    }
    (layers, warnings)
}

fn parse_dxf_transparency(raw: i32) -> Option<f32> {
    if raw == 0 {
        return None;
    }
    // 组码 440 低字节为不透明度（0 = 完全透明，255 = 不透明），高字节 0x02 为显式设置标记
    let opacity = (raw & 0xFF) as f32 / 255.0;
    let transparency = (1.0 - opacity).clamp(0.0, 1.0);
    (transparency > 1e-6).then_some(transparency)
}

fn style_from_parts(
    color_index: Option<i16>,
    color_true: Option<[u8; 3]>,
    linetype_name: &str,
    lineweight_raw: Option<i32>,
    transparency_raw: Option<i32>,
    warnings: &mut Vec<String>,
) -> EntityStyle {
    let color = color_true
        .map(|rgb| Color::rgb(rgb[0], rgb[1], rgb[2]))
        .or_else(|| color_index.and_then(aci_to_rgb));
    let linetype = if linetype_name.trim().is_empty() {
        None
    } else {
        match parse_linetype_name(linetype_name) {
            Some(lt) => Some(lt),
            None if linetype_name.trim().eq_ignore_ascii_case("BYLAYER")
                || linetype_name.trim().eq_ignore_ascii_case("BYBLOCK") =>
            {
                None
            }
            None => {
                warnings.push(format!(
                    "实体线型 '{}' 不在支持范围内，按随层处理",
                    linetype_name
                ));
                None
            }
        }
    };
    let lineweight = lineweight_raw.and_then(|raw_weight| {
        if raw_weight > 0 {
            let mm = raw_weight as f32 / 100.0;
            is_valid_lineweight(mm).then_some(mm)
        } else {
            None
        }
    });
    let transparency = transparency_raw.and_then(parse_dxf_transparency);
    EntityStyle {
        color,
        linetype,
        lineweight,
        transparency,
    }
}

fn entity_style_from_common(
    common: &dxf::entities::EntityCommon,
    warnings: &mut Vec<String>,
) -> EntityStyle {
    let color_index = if common.color.is_index() {
        common.color.index().map(i16::from)
    } else {
        None
    };
    let color_true = if common.color_24_bit != 0 {
        let v = common.color_24_bit as u32 & 0x00FF_FFFF;
        Some([
            ((v >> 16) & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            (v & 0xFF) as u8,
        ])
    } else {
        None
    };
    style_from_parts(
        color_index,
        color_true,
        &common.line_type_name,
        Some(i32::from(common.lineweight_enum_value)),
        Some(common.transparency),
        warnings,
    )
}

fn style_from_raw_common(common: &RawCommon, warnings: &mut Vec<String>) -> EntityStyle {
    style_from_parts(
        common.color_index,
        common.color_true,
        &common.linetype,
        common.lineweight,
        common.transparency,
        warnings,
    )
}

/// 把 MTEXT 格式控制码转换为纯文本（保留 `\P` 段落换行，去掉字体/颜色/高度等控制码）。
fn decode_mtext(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('P') | Some('N') | Some('p') => out.push('\n'),
                Some('~') => out.push(' '),
                Some(escaped @ ('\\' | '{' | '}')) => out.push(escaped),
                Some('U') => {
                    if chars.peek() == Some(&'+') {
                        chars.next();
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(c) = chars.next() {
                                hex.push(c);
                            }
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(c) = char::from_u32(code) {
                                out.push(c);
                            }
                        }
                    }
                }
                Some(c) if "fFHhCcWwQqTtAapSs".contains(c) => {
                    for next in chars.by_ref() {
                        if next == ';' {
                            break;
                        }
                    }
                }
                Some('L' | 'l' | 'O' | 'o' | 'K' | 'k') => {}
                Some(other) => out.push(other),
                None => {}
            },
            '{' | '}' | '\r' => {}
            '\n' => out.push('\n'),
            other => out.push(other),
        }
    }
    out.trim().to_string()
}

fn decode_mtext_entity(mtext: &dxf::entities::MText) -> String {
    let mut raw_text = String::new();
    for chunk in &mtext.extended_text {
        raw_text.push_str(chunk);
    }
    raw_text.push_str(&mtext.text);
    decode_text_codes(&decode_mtext(&raw_text))
}

fn mtext_attachment_center(
    mtext: &dxf::entities::MText,
    insertion: Point2,
    height: f64,
    content: &str,
) -> Point2 {
    let attachment = mtext.attachment_point as i32;
    let index = (attachment - 1).clamp(0, 8);
    let row = index / 3;
    let column = index % 3;
    let estimated_width = content
        .split('\n')
        .map(|line| estimate_text_width(line, height))
        .fold(0.0_f64, f64::max);
    let width =
        if mtext.reference_rectangle_width.is_finite() && mtext.reference_rectangle_width > 0.0 {
            mtext.reference_rectangle_width
        } else {
            estimated_width
        };
    let line_count = content.split('\n').count().max(1) as f64;
    let total_height = height * line_count;
    let local_x = match column {
        0 => width * 0.5,
        2 => -width * 0.5,
        _ => 0.0,
    };
    let local_y = match row {
        0 => -total_height * 0.5,
        2 => total_height * 0.5,
        _ => 0.0,
    };
    if local_x == 0.0 && local_y == 0.0 {
        return insertion;
    }
    let dir = {
        let x = mtext.x_axis_direction.x;
        let y = mtext.x_axis_direction.y;
        let len = x.hypot(y);
        if x.is_finite() && y.is_finite() && len > 1e-9 {
            (x / len, y / len)
        } else {
            (1.0, 0.0)
        }
    };
    let perp = (-dir.1, dir.0);
    pt(
        insertion.x + dir.0 * local_x + perp.0 * local_y,
        insertion.y + dir.1 * local_x + perp.1 * local_y,
    )
}

fn convert_mtext_geometry(mtext: &dxf::entities::MText) -> Option<Geometry> {
    let insertion = to_point2(&mtext.insertion_point)?;
    let height = mtext.initial_text_height;
    if !(height.is_finite() && height > 0.0) {
        return None;
    }
    let content = decode_mtext_entity(mtext);
    if content.is_empty() {
        return None;
    }
    let position = mtext_attachment_center(mtext, insertion, height, &content);
    let text = Text::new(position, height, content);
    text.validate().ok().map(|()| Geometry::Text(text))
}

fn entity_handle_upper(entity: &dxf::entities::Entity) -> String {
    entity.common.handle.as_string().trim().to_ascii_uppercase()
}

/// 收集非图纸空间中 MTEXT 的文本内容（按句柄索引），供 LEADER 关联注释合并使用。
fn collect_mtext_annotations(entities: &[&dxf::entities::Entity]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for entity in entities.iter().copied() {
        if entity.common.is_in_paper_space {
            continue;
        }
        if let dxf::entities::EntityType::MText(mtext) = &entity.specific {
            let handle = entity_handle_upper(entity);
            if handle.is_empty() || handle == "0" {
                continue;
            }
            let content = decode_mtext_entity(mtext);
            if !content.is_empty() {
                map.insert(handle, content);
            }
        }
    }
    map
}

fn collect_leader_annotations(
    entities: &[&dxf::entities::Entity],
    mtext_map: &HashMap<String, String>,
) -> (HashMap<String, String>, HashSet<String>) {
    let mut leader_to_mtext = HashMap::new();
    let mut annotated_mtext = HashSet::new();
    for entity in entities.iter().copied() {
        if entity.common.is_in_paper_space {
            continue;
        }
        let dxf::entities::EntityType::Leader(leader) = &entity.specific else {
            continue;
        };
        let reference = leader
            .associated_annotation_reference
            .trim()
            .to_ascii_uppercase();
        if reference.is_empty() || !mtext_map.contains_key(&reference) {
            continue;
        }
        let leader_handle = entity_handle_upper(entity);
        if leader_handle.is_empty() || leader_handle == "0" {
            continue;
        }
        annotated_mtext.insert(reference.clone());
        leader_to_mtext.insert(leader_handle, reference);
    }
    (leader_to_mtext, annotated_mtext)
}

struct ConvertCtx<'a> {
    dim_styles: &'a HashMap<String, DimensionStyle>,
    image_defs: &'a HashMap<String, String>,
    base_dir: Option<&'a Path>,
}

impl ConvertCtx<'_> {
    fn dim_style(&self, name: &str) -> DimensionStyle {
        let key = decode_text_codes(name.trim()).to_ascii_lowercase();
        self.dim_styles.get(&key).copied().unwrap_or_default()
    }
}

fn extract_image_definitions(drawing: &dxf::Drawing) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for object in drawing.objects() {
        if let dxf::objects::ObjectType::ImageDefinition(def) = &object.specific {
            let handle = object.common.handle.as_string().trim().to_ascii_uppercase();
            if !handle.is_empty() && handle != "0" {
                map.insert(handle, def.file_path.clone());
            }
        }
    }
    map
}

fn clean_asset_path(raw: &str) -> String {
    raw.trim().replace('\\', "/")
}

/// 解析相对 DXF 所在目录的资源路径；返回（存储路径, 文件是否存在）。
fn resolve_asset_path(base_dir: Option<&Path>, raw: &str) -> (String, bool) {
    let cleaned = clean_asset_path(raw);
    let candidate = if Path::new(&cleaned).is_absolute() {
        PathBuf::from(&cleaned)
    } else if let Some(dir) = base_dir {
        let absolute_dir = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(dir))
                .unwrap_or_else(|_| dir.to_path_buf())
        };
        absolute_dir.join(&cleaned)
    } else {
        PathBuf::from(&cleaned)
    };
    let exists = candidate.is_file();
    (candidate.to_string_lossy().to_string(), exists)
}

/// 解码 DXF 文字中的常见控制码：`%%c`（Ø）、`%%d`（°）、`%%p`（±）、`%%%`（%）与 `\U+XXXX`。
pub(crate) fn decode_text_codes(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '%' && i + 2 < chars.len() && chars[i + 1] == '%' {
            match chars[i + 2] {
                'c' | 'C' => {
                    out.push('Ø');
                    i += 3;
                    continue;
                }
                'd' | 'D' => {
                    out.push('°');
                    i += 3;
                    continue;
                }
                'p' | 'P' => {
                    out.push('±');
                    i += 3;
                    continue;
                }
                '%' => {
                    out.push('%');
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == 'P' || chars[i + 1] == 'p') {
            out.push('\n');
            i += 2;
            continue;
        }
        if chars[i] == '\\'
            && i + 6 < chars.len()
            && (chars[i + 1] == 'U' || chars[i + 1] == 'u')
            && chars[i + 2] == '+'
        {
            let hex: String = chars[i + 3..i + 7].iter().collect();
            if let Ok(code) = u32::from_str_radix(&hex, 16) {
                if let Some(c) = char::from_u32(code) {
                    out.push(c);
                    i += 7;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn convert_ellipse(ellipse: &dxf::entities::Ellipse) -> Option<Geometry> {
    let center = to_point2(&ellipse.center)?;
    let normal = normalize_vec3(ellipse.normal.x, ellipse.normal.y, ellipse.normal.z)
        .unwrap_or((0.0, 0.0, 1.0));
    let major3 = (
        ellipse.major_axis.x,
        ellipse.major_axis.y,
        ellipse.major_axis.z,
    );
    let major_len = (major3.0 * major3.0 + major3.1 * major3.1 + major3.2 * major3.2).sqrt();
    if !(major_len.is_finite() && major_len > 1e-12) {
        return None;
    }
    let ratio = ellipse.minor_axis_ratio;
    if !(ratio.is_finite() && ratio > 0.0) {
        return None;
    }
    let minor3 = cross3(normal, major3);
    let minor3 = (minor3.0 * ratio, minor3.1 * ratio, minor3.2 * ratio);
    let u = vec2(major3.0, major3.1);
    let v = vec2(minor3.0, minor3.1);
    let start = ellipse.start_parameter;
    let end = ellipse.end_parameter;
    if !(start.is_finite() && end.is_finite()) {
        return None;
    }
    let raw_sweep = (end - start).rem_euclid(TAU);
    if raw_sweep <= 1e-9 || (TAU - raw_sweep).abs() <= 1e-9 {
        return ellipse_from_conjugate(center, u, v).map(Geometry::Ellipse);
    }
    let steps = ((raw_sweep / (PI / 36.0)).ceil() as usize).clamp(8, 256);
    let mut points = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let t = start + raw_sweep * (k as f64 / steps as f64);
        points.push(pt(
            center.x + u.x * t.cos() + v.x * t.sin(),
            center.y + u.y * t.cos() + v.y * t.sin(),
        ));
    }
    Some(Geometry::Polyline(Polyline::new(points, false)))
}

fn convert_spline(spline: &dxf::entities::Spline) -> Option<Geometry> {
    let fit_points: Vec<Point2> = spline.fit_points.iter().filter_map(to_point2).collect();
    let control_points: Vec<Point2> = spline.control_points.iter().filter_map(to_point2).collect();
    let mut points: Vec<Point2>;
    if fit_points.len() >= 2 {
        points = fit_points;
    } else if control_points.len() >= 2 {
        let degree = if spline.degree_of_curve > 0 {
            spline.degree_of_curve as usize
        } else {
            3
        };
        points = dxf_raw::sample_bspline(
            degree,
            &control_points,
            &spline.knot_values,
            &spline.weight_values,
            8,
        );
    } else {
        return None;
    }
    let mut closed = spline.flags & 1 != 0;
    if points.len() > 2 {
        let first = points[0];
        let last = *points.last().unwrap_or(&first);
        if distance(first, last) <= 1e-9 {
            points.pop();
            closed = true;
        }
    }
    if points.len() < 2 {
        return None;
    }
    let spline = Spline::new(points, closed);
    spline.validate().ok().map(|()| Geometry::Spline(spline))
}

fn convert_leader(leader: &dxf::entities::Leader, ctx: &ConvertCtx<'_>) -> Option<Geometry> {
    let points: Vec<Point2> = leader.vertices.iter().filter_map(to_point2).collect();
    if points.len() < 2 {
        return None;
    }
    let height = if leader.text_annotation_height.is_finite() && leader.text_annotation_height > 0.0
    {
        leader.text_annotation_height
    } else {
        2.5
    };
    let arrow_size = {
        let key = leader.dimension_style_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            0.0
        } else {
            ctx.dim_styles
                .get(&key)
                .map(|style| style.arrow_size)
                .filter(|size| size.is_finite() && *size > 0.0)
                .unwrap_or(0.0)
        }
    };
    let leader = Leader {
        points,
        text: String::new(),
        text_height: height,
        arrow_size,
    };
    leader.validate().ok().map(|()| Geometry::Leader(leader))
}

fn convert_image(
    image: &dxf::entities::Image,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
) -> Option<Geometry> {
    let insertion = to_point2(&image.location)?;
    let def_key = image.image_def_reference.trim().to_ascii_uppercase();
    let Some(raw_path) = ctx.image_defs.get(&def_key) else {
        warnings.push("IMAGE 缺少 IMAGEDEF 图像定义，已跳过".to_string());
        return None;
    };
    let raw_path = raw_path.trim();
    if raw_path.is_empty() {
        warnings.push("IMAGE 图像路径为空，已跳过".to_string());
        return None;
    }
    let (path, exists) = resolve_asset_path(ctx.base_dir, raw_path);
    if !exists {
        warnings.push(format!("图像文件不存在：{path}"));
    }
    let ux = image.u_vector.x;
    let uy = image.u_vector.y;
    let vx = image.v_vector.x;
    let vy = image.v_vector.y;
    let width = ux.hypot(uy) * image.image_size.x;
    let height = vx.hypot(vy) * image.image_size.y;
    if !(width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0) {
        warnings.push("IMAGE 尺寸无效，已跳过".to_string());
        return None;
    }
    let rotation = uy.atan2(ux);
    let opacity = (1.0 - (f64::from(image.fade) / 100.0)).clamp(0.0, 1.0) as f32;
    let geometry = Geometry::Image(cad_core::Image {
        path,
        insertion,
        width,
        height,
        rotation,
        opacity,
        pdf_page: None,
    });
    geometry.validate().ok().map(|()| geometry)
}

/// 转换基本 2D 实体；INSERT 由调用方单独处理，顶层 DIMENSION 由原始组码扫描处理。
fn convert_basic_geometry_ext(
    specific: &dxf::entities::EntityType,
    elevation: f64,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
) -> Option<Geometry> {
    match specific {
        dxf::entities::EntityType::Line(line) => match (to_point2(&line.p1), to_point2(&line.p2)) {
            (Some(a), Some(b)) => Some(Geometry::Line(Segment::new(a, b))),
            _ => None,
        },
        dxf::entities::EntityType::Circle(circle) => {
            let ocs = ocs_transform_from_normal(&circle.normal);
            to_point2(&circle.center)
                .and_then(|center| Circle::new(center, circle.radius).ok())
                .and_then(|circle_geom| {
                    let geometry = Geometry::Circle(circle_geom);
                    if ocs == Transform2::identity() {
                        Some(geometry)
                    } else {
                        transform_geometry_affine(&geometry, &ocs)
                            .into_iter()
                            .next()
                    }
                })
        }
        dxf::entities::EntityType::Arc(arc) => {
            let ocs = ocs_transform_from_normal(&arc.normal);
            to_point2(&arc.center)
                .and_then(|center| {
                    let sweep_deg = (arc.end_angle - arc.start_angle).rem_euclid(360.0);
                    if sweep_deg <= 1e-9 {
                        return None;
                    }
                    Arc::new(
                        center,
                        arc.radius,
                        arc.start_angle.to_radians(),
                        sweep_deg.to_radians(),
                    )
                    .ok()
                })
                .and_then(|arc_geom| {
                    let geometry = Geometry::Arc(arc_geom);
                    if ocs == Transform2::identity() {
                        Some(geometry)
                    } else {
                        transform_geometry_affine(&geometry, &ocs)
                            .into_iter()
                            .next()
                    }
                })
        }
        dxf::entities::EntityType::ModelPoint(point) => {
            to_point2(&point.location).map(Geometry::Point)
        }
        dxf::entities::EntityType::Text(text) => {
            let ocs = ocs_transform_from_normal(&text.normal);
            let aligned = !matches!(
                text.horizontal_text_justification,
                dxf::enums::HorizontalTextJustification::Left
            ) || !matches!(
                text.vertical_text_justification,
                dxf::enums::VerticalTextJustification::Baseline
            );
            let raw_position = to_point2(&text.location).map(|location| {
                if aligned {
                    match to_point2(&text.second_alignment_point) {
                        Some(second)
                            if second.x != 0.0
                                || second.y != 0.0
                                || (location.x == 0.0 && location.y == 0.0) =>
                        {
                            second
                        }
                        _ => location,
                    }
                } else {
                    location
                }
            });
            raw_position.and_then(|position| {
                let position = ocs.transform_point(position);
                let value = decode_text_codes(text.value.trim_end());
                let height = text.text_height;
                let text_entity = Text::new(position, height, value);
                text_entity
                    .validate()
                    .ok()
                    .map(|()| Geometry::Text(text_entity))
            })
        }
        dxf::entities::EntityType::MText(mtext) => convert_mtext_geometry(mtext),
        dxf::entities::EntityType::LwPolyline(poly) => {
            let vertices: Vec<(Point2, f64)> = poly
                .vertices
                .iter()
                .filter(|v| v.x.is_finite() && v.y.is_finite())
                .map(|v| (pt(v.x, v.y), v.bulge))
                .collect();
            if vertices.len() < 2 {
                return None;
            }
            let closed = poly.flags & 1 != 0;
            let points = if vertices.iter().any(|(_, bulge)| bulge.abs() > 1e-9) {
                dxf_raw::tessellate_polyline(&vertices, closed)
            } else {
                vertices.iter().map(|(p, _)| *p).collect()
            };
            if points.len() < 2 {
                return None;
            }
            let geometry = Geometry::Polyline(Polyline::new(points, closed));
            let ocs = ocs_transform_with_elevation_normal(&poly.extrusion_direction, elevation);
            if ocs == Transform2::identity() {
                Some(geometry)
            } else {
                transform_geometry_affine(&geometry, &ocs)
                    .into_iter()
                    .next()
            }
        }
        dxf::entities::EntityType::Polyline(poly) => {
            if poly.flags & (16 | 64) != 0 {
                *unsupported.entry("网格/多面体 POLYLINE").or_insert(0) += 1;
                None
            } else {
                let vertices: Vec<(Point2, f64)> = poly
                    .vertices()
                    .filter_map(|v| to_point2(&v.location).map(|p| (p, v.bulge)))
                    .collect();
                if vertices.len() < 2 {
                    return None;
                }
                let closed = poly.flags & 1 != 0;
                let points = if vertices.iter().any(|(_, bulge)| bulge.abs() > 1e-9) {
                    dxf_raw::tessellate_polyline(&vertices, closed)
                } else {
                    vertices.iter().map(|(p, _)| *p).collect()
                };
                if points.len() < 2 {
                    return None;
                }
                let geometry = Geometry::Polyline(Polyline::new(points, closed));
                let ocs = ocs_transform_with_elevation_normal(&poly.normal, elevation);
                if ocs == Transform2::identity() {
                    Some(geometry)
                } else {
                    transform_geometry_affine(&geometry, &ocs)
                        .into_iter()
                        .next()
                }
            }
        }
        dxf::entities::EntityType::Ellipse(ellipse) => convert_ellipse(ellipse),
        dxf::entities::EntityType::Spline(spline) => convert_spline(spline),
        dxf::entities::EntityType::Leader(leader) => convert_leader(leader, ctx),
        dxf::entities::EntityType::Image(image) => convert_image(image, ctx, warnings),
        dxf::entities::EntityType::RotatedDimension(_)
        | dxf::entities::EntityType::RadialDimension(_)
        | dxf::entities::EntityType::DiameterDimension(_)
        | dxf::entities::EntityType::AngularThreePointDimension(_)
        | dxf::entities::EntityType::OrdinateDimension(_) => {
            convert_dxf_dimension(specific, ctx, warnings)
        }
        dxf::entities::EntityType::Insert(_) => None,
        _ => {
            *unsupported.entry("其他实体").or_insert(0) += 1;
            None
        }
    }
}

fn convert_dxf_dimension(
    specific: &dxf::entities::EntityType,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
) -> Option<Geometry> {
    use dxf::entities::EntityType;
    let geometry = match specific {
        EntityType::RotatedDimension(dim) => {
            let base = &dim.dimension_base;
            let p1 = to_point2(&dim.definition_point_2)?;
            let p2 = to_point2(&dim.definition_point_3)?;
            let mut line_point = to_point2(&base.definition_point_1).unwrap_or(p1);
            if distance(line_point, p1) <= 1e-9 || distance(line_point, p2) <= 1e-9 {
                if let Some(text_mid) = to_point2(&base.text_mid_point) {
                    line_point = text_mid;
                }
            }
            let aligned = matches!(base.dimension_type, dxf::enums::DimensionType::Aligned);
            let axis = if aligned {
                LinearAxis::Aligned
            } else {
                linear_axis_from_rotation(dim.rotation_angle, p1, p2, warnings)
            };
            build_dimension(
                DimensionKind::Linear {
                    p1,
                    p2,
                    line_point,
                    axis,
                },
                ctx.dim_style(&base.dimension_style_name),
            )
        }
        EntityType::RadialDimension(dim) => {
            let base = &dim.dimension_base;
            let center = to_point2(&base.definition_point_1)?;
            let edge = to_point2(&dim.definition_point_2)?;
            let radius = distance(center, edge);
            let angle = (edge.y - center.y).atan2(edge.x - center.x);
            build_dimension(
                DimensionKind::Radial {
                    center,
                    radius,
                    angle,
                },
                ctx.dim_style(&base.dimension_style_name),
            )
        }
        EntityType::DiameterDimension(dim) => {
            let base = &dim.dimension_base;
            let center = to_point2(&base.definition_point_1)?;
            let edge = to_point2(&dim.definition_point_2)?;
            let radius = distance(center, edge);
            let angle = (edge.y - center.y).atan2(edge.x - center.x);
            build_dimension(
                DimensionKind::Diameter {
                    center,
                    radius,
                    angle,
                },
                ctx.dim_style(&base.dimension_style_name),
            )
        }
        EntityType::AngularThreePointDimension(dim) => {
            let vertex = to_point2(&dim.definition_point_4)?;
            let p1 = to_point2(&dim.definition_point_2)?;
            let p2 = to_point2(&dim.definition_point_3)?;
            let arc_point = to_point2(&dim.definition_point_5)
                .or_else(|| to_point2(&dim.dimension_base.definition_point_1))
                .unwrap_or(p1);
            let mut radius = distance(vertex, arc_point);
            if radius <= 1e-9 {
                radius = distance(vertex, p1) * 0.5;
            }
            build_dimension(
                DimensionKind::Angular {
                    vertex,
                    p1,
                    p2,
                    radius,
                },
                ctx.dim_style(&dim.dimension_base.dimension_style_name),
            )
        }
        EntityType::OrdinateDimension(dim) => {
            let point = to_point2(&dim.definition_point_2)?;
            let leader_point = to_point2(&dim.definition_point_3)?;
            let axis = if dim.dimension_base.is_ordinate_x_type {
                OrdinateAxis::X
            } else {
                OrdinateAxis::Y
            };
            build_dimension(
                DimensionKind::Ordinate {
                    point,
                    leader_point,
                    axis,
                },
                ctx.dim_style(&dim.dimension_base.dimension_style_name),
            )
        }
        _ => None,
    };
    if geometry.is_none() {
        warnings.push("DIMENSION 几何数据无效，已跳过".to_string());
    }
    geometry
}

fn convert_raw_dimension(
    record: &RawEntityRecord,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
) -> Option<Geometry> {
    let dim_type = record.i32(70).unwrap_or(0);
    let kind_code = dim_type & 0x0F;
    let style = ctx.dim_style(record.first(3).unwrap_or(""));
    let geometry = match kind_code {
        0 | 1 => {
            let p1 = record.point(13)?;
            let p2 = record.point(14)?;
            let mut line_point = record.point(10).unwrap_or(p1);
            if distance(line_point, p1) <= 1e-9 || distance(line_point, p2) <= 1e-9 {
                if let Some(text_mid) = record.point(11) {
                    line_point = text_mid;
                }
            }
            let axis = if kind_code == 1 {
                LinearAxis::Aligned
            } else {
                linear_axis_from_rotation(record.f64(50).unwrap_or(0.0), p1, p2, warnings)
            };
            build_dimension(
                DimensionKind::Linear {
                    p1,
                    p2,
                    line_point,
                    axis,
                },
                style,
            )
        }
        2 => {
            let p13 = record.point(13)?;
            let p14 = record.point(14)?;
            let p15 = record.point(15)?;
            let p16 = record.point(16)?;
            let vertex = line_intersection(p13, p14, p15, p16)?;
            let ray1 = if distance(vertex, p14) > 1e-9 {
                p14
            } else {
                p13
            };
            let ray2 = if distance(vertex, p16) > 1e-9 {
                p16
            } else {
                p15
            };
            let arc_point = record.point(10).unwrap_or(ray1);
            let mut radius = distance(vertex, arc_point);
            if radius <= 1e-9 {
                radius = distance(vertex, ray1) * 0.5;
            }
            build_dimension(
                DimensionKind::Angular {
                    vertex,
                    p1: ray1,
                    p2: ray2,
                    radius,
                },
                style,
            )
        }
        3 | 4 => {
            let center = record.point(10)?;
            let edge = record.point(15);
            let mut radius = edge.map(|e| distance(center, e)).unwrap_or(0.0);
            if !(radius.is_finite() && radius > 1e-9) {
                let measured = record.f64(42).unwrap_or(0.0);
                if measured.is_finite() && measured > 0.0 {
                    radius = if kind_code == 3 {
                        measured / 2.0
                    } else {
                        measured
                    };
                }
            }
            let angle = edge
                .map(|e| (e.y - center.y).atan2(e.x - center.x))
                .unwrap_or_else(|| {
                    let mid = record.point(11).unwrap_or(pt(center.x + 1.0, center.y));
                    (mid.y - center.y).atan2(mid.x - center.x)
                });
            if kind_code == 3 {
                build_dimension(
                    DimensionKind::Diameter {
                        center,
                        radius,
                        angle,
                    },
                    style,
                )
            } else {
                build_dimension(
                    DimensionKind::Radial {
                        center,
                        radius,
                        angle,
                    },
                    style,
                )
            }
        }
        5 => {
            let arc_point_raw = record.point(10);
            let attempt = |vertex: Point2, p1: Point2, p2: Point2| -> Option<Geometry> {
                if distance(vertex, p1) <= 1e-9 || distance(vertex, p2) <= 1e-9 {
                    return None;
                }
                let arc_point = arc_point_raw
                    .filter(|p| distance(*p, vertex) > 1e-9)
                    .or_else(|| record.point(16))
                    .unwrap_or(p1);
                let mut radius = distance(vertex, arc_point);
                if radius <= 1e-9 {
                    radius = distance(vertex, p1) * 0.5;
                }
                build_dimension(
                    DimensionKind::Angular {
                        vertex,
                        p1,
                        p2,
                        radius,
                    },
                    style,
                )
            };
            let mut built = None;
            if let (Some(vertex), Some(p1), Some(p2)) =
                (record.point(15), record.point(13), record.point(14))
            {
                built = attempt(vertex, p1, p2);
            }
            if built.is_none() {
                if let (Some(vertex), Some(p1), Some(p2)) =
                    (record.point(13), record.point(14), record.point(15))
                {
                    built = attempt(vertex, p1, p2);
                }
            }
            built
        }
        6 => {
            let point = record.point(13)?;
            let leader_point = record
                .point(14)
                .unwrap_or_else(|| pt(point.x + 10.0, point.y));
            let axis = if dim_type & 64 != 0 {
                OrdinateAxis::X
            } else {
                OrdinateAxis::Y
            };
            build_dimension(
                DimensionKind::Ordinate {
                    point,
                    leader_point,
                    axis,
                },
                style,
            )
        }
        _ => None,
    };
    if geometry.is_none() {
        warnings.push("DIMENSION 几何数据无效或类型不受支持，已跳过".to_string());
    }
    geometry
}

fn convert_raw_hatch(data: &RawHatchData, warnings: &mut Vec<String>) -> Vec<Hatch> {
    if data.loops.is_empty() {
        warnings.push("HATCH 缺少有效边界，已跳过".to_string());
        return Vec::new();
    }
    let scale = if data.scale.is_finite() && data.scale > 0.0 {
        data.scale
    } else {
        1.0
    };
    let pattern_name = data.pattern.trim().to_ascii_uppercase();
    let builtin = matches!(
        pattern_name.as_str(),
        "ANSI31"
            | "ANSI32"
            | "ANSI33"
            | "ANSI37"
            | "ANSI38"
            | "CROSS"
            | "NET"
            | "HONEYCOMB"
            | "HEX"
            | "TRIPLE"
            | "DIAGONAL"
            | "VERTICAL"
            | "HORIZONTAL"
    );
    let first_line = data.lines.first();
    let line_spacing = first_line.and_then(|line| {
        let len = line.offset.0.hypot(line.offset.1);
        (len.is_finite() && len > 1e-9).then_some(len * scale)
    });
    let mut angle_deg = data.angle_deg;
    let mut spacing = line_spacing.unwrap_or(3.175 * scale);
    let mut pattern = String::new();
    let mut solid = false;
    if data.solid {
        solid = true;
        pattern = "SOLID".to_string();
        angle_deg = 0.0;
        spacing = 1.0;
    } else if builtin {
        pattern = pattern_name;
    } else {
        let line_angle = first_line.map(|line| line.angle_deg).unwrap_or(0.0);
        angle_deg = data.angle_deg + line_angle;
        if !pattern_name.is_empty() && pattern_name != "USER" {
            warnings.push(format!(
                "HATCH 图案「{}」未在内置图案库中，按平行线近似",
                data.pattern.trim()
            ));
        }
    }
    if !(spacing.is_finite() && spacing > 0.0) {
        spacing = 3.175;
    }
    let angle = angle_deg.to_radians();
    let mode = match data.style {
        1 => IslandMode::Outer,
        2 => IslandMode::Ignore,
        _ => IslandMode::Normal,
    };
    let ocs = ocs_transform_from_tuple_with_elevation(data.extrusion, data.elevation);
    let mut regions: Vec<(Vec<Point2>, Vec<Vec<Point2>>)> = Vec::new();
    for raw_loop in &data.loops {
        let points = &raw_loop.points;
        let is_external = raw_loop.flags & 1 != 0;
        if let Some((boundary, islands)) = regions.last_mut() {
            if is_external && !point_in_polygon(points[0], boundary) {
                regions.push((points.clone(), Vec::new()));
                continue;
            }
            if points.len() >= 3 {
                islands.push(points.clone());
            }
        } else {
            regions.push((points.clone(), Vec::new()));
        }
    }
    let mut out = Vec::new();
    for (boundary, islands) in regions {
        let hatch = Hatch {
            boundary,
            angle,
            spacing,
            double: if solid { false } else { data.double },
            pattern: pattern.clone(),
            islands,
            island_mode: mode,
        };
        if hatch.validate().is_err() {
            warnings.push("HATCH 数据无效，已跳过".to_string());
            continue;
        }
        if ocs == Transform2::identity() {
            out.push(hatch);
        } else {
            for geometry in transform_geometry_affine(&Geometry::Hatch(hatch), &ocs) {
                if let Geometry::Hatch(transformed) = geometry {
                    out.push(transformed);
                }
            }
        }
    }
    out
}

// ---------- 块 / INSERT / 外部参照 ----------

fn convert_raw_mleader(record: &RawEntityRecord, warnings: &mut Vec<String>) -> Vec<Geometry> {
    let data = record.parse_mleader();
    let mut out = Vec::new();
    let text_height = data.text_height.unwrap_or(2.5).clamp(0.01, 1_000_000.0);
    let text_content = decode_text_codes(&decode_mtext(&data.text));
    let mut anchor = data.text_position;
    for line in data.lines {
        if line.len() < 2 {
            continue;
        }
        let leader = Leader {
            points: line.clone(),
            text: String::new(),
            text_height,
            arrow_size: 0.0,
        };
        if leader.validate().is_ok() {
            out.push(Geometry::Leader(leader));
            if anchor.is_none() {
                anchor = line.last().copied();
            }
        }
    }
    if out.is_empty() {
        warnings.push("MLEADER 缺少有效的引线顶点，已跳过".to_string());
        return out;
    }
    if !text_content.is_empty() {
        if let Some(position) = anchor {
            let text = Text::new(position, text_height, text_content);
            if text.validate().is_ok() {
                out.push(Geometry::Text(text));
            }
        }
    }
    out
}

fn acad_table_transform(record: &RawEntityRecord, offset: Vector2) -> Transform2 {
    let location = record.point(10).unwrap_or_else(|| pt(0.0, 0.0));
    let rotation = record.f64(50).unwrap_or(0.0).to_radians();
    let sx = record
        .f64(41)
        .filter(|value| value.is_finite() && value.abs() > 1e-12)
        .unwrap_or(1.0);
    let sy = record
        .f64(42)
        .filter(|value| value.is_finite() && value.abs() > 1e-12)
        .unwrap_or(1.0);
    let linear = Transform2::rotation(rotation).then(&Transform2::scaling(sx, sy));
    let candidate = linear
        .then(&Transform2::translation(vec2(location.x, location.y)))
        .then(&Transform2::translation(offset));
    if candidate.is_similarity() {
        candidate
    } else {
        // 嵌入显示块通常为等比；非等比时按面积平均缩放近似，避免生成非法块参照变换
        let scale = (sx.abs() * sy.abs()).sqrt().max(1e-12);
        Transform2::rotation(rotation)
            .then(&Transform2::scaling(scale, scale))
            .then(&Transform2::translation(vec2(location.x, location.y)))
            .then(&Transform2::translation(offset))
    }
}

fn convert_raw_acad_table(
    record: &RawEntityRecord,
    block_uuids: &HashMap<String, Uuid>,
    available_blocks: &HashSet<Uuid>,
    warnings: &mut Vec<String>,
) -> Option<Geometry> {
    let Some(block_name) = record.table_block_name() else {
        warnings.push("ACAD_TABLE 缺少内嵌显示块名，已跳过".to_string());
        return None;
    };
    let block_name = decode_text_codes(block_name.trim());
    let key = block_name.to_ascii_lowercase();
    let Some(block_uuid) = block_uuids.get(&key).copied() else {
        warnings.push(format!(
            "ACAD_TABLE 内嵌显示块「{}」未找到，已跳过",
            block_name.trim()
        ));
        return None;
    };
    if !available_blocks.contains(&block_uuid) {
        warnings.push(format!(
            "ACAD_TABLE 内嵌显示块「{}」为空，已跳过",
            block_name.trim()
        ));
        return None;
    }
    Some(Geometry::Block(BlockRef {
        block: block_uuid,
        transform: acad_table_transform(record, vec2(0.0, 0.0)),
        attributes: Vec::new(),
    }))
}

fn ensure_layer(
    tx: &mut cad_core::Transaction<'_>,
    layer_ids: &mut HashMap<String, LayerId>,
    raw_name: &str,
) -> Result<LayerId, DocumentError> {
    let name = {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            "0".to_string()
        } else {
            decode_text_codes(trimmed)
        }
    };
    let key = name.to_ascii_lowercase();
    if let Some(id) = layer_ids.get(&key) {
        return Ok(*id);
    }
    let id = tx.add_layer(name, Color::WHITE)?;
    layer_ids.insert(key, id);
    Ok(id)
}

#[derive(Default)]
struct InsertExpansion {
    refs: Vec<Geometry>,
    components: Vec<BlockComponent>,
}

#[allow(clippy::too_many_arguments)]
fn expand_insert(
    insert: &dxf::entities::Insert,
    offset: Vector2,
    layer_fallback: &str,
    depth: usize,
    block_uuids: &HashMap<String, Uuid>,
    raw_blocks: &HashMap<String, &dxf::Block>,
    xref_components: &HashMap<String, Vec<BlockComponent>>,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
) -> InsertExpansion {
    let mut out = InsertExpansion::default();
    let key = decode_text_codes(insert.name.trim()).to_ascii_lowercase();
    let Some(block_uuid) = block_uuids.get(&key).copied() else {
        *unsupported
            .entry("INSERT（缺少块定义或为外部参照）")
            .or_insert(0) += 1;
        return out;
    };
    let Some(location) = to_point2(&insert.location) else {
        warnings.push(format!("INSERT「{}」插入点无效，已跳过", insert.name));
        return out;
    };
    let sx = insert.x_scale_factor;
    let sy = insert.y_scale_factor;
    if !(sx.is_finite() && sy.is_finite() && sx.abs() > 1e-12 && sy.abs() > 1e-12) {
        warnings.push(format!("INSERT「{}」缩放比例无效，已跳过", insert.name));
        return out;
    }
    let rotation = insert.rotation.to_radians();
    let linear = Transform2::rotation(rotation).then(&Transform2::scaling(sx, sy));
    let ocs = ocs_transform_from_normal(&insert.extrusion_direction);
    let similar = linear.then(&ocs).is_similarity();
    let cols = insert.column_count.max(1) as usize;
    let rows = insert.row_count.max(1) as usize;
    if cols > 100 || rows > 100 || cols.saturating_mul(rows) > 2000 {
        *unsupported.entry("INSERT（阵列过大，已截断）").or_insert(0) += 1;
    }
    let cols = cols.min(100);
    let rows = rows.min(100);
    let attributes: Vec<BlockAttributeValue> = insert
        .__attributes_and_handles
        .iter()
        .filter_map(|(attribute, _handle)| {
            let tag = decode_text_codes(attribute.attribute_tag.trim());
            if tag.is_empty() {
                return None;
            }
            Some(BlockAttributeValue {
                tag,
                value: decode_text_codes(attribute.value.trim_end()),
            })
        })
        .collect();
    for row in 0..rows {
        for col in 0..cols {
            let local_offset = linear.transform_vector(vec2(
                col as f64 * insert.column_spacing,
                row as f64 * insert.row_spacing,
            ));
            let mapped = linear
                .then(&Transform2::translation(vec2(
                    location.x + local_offset.x,
                    location.y + local_offset.y,
                )))
                .then(&ocs);
            let affine = mapped.then(&Transform2::translation(offset));
            if similar {
                out.refs.push(Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: affine,
                    attributes: attributes.clone(),
                }));
            } else {
                bake_block_into_components(
                    &insert.name,
                    &affine,
                    layer_fallback,
                    depth,
                    &attributes,
                    raw_blocks,
                    xref_components,
                    ctx,
                    warnings,
                    unsupported,
                    &mut out.components,
                );
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn bake_block_into_components(
    block_name: &str,
    affine: &Transform2,
    layer_fallback: &str,
    depth: usize,
    attributes: &[BlockAttributeValue],
    raw_blocks: &HashMap<String, &dxf::Block>,
    xref_components: &HashMap<String, Vec<BlockComponent>>,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
    out: &mut Vec<BlockComponent>,
) {
    if depth > MAX_BLOCK_DEPTH {
        *unsupported.entry("INSERT（嵌套层级过深）").or_insert(0) += 1;
        return;
    }
    let key = decode_text_codes(block_name.trim()).to_ascii_lowercase();
    if let Some(xref) = xref_components.get(&key) {
        for component in xref {
            let geometries = transform_geometry_affine(&component.geometry, affine);
            for geometry in geometries {
                let layer_name = if component.layer_name.eq_ignore_ascii_case("0")
                    || component.layer_name.trim().is_empty()
                {
                    resolved_layer_name(&component.layer_name, layer_fallback)
                } else {
                    component.layer_name.clone()
                };
                out.push(BlockComponent {
                    layer_name,
                    style: component.style,
                    geometry,
                });
            }
        }
        return;
    }
    let Some(block) = raw_blocks.get(&key).copied() else {
        *unsupported
            .entry("INSERT（缺少块定义或为外部参照）")
            .or_insert(0) += 1;
        return;
    };
    let base = to_point2(&block.base_point).unwrap_or_else(|| pt(0.0, 0.0));
    let local_affine = affine.then(&Transform2::translation(vec2(-base.x, -base.y)));
    for entity in &block.entities {
        if matches!(
            entity.specific,
            dxf::entities::EntityType::AttributeDefinition(_)
        ) {
            continue;
        }
        let raw_layer = entity.common.layer.trim();
        let component_layer = if raw_layer.is_empty() || raw_layer == "0" {
            layer_fallback.to_string()
        } else {
            decode_text_codes(raw_layer)
        };
        if let dxf::entities::EntityType::Insert(nested) = &entity.specific {
            let Some(nested_location) = to_point2(&nested.location) else {
                continue;
            };
            let nsx = nested.x_scale_factor;
            let nsy = nested.y_scale_factor;
            if !(nsx.is_finite() && nsy.is_finite() && nsx.abs() > 1e-12 && nsy.abs() > 1e-12) {
                continue;
            }
            let nested_linear = Transform2::rotation(nested.rotation.to_radians())
                .then(&Transform2::scaling(nsx, nsy));
            let nested_ocs = ocs_transform_from_normal(&nested.extrusion_direction);
            let nested_attributes: Vec<BlockAttributeValue> = nested
                .__attributes_and_handles
                .iter()
                .filter_map(|(attribute, _handle)| {
                    let tag = decode_text_codes(attribute.attribute_tag.trim());
                    if tag.is_empty() {
                        return None;
                    }
                    Some(BlockAttributeValue {
                        tag,
                        value: decode_text_codes(attribute.value.trim_end()),
                    })
                })
                .collect();
            let ncols = (nested.column_count.max(1) as usize).min(100);
            let nrows = (nested.row_count.max(1) as usize).min(100);
            for row in 0..nrows {
                for col in 0..ncols {
                    let local_offset = nested_linear.transform_vector(vec2(
                        col as f64 * nested.column_spacing,
                        row as f64 * nested.row_spacing,
                    ));
                    let raw_transform = nested_linear
                        .then(&Transform2::translation(vec2(
                            nested_location.x + local_offset.x,
                            nested_location.y + local_offset.y,
                        )))
                        .then(&nested_ocs);
                    let combined = raw_transform.then(&local_affine);
                    bake_block_into_components(
                        &nested.name,
                        &combined,
                        &component_layer,
                        depth + 1,
                        &nested_attributes,
                        raw_blocks,
                        xref_components,
                        ctx,
                        warnings,
                        unsupported,
                        out,
                    );
                }
            }
            continue;
        }
        let Some(geometry) = convert_basic_geometry_ext(
            &entity.specific,
            entity.common.elevation,
            ctx,
            warnings,
            unsupported,
        ) else {
            continue;
        };
        let style = entity_style_from_common(&entity.common, warnings);
        for transformed in transform_geometry_affine(&geometry, &local_affine) {
            out.push(BlockComponent {
                layer_name: component_layer.clone(),
                style,
                geometry: transformed,
            });
        }
    }
    // 烘焙非等比块参照上的属性文字
    for entity in &block.entities {
        let dxf::entities::EntityType::AttributeDefinition(att) = &entity.specific else {
            continue;
        };
        if att.flags & 1 != 0 {
            continue;
        }
        let tag = decode_text_codes(att.text_tag.trim());
        if tag.is_empty() {
            continue;
        }
        let Some(location) = to_point2(&att.location) else {
            continue;
        };
        let value = attributes
            .iter()
            .find(|item| item.tag.trim().eq_ignore_ascii_case(&tag))
            .map(|item| item.value.clone())
            .unwrap_or_else(|| decode_text_codes(att.value.trim_end()));
        if value.trim().is_empty() {
            continue;
        }
        let height = if att.text_height.is_finite() && att.text_height > 0.0 {
            att.text_height
        } else {
            2.5
        };
        let position = local_affine.transform_point(location);
        let text = Text::new(position, height * affine_scale(&local_affine), value);
        if text.validate().is_ok() {
            out.push(BlockComponent {
                layer_name: layer_fallback.to_string(),
                style: EntityStyle::default(),
                geometry: Geometry::Text(text),
            });
        }
    }
}

fn resolved_layer_name(component_layer: &str, fallback: &str) -> String {
    if component_layer.trim().is_empty() || component_layer.eq_ignore_ascii_case("0") {
        if fallback.trim().is_empty() {
            "0".to_string()
        } else {
            fallback.to_string()
        }
    } else {
        component_layer.to_string()
    }
}

fn affine_scale(transform: &Transform2) -> f64 {
    let scale = transform.determinant().abs().sqrt();
    if scale.is_finite() && scale > 1e-12 {
        scale
    } else {
        1.0
    }
}

/// 由变换后的两个共轭半径向量求椭圆（2×2 线性变换的奇异值分解）。
fn ellipse_from_conjugate(center: Point2, u: Vector2, v: Vector2) -> Option<Ellipse> {
    let uu = u.x * u.x + u.y * u.y;
    let vv = v.x * v.x + v.y * v.y;
    let uv = u.x * v.x + u.y * v.y;
    if !(uu.is_finite() && vv.is_finite() && uv.is_finite()) || uu <= 1e-24 || vv <= 1e-24 {
        return None;
    }
    let theta = 0.5 * (2.0 * uv).atan2(uu - vv);
    let (sin_t, cos_t) = theta.sin_cos();
    let p = vec2(u.x * cos_t + v.x * sin_t, u.y * cos_t + v.y * sin_t);
    let q = vec2(-u.x * sin_t + v.x * cos_t, -u.y * sin_t + v.y * cos_t);
    let lp = p.x.hypot(p.y);
    let lq = q.x.hypot(q.y);
    let (rx, ry, rotation) = if lp >= lq {
        (lp, lq, p.y.atan2(p.x))
    } else {
        (lq, lp, q.y.atan2(q.x))
    };
    Ellipse::new(center, rx, ry, rotation).ok()
}

/// 对几何施加任意仿射变换（非等比缩放 / 镜像 / 剪切），必要时离散近似。
fn transform_geometry_affine(geometry: &Geometry, transform: &Transform2) -> Vec<Geometry> {
    let similar = transform.is_similarity();
    let scale = affine_scale(transform);
    match geometry {
        Geometry::Line(segment) => vec![Geometry::Line(Segment::new(
            transform.transform_point(segment.start),
            transform.transform_point(segment.end),
        ))],
        Geometry::Circle(circle) => {
            if similar {
                return circle
                    .transformed(transform)
                    .map(Geometry::Circle)
                    .into_iter()
                    .collect();
            }
            let center = transform.transform_point(circle.center());
            let radius = circle.radius();
            let u = transform.transform_vector(vec2(radius, 0.0));
            let v = transform.transform_vector(vec2(0.0, radius));
            ellipse_from_conjugate(center, u, v)
                .map(Geometry::Ellipse)
                .into_iter()
                .collect()
        }
        Geometry::Arc(arc) => {
            if similar {
                return arc
                    .transformed(transform)
                    .map(Geometry::Arc)
                    .into_iter()
                    .collect();
            }
            let sweep = arc.sweep_angle();
            let steps = ((sweep.abs() / (PI / 36.0)).ceil() as usize).clamp(8, 256);
            let start = arc.start_angle();
            let mut points = Vec::with_capacity(steps + 1);
            for k in 0..=steps {
                let angle = start + sweep * (k as f64 / steps as f64);
                let p = pt(
                    arc.center().x + arc.radius() * angle.cos(),
                    arc.center().y + arc.radius() * angle.sin(),
                );
                points.push(transform.transform_point(p));
            }
            vec![Geometry::Polyline(Polyline::new(points, false))]
        }
        Geometry::Polyline(polyline) => vec![Geometry::Polyline(Polyline::new(
            polyline
                .points
                .iter()
                .map(|&p| transform.transform_point(p))
                .collect(),
            polyline.closed,
        ))],
        Geometry::Text(text) => {
            let mapped = Text::new(
                transform.transform_point(text.position),
                text.height * scale,
                text.content.clone(),
            );
            mapped
                .validate()
                .ok()
                .map(|()| Geometry::Text(mapped))
                .into_iter()
                .collect()
        }
        Geometry::Dimension(dimension) => {
            if similar {
                return dimension
                    .transformed(transform)
                    .map(Geometry::Dimension)
                    .into_iter()
                    .collect();
            }
            let graphics = dimension.graphics();
            let mut out = Vec::new();
            for (a, b) in &graphics.segments {
                out.push(Geometry::Line(Segment::new(
                    transform.transform_point(*a),
                    transform.transform_point(*b),
                )));
            }
            if let Some(arc) = &graphics.arc {
                let sweep = arc.sweep_angle();
                let steps = ((sweep.abs() / (PI / 36.0)).ceil() as usize).clamp(8, 256);
                let start = arc.start_angle();
                let mut points = Vec::with_capacity(steps + 1);
                for k in 0..=steps {
                    let angle = start + sweep * (k as f64 / steps as f64);
                    let p = pt(
                        arc.center().x + arc.radius() * angle.cos(),
                        arc.center().y + arc.radius() * angle.sin(),
                    );
                    points.push(transform.transform_point(p));
                }
                out.push(Geometry::Polyline(Polyline::new(points, false)));
            }
            let text = Text::new(
                transform.transform_point(graphics.text_anchor),
                graphics.text_height * scale,
                graphics.text,
            );
            if text.validate().is_ok() {
                out.push(Geometry::Text(text));
            }
            out
        }
        Geometry::Block(block_ref) => {
            if similar {
                let combined = block_ref.transform.then(transform);
                if combined.is_similarity() {
                    return vec![Geometry::Block(BlockRef {
                        block: block_ref.block,
                        transform: combined,
                        attributes: block_ref.attributes.clone(),
                    })];
                }
            }
            Vec::new()
        }
        Geometry::Point(point) => vec![Geometry::Point(transform.transform_point(*point))],
        Geometry::Ellipse(ellipse) => {
            if similar {
                return ellipse
                    .transformed(transform)
                    .map(Geometry::Ellipse)
                    .into_iter()
                    .collect();
            }
            let (sin_r, cos_r) = ellipse.rotation().sin_cos();
            let major = vec2(cos_r * ellipse.rx(), sin_r * ellipse.rx());
            let minor = vec2(-sin_r * ellipse.ry(), cos_r * ellipse.ry());
            let u = transform.transform_vector(major);
            let v = transform.transform_vector(minor);
            ellipse_from_conjugate(transform.transform_point(ellipse.center()), u, v)
                .map(Geometry::Ellipse)
                .into_iter()
                .collect()
        }
        Geometry::Leader(leader) => {
            let mapped = Leader {
                points: leader
                    .points
                    .iter()
                    .map(|&p| transform.transform_point(p))
                    .collect(),
                text: leader.text.clone(),
                text_height: leader.text_height * scale,
                arrow_size: if leader.arrow_size > 0.0 {
                    leader.arrow_size * scale
                } else {
                    0.0
                },
            };
            mapped
                .validate()
                .ok()
                .map(|()| Geometry::Leader(mapped))
                .into_iter()
                .collect()
        }
        Geometry::Spline(spline) => {
            let mapped = Spline::new(
                spline
                    .points
                    .iter()
                    .map(|&p| transform.transform_point(p))
                    .collect(),
                spline.closed,
            );
            mapped
                .validate()
                .ok()
                .map(|()| Geometry::Spline(mapped))
                .into_iter()
                .collect()
        }
        Geometry::Table(table) => {
            if similar {
                return table
                    .transformed(transform)
                    .map(Geometry::Table)
                    .into_iter()
                    .collect();
            }
            let dir = vec2(table.rotation.cos(), table.rotation.sin());
            let mapped = transform.transform_vector(dir);
            let rotation = mapped.y.atan2(mapped.x);
            let mapped_table = cad_core::Table {
                origin: transform.transform_point(table.origin),
                rotation,
                rows: table.rows,
                cols: table.cols,
                row_height: table.row_height * scale,
                col_width: table.col_width * scale,
                text_height: table.text_height * scale,
                cells: table.cells.clone(),
            };
            mapped_table
                .validate()
                .ok()
                .map(|()| Geometry::Table(mapped_table))
                .into_iter()
                .collect()
        }
        Geometry::Hatch(hatch) => {
            if similar {
                return hatch
                    .transformed(transform)
                    .map(Geometry::Hatch)
                    .into_iter()
                    .collect();
            }
            let dir = vec2(hatch.angle.cos(), hatch.angle.sin());
            let mapped = transform.transform_vector(dir);
            let mapped_hatch = Hatch {
                boundary: hatch
                    .boundary
                    .iter()
                    .map(|&p| transform.transform_point(p))
                    .collect(),
                angle: mapped.y.atan2(mapped.x),
                spacing: hatch.spacing * scale,
                double: hatch.double,
                pattern: hatch.pattern.clone(),
                islands: hatch
                    .islands
                    .iter()
                    .map(|island| {
                        island
                            .iter()
                            .map(|&p| transform.transform_point(p))
                            .collect()
                    })
                    .collect(),
                island_mode: hatch.island_mode,
            };
            mapped_hatch
                .validate()
                .ok()
                .map(|()| Geometry::Hatch(mapped_hatch))
                .into_iter()
                .collect()
        }
        Geometry::Image(image) => {
            if similar {
                return image
                    .transformed(transform)
                    .map(Geometry::Image)
                    .into_iter()
                    .collect();
            }
            let (sin_r, cos_r) = image.rotation.sin_cos();
            let u = transform.transform_vector(vec2(cos_r * image.width, sin_r * image.width));
            let v = transform.transform_vector(vec2(-sin_r * image.height, cos_r * image.height));
            let width = u.x.hypot(u.y);
            let height = v.x.hypot(v.y);
            if !(width > 1e-12 && height > 1e-12) {
                return Vec::new();
            }
            let mapped_image = cad_core::Image {
                path: image.path.clone(),
                insertion: transform.transform_point(image.insertion),
                width,
                height,
                rotation: u.y.atan2(u.x),
                opacity: image.opacity,
                pdf_page: image.pdf_page,
            };
            mapped_image
                .validate()
                .ok()
                .map(|()| Geometry::Image(mapped_image))
                .into_iter()
                .collect()
        }
    }
}

fn components_from_document(doc: &Document) -> Vec<BlockComponent> {
    let mut components = Vec::new();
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
        for (geometry, resolved) in doc.flatten_styled(entity.geometry(), style) {
            if matches!(geometry, Geometry::Block(_)) {
                continue;
            }
            components.push(BlockComponent {
                layer_name: "0".to_string(),
                style: EntityStyle {
                    color: Some(resolved.color),
                    linetype: Some(resolved.linetype),
                    lineweight: Some(resolved.lineweight),
                    transparency: if resolved.transparency > 0.0 {
                        Some(resolved.transparency)
                    } else {
                        None
                    },
                },
                geometry,
            });
        }
    }
    components
}

fn placeholder_xref_components(name: &str, path: &str) -> Vec<BlockComponent> {
    let width = 160.0;
    let height = 48.0;
    let boundary = vec![
        pt(0.0, 0.0),
        pt(width, 0.0),
        pt(width, height),
        pt(0.0, height),
        pt(0.0, 0.0),
    ];
    let frame_style = EntityStyle {
        color: Some(Color::rgb(230, 80, 80)),
        linetype: None,
        lineweight: Some(0.5),
        transparency: None,
    };
    let cross_style = EntityStyle {
        color: Some(Color::rgb(230, 80, 80)),
        linetype: Some(LineType::Dashed),
        lineweight: None,
        transparency: None,
    };
    let mut components = vec![
        BlockComponent {
            layer_name: "0".to_string(),
            style: frame_style,
            geometry: Geometry::Polyline(Polyline::new(boundary, false)),
        },
        BlockComponent {
            layer_name: "0".to_string(),
            style: cross_style,
            geometry: Geometry::Line(Segment::new(pt(0.0, 0.0), pt(width, height))),
        },
        BlockComponent {
            layer_name: "0".to_string(),
            style: cross_style,
            geometry: Geometry::Line(Segment::new(pt(width, 0.0), pt(0.0, height))),
        },
    ];
    let title = Text::new(pt(width * 0.5, height * 0.64), 6.0, format!("XREF: {name}"));
    if title.validate().is_ok() {
        components.push(BlockComponent {
            layer_name: "0".to_string(),
            style: frame_style,
            geometry: Geometry::Text(title),
        });
    }
    let short_path = Path::new(path)
        .file_name()
        .and_then(|file| file.to_str())
        .filter(|file| !file.is_empty())
        .unwrap_or(path);
    let subtitle = Text::new(
        pt(width * 0.5, height * 0.28),
        3.5,
        format!("{short_path} (未绑定)"),
    );
    if subtitle.validate().is_ok() {
        components.push(BlockComponent {
            layer_name: "0".to_string(),
            style: frame_style,
            geometry: Geometry::Text(subtitle),
        });
    }
    components
}

fn load_xref_components(
    raw_path: &str,
    base_dir: Option<&Path>,
    depth: usize,
    warnings: &mut Vec<String>,
) -> Option<(String, Vec<BlockComponent>)> {
    let (resolved, exists) = resolve_asset_path(base_dir, raw_path);
    if !exists {
        warnings.push(format!("外部参照文件不存在：{resolved}"));
        return None;
    }
    let extension = Path::new(&resolved)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension != "dxf" && extension != "rcad" {
        warnings.push(format!(
            "外部参照格式不受支持（仅支持 .dxf / .rcad）：{resolved}"
        ));
        return None;
    }
    if depth >= MAX_XREF_DEPTH {
        warnings.push(format!("外部参照嵌套层级过深，已跳过：{resolved}"));
        return None;
    }
    let document = match extension.as_str() {
        "dxf" => match std::fs::metadata(&resolved) {
            Ok(metadata) => {
                let size = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
                if let Err(error) = ensure_dxf_size(size) {
                    warnings.push(format!("外部参照「{resolved}」跳过：{error}"));
                    return None;
                }
                match std::fs::read(&resolved) {
                    Ok(bytes) => {
                        let (text, decode_warnings) = decode_dxf_bytes(&bytes);
                        let normalized = normalize_dxf_text(&text);
                        let dir = Path::new(&resolved).parent().map(|p| p.to_path_buf());
                        match import_dxf_core(
                            &normalized,
                            dir.as_deref(),
                            depth + 1,
                            decode_warnings,
                        ) {
                            Ok(import) => {
                                for warning in import.warnings {
                                    warnings.push(format!("外部参照「{}」：{warning}", resolved));
                                }
                                import.document
                            }
                            Err(error) => {
                                warnings.push(format!("外部参照「{resolved}」导入失败：{error}"));
                                return None;
                            }
                        }
                    }
                    Err(error) => {
                        warnings.push(format!("外部参照「{resolved}」读取失败：{error}"));
                        return None;
                    }
                }
            }
            Err(error) => {
                warnings.push(format!("外部参照「{resolved}」读取失败：{error}"));
                return None;
            }
        },
        _ => match crate::load_from_file(&resolved) {
            Ok(document) => document,
            Err(error) => {
                warnings.push(format!("外部参照「{resolved}」加载失败：{error}"));
                return None;
            }
        },
    };
    let components = components_from_document(&document);
    if components.is_empty() {
        warnings.push(format!("外部参照「{resolved}」没有可见实体，已跳过"));
        return None;
    }
    Some((resolved, components))
}

struct BuiltBlock {
    uuid: Uuid,
    name: String,
    base_point: Point2,
    components: Vec<BlockComponent>,
    attributes: Vec<AttributeDefinition>,
}

#[allow(clippy::too_many_arguments)]
fn build_block_components(
    block: &dxf::Block,
    block_uuids: &HashMap<String, Uuid>,
    raw_blocks: &HashMap<String, &dxf::Block>,
    xref_components: &HashMap<String, Vec<BlockComponent>>,
    raw_dxf: &dxf_raw::RawDxf,
    ctx: &ConvertCtx<'_>,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
) -> (Vec<BlockComponent>, Vec<AttributeDefinition>) {
    let block_name = decode_text_codes(block.name.trim());
    let base = to_point2(&block.base_point).unwrap_or_else(|| pt(0.0, 0.0));
    let shift = Transform2::translation(vec2(-base.x, -base.y));
    let mut components = Vec::new();
    let mut attributes: Vec<AttributeDefinition> = Vec::new();
    let block_entity_list: Vec<&dxf::entities::Entity> = block.entities.iter().collect();
    let block_mtext_map = collect_mtext_annotations(&block_entity_list);
    let (block_leader_annotations, block_annotated_mtext) =
        collect_leader_annotations(&block_entity_list, &block_mtext_map);
    for entity in &block.entities {
        if let dxf::entities::EntityType::AttributeDefinition(att) = &entity.specific {
            let tag = decode_text_codes(att.text_tag.trim());
            if tag.is_empty() {
                warnings.push(format!("块「{block_name}」中存在空标签属性定义，已跳过"));
                continue;
            }
            let Some(location) = to_point2(&att.location) else {
                warnings.push(format!("块「{block_name}」属性「{tag}」位置无效，已跳过"));
                continue;
            };
            let height = if att.text_height.is_finite() && att.text_height > 0.0 {
                att.text_height
            } else {
                2.5
            };
            let visible = att.flags & 1 == 0;
            attributes.push(AttributeDefinition {
                tag: tag.clone(),
                prompt: decode_text_codes(att.prompt.trim_end()),
                default_value: decode_text_codes(att.value.trim_end()),
                position: shift.transform_point(location),
                height,
                visible,
            });
            continue;
        }
        if !entity.common.is_visible {
            *unsupported.entry("不可见实体").or_insert(0) += 1;
            continue;
        }
        let entity_handle = entity_handle_upper(entity);
        if matches!(entity.specific, dxf::entities::EntityType::MText(_))
            && block_annotated_mtext.contains(&entity_handle)
        {
            continue;
        }
        if matches!(
            entity.specific,
            dxf::entities::EntityType::RotatedDimension(_)
                | dxf::entities::EntityType::RadialDimension(_)
                | dxf::entities::EntityType::DiameterDimension(_)
                | dxf::entities::EntityType::AngularThreePointDimension(_)
                | dxf::entities::EntityType::OrdinateDimension(_)
        ) {
            // 块内 DIMENSION 统一由原始组码扫描处理，避免 R2000 子类标记实体重复导入
            continue;
        }
        let raw_layer = entity.common.layer.trim();
        let insert_layer = if raw_layer.is_empty() {
            "0".to_string()
        } else {
            decode_text_codes(raw_layer)
        };
        if let dxf::entities::EntityType::Insert(insert) = &entity.specific {
            let expansion = expand_insert(
                insert,
                vec2(-base.x, -base.y),
                &insert_layer,
                0,
                block_uuids,
                raw_blocks,
                xref_components,
                ctx,
                warnings,
                unsupported,
            );
            for geometry in expansion.refs {
                components.push(BlockComponent {
                    layer_name: insert_layer.clone(),
                    style: entity_style_from_common(&entity.common, warnings),
                    geometry,
                });
            }
            components.extend(expansion.components);
            continue;
        }
        let Some(geometry) = convert_basic_geometry_ext(
            &entity.specific,
            entity.common.elevation,
            ctx,
            warnings,
            unsupported,
        ) else {
            continue;
        };
        let geometry = match geometry {
            Geometry::Leader(mut leader) => {
                if let Some(reference) = block_leader_annotations.get(&entity_handle) {
                    if let Some(content) = block_mtext_map.get(reference) {
                        leader.text = content.clone();
                    }
                }
                Geometry::Leader(leader)
            }
            other => other,
        };
        let Some(shifted) = geometry.try_transformed(&shift) else {
            warnings.push(format!(
                "块「{block_name}」中的实体无法变换到块坐标系，已跳过"
            ));
            continue;
        };
        let style = entity_style_from_common(&entity.common, warnings);
        components.push(BlockComponent {
            layer_name: insert_layer,
            style,
            geometry: shifted,
        });
    }
    // 块内的原始 HATCH / DIMENSION（dxf crate 不解析或被静默丢弃）
    let block_key = block_name.to_ascii_lowercase();
    if let Some(records) = raw_dxf.block_dimensions.get(&block_key) {
        for record in records {
            let Some(geometry) = convert_raw_dimension(record, ctx, warnings) else {
                continue;
            };
            let Some(shifted) = geometry.try_transformed(&shift) else {
                continue;
            };
            let common = record.common();
            let style = style_from_raw_common(&common, warnings);
            let layer_name = {
                let raw_layer = common.layer.trim();
                if raw_layer.is_empty() {
                    "0".to_string()
                } else {
                    decode_text_codes(raw_layer)
                }
            };
            components.push(BlockComponent {
                layer_name,
                style,
                geometry: shifted,
            });
        }
    }
    if let Some(records) = raw_dxf.block_hatches.get(&block_key) {
        for record in records {
            let Some(hatch_data) = record.parse_hatch() else {
                warnings.push("HATCH 组码解析失败，已跳过".to_string());
                continue;
            };
            let common = record.common();
            let style = style_from_raw_common(&common, warnings);
            let layer_name = {
                let raw_layer = common.layer.trim();
                if raw_layer.is_empty() {
                    "0".to_string()
                } else {
                    decode_text_codes(raw_layer)
                }
            };
            for hatch in convert_raw_hatch(&hatch_data, warnings) {
                let Some(shifted) = Geometry::Hatch(hatch).try_transformed(&shift) else {
                    continue;
                };
                components.push(BlockComponent {
                    layer_name: layer_name.clone(),
                    style,
                    geometry: shifted,
                });
            }
        }
    }
    if let Some(records) = raw_dxf.block_mleaders.get(&block_key) {
        for record in records {
            let common = record.common();
            let style = style_from_raw_common(&common, warnings);
            let layer_name = {
                let raw_layer = common.layer.trim();
                if raw_layer.is_empty() {
                    "0".to_string()
                } else {
                    decode_text_codes(raw_layer)
                }
            };
            for geometry in convert_raw_mleader(record, warnings) {
                let Some(shifted) = geometry.try_transformed(&shift) else {
                    continue;
                };
                components.push(BlockComponent {
                    layer_name: layer_name.clone(),
                    style,
                    geometry: shifted,
                });
            }
        }
    }
    if let Some(records) = raw_dxf.block_acad_tables.get(&block_key) {
        for record in records {
            let Some(table_block_name) = record.table_block_name() else {
                continue;
            };
            let Some(table_block) = block_uuids
                .get(&decode_text_codes(table_block_name.trim()).to_ascii_lowercase())
                .copied()
            else {
                warnings.push(format!(
                    "块「{}」中的 ACAD_TABLE 显示块「{}」未找到，已跳过",
                    block_name,
                    table_block_name.trim()
                ));
                continue;
            };
            let common = record.common();
            let style = style_from_raw_common(&common, warnings);
            let layer_name = {
                let raw_layer = common.layer.trim();
                if raw_layer.is_empty() {
                    "0".to_string()
                } else {
                    decode_text_codes(raw_layer)
                }
            };
            components.push(BlockComponent {
                layer_name,
                style,
                geometry: Geometry::Block(BlockRef {
                    block: table_block,
                    transform: acad_table_transform(record, vec2(-base.x, -base.y)),
                    attributes: Vec::new(),
                }),
            });
        }
    }
    (components, attributes)
}

/// 从 ASCII DXF 文本字符串导入为文档。
pub fn import_dxf_str(text: &str) -> Result<DxfImport, IoError> {
    let normalized = normalize_dxf_text(text);
    import_dxf_core(&normalized, None, 0, Vec::new())
}

fn map_dxf_units(units: &dxf::enums::Units) -> LengthUnit {
    match units {
        dxf::enums::Units::Millimeters => LengthUnit::Millimeter,
        dxf::enums::Units::Centimeters => LengthUnit::Centimeter,
        dxf::enums::Units::Meters => LengthUnit::Meter,
        dxf::enums::Units::Inches | dxf::enums::Units::USSurveyInch => LengthUnit::Inch,
        dxf::enums::Units::Unitless => LengthUnit::Unitless,
        _ => LengthUnit::Unitless,
    }
}

fn import_dxf_core(
    normalized: &str,
    base_dir: Option<&Path>,
    xref_depth: usize,
    extra_warnings: Vec<String>,
) -> Result<DxfImport, IoError> {
    let mut cursor = Cursor::new(normalized.as_bytes());
    let drawing = dxf::Drawing::load_with_encoding(&mut cursor, encoding_rs::UTF_8)
        .map_err(|e| IoError::Dxf(e.to_string()))?;
    let mut warnings = extra_warnings;
    let raw = dxf_raw::parse_raw_dxf(normalized);
    for (label, count) in &raw.dropped {
        warnings.push(format!("跳过不支持的{label} × {count}"));
    }
    let (layer_specs, layer_warnings) = extract_dxf_layers(&drawing, &raw.layer_extras);
    warnings.extend(layer_warnings);
    let dim_bundle = build_dim_styles_bundle(&drawing, &raw.dim_styles, &mut warnings);
    let text_styles = collect_text_styles(&drawing);
    let imported_unit = map_dxf_units(&drawing.header.default_drawing_units);
    let image_defs = extract_image_definitions(&drawing);
    let ctx = ConvertCtx {
        dim_styles: &dim_bundle.map,
        image_defs: &image_defs,
        base_dir,
    };
    let mut unsupported: HashMap<&'static str, usize> = HashMap::new();

    // 预分配块 UUID，建立块索引
    let mut block_uuids: HashMap<String, Uuid> = HashMap::new();
    let mut raw_blocks: HashMap<String, &dxf::Block> = HashMap::new();
    let mut block_order: Vec<(String, &dxf::Block)> = Vec::new();
    for block in drawing.blocks() {
        let name = decode_text_codes(block.name.trim());
        if name.is_empty() || is_layout_block(&name) || is_dimension_block(&name) {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if raw_blocks.contains_key(&key) {
            warnings.push(format!("块「{name}」重名，后一个定义已跳过"));
            continue;
        }
        let is_xref = block.flags & 4 != 0 || !block.xref_path_name.trim().is_empty();
        if !is_xref {
            block_uuids.insert(key.clone(), Uuid::now_v7());
        }
        raw_blocks.insert(key.clone(), block);
        block_order.push((key, block));
    }

    // 加载外部参照
    let mut xref_components: HashMap<String, Vec<BlockComponent>> = HashMap::new();
    let mut xref_records: Vec<XrefRecord> = Vec::new();
    let mut xref_defs: Vec<(Uuid, String, Vec<BlockComponent>)> = Vec::new();
    for (key, block) in &block_order {
        let is_xref = block.flags & 4 != 0 || !block.xref_path_name.trim().is_empty();
        if !is_xref {
            continue;
        }
        let name = decode_text_codes(block.name.trim());
        let raw_path = if block.xref_path_name.trim().is_empty() {
            name.clone()
        } else {
            block.xref_path_name.trim().to_string()
        };
        match load_xref_components(&raw_path, base_dir, xref_depth, &mut warnings) {
            Some((resolved, components)) => {
                let uuid = Uuid::now_v7();
                xref_components.insert(key.clone(), components.clone());
                block_uuids.insert(key.clone(), uuid);
                xref_records.push(XrefRecord {
                    name: name.clone(),
                    path: resolved,
                    block: uuid,
                });
                xref_defs.push((uuid, name, components));
            }
            None => {
                // 外部参照缺失或格式不支持：创建可见占位块并保留 XrefRecord，供应用内重新绑定
                let (resolved_path, _) = resolve_asset_path(base_dir, &raw_path);
                let placeholder = placeholder_xref_components(&name, &resolved_path);
                let uuid = Uuid::now_v7();
                xref_components.insert(key.clone(), placeholder.clone());
                block_uuids.insert(key.clone(), uuid);
                xref_records.push(XrefRecord {
                    name: name.clone(),
                    path: resolved_path,
                    block: uuid,
                });
                xref_defs.push((uuid, name.clone(), placeholder));
                warnings.push(format!(
                    "外部参照「{name}」未解析，已创建占位块；可在外部参照对话框中重新绑定 .dxf/.rcad 文件"
                ));
            }
        }
    }

    // 构建普通块定义（嵌套 INSERT / 非等比烘焙）
    let mut built_blocks: Vec<BuiltBlock> = Vec::new();
    for (key, block) in &block_order {
        let is_xref = block.flags & 4 != 0 || !block.xref_path_name.trim().is_empty();
        if is_xref {
            continue;
        }
        let Some(uuid) = block_uuids.get(key).copied() else {
            continue;
        };
        let name = decode_text_codes(block.name.trim());
        let (components, attributes) = build_block_components(
            block,
            &block_uuids,
            &raw_blocks,
            &xref_components,
            &raw,
            &ctx,
            &mut warnings,
            &mut unsupported,
        );
        if components.is_empty() && attributes.is_empty() {
            continue;
        }
        let base_point = to_point2(&block.base_point).unwrap_or_else(|| pt(0.0, 0.0));
        built_blocks.push(BuiltBlock {
            uuid,
            name,
            base_point,
            components,
            attributes,
        });
    }
    let mut available_blocks: HashSet<Uuid> = HashSet::new();
    for block in &built_blocks {
        available_blocks.insert(block.uuid);
    }
    for (uuid, _, _) in &xref_defs {
        available_blocks.insert(*uuid);
    }

    let mut document = Document::new();
    let mut handles = DxfHandleMap::default();
    let mut layer_ids: HashMap<String, LayerId> = HashMap::new();
    let dxf_layers: HashMap<String, &LayerSpec> = layer_specs
        .iter()
        .map(|spec| (spec.name.to_ascii_lowercase(), spec))
        .collect();
    let document_units = document.units();
    let entity_list: Vec<&dxf::entities::Entity> = drawing.entities().collect();
    let mtext_annotations = collect_mtext_annotations(&entity_list);
    let (leader_annotations, annotated_mtext) =
        collect_leader_annotations(&entity_list, &mtext_annotations);

    let result: Result<(), DocumentError> = document.transact(|tx| {
        // 1. 图层表
        let default_id = tx.default_layer();
        layer_ids.insert("0".to_string(), default_id);
        if let Some(spec) = dxf_layers.get("0") {
            apply_layer_spec(tx, default_id, spec)?;
        }
        for spec in &layer_specs {
            let key = spec.name.to_ascii_lowercase();
            if layer_ids.contains_key(&key) || key == "0" {
                continue;
            }
            let id = tx.add_layer(spec.name.clone(), spec.color)?;
            apply_layer_spec(tx, id, spec)?;
            layer_ids.insert(key, id);
        }
        tx.set_units(UnitSettings {
            unit: imported_unit,
            ..document_units
        })?;
        for style in &text_styles {
            if let Err(error) = tx.save_text_style(style.clone()) {
                warnings.push(format!("文字样式「{}」导入失败：{error}", style.name));
            }
        }
        for (name, style) in &dim_bundle.named {
            if let Err(error) = tx.save_dimension_style(NamedDimensionStyle {
                name: name.clone(),
                style: *style,
            }) {
                warnings.push(format!("标注样式「{name}」导入失败：{error}"));
            }
        }
        let requested_text_style = decode_text_codes(drawing.header.text_style.trim());
        if !requested_text_style.is_empty() {
            let _ = tx.set_current_text_style(&requested_text_style);
        }
        let requested_dim_style = decode_text_codes(drawing.header.dimension_style_name.trim());
        if !requested_dim_style.is_empty() {
            let _ = tx.set_current_dimension_style(&requested_dim_style);
        }
        // 2. 块定义
        for block in built_blocks {
            for component in &block.components {
                if !component.layer_name.eq_ignore_ascii_case("0") {
                    ensure_layer(tx, &mut layer_ids, &component.layer_name)?;
                }
            }
            match tx.add_block_definition_with_uuid(
                block.uuid,
                block.name.clone(),
                block.base_point,
                block.components,
                block.attributes,
            ) {
                Ok(()) => {}
                Err(DocumentError::DuplicateBlockName(_)) => {
                    warnings.push(format!("块「{}」重名，后一个定义已跳过", block.name));
                }
                Err(error) => {
                    warnings.push(format!("创建块「{}」失败：{error}", block.name));
                }
            }
        }
        for (uuid, name, components) in xref_defs {
            match tx.add_block_definition_with_uuid(
                uuid,
                name.clone(),
                pt(0.0, 0.0),
                components,
                Vec::new(),
            ) {
                Ok(()) => {}
                Err(error) => warnings.push(format!("创建外部参照块「{name}」失败：{error}")),
            }
        }
        for record in xref_records {
            tx.save_xref_record(record)?;
        }
        // 3. 模型空间实体
        for entity in drawing.entities() {
            if entity.common.is_in_paper_space {
                continue;
            }
            if !entity.common.is_visible {
                *unsupported.entry("不可见实体").or_insert(0) += 1;
                continue;
            }
            let handle = entity_handle_upper(entity);
            if matches!(entity.specific, dxf::entities::EntityType::MText(_))
                && annotated_mtext.contains(&handle)
            {
                continue;
            }
            let layer_id = ensure_layer(tx, &mut layer_ids, &entity.common.layer)?;
            let style = entity_style_from_common(&entity.common, &mut warnings);
            let mut geometries: Vec<Geometry> = Vec::new();
            let mut baked_components: Vec<BlockComponent> = Vec::new();
            match &entity.specific {
                dxf::entities::EntityType::Insert(insert) => {
                    let insert_layer = {
                        let raw = entity.common.layer.trim();
                        if raw.is_empty() {
                            "0".to_string()
                        } else {
                            decode_text_codes(raw)
                        }
                    };
                    let expansion = expand_insert(
                        insert,
                        vec2(0.0, 0.0),
                        &insert_layer,
                        0,
                        &block_uuids,
                        &raw_blocks,
                        &xref_components,
                        &ctx,
                        &mut warnings,
                        &mut unsupported,
                    );
                    geometries = expansion.refs;
                    baked_components = expansion.components;
                }
                dxf::entities::EntityType::RotatedDimension(_)
                | dxf::entities::EntityType::RadialDimension(_)
                | dxf::entities::EntityType::DiameterDimension(_)
                | dxf::entities::EntityType::AngularThreePointDimension(_)
                | dxf::entities::EntityType::OrdinateDimension(_) => {
                    // 顶层 DIMENSION 由原始组码扫描统一处理，避免 R12 无子类标记被丢弃
                }
                dxf::entities::EntityType::Leader(_) => {
                    let specific = &entity.specific;
                    if let Some(geometry) = convert_basic_geometry_ext(
                        specific,
                        entity.common.elevation,
                        &ctx,
                        &mut warnings,
                        &mut unsupported,
                    ) {
                        let geometry = match geometry {
                            Geometry::Leader(mut leader) => {
                                if let Some(reference) = leader_annotations.get(&handle) {
                                    if let Some(content) = mtext_annotations.get(reference) {
                                        leader.text = content.clone();
                                    }
                                }
                                Geometry::Leader(leader)
                            }
                            other => other,
                        };
                        geometries.push(geometry);
                    }
                }
                specific => {
                    let geometry = convert_basic_geometry_ext(
                        specific,
                        entity.common.elevation,
                        &ctx,
                        &mut warnings,
                        &mut unsupported,
                    );
                    if geometry.is_none()
                        && matches!(
                            specific,
                            dxf::entities::EntityType::Line(_)
                                | dxf::entities::EntityType::Circle(_)
                                | dxf::entities::EntityType::Arc(_)
                                | dxf::entities::EntityType::LwPolyline(_)
                                | dxf::entities::EntityType::Polyline(_)
                                | dxf::entities::EntityType::Text(_)
                                | dxf::entities::EntityType::MText(_)
                                | dxf::entities::EntityType::ModelPoint(_)
                        )
                    {
                        let kind = match specific {
                            dxf::entities::EntityType::Line(_) => "LINE",
                            dxf::entities::EntityType::Circle(_) => "CIRCLE",
                            dxf::entities::EntityType::Arc(_) => "ARC",
                            dxf::entities::EntityType::LwPolyline(_) => "LWPOLYLINE",
                            dxf::entities::EntityType::Polyline(_) => "POLYLINE",
                            dxf::entities::EntityType::Text(_) => "TEXT",
                            dxf::entities::EntityType::MText(_) => "MTEXT",
                            dxf::entities::EntityType::ModelPoint(_) => "POINT",
                            _ => "实体",
                        };
                        let skipped_polyline = matches!(
                            specific,
                            dxf::entities::EntityType::Polyline(poly) if poly.flags & (16 | 64) != 0
                        );
                        if !skipped_polyline {
                            warnings.push(format!(
                                "{kind} 几何无效（半径为负、内容为空或坐标非法），已跳过"
                            ));
                        }
                    }
                    geometries.extend(geometry);
                }
            }
            let mut record_handle = |id: EntityId| {
                if !handle.is_empty() && handle != "0" {
                    handles.handle_to_entity.entry(handle.clone()).or_insert(id);
                    handles.entity_to_handle.entry(id).or_insert(handle.clone());
                }
            };
            for geometry in geometries {
                let id = tx.add_entity(geometry, layer_id)?;
                if !style.is_by_layer() {
                    tx.set_entity_style(id, style)?;
                }
                record_handle(id);
            }
            for component in baked_components {
                let component_layer = ensure_layer(tx, &mut layer_ids, &component.layer_name)?;
                let mut merged = component.style;
                if merged.color.is_none() {
                    merged.color = style.color;
                }
                if merged.linetype.is_none() {
                    merged.linetype = style.linetype;
                }
                if merged.lineweight.is_none() {
                    merged.lineweight = style.lineweight;
                }
                if merged.transparency.is_none() {
                    merged.transparency = style.transparency;
                }
                let id = tx.add_entity(component.geometry, component_layer)?;
                if !merged.is_by_layer() {
                    tx.set_entity_style(id, merged)?;
                }
                record_handle(id);
            }
        }
        // 4. 原始组码解析出的 DIMENSION（兼容 R12 无子类标记）
        for record in &raw.dimension_records {
            let Some(geometry) = convert_raw_dimension(record, &ctx, &mut warnings) else {
                continue;
            };
            let common = record.common();
            let layer_id = ensure_layer(tx, &mut layer_ids, &common.layer)?;
            let style = style_from_raw_common(&common, &mut warnings);
            let handle = common.handle.clone();
            let id = tx.add_entity(geometry, layer_id)?;
            if !style.is_by_layer() {
                tx.set_entity_style(id, style)?;
            }
            if !handle.is_empty() && handle != "0" {
                handles.handle_to_entity.entry(handle.clone()).or_insert(id);
                handles.entity_to_handle.entry(id).or_insert(handle);
            }
        }
        // 5. 原始组码解析出的 HATCH
        for record in &raw.hatch_records {
            let Some(hatch_data) = record.parse_hatch() else {
                warnings.push("HATCH 组码解析失败，已跳过".to_string());
                continue;
            };
            let hatches = convert_raw_hatch(&hatch_data, &mut warnings);
            if hatches.is_empty() {
                continue;
            }
            let common = record.common();
            let layer_id = ensure_layer(tx, &mut layer_ids, &common.layer)?;
            let style = style_from_raw_common(&common, &mut warnings);
            let handle = common.handle.clone();
            for hatch in hatches {
                let id = tx.add_entity(Geometry::Hatch(hatch), layer_id)?;
                if !style.is_by_layer() {
                    tx.set_entity_style(id, style)?;
                }
                if !handle.is_empty() && handle != "0" {
                    handles.handle_to_entity.entry(handle.clone()).or_insert(id);
                    handles.entity_to_handle.entry(id).or_insert(handle.clone());
                }
            }
        }
        // 6. 原始组码解析出的 MLEADER
        for record in &raw.mleader_records {
            let geometries = convert_raw_mleader(record, &mut warnings);
            if geometries.is_empty() {
                continue;
            }
            let common = record.common();
            let layer_id = ensure_layer(tx, &mut layer_ids, &common.layer)?;
            let style = style_from_raw_common(&common, &mut warnings);
            let handle = common.handle.clone();
            for geometry in geometries {
                let id = tx.add_entity(geometry, layer_id)?;
                if !style.is_by_layer() {
                    tx.set_entity_style(id, style)?;
                }
                if !handle.is_empty() && handle != "0" {
                    handles.handle_to_entity.entry(handle.clone()).or_insert(id);
                    handles.entity_to_handle.entry(id).or_insert(handle.clone());
                }
            }
        }
        // 7. 原始组码解析出的 ACAD_TABLE（使用内嵌显示块）
        for record in &raw.acad_table_records {
            let Some(geometry) =
                convert_raw_acad_table(record, &block_uuids, &available_blocks, &mut warnings)
            else {
                continue;
            };
            let common = record.common();
            let layer_id = ensure_layer(tx, &mut layer_ids, &common.layer)?;
            let style = style_from_raw_common(&common, &mut warnings);
            let handle = common.handle.clone();
            let id = tx.add_entity(geometry, layer_id)?;
            if !style.is_by_layer() {
                tx.set_entity_style(id, style)?;
            }
            if !handle.is_empty() && handle != "0" {
                handles.handle_to_entity.entry(handle).or_insert(id);
                handles.entity_to_handle.entry(id).or_insert(common.handle);
            }
        }
        Ok(())
    });
    if let Err(error) = result {
        return Err(IoError::Document(error));
    }
    for (label, count) in unsupported {
        if label == "不可见实体" {
            warnings.push(format!("跳过不可见实体 × {count}"));
        } else {
            warnings.push(format!("跳过不支持的{label} × {count}"));
        }
    }
    // 图层句柄映射
    for layer in drawing.layers() {
        let name = decode_text_codes(layer.name.trim()).to_ascii_lowercase();
        let Some(layer_id) = layer_ids.get(&name).copied() else {
            continue;
        };
        let handle = layer.handle.as_string().trim().to_ascii_uppercase();
        if !handle.is_empty() && handle != "0" {
            handles.handle_to_layer.insert(handle.clone(), layer_id);
            handles.layer_to_handle.insert(layer_id, handle);
        }
    }
    Ok(DxfImport {
        document,
        handles,
        warnings,
    })
}

fn apply_layer_spec(
    tx: &mut cad_core::Transaction<'_>,
    id: LayerId,
    spec: &LayerSpec,
) -> Result<(), DocumentError> {
    tx.set_layer_color(id, spec.color)?;
    tx.set_layer_linetype(id, spec.linetype)?;
    tx.set_layer_lineweight(id, spec.lineweight)?;
    tx.set_layer_visible(id, spec.visible)?;
    tx.set_layer_locked(id, spec.locked)?;
    if let Some(transparency) = spec.transparency {
        tx.set_layer_transparency(id, transparency)?;
    }
    Ok(())
}

/// 从 DXF 字节（ASCII / 常用编码）导入。
pub fn import_dxf_bytes(bytes: &[u8]) -> Result<DxfImport, IoError> {
    ensure_dxf_size(bytes.len())?;
    let (text, decode_warnings) = decode_dxf_bytes(bytes);
    let normalized = normalize_dxf_text(&text);
    import_dxf_core(&normalized, None, 0, decode_warnings)
}

/// 从文件路径导入 DXF（相对图像 / 外部参照路径按该文件所在目录解析）。
pub fn import_dxf_file(path: impl AsRef<Path>) -> Result<DxfImport, IoError> {
    let path = path.as_ref();
    let metadata = std::fs::metadata(path)?;
    ensure_dxf_size(usize::try_from(metadata.len()).unwrap_or(usize::MAX))?;
    let bytes = std::fs::read(path)?;
    let (text, decode_warnings) = decode_dxf_bytes(&bytes);
    let normalized = normalize_dxf_text(&text);
    let base_dir = path.parent().map(|p| {
        if p.as_os_str().is_empty() {
            Path::new(".")
        } else {
            p
        }
    });
    import_dxf_core(&normalized, base_dir, 0, decode_warnings)
}

// ---------- 导出（R2000 / AC1015 ASCII 子集）----------

fn fmt_num(value: f64) -> String {
    if !value.is_finite() {
        return "0.0".to_string();
    }
    let rounded = if value == 0.0 { 0.0 } else { value };
    let mut text = format!("{rounded:.10}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    if text == "-0.0" {
        text = "0.0".to_string();
    }
    text
}

struct DxfWriter<'a> {
    out: &'a mut String,
    /// 当前写出实体的 owner 句柄（330）；写块内容/模型空间实体时由导出流程设置。
    owner: Option<String>,
}

impl<'a> DxfWriter<'a> {
    fn new(out: &'a mut String) -> Self {
        Self { out, owner: None }
    }
    fn pair(&mut self, code: i32, value: impl std::fmt::Display) {
        self.out.push_str(&format!("{code:>3}\r\n{value}\r\n"));
    }
    fn num(&mut self, code: i32, value: f64) {
        self.pair(code, fmt_num(value));
    }
}

fn dxf_transparency_value(transparency: f32) -> i32 {
    let opacity = ((1.0 - transparency.clamp(0.0, 1.0)) * 255.0).round() as i32 & 0xFF;
    0x0200_0000 | opacity
}

fn true_color_value(color: Color) -> i32 {
    let rgb = color.to_rgb_array();
    (i32::from(rgb[0]) << 16) | (i32::from(rgb[1]) << 8) | i32::from(rgb[2])
}

fn write_style_pairs(w: &mut DxfWriter<'_>, style: &EntityStyle) {
    if let Some(linetype) = style.linetype {
        w.pair(6, linetype_to_dxf_name(linetype));
    }
    if let Some(color) = style.color {
        w.pair(62, rgb_to_aci(color));
        w.pair(420, true_color_value(color));
    }
    if let Some(lineweight) = style.lineweight {
        let raw = (lineweight * 100.0).round() as i32;
        if raw > 0 {
            w.pair(370, raw);
        }
    }
    if let Some(transparency) = style.transparency {
        if transparency > 1e-6 {
            w.pair(440, dxf_transparency_value(transparency));
        }
    }
}

/// 把非 ASCII 字符转义为 `\U+XXXX`，保证 R2000（ASCII 代码页）文件中的 Unicode 文字可被正确处理。
fn escape_dxf_unicode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buffer = [0u16; 2];
            for unit in ch.encode_utf16(&mut buffer) {
                out.push_str(&format!("\\U+{unit:04X}"));
            }
        }
    }
    out
}

/// 导出填充图案的线族定义：(相对角度°, 间距倍率, 相位倍率)，与 cad-core 内置图案库一致。
fn hatch_pattern_specs(pattern: &str) -> Option<&'static [(f64, f64, f64)]> {
    match pattern.trim().to_ascii_uppercase().as_str() {
        "ANSI31" => Some(&[(45.0, 1.0, 0.0)]),
        "ANSI32" => Some(&[(45.0, 1.0, 0.0), (45.0, 1.0, 0.2)]),
        "ANSI33" => Some(&[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0)]),
        "ANSI37" => Some(&[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0)]),
        "ANSI38" => Some(&[(45.0, 1.0, 0.0), (135.0, 1.0, 0.0), (45.0, 1.0, 0.25)]),
        "CROSS" => Some(&[(0.0, 1.0, 0.0), (90.0, 1.0, 0.0)]),
        "NET" => Some(&[(0.0, 0.5, 0.0), (90.0, 0.5, 0.0)]),
        "HONEYCOMB" | "HEX" => Some(&[(0.0, 1.0, 0.0), (60.0, 1.0, 0.0), (120.0, 1.0, 0.0)]),
        "TRIPLE" => Some(&[(0.0, 1.0, 0.0), (60.0, 1.0, 0.0), (120.0, 1.0, 0.0)]),
        "DIAGONAL" => Some(&[(45.0, 1.0, 0.0), (-45.0, 1.0, 0.0)]),
        "VERTICAL" => Some(&[(90.0, 1.0, 0.0)]),
        "HORIZONTAL" => Some(&[(0.0, 1.0, 0.0)]),
        _ => None,
    }
}

fn write_ellipse_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    ellipse: &Ellipse,
) {
    write_entity_common(w, "ELLIPSE", handle, layer_name, style);
    w.pair(100, "AcDbEllipse");
    let (rx, ry, rotation) = (ellipse.rx(), ellipse.ry(), ellipse.rotation());
    let (major_len, ratio, angle) = if rx >= ry {
        (rx, ry / rx, rotation)
    } else {
        (ry, rx / ry, rotation + PI / 2.0)
    };
    let center = ellipse.center();
    w.num(10, center.x);
    w.num(20, center.y);
    w.num(30, 0.0);
    w.num(11, major_len * angle.cos());
    w.num(21, major_len * angle.sin());
    w.num(31, 0.0);
    w.num(210, 0.0);
    w.num(220, 0.0);
    w.num(230, 1.0);
    w.num(40, ratio);
    w.num(41, 0.0);
    w.num(42, TAU);
}

fn write_spline_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    spline: &Spline,
) {
    write_entity_common(w, "SPLINE", handle, layer_name, style);
    w.pair(100, "AcDbSpline");
    w.num(210, 0.0);
    w.num(220, 0.0);
    w.num(230, 1.0);
    w.pair(70, if spline.closed { 9 } else { 8 });
    w.pair(71, 3);
    w.pair(72, 0);
    w.pair(73, 0);
    w.pair(74, spline.points.len());
    w.num(42, 1e-7);
    w.num(43, 1e-7);
    w.num(44, 1e-7);
    for point in &spline.points {
        w.num(11, point.x);
        w.num(21, point.y);
        w.num(31, 0.0);
    }
}

fn write_hatch_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    hatch: &Hatch,
) {
    write_entity_common(w, "HATCH", handle, layer_name, style);
    w.pair(100, "AcDbHatch");
    w.num(10, 0.0);
    w.num(20, 0.0);
    w.num(30, 0.0);
    w.num(210, 0.0);
    w.num(220, 0.0);
    w.num(230, 1.0);
    let solid = hatch.is_solid_fill();
    let raw_pattern = hatch.pattern.trim();
    let pattern_upper = raw_pattern.to_ascii_uppercase();
    let specs = if solid {
        None
    } else {
        hatch_pattern_specs(&pattern_upper)
    };
    if solid {
        w.pair(2, "SOLID");
        w.pair(70, 1);
    } else if raw_pattern.is_empty() {
        w.pair(2, "USER");
        w.pair(70, 0);
    } else {
        w.pair(2, raw_pattern);
        w.pair(70, 0);
    }
    w.pair(71, 0);
    let islands = hatch.active_islands();
    let mut loops: Vec<&[Point2]> = Vec::with_capacity(1 + islands.len());
    loops.push(hatch.boundary.as_slice());
    loops.extend(islands);
    w.pair(91, loops.len());
    for (index, points) in loops.iter().enumerate() {
        w.pair(92, if index == 0 { 3 } else { 2 });
        w.pair(72, 0);
        w.pair(73, 1);
        w.pair(93, points.len());
        for point in points.iter() {
            w.num(10, point.x);
            w.num(20, point.y);
        }
        w.pair(97, 0);
    }
    let hatch_style = match hatch.island_mode {
        IslandMode::Normal => 0,
        IslandMode::Outer => 1,
        IslandMode::Ignore => 2,
    };
    w.pair(75, hatch_style);
    let angle_deg = hatch.angle.to_degrees();
    if solid {
        w.pair(76, 1);
        w.num(52, 0.0);
        w.num(41, 1.0);
        w.pair(77, 0);
        w.pair(78, 0);
        w.pair(98, 0);
        return;
    }
    let spacing = if hatch.spacing.is_finite() && hatch.spacing > 0.0 {
        hatch.spacing
    } else {
        3.175
    };
    let builtin = specs.is_some();
    w.pair(
        76,
        if builtin {
            1
        } else if raw_pattern.is_empty() {
            0
        } else {
            1
        },
    );
    w.num(52, angle_deg);
    w.num(41, 1.0);
    w.pair(77, if hatch.double { 1 } else { 0 });
    if let Some(specs) = specs {
        w.pair(78, specs.len());
        for (index, (offset_deg, ratio, phase)) in specs.iter().enumerate() {
            let theta = offset_deg.to_radians();
            let normal = (-theta.sin(), theta.cos());
            let length = if index == 0 { spacing } else { spacing * ratio };
            let base_offset = spacing * phase;
            w.num(53, *offset_deg);
            w.num(43, normal.0 * base_offset);
            w.num(44, normal.1 * base_offset);
            w.num(45, normal.0 * length);
            w.num(46, normal.1 * length);
            w.pair(79, 0);
        }
    } else if hatch.double {
        w.pair(78, 2);
        for (offset_deg, dx, dy) in [(0.0, 0.0, spacing), (90.0, -spacing, 0.0)] {
            w.num(53, offset_deg);
            w.num(43, 0.0);
            w.num(44, 0.0);
            w.num(45, dx);
            w.num(46, dy);
            w.pair(79, 0);
        }
    } else {
        w.pair(78, 1);
        w.num(53, 0.0);
        w.num(43, 0.0);
        w.num(44, 0.0);
        w.num(45, 0.0);
        w.num(46, spacing);
        w.pair(79, 0);
    }
    w.pair(98, 0);
}

#[allow(clippy::too_many_arguments)]
fn write_dimension_header(
    w: &mut DxfWriter<'_>,
    handle: &str,
    layer_name: &str,
    style: &EntityStyle,
    def_point: Point2,
    text_mid: Point2,
    type_code: i32,
    measurement: f64,
    dim_style_name: &str,
    block_name: Option<&str>,
) {
    write_entity_common(w, "DIMENSION", handle, layer_name, style);
    w.pair(100, "AcDbDimension");
    w.pair(2, block_name.unwrap_or(""));
    w.pair(3, escape_dxf_unicode(dim_style_name));
    w.num(10, def_point.x);
    w.num(20, def_point.y);
    w.num(30, 0.0);
    w.num(11, text_mid.x);
    w.num(21, text_mid.y);
    w.num(31, 0.0);
    w.pair(70, type_code);
    w.pair(71, 5);
    w.num(42, measurement);
    w.pair(1, "");
}

fn write_dimension_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    dimension: &Dimension,
    dim_style_name: &str,
    block_name: Option<&str>,
) {
    let graphics = dimension.graphics();
    let text_mid = graphics.text_anchor;
    let measurement = dimension.value();
    match dimension.kind {
        DimensionKind::Linear {
            p1,
            p2,
            line_point,
            axis,
        } => {
            let (type_code, rotation) = match axis {
                LinearAxis::Horizontal => (0, 0.0),
                LinearAxis::Vertical => (0, 90.0),
                LinearAxis::Aligned => (1, (p2.y - p1.y).atan2(p2.x - p1.x).to_degrees()),
            };
            write_dimension_header(
                w,
                handle,
                layer_name,
                style,
                line_point,
                text_mid,
                type_code,
                measurement,
                dim_style_name,
                block_name,
            );
            w.pair(100, "AcDbAlignedDimension");
            w.num(13, p1.x);
            w.num(23, p1.y);
            w.num(33, 0.0);
            w.num(14, p2.x);
            w.num(24, p2.y);
            w.num(34, 0.0);
            w.num(50, rotation);
            if type_code == 0 {
                w.pair(100, "AcDbRotatedDimension");
            }
        }
        DimensionKind::Angular {
            vertex,
            p1,
            p2,
            radius,
        } => {
            let d1 = vec2(p1.x - vertex.x, p1.y - vertex.y);
            let d2 = vec2(p2.x - vertex.x, p2.y - vertex.y);
            let l1 = d1.x.hypot(d1.y);
            let l2 = d2.x.hypot(d2.y);
            let dir = if l1 > 1e-12 && l2 > 1e-12 {
                let sum = vec2(d1.x / l1 + d2.x / l2, d1.y / l1 + d2.y / l2);
                let len = sum.x.hypot(sum.y);
                if len > 1e-9 {
                    vec2(sum.x / len, sum.y / len)
                } else {
                    vec2(-d1.y / l1, d1.x / l1)
                }
            } else {
                vec2(1.0, 0.0)
            };
            let arc_point = pt(vertex.x + dir.x * radius, vertex.y + dir.y * radius);
            write_dimension_header(
                w,
                handle,
                layer_name,
                style,
                arc_point,
                text_mid,
                5,
                measurement,
                dim_style_name,
                block_name,
            );
            w.pair(100, "AcDb3PointAngularDimension");
            w.num(13, p1.x);
            w.num(23, p1.y);
            w.num(33, 0.0);
            w.num(14, p2.x);
            w.num(24, p2.y);
            w.num(34, 0.0);
            w.num(15, vertex.x);
            w.num(25, vertex.y);
            w.num(35, 0.0);
            w.num(16, arc_point.x);
            w.num(26, arc_point.y);
            w.num(36, 0.0);
        }
        DimensionKind::Radial {
            center,
            radius,
            angle,
        } => {
            let edge = pt(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            );
            write_dimension_header(
                w,
                handle,
                layer_name,
                style,
                center,
                text_mid,
                4,
                measurement,
                dim_style_name,
                block_name,
            );
            w.pair(100, "AcDbRadialDimension");
            w.num(15, edge.x);
            w.num(25, edge.y);
            w.num(35, 0.0);
            w.num(40, 0.0);
        }
        DimensionKind::Diameter {
            center,
            radius,
            angle,
        } => {
            let edge = pt(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            );
            write_dimension_header(
                w,
                handle,
                layer_name,
                style,
                center,
                text_mid,
                3,
                measurement,
                dim_style_name,
                block_name,
            );
            w.pair(100, "AcDbDiametricDimension");
            w.num(15, edge.x);
            w.num(25, edge.y);
            w.num(35, 0.0);
            w.num(40, 0.0);
        }
        DimensionKind::Ordinate {
            point,
            leader_point,
            axis,
        } => {
            let type_code = match axis {
                OrdinateAxis::X => 6 + 64,
                OrdinateAxis::Y => 6,
            };
            write_dimension_header(
                w,
                handle,
                layer_name,
                style,
                point,
                text_mid,
                type_code,
                measurement,
                dim_style_name,
                block_name,
            );
            w.pair(100, "AcDbOrdinateDimension");
            w.num(13, point.x);
            w.num(23, point.y);
            w.num(33, 0.0);
            w.num(14, leader_point.x);
            w.num(24, leader_point.y);
            w.num(34, 0.0);
        }
        DimensionKind::ArcLength { .. } => {}
    }
}

fn write_entity_common(
    w: &mut DxfWriter<'_>,
    kind: &str,
    handle: &str,
    layer_name: &str,
    style: &EntityStyle,
) {
    w.pair(0, kind);
    w.pair(5, handle);
    if let Some(owner) = w.owner.clone() {
        w.pair(330, owner);
    }
    w.pair(100, "AcDbEntity");
    w.pair(8, escape_dxf_unicode(layer_name));
    write_style_pairs(w, style);
}

fn write_line_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    start: Point2,
    end: Point2,
) {
    write_entity_common(w, "LINE", handle, layer_name, style);
    w.pair(100, "AcDbLine");
    w.num(10, start.x);
    w.num(20, start.y);
    w.num(30, 0.0);
    w.num(11, end.x);
    w.num(21, end.y);
    w.num(31, 0.0);
}

fn write_text_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    anchor: Point2,
    height: f64,
    content: &str,
) {
    write_entity_common(w, "TEXT", handle, layer_name, style);
    w.pair(100, "AcDbText");
    w.num(10, anchor.x);
    w.num(20, anchor.y);
    w.num(30, 0.0);
    w.num(40, height);
    let escaped = escape_dxf_unicode(content).replace(['\n', '\r'], "\\P");
    w.pair(1, escaped);
    w.pair(100, "AcDbText");
}

fn write_lwpolyline_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    points: &[Point2],
    closed: bool,
) {
    write_entity_common(w, "LWPOLYLINE", handle, layer_name, style);
    w.pair(100, "AcDbPolyline");
    w.pair(90, points.len());
    w.pair(70, if closed { 1 } else { 0 });
    for point in points {
        w.num(10, point.x);
        w.num(20, point.y);
    }
}

struct PendingImageDef {
    handle: String,
    path: String,
    pixel_width: u32,
    pixel_height: u32,
}

/// 读取 PNG / JPEG 头部获取像素尺寸（无法识别时回退 1×1 像素）。
fn probe_image_size(path: &str) -> (u32, u32) {
    let Ok(file) = std::fs::File::open(path) else {
        return (1, 1);
    };
    let mut header = Vec::new();
    if file.take(256 * 1024).read_to_end(&mut header).is_err() {
        return (1, 1);
    }
    if header.len() >= 24 && &header[..8] == b"\x89PNG\r\n\x1a\n" {
        let width = u32::from_be_bytes([header[16], header[17], header[18], header[19]]);
        let height = u32::from_be_bytes([header[20], header[21], header[22], header[23]]);
        if width > 0 && height > 0 {
            return (width, height);
        }
    }
    if header.len() >= 4 && header[0] == 0xFF && header[1] == 0xD8 {
        let mut index = 2usize;
        while index + 4 <= header.len() {
            if header[index] != 0xFF {
                index += 1;
                continue;
            }
            let marker = header[index + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                index += 2;
                continue;
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let length = u16::from_be_bytes([header[index + 2], header[index + 3]]) as usize;
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && index + 9 <= header.len()
            {
                let height = u16::from_be_bytes([header[index + 5], header[index + 6]]) as u32;
                let width = u16::from_be_bytes([header[index + 7], header[index + 8]]) as u32;
                if width > 0 && height > 0 {
                    return (width, height);
                }
            }
            if length < 2 {
                break;
            }
            index += 2 + length;
        }
    }
    (1, 1)
}

fn mtext_escape_char(ch: char) -> String {
    match ch {
        '\\' => "\\\\".to_string(),
        '{' => "\\{".to_string(),
        '}' => "\\}".to_string(),
        '\n' => "\\P".to_string(),
        '\r' => String::new(),
        _ if ch.is_ascii() => ch.to_string(),
        _ => {
            let mut out = String::new();
            let mut buffer = [0u16; 2];
            for unit in ch.encode_utf16(&mut buffer) {
                out.push_str(&format!("\\U+{unit:04X}"));
            }
            out
        }
    }
}

fn write_mtext_content(w: &mut DxfWriter<'_>, content: &str) {
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in content.chars() {
        let token = mtext_escape_char(ch);
        if !current.is_empty() && current.len() + token.len() > 200 {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(&token);
    }
    if !current.is_empty() || chunks.is_empty() {
        chunks.push(current);
    }
    if chunks.len() == 1 {
        w.pair(1, &chunks[0]);
    } else {
        for chunk in &chunks[..chunks.len() - 1] {
            w.pair(3, chunk);
        }
        if let Some(last) = chunks.last() {
            w.pair(1, last);
        }
    }
}

fn write_mtext_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    position: Point2,
    height: f64,
    content: &str,
) {
    write_entity_common(w, "MTEXT", handle, layer_name, style);
    w.pair(100, "AcDbMText");
    w.num(10, position.x);
    w.num(20, position.y);
    w.num(30, 0.0);
    w.num(40, height);
    w.num(41, 0.0);
    w.pair(71, 5);
    w.pair(72, 1);
    w.pair(7, "Standard");
    write_mtext_content(w, content);
}

fn write_text_or_mtext_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    position: Point2,
    height: f64,
    content: &str,
) {
    if content.contains(['\n', '\r']) {
        write_mtext_geometry(w, layer_name, style, handle, position, height, content);
    } else {
        write_text_geometry(w, layer_name, style, handle, position, height, content);
    }
}

fn write_leader_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    leader: &Leader,
    alloc_handle: &mut dyn FnMut() -> String,
    dim_styles: &[(String, DimensionStyle)],
) {
    let text_handle = if leader.text.trim().is_empty() {
        None
    } else {
        Some(alloc_handle())
    };
    write_entity_common(w, "LEADER", handle, layer_name, style);
    w.pair(100, "AcDbLeader");
    if leader.arrow_size.is_finite() && leader.arrow_size > 0.0 {
        if let Some((name, _)) = dim_styles.iter().find(|(_, entry)| {
            (entry.arrow_size - leader.arrow_size).abs() <= 1e-6 * (1.0 + leader.arrow_size)
        }) {
            w.pair(3, name);
        }
    }
    w.pair(71, 1);
    w.pair(72, 0);
    w.pair(73, if text_handle.is_some() { 0 } else { 3 });
    w.num(40, leader.text_height);
    w.num(41, 0.0);
    w.pair(76, leader.points.len());
    for point in &leader.points {
        w.num(10, point.x);
        w.num(20, point.y);
        w.num(30, 0.0);
    }
    w.num(210, 0.0);
    w.num(220, 0.0);
    w.num(230, 1.0);
    if let Some(text_handle) = text_handle {
        w.pair(340, &text_handle);
        write_mtext_geometry(
            w,
            layer_name,
            style,
            &text_handle,
            leader.text_anchor(),
            leader.text_height,
            &leader.text,
        );
    }
}

fn write_image_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    image: &cad_core::Image,
    alloc_handle: &mut dyn FnMut() -> String,
    image_defs: &mut Vec<PendingImageDef>,
) {
    let (pixel_width, pixel_height) = probe_image_size(&image.path);
    let (sin_r, cos_r) = image.rotation.sin_cos();
    let ux = cos_r * image.width / f64::from(pixel_width);
    let uy = sin_r * image.width / f64::from(pixel_width);
    let vx = -sin_r * image.height / f64::from(pixel_height);
    let vy = cos_r * image.height / f64::from(pixel_height);
    let def_handle = alloc_handle();
    image_defs.push(PendingImageDef {
        handle: def_handle.clone(),
        path: image.path.clone(),
        pixel_width,
        pixel_height,
    });
    write_entity_common(w, "IMAGE", handle, layer_name, style);
    w.pair(100, "AcDbRasterImage");
    w.pair(90, 0);
    w.num(10, image.insertion.x);
    w.num(20, image.insertion.y);
    w.num(30, 0.0);
    w.num(11, ux);
    w.num(21, uy);
    w.num(31, 0.0);
    w.num(12, vx);
    w.num(22, vy);
    w.num(32, 0.0);
    w.num(13, f64::from(pixel_width));
    w.num(23, f64::from(pixel_height));
    w.pair(340, &def_handle);
    w.pair(70, 3);
    w.pair(280, 0);
    w.pair(281, 50);
    w.pair(282, 50);
    let fade = ((1.0 - image.opacity.clamp(0.0, 1.0)) * 100.0)
        .round()
        .clamp(0.0, 100.0) as i16;
    w.pair(283, fade);
}

fn ensure_leader_arrow_style(
    dim_style_entries: &mut Vec<(String, DimensionStyle)>,
    arrow_size: f64,
) {
    if !(arrow_size.is_finite() && arrow_size > 0.0) {
        return;
    }
    if dim_style_entries
        .iter()
        .any(|(_, entry)| (entry.arrow_size - arrow_size).abs() <= 1e-6 * (1.0 + arrow_size))
    {
        return;
    }
    let mut index = dim_style_entries.len() + 1;
    let name = loop {
        let candidate = format!("RUSTCAD_LEADER_{index}");
        if !dim_style_entries
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(&candidate))
        {
            break candidate;
        }
        index += 1;
    };
    dim_style_entries.push((
        name,
        DimensionStyle {
            arrow_size,
            ..DimensionStyle::default()
        },
    ));
}

fn write_attdef(w: &mut DxfWriter<'_>, handle: &str, attr: &AttributeDefinition) {
    let style = EntityStyle::default();
    write_entity_common(w, "ATTDEF", handle, "0", &style);
    w.pair(100, "AcDbText");
    w.num(10, attr.position.x);
    w.num(20, attr.position.y);
    w.num(30, 0.0);
    w.num(40, attr.height);
    w.pair(1, escape_dxf_unicode(&attr.default_value));
    w.num(50, 0.0);
    w.pair(100, "AcDbAttributeDefinition");
    w.pair(3, escape_dxf_unicode(&attr.prompt));
    w.pair(2, &attr.tag);
    w.pair(70, if attr.visible { 0 } else { 1 });
    w.pair(73, 0);
    w.pair(74, 0);
}

#[allow(clippy::too_many_arguments)]
fn write_insert_geometry(
    w: &mut DxfWriter<'_>,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    block_ref: &BlockRef,
    definition: Option<&BlockDefinition>,
    alloc_handle: &mut dyn FnMut() -> String,
) {
    let block_name = definition
        .map(|def| def.name().to_string())
        .unwrap_or_default();
    if block_name.trim().is_empty() {
        return;
    }
    let origin = block_ref.transform.transform_point(pt(0.0, 0.0));
    let axis_x = block_ref.transform.transform_vector(vec2(1.0, 0.0));
    let axis_y = block_ref.transform.transform_vector(vec2(0.0, 1.0));
    let sx = axis_x.x.hypot(axis_x.y);
    let sy_abs = axis_y.x.hypot(axis_y.y);
    if !(sx > 1e-12 && sy_abs > 1e-12) {
        return;
    }
    let determinant = block_ref.transform.determinant();
    let sy = if determinant < 0.0 { -sy_abs } else { sy_abs };
    let rotation = axis_x.y.atan2(axis_x.x).to_degrees();
    let attributes = definition.map(|def| def.attributes()).unwrap_or(&[]);
    let has_attributes = !attributes.is_empty() || !block_ref.attributes.is_empty();
    write_entity_common(w, "INSERT", handle, layer_name, style);
    if has_attributes {
        w.pair(66, 1);
    }
    w.pair(100, "AcDbBlockReference");
    w.pair(2, escape_dxf_unicode(&block_name));
    w.num(10, origin.x);
    w.num(20, origin.y);
    w.num(30, 0.0);
    w.num(41, sx);
    w.num(42, sy);
    w.num(43, 1.0);
    w.num(50, rotation);
    if has_attributes {
        for attr in attributes {
            let value = block_ref
                .attribute_value(&attr.tag)
                .unwrap_or(attr.default_value.as_str());
            let position = block_ref.transform.transform_point(attr.position);
            let height = attr.height * sx;
            let sub_handle = alloc_handle();
            write_entity_common(w, "ATTRIB", &sub_handle, layer_name, style);
            w.pair(100, "AcDbText");
            w.num(10, position.x);
            w.num(20, position.y);
            w.num(30, 0.0);
            w.num(40, height);
            w.pair(1, escape_dxf_unicode(value));
            w.num(50, rotation);
            w.pair(100, "AcDbAttribute");
            w.pair(2, &attr.tag);
            w.pair(70, if attr.visible { 0 } else { 1 });
            w.pair(74, 0);
        }
        w.pair(0, "SEQEND");
        w.pair(5, alloc_handle());
        if let Some(owner) = &w.owner {
            w.pair(330, owner.clone());
        }
        w.pair(100, "AcDbEntity");
        w.pair(8, escape_dxf_unicode(layer_name));
    }
}

#[allow(clippy::too_many_arguments)]
fn write_geometry(
    w: &mut DxfWriter<'_>,
    geometry: &Geometry,
    layer_name: &str,
    style: &EntityStyle,
    handle: &str,
    alloc_handle: &mut dyn FnMut() -> String,
    blocks_by_uuid: &HashMap<Uuid, &BlockDefinition>,
    dim_styles: &[(String, DimensionStyle)],
    dim_block_names: &HashMap<usize, String>,
    image_defs: &mut Vec<PendingImageDef>,
) {
    match geometry {
        Geometry::Line(segment) => {
            write_line_geometry(w, layer_name, style, handle, segment.start, segment.end);
        }
        Geometry::Circle(circle) => {
            write_entity_common(w, "CIRCLE", handle, layer_name, style);
            w.pair(100, "AcDbCircle");
            w.num(10, circle.center().x);
            w.num(20, circle.center().y);
            w.num(30, 0.0);
            w.num(40, circle.radius());
        }
        Geometry::Arc(arc) => {
            write_entity_common(w, "ARC", handle, layer_name, style);
            w.pair(100, "AcDbCircle");
            w.num(10, arc.center().x);
            w.num(20, arc.center().y);
            w.num(30, 0.0);
            w.num(40, arc.radius());
            w.pair(100, "AcDbArc");
            let start = arc.start_angle().to_degrees();
            let sweep = arc.sweep_angle().to_degrees();
            let (start_deg, end_deg) = if arc.is_ccw() {
                (start.rem_euclid(360.0), (start + sweep).rem_euclid(360.0))
            } else {
                ((start + sweep).rem_euclid(360.0), start.rem_euclid(360.0))
            };
            w.num(50, start_deg);
            w.num(51, end_deg);
        }
        Geometry::Polyline(polyline) => {
            write_lwpolyline_geometry(
                w,
                layer_name,
                style,
                handle,
                &polyline.points,
                polyline.closed,
            );
        }
        Geometry::Text(text) => {
            write_text_or_mtext_geometry(
                w,
                layer_name,
                style,
                handle,
                text.position,
                text.height,
                &text.content,
            );
        }
        Geometry::Block(block_ref) => {
            let definition = blocks_by_uuid.get(&block_ref.block).copied();
            write_insert_geometry(
                w,
                layer_name,
                style,
                handle,
                block_ref,
                definition,
                alloc_handle,
            );
        }
        Geometry::Point(point) => {
            write_entity_common(w, "POINT", handle, layer_name, style);
            w.pair(100, "AcDbPoint");
            w.num(10, point.x);
            w.num(20, point.y);
            w.num(30, 0.0);
        }
        Geometry::Ellipse(ellipse) => {
            write_ellipse_geometry(w, layer_name, style, handle, ellipse);
        }
        Geometry::Spline(spline) => {
            write_spline_geometry(w, layer_name, style, handle, spline);
        }
        Geometry::Table(table) => {
            for segment in table.segments() {
                let sub_handle = alloc_handle();
                write_line_geometry(
                    w,
                    layer_name,
                    style,
                    &sub_handle,
                    segment.start,
                    segment.end,
                );
            }
            for row in 0..table.rows {
                for col in 0..table.cols {
                    let content = table.cell(row, col);
                    if content.is_empty() {
                        continue;
                    }
                    let center = table.cell_center(row, col);
                    let sub_handle = alloc_handle();
                    write_text_or_mtext_geometry(
                        w,
                        layer_name,
                        style,
                        &sub_handle,
                        center,
                        table.text_height,
                        content,
                    );
                }
            }
        }
        Geometry::Hatch(hatch) => {
            write_hatch_geometry(w, layer_name, style, handle, hatch);
        }
        Geometry::Image(image) => {
            if image.is_pdf_underlay() {
                // PDF 底图页码无法通过标准 IMAGE/IMAGEDEF 保留，仍按外框导出
                for segment in image.outline_segments() {
                    let sub_handle = alloc_handle();
                    write_line_geometry(
                        w,
                        layer_name,
                        style,
                        &sub_handle,
                        segment.start,
                        segment.end,
                    );
                }
            } else {
                write_image_geometry(
                    w,
                    layer_name,
                    style,
                    handle,
                    image,
                    alloc_handle,
                    image_defs,
                );
            }
        }
        Geometry::Leader(leader) => {
            write_leader_geometry(
                w,
                layer_name,
                style,
                handle,
                leader,
                alloc_handle,
                dim_styles,
            );
        }
        Geometry::Dimension(dimension) => {
            if matches!(dimension.kind, DimensionKind::ArcLength { .. }) {
                let graphics = dimension.graphics();
                for (a, b) in &graphics.segments {
                    let sub_handle = alloc_handle();
                    write_line_geometry(w, layer_name, style, &sub_handle, *a, *b);
                }
                if let Some(arc) = &graphics.arc {
                    let sub_handle = alloc_handle();
                    write_entity_common(w, "ARC", &sub_handle, layer_name, style);
                    w.pair(100, "AcDbCircle");
                    w.num(10, arc.center().x);
                    w.num(20, arc.center().y);
                    w.num(30, 0.0);
                    w.num(40, arc.radius());
                    w.pair(100, "AcDbArc");
                    let start = arc.start_angle().to_degrees().rem_euclid(360.0);
                    let end = (arc.start_angle().to_degrees() + arc.sweep_angle().to_degrees())
                        .rem_euclid(360.0);
                    w.num(50, start);
                    w.num(51, end);
                }
                let sub_handle = alloc_handle();
                write_text_geometry(
                    w,
                    layer_name,
                    style,
                    &sub_handle,
                    graphics.text_anchor,
                    graphics.text_height,
                    &graphics.text,
                );
            } else {
                let style_name = dim_styles
                    .iter()
                    .find(|(_, entry)| *entry == dimension.style)
                    .map(|(name, _)| name.as_str())
                    .unwrap_or("Standard");
                let block_name = dim_block_names
                    .get(&(geometry as *const Geometry as usize))
                    .map(String::as_str);
                write_dimension_geometry(
                    w, layer_name, style, handle, dimension, style_name, block_name,
                );
            }
        }
    }
}

/// 外部参照导出路径策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XrefPathMode {
    /// 保留 XrefRecord 中记录的原始路径字符串。
    #[default]
    Preserve,
    /// 计算相对于导出 DXF 所在目录的相对路径（需要 `output_dir`）。
    Relative,
    /// 写出绝对路径（相对路径按 `output_dir` 补齐）。
    Absolute,
}

/// DXF 导出选项。
#[derive(Debug, Clone, Default)]
pub struct DxfExportOptions {
    pub xref_path_mode: XrefPathMode,
    /// 导出目标目录（相对路径策略/补全绝对路径时使用；为空表示当前目录）。
    pub output_dir: Option<PathBuf>,
}

fn path_to_forward_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn relative_path_between(from_dir: &Path, target: &Path) -> Option<String> {
    let from = std::path::absolute(from_dir).ok()?;
    let target = std::path::absolute(target).ok()?;
    let from_components: Vec<_> = from.components().collect();
    let target_components: Vec<_> = target.components().collect();
    let mut common = 0usize;
    while common < from_components.len()
        && common < target_components.len()
        && from_components[common] == target_components[common]
    {
        common += 1;
    }
    if common == 0 {
        return None;
    }
    let mut relative = PathBuf::new();
    for _ in common..from_components.len() {
        relative.push("..");
    }
    for component in &target_components[common..] {
        relative.push(component.as_os_str());
    }
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(path_to_forward_string(&relative))
}

fn resolve_xref_export_path(record_path: &str, options: &DxfExportOptions) -> String {
    match options.xref_path_mode {
        XrefPathMode::Preserve => record_path.to_string(),
        XrefPathMode::Absolute => {
            let path = Path::new(record_path);
            if path.is_absolute() {
                path_to_forward_string(path)
            } else if let Some(dir) = &options.output_dir {
                path_to_forward_string(&dir.join(path))
            } else {
                record_path.to_string()
            }
        }
        XrefPathMode::Relative => {
            let Some(dir) = &options.output_dir else {
                return record_path.to_string();
            };
            let path = Path::new(record_path);
            let target = if path.is_absolute() {
                path.to_path_buf()
            } else {
                match std::path::absolute(path) {
                    Ok(value) => value,
                    Err(_) => return record_path.to_string(),
                }
            };
            relative_path_between(dir, &target).unwrap_or_else(|| record_path.to_string())
        }
    }
}

struct DimBlockExport {
    name: String,
    dimension: Dimension,
}

/// 把文档导出为 R2000（AC1015）ASCII DXF 字符串（完整表结构 / 块 / 属性 / 线宽 / 透明度）。
pub fn export_dxf_string(doc: &Document) -> DxfExport {
    export_dxf_string_with_options(doc, &DxfExportOptions::default())
}

/// 按指定选项把文档导出为 R2000（AC1015）ASCII DXF 字符串。
pub fn export_dxf_string_with_options(doc: &Document, options: &DxfExportOptions) -> DxfExport {
    let mut text = String::new();
    let mut handles = DxfHandleMap::default();
    let next_handle_counter = std::rc::Rc::new(std::cell::Cell::new(0x100u64));
    let mut alloc_handle = {
        let counter = next_handle_counter.clone();
        move || {
            let value = counter.get();
            counter.set(value + 1);
            format!("{value:X}")
        }
    };
    let blocks_by_uuid: HashMap<Uuid, &BlockDefinition> =
        doc.blocks().map(|def| (def.persistent_id(), def)).collect();
    let mut sorted_blocks: Vec<&BlockDefinition> = doc.blocks().collect();
    sorted_blocks.sort_by(|a, b| a.name().cmp(b.name()));
    let xref_by_block: HashMap<Uuid, XrefRecord> = doc
        .xrefs()
        .iter()
        .map(|record| (record.block, record.clone()))
        .collect();

    // 标注样式表：文档样式 + 实体使用的匿名合成样式
    let mut dim_style_entries: Vec<(String, DimensionStyle)> = Vec::new();
    for named in doc.dimension_styles() {
        let name = named.name.trim();
        if name.is_empty()
            || dim_style_entries
                .iter()
                .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
        {
            continue;
        }
        dim_style_entries.push((name.to_string(), named.style));
    }
    if dim_style_entries.is_empty() {
        dim_style_entries.push(("Standard".to_string(), DimensionStyle::default()));
    }
    for (_, entity) in doc.entities() {
        if let Geometry::Dimension(dimension) = entity.geometry() {
            if matches!(dimension.kind, DimensionKind::ArcLength { .. }) {
                continue;
            }
            if !dim_style_entries
                .iter()
                .any(|(_, style)| *style == dimension.style)
            {
                let mut index = dim_style_entries.len() + 1;
                let name = loop {
                    let candidate = format!("RUSTCAD_DIM_{index}");
                    if !dim_style_entries
                        .iter()
                        .any(|(existing, _)| existing.eq_ignore_ascii_case(&candidate))
                    {
                        break candidate;
                    }
                    index += 1;
                };
                dim_style_entries.push((name, dimension.style));
            }
        }
    }

    for (_, entity) in doc.entities() {
        if let Geometry::Leader(leader) = entity.geometry() {
            ensure_leader_arrow_style(&mut dim_style_entries, leader.arrow_size);
        }
    }
    for definition in &sorted_blocks {
        for component in definition.components() {
            if let Geometry::Leader(leader) = &component.geometry {
                ensure_leader_arrow_style(&mut dim_style_entries, leader.arrow_size);
            }
        }
    }

    // 原生 DIMENSION 的匿名显示块（*D1、*D2…）
    let mut dim_blocks: Vec<DimBlockExport> = Vec::new();
    let mut dim_block_names: HashMap<usize, String> = HashMap::new();
    {
        let mut next_dim_index = 1usize;
        let mut register_dimension = |geometry: &Geometry| {
            let Geometry::Dimension(dimension) = geometry else {
                return;
            };
            if matches!(dimension.kind, DimensionKind::ArcLength { .. }) {
                return;
            }
            let key = geometry as *const Geometry as usize;
            if dim_block_names.contains_key(&key) {
                return;
            }
            let name = format!("*D{next_dim_index}");
            next_dim_index += 1;
            dim_block_names.insert(key, name.clone());
            dim_blocks.push(DimBlockExport {
                name,
                dimension: dimension.clone(),
            });
        };
        for (_, entity) in doc.entities() {
            register_dimension(entity.geometry());
        }
        for definition in &sorted_blocks {
            for component in definition.components() {
                register_dimension(&component.geometry);
            }
        }
    }

    // 文字样式表
    let mut text_styles: Vec<TextStyle> = doc.text_styles().to_vec();
    if !text_styles
        .iter()
        .any(|style| style.name.eq_ignore_ascii_case("Standard"))
    {
        text_styles.insert(0, TextStyle::standard());
    }
    if text_styles.is_empty() {
        text_styles.push(TextStyle::standard());
    }

    let units = doc.units();
    let (insunits, measurement) = match units.unit {
        LengthUnit::Millimeter => (4, 1),
        LengthUnit::Centimeter => (5, 1),
        LengthUnit::Meter => (6, 1),
        LengthUnit::Inch => (1, 0),
        LengthUnit::Unitless => (0, 0),
    };

    let mut pending_image_defs: Vec<PendingImageDef> = Vec::new();

    {
        let mut w = DxfWriter::new(&mut text);

        // HEADER
        w.pair(0, "SECTION");
        w.pair(2, "HEADER");
        w.pair(9, "$ACADVER");
        w.pair(1, "AC1015");
        w.pair(9, "$DWGCODEPAGE");
        w.pair(3, "ANSI_1252");
        w.pair(9, "$INSBASE");
        w.num(10, 0.0);
        w.num(20, 0.0);
        w.num(30, 0.0);
        w.pair(9, "$INSUNITS");
        w.pair(70, insunits);
        w.pair(9, "$MEASUREMENT");
        w.pair(70, measurement);
        w.pair(9, "$LTSCALE");
        w.num(40, 1.0);
        let current_text_style = doc
            .current_text_style()
            .map(|style| style.name.clone())
            .unwrap_or_else(|| "Standard".to_string());
        w.pair(9, "$TEXTSTYLE");
        w.pair(7, escape_dxf_unicode(&current_text_style));
        let current_dim_style = doc
            .current_dimension_style()
            .map(|style| style.name.clone())
            .unwrap_or_else(|| "Standard".to_string());
        w.pair(9, "$DIMSTYLE");
        w.pair(2, escape_dxf_unicode(&current_dim_style));
        w.pair(9, "$HANDLING");
        w.pair(70, 1);
        w.pair(9, "$HANDSEED");
        w.pair(5, "FFFF");
        w.pair(0, "ENDSEC");

        // CLASSES
        w.pair(0, "SECTION");
        w.pair(2, "CLASSES");
        w.pair(0, "ENDSEC");

        // TABLES
        let mut model_space_record_handle = String::new();
        let mut paper_space_record_handle = String::new();
        let mut block_record_handles: HashMap<String, String> = HashMap::new();
        w.pair(0, "SECTION");
        w.pair(2, "TABLES");

        // VPORT
        let vport_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "VPORT");
        w.pair(5, &vport_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, 1);
        w.pair(0, "VPORT");
        w.pair(5, alloc_handle());
        w.pair(330, &vport_table_handle);
        w.pair(100, "AcDbSymbolTableRecord");
        w.pair(100, "AcDbViewportTableRecord");
        w.pair(2, "*ACTIVE");
        w.pair(70, 0);
        w.num(10, 0.0);
        w.num(20, 0.0);
        w.num(11, 1.0);
        w.num(21, 1.0);
        w.num(12, 0.0);
        w.num(22, 0.0);
        w.num(13, 0.0);
        w.num(23, 0.0);
        w.num(14, 10.0);
        w.num(24, 10.0);
        w.num(15, 10.0);
        w.num(25, 10.0);
        w.num(16, 0.0);
        w.num(26, 0.0);
        w.num(36, 1.0);
        w.num(17, 0.0);
        w.num(27, 0.0);
        w.num(37, 0.0);
        w.num(40, 100.0);
        w.num(41, 1.0);
        w.num(42, 50.0);
        w.num(43, 0.0);
        w.num(44, 0.0);
        w.num(50, 0.0);
        w.num(51, 0.0);
        w.pair(71, 0);
        w.pair(72, 1000);
        w.pair(73, 1);
        w.pair(74, 3);
        w.pair(75, 0);
        w.pair(76, 0);
        w.pair(77, 0);
        w.pair(78, 0);
        w.pair(0, "ENDTAB");

        // LTYPE
        let ltypes: [(Option<LineType>, &str, &str, &[f64]); 6] = [
            (None, "BYBLOCK", "", &[]),
            (None, "BYLAYER", "", &[]),
            (Some(LineType::Continuous), "CONTINUOUS", "Solid line", &[]),
            (
                Some(LineType::Dashed),
                "DASHED",
                "Dashed __ __ __",
                &[0.5, -0.25],
            ),
            (
                Some(LineType::DashDot),
                "DASHDOT",
                "Dash dot __ . __ .",
                &[0.5, -0.25, 0.0, -0.25],
            ),
            (Some(LineType::Dotted), "DOT", "Dot . . .", &[0.0, -0.25]),
        ];
        let ltype_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "LTYPE");
        w.pair(5, &ltype_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, ltypes.len());
        for (_, name, description, pattern) in ltypes {
            w.pair(0, "LTYPE");
            w.pair(5, alloc_handle());
            w.pair(330, &ltype_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbLinetypeTableRecord");
            w.pair(2, name);
            w.pair(70, 0);
            w.pair(3, description);
            w.pair(72, 65);
            w.pair(73, pattern.len());
            w.num(40, pattern.iter().map(|v| v.abs()).sum::<f64>());
            for dash in pattern {
                w.num(49, *dash);
            }
        }
        w.pair(0, "ENDTAB");

        // LAYER
        let layer_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "LAYER");
        w.pair(5, &layer_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, doc.layer_count());
        for (layer_id, layer) in doc.layers() {
            let handle = alloc_handle();
            handles.layer_to_handle.insert(layer_id, handle.clone());
            handles.handle_to_layer.insert(handle.clone(), layer_id);
            w.pair(0, "LAYER");
            w.pair(5, handle);
            w.pair(330, &layer_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbLayerTableRecord");
            w.pair(2, escape_dxf_unicode(layer.name()));
            let flags = if layer.is_locked() { 4 } else { 0 };
            w.pair(70, flags);
            let mut aci = rgb_to_aci(layer.color());
            if !layer.is_visible() {
                aci = -aci;
            }
            w.pair(62, aci);
            w.pair(420, true_color_value(layer.color()));
            w.pair(6, linetype_to_dxf_name(layer.linetype()));
            let raw_weight = (layer.lineweight() * 100.0).round() as i32;
            w.pair(370, raw_weight.max(0));
            w.pair(290, 1);
            if layer.transparency() > 1e-6 {
                w.pair(440, dxf_transparency_value(layer.transparency()));
            }
        }
        w.pair(0, "ENDTAB");

        // STYLE
        let style_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "STYLE");
        w.pair(5, &style_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, text_styles.len());
        for style in &text_styles {
            w.pair(0, "STYLE");
            w.pair(5, alloc_handle());
            w.pair(330, &style_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbTextStyleTableRecord");
            w.pair(2, escape_dxf_unicode(&style.name));
            w.pair(70, 0);
            w.num(40, style.height);
            w.num(41, style.width_factor);
            w.num(50, style.oblique_angle);
            w.pair(71, 0);
            w.num(42, style.height);
            w.pair(3, font_file_from_family(&style.font_family));
            w.pair(4, "");
        }
        w.pair(0, "ENDTAB");

        // VIEW / UCS（空表）
        for table in ["VIEW", "UCS"] {
            w.pair(0, "TABLE");
            w.pair(2, table);
            w.pair(5, alloc_handle());
            w.pair(100, "AcDbSymbolTable");
            w.pair(70, 0);
            w.pair(0, "ENDTAB");
        }

        // APPID
        let appid_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "APPID");
        w.pair(5, &appid_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, 1);
        w.pair(0, "APPID");
        w.pair(5, alloc_handle());
        w.pair(330, &appid_table_handle);
        w.pair(100, "AcDbSymbolTableRecord");
        w.pair(100, "AcDbRegAppTableRecord");
        w.pair(2, "ACAD");
        w.pair(70, 0);
        w.pair(0, "ENDTAB");

        // DIMSTYLE
        let dimstyle_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "DIMSTYLE");
        w.pair(5, &dimstyle_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, dim_style_entries.len());
        for (name, style) in &dim_style_entries {
            w.pair(0, "DIMSTYLE");
            w.pair(105, alloc_handle());
            w.pair(330, &dimstyle_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbDimStyleTableRecord");
            w.pair(2, escape_dxf_unicode(name));
            w.pair(70, 0);
            w.num(40, 1.0);
            w.num(41, style.arrow_size);
            w.num(42, style.extension_offset);
            w.num(43, 0.0);
            w.num(44, style.extension_overshoot);
            w.num(45, 0.0);
            w.num(46, 0.0);
            w.num(47, 0.0);
            w.num(48, 0.0);
            w.num(140, style.text_height);
            w.num(141, 0.0);
            w.num(142, 0.0);
            w.num(143, 1.0);
            w.num(144, 1.0);
            w.num(145, 0.0);
            w.num(146, 1.0);
            w.num(147, 0.0);
            w.num(148, 0.0);
            w.pair(71, 0);
            w.pair(72, 0);
            w.pair(73, 0);
            w.pair(74, 0);
            w.pair(77, 1);
            w.pair(78, 0);
            w.pair(170, 0);
            w.pair(271, style.decimal_places);
            w.pair(272, style.decimal_places);
            w.pair(277, 2);
            w.pair(278, 46);
            w.pair(280, 0);
        }
        w.pair(0, "ENDTAB");

        // BLOCK_RECORD
        let block_record_table_handle = alloc_handle();
        w.pair(0, "TABLE");
        w.pair(2, "BLOCK_RECORD");
        w.pair(5, &block_record_table_handle);
        w.pair(100, "AcDbSymbolTable");
        w.pair(70, sorted_blocks.len() + dim_blocks.len() + 2);
        for name in ["*Model_Space", "*Paper_Space"] {
            let record_handle = alloc_handle();
            if name == "*Model_Space" {
                model_space_record_handle = record_handle.clone();
            } else {
                paper_space_record_handle = record_handle.clone();
            }
            w.pair(0, "BLOCK_RECORD");
            w.pair(5, &record_handle);
            w.pair(330, &block_record_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbBlockTableRecord");
            w.pair(2, name);
        }
        for definition in &sorted_blocks {
            let record_handle = alloc_handle();
            block_record_handles.insert(
                definition.name().trim().to_ascii_lowercase(),
                record_handle.clone(),
            );
            w.pair(0, "BLOCK_RECORD");
            w.pair(5, &record_handle);
            w.pair(330, &block_record_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbBlockTableRecord");
            w.pair(2, escape_dxf_unicode(definition.name()));
        }
        for dim_block in &dim_blocks {
            let record_handle = alloc_handle();
            block_record_handles.insert(dim_block.name.to_ascii_lowercase(), record_handle.clone());
            w.pair(0, "BLOCK_RECORD");
            w.pair(5, &record_handle);
            w.pair(330, &block_record_table_handle);
            w.pair(100, "AcDbSymbolTableRecord");
            w.pair(100, "AcDbBlockTableRecord");
            w.pair(2, &dim_block.name);
        }
        w.pair(0, "ENDTAB");
        w.pair(0, "ENDSEC");

        // BLOCKS（*Model_Space / *Paper_Space 占位 + 用户块 + XREF 块 + 匿名标注块）
        w.owner = None;
        w.pair(0, "SECTION");
        w.pair(2, "BLOCKS");
        for (layout_name, record_handle) in [
            ("*Model_Space", &model_space_record_handle),
            ("*Paper_Space", &paper_space_record_handle),
        ] {
            w.pair(0, "BLOCK");
            w.pair(5, alloc_handle());
            w.pair(330, record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockBegin");
            w.pair(2, layout_name);
            w.pair(70, 0);
            w.num(10, 0.0);
            w.num(20, 0.0);
            w.num(30, 0.0);
            w.pair(3, layout_name);
            w.pair(1, "");
            w.pair(0, "ENDBLK");
            w.pair(5, alloc_handle());
            w.pair(330, record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockEnd");
        }
        for definition in &sorted_blocks {
            let record_handle = block_record_handles
                .get(&definition.name().trim().to_ascii_lowercase())
                .cloned()
                .unwrap_or_default();
            let escaped_name = escape_dxf_unicode(definition.name());
            w.pair(0, "BLOCK");
            w.pair(5, alloc_handle());
            w.pair(330, &record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockBegin");
            w.pair(2, &escaped_name);
            if let Some(xref) = xref_by_block.get(&definition.persistent_id()) {
                // 外部参照块：原生 XREF 定义（flags=4 + 组码 1 路径），不内嵌组件
                let xref_path = resolve_xref_export_path(&xref.path, options);
                w.pair(70, 4);
                w.num(10, 0.0);
                w.num(20, 0.0);
                w.num(30, 0.0);
                w.pair(3, &escaped_name);
                w.pair(1, xref_path);
                w.pair(0, "ENDBLK");
                w.pair(5, alloc_handle());
                w.pair(330, &record_handle);
                w.pair(100, "AcDbEntity");
                w.pair(8, "0");
                w.pair(100, "AcDbBlockEnd");
                continue;
            }
            w.pair(70, 0);
            // 块组件已相对基点存储，导出时基点写 0，避免外部 CAD 再次平移
            w.num(10, 0.0);
            w.num(20, 0.0);
            w.num(30, 0.0);
            w.pair(3, &escaped_name);
            w.pair(1, "");
            w.owner = Some(record_handle.clone());
            for component in definition.components() {
                let handle = alloc_handle();
                write_geometry(
                    &mut w,
                    &component.geometry,
                    &component.layer_name,
                    &component.style,
                    &handle,
                    &mut alloc_handle,
                    &blocks_by_uuid,
                    &dim_style_entries,
                    &dim_block_names,
                    &mut pending_image_defs,
                );
            }
            for attr in definition.attributes() {
                let handle = alloc_handle();
                write_attdef(&mut w, &handle, attr);
            }
            w.owner = None;
            w.pair(0, "ENDBLK");
            w.pair(5, alloc_handle());
            w.pair(330, &record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockEnd");
        }
        // 匿名标注显示块（*D1、*D2…）
        let dim_block_style = EntityStyle::default();
        for dim_block in &dim_blocks {
            let record_handle = block_record_handles
                .get(&dim_block.name.to_ascii_lowercase())
                .cloned()
                .unwrap_or_default();
            let name = &dim_block.name;
            w.pair(0, "BLOCK");
            w.pair(5, alloc_handle());
            w.pair(330, &record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockBegin");
            w.pair(2, name);
            w.pair(70, 1);
            w.num(10, 0.0);
            w.num(20, 0.0);
            w.num(30, 0.0);
            w.pair(3, name);
            w.pair(1, "");
            w.owner = Some(record_handle.clone());
            let graphics = dim_block.dimension.graphics();
            for (a, b) in &graphics.segments {
                let handle = alloc_handle();
                write_line_geometry(&mut w, "0", &dim_block_style, &handle, *a, *b);
            }
            if let Some(arc) = &graphics.arc {
                let handle = alloc_handle();
                write_entity_common(&mut w, "ARC", &handle, "0", &dim_block_style);
                w.pair(100, "AcDbCircle");
                w.num(10, arc.center().x);
                w.num(20, arc.center().y);
                w.num(30, 0.0);
                w.num(40, arc.radius());
                w.pair(100, "AcDbArc");
                let start = arc.start_angle().to_degrees().rem_euclid(360.0);
                let sweep = arc.sweep_angle().to_degrees();
                let (start_deg, end_deg) = if arc.is_ccw() {
                    (start, (start + sweep).rem_euclid(360.0))
                } else {
                    ((start + sweep).rem_euclid(360.0), start)
                };
                w.num(50, start_deg);
                w.num(51, end_deg);
            }
            let handle = alloc_handle();
            write_text_or_mtext_geometry(
                &mut w,
                "0",
                &dim_block_style,
                &handle,
                graphics.text_anchor,
                graphics.text_height,
                &graphics.text,
            );
            w.owner = None;
            w.pair(0, "ENDBLK");
            w.pair(5, alloc_handle());
            w.pair(330, &record_handle);
            w.pair(100, "AcDbEntity");
            w.pair(8, "0");
            w.pair(100, "AcDbBlockEnd");
        }
        w.owner = None;
        w.pair(0, "ENDSEC");

        // ENTITIES
        w.pair(0, "SECTION");
        w.pair(2, "ENTITIES");
        w.owner = Some(model_space_record_handle.clone());
        for (entity_id, entity) in doc.entities() {
            let layer_name = doc
                .layer(entity.layer())
                .map(|layer| layer.name().to_string())
                .unwrap_or_else(|| "0".to_string());
            let handle = alloc_handle();
            handles.entity_to_handle.insert(entity_id, handle.clone());
            handles.handle_to_entity.insert(handle.clone(), entity_id);
            let style = entity.style();
            write_geometry(
                &mut w,
                entity.geometry(),
                &layer_name,
                &style,
                &handle,
                &mut alloc_handle,
                &blocks_by_uuid,
                &dim_style_entries,
                &dim_block_names,
                &mut pending_image_defs,
            );
        }
        w.owner = None;
        w.pair(0, "ENDSEC");

        // OBJECTS：根字典 + ACAD_GROUP 字典 + 可选 ACAD_IMAGE_DICT 与 IMAGEDEF
        let root_handle = alloc_handle();
        let group_handle = alloc_handle();
        let image_dict_handle = if pending_image_defs.is_empty() {
            None
        } else {
            Some(alloc_handle())
        };
        w.pair(0, "SECTION");
        w.pair(2, "OBJECTS");
        w.pair(0, "DICTIONARY");
        w.pair(5, &root_handle);
        w.pair(100, "AcDbDictionary");
        w.pair(281, 1);
        w.pair(3, "ACAD_GROUP");
        w.pair(350, &group_handle);
        if let Some(image_dict_handle) = &image_dict_handle {
            w.pair(3, "ACAD_IMAGE_DICT");
            w.pair(350, image_dict_handle);
        }
        w.pair(0, "DICTIONARY");
        w.pair(5, &group_handle);
        w.pair(330, &root_handle);
        w.pair(100, "AcDbDictionary");
        w.pair(281, 1);
        if let Some(image_dict_handle) = &image_dict_handle {
            w.pair(0, "DICTIONARY");
            w.pair(5, image_dict_handle);
            w.pair(330, &root_handle);
            w.pair(100, "AcDbDictionary");
            w.pair(281, 1);
            for (index, definition) in pending_image_defs.iter().enumerate() {
                w.pair(3, format!("IMG_{}", index + 1));
                w.pair(350, &definition.handle);
            }
            for definition in &pending_image_defs {
                w.pair(0, "IMAGEDEF");
                w.pair(5, &definition.handle);
                w.pair(330, image_dict_handle);
                w.pair(100, "AcDbRasterImageDef");
                w.pair(90, 0);
                w.pair(1, &definition.path);
                w.num(10, f64::from(definition.pixel_width));
                w.num(20, f64::from(definition.pixel_height));
                w.num(11, 1.0);
                w.num(12, 1.0);
                w.pair(280, 1);
                w.pair(281, 0);
            }
        }
        w.pair(0, "ENDSEC");
        w.pair(0, "EOF");
    }
    let handseed = format!("{:X}", next_handle_counter.get());
    let placeholder = "  9\r\n$HANDSEED\r\n  5\r\nFFFF\r\n";
    if text.contains(placeholder) {
        text = text.replace(
            placeholder,
            &format!("  9\r\n$HANDSEED\r\n  5\r\n{handseed}\r\n"),
        );
    }

    DxfExport { text, handles }
}

/// 把文档导出为 DXF 文件（R2000 ASCII 子集），返回句柄映射。
///
/// 默认按导出文件所在目录计算外部参照的相对路径，便于整包移动。
pub fn export_dxf_file(doc: &Document, path: impl AsRef<Path>) -> Result<DxfHandleMap, IoError> {
    let path = path.as_ref();
    let output_dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let options = DxfExportOptions {
        xref_path_mode: XrefPathMode::Relative,
        output_dir: Some(output_dir),
    };
    export_dxf_file_with_options(doc, path, &options)
}

/// 按指定选项把文档导出为 DXF 文件。
pub fn export_dxf_file_with_options(
    doc: &Document,
    path: impl AsRef<Path>,
    options: &DxfExportOptions,
) -> Result<DxfHandleMap, IoError> {
    let export = export_dxf_string_with_options(doc, options);
    std::fs::write(path, export.text.as_bytes())?;
    Ok(export.handles)
}

#[cfg(test)]
mod size_limit_tests {
    use super::*;

    #[test]
    fn dxf_size_limit_is_reported() {
        assert!(ensure_dxf_size(DXF_IMPORT_MAX_BYTES).is_ok());
        let err = ensure_dxf_size(DXF_IMPORT_MAX_BYTES + 1).unwrap_err();
        assert!(matches!(err, IoError::LimitExceeded { ref entry, .. } if entry == "DXF"));
    }
}
