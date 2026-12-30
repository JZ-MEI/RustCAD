//! DXF 交换：导入使用 `dxf` crate（ASCII DXF），导出为自写的 R12（AC1009）ASCII 子集。
//!
//! 支持范围：
//! - 几何：LINE / CIRCLE / ARC / LWPOLYLINE / POLYLINE（bulge 圆弧段忽略并告警）
//! - 图层：名称、ACI 颜色、线型（CONTINUOUS / DASHED / DASHDOT / DOT）、线宽（R2000+ 组码 370）、开关
//! - 实体样式覆盖：颜色（组码 62）、线型（组码 6）、线宽（组码 370，仅导入）
//! - 导出为 R12 子集：线宽（R2000 特性）不写出；不支持的文字/块/标注等在导入时跳过并计入告警
//! - DXF 句柄（组码 5）与内部 `EntityId` / `LayerId` 的双向映射见 [`DxfHandleMap`]

use crate::error::IoError;

/// 单次导入 DXF 文件的最大字节数，防止超大文件占用过多内存。
pub const DXF_IMPORT_MAX_BYTES: usize = 256 * 1024 * 1024;

fn ensure_dxf_size(len: usize) -> Result<(), IoError> {
    if len > DXF_IMPORT_MAX_BYTES {
        return Err(IoError::LimitExceeded {
            entry: "DXF".to_string(),
            limit: DXF_IMPORT_MAX_BYTES as u64,
        });
    }
    Ok(())
}
use cad_core::{
    Arc, AttributeDefinition, BlockAttributeValue, BlockComponent, BlockRef, Circle, Color,
    DEFAULT_LINE_WEIGHT, Document, DocumentError, EntityId, EntityStyle, Geometry, LayerId,
    LineType, Point2, Polyline, Segment, Text, Transform2, is_valid_lineweight, pt,
};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::OnceLock;
use uuid::Uuid;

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

// ---------- 导入 ----------

struct LayerSpec {
    name: String,
    color: Color,
    linetype: LineType,
    lineweight: f32,
    visible: bool,
}

fn extract_dxf_layers(drawing: &dxf::Drawing) -> (Vec<LayerSpec>, Vec<String>) {
    let mut layers = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for layer in drawing.layers() {
        let name = layer.name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) {
            warnings.push(format!("重复的图层定义已忽略：{name}"));
            continue;
        }
        let color = layer
            .color
            .index()
            .and_then(|idx| aci_to_rgb(i16::from(idx)))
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
        layers.push(LayerSpec {
            name,
            color,
            linetype,
            lineweight,
            visible: layer.is_layer_on,
        });
    }
    (layers, warnings)
}

fn entity_style_from_common(
    common: &dxf::entities::EntityCommon,
    warnings: &mut Vec<String>,
) -> EntityStyle {
    let color = if common.color.is_index() {
        common
            .color
            .index()
            .and_then(|idx| aci_to_rgb(i16::from(idx)))
    } else {
        None
    };
    let linetype = if common.line_type_name.trim().is_empty() {
        None
    } else {
        match parse_linetype_name(&common.line_type_name) {
            Some(lt) => Some(lt),
            None if common.line_type_name.trim().eq_ignore_ascii_case("BYLAYER")
                || common.line_type_name.trim().eq_ignore_ascii_case("BYBLOCK") =>
            {
                None
            }
            None => {
                warnings.push(format!(
                    "实体线型 '{}' 不在支持范围内，按随层处理",
                    common.line_type_name
                ));
                None
            }
        }
    };
    let raw_weight = common.lineweight_enum_value;
    let lineweight = if raw_weight > 0 {
        let mm = raw_weight as f32 / 100.0;
        if is_valid_lineweight(mm) {
            Some(mm)
        } else {
            None
        }
    } else {
        None
    };
    EntityStyle {
        color,
        linetype,
        lineweight,
        transparency: None,
    }
}

fn to_point2(p: &dxf::Point) -> Option<Point2> {
    (p.x.is_finite() && p.y.is_finite()).then(|| pt(p.x, p.y))
}

/// 归一化换行：把 `\r\n`、`\r\r\n`、孤立 `\r` 统一成 `\n`，并去掉开头的 UTF-8 BOM。
///
/// 部分导出工具会写出重复回车（`\r\r\n`），`dxf` crate 解析时会残留 `\r` 导致首行校验失败。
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
                    // 跳过 `\fArial|b0;`、`\H2.5x;` 等带参数控制码，直到分号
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

fn convert_mtext_geometry(mtext: &dxf::entities::MText) -> Option<Geometry> {
    let position = to_point2(&mtext.insertion_point)?;
    let height = mtext.initial_text_height;
    if !(height.is_finite() && height > 0.0) {
        return None;
    }
    let content = decode_mtext(&mtext.text);
    if content.is_empty() {
        return None;
    }
    let text = Text::new(position, height, content);
    text.validate().ok().map(|()| Geometry::Text(text))
}

/// 转换基本 2D 实体；INSERT 由调用方单独处理。
fn convert_basic_geometry(
    specific: &dxf::entities::EntityType,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
) -> Option<Geometry> {
    match specific {
        dxf::entities::EntityType::Line(line) => match (to_point2(&line.p1), to_point2(&line.p2)) {
            (Some(a), Some(b)) => Some(Geometry::Line(Segment::new(a, b))),
            _ => None,
        },
        dxf::entities::EntityType::Circle(circle) => to_point2(&circle.center)
            .and_then(|center| Circle::new(center, circle.radius).ok())
            .map(Geometry::Circle),
        dxf::entities::EntityType::Arc(arc) => to_point2(&arc.center)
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
            .map(Geometry::Arc),
        dxf::entities::EntityType::ModelPoint(point) => {
            to_point2(&point.location).map(Geometry::Point)
        }
        dxf::entities::EntityType::Text(text) => to_point2(&text.location).and_then(|position| {
            let value = text.value.trim_end().to_string();
            let height = text.text_height;
            let text_entity = Text::new(position, height, value);
            text_entity
                .validate()
                .ok()
                .map(|()| Geometry::Text(text_entity))
        }),
        dxf::entities::EntityType::MText(mtext) => convert_mtext_geometry(mtext),
        dxf::entities::EntityType::LwPolyline(poly) => {
            if poly.vertices.iter().any(|v| v.bulge.abs() > 1e-9) {
                warnings.push("LWPOLYLINE 的圆弧段（bulge）已按直线段处理".to_string());
            }
            let points: Vec<Point2> = poly
                .vertices
                .iter()
                .filter(|v| v.x.is_finite() && v.y.is_finite())
                .map(|v| pt(v.x, v.y))
                .collect();
            let closed = poly.flags & 1 != 0;
            (points.len() >= 2).then(|| Geometry::Polyline(Polyline::new(points, closed)))
        }
        dxf::entities::EntityType::Polyline(poly) => {
            if poly.flags & (16 | 64) != 0 {
                *unsupported.entry("网格/多面体 POLYLINE").or_insert(0) += 1;
                None
            } else {
                let points: Vec<Point2> = poly
                    .vertices()
                    .filter_map(|v| to_point2(&v.location))
                    .collect();
                let closed = poly.flags & 1 != 0;
                (points.len() >= 2).then(|| Geometry::Polyline(Polyline::new(points, closed)))
            }
        }
        dxf::entities::EntityType::Insert(_) => None,
        other => {
            let label = match other {
                dxf::entities::EntityType::RotatedDimension(_)
                | dxf::entities::EntityType::RadialDimension(_)
                | dxf::entities::EntityType::DiameterDimension(_)
                | dxf::entities::EntityType::AngularThreePointDimension(_)
                | dxf::entities::EntityType::OrdinateDimension(_) => {
                    "DIMENSION（已忽略，可重新标注）"
                }
                _ => "其他实体",
            };
            *unsupported.entry(label).or_insert(0) += 1;
            None
        }
    }
}

fn convert_insert_entities(
    insert: &dxf::entities::Insert,
    block_map: &HashMap<String, Uuid>,
    warnings: &mut Vec<String>,
    unsupported: &mut HashMap<&'static str, usize>,
) -> Vec<Geometry> {
    let mut out = Vec::new();
    let key = insert.name.trim().to_ascii_lowercase();
    let Some(block_uuid) = block_map.get(&key).copied() else {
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
    if (sx.abs() - sy.abs()).abs() > 1e-9 * sx.abs().max(sy.abs()).max(1.0) {
        *unsupported.entry("INSERT（非等比缩放）").or_insert(0) += 1;
        return out;
    }
    let rotation = insert.rotation.to_radians();
    let linear = Transform2::rotation(rotation).then(&Transform2::scaling(sx, sy));
    let cols = insert.column_count.max(1) as usize;
    let rows = insert.row_count.max(1) as usize;
    if cols > 100 || rows > 100 || cols.saturating_mul(rows) > 2000 {
        *unsupported.entry("INSERT（阵列过大，已截断）").or_insert(0) += 1;
    }
    let cols = cols.min(100);
    let rows = rows.min(100);
    // INSERT 上的 ATTRIB：保存为块参照属性值（tag + value），由属性定义决定可见性/位置
    let attributes: Vec<BlockAttributeValue> = insert
        .__attributes_and_handles
        .iter()
        .filter_map(|(attribute, _handle)| {
            let tag = attribute.attribute_tag.trim();
            if tag.is_empty() {
                return None;
            }
            Some(BlockAttributeValue {
                tag: tag.to_string(),
                value: attribute.value.trim_end().to_string(),
            })
        })
        .collect();
    for row in 0..rows {
        for col in 0..cols {
            let local = pt(
                col as f64 * insert.column_spacing,
                row as f64 * insert.row_spacing,
            );
            let world = pt(
                location.x + linear.transform_point(local).x,
                location.y + linear.transform_point(local).y,
            );
            out.push(Geometry::Block(BlockRef {
                block: block_uuid,
                transform: Transform2::translation(cad_core::Vector2::new(world.x, world.y))
                    .then(&linear),
                attributes: attributes.clone(),
            }));
        }
    }
    out
}
/// 把 DXF 块定义转换为 RustCAD 块定义，返回 `小写块名 → 块 UUID`。
fn build_block_definitions(
    tx: &mut cad_core::Transaction<'_>,
    drawing: &dxf::Drawing,
    layer_ids: &mut HashMap<String, LayerId>,
    warnings: &mut Vec<String>,
) -> Result<HashMap<String, Uuid>, DocumentError> {
    let mut map = HashMap::new();
    let mut unsupported: HashMap<&'static str, usize> = HashMap::new();
    for block in drawing.blocks() {
        let name = block.name.trim();
        if name.is_empty() || name.starts_with("*Model_Space") || name.starts_with("*Paper_Space") {
            continue;
        }
        if block.flags & 4 != 0 || !block.xref_path_name.trim().is_empty() {
            warnings.push(format!("跳过外部参照块「{name}」"));
            continue;
        }
        let base = to_point2(&block.base_point).unwrap_or_else(|| pt(0.0, 0.0));
        let shift = Transform2::translation(-base.coords);
        let mut components = Vec::new();
        let mut attributes: Vec<AttributeDefinition> = Vec::new();
        for entity in &block.entities {
            if let dxf::entities::EntityType::AttributeDefinition(att) = &entity.specific {
                let tag = att.text_tag.trim();
                if tag.is_empty() {
                    warnings.push(format!("块「{name}」中存在空标签属性定义，已跳过"));
                    continue;
                }
                let Some(location) = to_point2(&att.location) else {
                    warnings.push(format!("块「{name}」属性「{tag}」位置无效，已跳过"));
                    continue;
                };
                let height = if att.text_height.is_finite() && att.text_height > 0.0 {
                    att.text_height
                } else {
                    2.5
                };
                // DXF 属性 flags：bit 1 = 不可见（invisible）
                let visible = att.flags & 1 == 0;
                attributes.push(AttributeDefinition {
                    tag: tag.to_string(),
                    prompt: att.prompt.trim_end().to_string(),
                    default_value: att.value.trim_end().to_string(),
                    position: shift.transform_point(location),
                    height,
                    visible,
                });
                continue;
            }
            if matches!(entity.specific, dxf::entities::EntityType::Insert(_)) {
                warnings.push(format!("块「{name}」中的嵌套 INSERT 暂不支持，已跳过"));
                continue;
            }
            let Some(geometry) =
                convert_basic_geometry(&entity.specific, warnings, &mut unsupported)
            else {
                continue;
            };
            let Some(shifted) = geometry.try_transformed(&shift) else {
                warnings.push(format!("块「{name}」中的实体无法变换到块坐标系，已跳过"));
                continue;
            };
            let layer_name = {
                let raw = entity.common.layer.trim();
                if raw.is_empty() {
                    "0".to_string()
                } else {
                    raw.to_string()
                }
            };
            let key = layer_name.to_ascii_lowercase();
            if let std::collections::hash_map::Entry::Vacant(entry) = layer_ids.entry(key) {
                let id = tx.add_layer(layer_name.clone(), Color::WHITE)?;
                entry.insert(id);
            }
            let style = entity_style_from_common(&entity.common, warnings);
            components.push(BlockComponent {
                layer_name,
                style,
                geometry: shifted,
            });
        }
        if components.is_empty() && attributes.is_empty() {
            continue;
        }
        match tx.add_block_definition_with_attributes(
            name.to_string(),
            base,
            components,
            attributes,
        ) {
            Ok(uuid) => {
                map.insert(name.to_ascii_lowercase(), uuid);
            }
            Err(DocumentError::DuplicateBlockName(_)) => {
                warnings.push(format!("块「{name}」重名，后一个定义已跳过"));
            }
            Err(error) => {
                warnings.push(format!("创建块「{name}」失败：{error}"));
            }
        }
    }
    for (label, count) in unsupported {
        warnings.push(format!("块定义中跳过不支持的{label} × {count}"));
    }
    Ok(map)
}

/// 扫描 `dxf` crate 解析层不识别、会被静默丢弃的实体类型，用于生成导入告警。
/// （例如 HATCH / MLEADER / ACAD_TABLE 不在其 EntityType 枚举中。）
fn scan_dropped_entity_types(normalized: &str) -> Vec<(&'static str, usize)> {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let mut lines = normalized.lines();
    while let Some(code_line) = lines.next() {
        let Some(value_line) = lines.next() else {
            break;
        };
        if code_line.trim() != "0" {
            continue;
        }
        let label = match value_line.trim() {
            "HATCH" => "HATCH（已忽略，可重新填充）",
            "MLEADER" => "MLEADER（已忽略，可改用引线）",
            "ACAD_TABLE" => "ACAD_TABLE（已忽略，可改用表格）",
            _ => continue,
        };
        *counts.entry(label).or_insert(0) += 1;
    }
    let mut out: Vec<(&'static str, usize)> = counts.into_iter().collect();
    out.sort_unstable_by_key(|(label, _)| *label);
    out
}

/// 从 ASCII DXF 文本字符串导入为文档。
pub fn import_dxf_str(text: &str) -> Result<DxfImport, IoError> {
    let normalized = normalize_dxf_text(text);
    let mut cursor = Cursor::new(normalized.as_bytes());
    let drawing = dxf::Drawing::load(&mut cursor).map_err(|e| IoError::Dxf(e.to_string()))?;
    let mut warnings = Vec::new();
    for (label, count) in scan_dropped_entity_types(&normalized) {
        warnings.push(format!("跳过不支持的{label} × {count}"));
    }
    let (layer_specs, layer_warnings) = extract_dxf_layers(&drawing);
    warnings.extend(layer_warnings);

    let mut document = Document::new();
    let mut handles = DxfHandleMap::default();
    let mut layer_ids: HashMap<String, LayerId> = HashMap::new();
    let mut unsupported: HashMap<&'static str, usize> = HashMap::new();

    let dxf_layers: HashMap<String, &LayerSpec> = layer_specs
        .iter()
        .map(|spec| (spec.name.to_ascii_lowercase(), spec))
        .collect();

    let result: Result<(), DocumentError> = document.transact(|tx| {
        // 1. 应用 DXF 图层表中的属性到现有同名图层（如默认图层 "0"）
        let default_id = tx.default_layer();
        layer_ids.insert("0".to_string(), default_id);
        if let Some(spec) = dxf_layers.get("0") {
            apply_layer_spec(tx, default_id, spec)?;
        }
        // 2. 创建 DXF 图层表中其余图层（若文档里尚不存在）
        for spec in &layer_specs {
            let key = spec.name.to_ascii_lowercase();
            if layer_ids.contains_key(&key) || key == "0" {
                continue;
            }
            let id = tx.add_layer(spec.name.clone(), spec.color)?;
            apply_layer_spec(tx, id, spec)?;
            layer_ids.insert(key, id);
        }
        // 3. 块定义（供 INSERT 引用）
        let block_map = build_block_definitions(tx, &drawing, &mut layer_ids, &mut warnings)?;
        // 4. 导入模型空间实体
        for entity in drawing.entities() {
            if entity.common.is_in_paper_space {
                continue;
            }
            let layer_key = {
                let raw = entity.common.layer.trim();
                if raw.is_empty() {
                    "0".to_string()
                } else {
                    raw.to_ascii_lowercase()
                }
            };
            let layer_id = match layer_ids.get(&layer_key) {
                Some(id) => *id,
                None => {
                    let name = entity.common.layer.trim().to_string();
                    let name = if name.is_empty() {
                        "0".to_string()
                    } else {
                        name
                    };
                    let id = tx.add_layer(name.clone(), Color::WHITE)?;
                    layer_ids.insert(name.to_ascii_lowercase(), id);
                    id
                }
            };
            let geometries: Vec<Geometry> = match &entity.specific {
                dxf::entities::EntityType::Insert(insert) => {
                    convert_insert_entities(insert, &block_map, &mut warnings, &mut unsupported)
                }
                specific => {
                    let geometry =
                        convert_basic_geometry(specific, &mut warnings, &mut unsupported);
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
                    geometry.into_iter().collect()
                }
            };
            if geometries.is_empty() {
                continue;
            }
            let style = entity_style_from_common(&entity.common, &mut warnings);
            let handle = entity.common.handle.as_string().trim().to_ascii_uppercase();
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
        Ok(())
    });
    if let Err(error) = result {
        return Err(IoError::Document(error));
    }
    for (label, count) in unsupported {
        warnings.push(format!("跳过不支持的{label} × {count}"));
    }
    // 图层句柄映射
    for layer in drawing.layers() {
        let name = layer.name.trim().to_ascii_lowercase();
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
    Ok(())
}

/// 从 DXF 字节（ASCII / 常用编码）导入。
pub fn import_dxf_bytes(bytes: &[u8]) -> Result<DxfImport, IoError> {
    ensure_dxf_size(bytes.len())?;
    let text = std::str::from_utf8(bytes)
        .map(|s| s.to_string())
        .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned());
    import_dxf_str(&text)
}

/// 从文件路径导入 DXF。
pub fn import_dxf_file(path: impl AsRef<std::path::Path>) -> Result<DxfImport, IoError> {
    let path = path.as_ref();
    let metadata = std::fs::metadata(path)?;
    ensure_dxf_size(usize::try_from(metadata.len()).unwrap_or(usize::MAX))?;
    let bytes = std::fs::read(path)?;
    import_dxf_bytes(&bytes)
}

// ---------- 导出（R12 ASCII 子集）----------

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
}

impl DxfWriter<'_> {
    fn pair(&mut self, code: i32, value: impl std::fmt::Display) {
        self.out.push_str(&format!("{code:>3}\r\n{value}\r\n"));
    }
    fn num(&mut self, code: i32, value: f64) {
        self.pair(code, fmt_num(value));
    }
}

/// 把文档导出为 R12（AC1009）ASCII DXF 字符串。
pub fn export_dxf_string(doc: &Document) -> DxfExport {
    let mut text = String::new();
    let mut handles = DxfHandleMap::default();
    let mut next_handle: u64 = 0x100;
    let mut alloc_handle = || {
        let value = next_handle;
        next_handle += 1;
        format!("{value:X}")
    };
    let mut w = DxfWriter { out: &mut text };

    // HEADER
    w.pair(0, "SECTION");
    w.pair(2, "HEADER");
    w.pair(9, "$ACADVER");
    w.pair(1, "AC1009");
    w.pair(9, "$INSBASE");
    w.num(10, 0.0);
    w.num(20, 0.0);
    w.num(30, 0.0);
    w.pair(9, "$HANDLING");
    w.pair(70, 1);
    w.pair(9, "$HANDSEED");
    w.pair(5, "FFFF");
    w.pair(0, "ENDSEC");

    // TABLES：LTYPE + LAYER
    w.pair(0, "SECTION");
    w.pair(2, "TABLES");
    let ltypes: [(LineType, &str, &str, &[f64]); 4] = [
        (LineType::Continuous, "CONTINUOUS", "Solid line", &[]),
        (LineType::Dashed, "DASHED", "Dashed __ __ __", &[0.5, -0.25]),
        (
            LineType::DashDot,
            "DASHDOT",
            "Dash dot __ . __ .",
            &[0.5, -0.25, 0.0, -0.25],
        ),
        (LineType::Dotted, "DOT", "Dot . . .", &[0.0, -0.25]),
    ];
    w.pair(0, "TABLE");
    w.pair(2, "LTYPE");
    w.pair(5, alloc_handle());
    w.pair(70, ltypes.len());
    for (_, name, description, pattern) in ltypes {
        w.pair(0, "LTYPE");
        w.pair(5, alloc_handle());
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

    w.pair(0, "TABLE");
    w.pair(2, "LAYER");
    w.pair(5, alloc_handle());
    w.pair(70, doc.layer_count());
    for (layer_id, layer) in doc.layers() {
        let handle = alloc_handle();
        handles.layer_to_handle.insert(layer_id, handle.clone());
        handles.handle_to_layer.insert(handle.clone(), layer_id);
        w.pair(0, "LAYER");
        w.pair(5, handle);
        w.pair(2, layer.name());
        let flags = if layer.is_locked() { 4 } else { 0 };
        w.pair(70, flags);
        let mut aci = rgb_to_aci(layer.color());
        if !layer.is_visible() {
            aci = -aci;
        }
        w.pair(62, aci);
        w.pair(6, linetype_to_dxf_name(layer.linetype()));
    }
    w.pair(0, "ENDTAB");
    w.pair(0, "ENDSEC");

    // BLOCKS（空）
    w.pair(0, "SECTION");
    w.pair(2, "BLOCKS");
    w.pair(0, "ENDSEC");

    // ENTITIES
    w.pair(0, "SECTION");
    w.pair(2, "ENTITIES");
    for (entity_id, entity) in doc.entities() {
        let layer_name = doc
            .layer(entity.layer())
            .map(|layer| layer.name().to_string())
            .unwrap_or_else(|| "0".to_string());
        let handle = alloc_handle();
        handles.entity_to_handle.insert(entity_id, handle.clone());
        handles.handle_to_entity.insert(handle.clone(), entity_id);
        let style = entity.style();
        let write_common = |w: &mut DxfWriter<'_>, kind: &str, handle: &str| {
            w.pair(0, kind);
            w.pair(5, handle);
            w.pair(8, &layer_name);
            if let Some(linetype) = style.linetype {
                w.pair(6, linetype_to_dxf_name(linetype));
            }
            if let Some(color) = style.color {
                w.pair(62, rgb_to_aci(color));
            }
        };
        match entity.geometry() {
            Geometry::Line(segment) => {
                write_common(&mut w, "LINE", &handle);
                w.num(10, segment.start.x);
                w.num(20, segment.start.y);
                w.num(30, 0.0);
                w.num(11, segment.end.x);
                w.num(21, segment.end.y);
                w.num(31, 0.0);
            }
            Geometry::Circle(circle) => {
                write_common(&mut w, "CIRCLE", &handle);
                w.num(10, circle.center().x);
                w.num(20, circle.center().y);
                w.num(30, 0.0);
                w.num(40, circle.radius());
            }
            Geometry::Arc(arc) => {
                write_common(&mut w, "ARC", &handle);
                w.num(10, arc.center().x);
                w.num(20, arc.center().y);
                w.num(30, 0.0);
                w.num(40, arc.radius());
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
                // R12 使用 POLYLINE + VERTEX + SEQEND
                write_common(&mut w, "POLYLINE", &handle);
                w.pair(66, 1);
                w.pair(70, if polyline.closed { 1 } else { 0 });
                w.num(10, 0.0);
                w.num(20, 0.0);
                w.num(30, 0.0);
                for point in &polyline.points {
                    w.pair(0, "VERTEX");
                    w.pair(5, alloc_handle());
                    w.pair(8, &layer_name);
                    w.num(10, point.x);
                    w.num(20, point.y);
                    w.num(30, 0.0);
                }
                w.pair(0, "SEQEND");
                w.pair(5, alloc_handle());
                w.pair(8, &layer_name);
            }
            Geometry::Text(text) => {
                write_common(&mut w, "TEXT", &handle);
                w.num(10, text.position.x);
                w.num(20, text.position.y);
                w.num(30, 0.0);
                w.num(40, text.height);
                w.pair(1, &text.content);
            }
            Geometry::Block(_) => {
                // R12 ASCII 导出不支持块引用，跳过（架构约束：DXF 块引用暂不支持）
            }
            Geometry::Point(point) => {
                write_common(&mut w, "POINT", &handle);
                w.num(10, point.x);
                w.num(20, point.y);
                w.num(30, 0.0);
            }
            Geometry::Ellipse(ellipse) => {
                // R12 无 ELLIPSE，按 96 段 POLYLINE 近似导出
                write_common(&mut w, "POLYLINE", &handle);
                w.pair(66, 1);
                w.pair(70, 1);
                w.num(10, 0.0);
                w.num(20, 0.0);
                w.num(30, 0.0);
                for i in 0..96 {
                    let point = ellipse.point_at(i as f64 / 96.0);
                    w.pair(0, "VERTEX");
                    w.pair(5, alloc_handle());
                    w.pair(8, &layer_name);
                    w.num(10, point.x);
                    w.num(20, point.y);
                    w.num(30, 0.0);
                }
                w.pair(0, "SEQEND");
                w.pair(5, alloc_handle());
                w.pair(8, &layer_name);
            }
            Geometry::Spline(spline) => {
                // R12 无 SPLINE，按采样 POLYLINE 近似导出
                let sampled = spline.sampled_points(12);
                write_common(&mut w, "POLYLINE", &handle);
                w.pair(66, 1);
                w.pair(70, if spline.closed { 1 } else { 0 });
                w.num(10, 0.0);
                w.num(20, 0.0);
                w.num(30, 0.0);
                for point in &sampled {
                    w.pair(0, "VERTEX");
                    w.pair(5, alloc_handle());
                    w.pair(8, &layer_name);
                    w.num(10, point.x);
                    w.num(20, point.y);
                    w.num(30, 0.0);
                }
                w.pair(0, "SEQEND");
                w.pair(5, alloc_handle());
                w.pair(8, &layer_name);
            }
            Geometry::Table(table) => {
                for segment in table.segments() {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "LINE", &sub_handle);
                    w.num(10, segment.start.x);
                    w.num(20, segment.start.y);
                    w.num(30, 0.0);
                    w.num(11, segment.end.x);
                    w.num(21, segment.end.y);
                    w.num(31, 0.0);
                }
                for row in 0..table.rows {
                    for col in 0..table.cols {
                        let content = table.cell(row, col);
                        if content.is_empty() {
                            continue;
                        }
                        let center = table.cell_center(row, col);
                        let sub_handle = alloc_handle();
                        write_common(&mut w, "TEXT", &sub_handle);
                        w.num(10, center.x);
                        w.num(20, center.y);
                        w.num(30, 0.0);
                        w.num(40, table.text_height);
                        w.pair(1, content);
                    }
                }
            }
            Geometry::Hatch(hatch) => {
                for segment in hatch.segments() {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "LINE", &sub_handle);
                    w.num(10, segment.start.x);
                    w.num(20, segment.start.y);
                    w.num(30, 0.0);
                    w.num(11, segment.end.x);
                    w.num(21, segment.end.y);
                    w.num(31, 0.0);
                }
            }
            Geometry::Image(image) => {
                for segment in image.outline_segments() {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "LINE", &sub_handle);
                    w.num(10, segment.start.x);
                    w.num(20, segment.start.y);
                    w.num(30, 0.0);
                    w.num(11, segment.end.x);
                    w.num(21, segment.end.y);
                    w.num(31, 0.0);
                }
            }
            Geometry::Leader(leader) => {
                for (a, b) in leader.segments() {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "LINE", &sub_handle);
                    w.num(10, a.x);
                    w.num(20, a.y);
                    w.num(30, 0.0);
                    w.num(11, b.x);
                    w.num(21, b.y);
                    w.num(31, 0.0);
                }
                let anchor = leader.text_anchor();
                let sub_handle = alloc_handle();
                write_common(&mut w, "TEXT", &sub_handle);
                w.num(10, anchor.x);
                w.num(20, anchor.y);
                w.num(30, 0.0);
                w.num(40, leader.text_height);
                w.pair(1, &leader.text);
            }
            Geometry::Dimension(dimension) => {
                // R12 无尺寸标注实体的通用写法，标注炸开为 LINE / ARC / TEXT，保证显示一致
                let graphics = dimension.graphics();
                for (a, b) in &graphics.segments {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "LINE", &sub_handle);
                    w.num(10, a.x);
                    w.num(20, a.y);
                    w.num(30, 0.0);
                    w.num(11, b.x);
                    w.num(21, b.y);
                    w.num(31, 0.0);
                }
                if let Some(arc) = &graphics.arc {
                    let sub_handle = alloc_handle();
                    write_common(&mut w, "ARC", &sub_handle);
                    w.num(10, arc.center().x);
                    w.num(20, arc.center().y);
                    w.num(30, 0.0);
                    w.num(40, arc.radius());
                    let start = arc.start_angle().to_degrees().rem_euclid(360.0);
                    let end = (arc.start_angle().to_degrees() + arc.sweep_angle().to_degrees())
                        .rem_euclid(360.0);
                    w.num(50, start);
                    w.num(51, end);
                }
                let sub_handle = alloc_handle();
                write_common(&mut w, "TEXT", &sub_handle);
                w.num(10, graphics.text_anchor.x);
                w.num(20, graphics.text_anchor.y);
                w.num(30, 0.0);
                w.num(40, graphics.text_height);
                w.pair(1, &graphics.text);
            }
        }
    }
    w.pair(0, "ENDSEC");
    w.pair(0, "EOF");

    DxfExport { text, handles }
}

/// 把文档导出为 DXF 文件（R12 ASCII 子集），返回句柄映射。
pub fn export_dxf_file(
    doc: &Document,
    path: impl AsRef<std::path::Path>,
) -> Result<DxfHandleMap, IoError> {
    let export = export_dxf_string(doc);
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
