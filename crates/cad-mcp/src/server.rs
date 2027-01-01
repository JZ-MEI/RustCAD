//! Streamable HTTP MCP Server（rmcp 适配层）。
//!
//! 只暴露 `/mcp`（需 Bearer Token）与 `/health`（存活探测），默认仅监听本机。
//!
//! 接口契约（toolset v1.0，1.0 起冻结）：
//! - 30 个工具的名称、描述与 `inputSchema` 冻结在 `contracts/tools_v1.json`，
//!   由本模块单元测试强制校验；
//! - 成功结果为 JSON 文本（修改类含 `"ok": true`），失败为 MCP 工具错误
//!   （`isError=true`）中文文本，例如未知工具固定返回 `未知工具：<name>`；
//! - 1.x 仅允许向后兼容新增（新工具或可选字段）并同步更新契约快照与文档；
//!   不兼容变更必须提升工具集主版本。

use crate::auth::{AuthState, require_bearer};
use crate::bridge::BridgeClient;
use crate::config::{McpConfig, is_loopback_host, is_unspecified_host};
use crate::tools::CadState;
use anyhow::Context;
use axum::{Json, Router, middleware, routing::get};
use rmcp::{
    ServerHandler,
    handler::server::wrapper::Parameters,
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

// ---------- 工具参数结构（同时生成 MCP 输入 Schema）----------

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct StyleArgs {
    #[serde(default)]
    #[schemars(description = "目标图层名称（默认图层 0）")]
    pub layer: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "颜色：#RRGGBB、颜色名（white/red/green/blue/yellow/cyan/magenta/orange/gray）或 [r,g,b]；省略则随层"
    )]
    pub color: Option<String>,
    #[serde(default)]
    #[schemars(description = "线型：continuous / dashed / dashdot / dotted；省略则随层")]
    pub linetype: Option<String>,
    #[serde(default)]
    #[schemars(description = "线宽（非负数字）；省略则随层")]
    pub lineweight: Option<f32>,
    #[serde(default)]
    #[schemars(description = "透明度 0-1（0 不透明，1 完全透明）；省略则随层")]
    pub transparency: Option<f32>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct LayerOptions {
    #[serde(default)]
    #[schemars(description = "颜色：#RRGGBB、颜色名或 [r,g,b]")]
    pub color: Option<String>,
    #[serde(default)]
    #[schemars(description = "是否可见")]
    pub visible: Option<bool>,
    #[serde(default)]
    #[schemars(description = "是否锁定")]
    pub locked: Option<bool>,
    #[serde(default)]
    #[schemars(description = "线型：continuous / dashed / dashdot / dotted")]
    pub linetype: Option<String>,
    #[serde(default)]
    #[schemars(description = "线宽（非负数字）")]
    pub lineweight: Option<f32>,
    #[serde(default)]
    #[schemars(description = "透明度 0-1")]
    pub transparency: Option<f32>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct OpenArgs {
    #[schemars(description = "文件路径：.rcad 原生工程或 .dxf（自动识别）")]
    pub path: String,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct SaveArgs {
    #[serde(default)]
    #[schemars(description = "保存路径（.rcad）；省略则保存到当前已绑定的工程文件")]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ExportDxfArgs {
    #[schemars(description = "导出的 DXF 文件路径（R12 ASCII）")]
    pub path: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct CreateLayerArgs {
    #[schemars(description = "新图层名称（唯一，不区分 ASCII 大小写）")]
    pub name: String,
    #[serde(flatten)]
    pub options: LayerOptions,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct UpdateLayerArgs {
    #[schemars(description = "要修改的图层名称")]
    pub name: String,
    #[serde(flatten)]
    pub options: LayerOptions,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct DeleteLayerArgs {
    #[schemars(description = "要删除的图层名称（图层 0 与仍被实体引用的图层不可删除）")]
    pub name: String,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct ListEntitiesArgs {
    #[serde(default)]
    #[schemars(description = "按图层名称过滤（可选）")]
    pub layer: Option<String>,
    #[serde(default, rename = "type")]
    #[schemars(
        description = "按类型过滤：line/circle/arc/polyline/text/dimension/point/ellipse/spline/leader/table/hatch/image/block（可选）"
    )]
    pub entity_type: Option<String>,
    #[serde(default)]
    #[schemars(description = "每页数量，默认 30，最大 200")]
    pub limit: Option<u32>,
    #[serde(default)]
    #[schemars(description = "偏移量，默认 0")]
    pub offset: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct GetEntityArgs {
    #[schemars(description = "实体 UUID")]
    pub uuid: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct LineArgs {
    #[schemars(description = "起点 X")]
    pub x1: f64,
    #[schemars(description = "起点 Y")]
    pub y1: f64,
    #[schemars(description = "终点 X")]
    pub x2: f64,
    #[schemars(description = "终点 Y")]
    pub y2: f64,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct PolylineArgs {
    #[schemars(description = "顶点坐标列表 [[x,y], ...]，至少 2 个点")]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    #[schemars(description = "是否闭合，默认 false")]
    pub closed: Option<bool>,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct SplineArgs {
    #[schemars(description = "样条控制/插值点 [[x,y], ...]，至少 2 个点")]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    #[schemars(description = "是否闭合，默认 false")]
    pub closed: Option<bool>,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct RectangleArgs {
    #[schemars(description = "左下角 X")]
    pub x: f64,
    #[schemars(description = "左下角 Y")]
    pub y: f64,
    #[schemars(description = "宽度（> 0）")]
    pub width: f64,
    #[schemars(description = "高度（> 0）")]
    pub height: f64,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct CircleArgs {
    #[schemars(description = "圆心 X")]
    pub cx: f64,
    #[schemars(description = "圆心 Y")]
    pub cy: f64,
    #[schemars(description = "半径（> 0）")]
    pub radius: f64,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ArcArgs {
    #[schemars(description = "圆心 X")]
    pub cx: f64,
    #[schemars(description = "圆心 Y")]
    pub cy: f64,
    #[schemars(description = "半径（> 0）")]
    pub radius: f64,
    #[schemars(description = "起始角（度，逆时针）")]
    pub start_angle_deg: f64,
    #[schemars(description = "终止角（度，逆时针；从起始角扫到终止角）")]
    pub end_angle_deg: f64,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct EllipseArgs {
    #[schemars(description = "中心 X")]
    pub cx: f64,
    #[schemars(description = "中心 Y")]
    pub cy: f64,
    #[schemars(description = "长半轴（> 0）")]
    pub rx: f64,
    #[schemars(description = "短半轴（> 0）")]
    pub ry: f64,
    #[serde(default)]
    #[schemars(description = "旋转角（度），默认 0")]
    pub rotation_deg: Option<f64>,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct PointArgs {
    #[schemars(description = "X")]
    pub x: f64,
    #[schemars(description = "Y")]
    pub y: f64,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TextArgs {
    #[schemars(description = "插入点 X")]
    pub x: f64,
    #[schemars(description = "插入点 Y")]
    pub y: f64,
    #[schemars(description = "文字高度（> 0）")]
    pub height: f64,
    #[schemars(description = "文字内容")]
    pub content: String,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct BatchArgs {
    #[schemars(
        description = "要创建的图元列表；每项是对象，type 可选 line / polyline / rectangle / circle / arc / ellipse / point / text / spline，其余字段与对应 create_* 工具一致，也可单独指定 layer/color/linetype/lineweight/transparency"
    )]
    pub items: Vec<Value>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct EntityIdsArgs {
    #[schemars(description = "实体 UUID 列表（1-500 个）")]
    pub uuids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct UpdateStyleArgs {
    #[schemars(description = "实体 UUID 列表（1-500 个）")]
    pub uuids: Vec<String>,
    #[serde(flatten)]
    pub style: StyleArgs,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct MoveCopyArgs {
    #[schemars(description = "实体 UUID 列表（1-500 个）")]
    pub uuids: Vec<String>,
    #[schemars(description = "X 方向位移")]
    pub dx: f64,
    #[schemars(description = "Y 方向位移")]
    pub dy: f64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct RotateArgs {
    #[schemars(description = "实体 UUID 列表（1-500 个）")]
    pub uuids: Vec<String>,
    #[schemars(description = "旋转中心 X")]
    pub cx: f64,
    #[schemars(description = "旋转中心 Y")]
    pub cy: f64,
    #[schemars(description = "旋转角度（度，逆时针为正）")]
    pub angle_deg: f64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ScaleArgs {
    #[schemars(description = "实体 UUID 列表（1-500 个）")]
    pub uuids: Vec<String>,
    #[schemars(description = "缩放基点 X")]
    pub cx: f64,
    #[schemars(description = "缩放基点 Y")]
    pub cy: f64,
    #[schemars(description = "缩放比例（> 0）")]
    pub factor: f64,
}

// ---------- MCP 服务实现 ----------

#[derive(Clone)]
pub struct CadMcpServer {
    state: Arc<Mutex<CadState>>,
    bridge: Option<Arc<BridgeClient>>,
}

impl CadMcpServer {
    pub fn new(state: Arc<Mutex<CadState>>, bridge: Option<Arc<BridgeClient>>) -> Self {
        Self { state, bridge }
    }

    async fn dispatch(&self, name: &str, args: &impl Serialize) -> Result<String, String> {
        let value = serde_json::to_value(args).map_err(|e| format!("参数序列化失败：{e}"))?;
        if let Some(bridge) = &self.bridge {
            // 由 RustCAD 图形界面托管：工具调用实时作用于 GUI 当前文档
            let result = bridge.call(name, &value).await?;
            return Ok(result.to_string());
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let result = crate::tools::call(&mut state, name, &value)?;
        Ok(result.to_string())
    }

    async fn dispatch_empty(&self, name: &str) -> Result<String, String> {
        self.dispatch(name, &json!({})).await
    }
}

#[tool_router]
impl CadMcpServer {
    // ----- 文档 / 文件 -----

    #[tool(
        description = "获取当前文档信息：修订号、实体/图层数量、单位、包围盒、当前文件路径与是否有未保存修改。"
    )]
    async fn get_document_info(&self) -> Result<String, String> {
        self.dispatch_empty("get_document_info").await
    }

    #[tool(description = "新建空白文档（仅保留默认图层 0），丢弃当前内存中的文档内容与绑定路径。")]
    async fn new_document(&self) -> Result<String, String> {
        self.dispatch_empty("new_document").await
    }

    #[tool(
        description = "打开磁盘上的图纸文件：.rcad 原生工程或 .dxf（自动识别并导入为可编辑文档）。"
    )]
    async fn open_document(
        &self,
        Parameters(args): Parameters<OpenArgs>,
    ) -> Result<String, String> {
        self.dispatch("open_document", &args).await
    }

    #[tool(
        description = "保存当前文档为原生 .rcad 工程文件。省略 path 时保存到当前已绑定的工程文件。"
    )]
    async fn save_document(
        &self,
        Parameters(args): Parameters<SaveArgs>,
    ) -> Result<String, String> {
        self.dispatch("save_document", &args).await
    }

    #[tool(description = "将当前文档导出为 DXF（R12 ASCII 子集）。")]
    async fn export_dxf(
        &self,
        Parameters(args): Parameters<ExportDxfArgs>,
    ) -> Result<String, String> {
        self.dispatch("export_dxf", &args).await
    }

    #[tool(description = "撤销最近一次修改（事务级撤销）。")]
    async fn undo(&self) -> Result<String, String> {
        self.dispatch_empty("undo").await
    }

    #[tool(description = "重做最近一次被撤销的修改。")]
    async fn redo(&self) -> Result<String, String> {
        self.dispatch_empty("redo").await
    }

    // ----- 图层 -----

    #[tool(
        description = "列出所有图层（名称、UUID、颜色、可见/锁定、线型、线宽、透明度、实体数量）。"
    )]
    async fn list_layers(&self) -> Result<String, String> {
        self.dispatch_empty("list_layers").await
    }

    #[tool(description = "创建新图层，可指定颜色、线型、线宽、透明度、可见性与锁定状态。")]
    async fn create_layer(
        &self,
        Parameters(args): Parameters<CreateLayerArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_layer", &args).await
    }

    #[tool(description = "修改已有图层的颜色、线型、线宽、透明度、可见性或锁定状态。")]
    async fn update_layer(
        &self,
        Parameters(args): Parameters<UpdateLayerArgs>,
    ) -> Result<String, String> {
        self.dispatch("update_layer", &args).await
    }

    #[tool(description = "删除图层（图层 0 与仍被实体引用的图层不可删除）。")]
    async fn delete_layer(
        &self,
        Parameters(args): Parameters<DeleteLayerArgs>,
    ) -> Result<String, String> {
        self.dispatch("delete_layer", &args).await
    }

    // ----- 实体查询 -----

    #[tool(
        description = "分页查询当前文档中的实体，可按图层名称与类型过滤；返回 UUID、图层、几何与样式。"
    )]
    async fn list_entities(
        &self,
        Parameters(args): Parameters<ListEntitiesArgs>,
    ) -> Result<String, String> {
        self.dispatch("list_entities", &args).await
    }

    #[tool(description = "按 UUID 获取单个实体的完整几何与样式信息。")]
    async fn get_entity(
        &self,
        Parameters(args): Parameters<GetEntityArgs>,
    ) -> Result<String, String> {
        self.dispatch("get_entity", &args).await
    }

    // ----- 创建图元 -----

    #[tool(description = "创建线段（起点 x1,y1 到终点 x2,y2），可选图层与样式覆盖。")]
    async fn create_line(&self, Parameters(args): Parameters<LineArgs>) -> Result<String, String> {
        self.dispatch("create_line", &args).await
    }

    #[tool(description = "创建多段线（points 为顶点列表，closed 控制是否闭合）。")]
    async fn create_polyline(
        &self,
        Parameters(args): Parameters<PolylineArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_polyline", &args).await
    }

    #[tool(description = "创建矩形（左下角 x,y + 宽高，闭合多段线）。")]
    async fn create_rectangle(
        &self,
        Parameters(args): Parameters<RectangleArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_rectangle", &args).await
    }

    #[tool(description = "创建圆（圆心 cx,cy 与半径 radius）。")]
    async fn create_circle(
        &self,
        Parameters(args): Parameters<CircleArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_circle", &args).await
    }

    #[tool(description = "创建圆弧（圆心、半径、起始角与终止角，单位度，逆时针）。")]
    async fn create_arc(&self, Parameters(args): Parameters<ArcArgs>) -> Result<String, String> {
        self.dispatch("create_arc", &args).await
    }

    #[tool(description = "创建椭圆（中心、长短半轴与可选旋转角，单位度）。")]
    async fn create_ellipse(
        &self,
        Parameters(args): Parameters<EllipseArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_ellipse", &args).await
    }

    #[tool(description = "创建点实体。")]
    async fn create_point(
        &self,
        Parameters(args): Parameters<PointArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_point", &args).await
    }

    #[tool(description = "创建单行文字（插入点、字高与内容）。")]
    async fn create_text(&self, Parameters(args): Parameters<TextArgs>) -> Result<String, String> {
        self.dispatch("create_text", &args).await
    }

    #[tool(description = "创建样条曲线（points 为点列表，closed 控制是否闭合）。")]
    async fn create_spline(
        &self,
        Parameters(args): Parameters<SplineArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_spline", &args).await
    }

    #[tool(
        description = "批量创建多个图元（一次最多 200 个，推荐绘制多条线/多个矩形或圆时使用）。items 中每项是对象，type 可选 line / polyline / rectangle / circle / arc / ellipse / point / text / spline，其余字段与对应 create_* 工具一致；每项也可单独指定 layer/color/linetype/lineweight/transparency。"
    )]
    async fn create_entities_batch(
        &self,
        Parameters(args): Parameters<BatchArgs>,
    ) -> Result<String, String> {
        self.dispatch("create_entities_batch", &args).await
    }

    // ----- 修改 -----

    #[tool(description = "平移实体（按 UUID 列表，位移 dx,dy）。")]
    async fn move_entities(
        &self,
        Parameters(args): Parameters<MoveCopyArgs>,
    ) -> Result<String, String> {
        self.dispatch("move_entities", &args).await
    }

    #[tool(description = "复制实体（按 UUID 列表，位移 dx,dy），返回新实体 UUID。")]
    async fn copy_entities(
        &self,
        Parameters(args): Parameters<MoveCopyArgs>,
    ) -> Result<String, String> {
        self.dispatch("copy_entities", &args).await
    }

    #[tool(description = "绕指定中心旋转实体（角度单位度，逆时针为正）。")]
    async fn rotate_entities(
        &self,
        Parameters(args): Parameters<RotateArgs>,
    ) -> Result<String, String> {
        self.dispatch("rotate_entities", &args).await
    }

    #[tool(description = "以指定基点和比例缩放实体（factor > 0）。")]
    async fn scale_entities(
        &self,
        Parameters(args): Parameters<ScaleArgs>,
    ) -> Result<String, String> {
        self.dispatch("scale_entities", &args).await
    }

    #[tool(description = "修改实体的样式覆盖（颜色、线型、线宽、透明度）；未提供的字段保持原值。")]
    async fn update_entity_style(
        &self,
        Parameters(args): Parameters<UpdateStyleArgs>,
    ) -> Result<String, String> {
        self.dispatch("update_entity_style", &args).await
    }

    #[tool(description = "按 UUID 列表删除实体（可撤销）。")]
    async fn delete_entities(
        &self,
        Parameters(args): Parameters<EntityIdsArgs>,
    ) -> Result<String, String> {
        self.dispatch("delete_entities", &args).await
    }

    #[tool(description = "删除当前文档中的全部实体（不影响图层，可撤销）。")]
    async fn clear_document(&self) -> Result<String, String> {
        self.dispatch_empty("clear_document").await
    }
}

#[tool_handler(
    name = "rustcad-mcp",
    instructions = "RustCAD MCP Server（工具接口 v1.0）：维护当前 CAD 文档，所有修改都通过 cad-core 事务 API 执行（可 undo/redo）。典型流程：open_document 或 new_document → 查询/创建/修改图元 → save_document / export_dxf。坐标单位为无量纲图纸单位，角度单位为度。创建图元前可用 list_layers 查看图层，用 list_entities 查看已有实体 UUID；批量绘制请优先使用 create_entities_batch 减少调用次数。"
)]
impl ServerHandler for CadMcpServer {}

// ---------- HTTP 传输 ----------

/// MCP 工具接口版本（1.0 起冻结；工具名/参数变化必须递增并在文档中说明）。
pub const TOOLSET_VERSION: &str = "1.0";

async fn health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "rustcad-mcp",
        "version": env!("CARGO_PKG_VERSION"),
        "toolset_version": TOOLSET_VERSION,
        "transport": "http",
    }))
}

fn socket_addr(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// 构建完整 axum 应用（便于测试与 `run_http` 复用）。
pub fn build_router(state: Arc<Mutex<CadState>>, config: &McpConfig) -> anyhow::Result<Router> {
    let mut http_config = StreamableHttpServerConfig::default();
    if is_unspecified_host(&config.host) {
        tracing::warn!(
            "监听地址 {} 为通配地址，已放宽 Host 校验；请确认网络环境可信",
            config.host
        );
        http_config = http_config.disable_allowed_hosts();
    } else if !is_loopback_host(&config.host) {
        let host = config
            .host
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        tracing::warn!(
            "监听地址 {} 不是本机回环地址，局域网/外部设备可访问 MCP 端口（仍需 Bearer Token）",
            config.host
        );
        http_config = http_config.with_allowed_hosts([
            host.clone(),
            format!("{host}:{}", config.port),
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ]);
    }

    let factory_state = state.clone();
    let factory_bridge = config
        .bridge
        .as_ref()
        .map(|bridge| Arc::new(BridgeClient::new(bridge.port, bridge.token.clone())));
    let service = StreamableHttpService::new(
        move || {
            Ok(CadMcpServer::new(
                factory_state.clone(),
                factory_bridge.clone(),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        http_config,
    );

    let auth = AuthState::new(config.token.clone());
    let mcp_router = Router::new()
        .route_service("/mcp", service)
        .layer(middleware::from_fn_with_state(auth, require_bearer));

    let health_router = Router::new().route("/health", get(health));
    Ok(health_router.merge(mcp_router))
}

/// 启动 HTTP MCP 服务并阻塞直到收到 Ctrl+C。
pub async fn run_http(config: McpConfig) -> anyhow::Result<()> {
    let state = Arc::new(Mutex::new(CadState::new()));
    let app = build_router(state, &config)?;
    let addr = socket_addr(&config.host, config.port);
    let listener = TcpListener::bind(&addr).await.with_context(|| {
        format!(
            "无法监听 {addr}（端口可能已被占用；可用 --port 或 GUI「设置 → MCP 服务」修改端口）"
        )
    })?;
    let local_addr = listener.local_addr().unwrap_or_else(|_| {
        // 回退仅用于日志展示
        addr.parse()
            .unwrap_or_else(|_| "127.0.0.1:0".parse().unwrap())
    });

    let display_host = if config.host.contains(':') && !config.host.starts_with('[') {
        format!("[{}]", config.host)
    } else {
        config.host.clone()
    };
    tracing::info!("RustCAD MCP Server 已启动（Streamable HTTP）");
    tracing::info!("监听地址: {local_addr}");
    tracing::info!("MCP 端点: http://{display_host}:{}/mcp", config.port);
    tracing::info!("健康检查: http://{display_host}:{}/health", config.port);
    tracing::info!(
        "鉴权 Header: Authorization: Bearer <token>（已脱敏，具体令牌见 RustCAD 设置或 RUSTCAD_MCP_TOKEN）"
    );
    tracing::info!("Token 来源: {}", config.token_source);
    if let Some(bridge) = &config.bridge {
        tracing::info!(
            "桥接模式: 工具调用实时转发到运行中的 RustCAD 窗口（桥接端口 {}）",
            bridge.port
        );
    } else {
        tracing::info!("独立模式: 操作 cad-mcp 自己的内存文档");
    }
    if let Some(parent_pid) = config.parent_pid {
        tracing::info!("父进程 PID: {parent_pid}（父进程退出时自动关闭）");
        spawn_parent_monitor(parent_pid);
    }
    tracing::info!("按 Ctrl+C 停止服务");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("MCP HTTP 服务异常退出")?;
    Ok(())
}

async fn shutdown_signal() {
    match tokio::signal::ctrl_c().await {
        Ok(()) => tracing::info!("收到退出信号，正在关闭 MCP 服务…"),
        Err(error) => tracing::warn!("监听退出信号失败：{error}"),
    }
}

/// 定期检查父进程（RustCAD 图形界面）是否仍存活；父进程消失则自动退出，
/// 避免图形界面异常崩溃后遗留占用端口的孤立进程。
#[cfg(windows)]
fn spawn_parent_monitor(parent_pid: u32) {
    use std::time::Duration;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if !windows_process_alive(parent_pid) {
                tracing::info!("父进程（PID {parent_pid}）已退出，正在关闭 MCP 服务");
                std::process::exit(0);
            }
        }
    });
}

#[cfg(windows)]
fn windows_process_alive(pid: u32) -> bool {
    const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(
            desired_access: u32,
            inherit_handle: i32,
            process_id: u32,
        ) -> *mut core::ffi::c_void;
        fn WaitForSingleObject(handle: *mut core::ffi::c_void, milliseconds: u32) -> u32;
        fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let wait = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        // WAIT_OBJECT_0 表示进程已退出；WAIT_TIMEOUT 表示仍在运行
        wait != WAIT_OBJECT_0
    }
}

#[cfg(target_os = "linux")]
fn spawn_parent_monitor(parent_pid: u32) {
    use std::time::Duration;
    tokio::spawn(async move {
        let proc_path = format!("/proc/{parent_pid}");
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if !std::path::Path::new(&proc_path).exists() {
                tracing::info!("父进程（PID {parent_pid}）已退出，正在关闭 MCP 服务");
                std::process::exit(0);
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn spawn_parent_monitor(parent_pid: u32) {
    use std::time::Duration;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if !macos_process_alive(parent_pid) {
                tracing::info!("父进程（PID {parent_pid}）已退出，正在关闭 MCP 服务");
                std::process::exit(0);
            }
        }
    });
}

#[cfg(target_os = "macos")]
fn macos_process_alive(pid: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let result = unsafe { kill(pid as i32, 0) };
    if result == 0 {
        true
    } else {
        // EPERM 表示进程存在但无权限发信号；ESRCH 表示不存在
        std::io::Error::last_os_error().raw_os_error() == Some(1)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn spawn_parent_monitor(_parent_pid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_config() -> McpConfig {
        McpConfig {
            host: "127.0.0.1".to_string(),
            port: 0,
            token: "rcad_unit_test_token".to_string(),
            token_source: "test".to_string(),
            generated_token: false,
            parent_pid: None,
            bridge: None,
        }
    }

    fn tools_contract_json() -> String {
        let router = CadMcpServer::tool_router();
        let mut tools: Vec<Value> = router
            .list_all()
            .into_iter()
            .map(|tool| {
                let mut value = serde_json::to_value(&tool).expect("serialize MCP tool");
                // description 属于契约的一部分；缺失时显式写 null，避免不同 rmcp 版本省略字段
                if let Some(object) = value.as_object_mut() {
                    object
                        .entry("description".to_string())
                        .or_insert(Value::Null);
                }
                value
            })
            .collect();
        tools.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["name"].as_str().unwrap_or_default())
        });
        let envelope = json!({
            "toolset_version": TOOLSET_VERSION,
            "transport": "streamable-http",
            "endpoint": "/mcp",
            "auth_header": "Authorization: Bearer <token>",
            "tools": tools,
        });
        format!("{}\n", serde_json::to_string_pretty(&envelope).unwrap())
    }

    #[test]
    fn toolset_version_is_frozen() {
        assert_eq!(TOOLSET_VERSION, "1.0");
    }

    #[test]
    fn tools_contract_snapshot_is_frozen() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("contracts/tools_v1.json");
        let expected = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("无法读取 MCP 契约快照 {}: {error}", path.display()))
            // Windows checkout 可能将文本文件转为 CRLF，比较前统一换行符
            .replace("\r\n", "\n");
        assert_eq!(
            tools_contract_json().replace("\r\n", "\n"),
            expected,
            "MCP 工具接口契约发生变化：1.0 起冻结工具名/参数/输出；如为非破坏性新增请审阅并更新 contracts/tools_v1.json"
        );
    }

    #[test]
    #[ignore = "用于维护者更新 contracts/tools_v1.json"]
    fn regenerate_tools_contract_snapshot() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("contracts");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("tools_v1.json"),
            tools_contract_json().replace("\r\n", "\n"),
        )
        .unwrap();
    }

    #[test]
    fn tool_contract_shapes_and_error_messages_are_stable() {
        let contract: Value = serde_json::from_str(&tools_contract_json()).unwrap();
        let tools = contract["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 30);
        for tool in tools {
            let name = tool["name"].as_str().expect("tool name");
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "{name} inputSchema");
            assert!(
                schema.get("properties").is_some(),
                "{name} inputSchema missing properties"
            );
            assert!(tool.get("description").is_some(), "{name} description");
        }
        // 代表性错误信息属于客户端可依赖的稳定文本契约
        let mut state = CadState::new();
        assert_eq!(
            crate::tools::call(&mut state, "does_not_exist", &json!({})).unwrap_err(),
            "未知工具：does_not_exist"
        );
        assert_eq!(
            crate::tools::call(&mut state, "get_entity", &json!({"uuid": "bad"})).unwrap_err(),
            "uuid 格式非法"
        );
        assert_eq!(
            crate::tools::call(&mut state, "create_layer", &json!({"name": "  "})).unwrap_err(),
            "图层名不能为空"
        );
        assert_eq!(
            crate::tools::call(&mut state, "create_entities_batch", &json!({"items": [42]}))
                .unwrap_err(),
            "items[0] 必须是对象"
        );
    }

    #[tokio::test]
    async fn health_reports_frozen_toolset_version() {
        let value = health().await.0;
        assert_eq!(value["ok"], true);
        assert_eq!(value["service"], "rustcad-mcp");
        assert_eq!(value["toolset_version"], "1.0");
        assert_eq!(value["transport"], "http");
    }

    #[tokio::test]
    async fn server_lists_expected_tools() {
        let state = Arc::new(Mutex::new(CadState::new()));
        let server = CadMcpServer::new(state, None);
        let router = CadMcpServer::tool_router();
        let names: Vec<String> = router
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        for expected in [
            "get_document_info",
            "open_document",
            "save_document",
            "export_dxf",
            "list_layers",
            "list_entities",
            "create_line",
            "create_entities_batch",
            "move_entities",
            "delete_entities",
            "undo",
            "redo",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
        assert_eq!(names.len(), 30);
        // 直接调用工具方法应返回 JSON 字符串
        let created = server
            .create_line(Parameters(LineArgs {
                x1: 0.0,
                y1: 0.0,
                x2: 10.0,
                y2: 0.0,
                style: StyleArgs::default(),
            }))
            .await
            .unwrap();
        let value: Value = serde_json::from_str(&created).unwrap();
        assert_eq!(value["ok"], true);
        let info: Value = serde_json::from_str(&server.get_document_info().await.unwrap()).unwrap();
        assert_eq!(info["entity_count"], 1);
    }

    #[tokio::test]
    async fn bridge_mode_forwards_tools_to_gui_instead_of_local_document() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock_gui = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let header_end = loop {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    break pos;
                }
            };
            let header = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let length = header
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.trim().eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap();
            let body_start = header_end + 4;
            while buffer.len() < body_start + length {
                let n = stream.read(&mut chunk).await.unwrap();
                buffer.extend_from_slice(&chunk[..n]);
            }
            let body =
                String::from_utf8_lossy(&buffer[body_start..body_start + length]).to_string();
            let payload = json!({
                "ok": true,
                "result": {"ok": true, "uuid": "gui-created-uuid", "layer": "0"}
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                payload.len(),
                payload
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            (header, body)
        });

        let state = Arc::new(Mutex::new(CadState::new()));
        let client = Arc::new(BridgeClient::new(port, "br_token"));
        let server = CadMcpServer::new(state.clone(), Some(client));
        let created = server
            .create_line(Parameters(LineArgs {
                x1: 0.0,
                y1: 0.0,
                x2: 10.0,
                y2: 0.0,
                style: StyleArgs::default(),
            }))
            .await
            .unwrap();
        assert!(created.contains("gui-created-uuid"), "{created}");

        let (header, body) = mock_gui.await.unwrap();
        assert!(header.contains("Bearer br_token"), "{header}");
        assert!(body.contains("\"tool\":\"create_line\""), "{body}");
        assert!(body.contains("\"x2\":10"), "{body}");
        // 桥接模式下 cad-mcp 不应修改自己的本地文档
        assert_eq!(state.lock().unwrap().doc.entity_count(), 0);
    }

    #[tokio::test]
    async fn router_exposes_health_and_protects_mcp() {
        let state = Arc::new(Mutex::new(CadState::new()));
        let config = test_config();
        let app = build_router(state, &config).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut buffer = Vec::new();
        let _ = stream.read_to_end(&mut buffer).await;
        let healthy = String::from_utf8_lossy(&buffer);
        assert!(healthy.starts_with("HTTP/1.1 200"), "{healthy}");
        assert!(healthy.contains("rustcad-mcp"));

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream
            .write_all(
                b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut buffer = Vec::new();
        let _ = stream.read_to_end(&mut buffer).await;
        let denied = String::from_utf8_lossy(&buffer);
        assert!(denied.starts_with("HTTP/1.1 401"), "{denied}");
    }
}
