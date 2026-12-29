//! 内置 AI 助手：OpenAI 兼容 Chat Completions + 工具调用。
//!
//! 设计要点：
//! - GUI 进程不引入 tokio：HTTP 请求在普通后台线程中同步执行，通过 channel 回传主线程；
//! - 工具在主线程执行，全部走 `Document::transact`，天然支持撤销/重做；
//! - 只发送文档摘要与工具结果，不把整份图纸塞进上下文；
//! - 删除 / 清空类工具在执行前需要用户确认。

use cad_core::{
    Arc, Circle, Color, Dimension, DimensionKind, DimensionStyle, Document, Ellipse, EntityId,
    EntityStyle, Geometry, LineType, LinearAxis, Point2, Polyline, Segment, Spline, Text,
    Transform2, pt,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc as StdArc, OnceLock};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub(crate) struct AgentConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl AgentConfig {
    pub(crate) fn from_settings() -> Self {
        let s = crate::settings::get();
        if let Some(entry) = s.agent_models.get(s.agent_selected) {
            Self {
                base_url: entry.base_url.clone(),
                api_key: entry.api_key.clone(),
                model: entry.model.clone(),
            }
        } else {
            Self {
                base_url: String::new(),
                api_key: String::new(),
                model: String::new(),
            }
        }
    }
}

pub(crate) const AGENT_SYSTEM_PROMPT: &str = "你是 RustCAD 内置的二维 CAD 助手，通过工具直接操作当前图纸。\n规则：\n1. 坐标单位默认为毫米，世界坐标 X 向右、Y 向上；所有几何都通过工具调用创建或修改。\n2. 不要编造实体 UUID；修改或删除前先用 list_entities / get_entity / get_selection 查询真实 UUID。\n3. 修改图纸前可以先用 get_document_info 了解当前图层和内容。\n4. 需要创建多个图元时，尽量在一条回复中同时发出多个 tool_calls，或使用 create_entities_batch 一次批量创建，避免每个图元单独一轮请求。\n5. delete_entities、delete_layer、clear_document 会触发用户确认；除非用户明确要求，否则不要主动清空或大量删除。\n6. 完成后用简洁中文总结做了什么、涉及哪些实体或图层；不要输出无意义的代码块。";

#[derive(Debug, Clone)]
pub(crate) struct AgentCompletion {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
}

#[derive(Debug)]
pub(crate) enum AgentHttpEvent {
    Activity {
        request_id: u64,
    },
    Delta {
        request_id: u64,
        text: String,
    },
    Done {
        request_id: u64,
        result: Result<AgentCompletion, String>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone)]
pub(crate) struct QueuedToolCall {
    pub call: ToolCall,
}

#[derive(Debug, Clone)]
pub(crate) enum AgentLogKind {
    User,
    Assistant,
    Error,
    Info,
}

#[derive(Debug, Clone)]
pub(crate) struct AgentLogEntry {
    pub kind: AgentLogKind,
    pub text: String,
}

#[derive(Debug)]
pub(crate) struct AgentState {
    pub open: bool,
    pub input: String,
    pub busy: bool,
    pub status: String,
    /// OpenAI `messages` 对话历史（包含 user / assistant / tool 消息）。
    pub messages: Vec<Value>,
    pub log: Vec<AgentLogEntry>,
    pub pending_tools: VecDeque<QueuedToolCall>,
    pub pending_approval: Option<ToolCall>,
    pub tool_rounds: usize,
    /// 流式响应中当前正在生成的内容（显示在日志末尾，完成后进入正式消息）。
    pub streaming_content: String,
    /// 任务在面板未激活时完成，在右侧图标栏显示未读提示点。
    pub unread: bool,
}

impl Default for AgentState {
    fn default() -> Self {
        Self {
            open: false,
            input: String::new(),
            busy: false,
            status: "空闲".to_string(),
            messages: Vec::new(),
            log: Vec::new(),
            pending_tools: VecDeque::new(),
            pending_approval: None,
            tool_rounds: 0,
            streaming_content: String::new(),
            unread: false,
        }
    }
}

impl AgentState {
    pub(crate) fn push_log(&mut self, kind: AgentLogKind, text: impl Into<String>) {
        self.log.push(AgentLogEntry {
            kind,
            text: text.into(),
        });
        if self.log.len() > 600 {
            let excess = self.log.len() - 600;
            self.log.drain(0..excess);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.messages.clear();
        self.log.clear();
        self.pending_tools.clear();
        self.pending_approval = None;
        self.tool_rounds = 0;
        self.streaming_content.clear();
        self.unread = false;
        self.status = "空闲".to_string();
    }
}

/// 工具执行上下文（来自当前 GUI 状态）。
pub(crate) struct ToolContext {
    pub current_layer: cad_core::LayerId,
    pub selected: Vec<Uuid>,
}

fn endpoint_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

fn models_endpoint_url(base: &str) -> Result<String, String> {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Base URL 为空".to_string());
    }
    if base.ends_with("/chat/completions") {
        let root = base.trim_end_matches("/chat/completions");
        return Ok(format!("{root}/models"));
    }
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(format!(
            "Base URL 无效：{base}（需要以 http:// 或 https:// 开头）"
        ));
    }
    Ok(format!("{base}/models"))
}

fn parse_models_response(body: &str) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| {
        format!(
            "解析模型列表失败：{e}；响应片段：{}",
            body.chars().take(300).collect::<String>()
        )
    })?;
    let mut models = Vec::new();
    let mut push = |candidate: Option<&str>| {
        if let Some(name) = candidate {
            let name = name.trim();
            if !name.is_empty() {
                models.push(name.to_string());
            }
        }
    };
    if let Some(items) = value.get("data").and_then(Value::as_array) {
        for item in items {
            push(
                item.get("id")
                    .and_then(Value::as_str)
                    .or_else(|| item.get("name").and_then(Value::as_str)),
            );
        }
    } else if let Some(items) = value.get("models").and_then(Value::as_array) {
        for item in items {
            push(
                item.as_str()
                    .or_else(|| item.get("id").and_then(Value::as_str))
                    .or_else(|| item.get("name").and_then(Value::as_str)),
            );
        }
    } else if let Some(items) = value.as_array() {
        for item in items {
            push(
                item.as_str()
                    .or_else(|| item.get("id").and_then(Value::as_str))
                    .or_else(|| item.get("name").and_then(Value::as_str)),
            );
        }
    }
    models.sort();
    models.dedup();
    if models.is_empty() {
        let snippet: String = body.chars().take(300).collect();
        return Err(format!("接口未返回可用模型：{snippet}"));
    }
    Ok(models)
}

fn fetch_available_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    let url = models_endpoint_url(base_url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(25))
        .build();
    let mut request = agent.get(&url).set("Accept", "application/json");
    if !api_key.trim().is_empty() {
        request = request.set("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    let response = request.call();
    match response {
        Ok(resp) => {
            let body = resp
                .into_string()
                .map_err(|e| format!("读取模型列表失败：{e}"))?;
            parse_models_response(&body)
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            Err(parse_api_error(code, &body))
        }
        Err(error) => Err(format!("查询模型列表失败：{error}")),
    }
}

pub(crate) fn spawn_fetch_models(
    tx: Sender<Result<Vec<String>, String>>,
    base_url: String,
    api_key: String,
    repaint_ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let result = fetch_available_models(&base_url, &api_key);
        let _ = tx.send(result);
        repaint_ctx.request_repaint();
    });
}

fn parse_api_error(status: u16, body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        if let Some(message) = value
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return format!("模型接口错误（HTTP {status}）：{message}");
        }
    }
    let preview: String = body.chars().take(400).collect();
    format!("模型接口错误（HTTP {status}）：{preview}")
}

fn completion_from_response(value: &Value) -> Result<AgentCompletion, String> {
    let message = value
        .pointer("/choices/0/message")
        .ok_or_else(|| format!("模型响应缺少 choices[0].message：{}", value))?;
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, raw) in calls.iter().enumerate() {
            let id = raw
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{index}"));
            let function = raw.get("function").cloned().unwrap_or_else(|| json!({}));
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let arguments = match function.get("arguments") {
                Some(Value::String(text)) => text.clone(),
                Some(other) if !other.is_null() => other.to_string(),
                _ => "{}".to_string(),
            };
            tool_calls.push(ToolCall {
                id,
                name,
                arguments,
            });
        }
    }
    Ok(AgentCompletion {
        content,
        tool_calls,
    })
}

#[derive(Debug, Default)]
struct ToolCallAccum {
    id: String,
    name: String,
    arguments: String,
}

fn validate_config(config: &AgentConfig) -> Result<String, String> {
    if config.model.trim().is_empty() || config.base_url.trim().is_empty() {
        return Err("尚未配置模型：请前往 全局设置 → AI 助手 添加模型。".to_string());
    }
    let url = endpoint_url(&config.base_url);
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!(
            "Base URL 无效：{}（需要以 http:// 或 https:// 开头）",
            config.base_url
        ));
    }
    Ok(url)
}

/// 发起流式 Chat Completions 请求，解析 SSE `data:` 行并累积正文与工具调用。
fn http_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout(Duration::from_secs(300))
            .build()
    })
}

/// 发起流式 Chat Completions 请求，解析 SSE `data:` 行并累积正文与工具调用。
/// 复用全局 `ureq::Agent` 连接池，避免每次工具轮次重新做 TCP/TLS 握手。
fn stream_chat_completion(
    config: &AgentConfig,
    messages: &[Value],
    cancel: &AtomicBool,
    on_activity: &mut dyn FnMut(),
    on_delta: &mut dyn FnMut(&str),
) -> Result<AgentCompletion, String> {
    let url = validate_config(config)?;
    let body = json!({
        "model": config.model.trim(),
        "messages": messages,
        "tools": tool_schemas(),
        "tool_choice": "auto",
        "stream": true,
    });
    let mut request = http_agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .set("Accept", "text/event-stream");
    if !config.api_key.trim().is_empty() {
        request = request.set(
            "Authorization",
            &format!("Bearer {}", config.api_key.trim()),
        );
    }
    let response = request.send_string(&body.to_string());
    let resp = match response {
        Ok(resp) => resp,
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            return Err(parse_api_error(code, &text));
        }
        Err(error) => return Err(format!("请求模型接口失败：{error}")),
    };

    on_activity();
    let mut reader = BufReader::new(resp.into_reader());
    let mut content = String::new();
    let mut calls: BTreeMap<usize, ToolCallAccum> = BTreeMap::new();
    let mut raw_fallback = String::new();
    let mut saw_sse = false;
    let mut line = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("请求已取消".to_string());
        }
        line.clear();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| format!("读取流式响应失败：{e}"))?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(data) = trimmed.strip_prefix("data:") {
            saw_sse = true;
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            if data == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if let Some(error) = chunk.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| error.to_string());
                return Err(format!("模型流式响应错误：{message}"));
            }
            let Some(choices) = chunk.get("choices").and_then(Value::as_array) else {
                continue;
            };
            for choice in choices {
                let Some(delta) = choice.get("delta") else {
                    continue;
                };
                if let Some(text) = delta.get("content").and_then(Value::as_str) {
                    if !text.is_empty() {
                        content.push_str(text);
                        on_delta(text);
                    }
                }
                if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for (position, raw) in tool_calls.iter().enumerate() {
                        let index = raw
                            .get("index")
                            .and_then(Value::as_u64)
                            .map(|v| v as usize)
                            .unwrap_or(position);
                        let acc = calls.entry(index).or_default();
                        if let Some(id) = raw.get("id").and_then(Value::as_str) {
                            if !id.is_empty() {
                                acc.id = id.to_string();
                            }
                        }
                        if let Some(function) = raw.get("function") {
                            if let Some(name) = function.get("name").and_then(Value::as_str) {
                                if !name.is_empty() && acc.name.is_empty() {
                                    acc.name = name.to_string();
                                }
                            }
                            if let Some(arguments) =
                                function.get("arguments").and_then(Value::as_str)
                            {
                                acc.arguments.push_str(arguments);
                            } else if let Some(arguments) =
                                function.get("arguments").filter(|v| v.is_object())
                            {
                                acc.arguments.push_str(&arguments.to_string());
                            }
                        }
                    }
                }
            }
        } else if !saw_sse {
            raw_fallback.push_str(&line);
        }
    }
    if !saw_sse {
        let value: Value = serde_json::from_str(raw_fallback.trim()).map_err(|e| {
            format!(
                "解析模型响应 JSON 失败：{e}；响应片段：{}",
                raw_fallback.chars().take(300).collect::<String>()
            )
        })?;
        return completion_from_response(&value);
    }
    let tool_calls = calls
        .into_values()
        .filter(|acc| !acc.name.is_empty())
        .enumerate()
        .map(|(index, mut acc)| {
            if acc.id.is_empty() {
                acc.id = format!("call_{index}");
            }
            if acc.arguments.trim().is_empty() {
                acc.arguments = "{}".to_string();
            }
            ToolCall {
                id: acc.id,
                name: acc.name,
                arguments: acc.arguments,
            }
        })
        .collect();
    Ok(AgentCompletion {
        content,
        tool_calls,
    })
}

/// 同步调用（用于测试/非流式复用）：忽略增量回调。
#[cfg(test)]
fn call_chat_completion(
    config: &AgentConfig,
    messages: &[Value],
) -> Result<AgentCompletion, String> {
    let cancel = AtomicBool::new(false);
    stream_chat_completion(config, messages, &cancel, &mut || {}, &mut |_| {})
}

/// 在后台线程发起一次流式 Chat Completions 请求，增量与最终结果通过 `tx` 回传。
pub(crate) fn spawn_chat_completion(
    tx: Sender<AgentHttpEvent>,
    request_id: u64,
    config: AgentConfig,
    messages: Vec<Value>,
    cancel: StdArc<AtomicBool>,
    repaint_ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let mut on_activity = || {
            let _ = tx.send(AgentHttpEvent::Activity { request_id });
            repaint_ctx.request_repaint();
        };
        let mut on_delta = |text: &str| {
            let _ = tx.send(AgentHttpEvent::Delta {
                request_id,
                text: text.to_string(),
            });
            repaint_ctx.request_repaint();
        };
        let result =
            stream_chat_completion(&config, &messages, &cancel, &mut on_activity, &mut on_delta);
        let _ = tx.send(AgentHttpEvent::Done { request_id, result });
        repaint_ctx.request_repaint();
    });
}

pub(crate) fn is_destructive_tool(name: &str) -> bool {
    matches!(name, "delete_entities" | "delete_layer" | "clear_document")
}

// ---------- 工具 Schema ----------

fn tool(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters,
        }
    })
}

fn point_pair_schema(description: &str) -> Value {
    json!({
        "type": "array",
        "description": description,
        "items": { "type": "number" },
        "minItems": 2,
        "maxItems": 2
    })
}

fn points_schema(description: &str) -> Value {
    json!({
        "type": "array",
        "description": description,
        "items": point_pair_schema("点坐标 [x, y]"),
        "minItems": 2
    })
}

fn style_properties() -> Value {
    json!({
        "color": {
            "description": "颜色（可选）：#RRGGBB 或 [r,g,b] 或颜色名",
            "oneOf": [
                { "type": "string" },
                { "type": "array", "items": {"type":"number"}, "minItems": 3, "maxItems": 3 }
            ]
        },
        "linetype": { "type": "string", "enum": ["continuous", "dashed", "dashdot", "dotted"], "description": "线型（可选）" },
        "lineweight": { "type": "number", "description": "线宽毫米（可选，例如 0.25 / 0.5）" },
        "transparency": { "type": "number", "description": "透明度 0(不透明)-1(全透明)（可选）" }
    })
}

fn merge_properties(mut extra: Value) -> Value {
    let style = style_properties();
    if let Some(map) = extra.as_object_mut() {
        if let Some(style_map) = style.as_object() {
            for (k, v) in style_map {
                map.insert(k.clone(), v.clone());
            }
        }
    }
    extra
}

pub(crate) fn tool_schemas() -> Value {
    let mut style_props = serde_json::Map::new();
    for (k, v) in style_properties().as_object().unwrap() {
        style_props.insert(k.clone(), v.clone());
    }

    json!([
        tool(
            "get_document_info",
            "获取当前图纸摘要：实体数、图层数、可见范围包围盒、单位、当前图层和当前选中对象数量。",
            json!({"type":"object","properties":{}})
        ),
        tool(
            "get_selection",
            "获取当前在界面上选中的实体详情列表。",
            json!({"type":"object","properties":{}})
        ),
        tool(
            "list_layers",
            "列出所有图层及其颜色、可见性、锁定状态、线型、线宽、透明度和实体数量。",
            json!({"type":"object","properties":{}})
        ),
        tool(
            "create_layer",
            "创建新图层。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "name": {"type":"string","description":"新图层名称"}
                })),
                "required": ["name"]
            })
        ),
        tool(
            "update_layer",
            "修改图层的颜色、可见性、锁定状态、线型、线宽或透明度。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "name": {"type":"string","description":"图层名称"},
                    "visible": {"type":"boolean","description":"是否可见（可选）"},
                    "locked": {"type":"boolean","description":"是否锁定（可选）"}
                })),
                "required": ["name"]
            })
        ),
        tool(
            "delete_layer",
            "删除指定图层（危险操作，需要用户确认；默认图层或被实体引用的图层不能删除）。",
            json!({"type":"object","properties":{"name":{"type":"string","description":"要删除的图层名称"}},"required":["name"]})
        ),
        tool(
            "list_entities",
            "查询实体列表（UUID、类型、图层、关键几何数据）。可用 layer / type 过滤，默认最多返回 30 个（避免上下文过大拖慢后续请求）。",
            json!({
                "type":"object",
                "properties": {
                    "layer": {"type":"string","description":"按图层名过滤（可选）"},
                    "type": {"type":"string","description":"按类型过滤：line/circle/arc/polyline/text/dimension/point/ellipse/spline/leader/table/hatch/image/block（可选）"},
                    "limit": {"type":"integer","description":"返回数量上限，默认 30，最大 200"},
                    "offset": {"type":"integer","description":"跳过数量，默认 0"}
                }
            })
        ),
        tool(
            "get_entity",
            "按 UUID 获取单个实体的完整几何和样式信息。",
            json!({"type":"object","properties":{"uuid":{"type":"string"}},"required":["uuid"]})
        ),
        tool(
            "create_line",
            "绘制一条直线段，坐标为世界坐标（毫米）。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "x1":{"type":"number"},"y1":{"type":"number"},
                    "x2":{"type":"number"},"y2":{"type":"number"}
                })),
                "required":["x1","y1","x2","y2"]
            })
        ),
        tool(
            "create_polyline",
            "绘制多段线。points 为 [[x,y], ...]，可选 closed=true 闭合。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "points": points_schema("多段线顶点坐标列表"),
                    "closed": {"type":"boolean","description":"是否闭合（可选，默认 false）"}
                })),
                "required":["points"]
            })
        ),
        tool(
            "create_rectangle",
            "以左下角 (x, y)、宽 width、高 height 绘制闭合矩形多段线。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "x":{"type":"number"},"y":{"type":"number"},
                    "width":{"type":"number"},"height":{"type":"number"}
                })),
                "required":["x","y","width","height"]
            })
        ),
        tool(
            "create_circle",
            "绘制圆。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "cx":{"type":"number"},"cy":{"type":"number"},"radius":{"type":"number"}
                })),
                "required":["cx","cy","radius"]
            })
        ),
        tool(
            "create_arc",
            "绘制圆弧：圆心 (cx, cy)、半径 radius、起始角 start_angle_deg、终止角 end_angle_deg（角度，逆时针为正，从起始角逆时针扫到终止角）。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "cx":{"type":"number"},"cy":{"type":"number"},"radius":{"type":"number"},
                    "start_angle_deg":{"type":"number"},"end_angle_deg":{"type":"number"}
                })),
                "required":["cx","cy","radius","start_angle_deg","end_angle_deg"]
            })
        ),
        tool(
            "create_ellipse",
            "绘制椭圆：中心 (cx, cy)、半轴 rx / ry、旋转角 rotation_deg（可选，默认 0）。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "cx":{"type":"number"},"cy":{"type":"number"},
                    "rx":{"type":"number"},"ry":{"type":"number"},
                    "rotation_deg":{"type":"number","description":"旋转角（度，可选）"}
                })),
                "required":["cx","cy","rx","ry"]
            })
        ),
        tool(
            "create_point",
            "绘制点实体。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({"x":{"type":"number"},"y":{"type":"number"}})),
                "required":["x","y"]
            })
        ),
        tool(
            "create_text",
            "创建单行文字，position 为文字中心点，height 为字高（毫米）。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "x":{"type":"number"},"y":{"type":"number"},
                    "height":{"type":"number","description":"字高（毫米）"},
                    "content":{"type":"string","description":"文字内容"}
                })),
                "required":["x","y","height","content"]
            })
        ),
        tool(
            "create_spline",
            "绘制通过给定拟合点的样条曲线。",
            json!({
                "type":"object",
                "properties": merge_properties(json!({
                    "points": points_schema("样条拟合点列表"),
                    "closed": {"type":"boolean","description":"是否闭合（可选）"}
                })),
                "required":["points"]
            })
        ),
        tool(
            "create_entities_batch",
            "批量创建多个图元（强烈推荐：一次绘制多条线/多个矩形、圆等时使用，只需一轮请求）。items 中每项是对象，type 可选 line / polyline / rectangle / circle / arc / ellipse / point / text / spline，其余字段与对应 create_* 工具一致；每项还可单独指定 layer/color/linetype/lineweight/transparency。",
            json!({
                "type":"object",
                "properties": {
                    "items": {
                        "type":"array",
                        "description":"要创建的图元数组，最多 200 项",
                        "items": {
                            "type":"object",
                            "properties": {
                                "type": {"type":"string","enum":["line","polyline","rectangle","circle","arc","ellipse","point","text","spline"]}
                            },
                            "required":["type"],
                            "additionalProperties": true
                        }
                    }
                },
                "required":["items"]
            })
        ),
        tool(
            "create_linear_dimension",
            "创建线性/对齐尺寸标注。p1、p2 为被标注点，line_point 为尺寸线经过的点；axis 可选 horizontal / vertical / aligned，缺省时根据 line_point 自动判断。",
            json!({
                "type":"object",
                "properties": {
                    "p1": point_pair_schema("第一点 [x,y]"),
                    "p2": point_pair_schema("第二点 [x,y]"),
                    "line_point": point_pair_schema("尺寸线位置 [x,y]"),
                    "axis": {"type":"string","enum":["horizontal","vertical","aligned"]},
                    "text_height": {"type":"number","description":"标注文字高度（可选，默认 10）"}
                },
                "required":["p1","p2","line_point"]
            })
        ),
        tool(
            "create_radial_dimension",
            "创建半径或直径标注。kind 为 radius 或 diameter，center 为圆心，radius 为半径，angle_deg 为引线方向角（可选，默认 45）。",
            json!({
                "type":"object",
                "properties": {
                    "kind": {"type":"string","enum":["radius","diameter"]},
                    "center": point_pair_schema("圆心 [x,y]"),
                    "radius": {"type":"number"},
                    "angle_deg": {"type":"number","description":"引线角度（度，可选）"}
                },
                "required":["kind","center","radius"]
            })
        ),
        tool(
            "create_angular_dimension",
            "创建角度标注：vertex 为角顶点，p1/p2 为两条边上的点，radius 为标注圆弧半径。",
            json!({
                "type":"object",
                "properties": {
                    "vertex": point_pair_schema("顶点 [x,y]"),
                    "p1": point_pair_schema("第一条边上的点 [x,y]"),
                    "p2": point_pair_schema("第二条边上的点 [x,y]"),
                    "radius": {"type":"number"}
                },
                "required":["vertex","p1","p2","radius"]
            })
        ),
        tool(
            "move_entities",
            "平移指定 UUID 的实体：dx、dy 为偏移量（毫米）。",
            json!({
                "type":"object",
                "properties": {
                    "uuids": {"type":"array","items":{"type":"string"}},
                    "dx": {"type":"number"}, "dy": {"type":"number"}
                },
                "required":["uuids","dx","dy"]
            })
        ),
        tool(
            "copy_entities",
            "复制指定 UUID 的实体并按 (dx, dy) 偏移，返回新实体 UUID。",
            json!({
                "type":"object",
                "properties": {
                    "uuids": {"type":"array","items":{"type":"string"}},
                    "dx": {"type":"number"}, "dy": {"type":"number"}
                },
                "required":["uuids","dx","dy"]
            })
        ),
        tool(
            "rotate_entities",
            "绕基点 (cx, cy) 旋转指定 UUID 的实体，angle_deg 为角度（逆时针为正）。",
            json!({
                "type":"object",
                "properties": {
                    "uuids": {"type":"array","items":{"type":"string"}},
                    "cx": {"type":"number"}, "cy": {"type":"number"},
                    "angle_deg": {"type":"number"}
                },
                "required":["uuids","cx","cy","angle_deg"]
            })
        ),
        tool(
            "scale_entities",
            "以 (cx, cy) 为基点按 factor 等比缩放指定 UUID 的实体。",
            json!({
                "type":"object",
                "properties": {
                    "uuids": {"type":"array","items":{"type":"string"}},
                    "cx": {"type":"number"}, "cy": {"type":"number"},
                    "factor": {"type":"number"}
                },
                "required":["uuids","cx","cy","factor"]
            })
        ),
        tool(
            "update_entity_style",
            "修改实体的颜色、线型、线宽或透明度覆盖。",
            json!({
                "type":"object",
                "properties": {
                    "uuids": {"type":"array","items":{"type":"string"}},
                    "color": style_props.get("color").cloned().unwrap_or(Value::Null),
                    "linetype": style_props.get("linetype").cloned().unwrap_or(Value::Null),
                    "lineweight": style_props.get("lineweight").cloned().unwrap_or(Value::Null),
                    "transparency": style_props.get("transparency").cloned().unwrap_or(Value::Null)
                },
                "required":["uuids"]
            })
        ),
        tool(
            "delete_entities",
            "按 UUID 删除实体（危险操作，需要用户确认）。",
            json!({
                "type":"object",
                "properties":{"uuids":{"type":"array","items":{"type":"string"}}},
                "required":["uuids"]
            })
        ),
        tool(
            "clear_document",
            "删除图纸中所有实体（危险操作，需要用户确认；不影响图层）。",
            json!({"type":"object","properties":{}})
        ),
    ])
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

fn req_point(args: &Value, key: &str) -> Result<Point2, String> {
    let value = arg(args, key).ok_or_else(|| format!("缺少点参数：{key}"))?;
    parse_point_value(value, key)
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

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match arg(args, key) {
        None => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("参数 {key} 必须是布尔值")),
    }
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

fn layer_id_arg(
    doc: &Document,
    ctx: &ToolContext,
    args: &Value,
) -> Result<cad_core::LayerId, String> {
    if let Some(v) = arg(args, "layer") {
        let text = v
            .as_str()
            .ok_or_else(|| "layer 必须是图层名或 UUID".to_string())?;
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
    if doc.layer(ctx.current_layer).is_some() {
        Ok(ctx.current_layer)
    } else {
        Ok(doc.default_layer())
    }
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
        Geometry::Leader(l) => {
            json!({"type":"leader","points":points_json(&l.points),"text":l.text})
        }
        Geometry::Table(t) => {
            json!({"type":"table","rows":t.rows,"cols":t.cols,"origin":point_json(t.origin),"rotation_deg":round_num(t.rotation.to_degrees())})
        }
        Geometry::Hatch(h) => {
            json!({"type":"hatch","angle_deg":round_num(h.angle.to_degrees()),"spacing":round_num(h.spacing),"double":h.double})
        }
        Geometry::Image(im) => {
            json!({"type":"image","path":im.path,"insertion":point_json(im.insertion),"width":round_num(im.width),"height":round_num(im.height)})
        }
        Geometry::Block(b) => json!({"type":"block","block_uuid":b.block.to_string()}),
        Geometry::Dimension(d) => dimension_json(d),
    }
}

fn dimension_json(d: &Dimension) -> Value {
    let kind = match &d.kind {
        DimensionKind::Linear {
            p1,
            p2,
            line_point,
            axis,
        } => json!({
            "kind":"linear","p1":point_json(*p1),"p2":point_json(*p2),
            "line_point":point_json(*line_point),
            "axis": match axis { LinearAxis::Horizontal => "horizontal", LinearAxis::Vertical => "vertical", LinearAxis::Aligned => "aligned" }
        }),
        DimensionKind::Angular {
            vertex,
            p1,
            p2,
            radius,
        } => json!({
            "kind":"angular","vertex":point_json(*vertex),"p1":point_json(*p1),"p2":point_json(*p2),"radius":round_num(*radius)
        }),
        DimensionKind::Radial {
            center,
            radius,
            angle,
        } => json!({
            "kind":"radius","center":point_json(*center),"radius":round_num(*radius),"angle_deg":round_num(angle.to_degrees())
        }),
        DimensionKind::Diameter {
            center,
            radius,
            angle,
        } => json!({
            "kind":"diameter","center":point_json(*center),"radius":round_num(*radius),"angle_deg":round_num(angle.to_degrees())
        }),
        DimensionKind::ArcLength {
            center,
            radius,
            start_angle,
            sweep_angle,
            dim_radius,
        } => json!({
            "kind":"arc_length","center":point_json(*center),"radius":round_num(*radius),
            "start_angle_deg":round_num(start_angle.to_degrees()),"sweep_angle_deg":round_num(sweep_angle.to_degrees()),
            "dim_radius":round_num(*dim_radius)
        }),
        DimensionKind::Ordinate {
            point,
            leader_point,
            axis,
        } => json!({
            "kind":"ordinate","point":point_json(*point),"leader_point":point_json(*leader_point),
            "axis": match axis { cad_core::OrdinateAxis::X => "x", cad_core::OrdinateAxis::Y => "y" }
        }),
    };
    json!({"type":"dimension","detail":kind,"style":{"text_height":round_num(d.style.text_height),"decimal_places":d.style.decimal_places}})
}

fn entity_json(doc: &Document, entity: &cad_core::Entity) -> Value {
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

fn add_geometry_tool(
    doc: &mut Document,
    ctx: &ToolContext,
    args: &Value,
    geometry: Geometry,
) -> Result<Value, String> {
    let layer = layer_id_arg(doc, ctx, args)?;
    let style = parse_style(args, EntityStyle::BY_LAYER)?;
    let id = doc
        .transact(|tx| {
            let id = tx.add_entity(geometry, layer)?;
            if !style.is_by_layer() {
                tx.set_entity_style(id, style)?;
            }
            Ok(id)
        })
        .map_err(|e| format!("创建实体失败：{e}"))?;
    let uuid = doc
        .entity(id)
        .map(|e| e.persistent_id().to_string())
        .unwrap_or_default();
    let layer_name = doc
        .layer(layer)
        .map(|l| l.name().to_string())
        .unwrap_or_default();
    Ok(json!({"ok":true,"uuid":uuid,"layer":layer_name}))
}

fn layer_json(doc: &Document, id: cad_core::LayerId, layer: &cad_core::Layer) -> Value {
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
        id: cad_core::LayerId,
    ) -> Result<Vec<&'static str>, cad_core::DocumentError> {
        let mut changed = Vec::new();
        if let Some(color) = self.color {
            tx.set_layer_color(id, color)?;
            changed.push("color");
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

fn parse_dimension_style(args: &Value) -> Result<DimensionStyle, String> {
    let mut style = DimensionStyle::default();
    if let Some(v) = arg(args, "text_height") {
        let h = v
            .as_f64()
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| "text_height 必须是正数".to_string())?;
        style.text_height = h;
    }
    Ok(style)
}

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

/// 执行单个工具调用；返回给模型的 JSON 结果。
pub(crate) fn execute_tool(
    doc: &mut Document,
    ctx: &ToolContext,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "get_document_info" => {
            let mut bounds: Option<cad_core::Aabb> = None;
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
            let current_layer = doc
                .layer(ctx.current_layer)
                .map(|l| l.name().to_string())
                .unwrap_or_else(|| "0".to_string());
            let selected = ctx
                .selected
                .iter()
                .filter_map(|uuid| doc.entity_by_uuid(*uuid))
                .filter_map(|id| doc.entity(id).map(|e| entity_json(doc, e)))
                .collect::<Vec<_>>();
            Ok(json!({
                "revision": doc.revision().value(),
                "entity_count": doc.entity_count(),
                "visible_entity_count": visible_entities,
                "layer_count": doc.layer_count(),
                "block_count": doc.block_count(),
                "units": format!("{:?}", units.unit),
                "decimals": units.decimals,
                "current_layer": current_layer,
                "selected_count": selected.len(),
                "selected": if selected.len() <= 20 { Value::Array(selected) } else { json!({"truncated":true,"count":selected.len()}) },
                "bounds": bounds.map(|b| json!({"min":point_json(b.min),"max":point_json(b.max)}))
            }))
        }
        "get_selection" => {
            let mut out = Vec::new();
            for uuid in &ctx.selected {
                let Some(id) = doc.entity_by_uuid(*uuid) else {
                    continue;
                };
                let Some(entity) = doc.entity(id) else {
                    continue;
                };
                out.push(entity_json(doc, entity));
            }
            Ok(json!({"count": out.len(), "entities": out}))
        }
        "list_layers" => {
            let layers: Vec<Value> = doc.layers().map(|(id, l)| layer_json(doc, id, l)).collect();
            Ok(json!({"layers": layers}))
        }
        "create_layer" => {
            let name = req_str(args, "name")?.trim().to_string();
            let color = match arg(args, "color") {
                Some(v) => parse_color(v)?,
                None => Color::rgb(200, 200, 200),
            };
            let changes = LayerChanges::parse(args)?;
            let id = doc
                .transact(|tx| {
                    let id = tx.add_layer(name.clone(), color)?;
                    changes.apply(tx, id)?;
                    Ok(id)
                })
                .map_err(|e| format!("创建图层失败：{e}"))?;
            let uuid = doc
                .layer(id)
                .map(|l| l.persistent_id().to_string())
                .unwrap_or_default();
            Ok(json!({"ok":true,"uuid":uuid,"name":name}))
        }
        "update_layer" => {
            let name = req_str(args, "name")?;
            let id = doc
                .layer_by_name(name)
                .ok_or_else(|| format!("找不到图层：{name}"))?;
            let changes = LayerChanges::parse(args)?;
            let changed = doc
                .transact(|tx| changes.apply(tx, id))
                .map_err(|e| format!("更新图层失败：{e}"))?;
            Ok(json!({"ok":true,"name":name,"changed":changed}))
        }
        "delete_layer" => {
            let name = req_str(args, "name")?;
            let id = doc
                .layer_by_name(name)
                .ok_or_else(|| format!("找不到图层：{name}"))?;
            doc.transact(|tx| tx.remove_layer(id))
                .map_err(|e| format!("删除图层失败：{e}"))?;
            Ok(json!({"ok":true,"deleted_layer":name}))
        }
        "list_entities" => {
            let filter_layer = match arg(args, "layer") {
                Some(v) => {
                    let name = v.as_str().ok_or_else(|| "layer 必须是字符串".to_string())?;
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
            for (_id, entity) in doc.entities() {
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
        "get_entity" => {
            let uuid =
                Uuid::parse_str(req_str(args, "uuid")?).map_err(|_| "uuid 格式非法".to_string())?;
            let id = doc
                .entity_by_uuid(uuid)
                .ok_or_else(|| format!("找不到实体：{uuid}"))?;
            let entity = doc.entity(id).ok_or_else(|| "实体不存在".to_string())?;
            Ok(entity_json(doc, entity))
        }
        "create_line" => {
            let geom = build_primitive("line", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_polyline" => {
            let geom = build_primitive("polyline", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_rectangle" => {
            let geom = build_primitive("rectangle", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_circle" => {
            let geom = build_primitive("circle", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_arc" => {
            let geom = build_primitive("arc", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_ellipse" => {
            let geom = build_primitive("ellipse", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_point" => {
            let geom = build_primitive("point", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_text" => {
            let geom = build_primitive("text", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_spline" => {
            let geom = build_primitive("spline", args)?;
            add_geometry_tool(doc, ctx, args, geom)
        }
        "create_entities_batch" => {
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
                let geometry =
                    build_primitive(kind, item).map_err(|e| format!("items[{index}]: {e}"))?;
                let layer =
                    layer_id_arg(doc, ctx, item).map_err(|e| format!("items[{index}]: {e}"))?;
                let style = parse_style(item, EntityStyle::BY_LAYER)
                    .map_err(|e| format!("items[{index}]: {e}"))?;
                prepared.push((geometry, layer, style));
            }
            let new_ids = doc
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
                .filter_map(|id| doc.entity(*id).map(|e| e.persistent_id().to_string()))
                .collect();
            Ok(json!({"ok":true,"count":uuids.len(),"created":uuids}))
        }
        "create_linear_dimension" => {
            let p1 = req_point(args, "p1")?;
            let p2 = req_point(args, "p2")?;
            let line_point = req_point(args, "line_point")?;
            let axis = match arg(args, "axis").and_then(Value::as_str) {
                Some("horizontal") => LinearAxis::Horizontal,
                Some("vertical") => LinearAxis::Vertical,
                Some("aligned") => LinearAxis::Aligned,
                None => {
                    let mid = pt((p1.x + p2.x) * 0.5, (p1.y + p2.y) * 0.5);
                    if (line_point.y - mid.y).abs() >= (line_point.x - mid.x).abs() {
                        LinearAxis::Horizontal
                    } else {
                        LinearAxis::Vertical
                    }
                }
                Some(other) => return Err(format!("未知 axis：{other}")),
            };
            let dim = Dimension {
                kind: DimensionKind::Linear {
                    p1,
                    p2,
                    line_point,
                    axis,
                },
                style: parse_dimension_style(args)?,
                associations: Vec::new(),
            };
            add_geometry_tool(doc, ctx, args, Geometry::Dimension(dim))
        }
        "create_radial_dimension" => {
            let kind = req_str(args, "kind")?;
            let center = req_point(args, "center")?;
            let radius = req_f64(args, "radius")?;
            let angle = opt_f64(args, "angle_deg")?.unwrap_or(45.0).to_radians();
            let kind = match kind {
                "radius" => DimensionKind::Radial {
                    center,
                    radius,
                    angle,
                },
                "diameter" => DimensionKind::Diameter {
                    center,
                    radius,
                    angle,
                },
                other => return Err(format!("kind 必须是 radius 或 diameter，收到 {other}")),
            };
            let dim = Dimension {
                kind,
                style: parse_dimension_style(args)?,
                associations: Vec::new(),
            };
            add_geometry_tool(doc, ctx, args, Geometry::Dimension(dim))
        }
        "create_angular_dimension" => {
            let vertex = req_point(args, "vertex")?;
            let p1 = req_point(args, "p1")?;
            let p2 = req_point(args, "p2")?;
            let radius = req_f64(args, "radius")?;
            if radius <= 0.0 {
                return Err("radius 必须大于 0".to_string());
            }
            let dim = Dimension {
                kind: DimensionKind::Angular {
                    vertex,
                    p1,
                    p2,
                    radius,
                },
                style: parse_dimension_style(args)?,
                associations: Vec::new(),
            };
            add_geometry_tool(doc, ctx, args, Geometry::Dimension(dim))
        }
        "move_entities" => {
            let ids = entity_ids_arg(doc, args)?;
            let dx = req_f64(args, "dx")?;
            let dy = req_f64(args, "dy")?;
            let transform = Transform2::translation(cad_core::Vector2::new(dx, dy));
            doc.transact(|tx| {
                for &id in &ids {
                    tx.transform_entity(id, &transform)?;
                }
                Ok(ids.len())
            })
            .map_err(|e| format!("移动失败：{e}"))?;
            Ok(json!({"ok":true,"moved":ids.len()}))
        }
        "copy_entities" => {
            let ids = entity_ids_arg(doc, args)?;
            let dx = req_f64(args, "dx")?;
            let dy = req_f64(args, "dy")?;
            let transform = Transform2::translation(cad_core::Vector2::new(dx, dy));
            let sources: Vec<(Geometry, cad_core::LayerId, EntityStyle)> = ids
                .iter()
                .filter_map(|id| {
                    doc.entity(*id)
                        .map(|e| (e.geometry().clone(), e.layer(), e.style()))
                })
                .collect();
            let new_ids = doc
                .transact(|tx| {
                    let mut created = Vec::new();
                    for (geometry, layer, style) in &sources {
                        let Some(new_geometry) = geometry.try_transformed(&transform) else {
                            return Err(cad_core::DocumentError::InvalidTransform);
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
                .filter_map(|id| doc.entity(*id).map(|e| e.persistent_id().to_string()))
                .collect();
            Ok(json!({"ok":true,"created":uuids}))
        }
        "rotate_entities" => {
            let ids = entity_ids_arg(doc, args)?;
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let angle = req_f64(args, "angle_deg")?.to_radians();
            let transform = Transform2::rotation_about(center, angle);
            doc.transact(|tx| {
                for &id in &ids {
                    tx.transform_entity(id, &transform)?;
                }
                Ok(ids.len())
            })
            .map_err(|e| format!("旋转失败：{e}"))?;
            Ok(json!({"ok":true,"rotated":ids.len()}))
        }
        "scale_entities" => {
            let ids = entity_ids_arg(doc, args)?;
            let center = pt(req_f64(args, "cx")?, req_f64(args, "cy")?);
            let factor = req_f64(args, "factor")?;
            if factor <= 0.0 {
                return Err("factor 必须大于 0".to_string());
            }
            let transform = Transform2::scaling_about(center, factor, factor);
            doc.transact(|tx| {
                for &id in &ids {
                    tx.transform_entity(id, &transform)?;
                }
                Ok(ids.len())
            })
            .map_err(|e| format!("缩放失败：{e}"))?;
            Ok(json!({"ok":true,"scaled":ids.len()}))
        }
        "update_entity_style" => {
            let ids = entity_ids_arg(doc, args)?;
            let patch = parse_style(args, EntityStyle::BY_LAYER)?;
            let before_styles: Vec<(EntityId, EntityStyle)> = ids
                .iter()
                .filter_map(|id| doc.entity(*id).map(|e| (*id, e.style())))
                .collect();
            let updated = before_styles.len();
            doc.transact(|tx| {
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
            Ok(json!({"ok":true,"updated":updated}))
        }
        "delete_entities" => {
            let ids = entity_ids_arg(doc, args)?;
            let removed = doc
                .transact(|tx| {
                    let mut count = 0usize;
                    for &id in &ids {
                        tx.remove_entity(id)?;
                        count += 1;
                    }
                    Ok(count)
                })
                .map_err(|e| format!("删除失败：{e}"))?;
            Ok(json!({"ok":true,"deleted":removed}))
        }
        "clear_document" => {
            let ids: Vec<EntityId> = doc.entities().map(|(id, _)| id).collect();
            let count = ids.len();
            doc.transact(|tx| {
                for id in &ids {
                    tx.remove_entity(*id)?;
                }
                Ok(count)
            })
            .map_err(|e| format!("清空失败：{e}"))?;
            Ok(json!({"ok":true,"deleted":count}))
        }
        other => Err(format!("未知工具：{other}")),
    }
}

// ---------- CadApp 内置 Agent 状态机与界面 ----------

use eframe::egui::{self, FontId, Stroke, pos2, vec2};

fn agent_approval_summary(call: &ToolCall) -> String {
    let args: Value = serde_json::from_str(call.arguments.trim()).unwrap_or(Value::Null);
    match call.name.as_str() {
        "delete_entities" => {
            let count = args
                .get("uuids")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            format!("删除 {count} 个实体")
        }
        "delete_layer" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("删除图层「{name}」"))
            .unwrap_or_else(|| "删除图层".to_string()),
        "clear_document" => "清空当前图纸中的所有实体".to_string(),
        _ => "执行敏感操作".to_string(),
    }
}

pub(crate) fn agent_section_header(ui: &mut egui::Ui, title: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, crate::settings::panel2());
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0_f32, crate::settings::line_soft()),
    );
    ui.painter().text(
        pos2(rect.left() + 11.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(10.5),
        crate::settings::text_hi(),
    );
}

impl crate::CadApp {
    fn agent_config(&self) -> AgentConfig {
        AgentConfig::from_settings()
    }

    pub(crate) fn poll_model_fetch(&mut self, ctx: &egui::Context) {
        loop {
            match self.model_fetch_rx.try_recv() {
                Ok(Ok(models)) => {
                    self.fetched_models = models;
                    self.model_fetch_pending = false;
                    self.model_fetch_error = None;
                    ctx.request_repaint();
                }
                Ok(Err(error)) => {
                    self.model_fetch_pending = false;
                    self.model_fetch_error = Some(error);
                    ctx.request_repaint();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
    }

    pub(crate) fn start_model_fetch(&mut self, ctx: &egui::Context, base_url: &str, api_key: &str) {
        if self.model_fetch_pending {
            return;
        }
        let base_url = base_url.trim().to_string();
        let api_key = api_key.trim().to_string();
        if base_url.is_empty() {
            self.model_fetch_error = Some("请先填写 Base URL".to_string());
            return;
        }
        self.model_fetch_pending = true;
        self.model_fetch_error = None;
        self.fetched_models.clear();
        spawn_fetch_models(self.model_fetch_tx.clone(), base_url, api_key, ctx.clone());
        ctx.request_repaint();
    }

    pub(crate) fn poll_agent(&mut self, ctx: &egui::Context) {
        self.poll_model_fetch(ctx);
        let mut received_any = false;
        loop {
            match self.agent_rx.try_recv() {
                Ok(event) => {
                    received_any = true;
                    self.handle_agent_event(ctx, event);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
        if received_any {
            ctx.request_repaint();
        }
        if self.agent_active_request.is_some()
            || self.agent.busy
            || self.agent.pending_approval.is_some()
            || self.model_fetch_pending
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn notify_agent_finished(&mut self, ctx: &egui::Context, message: &str) {
        self.agent.busy = false;
        self.agent.status = message.to_string();
        self.agent.push_log(AgentLogKind::Info, message);
        if !self.agent.open || !self.right_panel_open {
            self.agent.unread = true;
        }
        ctx.request_repaint();
    }

    fn handle_agent_event(&mut self, ctx: &egui::Context, event: AgentHttpEvent) {
        match event {
            AgentHttpEvent::Activity { request_id } => {
                if self.agent_active_request == Some(request_id) {
                    if self.agent.streaming_content.is_empty() {
                        self.agent.status = "正在生成回答…".to_string();
                    }
                    ctx.request_repaint();
                }
            }
            AgentHttpEvent::Delta { request_id, text } => {
                if self.agent_active_request != Some(request_id) {
                    return;
                }
                if !text.is_empty() {
                    self.agent.streaming_content.push_str(&text);
                    self.agent.status = "正在生成回答…".to_string();
                }
            }
            AgentHttpEvent::Done { request_id, result } => {
                self.handle_agent_done(ctx, request_id, result);
            }
        }
    }

    fn append_agent_tool_message(&mut self, call: &ToolCall, content: String) {
        let content = if content.chars().count() > 20_000 {
            format!(
                "{}…（结果过长，已截断；请使用更小的 limit 或更精确的查询）",
                content.chars().take(20_000).collect::<String>()
            )
        } else {
            content
        };
        self.agent.messages.push(json!({
            "role": "tool",
            "tool_call_id": call.id,
            "content": content,
        }));
    }

    fn submit_agent_message(&mut self, ctx: &egui::Context, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() || self.agent.busy {
            return;
        }
        let config = self.agent_config();
        if config.api_key.trim().is_empty() || config.model.trim().is_empty() {
            self.agent.push_log(
                AgentLogKind::Error,
                "尚未配置模型接口：请在 全局设置 → AI 助手 中填写 Base URL、模型和 API Key。",
            );
            self.agent.status = "未配置模型".to_string();
            return;
        }
        // 控制上下文大小：只保留最近 8 轮用户消息及其工具往返
        let user_indices: Vec<usize> = self
            .agent
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.get("role").and_then(Value::as_str) == Some("user"))
            .map(|(i, _)| i)
            .collect();
        if user_indices.len() >= 8 {
            let cut = user_indices[user_indices.len() - 7];
            let start = usize::from(
                self.agent
                    .messages
                    .first()
                    .and_then(|m| m.get("role"))
                    .and_then(Value::as_str)
                    == Some("system"),
            );
            if cut > start {
                self.agent.messages.drain(start..cut);
            }
        }
        self.agent.pending_tools.clear();
        self.agent.pending_approval = None;
        self.agent.tool_rounds = 0;
        self.agent.streaming_content.clear();
        if self.agent.messages.is_empty() {
            self.agent
                .messages
                .push(json!({"role": "system", "content": AGENT_SYSTEM_PROMPT}));
        }
        self.agent
            .messages
            .push(json!({"role": "user", "content": trimmed}));
        self.agent.push_log(AgentLogKind::User, trimmed);
        self.agent.input.clear();
        self.agent.busy = true;
        self.agent.status = "正在思考…".to_string();
        self.start_agent_request(ctx);
    }

    fn start_agent_request(&mut self, ctx: &egui::Context) {
        let config = self.agent_config();
        if let Some(old_cancel) = self.agent_cancel.take() {
            old_cancel.store(true, Ordering::Relaxed);
        }
        self.agent_next_request = self.agent_next_request.wrapping_add(1);
        let request_id = self.agent_next_request;
        self.agent_active_request = Some(request_id);
        self.agent.busy = true;
        self.agent.streaming_content.clear();
        self.agent.status = "正在思考…".to_string();
        let cancel = StdArc::new(AtomicBool::new(false));
        self.agent_cancel = Some(cancel.clone());
        spawn_chat_completion(
            self.agent_tx.clone(),
            request_id,
            config,
            self.agent.messages.clone(),
            cancel,
            ctx.clone(),
        );
        ctx.request_repaint();
    }

    fn handle_agent_done(
        &mut self,
        ctx: &egui::Context,
        request_id: u64,
        result: Result<AgentCompletion, String>,
    ) {
        if self.agent_active_request != Some(request_id) {
            return;
        }
        self.agent_active_request = None;
        self.agent_cancel = None;
        let streamed = std::mem::take(&mut self.agent.streaming_content);
        let had_stream_log = !streamed.trim().is_empty();
        let completion = match result {
            Ok(completion) => completion,
            Err(error) => {
                self.agent.push_log(AgentLogKind::Error, error);
                self.notify_agent_finished(ctx, "任务失败，请查看错误信息");
                return;
            }
        };
        let mut content = completion.content.trim().to_string();
        if content.is_empty() {
            content = streamed.trim().to_string();
        }

        if completion.tool_calls.is_empty() {
            if !content.is_empty() {
                if !had_stream_log {
                    self.agent.push_log(AgentLogKind::Assistant, &content);
                }
                self.agent
                    .messages
                    .push(json!({"role": "assistant", "content": content}));
            } else {
                self.agent.push_log(
                    AgentLogKind::Info,
                    "模型返回了空内容（可能是模型不支持工具调用或参数被拒绝）",
                );
            }
            self.notify_agent_finished(ctx, "任务已完成");
            return;
        }

        self.agent.tool_rounds = self.agent.tool_rounds.wrapping_add(1);

        let mut sanitized_calls = Vec::new();
        let mut queued = VecDeque::new();
        for (index, call) in completion.tool_calls.into_iter().enumerate() {
            let mut id = call.id;
            if id.is_empty() {
                id = format!("call_{}_{}", self.agent.tool_rounds, index);
            }
            let arguments = if call.arguments.trim().is_empty() {
                "{}".to_string()
            } else {
                call.arguments
            };
            sanitized_calls.push(json!({
                "id": id,
                "type": "function",
                "function": {"name": call.name, "arguments": arguments}
            }));
            queued.push_back(QueuedToolCall {
                call: ToolCall {
                    id,
                    name: call.name,
                    arguments,
                },
            });
        }
        let assistant_content = if content.is_empty() {
            Value::Null
        } else {
            Value::String(content.clone())
        };
        if !content.is_empty() && !had_stream_log {
            self.agent.push_log(AgentLogKind::Assistant, &content);
        }
        self.agent.messages.push(json!({
            "role": "assistant",
            "content": assistant_content,
            "tool_calls": sanitized_calls,
        }));
        self.agent.pending_tools = queued;
        self.agent.status = "正在处理图纸…".to_string();
        self.process_pending_agent_tools(ctx);
    }

    fn execute_agent_tool(&mut self, call: &ToolCall) -> String {
        let args: Value = if call.arguments.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str::<Value>(&call.arguments) {
                Ok(value) => value,
                Err(error) => {
                    return json!({"error": format!("工具参数不是合法 JSON：{error}")}).to_string();
                }
            }
        };
        if !args.is_object() {
            return json!({"error": "工具参数必须是 JSON 对象"}).to_string();
        }
        let selected: Vec<Uuid> = self
            .selection
            .iter()
            .filter_map(|id| self.doc.entity(*id).map(|e| e.persistent_id()))
            .collect();
        let ctx = ToolContext {
            current_layer: self.current_layer,
            selected,
        };
        let result = execute_tool(&mut self.doc, &ctx, &call.name, &args);
        if result.is_ok() {
            self.prune_selection();
            self.ensure_current_layer();
            self.status = "AI 已更新图纸".to_string();
        }
        match result {
            Ok(value) => value.to_string(),
            Err(error) => json!({"error": error}).to_string(),
        }
    }

    fn process_pending_agent_tools(&mut self, ctx: &egui::Context) {
        loop {
            if self.agent.pending_approval.is_some() {
                return;
            }
            let Some(item) = self.agent.pending_tools.pop_front() else {
                // 所有工具结果已追加，发起下一轮模型请求
                self.start_agent_request(ctx);
                return;
            };
            if is_destructive_tool(&item.call.name) {
                self.agent.pending_approval = Some(item.call);
                self.agent.status = "等待确认操作".to_string();
                return;
            }
            let call = item.call;
            self.agent.status = "正在处理图纸…".to_string();
            let result = self.execute_agent_tool(&call);
            self.append_agent_tool_message(&call, result);
        }
    }

    fn approve_pending_agent_tool(&mut self, ctx: &egui::Context, allow: bool) {
        let Some(call) = self.agent.pending_approval.take() else {
            return;
        };
        if allow {
            let result = self.execute_agent_tool(&call);
            self.append_agent_tool_message(&call, result);
        } else {
            self.agent.push_log(AgentLogKind::Info, "已取消本次操作");
            let result =
                json!({"error": "用户拒绝执行该敏感操作，请换一种方式或先询问用户。"}).to_string();
            self.append_agent_tool_message(&call, result);
        }
        self.agent.status = "正在处理图纸…".to_string();
        self.process_pending_agent_tools(ctx);
    }

    /// 在右侧停靠面板内绘制 AI 助手（与「特性」共用侧边栏，不做弹窗）。
    pub(crate) fn ui_agent_panel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.agent.unread = false;
        let mut send_clicked = false;
        let mut stop_clicked = false;
        let mut approve_action: Option<bool> = None;
        let config = self.agent_config();
        let config_ready = !config.base_url.trim().is_empty() && !config.model.trim().is_empty();

        if !config_ready {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(11, 2))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "尚未配置模型：点击面板右上角齿轮图标，填写 Base URL、模型和 API Key。",
                            )
                            .size(10.5)
                            .color(crate::settings::warn_color()),
                        )
                        .wrap(),
                    );
                });
        }

        egui::TopBottomPanel::bottom("agent_input_dock")
            .resizable(false)
            .frame(egui::Frame::NONE.fill(crate::settings::panel_bg()))
            .show_inside(ui, |ui| {
                if let Some(call) = self.agent.pending_approval.clone() {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            egui::Frame::NONE
                                .fill(crate::settings::panel2())
                                .stroke(Stroke::new(1.0_f32, crate::settings::warn_color()))
                                .corner_radius(3)
                                .inner_margin(egui::Margin::symmetric(9, 7))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("AI 请求执行以下操作，请确认：")
                                            .size(10.5)
                                            .strong()
                                            .color(crate::settings::warn_color()),
                                    );
                                    ui.label(
                                        egui::RichText::new(agent_approval_summary(&call))
                                            .size(11.0)
                                            .color(crate::settings::text_hi()),
                                    );
                                    ui.label(
                                        egui::RichText::new("确认后可通过撤销恢复")
                                            .size(9.5)
                                            .color(crate::settings::text_dim()),
                                    );
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("允许执行")
                                                        .size(11.0)
                                                        .color(crate::settings::text_hi()),
                                                )
                                                .fill(crate::settings::accent_dim()),
                                            )
                                            .clicked()
                                        {
                                            approve_action = Some(true);
                                        }
                                        if ui.button("拒绝").clicked() {
                                            approve_action = Some(false);
                                        }
                                    });
                                });
                        });
                }

                agent_section_header(ui, "输入");
                ui.add_space(6.0);
                let st = crate::settings::get();
                let models = st.agent_models.clone();
                let mut selected_index = if models.is_empty() {
                    0
                } else {
                    st.agent_selected.min(models.len() - 1)
                };
                let selected_text = models
                    .get(selected_index)
                    .map(|entry| entry.model.clone())
                    .unwrap_or_else(|| "未配置模型".to_string());
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("模型")
                                .size(10.0)
                                .color(crate::settings::text_dim()),
                        );
                        ui.add_space(3.0);
                        ui.add_enabled_ui(!self.agent.busy, |ui| {
                            ui.scope(|ui| {
                                ui.spacing_mut().interact_size.y = 26.0;
                                ui.spacing_mut().button_padding = vec2(8.0, 4.0);
                                ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                    crate::settings::bg_input();
                                ui.visuals_mut().widgets.inactive.bg_fill =
                                    crate::settings::bg_input();
                                ui.visuals_mut().widgets.inactive.bg_stroke =
                                    Stroke::new(1.0_f32, crate::settings::line_soft());
                                ui.visuals_mut().widgets.hovered.weak_bg_fill =
                                    crate::settings::panel2();
                                ui.visuals_mut().widgets.hovered.bg_fill =
                                    crate::settings::panel2();
                                ui.visuals_mut().widgets.hovered.bg_stroke =
                                    Stroke::new(1.0_f32, crate::settings::border());
                                ui.visuals_mut().widgets.open.weak_bg_fill =
                                    crate::settings::bg_input();
                                ui.visuals_mut().widgets.open.bg_fill = crate::settings::bg_input();
                                ui.visuals_mut().widgets.open.bg_stroke =
                                    Stroke::new(1.0_f32, crate::settings::border());
                                let combo_width = ui.available_width().max(120.0);
                                egui::ComboBox::from_id_salt("agent_model_select")
                                    .selected_text(
                                        egui::RichText::new(selected_text.clone())
                                            .size(11.0)
                                            .color(if models.is_empty() {
                                                crate::settings::text_dim()
                                            } else {
                                                crate::settings::text_primary()
                                            }),
                                    )
                                    .width(combo_width)
                                    .show_ui(ui, |ui| {
                                        if models.is_empty() {
                                            ui.label(
                                                egui::RichText::new("请先在设置中添加模型")
                                                    .size(11.0)
                                                    .color(crate::settings::text_dim()),
                                            );
                                        }
                                        for (index, entry) in models.iter().enumerate() {
                                            let _ = ui.selectable_value(
                                                &mut selected_index,
                                                index,
                                                &entry.model,
                                            );
                                        }
                                    });
                            });
                        });
                    });
                if !models.is_empty() && selected_index != st.agent_selected {
                    let mut updated = st;
                    updated.agent_selected = selected_index;
                    crate::settings::store(updated);
                }
                ui.add_space(4.0);
                let send_shortcut =
                    ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                let input_enabled = !self.agent.busy && self.agent.pending_approval.is_none();
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 0))
                    .show(ui, |ui| {
                        egui::Frame::NONE
                            .fill(crate::settings::bg_input())
                            .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
                            .corner_radius(3)
                            .inner_margin(egui::Margin::symmetric(7, 5))
                            .show(ui, |ui| {
                                ui.add_enabled(
                                    input_enabled,
                                    egui::TextEdit::multiline(&mut self.agent.input)
                                        .id(egui::Id::new("agent_input"))
                                        .frame(false)
                                        .desired_rows(4)
                                        .desired_width(f32::INFINITY)
                                        .font(FontId::proportional(11.0))
                                        .text_color(crate::settings::text_primary())
                                        .hint_text(
                                            egui::RichText::new(
                                                "输入任务，例如：画一个 100×60 的矩形并标出尺寸…",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_dim()),
                                        ),
                                );
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let can_send = input_enabled && !self.agent.input.trim().is_empty();
                            let send_button = egui::Button::new(
                                egui::RichText::new("发送").size(11.0).color(if can_send {
                                    crate::settings::text_hi()
                                } else {
                                    crate::settings::text_dim()
                                }),
                            )
                            .fill(if can_send {
                                crate::settings::accent_dim()
                            } else {
                                crate::settings::panel2()
                            });
                            if ui.add_enabled(can_send, send_button).clicked()
                                || (can_send && send_shortcut)
                            {
                                send_clicked = true;
                            }
                            if self.agent.busy
                                && ui
                                    .add_enabled(
                                        self.agent.pending_approval.is_none(),
                                        egui::Button::new(egui::RichText::new("停止").size(11.0)),
                                    )
                                    .clicked()
                            {
                                stop_clicked = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new("Ctrl+Enter 发送")
                                            .size(9.5)
                                            .color(crate::settings::text_dim()),
                                    );
                                },
                            );
                        });
                        ui.add_space(8.0);
                    });
            });

        agent_section_header(ui, "对话");
        egui::ScrollArea::vertical()
            .id_salt("agent_scroll")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.0);
                if self.agent.log.is_empty() {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(11, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(
                                    "可以让我查询图纸、创建图形、修改图层与标注。例如：\n· 画一个 12000×9000 的矩形并标注长宽\n· 把选中的图形向右移动 500\n· 创建一个“墙体”图层并设为红色\n· 列出所有文字内容并汇总",
                                )
                                .size(11.0)
                                .color(crate::settings::text_muted()),
                            );
                        });
                }
                for entry in &self.agent.log {
                    match entry.kind {
                        AgentLogKind::User => {
                            egui::Frame::NONE
                                .fill(crate::settings::accent_tint())
                                .stroke(Stroke::new(1.0_f32, crate::settings::accent_dim()))
                                .corner_radius(3)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("你")
                                            .size(10.0)
                                            .strong()
                                            .color(crate::settings::accent()),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(entry.text.as_str())
                                                .size(11.0)
                                                .color(crate::settings::text_hi()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                        AgentLogKind::Assistant => {
                            egui::Frame::NONE
                                .fill(crate::settings::bg_input())
                                .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
                                .corner_radius(3)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("RustCAD AI")
                                            .size(10.0)
                                            .strong()
                                            .color(crate::settings::text_hi()),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(entry.text.as_str())
                                                .size(11.0)
                                                .color(crate::settings::text_primary()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                        AgentLogKind::Error => {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(11, 3))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(entry.text.as_str())
                                                .size(11.0)
                                                .color(crate::settings::warn_color()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                        AgentLogKind::Info => {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(11, 3))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(entry.text.as_str())
                                                .size(11.0)
                                                .color(crate::settings::text_muted()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                    }
                    ui.add_space(4.0);
                }
                if !self.agent.streaming_content.is_empty() {
                    egui::Frame::NONE
                        .fill(crate::settings::bg_input())
                        .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
                        .corner_radius(3)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("RustCAD AI")
                                    .size(10.0)
                                    .strong()
                                    .color(crate::settings::text_hi()),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "{}▌",
                                        self.agent.streaming_content
                                    ))
                                    .size(11.0)
                                    .color(crate::settings::text_primary()),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(4.0);
                }
                ui.add_space(2.0);
            });

        if stop_clicked {
            if let Some(cancel) = self.agent_cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.agent_active_request = None;
            self.agent.busy = false;
            self.agent.streaming_content.clear();
            self.agent.pending_tools.clear();
            self.agent.pending_approval = None;
            self.agent.status = "已停止".to_string();
            self.agent.push_log(AgentLogKind::Info, "已停止当前任务");
        }
        if send_clicked {
            let text = std::mem::take(&mut self.agent.input);
            self.submit_agent_message(ctx, &text);
        }
        if let Some(allow) = approve_action {
            self.approve_pending_agent_tool(ctx, allow);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Document;

    fn schema_names() -> Vec<String> {
        tool_schemas()
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn tool_schemas_cover_core_workflows() {
        let names = schema_names();
        for expected in [
            "get_document_info",
            "list_layers",
            "create_layer",
            "list_entities",
            "create_line",
            "create_circle",
            "create_rectangle",
            "create_linear_dimension",
            "move_entities",
            "delete_entities",
        ] {
            assert!(
                names.contains(&expected.to_string()),
                "missing tool {expected}"
            );
        }
        assert!(is_destructive_tool("delete_entities"));
        assert!(is_destructive_tool("delete_layer"));
        assert!(is_destructive_tool("clear_document"));
        assert!(!is_destructive_tool("create_line"));
    }

    #[test]
    fn tools_execute_transactions_and_support_undo() {
        let mut doc = Document::new();
        let ctx = ToolContext {
            current_layer: doc.default_layer(),
            selected: Vec::new(),
        };
        let layer = execute_tool(
            &mut doc,
            &ctx,
            "create_layer",
            &json!({"name": "AI墙线", "color": "#ff0000"}),
        )
        .unwrap();
        assert_eq!(layer["ok"], true);

        let line = execute_tool(
            &mut doc,
            &ctx,
            "create_line",
            &json!({"x1": 0.0, "y1": 0.0, "x2": 100.0, "y2": 50.0, "layer": "AI墙线"}),
        )
        .unwrap();
        let uuid = line["uuid"].as_str().unwrap().to_string();
        assert_eq!(doc.entity_count(), 1);
        let listed = execute_tool(&mut doc, &ctx, "list_entities", &json!({})).unwrap();
        assert_eq!(listed["total"], 1);
        assert_eq!(listed["entities"][0]["uuid"], uuid);

        execute_tool(
            &mut doc,
            &ctx,
            "move_entities",
            &json!({"uuids": [uuid], "dx": 10.0, "dy": 5.0}),
        )
        .unwrap();
        let moved = execute_tool(&mut doc, &ctx, "get_entity", &json!({"uuid": uuid})).unwrap();
        assert_eq!(moved["geometry"]["start"], json!([10.0, 5.0]));

        execute_tool(&mut doc, &ctx, "delete_entities", &json!({"uuids": [uuid]})).unwrap();
        assert_eq!(doc.entity_count(), 0);
        assert!(doc.can_undo());
        doc.undo();
        assert_eq!(doc.entity_count(), 1);
    }

    #[test]
    fn chat_completion_request_uses_openai_tools_format() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("content-length:") {
                    content_length = rest.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body).to_string();
            let response_body = r#"{"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"get_document_info","arguments":"{}"}}]}}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let mut stream = stream;
            stream.write_all(response.as_bytes()).unwrap();
            (head, body)
        });
        let config = AgentConfig {
            base_url: format!("http://{addr}/v1"),
            api_key: "test-key".into(),
            model: "test-model".into(),
        };
        let response =
            call_chat_completion(&config, &[json!({"role": "user", "content": "你好"})]).unwrap();
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].name, "get_document_info");
        assert_eq!(response.tool_calls[0].arguments, "{}");
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("POST /v1/chat/completions "));
        assert!(
            head.to_ascii_lowercase()
                .contains("authorization: bearer test-key")
        );
        let request: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(request["model"], "test-model");
        assert_eq!(request["tool_choice"], "auto");
        assert_eq!(request["stream"], true);
        assert!(request["tools"].as_array().unwrap().len() >= 10);
    }

    #[test]
    fn streaming_sse_assembles_content_and_tool_calls() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = rest.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).unwrap();
            let chunks = [
                r#"data: {"choices":[{"delta":{"role":"assistant","content":"好的，"}}]}"#,
                r#"data: {"choices":[{"delta":{"content":"开始绘制"}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"create_line","arguments":"{\"x1\":0,"}}]}}]}"#,
                r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"y1\":0}"}}]}}]}"#,
                "data: [DONE]",
            ];
            let response_body = format!("{}\n\n", chunks.join("\n\n"));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let mut stream = stream;
            stream.write_all(response.as_bytes()).unwrap();
            (head, String::from_utf8_lossy(&body).to_string())
        });
        let config = AgentConfig {
            base_url: format!("http://{addr}/v1"),
            api_key: "test-key".into(),
            model: "test-model".into(),
        };
        let cancel = AtomicBool::new(false);
        let mut deltas = Vec::new();
        let completion = stream_chat_completion(
            &config,
            &[json!({"role": "user", "content": "画线"})],
            &cancel,
            &mut || {},
            &mut |text| deltas.push(text.to_string()),
        )
        .unwrap();
        assert_eq!(deltas, vec!["好的，", "开始绘制"]);
        assert_eq!(completion.content, "好的，开始绘制");
        assert_eq!(completion.tool_calls.len(), 1);
        assert_eq!(completion.tool_calls[0].id, "call_abc");
        assert_eq!(completion.tool_calls[0].name, "create_line");
        let args: Value = serde_json::from_str(&completion.tool_calls[0].arguments).unwrap();
        assert_eq!(args["x1"], 0);
        assert_eq!(args["y1"], 0);
        let (head, _) = server.join().unwrap();
        assert!(head.starts_with("POST /v1/chat/completions "));
        assert!(
            head.to_ascii_lowercase()
                .contains("accept: text/event-stream")
        );
    }

    #[test]
    fn batch_tool_creates_multiple_entities_in_one_transaction() {
        let mut doc = Document::new();
        let ctx = ToolContext {
            current_layer: doc.default_layer(),
            selected: Vec::new(),
        };
        let result = execute_tool(
            &mut doc,
            &ctx,
            "create_entities_batch",
            &json!({"items": [
                {"type": "line", "x1": 0, "y1": 0, "x2": 10, "y2": 0},
                {"type": "circle", "cx": 5, "cy": 5, "radius": 2},
                {"type": "rectangle", "x": 0, "y": 0, "width": 10, "height": 5}
            ]}),
        )
        .unwrap();
        assert_eq!(result["count"], 3);
        assert_eq!(doc.entity_count(), 3);
        doc.undo();
        assert_eq!(doc.entity_count(), 0);
    }

    #[test]
    fn parse_models_response_supports_common_shapes() {
        let openai = parse_models_response(
            r#"{"object":"list","data":[{"id":"deepseek-chat"},{"id":"deepseek-reasoner"},{"id":"deepseek-chat"}]}"#,
        )
        .unwrap();
        assert_eq!(openai, vec!["deepseek-chat", "deepseek-reasoner"]);
        let alt = parse_models_response(r#"{"models":[{"name":"qwen-plus"},"qwen-max"]}"#).unwrap();
        assert_eq!(alt, vec!["qwen-max", "qwen-plus"]);
        assert!(parse_models_response(r#"{"data":[]}"#).is_err());
        assert_eq!(
            models_endpoint_url("https://api.deepseek.com/v1").unwrap(),
            "https://api.deepseek.com/v1/models"
        );
        assert_eq!(
            models_endpoint_url("https://api.openai.com/v1/chat/completions").unwrap(),
            "https://api.openai.com/v1/models"
        );
    }

    #[test]
    fn invalid_tool_arguments_return_errors() {
        let mut doc = Document::new();
        let ctx = ToolContext {
            current_layer: doc.default_layer(),
            selected: Vec::new(),
        };
        assert!(
            execute_tool(
                &mut doc,
                &ctx,
                "create_circle",
                &json!({"cx": 0, "cy": 0, "radius": -1})
            )
            .is_err()
        );
        assert!(
            execute_tool(
                &mut doc,
                &ctx,
                "create_layer",
                &json!({"name": "x", "color": "notacolor"})
            )
            .is_err()
        );
        assert!(execute_tool(&mut doc, &ctx, "unknown_tool", &json!({})).is_err());
        assert_eq!(doc.entity_count(), 0);
        assert_eq!(doc.layer_count(), 1);
    }
}
