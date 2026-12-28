//! MCP 工具实现：对 `cad-core` / `cad-io` 事务 API 的薄封装。
//!
//! 每个工具接收 `serde_json::Value` 形式的参数（由 `server` 模块的强类型
//! 参数结构序列化得到），返回 JSON 文本结果，便于在不启动网络服务的情况下
//! 直接做单元测试。

use cad_core::{
    Aabb, Arc, Circle, Color, Document, DocumentError, Ellipse, Entity, EntityId, EntityStyle,
    Geometry, Layer, LayerId, LineType, Point2, Polyline, Segment, Spline, Text, Transform2,
    Vector2, pt,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// MCP 服务共享的文档状态。
pub struct CadState {
    pub doc: Document,
    /// 当前绑定工程文件路径（`.rcad`）。DXF 导入或新建文档时为空。
    pub path: Option<PathBuf>,
    /// 最近一次保存 / 打开 / 新建时的修订号，用于判断是否有未保存修改。
    saved_revision: u64,
}

impl CadState {
    pub fn new() -> Self {
        let doc = Document::new();
        let saved_revision = doc.revision().value();
        Self {
            doc,
            path: None,
            saved_revision,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.doc.revision().value() != self.saved_revision
    }

    fn reset(&mut self, doc: Document, path: Option<PathBuf>) {
        self.saved_revision = doc.revision().value();
        self.doc = doc;
        self.path = path;
    }
}

impl Default for CadState {
    fn default() -> Self {
        Self::new()
    }
}

/// 执行单个 MCP 工具；`name` 与 MCP 工具名一致，`args` 为工具参数对象。
pub fn call(state: &mut CadState, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "get_document_info" => get_document_info(state),
        "new_document" => {
            state.reset(Document::new(), None);
            Ok(json!({
                "ok": true,
                "revision": state.doc.revision().value(),
                "entity_count": 0,
                "layer_count": state.doc.layer_count(),
            }))
        }
        "open_document" => open_document(state, args),
        "save_document" => save_document(state, args),
        "export_dxf" => export_dxf(state, args),
        "undo" => {
            let changed = state.doc.undo().is_some();
            Ok(json!({
                "ok": true,
                "changed": changed,
                "revision": state.doc.revision().value(),
                "can_undo": state.doc.can_undo(),
                "can_redo": state.doc.can_redo(),
            }))
        }
        "redo" => {
            let changed = state.doc.redo().is_some();
            Ok(json!({
                "ok": true,
                "changed": changed,
                "revision": state.doc.revision().value(),
                "can_undo": state.doc.can_undo(),
                "can_redo": state.doc.can_redo(),
            }))
        }
        "list_layers" => {
            let layers: Vec<Value> = state
                .doc
                .layers()
                .map(|(id, l)| layer_json(&state.doc, id, l))
                .collect();
            Ok(json!({ "layers": layers }))
        }
        "create_layer" => {
            let name = req_str(args, "name")?.trim().to_string();
            if name.is_empty() {
                return Err("图层名不能为空".to_string());
            }
            let changes = LayerChanges::parse(args)?;
            let color = changes.color.unwrap_or(Color::WHITE);
            let id = state
                .doc
                .transact(|tx| {
                    let id = tx.add_layer(name.clone(), color)?;
                    // 颜色已在 add_layer 设置，apply 时跳过重复设置
                    changes.apply_except_color(tx, id)?;
                    Ok(id)
                })
                .map_err(|e| format!("创建图层失败：{e}"))?;
            let uuid = state
                .doc
                .layer(id)
                .map(|l| l.persistent_id().to_string())
                .unwrap_or_default();
            Ok(json!({ "ok": true, "uuid": uuid, "name": name }))
        }
        "update_layer" => {
            let name = req_str(args, "name")?;
            let id = state
                .doc
                .layer_by_name(name)
                .ok_or_else(|| format!("找不到图层：{name}"))?;
            let changes = LayerChanges::parse(args)?;
            let changed = state
                .doc
                .transact(|tx| changes.apply(tx, id))
                .map_err(|e| format!("更新图层失败：{e}"))?;
            Ok(json!({ "ok": true, "name": name, "changed": changed }))
        }
        "delete_layer" => {
            let name = req_str(args, "name")?;
            let id = state
                .doc
                .layer_by_name(name)
                .ok_or_else(|| format!("找不到图层：{name}"))?;
            state
                .doc
                .transact(|tx| tx.remove_layer(id))
                .map_err(|e| format!("删除图层失败：{e}"))?;
            Ok(json!({ "ok": true, "deleted_layer": name }))
        }
        "list_entities" => list_entities(&state.doc, args),
        "get_entity" => {
            let uuid =
                Uuid::parse_str(req_str(args, "uuid")?).map_err(|_| "uuid 格式非法".to_string())?;
            let id = state
                .doc
                .entity_by_uuid(uuid)
                .ok_or_else(|| format!("找不到实体：{uuid}"))?;
            let entity = state.doc.entity(id).ok_or("实体不存在".to_string())?;
            Ok(entity_json(&state.doc, entity))
        }
        "create_line" => {
            let geometry = build_primitive("line", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_polyline" => {
            let geometry = build_primitive("polyline", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_rectangle" => {
            let geometry = build_primitive("rectangle", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_circle" => {
            let geometry = build_primitive("circle", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_arc" => {
            let geometry = build_primitive("arc", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_ellipse" => {
            let geometry = build_primitive("ellipse", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_point" => {
            let geometry = build_primitive("point", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_text" => {
            let geometry = build_primitive("text", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_spline" => {
            let geometry = build_primitive("spline", args)?;
            add_geometry_tool(state, args, geometry)
        }
        "create_entities_batch" => create_entities_batch(state, args),
        "move_entities" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let dx = req_f64(args, "dx")?;
            let dy = req_f64(args, "dy")?;
            let transform = Transform2::translation(Vector2::new(dx, dy));
            state
                .doc
                .transact(|tx| {
                    for &id in &ids {
                        tx.transform_entity(id, &transform)?;
                    }
                    Ok(ids.len())
                })
                .map_err(|e| format!("移动失败：{e}"))?;
            Ok(json!({ "ok": true, "moved": ids.len() }))
        }
        "copy_entities" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let dx = req_f64(args, "dx")?;
            let dy = req_f64(args, "dy")?;
            let transform = Transform2::translation(Vector2::new(dx, dy));
            let sources: Vec<(Geometry, LayerId, EntityStyle)> = ids
                .iter()
                .filter_map(|id| {
                    state
                        .doc
                        .entity(*id)
                        .map(|e| (e.geometry().clone(), e.layer(), e.style()))
                })
                .collect();
            let new_ids = state
                .doc
                .transact(|tx| {
                    let mut created = Vec::new();
                    for (geometry, layer, style) in &sources {
                        let Some(new_geometry) = geometry.try_transformed(&transform) else {
                            return Err(DocumentError::InvalidTransform);
                        };
                        let new_id = tx.add_entity(new_geometry, *layer)?;
                        if !style.is_by_layer() {
                            tx.set_entity_style(new_id, *style)?;
                        }
                        created.push(new_id);
                    }
                    Ok(created)
                })
                .map_err(|e| format!("复制失败：{e}"))?;
            let uuids: Vec<String> = new_ids
                .iter()
                .filter_map(|id| state.doc.entity(*id).map(|e| e.persistent_id().to_string()))
                .collect();
            Ok(json!({ "ok": true, "created": uuids }))
        }
        "rotate_entities" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let angle = req_f64(args, "angle_deg")?.to_radians();
            let transform = Transform2::rotation_about(center, angle);
            state
                .doc
                .transact(|tx| {
                    for &id in &ids {
                        tx.transform_entity(id, &transform)?;
                    }
                    Ok(ids.len())
                })
                .map_err(|e| format!("旋转失败：{e}"))?;
            Ok(json!({ "ok": true, "rotated": ids.len() }))
        }
        "scale_entities" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let factor = req_f64(args, "factor")?;
            if factor <= 0.0 {
                return Err("factor 必须大于 0".to_string());
            }
            let transform = Transform2::scaling_about(center, factor, factor);
            state
                .doc
                .transact(|tx| {
                    for &id in &ids {
                        tx.transform_entity(id, &transform)?;
                    }
                    Ok(ids.len())
                })
                .map_err(|e| format!("缩放失败：{e}"))?;
            Ok(json!({ "ok": true, "scaled": ids.len() }))
        }
        "update_entity_style" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let patch = parse_style(args, EntityStyle::BY_LAYER)?;
            let before_styles: Vec<(EntityId, EntityStyle)> = ids
                .iter()
                .filter_map(|id| state.doc.entity(*id).map(|e| (*id, e.style())))
                .collect();
            let updated = before_styles.len();
            state
                .doc
                .transact(|tx| {
                    for (id, before) in &before_styles {
                        let style = EntityStyle {
                            color: patch.color.or(before.color),
                            linetype: patch.linetype.or(before.linetype),
                            lineweight: patch.lineweight.or(before.lineweight),
                            transparency: patch.transparency.or(before.transparency),
                        };
                        tx.set_entity_style(*id, style)?;
                    }
                    Ok(())
                })
                .map_err(|e| format!("修改样式失败：{e}"))?;
            Ok(json!({ "ok": true, "updated": updated }))
        }
        "delete_entities" => {
            let ids = entity_ids_arg(&state.doc, args)?;
            let removed = state
                .doc
                .transact(|tx| {
                    let mut count = 0usize;
                    for &id in &ids {
                        tx.remove_entity(id)?;
                        count += 1;
                    }
                    Ok(count)
                })
                .map_err(|e| format!("删除失败：{e}"))?;
            Ok(json!({ "ok": true, "deleted": removed }))
        }
        "clear_document" => {
            let ids: Vec<EntityId> = state.doc.entities().map(|(id, _)| id).collect();
            let count = ids.len();
            state
                .doc
                .transact(|tx| {
                    for id in &ids {
                        tx.remove_entity(*id)?;
                    }
                    Ok(count)
                })
                .map_err(|e| format!("清空失败：{e}"))?;
            Ok(json!({ "ok": true, "deleted": count }))
        }
        other => Err(format!("未知工具：{other}")),
    }
}

// ---------- 文件操作 ----------

fn resolve_path(text: &str) -> Result<PathBuf, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let path = Path::new(trimmed);
    Ok(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn open_document(state: &mut CadState, args: &Value) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "path")?)?;
    let is_dxf = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dxf"));
    if is_dxf {
        let imported = cad_io::import_dxf_file(&path)
            .map_err(|e| format!("导入 DXF 失败（{}）：{e}", path.display()))?;
        let warnings: Vec<String> = imported.warnings.into_iter().take(30).collect();
        let entity_count = imported.document.entity_count();
        let layer_count = imported.document.layer_count();
        state.reset(imported.document, None);
        Ok(json!({
            "ok": true,
            "format": "dxf",
            "path": path.display().to_string(),
            "entity_count": entity_count,
            "layer_count": layer_count,
            "warnings": warnings,
        }))
    } else {
        let doc = cad_io::load_from_file(&path)
            .map_err(|e| format!("打开工程失败（{}）：{e}", path.display()))?;
        let entity_count = doc.entity_count();
        let layer_count = doc.layer_count();
        let revision = doc.revision().value();
        state.reset(doc, Some(path.clone()));
        Ok(json!({
            "ok": true,
            "format": "rcad",
            "path": path.display().to_string(),
            "revision": revision,
            "entity_count": entity_count,
            "layer_count": layer_count,
        }))
    }
}

fn save_document(state: &mut CadState, args: &Value) -> Result<Value, String> {
    let path = match arg(args, "path").and_then(Value::as_str) {
        Some(text) => resolve_path(text)?,
        None => state
            .path
            .clone()
            .ok_or_else(|| "当前文档尚未指定保存路径，请提供 path 参数".to_string())?,
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建目录失败（{}）：{e}", parent.display()))?;
        }
    }
    cad_io::save_to_file(&state.doc, &path)
        .map_err(|e| format!("保存工程失败（{}）：{e}", path.display()))?;
    state.saved_revision = state.doc.revision().value();
    state.path = Some(path.clone());
    Ok(json!({
        "ok": true,
        "path": path.display().to_string(),
        "revision": state.doc.revision().value(),
    }))
}

fn export_dxf(state: &mut CadState, args: &Value) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "path")?)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建目录失败（{}）：{e}", parent.display()))?;
        }
    }
    cad_io::export_dxf_file(&state.doc, &path)
        .map_err(|e| format!("导出 DXF 失败（{}）：{e}", path.display()))?;
    Ok(json!({
        "ok": true,
        "path": path.display().to_string(),
        "entity_count": state.doc.entity_count(),
    }))
}

// ---------- 查询 ----------

fn get_document_info(state: &CadState) -> Result<Value, String> {
    let doc = &state.doc;
    let mut bounds: Option<Aabb> = None;
    let mut visible_entities = 0usize;
    for (_, entity) in doc.entities() {
        let visible = doc.layer(entity.layer()).is_some_and(|l| l.is_visible());
        if !visible {
            continue;
        }
        visible_entities += 1;
        if let Some(bbox) = doc.geometry_bounds(entity.geometry()) {
            bounds = Some(match bounds {
                Some(current) => current.union(&bbox),
                None => bbox,
            });
        }
    }
    let units = doc.units();
    Ok(json!({
        "revision": doc.revision().value(),
        "path": state.path.as_ref().map(|p| p.display().to_string()),
        "dirty": state.is_dirty(),
        "can_undo": doc.can_undo(),
        "can_redo": doc.can_redo(),
        "entity_count": doc.entity_count(),
        "visible_entity_count": visible_entities,
        "layer_count": doc.layer_count(),
        "block_count": doc.block_count(),
        "units": format!("{:?}", units.unit),
        "decimals": units.decimals,
        "bounds": bounds.map(|b| json!({"min": point_json(b.min), "max": point_json(b.max)})),
    }))
}

fn list_entities(doc: &Document, args: &Value) -> Result<Value, String> {
    let filter_layer = match arg(args, "layer") {
        Some(v) => {
            let name = v.as_str().ok_or("layer 必须是字符串".to_string())?;
            Some(
                doc.layer_by_name(name)
                    .ok_or_else(|| format!("找不到图层：{name}"))?,
            )
        }
        None => None,
    };
    let filter_type = arg(args, "type")
        .and_then(Value::as_str)
        .map(|s| s.to_ascii_lowercase());
    let limit = arg(args, "limit")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(1, 200) as usize;
    let offset = arg(args, "offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut total = 0usize;
    let mut out = Vec::new();
    for (_, entity) in doc.entities() {
        if let Some(layer) = filter_layer {
            if entity.layer() != layer {
                continue;
            }
        }
        if let Some(ft) = &filter_type {
            if geometry_type_name(entity.geometry()) != ft {
                continue;
            }
        }
        if total >= offset && out.len() < limit {
            out.push(entity_json(doc, entity));
        }
        total += 1;
    }
    Ok(json!({"total": total, "offset": offset, "limit": limit, "entities": out}))
}

// ---------- 参数解析辅助 ----------

fn arg<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|v| !v.is_null())
}

fn req_f64(args: &Value, key: &str) -> Result<f64, String> {
    arg(args, key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("缺少或非法的数字参数：{key}"))
}

fn opt_f64(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match arg(args, key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite())
            .map(Some)
            .ok_or_else(|| format!("参数 {key} 必须是有限数字")),
    }
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    arg(args, key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("缺少字符串参数：{key}"))
}

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match arg(args, key) {
        None => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("参数 {key} 必须是布尔值")),
    }
}

fn parse_point_value(v: &Value, what: &str) -> Result<Point2, String> {
    if let Some(arr) = v.as_array() {
        if arr.len() == 2 {
            let x = arr[0]
                .as_f64()
                .ok_or_else(|| format!("{what} x 不是数字"))?;
            let y = arr[1]
                .as_f64()
                .ok_or_else(|| format!("{what} y 不是数字"))?;
            if x.is_finite() && y.is_finite() {
                return Ok(pt(x, y));
            }
        }
    }
    if let Some(obj) = v.as_object() {
        if let (Some(x), Some(y)) = (
            obj.get("x").and_then(Value::as_f64),
            obj.get("y").and_then(Value::as_f64),
        ) {
            if x.is_finite() && y.is_finite() {
                return Ok(pt(x, y));
            }
        }
    }
    Err(format!("{what} 必须是 [x, y] 或 {{\"x\":..,\"y\":..}}"))
}

fn req_points(args: &Value, key: &str) -> Result<Vec<Point2>, String> {
    let arr = arg(args, key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("缺少数组参数：{key}"))?;
    if arr.len() < 2 {
        return Err(format!("{key} 至少需要 2 个点"));
    }
    if arr.len() > 2000 {
        return Err(format!("{key} 点数过多（最多 2000）"));
    }
    arr.iter()
        .enumerate()
        .map(|(i, v)| parse_point_value(v, &format!("{key}[{i}]")))
        .collect()
}

fn parse_color(v: &Value) -> Result<Color, String> {
    if let Some(arr) = v.as_array() {
        if arr.len() == 3 {
            let vals: Vec<u8> = arr
                .iter()
                .map(|c| {
                    c.as_f64()
                        .filter(|x| (0.0..=255.0).contains(x))
                        .map(|x| x.round() as u8)
                })
                .collect::<Option<Vec<u8>>>()
                .ok_or_else(|| "颜色数组需要三个 0-255 数字".to_string())?;
            return Ok(Color::rgb(vals[0], vals[1], vals[2]));
        }
        return Err("颜色数组长度必须为 3".to_string());
    }
    let text = v
        .as_str()
        .ok_or_else(|| "颜色必须是 #RRGGBB、[r,g,b] 或颜色名".to_string())?;
    let s = text.trim().to_ascii_lowercase();
    let named = match s.as_str() {
        "white" | "白" => Some(Color::WHITE),
        "black" | "黑" => Some(Color::BLACK),
        "red" | "红" => Some(Color::rgb(255, 0, 0)),
        "green" | "绿" => Some(Color::rgb(0, 180, 0)),
        "blue" | "蓝" => Some(Color::rgb(0, 120, 255)),
        "yellow" | "黄" => Some(Color::rgb(255, 220, 0)),
        "cyan" | "青" => Some(Color::rgb(0, 220, 220)),
        "magenta" | "品红" => Some(Color::rgb(255, 0, 255)),
        "orange" | "橙" => Some(Color::rgb(255, 150, 0)),
        "gray" | "grey" | "灰" => Some(Color::rgb(150, 150, 150)),
        _ => None,
    };
    if let Some(color) = named {
        return Ok(color);
    }
    let hex = s.trim_start_matches('#');
    if hex.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            return Ok(Color::rgb(r, g, b));
        }
    }
    Err(format!("无法解析颜色：{text}"))
}

fn parse_linetype(v: &Value) -> Result<LineType, String> {
    let text = v
        .as_str()
        .ok_or_else(|| "linetype 必须是字符串".to_string())?;
    match text.trim().to_ascii_lowercase().as_str() {
        "continuous" | "solid" | "实线" => Ok(LineType::Continuous),
        "dashed" | "dash" | "虚线" => Ok(LineType::Dashed),
        "dashdot" | "dash_dot" | "点划线" => Ok(LineType::DashDot),
        "dotted" | "dot" | "点线" => Ok(LineType::Dotted),
        other => Err(format!(
            "未知线型：{other}（可选 continuous/dashed/dashdot/dotted）"
        )),
    }
}

fn linetype_name(lt: LineType) -> &'static str {
    match lt {
        LineType::Continuous => "continuous",
        LineType::Dashed => "dashed",
        LineType::DashDot => "dashdot",
        LineType::Dotted => "dotted",
    }
}

fn parse_style(args: &Value, mut style: EntityStyle) -> Result<EntityStyle, String> {
    if let Some(v) = arg(args, "color") {
        style.color = Some(parse_color(v)?);
    }
    if let Some(v) = arg(args, "linetype") {
        style.linetype = Some(parse_linetype(v)?);
    }
    if let Some(v) = arg(args, "lineweight") {
        let lw = v
            .as_f64()
            .filter(|x| x.is_finite() && *x >= 0.0)
            .ok_or_else(|| "lineweight 必须是非负数字".to_string())?;
        style.lineweight = Some(lw as f32);
    }
    if let Some(v) = arg(args, "transparency") {
        let t = v
            .as_f64()
            .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
            .ok_or_else(|| "transparency 必须在 0 到 1 之间".to_string())?;
        style.transparency = Some(t as f32);
    }
    Ok(style)
}

fn layer_id_arg(doc: &Document, args: &Value) -> Result<LayerId, String> {
    if let Some(v) = arg(args, "layer") {
        let text = v
            .as_str()
            .ok_or_else(|| "layer 必须是图层名或 UUID".to_string())?;
        if text.trim().is_empty() {
            return Ok(doc.default_layer());
        }
        if let Ok(uuid) = Uuid::parse_str(text) {
            if let Some(id) = doc.layer_by_uuid(uuid) {
                return Ok(id);
            }
        }
        if let Some(id) = doc.layer_by_name(text) {
            return Ok(id);
        }
        return Err(format!("找不到图层：{text}"));
    }
    Ok(doc.default_layer())
}

fn entity_ids_arg(doc: &Document, args: &Value) -> Result<Vec<EntityId>, String> {
    let arr = arg(args, "uuids")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少 uuids 数组".to_string())?;
    if arr.is_empty() {
        return Err("uuids 不能为空".to_string());
    }
    if arr.len() > 500 {
        return Err("一次最多操作 500 个实体".to_string());
    }
    let mut ids = Vec::with_capacity(arr.len());
    for v in arr {
        let text = v
            .as_str()
            .ok_or_else(|| "uuids 中每个元素都必须是 UUID 字符串".to_string())?;
        let uuid = Uuid::parse_str(text).map_err(|_| format!("非法 UUID：{text}"))?;
        let id = doc
            .entity_by_uuid(uuid)
            .ok_or_else(|| format!("找不到实体：{text}"))?;
        ids.push(id);
    }
    Ok(ids)
}

// ---------- 图元创建 ----------

/// 根据图元类型和参数构造几何（单图元工具与批量工具共用）。
fn build_primitive(kind: &str, args: &Value) -> Result<Geometry, String> {
    match kind {
        "line" => {
            let a = pt(req_f64(args, "x1")?, req_f64(args, "y1")?);
            let b = pt(req_f64(args, "x2")?, req_f64(args, "y2")?);
            Ok(Geometry::Line(Segment::new(a, b)))
        }
        "polyline" => {
            let points = req_points(args, "points")?;
            let closed = opt_bool(args, "closed")?.unwrap_or(false);
            Ok(Geometry::Polyline(Polyline::new(points, closed)))
        }
        "rectangle" => {
            let x = req_f64(args, "x")?;
            let y = req_f64(args, "y")?;
            let w = req_f64(args, "width")?;
            let h = req_f64(args, "height")?;
            if w <= 0.0 || h <= 0.0 {
                return Err("width 和 height 必须大于 0".to_string());
            }
            let points = vec![pt(x, y), pt(x + w, y), pt(x + w, y + h), pt(x, y + h)];
            Ok(Geometry::Polyline(Polyline::new(points, true)))
        }
        "circle" => {
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let radius = req_f64(args, "radius")?;
            let circle = Circle::new(center, radius).map_err(|e| format!("圆参数非法：{e}"))?;
            Ok(Geometry::Circle(circle))
        }
        "arc" => {
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let radius = req_f64(args, "radius")?;
            let start = req_f64(args, "start_angle_deg")?;
            let end = req_f64(args, "end_angle_deg")?;
            let sweep = (end - start).rem_euclid(360.0);
            if sweep <= 1e-9 {
                return Err("起始角与终止角不能相同".to_string());
            }
            let arc = Arc::new(center, radius, start.to_radians(), sweep.to_radians())
                .map_err(|e| format!("圆弧参数非法：{e}"))?;
            Ok(Geometry::Arc(arc))
        }
        "ellipse" => {
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let rx = req_f64(args, "rx")?;
            let ry = req_f64(args, "ry")?;
            let rot = opt_f64(args, "rotation_deg")?.unwrap_or(0.0).to_radians();
            let ellipse =
                Ellipse::new(center, rx, ry, rot).map_err(|e| format!("椭圆参数非法：{e}"))?;
            Ok(Geometry::Ellipse(ellipse))
        }
        "point" => {
            let p = pt(req_f64(args, "x")?, req_f64(args, "y")?);
            Ok(Geometry::Point(p))
        }
        "text" => {
            let p = pt(req_f64(args, "x")?, req_f64(args, "y")?);
            let height = req_f64(args, "height")?;
            if height <= 0.0 {
                return Err("text height 必须大于 0".to_string());
            }
            let content = req_str(args, "content")?.to_string();
            Ok(Geometry::Text(Text::new(p, height, content)))
        }
        "spline" => {
            let points = req_points(args, "points")?;
            let closed = opt_bool(args, "closed")?.unwrap_or(false);
            Ok(Geometry::Spline(Spline::new(points, closed)))
        }
        other => Err(format!("不支持的图元类型：{other}")),
    }
}

fn add_geometry_tool(
    state: &mut CadState,
    args: &Value,
    geometry: Geometry,
) -> Result<Value, String> {
    let layer = layer_id_arg(&state.doc, args)?;
    let style = parse_style(args, EntityStyle::BY_LAYER)?;
    let id = state
        .doc
        .transact(|tx| {
            let id = tx.add_entity(geometry, layer)?;
            if !style.is_by_layer() {
                tx.set_entity_style(id, style)?;
            }
            Ok(id)
        })
        .map_err(|e| format!("创建实体失败：{e}"))?;
    let uuid = state
        .doc
        .entity(id)
        .map(|e| e.persistent_id().to_string())
        .unwrap_or_default();
    let layer_name = state
        .doc
        .layer(layer)
        .map(|l| l.name().to_string())
        .unwrap_or_default();
    Ok(json!({ "ok": true, "uuid": uuid, "layer": layer_name }))
}

fn create_entities_batch(state: &mut CadState, args: &Value) -> Result<Value, String> {
    let items = arg(args, "items")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少数组参数：items".to_string())?;
    if items.is_empty() {
        return Err("items 不能为空".to_string());
    }
    if items.len() > 200 {
        return Err("一次最多批量创建 200 个图元".to_string());
    }
    let mut prepared = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if !item.is_object() {
            return Err(format!("items[{index}] 必须是对象"));
        }
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("items[{index}] 缺少 type"))?;
        let geometry = build_primitive(kind, item).map_err(|e| format!("items[{index}]: {e}"))?;
        let layer = layer_id_arg(&state.doc, item).map_err(|e| format!("items[{index}]: {e}"))?;
        let style =
            parse_style(item, EntityStyle::BY_LAYER).map_err(|e| format!("items[{index}]: {e}"))?;
        prepared.push((geometry, layer, style));
    }
    let new_ids = state
        .doc
        .transact(|tx| {
            let mut created = Vec::with_capacity(prepared.len());
            for (geometry, layer, style) in &prepared {
                let id = tx.add_entity(geometry.clone(), *layer)?;
                if !style.is_by_layer() {
                    tx.set_entity_style(id, *style)?;
                }
                created.push(id);
            }
            Ok(created)
        })
        .map_err(|e| format!("批量创建失败：{e}"))?;
    let uuids: Vec<String> = new_ids
        .iter()
        .filter_map(|id| state.doc.entity(*id).map(|e| e.persistent_id().to_string()))
        .collect();
    Ok(json!({ "ok": true, "created": uuids }))
}

// ---------- JSON 表示 ----------

fn point_json(p: Point2) -> Value {
    json!([round_num(p.x), round_num(p.y)])
}

fn round_num(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let rounded = (v * 1e6).round() / 1e6;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn points_json(points: &[Point2]) -> Value {
    Value::Array(points.iter().map(|&p| point_json(p)).collect())
}

fn geometry_json(g: &Geometry) -> Value {
    match g {
        Geometry::Line(s) => {
            json!({"type":"line","start":point_json(s.start),"end":point_json(s.end)})
        }
        Geometry::Circle(c) => {
            json!({"type":"circle","center":point_json(c.center()),"radius":round_num(c.radius())})
        }
        Geometry::Arc(a) => json!({
            "type":"arc","center":point_json(a.center()),"radius":round_num(a.radius()),
            "start_angle_deg":round_num(a.start_angle().to_degrees()),
            "sweep_angle_deg":round_num(a.sweep_angle().to_degrees())
        }),
        Geometry::Polyline(p) => {
            json!({"type":"polyline","points":points_json(&p.points),"closed":p.closed})
        }
        Geometry::Text(t) => {
            json!({"type":"text","position":point_json(t.position),"height":round_num(t.height),"content":t.content})
        }
        Geometry::Point(p) => json!({"type":"point","position":point_json(*p)}),
        Geometry::Ellipse(e) => json!({
            "type":"ellipse","center":point_json(e.center()),
            "rx":round_num(e.rx()),"ry":round_num(e.ry()),"rotation_deg":round_num(e.rotation().to_degrees())
        }),
        Geometry::Spline(s) => {
            json!({"type":"spline","points":points_json(&s.points),"closed":s.closed})
        }
        other => json!({"type": geometry_type_name(other)}),
    }
}

fn entity_json(doc: &Document, entity: &Entity) -> Value {
    let layer_name = doc
        .layer(entity.layer())
        .map(|l| l.name().to_string())
        .unwrap_or_else(|| "?".to_string());
    let style = entity.style();
    json!({
        "uuid": entity.persistent_id().to_string(),
        "type": geometry_type_name(entity.geometry()),
        "layer": layer_name,
        "geometry": geometry_json(entity.geometry()),
        "style": {
            "color": style.color.map(|c| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)),
            "linetype": style.linetype.map(linetype_name),
            "lineweight": style.lineweight,
            "transparency": style.transparency
        }
    })
}

fn geometry_type_name(g: &Geometry) -> &'static str {
    match g {
        Geometry::Line(_) => "line",
        Geometry::Circle(_) => "circle",
        Geometry::Arc(_) => "arc",
        Geometry::Polyline(_) => "polyline",
        Geometry::Text(_) => "text",
        Geometry::Dimension(_) => "dimension",
        Geometry::Block(_) => "block",
        Geometry::Point(_) => "point",
        Geometry::Ellipse(_) => "ellipse",
        Geometry::Leader(_) => "leader",
        Geometry::Spline(_) => "spline",
        Geometry::Table(_) => "table",
        Geometry::Hatch(_) => "hatch",
        Geometry::Image(_) => "image",
    }
}

fn layer_json(doc: &Document, id: LayerId, layer: &Layer) -> Value {
    let entity_count = doc.entities().filter(|(_, e)| e.layer() == id).count();
    json!({
        "uuid": layer.persistent_id().to_string(),
        "name": layer.name(),
        "color": format!("#{:02x}{:02x}{:02x}", layer.color().r, layer.color().g, layer.color().b),
        "visible": layer.is_visible(),
        "locked": layer.is_locked(),
        "linetype": linetype_name(layer.linetype()),
        "lineweight": layer.lineweight(),
        "transparency": layer.transparency(),
        "entity_count": entity_count
    })
}

#[derive(Default)]
struct LayerChanges {
    color: Option<Color>,
    visible: Option<bool>,
    locked: Option<bool>,
    linetype: Option<LineType>,
    lineweight: Option<f32>,
    transparency: Option<f32>,
}

impl LayerChanges {
    fn parse(args: &Value) -> Result<Self, String> {
        let mut changes = Self::default();
        if let Some(v) = arg(args, "color") {
            changes.color = Some(parse_color(v)?);
        }
        changes.visible = opt_bool(args, "visible")?;
        changes.locked = opt_bool(args, "locked")?;
        if let Some(v) = arg(args, "linetype") {
            changes.linetype = Some(parse_linetype(v)?);
        }
        if let Some(v) = arg(args, "lineweight") {
            let lw = v
                .as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or_else(|| "lineweight 必须是非负数字".to_string())?;
            changes.lineweight = Some(lw as f32);
        }
        if let Some(v) = arg(args, "transparency") {
            let t = v
                .as_f64()
                .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
                .ok_or_else(|| "transparency 必须在 0 到 1 之间".to_string())?;
            changes.transparency = Some(t as f32);
        }
        Ok(changes)
    }

    fn apply(
        &self,
        tx: &mut cad_core::Transaction<'_>,
        id: LayerId,
    ) -> Result<Vec<&'static str>, DocumentError> {
        self.apply_inner(tx, id, true)
    }

    fn apply_except_color(
        &self,
        tx: &mut cad_core::Transaction<'_>,
        id: LayerId,
    ) -> Result<Vec<&'static str>, DocumentError> {
        self.apply_inner(tx, id, false)
    }

    fn apply_inner(
        &self,
        tx: &mut cad_core::Transaction<'_>,
        id: LayerId,
        include_color: bool,
    ) -> Result<Vec<&'static str>, DocumentError> {
        let mut changed = Vec::new();
        if include_color {
            if let Some(color) = self.color {
                tx.set_layer_color(id, color)?;
                changed.push("color");
            }
        }
        if let Some(visible) = self.visible {
            tx.set_layer_visible(id, visible)?;
            changed.push("visible");
        }
        if let Some(locked) = self.locked {
            tx.set_layer_locked(id, locked)?;
            changed.push("locked");
        }
        if let Some(linetype) = self.linetype {
            tx.set_layer_linetype(id, linetype)?;
            changed.push("linetype");
        }
        if let Some(lineweight) = self.lineweight {
            tx.set_layer_lineweight(id, lineweight)?;
            changed.push("lineweight");
        }
        if let Some(transparency) = self.transparency {
            tx.set_layer_transparency(id, transparency)?;
            changed.push("transparency");
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn created_uuid(result: Value) -> String {
        result["uuid"].as_str().expect("uuid in result").to_string()
    }

    #[test]
    fn create_and_query_entities() {
        let mut state = CadState::new();
        let line = call(
            &mut state,
            "create_line",
            &json!({"x1": 0, "y1": 0, "x2": 10, "y2": 10}),
        )
        .unwrap();
        let circle = call(
            &mut state,
            "create_circle",
            &json!({"cx": 5, "cy": 5, "radius": 2, "color": "#ff0000"}),
        )
        .unwrap();
        assert_eq!(state.doc.entity_count(), 2);
        assert!(state.is_dirty());

        let info = call(&mut state, "get_document_info", &json!({})).unwrap();
        assert_eq!(info["entity_count"], 2);
        assert_eq!(info["dirty"], true);

        let list = call(&mut state, "list_entities", &json!({"type": "circle"})).unwrap();
        assert_eq!(list["total"], 1);
        let uuid = created_uuid(circle);
        assert_eq!(list["entities"][0]["uuid"], uuid.as_str());
        assert_eq!(list["entities"][0]["style"]["color"], "#ff0000");

        let got = call(&mut state, "get_entity", &json!({ "uuid": uuid })).unwrap();
        assert_eq!(got["type"], "circle");

        let line_uuid = created_uuid(line);
        let moved = call(
            &mut state,
            "move_entities",
            &json!({"uuids": [line_uuid], "dx": 5, "dy": 0}),
        )
        .unwrap();
        assert_eq!(moved["moved"], 1);

        let rotated = call(
            &mut state,
            "rotate_entities",
            &json!({"uuids": [uuid], "cx": 0, "cy": 0, "angle_deg": 90}),
        )
        .unwrap();
        assert_eq!(rotated["rotated"], 1);
    }

    #[test]
    fn batch_create_and_delete() {
        let mut state = CadState::new();
        let created = call(
            &mut state,
            "create_entities_batch",
            &json!({
                "items": [
                    {"type": "line", "x1": 0, "y1": 0, "x2": 1, "y2": 0},
                    {"type": "rectangle", "x": 2, "y": 2, "width": 4, "height": 3},
                    {"type": "arc", "cx": 0, "cy": 0, "radius": 5, "start_angle_deg": 0, "end_angle_deg": 90},
                    {"type": "text", "x": 1, "y": 1, "height": 2.5, "content": "hi"},
                    {"type": "polyline", "points": [[0, 0], {"x": 1, "y": 2}], "closed": true},
                    {"type": "ellipse", "cx": 0, "cy": 0, "rx": 4, "ry": 2},
                    {"type": "point", "x": 3, "y": 3},
                    {"type": "spline", "points": [[0, 0], [1, 1], [2, 0]]}
                ]
            }),
        )
        .unwrap();
        assert_eq!(created["created"].as_array().unwrap().len(), 8);
        assert_eq!(state.doc.entity_count(), 8);

        let deleted = call(
            &mut state,
            "delete_entities",
            &json!({ "uuids": [created["created"][0], created["created"][1]] }),
        )
        .unwrap();
        assert_eq!(deleted["deleted"], 2);
        assert_eq!(state.doc.entity_count(), 6);

        let cleared = call(&mut state, "clear_document", &json!({})).unwrap();
        assert_eq!(cleared["deleted"], 6);
        assert_eq!(state.doc.entity_count(), 0);
    }

    #[test]
    fn undo_redo_and_layers() {
        let mut state = CadState::new();
        call(
            &mut state,
            "create_layer",
            &json!({"name": "Walls", "color": "#00ff00", "locked": false}),
        )
        .unwrap();
        call(
            &mut state,
            "create_line",
            &json!({"x1": 0, "y1": 0, "x2": 5, "y2": 0, "layer": "Walls"}),
        )
        .unwrap();
        let layers = call(&mut state, "list_layers", &json!({})).unwrap();
        let walls = layers["layers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Walls")
            .unwrap();
        assert_eq!(walls["color"], "#00ff00");
        assert_eq!(walls["entity_count"], 1);

        let undone = call(&mut state, "undo", &json!({})).unwrap();
        assert_eq!(undone["changed"], true);
        assert_eq!(state.doc.entity_count(), 0);
        let redone = call(&mut state, "redo", &json!({})).unwrap();
        assert_eq!(redone["changed"], true);
        assert_eq!(state.doc.entity_count(), 1);
    }

    #[test]
    fn file_roundtrip_and_dxf_export() {
        let dir = std::env::temp_dir().join(format!("cad-mcp-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let rcad = dir.join("test.rcad");
        let dxf = dir.join("test.dxf");

        let mut state = CadState::new();
        call(
            &mut state,
            "create_line",
            &json!({"x1": 0, "y1": 0, "x2": 3, "y2": 4}),
        )
        .unwrap();
        call(
            &mut state,
            "save_document",
            &json!({"path": rcad.display().to_string()}),
        )
        .unwrap();
        assert!(!state.is_dirty());
        assert_eq!(state.path.as_deref(), Some(rcad.as_path()));

        call(
            &mut state,
            "export_dxf",
            &json!({"path": dxf.display().to_string()}),
        )
        .unwrap();
        assert!(dxf.exists());

        call(&mut state, "new_document", &json!({})).unwrap();
        assert_eq!(state.doc.entity_count(), 0);
        assert!(state.path.is_none());

        call(
            &mut state,
            "open_document",
            &json!({"path": rcad.display().to_string()}),
        )
        .unwrap();
        assert_eq!(state.doc.entity_count(), 1);

        // DXF 导入后不绑定 .dxf 路径，避免保存时覆盖源文件
        call(
            &mut state,
            "open_document",
            &json!({"path": dxf.display().to_string()}),
        )
        .unwrap();
        assert!(state.path.is_none());
        assert_eq!(state.doc.entity_count(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_arguments_are_reported() {
        let mut state = CadState::new();
        assert!(
            call(
                &mut state,
                "create_circle",
                &json!({"cx": 0, "cy": 0, "radius": -1})
            )
            .is_err()
        );
        assert!(call(&mut state, "create_line", &json!({"x1": 0})).is_err());
        assert!(
            call(
                &mut state,
                "create_line",
                &json!({"x1": 0, "y1": 0, "x2": 1, "y2": 1, "layer": "nope"})
            )
            .is_err()
        );
        assert!(call(&mut state, "get_entity", &json!({"uuid": "bad"})).is_err());
        assert!(call(&mut state, "save_document", &json!({})).is_err());
        assert!(call(&mut state, "delete_layer", &json!({"name": "0"})).is_err());
        assert!(call(&mut state, "unknown", &json!({})).is_err());
        assert_eq!(state.doc.entity_count(), 0);
    }
}
