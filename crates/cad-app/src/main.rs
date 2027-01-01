#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! cad-app：eframe 桌面应用入口（UI 面板、命令调度）。
//!
//! 0.5.0 绘制与编辑（MVP）：
//! - 绘制命令：直线、圆、圆弧（圆心-起点-终点，逆时针）、多段线（点回起点闭合）
//! - 选择与拾取：点选（Shift/Ctrl 多选）、框选（左→右窗选，右→左交叉选）、选中高亮
//! - 编辑：移动、复制、删除、夹点编辑（拖动后提交事务）
//! - 对象捕捉：端点、中点、圆心、交点（可开关，显示捕捉标记与标签）
//! - 橡皮筋预览、撤销 / 重做、保存 / 另存为
//!
//! 约束见根目录 `ARCHITECTURE.md`：egui 仅负责 UI 与叠加层，实体绘制走 wgpu 回调。

mod agent;
mod app_icon;
mod credential;
mod field;
mod icons;
mod image_export;
mod logging;
mod mcp;
mod print;
mod settings;
mod sys_monitor;
mod tabs;
mod ui;

use cad_core::{
    Aabb, Arc, BlockComponent, BlockRef, Circle, Color, Constraint, ConstraintKind, Dimension,
    DimensionKind, DimensionLink, DimensionLinkRole, DimensionStyle, Document, DocumentError,
    Ellipse, EntityId, EntityStyle, Geometry, Hatch, Image, LINE_WEIGHT_PRESETS, LayerId, Leader,
    LengthUnit, LineType, LinearAxis, OrdinateAxis, Parameter, Point2, PointPart, PointRef,
    Polyline, RectSelectMode, ResolvedStyle, Revision, Segment, SnapOptions, SnapResult, SnapType,
    Spline, Table, Text, Transform2, XrefRecord, break_geometry, chamfer_lines, compare_documents,
    distance, evaluate_expression, extend_geometry, fillet_lines, join_geometries, offset_geometry,
    pick_in_rect, pick_topmost, pt, revision_cloud, snap, solve_constraints, stretch_geometry,
    trim_geometry,
};
use cad_io::{load_from_file, save_to_file};
use cad_render::{CadPaintCallback, Camera2d, LineRenderer, SceneSnapshot, tessellate_geometry};
use eframe::egui;
use eframe::egui::{Color32, FontId, Pos2, Rect, Stroke, Vec2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Arc as SharedArc;
use tabs::DocumentTab;
use uuid::Uuid;

/// 点选容差（逻辑像素）。
const PICK_PIXELS: f64 = 7.0;
/// 夹点命中半径（逻辑像素）。
const GRIP_PIXELS: f64 = 7.0;
/// 判定为框选拖拽的最小位移（逻辑像素）。
const DRAG_THRESHOLD_PIXELS: f32 = 4.0;

const SNAP_COLOR: Color32 = Color32::from_rgb(240, 200, 90);
const CROSSING_COLOR: Color32 = Color32::from_rgb(110, 190, 140);

fn main() -> eframe::Result<()> {
    let log_path = logging::init();
    logging::install_panic_hook(log_path.clone());
    if let Some(path) = &log_path {
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH,
            log = %path.display(),
            "RustCAD starting"
        );
    }

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 480.0])
            .with_decorations(false)
            .with_icon(app_icon::app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "RustCAD",
        options,
        Box::new(|cc| Ok(Box::new(CadApp::new(cc)))),
    )
}

// ---------- 编辑状态 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolKind {
    Select,
    Line,
    Circle,
    Arc,
    Polyline,
    Text,
    LinearDim,
    AlignedDim,
    AngularDim,
    RadiusDim,
    Rect,
    Point,
    Measure,
    DiameterDim,
    Move,
    Copy,
    Rotate,
    Scale,
    Mirror,
    MatchProps,
    Offset,
    Trim,
    Extend,
    InsertBlock,
    Break,
    Stretch,
    RevisionCloud,
    Chamfer,
    Ellipse,
    ArcLengthDim,
    OrdinateDim,
    DimContinue,
    Leader,
    Spline,
    AddMarkup,
    Fillet,
    Table,
    Hatch,
    Image,
}

#[derive(Debug, Clone, PartialEq)]
enum Command {
    None,
    Line {
        start: Option<Point2>,
    },
    Circle {
        center: Option<Point2>,
    },
    Arc {
        center: Option<Point2>,
        start: Option<Point2>,
    },
    Polyline {
        points: Vec<Point2>,
    },
    Rect {
        first: Option<Point2>,
    },
    Measure {
        points: Vec<Point2>,
        line: Option<(Point2, Point2)>,
    },
    Point,
    DiameterDim {
        target: Option<(Point2, f64)>,
    },
    Rotate {
        base: Option<Point2>,
    },
    Scale {
        base: Option<Point2>,
    },
    Mirror {
        first: Option<Point2>,
    },
    Match {
        source: Option<(EntityStyle, LayerId)>,
    },
    Offset {
        source: Option<(Geometry, LayerId, EntityStyle)>,
    },
    Trim,
    Extend,
    InsertBlock {
        block: String,
    },
    Break {
        target: Option<EntityId>,
        first: Option<Point2>,
    },
    Stretch {
        start: Option<Point2>,
        end: Option<Point2>,
        base: Option<Point2>,
    },
    RevisionCloud {
        points: Vec<Point2>,
    },
    Chamfer {
        d1: f64,
        d2: f64,
        trim: bool,
        first: Option<(EntityId, Point2)>,
    },
    Ellipse {
        points: Vec<Point2>,
    },
    ArcLengthDim {
        target: Option<(Point2, f64, f64, f64)>,
    },
    OrdinateDim {
        point: Option<Point2>,
    },
    DimContinue {
        last: Option<Point2>,
    },
    Leader {
        points: Vec<Point2>,
    },
    Spline {
        points: Vec<Point2>,
    },
    AddMarkup,
    Fillet {
        radius: f64,
        trim: bool,
        first: Option<(EntityId, Point2)>,
    },
    TablePlace,
    Hatch,
    Image {
        path: String,
        width: f64,
        height: f64,
        pdf_page: Option<u32>,
    },
    Move {
        base: Option<Point2>,
    },
    Copy {
        base: Option<Point2>,
    },
    Text,
    LinearDim {
        p1: Option<Point2>,
        p2: Option<Point2>,
    },
    AlignedDim {
        p1: Option<Point2>,
        p2: Option<Point2>,
    },
    AngularDim {
        vertex: Option<Point2>,
        p1: Option<Point2>,
    },
    RadiusDim {
        target: Option<(Point2, f64)>,
    },
}

struct BoxSelect {
    start_screen: Pos2,
    current_screen: Pos2,
}

struct GripDrag {
    entity: EntityId,
    grip: usize,
    origin: Point2,
    preview: Option<Geometry>,
}

/// 提取闭合图元的多边形边界（用于图案填充边界与孤岛检测）。
fn closed_polygon_for_geometry(geometry: &Geometry) -> Option<Vec<Point2>> {
    match geometry {
        Geometry::Polyline(polyline) if polyline.closed && polyline.points.len() >= 3 => {
            Some(polyline.points.clone())
        }
        Geometry::Circle(circle) => Some(
            (0..96)
                .map(|i| circle.point_at_angle(std::f64::consts::TAU * i as f64 / 96.0))
                .collect(),
        ),
        Geometry::Ellipse(ellipse) => {
            Some((0..96).map(|i| ellipse.point_at(i as f64 / 96.0)).collect())
        }
        Geometry::Spline(spline) if spline.closed => {
            let points = spline.sampled_points(12);
            (points.len() >= 3).then_some(points)
        }
        _ => None,
    }
}

fn dim_command_tag(command: &Command) -> u8 {
    match command {
        Command::LinearDim { .. } => 1,
        Command::AlignedDim { .. } => 2,
        Command::AngularDim { .. } => 3,
        Command::OrdinateDim { .. } => 4,
        Command::DimContinue { .. } => 5,
        Command::RadiusDim { .. } => 6,
        Command::DiameterDim { .. } => 7,
        Command::ArcLengthDim { .. } => 8,
        _ => 0,
    }
}

fn dim_click_role(command: &Command) -> Option<DimensionLinkRole> {
    match command {
        Command::LinearDim { p1: None, .. } | Command::AlignedDim { p1: None, .. } => {
            Some(DimensionLinkRole::Point1)
        }
        Command::LinearDim {
            p1: Some(_),
            p2: None,
            ..
        }
        | Command::AlignedDim {
            p1: Some(_),
            p2: None,
            ..
        } => Some(DimensionLinkRole::Point2),
        Command::AngularDim { vertex: None, .. } => Some(DimensionLinkRole::Vertex),
        Command::AngularDim {
            vertex: Some(_),
            p1: None,
            ..
        } => Some(DimensionLinkRole::Point1),
        Command::AngularDim {
            vertex: Some(_),
            p1: Some(_),
            ..
        } => Some(DimensionLinkRole::Point2),
        Command::OrdinateDim { point: None } => Some(DimensionLinkRole::Point1),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct LinearDimAnchor {
    last_point: Point2,
    line_point: Point2,
    axis: LinearAxis,
}

#[derive(Debug, Clone)]
struct ClipboardEntity {
    geometry: Geometry,
    style: EntityStyle,
    layer_name: String,
}

struct PendingDxfImport {
    path: PathBuf,
    started: std::time::Instant,
    rx: std::sync::mpsc::Receiver<(PathBuf, Result<cad_io::DxfImport, String>)>,
    /// 若由 MCP 桥接发起，导入完成后把结果回传给等待中的工具调用。
    bridge_reply: Option<std::sync::mpsc::SyncSender<Result<Value, String>>>,
}

/// 后台打印预览计算任务。
struct PreviewJob {
    key: print::PreviewKey,
    rx: std::sync::mpsc::Receiver<Result<print::PreviewRaw, String>>,
}

/// 后台单页/多页 PDF 导出任务。
struct PdfExportJob {
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
}

/// 批量发布结果（后台线程返回）。
struct BatchPublishOutcome {
    success: usize,
    failures: Vec<String>,
    dir: PathBuf,
}

/// 后台批量发布 PDF 任务。
struct BatchPublishJob {
    rx: std::sync::mpsc::Receiver<Result<BatchPublishOutcome, String>>,
}

/// 后台自动保存任务（恢复副本或覆盖源文件）。
struct AutosaveJob {
    doc_generation: u64,
    revision: Revision,
    path: PathBuf,
    recovery: bool,
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
}

struct CadApp {
    doc: Document,
    camera: Camera2d,
    scene: SharedArc<SceneSnapshot>,
    scene_doc_generation: u64,
    scene_revision: Option<Revision>,
    doc_generation: u64,
    /// 多文档标签页：非活动标签列表与当前活动标签在全部标签中的视觉位置。
    tabs: Vec<DocumentTab>,
    active_tab_index: usize,
    next_untitled_no: usize,
    untitled_no: usize,
    current_path: Option<PathBuf>,
    saved_revision: Revision,
    status: String,
    cursor_world: Option<Point2>,
    pending_fit: bool,
    last_canvas: [f64; 2],
    // 编辑状态
    command: Command,
    selection: Vec<EntityId>,
    snap_enabled: bool,
    current_snap: Option<SnapResult>,
    box_select: Option<BoxSelect>,
    grip_drag: Option<GripDrag>,
    hover_grip: Option<(EntityId, usize)>,
    pan_active: bool,
    // 图层与样式
    current_layer: LayerId,
    /// 正在行内重命名的图层：`(图层句柄, 名称编辑缓冲)`。
    layer_rename: Option<(LayerId, String)>,
    /// 正在编辑的文字实体内容缓冲。
    text_edit: Option<(EntityId, String)>,
    block_attr_edit: Option<(EntityId, String, String)>,
    block_attr_dialog: Option<ui::BlockAttributeDialogState>,
    window_title: String,
    // 新界面状态
    ribbon_tab: usize,
    ribbon_tab_anim_start: f64,
    cmd_input: String,
    cmd_history: Vec<String>,
    cmd_history_index: Option<usize>,
    cmd_history_window: bool,
    last_command: Option<String>,
    fullscreen: bool,
    space_pan_gesture: bool,
    toast: Option<(String, f64)>,
    ortho_on: bool,
    grid_on: bool,
    grid_snap_on: bool,
    polar_on: bool,
    dyn_input_on: bool,
    prop_open: [bool; 4],
    color_picker: Option<ui::ColorPickerState>,
    color_picker_fresh: bool,
    zoom_window: bool,
    measure_result: Option<String>,
    inspector_pinned: bool,
    /// 右侧内容面板（特性 / AI 助手 / 系统资源）是否展开；最右侧图标栏始终可见并用于切换。
    right_panel_open: bool,
    /// 右侧面板是否切到「系统资源」标签页（与 `agent.open` 互斥）。
    right_tab_system: bool,
    sys_monitor: sys_monitor::SysMonitor,
    clipboard: Vec<ClipboardEntity>,
    clipboard_serial: usize,
    dyn_input_editing: bool,
    dyn_input_buf: String,
    dyn_input_anchor: Option<Pos2>,
    insert_block: Option<String>,
    block_insert_dialog: bool,
    block_create: Option<ui::BlockCreateDialog>,
    print_preview: bool,
    print_setup: print::PrintSetup,
    print_preview_cache: Option<print::PreviewCache>,
    preview_job: Option<PreviewJob>,
    preview_error: Option<(print::PreviewKey, String)>,
    pdf_export_job: Option<PdfExportJob>,
    batch_publish_job: Option<BatchPublishJob>,
    batch_publish_result: Option<ui::BatchPublishResultDialog>,
    autosave_job: Option<AutosaveJob>,
    options_dialog: bool,
    settings_page: usize,
    units_dialog: bool,
    page_setup_dialog: bool,
    named_views_dialog: bool,
    named_view_name: String,
    layer_states_dialog: bool,
    layer_state_name: String,
    audit_report: Option<String>,
    snap_tolerance_px: f64,
    array_dialog: Option<ui::ArrayDialogState>,
    chamfer_dialog: Option<ui::ChamferDialogState>,
    chamfer_d1: f64,
    chamfer_d2: f64,
    chamfer_trim: bool,
    pending_image_export: Option<PathBuf>,
    last_canvas_rect: Rect,
    last_linear_dim: Option<LinearDimAnchor>,
    pending_dim_links: Vec<DimensionLink>,
    pending_dim_tag: u8,
    pending_dim_target_entity: Option<EntityId>,
    markup_manager: bool,
    markup_input: Option<ui::MarkupInputState>,
    field_dialog: bool,
    style_manager: Option<ui::StyleManagerState>,
    fillet_dialog: Option<ui::FilletDialogState>,
    fillet_radius: f64,
    fillet_trim: bool,
    table_dialog: Option<ui::TableDialogState>,
    layout_dialog: Option<ui::LayoutEditorState>,
    sheets_dialog: bool,
    sheet_title_draft: String,
    compare_report: Option<String>,
    xref_dialog: bool,
    show_constraints: bool,
    geo_constraint_dialog: bool,
    dim_constraint_dialog: Option<ui::DimConstraintDialogState>,
    constraint_delete_dialog: bool,
    parameter_dialog: bool,
    param_name: String,
    param_expr: String,
    param_error: Option<String>,
    // 内置 AI 助手
    agent: agent::AgentState,
    agent_tx: std::sync::mpsc::Sender<agent::AgentHttpEvent>,
    agent_rx: std::sync::mpsc::Receiver<agent::AgentHttpEvent>,
    agent_next_request: u64,
    agent_active_request: Option<u64>,
    agent_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    model_fetch_tx: std::sync::mpsc::Sender<Result<Vec<String>, String>>,
    model_fetch_rx: std::sync::mpsc::Receiver<Result<Vec<String>, String>>,
    model_fetch_pending: bool,
    fetched_models: Vec<String>,
    model_fetch_error: Option<String>,
    agent_add_model_dialog: Option<settings::AgentAddModelState>,
    // 自动保存与退出确认
    force_unsaved: bool,
    last_autosave_time: f64,
    last_autosave_revision: Option<Revision>,
    last_autosave_file: Option<PathBuf>,
    autosave_untitled_id: Option<String>,
    close_confirm_open: bool,
    allow_close: bool,
    recovery_files: Vec<PathBuf>,
    // MCP 服务子进程（由 RustCAD 自动启动/停止）
    mcp_child: Option<mcp::service::ManagedMcp>,
    mcp_error: Option<String>,
    // MCP 本地桥接（cad-mcp 转发工具调用到当前 GUI 文档）
    mcp_bridge: Option<mcp::bridge::BridgeServer>,
    mcp_bridge_rx: Option<std::sync::mpsc::Receiver<mcp::bridge::BridgeRequest>>,
    // 后台 DXF 导入与导入告警
    pending_dxf_import: Option<PendingDxfImport>,
    dxf_import_warnings: Option<Vec<String>>,
    /// 渲染器是否因当前视口线段过多而截断显示（由 wgpu 回调写入）。
    render_truncated: SharedArc<std::sync::atomic::AtomicBool>,
    /// 等待用户确认关闭的标签页（视觉索引）。
    pending_close_tab: Option<usize>,
    /// 是否显示 MCP 启动失败提示框。
    mcp_error_dialog: bool,
}

impl CadApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let startup_settings = settings::get();
        settings::apply_theme(&cc.egui_ctx, &startup_settings);

        if let Some(render_state) = cc.wgpu_render_state.as_ref() {
            let renderer = LineRenderer::new(
                &render_state.device,
                &render_state.queue,
                render_state.target_format,
                1,
            );
            render_state
                .renderer
                .write()
                .callback_resources
                .insert(renderer);
        } else {
            tracing::error!("wgpu render state unavailable; canvas will not render");
        }

        let doc = Document::new();
        let current_layer = doc.default_layer();
        let (agent_tx, agent_rx) = std::sync::mpsc::channel();
        let (model_fetch_tx, model_fetch_rx) = std::sync::mpsc::channel();
        let (mcp_bridge, mcp_bridge_rx) = match mcp::bridge::start(cc.egui_ctx.clone()) {
            Ok((server, rx)) => (Some(server), Some(rx)),
            Err(error) => {
                tracing::warn!("MCP 本地桥接服务启动失败：{error}");
                (None, None)
            }
        };
        let mut app = Self {
            doc,
            camera: Camera2d::default(),
            scene: SharedArc::new(SceneSnapshot::empty()),
            scene_doc_generation: 0,
            scene_revision: None,
            doc_generation: 0,
            tabs: Vec::new(),
            active_tab_index: 0,
            next_untitled_no: 2,
            untitled_no: 1,
            current_path: None,
            saved_revision: Revision::INITIAL,
            status: String::new(),
            cursor_world: None,
            pending_fit: false,
            last_canvas: [1280.0 - 16.0, 800.0 - 80.0],
            command: Command::None,
            selection: Vec::new(),
            snap_enabled: startup_settings.snap_enabled,
            current_snap: None,
            box_select: None,
            grip_drag: None,
            hover_grip: None,
            pan_active: false,
            current_layer,
            layer_rename: None,
            text_edit: None,
            block_attr_edit: None,
            block_attr_dialog: None,
            window_title: String::new(),
            ribbon_tab: 0,
            ribbon_tab_anim_start: 0.0,
            cmd_input: String::new(),
            cmd_history: Vec::new(),
            cmd_history_index: None,
            cmd_history_window: false,
            last_command: None,
            fullscreen: false,
            space_pan_gesture: false,
            toast: None,
            ortho_on: startup_settings.ortho_on,
            grid_on: startup_settings.grid_on,
            grid_snap_on: startup_settings.grid_snap_on,
            polar_on: startup_settings.polar_on,
            dyn_input_on: startup_settings.dyn_input_on,
            prop_open: [true; 4],
            color_picker: None,
            color_picker_fresh: false,
            zoom_window: false,
            measure_result: None,
            inspector_pinned: false,
            right_panel_open: true,
            right_tab_system: false,
            sys_monitor: sys_monitor::SysMonitor::new(),
            clipboard: Vec::new(),
            clipboard_serial: 0,
            dyn_input_editing: false,
            dyn_input_buf: String::new(),
            dyn_input_anchor: None,
            insert_block: None,
            block_insert_dialog: false,
            block_create: None,
            print_preview: false,
            print_setup: print::PrintSetup {
                paper: print::PaperSize::ALL[startup_settings.print_paper.min(3)],
                landscape: startup_settings.print_landscape,
                margin_mm: startup_settings.print_margin_mm,
            },
            print_preview_cache: None,
            preview_job: None,
            preview_error: None,
            pdf_export_job: None,
            batch_publish_job: None,
            batch_publish_result: None,
            autosave_job: None,
            options_dialog: false,
            settings_page: 0,
            units_dialog: false,
            page_setup_dialog: false,
            named_views_dialog: false,
            named_view_name: String::new(),
            layer_states_dialog: false,
            layer_state_name: String::new(),
            audit_report: None,
            snap_tolerance_px: startup_settings.snap_tolerance_px,
            array_dialog: None,
            chamfer_dialog: None,
            chamfer_d1: 5.0,
            chamfer_d2: 5.0,
            chamfer_trim: true,
            pending_image_export: None,
            last_canvas_rect: Rect::from_min_size(Pos2::new(0.0, 0.0), vec2(1.0, 1.0)),
            last_linear_dim: None,
            pending_dim_links: Vec::new(),
            pending_dim_tag: 0,
            pending_dim_target_entity: None,
            markup_manager: false,
            markup_input: None,
            field_dialog: false,
            style_manager: None,
            fillet_dialog: None,
            fillet_radius: 5.0,
            fillet_trim: true,
            table_dialog: None,
            layout_dialog: None,
            sheets_dialog: false,
            sheet_title_draft: String::new(),
            compare_report: None,
            xref_dialog: false,
            show_constraints: startup_settings.show_constraints,
            geo_constraint_dialog: false,
            dim_constraint_dialog: None,
            constraint_delete_dialog: false,
            parameter_dialog: false,
            param_name: String::new(),
            param_expr: String::new(),
            param_error: None,
            agent: agent::AgentState::default(),
            agent_tx,
            agent_rx,
            agent_next_request: 0,
            agent_active_request: None,
            agent_cancel: None,
            model_fetch_tx,
            model_fetch_rx,
            model_fetch_pending: false,
            fetched_models: Vec::new(),
            model_fetch_error: None,
            agent_add_model_dialog: None,
            force_unsaved: false,
            last_autosave_time: 0.0,
            last_autosave_revision: None,
            last_autosave_file: None,
            autosave_untitled_id: None,
            close_confirm_open: false,
            allow_close: false,
            recovery_files: Vec::new(),
            mcp_child: None,
            mcp_error: None,
            mcp_bridge,
            mcp_bridge_rx,
            pending_dxf_import: None,
            dxf_import_warnings: None,
            render_truncated: SharedArc::new(std::sync::atomic::AtomicBool::new(false)),
            pending_close_tab: None,
            mcp_error_dialog: false,
        };

        if let Some(path) = std::env::args().nth(1) {
            app.open_path(Path::new(&path));
        } else {
            app.status = "就绪：从工具栏选择绘图工具，或 文件 → 打开工程…".to_string();
            let files = Self::list_recovery_files();
            if !files.is_empty() {
                app.recovery_files = files;
            }
        }
        if settings::get().mcp_enabled {
            app.sync_mcp_service(&cc.egui_ctx, false);
        }
        app
    }

    // ---------- 场景同步 / 状态维护 ----------

    fn build_scene(&self) -> SceneSnapshot {
        let ctx = crate::field::context_for(&self.doc, self.current_path.as_deref());
        SceneSnapshot::from_document_with(&self.doc, |text| crate::field::expand(text, &ctx))
    }

    fn rebuild_scene_full(&mut self) {
        self.scene = SharedArc::new(self.build_scene());
        self.scene_doc_generation = self.doc_generation;
        self.scene_revision = Some(self.doc.revision());
        // 全量快照已包含当前全部变更，丢弃未消费的 ChangeSet 以对齐增量基线
        let _ = self.doc.take_changes();
    }

    fn sync_scene(&mut self) {
        let revision = self.doc.revision();
        if self.scene_doc_generation != self.doc_generation {
            self.rebuild_scene_full();
            return;
        }
        if self.scene_revision == Some(revision) {
            return;
        }
        let changes = self.doc.take_changes();
        if let Some(previous_revision) = self.scene_revision {
            if previous_revision != revision && !changes.is_empty() {
                let ctx = crate::field::context_for(&self.doc, self.current_path.as_deref());
                let doc = &self.doc;
                let snapshot = SharedArc::make_mut(&mut self.scene);
                if snapshot
                    .apply_incremental(doc, &changes, |text| crate::field::expand(text, &ctx))
                {
                    self.scene_revision = Some(revision);
                    return;
                }
            }
        }
        self.rebuild_scene_full();
    }

    fn prune_selection(&mut self) {
        let doc = &self.doc;
        self.selection.retain(|id| {
            doc.entity(*id).is_some_and(|entity| {
                doc.layer(entity.layer())
                    .is_some_and(|layer| layer.is_visible() && !layer.is_locked())
            })
        });
    }

    /// 当前图层被删除（如撤销了新建图层）时回退到默认图层。
    fn ensure_current_layer(&mut self) {
        if self.doc.layer(self.current_layer).is_none() {
            self.current_layer = self.doc.default_layer();
        }
        if self
            .layer_rename
            .as_ref()
            .is_some_and(|(id, _)| self.doc.layer(*id).is_none())
        {
            self.layer_rename = None;
        }
    }

    fn reset_interaction(&mut self) {
        self.command = Command::None;
        self.box_select = None;
        self.grip_drag = None;
        self.hover_grip = None;
        self.current_snap = None;
        self.text_edit = None;
        self.zoom_window = false;
        self.measure_result = None;
        self.dyn_input_editing = false;
        self.dyn_input_buf.clear();
        self.dyn_input_anchor = None;
    }

    fn after_history_change(&mut self) {
        self.reset_interaction();
        self.ensure_current_layer();
        self.prune_selection();
    }

    fn zoom_tol(&self, pixels: f64) -> f64 {
        pixels / self.camera.zoom
    }

    fn screen_to_world(&self, pos: Pos2, rect: &Rect) -> Point2 {
        self.camera.screen_to_world(
            [(pos.x - rect.left()) as f64, (pos.y - rect.top()) as f64],
            [rect.width() as f64, rect.height() as f64],
        )
    }

    fn world_to_screen(&self, world: Point2, rect: &Rect) -> Pos2 {
        let s = self
            .camera
            .world_to_screen(world, [rect.width() as f64, rect.height() as f64]);
        Pos2::new(rect.left() + s[0] as f32, rect.top() + s[1] as f32)
    }

    // ---------- 文件 ----------

    fn is_dirty(&self) -> bool {
        self.doc.revision() != self.saved_revision || self.force_unsaved
    }

    fn repeat_last_command(&mut self, ctx: &egui::Context) {
        if !matches!(self.command, Command::None) {
            return;
        }
        let Some(command) = self.last_command.clone() else {
            return;
        };
        self.execute_command(ctx, &command);
    }

    /// 是否有模态/浮动对话框打开，此时键盘输入不应被命令行捕获。
    fn command_type_blocked(&self) -> bool {
        self.options_dialog
            || self.units_dialog
            || self.page_setup_dialog
            || self.named_views_dialog
            || self.layer_states_dialog
            || self.markup_manager
            || self.field_dialog
            || self.style_manager.is_some()
            || self.table_dialog.is_some()
            || self.layout_dialog.is_some()
            || self.sheets_dialog
            || self.xref_dialog
            || self.geo_constraint_dialog
            || self.dim_constraint_dialog.is_some()
            || self.constraint_delete_dialog
            || self.parameter_dialog
            || self.print_preview
            || self.close_confirm_open
            || !self.recovery_files.is_empty()
            || self.audit_report.is_some()
            || self.compare_report.is_some()
            || self.markup_input.is_some()
            || self.block_create.is_some()
            || self.block_insert_dialog
            || self.agent_add_model_dialog.is_some()
            || self.array_dialog.is_some()
            || self.chamfer_dialog.is_some()
            || self.fillet_dialog.is_some()
            || self.pending_dxf_import.is_some()
            || self.dxf_import_warnings.is_some()
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("RustCAD 工程 (*.rcad)", &["rcad"])
            .pick_file()
        {
            self.open_in_new_tab(ctx, &path);
        }
    }

    fn import_dxf_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DXF 图形交换文件 (*.dxf)", &["dxf"])
            .pick_file()
        else {
            return;
        };
        self.start_dxf_import(ctx, path);
    }

    /// 在后台线程导入 DXF，避免大文件阻塞 UI 主线程。
    fn start_dxf_import(&mut self, ctx: &egui::Context, path: PathBuf) {
        if let Err(error) = self.spawn_dxf_import(ctx, path, None) {
            self.toast_message(ctx, error);
        }
    }

    fn spawn_dxf_import(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        bridge_reply: Option<std::sync::mpsc::SyncSender<Result<Value, String>>>,
    ) -> Result<(), String> {
        if self.pending_dxf_import.is_some() {
            return Err("正在导入 DXF，请稍候…".to_string());
        }
        let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, Result<cad_io::DxfImport, String>)>();
        let thread_path = path.clone();
        let repaint_ctx = ctx.clone();
        std::thread::Builder::new()
            .name("dxf-import".to_string())
            .spawn(move || {
                let result =
                    cad_io::import_dxf_file(&thread_path).map_err(|error| error.to_string());
                let _ = tx.send((thread_path, result));
                repaint_ctx.request_repaint();
            })
            .map_err(|error| format!("无法启动导入线程: {error}"))?;
        self.status = format!(
            "正在导入 DXF：{}…",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("文件")
        );
        self.pending_dxf_import = Some(PendingDxfImport {
            path,
            started: std::time::Instant::now(),
            rx,
            bridge_reply,
        });
        Ok(())
    }

    fn poll_dxf_import(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_dxf_import.as_ref() else {
            return;
        };
        match pending.rx.try_recv() {
            Ok((path, result)) => {
                let pending = self
                    .pending_dxf_import
                    .take()
                    .expect("pending import must exist");
                match result {
                    Ok(import) => {
                        let warnings_snapshot = import.warnings.clone();
                        let entity_count = import.document.entity_count();
                        let layer_count = import.document.layer_count();
                        self.finish_dxf_import(path.clone(), import);
                        if let Some(reply) = pending.bridge_reply {
                            let warnings: Vec<String> =
                                warnings_snapshot.into_iter().take(30).collect();
                            let _ = reply.send(Ok(json!({
                                "ok": true,
                                "format": "dxf",
                                "path": path.display().to_string(),
                                "entity_count": entity_count,
                                "layer_count": layer_count,
                                "warnings": warnings,
                            })));
                        }
                    }
                    Err(error) => {
                        self.status = format!("导入 DXF 失败: {error}");
                        self.toast_message(ctx, format!("导入 DXF 失败：{error}"));
                        if let Some(reply) = pending.bridge_reply {
                            let _ = reply
                                .send(Err(format!("导入 DXF 失败（{}）：{error}", path.display())));
                        }
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let pending = self.pending_dxf_import.take();
                self.status = "导入 DXF 失败：后台线程异常退出".to_string();
                self.toast_message(ctx, "导入 DXF 失败");
                if let Some(reply) = pending.and_then(|pending| pending.bridge_reply) {
                    let _ = reply.send(Err("导入 DXF 失败：后台线程异常退出".to_string()));
                }
            }
        }
    }

    fn finish_dxf_import(&mut self, path: PathBuf, import: cad_io::DxfImport) {
        let warnings = import.warnings;
        let entity_count = import.document.entity_count();
        self.install_loaded_document(import.document, None, true);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("DXF")
            .to_string();
        if warnings.is_empty() {
            self.status = format!("已导入 {name}（{entity_count} 个实体）");
        } else {
            for warning in &warnings {
                tracing::warn!(%warning, "dxf import warning");
            }
            self.status = format!(
                "已导入 {name}（{entity_count} 个实体，{} 条提示）",
                warnings.len()
            );
            self.dxf_import_warnings = Some(warnings);
        }
    }

    fn export_dxf_dialog(&mut self) {
        let default_name = self
            .current_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
            .map(|stem| format!("{stem}.dxf"))
            .unwrap_or_else(|| "未命名.dxf".to_string());
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DXF 图形交换文件 (*.dxf)", &["dxf"])
            .set_file_name(default_name)
            .save_file()
        else {
            return;
        };
        let path = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dxf"))
        {
            path
        } else {
            path.with_extension("dxf")
        };
        match cad_io::export_dxf_file(&self.doc, &path) {
            Ok(_) => self.status = format!("已导出 DXF 到 {}", path.display()),
            Err(error) => {
                self.status = format!("导出 DXF 失败: {error}");
                tracing::warn!(%error, "dxf export failed");
            }
        }
    }

    fn open_path(&mut self, path: &Path) {
        match load_from_file(path) {
            Ok(doc) => {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("工程");
                let count = doc.entity_count();
                self.install_loaded_document(doc, Some(path.to_path_buf()), false);
                settings::add_recent_file(path);
                self.status = format!("已打开 {name}（{count} 个实体）");
            }
            Err(error) => {
                self.status = format!("打开失败: {error}");
                tracing::warn!(%error, "failed to open project");
            }
        }
    }

    fn install_loaded_document(
        &mut self,
        doc: Document,
        path: Option<PathBuf>,
        force_unsaved: bool,
    ) {
        self.doc = doc;
        self.current_path = path;
        self.doc_generation = self.doc_generation.wrapping_add(1);
        self.saved_revision = self.doc.revision();
        self.force_unsaved = force_unsaved;
        self.remove_current_autosave();
        self.last_autosave_revision = None;
        self.last_autosave_time = 0.0;
        self.selection.clear();
        self.reset_interaction();
        self.current_layer = self.doc.default_layer();
        self.layer_rename = None;
        self.text_edit = None;
        self.insert_block = None;
        self.block_insert_dialog = false;
        self.block_create = None;
        self.print_preview = false;
        self.options_dialog = false;
        self.units_dialog = false;
        self.page_setup_dialog = false;
        self.named_views_dialog = false;
        self.layer_states_dialog = false;
        self.audit_report = None;
        self.array_dialog = None;
        self.chamfer_dialog = None;
        self.pending_image_export = None;
        self.last_linear_dim = None;
        self.markup_manager = false;
        self.markup_input = None;
        self.field_dialog = false;
        self.style_manager = None;
        self.fillet_dialog = None;
        self.table_dialog = None;
        self.layout_dialog = None;
        self.sheets_dialog = false;
        self.sheet_title_draft.clear();
        self.compare_report = None;
        self.xref_dialog = false;
        self.geo_constraint_dialog = false;
        self.dim_constraint_dialog = None;
        self.constraint_delete_dialog = false;
        self.parameter_dialog = false;
        self.param_error = None;
        self.pending_fit = true;
        if let Some(path) = self.current_path.clone() {
            settings::add_recent_file(&path);
        }
    }

    fn restore_recovered_document(&mut self, path: &Path) -> bool {
        match load_from_file(path) {
            Ok(doc) => {
                let count = doc.entity_count();
                let recovered_path = path.to_path_buf();
                self.install_loaded_document(doc, None, true);
                self.last_autosave_file = Some(recovered_path);
                self.autosave_untitled_id = None;
                self.status = format!("已从自动保存恢复（{count} 个实体），请另存为工程文件");
                true
            }
            Err(error) => {
                self.status = format!("恢复自动保存失败: {error}");
                tracing::warn!(%error, "failed to restore autosave");
                false
            }
        }
    }

    fn remove_current_autosave(&mut self) {
        if let Some(path) = self.last_autosave_file.take() {
            if path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
        self.autosave_untitled_id = None;
    }

    fn autosave_file_for_current(&mut self) -> PathBuf {
        let dir = settings::autosave_dir();
        if let Some(path) = self.current_path.as_ref() {
            let absolute = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("drawing");
            let safe: String = stem
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(32)
                .collect();
            let safe = if safe.is_empty() {
                "drawing".to_string()
            } else {
                safe
            };
            let hash = fnv1a_hash(absolute.to_string_lossy().to_lowercase().as_bytes());
            dir.join(format!("{safe}_{hash:08x}.rcad"))
        } else {
            if self.autosave_untitled_id.is_none() {
                static UNTITLED_COUNTER: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                let millis = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let seq = UNTITLED_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.autosave_untitled_id = Some(format!("untitled_{millis}_{seq}"));
            }
            dir.join(format!(
                "{}.rcad",
                self.autosave_untitled_id.as_deref().unwrap_or("untitled")
            ))
        }
    }

    fn list_recovery_files() -> Vec<PathBuf> {
        let dir = settings::autosave_dir();
        let mut files = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("rcad"))
                {
                    files.push(path);
                }
            }
        }
        // 兼容旧版本固定文件 %APPDATA%/RustCAD/autosave.rcad
        if let Some(legacy) = settings::default_autosave_dir()
            .parent()
            .map(|parent| parent.join("autosave.rcad"))
        {
            if legacy.is_file() && !files.contains(&legacy) {
                files.push(legacy);
            }
        }
        files.sort_by(|a, b| {
            let ta = std::fs::metadata(a).and_then(|m| m.modified()).ok();
            let tb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
            tb.cmp(&ta)
        });
        files
    }

    fn current_preview_key(&self) -> print::PreviewKey {
        print::PreviewKey::new(
            self.doc_generation,
            self.doc.revision().value(),
            &self.print_setup,
            self.current_path.as_deref(),
        )
    }

    fn spawn_preview_job(&mut self, ctx: &egui::Context, key: print::PreviewKey) {
        if self.preview_job.as_ref().is_some_and(|job| job.key == key) {
            return;
        }
        let project = self.doc.to_project();
        let setup = self.print_setup;
        let worker_key = key.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("print-preview".to_string())
            .spawn(move || {
                let result = Document::from_project(project)
                    .map_err(|error| format!("重建文档快照失败: {error}"))
                    .map(|doc| print::compute_preview(&doc, &setup, worker_key));
                let _ = tx.send(result);
                repaint_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.preview_job = Some(PreviewJob { key, rx });
                self.preview_error = None;
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(error) => {
                let message = format!("无法启动打印预览线程: {error}");
                tracing::warn!(%error, "failed to spawn print preview thread");
                self.status = message.clone();
                self.preview_error = Some((key, message));
            }
        }
    }

    fn poll_preview_job(&mut self, ctx: &egui::Context) {
        let Some(job) = self.preview_job.as_ref() else {
            return;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let Some(job) = self.preview_job.take() else {
                    return;
                };
                if !self.print_preview || self.current_preview_key() != job.key {
                    return;
                }
                match result {
                    Ok(raw) => {
                        self.print_preview_cache = Some(print::upload_preview_cache(ctx, raw));
                        self.preview_error = None;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to build print preview");
                        self.status = format!("生成打印预览失败: {error}");
                        self.preview_error = Some((job.key, error));
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let Some(job) = self.preview_job.take() else {
                    return;
                };
                let error = "打印预览后台线程异常退出".to_string();
                tracing::warn!("print preview worker thread exited unexpectedly");
                self.status = error.clone();
                self.preview_error = Some((job.key, error));
            }
        }
    }

    /// 提交后台 PDF 导出任务；返回是否成功提交。
    fn spawn_pdf_export(
        &mut self,
        ctx: &egui::Context,
        description: &str,
        success_message: String,
        path: PathBuf,
        layouts: bool,
    ) -> bool {
        if self.pdf_export_job.is_some() || self.batch_publish_job.is_some() {
            self.toast_message(ctx, "正在导出 PDF，请稍候…");
            return false;
        }
        let project = self.doc.to_project();
        let setup = self.print_setup;
        let worker_path = path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("pdf-export".to_string())
            .spawn(move || {
                let result = print::write_pdf_snapshot(project, setup, &worker_path, layouts)
                    .map(|()| success_message);
                let _ = tx.send(result);
                repaint_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.pdf_export_job = Some(PdfExportJob { rx });
                self.status = format!("正在{description}…");
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
                true
            }
            Err(error) => {
                let message = format!("无法启动 PDF 导出线程: {error}");
                tracing::warn!(%error, "failed to spawn PDF export thread");
                self.status = message.clone();
                self.toast_message(ctx, message);
                false
            }
        }
    }

    fn poll_pdf_jobs(&mut self, ctx: &egui::Context) {
        if let Some(job) = self.pdf_export_job.as_ref() {
            match job.rx.try_recv() {
                Ok(Ok(message)) => {
                    self.pdf_export_job = None;
                    tracing::info!(%message, "pdf export finished");
                    self.status = message.clone();
                    self.toast_message(ctx, message);
                }
                Ok(Err(error)) => {
                    self.pdf_export_job = None;
                    tracing::warn!(%error, "pdf export failed");
                    self.status = error.clone();
                    self.toast_message(ctx, format!("PDF 导出失败：{error}"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pdf_export_job = None;
                    let error = "PDF 导出后台线程异常退出".to_string();
                    tracing::warn!("pdf export worker thread exited unexpectedly");
                    self.status = error.clone();
                    self.toast_message(ctx, format!("PDF 导出失败：{error}"));
                }
            }
        }
        if let Some(job) = self.batch_publish_job.as_ref() {
            match job.rx.try_recv() {
                Ok(Ok(outcome)) => {
                    self.batch_publish_job = None;
                    let BatchPublishOutcome {
                        success,
                        failures,
                        dir,
                    } = outcome;
                    let message = if failures.is_empty() {
                        format!("批量发布完成：{success} 个 PDF → {}", dir.display())
                    } else {
                        format!(
                            "批量发布完成：成功 {success}，失败 {}（{}）",
                            failures.len(),
                            failures[0]
                        )
                    };
                    self.status = message.clone();
                    if failures.is_empty() {
                        tracing::info!(success, "batch PDF publish finished");
                    } else {
                        tracing::warn!(
                            success,
                            failed = failures.len(),
                            "batch PDF publish finished with failures"
                        );
                    }
                    self.toast_message(ctx, message);
                    if !failures.is_empty() {
                        self.batch_publish_result = Some(ui::BatchPublishResultDialog {
                            output_dir: dir.display().to_string(),
                            success,
                            failures,
                        });
                    }
                }
                Ok(Err(error)) => {
                    self.batch_publish_job = None;
                    tracing::warn!(%error, "batch PDF publish failed");
                    self.status = format!("批量发布失败: {error}");
                    self.toast_message(ctx, format!("批量发布失败：{error}"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.batch_publish_job = None;
                    let error = "批量发布 PDF 后台线程异常退出".to_string();
                    tracing::warn!("batch PDF publish thread exited unexpectedly");
                    self.status = error.clone();
                    self.toast_message(ctx, format!("批量发布失败：{error}"));
                }
            }
        }
    }

    fn spawn_autosave_job(&mut self, ctx: &egui::Context, path: PathBuf, recovery: bool) {
        if self.autosave_job.is_some() {
            return;
        }
        let project = self.doc.to_project();
        let revision = self.doc.revision();
        let doc_generation = self.doc_generation;
        let backup = settings::backup_on_save() && !recovery;
        let worker_path = path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("autosave".to_string())
            .spawn(move || {
                let result: Result<(), String> = {
                    if backup && worker_path.exists() {
                        let mut backup_path = worker_path.as_os_str().to_os_string();
                        backup_path.push(".bak");
                        if let Err(error) = std::fs::copy(&worker_path, PathBuf::from(backup_path))
                        {
                            tracing::warn!(%error, "autosave backup copy failed");
                        }
                    }
                    cad_io::save_project_to_file(&project, &worker_path)
                        .map_err(|error| error.to_string())
                };
                let _ = tx.send(result);
                repaint_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                if recovery {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("autosave.rcad");
                    self.status = format!("正在自动保存恢复副本：{name}");
                } else {
                    self.status = format!("正在自动保存 {}", path.display());
                }
                self.autosave_job = Some(AutosaveJob {
                    doc_generation,
                    revision,
                    path,
                    recovery,
                    rx,
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            Err(error) => {
                let message = format!("无法启动自动保存线程: {error}");
                tracing::warn!(%error, "failed to spawn autosave thread");
                self.status = message.clone();
                self.toast_message(ctx, message);
            }
        }
    }

    fn poll_autosave_job(&mut self, ctx: &egui::Context) {
        let Some(job) = self.autosave_job.as_ref() else {
            return;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let Some(job) = self.autosave_job.take() else {
                    return;
                };
                let same_generation = job.doc_generation == self.doc_generation;
                match result {
                    Ok(()) => {
                        if !same_generation {
                            tracing::info!(
                                path = %job.path.display(),
                                "background autosave finished for an inactive document"
                            );
                            return;
                        }
                        if job.recovery {
                            // 自动保存期间用户又手动保存过：文档已干净，恢复副本无需保留
                            if self.current_path.is_some() && !self.is_dirty() {
                                let _ = std::fs::remove_file(&job.path);
                                return;
                            }
                            let old = self.last_autosave_file.replace(job.path.clone());
                            if let Some(old_path) = old {
                                if old_path != job.path {
                                    let _ = std::fs::remove_file(old_path);
                                }
                            }
                            self.last_autosave_revision = Some(job.revision);
                            let name = job
                                .path
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("autosave.rcad");
                            self.status = format!("已自动保存恢复副本：{name}");
                            tracing::info!(path = %job.path.display(), "autosave written");
                        } else {
                            if job.revision.value() >= self.saved_revision.value() {
                                self.saved_revision = job.revision;
                            }
                            if self.doc.revision() == job.revision {
                                self.force_unsaved = false;
                            }
                            self.last_autosave_revision = Some(job.revision);
                            self.last_autosave_time = ctx.input(|input| input.time);
                            self.status = format!("已自动保存 {}", job.path.display());
                            tracing::info!(path = %job.path.display(), "autosave written");
                        }
                    }
                    Err(error) => {
                        self.status = format!("自动保存失败: {error}");
                        tracing::warn!(%error, "autosave failed");
                        self.toast_message(ctx, format!("自动保存失败：{error}；详见日志目录"));
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.autosave_job = None;
                let error = "自动保存后台线程异常退出".to_string();
                tracing::warn!("autosave worker thread exited unexpectedly");
                self.status = format!("自动保存失败: {error}");
                self.toast_message(ctx, format!("自动保存失败：{error}；详见日志目录"));
            }
        }
    }

    fn handle_autosave(&mut self, ctx: &egui::Context) {
        if !settings::autosave_enabled() || self.autosave_job.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if self.last_autosave_time <= 0.0 {
            self.last_autosave_time = now;
            return;
        }
        let interval = settings::autosave_interval_secs().max(10) as f64;
        if now - self.last_autosave_time < interval {
            return;
        }
        self.last_autosave_time = now;
        if !self.is_dirty() {
            return;
        }
        if self.last_autosave_revision == Some(self.doc.revision()) {
            return;
        }
        if settings::autosave_mode() == settings::AutoSaveMode::OverwriteSource {
            if let Some(path) = self.current_path.clone() {
                self.spawn_autosave_job(ctx, path, false);
                return;
            }
        }
        let path = self.autosave_file_for_current();
        if let Some(parent) = path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                self.status = format!("自动保存失败: 无法创建目录（{error}）");
                tracing::warn!(%error, "autosave directory creation failed");
                self.toast_message(
                    ctx,
                    format!("自动保存失败：无法创建目录（{error}）；详见日志目录"),
                );
                return;
            }
        }
        self.spawn_autosave_job(ctx, path, true);
    }

    fn reload(&mut self) {
        if let Some(path) = self.current_path.clone() {
            self.open_path(&path);
        }
    }

    fn save_current(&mut self) -> bool {
        match self.current_path.clone() {
            Some(path) => self.save_to_path(&path),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) -> bool {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("RustCAD 工程 (*.rcad)", &["rcad"])
            .set_file_name("未命名.rcad")
            .save_file()
        else {
            return false;
        };
        let path = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rcad"))
        {
            path
        } else {
            path.with_extension("rcad")
        };
        self.save_to_path(&path)
    }

    fn save_to_path(&mut self, path: &Path) -> bool {
        if settings::backup_on_save() && path.exists() {
            let mut backup = path.as_os_str().to_os_string();
            backup.push(".bak");
            let _ = std::fs::copy(path, PathBuf::from(backup));
        }
        match save_to_file(&self.doc, path) {
            Ok(()) => {
                self.current_path = Some(path.to_path_buf());
                self.saved_revision = self.doc.revision();
                self.force_unsaved = false;
                self.last_autosave_revision = None;
                self.last_autosave_time = 0.0;
                self.remove_current_autosave();
                settings::add_recent_file(path);
                self.status = format!("已保存 {}", path.display());
                true
            }
            Err(error) => {
                self.status = format!("保存失败: {error}");
                tracing::warn!(%error, "failed to save project");
                false
            }
        }
    }

    // ---------- 历史 / 工具切换 ----------

    fn undo(&mut self) {
        match self.doc.undo() {
            Some(_) => {
                self.after_history_change();
                self.status = "已撤销".to_string();
            }
            None => self.status = "没有可撤销的操作".to_string(),
        }
    }

    fn redo(&mut self) {
        match self.doc.redo() {
            Some(_) => {
                self.after_history_change();
                self.status = "已重做".to_string();
            }
            None => self.status = "没有可重做的操作".to_string(),
        }
    }

    fn tool_kind(&self) -> ToolKind {
        match self.command {
            Command::None => ToolKind::Select,
            Command::Line { .. } => ToolKind::Line,
            Command::Circle { .. } => ToolKind::Circle,
            Command::Arc { .. } => ToolKind::Arc,
            Command::Polyline { .. } => ToolKind::Polyline,
            Command::Rect { .. } => ToolKind::Rect,
            Command::Point => ToolKind::Point,
            Command::Measure { .. } => ToolKind::Measure,
            Command::DiameterDim { .. } => ToolKind::DiameterDim,
            Command::Rotate { .. } => ToolKind::Rotate,
            Command::Scale { .. } => ToolKind::Scale,
            Command::Mirror { .. } => ToolKind::Mirror,
            Command::Match { .. } => ToolKind::MatchProps,
            Command::Offset { .. } => ToolKind::Offset,
            Command::Trim => ToolKind::Trim,
            Command::Extend => ToolKind::Extend,
            Command::InsertBlock { .. } => ToolKind::InsertBlock,
            Command::Break { .. } => ToolKind::Break,
            Command::Stretch { .. } => ToolKind::Stretch,
            Command::RevisionCloud { .. } => ToolKind::RevisionCloud,
            Command::Chamfer { .. } => ToolKind::Chamfer,
            Command::Ellipse { .. } => ToolKind::Ellipse,
            Command::ArcLengthDim { .. } => ToolKind::ArcLengthDim,
            Command::OrdinateDim { .. } => ToolKind::OrdinateDim,
            Command::DimContinue { .. } => ToolKind::DimContinue,
            Command::Leader { .. } => ToolKind::Leader,
            Command::Spline { .. } => ToolKind::Spline,
            Command::AddMarkup => ToolKind::AddMarkup,
            Command::Fillet { .. } => ToolKind::Fillet,
            Command::TablePlace => ToolKind::Table,
            Command::Hatch => ToolKind::Hatch,
            Command::Image { .. } => ToolKind::Image,
            Command::Move { .. } => ToolKind::Move,
            Command::Copy { .. } => ToolKind::Copy,
            Command::Text => ToolKind::Text,
            Command::LinearDim { .. } => ToolKind::LinearDim,
            Command::AlignedDim { .. } => ToolKind::AlignedDim,
            Command::AngularDim { .. } => ToolKind::AngularDim,
            Command::RadiusDim { .. } => ToolKind::RadiusDim,
        }
    }

    fn set_tool(&mut self, kind: ToolKind) {
        if matches!(
            kind,
            ToolKind::Move | ToolKind::Copy | ToolKind::Rotate | ToolKind::Scale | ToolKind::Mirror
        ) && self.selection.is_empty()
        {
            self.status = "请先选择要操作的实体".to_string();
            return;
        }
        self.box_select = None;
        self.grip_drag = None;
        self.current_snap = None;
        self.hover_grip = None;
        self.zoom_window = false;
        self.measure_result = None;
        self.dyn_input_editing = false;
        self.dyn_input_buf.clear();
        self.dyn_input_anchor = None;
        self.command = match kind {
            ToolKind::Select => Command::None,
            ToolKind::Line => Command::Line { start: None },
            ToolKind::Circle => Command::Circle { center: None },
            ToolKind::Arc => Command::Arc {
                center: None,
                start: None,
            },
            ToolKind::Polyline => Command::Polyline { points: Vec::new() },
            ToolKind::Rect => Command::Rect { first: None },
            ToolKind::Point => Command::Point,
            ToolKind::Measure => Command::Measure {
                points: Vec::new(),
                line: None,
            },
            ToolKind::DiameterDim => Command::DiameterDim { target: None },
            ToolKind::Rotate => Command::Rotate { base: None },
            ToolKind::Scale => Command::Scale { base: None },
            ToolKind::Mirror => Command::Mirror { first: None },
            ToolKind::MatchProps => Command::Match { source: None },
            ToolKind::Offset => Command::Offset { source: None },
            ToolKind::Trim => Command::Trim,
            ToolKind::Extend => Command::Extend,
            ToolKind::InsertBlock => {
                if let Some(block) = self.insert_block.clone() {
                    Command::InsertBlock { block }
                } else {
                    self.status = "请先选择要插入的块".to_string();
                    return;
                }
            }
            ToolKind::Break => Command::Break {
                target: None,
                first: None,
            },
            ToolKind::Stretch => Command::Stretch {
                start: None,
                end: None,
                base: None,
            },
            ToolKind::RevisionCloud => Command::RevisionCloud { points: Vec::new() },
            ToolKind::Chamfer => Command::Chamfer {
                d1: self.chamfer_d1,
                d2: self.chamfer_d2,
                trim: self.chamfer_trim,
                first: None,
            },
            ToolKind::Ellipse => Command::Ellipse { points: Vec::new() },
            ToolKind::ArcLengthDim => Command::ArcLengthDim { target: None },
            ToolKind::OrdinateDim => Command::OrdinateDim { point: None },
            ToolKind::DimContinue => Command::DimContinue { last: None },
            ToolKind::Leader => Command::Leader { points: Vec::new() },
            ToolKind::Spline => Command::Spline { points: Vec::new() },
            ToolKind::AddMarkup => Command::AddMarkup,
            ToolKind::Fillet => Command::Fillet {
                radius: self.fillet_radius,
                trim: self.fillet_trim,
                first: None,
            },
            ToolKind::Table => Command::TablePlace,
            ToolKind::Hatch => Command::Hatch,
            ToolKind::Image => {
                self.status = "附着图像：请先在 插入 → 附着图像 选择图像文件".to_string();
                Command::None
            }
            ToolKind::Move => Command::Move { base: None },
            ToolKind::Copy => Command::Copy { base: None },
            ToolKind::Text => Command::Text,
            ToolKind::LinearDim => Command::LinearDim { p1: None, p2: None },
            ToolKind::AlignedDim => Command::AlignedDim { p1: None, p2: None },
            ToolKind::AngularDim => Command::AngularDim {
                vertex: None,
                p1: None,
            },
            ToolKind::RadiusDim => Command::RadiusDim { target: None },
        };
        self.text_edit = None;
        self.pending_dim_links.clear();
        self.pending_dim_tag = 0;
        self.pending_dim_target_entity = None;
        if kind != ToolKind::Select {
            self.status.clear();
        }
    }

    fn handle_escape(&mut self) {
        if self.zoom_window {
            self.zoom_window = false;
            self.box_select = None;
            self.status.clear();
            return;
        }
        if self.grip_drag.is_some() {
            self.grip_drag = None;
            return;
        }
        if self.box_select.is_some() {
            self.box_select = None;
            return;
        }
        if !matches!(self.command, Command::None) {
            let was_measure = matches!(self.command, Command::Measure { .. });
            self.command = Command::None;
            self.pending_dim_links.clear();
            self.pending_dim_tag = 0;
            self.pending_dim_target_entity = None;
            self.current_snap = None;
            if was_measure {
                self.measure_result = None;
            }
            self.status.clear();
            return;
        }
        self.selection.clear();
    }

    fn handle_enter(&mut self) {
        if matches!(self.command, Command::Polyline { .. }) {
            self.finish_polyline_open();
            return;
        }
        if matches!(self.command, Command::RevisionCloud { .. }) {
            self.finish_revision_cloud_open();
            return;
        }
        if matches!(self.command, Command::Spline { .. }) {
            self.finish_spline_open();
            return;
        }
        if matches!(self.command, Command::Leader { .. }) {
            self.finish_leader_open();
            return;
        }
        if let Command::Break {
            target: Some(id),
            first: Some(p1),
        } = self.command.clone()
        {
            self.commit_break(id, p1, None);
            self.command = Command::Break {
                target: None,
                first: None,
            };
            self.current_snap = None;
        }
    }

    // ---------- 选择 ----------

    fn select_only(&mut self, id: Option<EntityId>) {
        self.selection.clear();
        if let Some(id) = id {
            self.selection.push(id);
        }
    }

    fn toggle_selection(&mut self, id: EntityId) {
        if let Some(pos) = self.selection.iter().position(|&x| x == id) {
            self.selection.remove(pos);
        } else {
            self.selection.push(id);
        }
    }

    fn find_grip_at(&self, world: Point2, tolerance: f64) -> Option<(EntityId, usize, Point2)> {
        let mut best: Option<(f64, EntityId, usize, Point2)> = None;
        for &id in &self.selection {
            let Some(entity) = self.doc.entity(id) else {
                continue;
            };
            for (index, grip) in entity.geometry().grips().into_iter().enumerate() {
                let d = distance(grip, world);
                if d <= tolerance && best.as_ref().is_none_or(|(best_d, ..)| d < *best_d) {
                    best = Some((d, id, index, grip));
                }
            }
        }
        best.map(|(_, id, index, grip)| (id, index, grip))
    }

    fn finish_box_select(&mut self, start: Pos2, end: Pos2, canvas_rect: &Rect, additive: bool) {
        let w1 = self.screen_to_world(start, canvas_rect);
        let w2 = self.screen_to_world(end, canvas_rect);
        let Some(world_rect) = Aabb::from_points([w1, w2]) else {
            return;
        };
        let mode = if end.x < start.x {
            RectSelectMode::Crossing
        } else {
            RectSelectMode::Window
        };
        let ids = pick_in_rect(&self.doc, &world_rect, mode);
        if additive {
            for id in ids {
                if !self.selection.contains(&id) {
                    self.selection.push(id);
                }
            }
        } else {
            self.selection = ids;
        }
        self.status = format!("已选中 {} 个实体", self.selection.len());
    }

    // ---------- 编辑操作 ----------

    fn annotation_style(&self) -> DimensionStyle {
        if let Some(entry) = self.doc.current_dimension_style() {
            return entry.style;
        }
        let unit = 1.0 / self.camera.zoom;
        DimensionStyle {
            text_height: 15.0 * unit,
            arrow_size: 9.0 * unit,
            extension_offset: 4.0 * unit,
            extension_overshoot: 6.0 * unit,
            decimal_places: self.doc.units().decimals.min(6),
        }
    }

    fn default_text_height(&self) -> f64 {
        16.0 / self.camera.zoom
    }

    fn text_style_height(&self) -> f64 {
        self.doc
            .current_text_style()
            .filter(|style| style.height > 0.0)
            .map(|style| style.height)
            .unwrap_or_else(|| self.default_text_height())
    }

    fn leader_text_height(&self) -> f64 {
        self.doc
            .current_leader_style()
            .filter(|style| style.text_height > 0.0)
            .map(|style| style.text_height)
            .unwrap_or_else(|| self.default_text_height() * 0.85)
    }

    fn leader_arrow_size(&self) -> f64 {
        self.doc
            .current_leader_style()
            .map(|style| style.arrow_size)
            .unwrap_or(0.0)
    }

    fn add_dimension(&mut self, kind: DimensionKind) -> bool {
        let mut associations = std::mem::take(&mut self.pending_dim_links);
        self.pending_dim_tag = 0;
        if let Some(entity_id) = self.pending_dim_target_entity.take() {
            let center = match &kind {
                DimensionKind::Radial { center, .. }
                | DimensionKind::Diameter { center, .. }
                | DimensionKind::ArcLength { center, .. } => Some(*center),
                _ => None,
            };
            if let (Some(center), Some(entity)) = (center, self.doc.entity(entity_id)) {
                associations.retain(|link| link.role != DimensionLinkRole::Target);
                associations.push(DimensionLink {
                    entity: entity.persistent_id(),
                    role: DimensionLinkRole::Target,
                    snap: None,
                    point: center,
                });
            }
        }
        let geometry = Geometry::Dimension(Dimension {
            kind,
            style: self.annotation_style(),
            associations,
        });
        if let Err(error) = geometry.validate() {
            self.status = format!("创建标注失败: {error}");
            return false;
        }
        self.add_geometry(geometry)
    }

    fn dim_link_from_snap(&self, world: Point2, role: DimensionLinkRole) -> Option<DimensionLink> {
        let snap = self.current_snap?;
        if snap.kind == SnapType::Intersection {
            return None;
        }
        let entity_id = snap.entity?;
        let entity = self.doc.entity(entity_id)?;
        let tolerance = 1e-6 * (1.0 + distance(snap.point, pt(0.0, 0.0)));
        if distance(snap.point, world) > tolerance.max(1e-9) {
            return None;
        }
        Some(DimensionLink {
            entity: entity.persistent_id(),
            role,
            snap: Some(snap.kind),
            point: snap.point,
        })
    }

    fn add_geometry(&mut self, geometry: Geometry) -> bool {
        self.ensure_current_layer();
        let layer = self.current_layer;
        match self.doc.transact(|tx| tx.add_entity(geometry, layer)) {
            Ok(_) => {
                self.status.clear();
                true
            }
            Err(error) => {
                self.status = format!("创建失败: {error}");
                false
            }
        }
    }

    fn delete_selected(&mut self) {
        if self.selection.is_empty() || !matches!(self.command, Command::None) {
            return;
        }
        let ids = self.selection.clone();
        let result = self.doc.transact(|tx| {
            let mut removed = 0usize;
            for id in &ids {
                match tx.remove_entity(*id) {
                    Ok(_) => removed += 1,
                    Err(DocumentError::EntityNotFound(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(removed)
        });
        match result {
            Ok(count) => {
                self.selection.clear();
                self.status = format!("已删除 {count} 个实体");
            }
            Err(error) => self.status = format!("删除失败: {error}"),
        }
    }

    fn copy_clipboard(&mut self, cut: bool) {
        if self.selection.is_empty() {
            self.status = "请先选择要复制 / 剪切的实体".to_string();
            return;
        }
        let entries: Vec<ClipboardEntity> = self
            .selection
            .iter()
            .filter_map(|id| {
                let entity = self.doc.entity(*id)?;
                let layer_name = self
                    .doc
                    .layer(entity.layer())
                    .map(|layer| layer.name().to_string())
                    .unwrap_or_else(|| "0".to_string());
                Some(ClipboardEntity {
                    geometry: entity.geometry().clone(),
                    style: entity.style(),
                    layer_name,
                })
            })
            .collect();
        if entries.is_empty() {
            return;
        }
        let count = entries.len();
        self.clipboard = entries;
        self.clipboard_serial = 0;
        if cut {
            self.command = Command::None;
            self.current_snap = None;
            self.box_select = None;
            self.grip_drag = None;
            self.measure_result = None;
            self.dyn_input_editing = false;
            self.dyn_input_buf.clear();
            self.dyn_input_anchor = None;
            self.delete_selected();
            self.status = format!("已剪切 {count} 个实体到剪贴板");
        } else {
            self.status = format!("已复制 {count} 个实体到剪贴板");
        }
    }

    fn paste_clipboard(&mut self) {
        if self.clipboard.is_empty() {
            self.status = "剪贴板为空".to_string();
            return;
        }
        self.command = Command::None;
        self.current_snap = None;
        self.box_select = None;
        self.grip_drag = None;
        self.measure_result = None;
        self.zoom_window = false;
        self.dyn_input_editing = false;
        self.dyn_input_buf.clear();
        self.dyn_input_anchor = None;
        self.clipboard_serial += 1;
        let offset = self.zoom_tol(20.0) * self.clipboard_serial as f64;
        let transform = Transform2::translation(pt(offset, -offset) - pt(0.0, 0.0));
        let entries = self.clipboard.clone();
        let layers: Vec<LayerId> = entries
            .iter()
            .map(|entry| {
                self.doc
                    .layer_by_name(&entry.layer_name)
                    .unwrap_or(self.current_layer)
            })
            .collect();
        let result = self.doc.transact(|tx| {
            let mut ids = Vec::with_capacity(entries.len());
            for (entry, layer) in entries.iter().zip(layers.iter()) {
                let geometry = entry
                    .geometry
                    .try_transformed(&transform)
                    .ok_or(DocumentError::InvalidTransform)?;
                let id = tx.add_entity(geometry, *layer)?;
                if entry.style != EntityStyle::BY_LAYER {
                    tx.set_entity_style(id, entry.style)?;
                }
                ids.push(id);
            }
            Ok(ids)
        });
        match result {
            Ok(ids) => {
                let count = ids.len();
                self.selection = ids;
                self.status = format!("已粘贴 {count} 个实体");
            }
            Err(error) => self.status = format!("粘贴失败: {error}"),
        }
    }

    fn boundaries_excluding(&self, exclude: EntityId) -> Vec<Geometry> {
        let mut out = Vec::new();
        for (id, entity) in self.doc.entities() {
            if id == exclude {
                continue;
            }
            let Some(layer) = self.doc.layer(entity.layer()) else {
                continue;
            };
            if !layer.is_visible() {
                continue;
            }
            let Some(style) = self.doc.resolved_style(id) else {
                continue;
            };
            for (geometry, _) in self.doc.flatten_styled(entity.geometry(), style) {
                out.push(geometry);
            }
        }
        out
    }

    fn open_block_create_dialog(&mut self, ctx: &egui::Context) {
        if self.selection.is_empty() {
            self.toast_message(ctx, "请先选择要创建块的对象");
            return;
        }
        let base_point = self
            .selection
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .find_map(|entity| entity.geometry().grips().first().copied())
            .unwrap_or_else(|| pt(0.0, 0.0));
        let name = format!("块 {}", self.doc.block_count() + 1);
        self.block_create = Some(ui::BlockCreateDialog {
            name,
            source_ids: self.selection.clone(),
            base_point,
            error: None,
        });
        self.block_insert_dialog = false;
    }

    fn open_block_insert_dialog(&mut self, ctx: &egui::Context) {
        if self.doc.block_count() == 0 {
            self.toast_message(ctx, "尚未定义任何块，请先创建块");
            return;
        }
        self.block_insert_dialog = true;
        self.block_create = None;
    }

    fn begin_insert_block(&mut self, name: String) {
        self.insert_block = Some(name);
        self.set_tool(ToolKind::InsertBlock);
        self.block_insert_dialog = false;
    }

    fn create_block_from_dialog(
        &mut self,
        name: String,
        source_ids: Vec<EntityId>,
        base_point: Point2,
    ) -> Result<(), String> {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return Err("块名不能为空".to_string());
        }
        if self.doc.block_by_name(&trimmed).is_some() {
            return Err(format!("块名「{trimmed}」已存在"));
        }
        if source_ids.is_empty() {
            return Err("没有选中对象".to_string());
        }
        let shift = Transform2::translation(pt(0.0, 0.0) - base_point);
        let mut components = Vec::new();
        for id in &source_ids {
            let Some(entity) = self.doc.entity(*id) else {
                return Err("选中的对象已不存在".to_string());
            };
            if matches!(entity.geometry(), Geometry::Block(_)) {
                return Err("选中的块参照请先炸开后再创建新块".to_string());
            }
            let geometry = entity
                .geometry()
                .try_transformed(&shift)
                .ok_or_else(|| "选中对象的几何无法变换到块坐标系".to_string())?;
            let layer_name = self
                .doc
                .layer(entity.layer())
                .map(|layer| layer.name().to_string())
                .unwrap_or_else(|| "0".to_string());
            components.push(BlockComponent {
                layer_name,
                style: entity.style(),
                geometry,
            });
        }
        let insert_layer = self.current_layer;
        let result = self.doc.transact(|tx| {
            let block_uuid = tx.add_block_definition(trimmed.clone(), base_point, components)?;
            for id in &source_ids {
                tx.remove_entity(*id)?;
            }
            let transform = Transform2::translation(base_point - pt(0.0, 0.0));
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform,
                    attributes: Vec::new(),
                }),
                insert_layer,
            )
        });
        match result {
            Ok(id) => {
                self.selection = vec![id];
                self.status = format!("已创建块「{trimmed}」");
                self.block_create = None;
                Ok(())
            }
            Err(error) => Err(format!("创建块失败: {error}")),
        }
    }

    fn explode_selection(&mut self) {
        if self.selection.is_empty() {
            self.status = "请先选择要炸开的块参照".to_string();
            return;
        }
        struct Task {
            block_entity: EntityId,
            parts: Vec<(Geometry, LayerId, EntityStyle)>,
        }
        let mut tasks: Vec<Task> = Vec::new();
        for id in self.selection.clone() {
            let Some(entity) = self.doc.entity(id) else {
                continue;
            };
            let Geometry::Block(block_ref) = entity.geometry() else {
                continue;
            };
            let ref_layer = entity.layer();
            let Some(definition) = self.doc.block_by_uuid(block_ref.block) else {
                self.status = "炸开失败：块定义不存在".to_string();
                return;
            };
            let mut parts = Vec::new();
            for component in definition.components() {
                let Some(geometry) = component.geometry.try_transformed(&block_ref.transform)
                else {
                    self.status = "炸开失败：块变换无效".to_string();
                    return;
                };
                let layer = if component.layer_name.eq_ignore_ascii_case("0") {
                    ref_layer
                } else {
                    self.doc
                        .layer_by_name(&component.layer_name)
                        .unwrap_or(ref_layer)
                };
                parts.push((geometry, layer, component.style));
            }
            for geometry in self.doc.expanded_block_attribute_geometries(block_ref) {
                parts.push((geometry, ref_layer, EntityStyle::BY_LAYER));
            }
            tasks.push(Task {
                block_entity: id,
                parts,
            });
        }
        if tasks.is_empty() {
            self.status = "请先选择块参照".to_string();
            return;
        }
        let block_count = tasks.len();
        let result = self.doc.transact(|tx| {
            let mut new_ids = Vec::new();
            for task in &tasks {
                for (geometry, layer, style) in &task.parts {
                    let new_id = tx.add_entity(geometry.clone(), *layer)?;
                    if *style != EntityStyle::BY_LAYER {
                        tx.set_entity_style(new_id, *style)?;
                    }
                    new_ids.push(new_id);
                }
                tx.remove_entity(task.block_entity)?;
            }
            Ok(new_ids)
        });
        match result {
            Ok(ids) => {
                self.status = format!("已炸开 {block_count} 个块，生成 {} 个实体", ids.len());
                self.selection = ids;
            }
            Err(error) => self.status = format!("炸开失败: {error}"),
        }
    }

    fn constraint_geometry_map(&self) -> BTreeMap<Uuid, Geometry> {
        self.doc
            .entities()
            .map(|(_, entity)| (entity.persistent_id(), entity.geometry().clone()))
            .collect()
    }

    fn solve_constraints_now(&mut self) -> cad_core::SolveReport {
        let constraints = self.doc.constraints().to_vec();
        let parameters = self.doc.parameters().to_vec();
        if constraints.is_empty() {
            return cad_core::SolveReport {
                converged: true,
                ..Default::default()
            };
        }
        let mut geometries = self.constraint_geometry_map();
        let report = solve_constraints(&mut geometries, &constraints, &parameters);
        let updates: Vec<(EntityId, Geometry)> = report
            .updated
            .iter()
            .filter_map(|uuid| {
                let id = self.doc.entity_by_uuid(*uuid)?;
                let geometry = geometries.get(uuid)?.clone();
                Some((id, geometry))
            })
            .collect();
        if !updates.is_empty() {
            let result = self.doc.transact(|tx| {
                for (id, geometry) in &updates {
                    tx.update_geometry(*id, geometry.clone())?;
                }
                Ok(())
            });
            if let Err(error) = result {
                self.status = format!("应用约束求解结果失败: {error}");
                return report;
            }
        }
        self.status = if report.converged {
            format!(
                "约束已求解（{} 次迭代，更新 {} 个实体）",
                report.iterations,
                updates.len()
            )
        } else {
            format!("约束求解未完全收敛（最大残差 {:.4}）", report.max_residual)
        };
        report
    }

    fn add_constraint_and_solve(&mut self, new_constraints: Vec<Constraint>) -> bool {
        if new_constraints.is_empty() {
            return false;
        }
        let mut all = self.doc.constraints().to_vec();
        all.extend(new_constraints.clone());
        let parameters = self.doc.parameters().to_vec();
        let mut geometries = self.constraint_geometry_map();
        let report = solve_constraints(&mut geometries, &all, &parameters);
        let updates: Vec<(EntityId, Geometry)> = report
            .updated
            .iter()
            .filter_map(|uuid| {
                let id = self.doc.entity_by_uuid(*uuid)?;
                let geometry = geometries.get(uuid)?.clone();
                Some((id, geometry))
            })
            .collect();
        let added_count = new_constraints.len();
        let result = self.doc.transact(|tx| {
            for constraint in &new_constraints {
                tx.add_constraint(constraint.clone())?;
            }
            for (id, geometry) in &updates {
                tx.update_geometry(*id, geometry.clone())?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status = if report.converged {
                    format!(
                        "已添加 {added_count} 条约束并求解（更新 {} 个实体）",
                        updates.len()
                    )
                } else {
                    format!(
                        "已添加 {added_count} 条约束，但求解未完全收敛（残差 {:.4}）",
                        report.max_residual
                    )
                };
                true
            }
            Err(error) => {
                self.status = format!("添加约束失败: {error}");
                false
            }
        }
    }

    fn remove_constraint_indices(&mut self, mut indices: Vec<usize>) {
        indices.sort_unstable();
        indices.dedup();
        indices.sort_unstable_by(|a, b| b.cmp(a));
        let count = indices.len();
        if count == 0 {
            return;
        }
        let result = self.doc.transact(|tx| {
            for index in &indices {
                tx.remove_constraint(*index)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => self.status = format!("已删除 {count} 条约束"),
            Err(error) => self.status = format!("删除约束失败: {error}"),
        }
    }

    fn entity_point_refs(&self, id: EntityId) -> Vec<(PointRef, Point2)> {
        let Some(entity) = self.doc.entity(id) else {
            return Vec::new();
        };
        let uuid = entity.persistent_id();
        match entity.geometry() {
            Geometry::Line(segment) => vec![
                (
                    PointRef {
                        entity: uuid,
                        part: PointPart::Start,
                    },
                    segment.start,
                ),
                (
                    PointRef {
                        entity: uuid,
                        part: PointPart::End,
                    },
                    segment.end,
                ),
            ],
            Geometry::Arc(arc) => vec![
                (
                    PointRef {
                        entity: uuid,
                        part: PointPart::Start,
                    },
                    arc.start_point(),
                ),
                (
                    PointRef {
                        entity: uuid,
                        part: PointPart::End,
                    },
                    arc.end_point(),
                ),
                (
                    PointRef {
                        entity: uuid,
                        part: PointPart::Center,
                    },
                    arc.center(),
                ),
            ],
            Geometry::Circle(circle) => vec![(
                PointRef {
                    entity: uuid,
                    part: PointPart::Center,
                },
                circle.center(),
            )],
            Geometry::Polyline(polyline) => polyline
                .points
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    (
                        PointRef {
                            entity: uuid,
                            part: PointPart::Vertex(index),
                        },
                        *point,
                    )
                })
                .collect(),
            Geometry::Point(point) => vec![(
                PointRef {
                    entity: uuid,
                    part: PointPart::Center,
                },
                *point,
            )],
            _ => Vec::new(),
        }
    }

    fn nearest_point_pair_refs(&self, a: EntityId, b: EntityId) -> Option<(PointRef, PointRef)> {
        let refs_a = self.entity_point_refs(a);
        let refs_b = self.entity_point_refs(b);
        let mut best: Option<(f64, PointRef, PointRef)> = None;
        for (ra, pa) in &refs_a {
            for (rb, pb) in &refs_b {
                let d = distance(*pa, *pb);
                if best.as_ref().is_none_or(|(bd, ..)| d < *bd) {
                    best = Some((d, *ra, *rb));
                }
            }
        }
        best.map(|(_, ra, rb)| (ra, rb))
    }

    fn geometric_constraint_candidates(&self) -> Vec<(&'static str, ConstraintKind)> {
        let selected: Vec<(Uuid, &Geometry)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let entity = self.doc.entity(*id)?;
                Some((entity.persistent_id(), entity.geometry()))
            })
            .collect();
        let mut out: Vec<(&'static str, ConstraintKind)> = Vec::new();
        if selected.len() == 1 {
            let (uuid, geometry) = selected[0];
            if matches!(geometry, Geometry::Line(_)) {
                out.push(("水平", ConstraintKind::Horizontal { entity: uuid }));
                out.push(("竖直", ConstraintKind::Vertical { entity: uuid }));
            }
        } else if selected.len() == 2 {
            let (u1, g1) = selected[0];
            let (u2, g2) = selected[1];
            let line1 = matches!(g1, Geometry::Line(_));
            let line2 = matches!(g2, Geometry::Line(_));
            let circ1 = matches!(g1, Geometry::Circle(_) | Geometry::Arc(_));
            let circ2 = matches!(g2, Geometry::Circle(_) | Geometry::Arc(_));
            if line1 && line2 {
                out.push(("平行", ConstraintKind::Parallel { a: u1, b: u2 }));
                out.push(("垂直", ConstraintKind::Perpendicular { a: u1, b: u2 }));
                out.push(("共线", ConstraintKind::Collinear { a: u1, b: u2 }));
                out.push(("等长", ConstraintKind::Equal { a: u1, b: u2 }));
            } else if circ1 && circ2 {
                out.push(("同心", ConstraintKind::Concentric { a: u1, b: u2 }));
                out.push(("等半径", ConstraintKind::Equal { a: u1, b: u2 }));
                out.push(("相切", ConstraintKind::Tangent { a: u1, b: u2 }));
            } else if (line1 && circ2) || (circ1 && line2) {
                out.push(("相切", ConstraintKind::Tangent { a: u1, b: u2 }));
            }
            if let Some((ra, rb)) =
                self.nearest_point_pair_refs(self.selection[0], self.selection[1])
            {
                out.push(("重合", ConstraintKind::Coincident { a: ra, b: rb }));
            }
        }
        out
    }

    fn open_dim_constraint_dialog(&mut self, ctx: &egui::Context) {
        let selected: Vec<(Uuid, Geometry)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let entity = self.doc.entity(*id)?;
                Some((entity.persistent_id(), entity.geometry().clone()))
            })
            .collect();
        let mut options: Vec<ui::DimOption> = Vec::new();
        match selected.as_slice() {
            [(uuid, Geometry::Line(segment))] => {
                let start = PointRef {
                    entity: *uuid,
                    part: PointPart::Start,
                };
                let end = PointRef {
                    entity: *uuid,
                    part: PointPart::End,
                };
                let len = segment.length();
                let dx = (segment.end.x - segment.start.x).abs();
                let dy = (segment.end.y - segment.start.y).abs();
                options.push(ui::DimOption {
                    label: "长度".to_string(),
                    kind: ConstraintKind::Distance { a: start, b: end },
                    default_value: len,
                });
                options.push(ui::DimOption {
                    label: "水平距离".to_string(),
                    kind: ConstraintKind::HorizontalDistance { a: start, b: end },
                    default_value: dx,
                });
                options.push(ui::DimOption {
                    label: "垂直距离".to_string(),
                    kind: ConstraintKind::VerticalDistance { a: start, b: end },
                    default_value: dy,
                });
            }
            [(uuid, Geometry::Circle(circle))] => {
                let r = circle.radius();
                options.push(ui::DimOption {
                    label: "半径".to_string(),
                    kind: ConstraintKind::Radius { entity: *uuid },
                    default_value: r,
                });
                options.push(ui::DimOption {
                    label: "直径".to_string(),
                    kind: ConstraintKind::Diameter { entity: *uuid },
                    default_value: r * 2.0,
                });
            }
            [(uuid, Geometry::Arc(arc))] => {
                let r = arc.radius();
                options.push(ui::DimOption {
                    label: "半径".to_string(),
                    kind: ConstraintKind::Radius { entity: *uuid },
                    default_value: r,
                });
                options.push(ui::DimOption {
                    label: "直径".to_string(),
                    kind: ConstraintKind::Diameter { entity: *uuid },
                    default_value: r * 2.0,
                });
            }
            [(u1, Geometry::Line(s1)), (u2, Geometry::Line(s2))] => {
                let d1 = s1.vector();
                let d2 = s2.vector();
                let n1 = d1.norm();
                let n2 = d2.norm();
                if n1 > 1e-12 && n2 > 1e-12 {
                    let cos = ((d1.x * d2.x + d1.y * d2.y) / (n1 * n2)).clamp(-1.0, 1.0);
                    let degrees = cos.acos().to_degrees();
                    options.push(ui::DimOption {
                        label: "夹角(°)".to_string(),
                        kind: ConstraintKind::Angle { a: *u1, b: *u2 },
                        default_value: degrees,
                    });
                }
            }
            _ => {}
        }
        if options.is_empty() {
            self.status = "尺寸约束：请选择 1 条直线/圆/圆弧，或 2 条直线".to_string();
            self.toast_message(ctx, "请选择 1 条直线/圆/圆弧，或 2 条直线");
            return;
        }
        let expr = format!("{:.3}", options[0].default_value);
        self.dim_constraint_dialog = Some(ui::DimConstraintDialogState {
            options,
            selected: 0,
            expression: expr,
            error: None,
        });
    }

    fn auto_constraints(&mut self, ctx: &egui::Context) {
        let targets: Vec<(EntityId, Uuid, Geometry)> = if self.selection.is_empty() {
            self.doc
                .entities()
                .take(200)
                .map(|(id, entity)| (id, entity.persistent_id(), entity.geometry().clone()))
                .collect()
        } else {
            self.selection
                .iter()
                .filter_map(|id| {
                    let entity = self.doc.entity(*id)?;
                    Some((*id, entity.persistent_id(), entity.geometry().clone()))
                })
                .collect()
        };
        if targets.is_empty() {
            self.status = "自动约束：没有可分析的对象".to_string();
            return;
        }
        // 估算几何范围用于相对容差
        let mut bounds: Option<Aabb> = None;
        for (_, _, geometry) in &targets {
            if let Some(bbox) = geometry.bounding_box() {
                bounds = Some(match bounds {
                    Some(current) => current.union(&bbox),
                    None => bbox,
                });
            }
        }
        let extent = bounds.map_or(1.0, |b| b.width().max(b.height()).max(1.0));
        let tol_pos = (extent * 1e-4).clamp(1e-5, 0.1);
        let angle_tol = 0.0087265_f64; // 0.5°
        let existing: Vec<ConstraintKind> = self
            .doc
            .constraints()
            .iter()
            .map(|c| c.kind.clone())
            .collect();
        let mut pending: Vec<Constraint> = Vec::new();
        let already = |kind: &ConstraintKind, pending: &Vec<Constraint>| -> bool {
            existing.iter().any(|k| k == kind) || pending.iter().any(|c| &c.kind == kind)
        };
        let mut lines: Vec<(Uuid, Point2, Point2)> = Vec::new();
        let mut circles: Vec<(Uuid, Point2, f64)> = Vec::new();
        for (_, uuid, geometry) in &targets {
            match geometry {
                Geometry::Line(segment) => lines.push((*uuid, segment.start, segment.end)),
                Geometry::Circle(circle) => circles.push((*uuid, circle.center(), circle.radius())),
                Geometry::Arc(arc) => circles.push((*uuid, arc.center(), arc.radius())),
                _ => {}
            }
        }
        // 水平 / 竖直
        for (uuid, a, b) in &lines {
            let len = distance(*a, *b);
            if len <= 1e-9 {
                continue;
            }
            let dx = (b.x - a.x).abs();
            let dy = (b.y - a.y).abs();
            if dy <= len * angle_tol {
                let kind = ConstraintKind::Horizontal { entity: *uuid };
                if !already(&kind, &pending) {
                    pending.push(Constraint::geometric(kind));
                }
            } else if dx <= len * angle_tol {
                let kind = ConstraintKind::Vertical { entity: *uuid };
                if !already(&kind, &pending) {
                    pending.push(Constraint::geometric(kind));
                }
            }
        }
        // 两直线：共线 / 平行 / 垂直
        for i in 0..lines.len() {
            for j in i + 1..lines.len() {
                let (u1, a1, b1) = lines[i];
                let (u2, a2, b2) = lines[j];
                let d1 = b1 - a1;
                let d2 = b2 - a2;
                let l1 = d1.norm();
                let l2 = d2.norm();
                if l1 <= 1e-9 || l2 <= 1e-9 {
                    continue;
                }
                let cross_n = ((d1.x * d2.y - d1.y * d2.x) / (l1 * l2)).abs();
                let dot_n = ((d1.x * d2.x + d1.y * d2.y) / (l1 * l2)).abs();
                if cross_n <= angle_tol {
                    let normal = (-d1.y / l1, d1.x / l1);
                    let dist_a = ((a2.x - a1.x) * normal.0 + (a2.y - a1.y) * normal.1).abs();
                    let dist_b = ((b2.x - a1.x) * normal.0 + (b2.y - a1.y) * normal.1).abs();
                    if dist_a <= tol_pos && dist_b <= tol_pos {
                        let kind = ConstraintKind::Collinear { a: u1, b: u2 };
                        if !already(&kind, &pending) {
                            pending.push(Constraint::geometric(kind));
                        }
                    } else {
                        let both_h = (existing
                            .iter()
                            .chain(pending.iter().map(|c| &c.kind))
                            .filter(|k| {
                                **k == ConstraintKind::Horizontal { entity: u1 }
                                    || **k == ConstraintKind::Horizontal { entity: u2 }
                            })
                            .count())
                            >= 2;
                        let both_v = (existing
                            .iter()
                            .chain(pending.iter().map(|c| &c.kind))
                            .filter(|k| {
                                **k == ConstraintKind::Vertical { entity: u1 }
                                    || **k == ConstraintKind::Vertical { entity: u2 }
                            })
                            .count())
                            >= 2;
                        if !both_h && !both_v {
                            let kind = ConstraintKind::Parallel { a: u1, b: u2 };
                            if !already(&kind, &pending) {
                                pending.push(Constraint::geometric(kind));
                            }
                        }
                    }
                } else if dot_n <= angle_tol {
                    let kind = ConstraintKind::Perpendicular { a: u1, b: u2 };
                    if !already(&kind, &pending) {
                        pending.push(Constraint::geometric(kind));
                    }
                }
            }
        }
        // 圆/圆弧之间：同心 / 等半径 / 相切
        for i in 0..circles.len() {
            for j in i + 1..circles.len() {
                let (u1, c1, r1) = circles[i];
                let (u2, c2, r2) = circles[j];
                let d = distance(c1, c2);
                if d <= tol_pos {
                    let kind = ConstraintKind::Concentric { a: u1, b: u2 };
                    if !already(&kind, &pending) {
                        pending.push(Constraint::geometric(kind));
                    }
                }
                if (r1 - r2).abs() <= tol_pos {
                    let kind = ConstraintKind::Equal { a: u1, b: u2 };
                    if !already(&kind, &pending) {
                        pending.push(Constraint::geometric(kind));
                    }
                }
                if (d - (r1 + r2)).abs() <= tol_pos || (d - (r1 - r2).abs()).abs() <= tol_pos {
                    let kind = ConstraintKind::Tangent { a: u1, b: u2 };
                    if !already(&kind, &pending) {
                        pending.push(Constraint::geometric(kind));
                    }
                }
            }
        }
        // 直线与圆：相切
        for (lu, a, b) in &lines {
            let d = *b - *a;
            let len = d.norm();
            if len <= 1e-9 {
                continue;
            }
            for (cu, center, radius) in &circles {
                let dist = ((center.x - a.x) * d.y - (center.y - a.y) * d.x).abs() / len;
                if (dist - radius).abs() <= tol_pos {
                    let kind = ConstraintKind::Tangent { a: *lu, b: *cu };
                    if !already(&kind, &pending) {
                        pending.push(Constraint::geometric(kind));
                    }
                }
            }
        }
        // 端点/顶点重合
        for i in 0..targets.len() {
            for j in i + 1..targets.len() {
                let (_, u1, _) = targets[i];
                let (_, u2, _) = targets[j];
                if u1 == u2 {
                    continue;
                }
                if let Some((ra, rb)) = self.nearest_point_pair_refs(targets[i].0, targets[j].0) {
                    let p1 = self.point_of_ref(targets[i].0, ra);
                    let p2 = self.point_of_ref(targets[j].0, rb);
                    if let (Some(p1), Some(p2)) = (p1, p2) {
                        if distance(p1, p2) <= tol_pos {
                            let kind = ConstraintKind::Coincident { a: ra, b: rb };
                            if !already(&kind, &pending) {
                                pending.push(Constraint::geometric(kind));
                            }
                        }
                    }
                }
            }
        }
        if pending.len() > 200 {
            pending.truncate(200);
        }
        let count = pending.len();
        if count == 0 {
            self.status = "自动约束：未检测到可添加的约束".to_string();
            self.toast_message(ctx, "自动约束：未检测到可添加的约束");
            return;
        }
        let ok = self.add_constraint_and_solve(pending);
        let message = if ok {
            format!("自动约束：已添加 {count} 条约束")
        } else {
            format!("自动约束：添加 {count} 条约束失败")
        };
        self.toast_message(ctx, message);
    }

    fn point_of_ref(&self, id: EntityId, pref: PointRef) -> Option<Point2> {
        let entity = self.doc.entity(id)?;
        match (entity.geometry(), pref.part) {
            (Geometry::Line(seg), PointPart::Start) => Some(seg.start),
            (Geometry::Line(seg), PointPart::End) => Some(seg.end),
            (Geometry::Arc(arc), PointPart::Start) => Some(arc.start_point()),
            (Geometry::Arc(arc), PointPart::End) => Some(arc.end_point()),
            (Geometry::Arc(arc), PointPart::Center) => Some(arc.center()),
            (Geometry::Circle(c), PointPart::Center) => Some(c.center()),
            (Geometry::Polyline(p), PointPart::Vertex(i)) => p.points.get(i).copied(),
            (Geometry::Point(p), _) => Some(*p),
            _ => None,
        }
    }

    fn load_external_document(path: &Path) -> Result<Document, String> {
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "dxf" {
            cad_io::import_dxf_file(path)
                .map(|import| import.document)
                .map_err(|error| error.to_string())
        } else {
            load_from_file(path).map_err(|error| error.to_string())
        }
    }

    fn load_xref_components(&self, path: &Path) -> Result<Vec<BlockComponent>, String> {
        let external = Self::load_external_document(path)?;
        let mut components = Vec::new();
        for (id, entity) in external.entities() {
            let Some(layer) = external.layer(entity.layer()) else {
                continue;
            };
            if !layer.is_visible() {
                continue;
            }
            let Some(style) = external.resolved_style(id) else {
                continue;
            };
            for (geometry, resolved) in external.flatten_styled(entity.geometry(), style) {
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
        if components.is_empty() {
            return Err("外部文件中没有可见实体".to_string());
        }
        Ok(components)
    }

    fn attach_xref_file(&mut self, ctx: &egui::Context, path: &Path) {
        let components = match self.load_xref_components(path) {
            Ok(components) => components,
            Err(error) => {
                self.toast_message(ctx, format!("附着外部参照失败: {error}"));
                return;
            }
        };
        let base_name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("xref")
            .to_string();
        let mut name = base_name.clone();
        let mut index = 2usize;
        while self.doc.block_by_name(&name).is_some()
            || self
                .doc
                .xrefs()
                .iter()
                .any(|record| record.name.eq_ignore_ascii_case(&name))
        {
            name = format!("{base_name}_{index}");
            index += 1;
        }
        let path_string = path.to_string_lossy().to_string();
        let layer = self.current_layer;
        let placement = self.camera.center;
        let result = self.doc.transact(|tx| {
            let uuid = tx.add_block_definition(name.clone(), pt(0.0, 0.0), components)?;
            tx.save_xref_record(XrefRecord {
                name: name.clone(),
                path: path_string.clone(),
                block: uuid,
            })?;
            let transform = Transform2::translation(placement - pt(0.0, 0.0));
            let id = tx.add_entity(
                Geometry::Block(BlockRef {
                    block: uuid,
                    transform,
                    attributes: Vec::new(),
                }),
                layer,
            )?;
            Ok(id)
        });
        match result {
            Ok(id) => {
                self.selection = vec![id];
                self.status = format!("已附着外部参照「{name}」");
                self.toast_message(ctx, format!("已附着外部参照「{name}」"));
            }
            Err(error) => {
                self.status = format!("附着外部参照失败: {error}");
                self.toast_message(ctx, format!("附着外部参照失败: {error}"));
            }
        }
    }

    fn reload_xref(&mut self, ctx: &egui::Context, name: &str) {
        let Some(record) = self
            .doc
            .xrefs()
            .iter()
            .find(|record| record.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        match self.load_xref_components(Path::new(&record.path)) {
            Ok(components) => {
                match self
                    .doc
                    .transact(|tx| tx.replace_block_definition(record.block, components))
                {
                    Ok(()) => {
                        self.status = format!("已重载外部参照「{}」", record.name);
                        self.toast_message(ctx, format!("已重载外部参照「{}」", record.name));
                    }
                    Err(error) => {
                        self.status = format!("重载外部参照失败: {error}");
                        self.toast_message(ctx, format!("重载失败: {error}"));
                    }
                }
            }
            Err(error) => {
                self.status = format!("重载外部参照失败: {error}");
                self.toast_message(ctx, format!("重载失败: {error}"));
            }
        }
    }

    fn image_path_summary(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        let mut add = |path: &str| {
            if let Some(entry) = counts.iter_mut().find(|(existing, _)| existing == path) {
                entry.1 += 1;
            } else {
                counts.push((path.to_string(), 1));
            }
        };
        for (_, entity) in self.doc.entities() {
            if let Geometry::Image(image) = entity.geometry() {
                add(&image.path);
            }
        }
        for block in self.doc.blocks() {
            for component in block.components() {
                if let Geometry::Image(image) = &component.geometry {
                    add(&image.path);
                }
            }
        }
        counts
    }

    fn rebind_image_path(&mut self, ctx: &egui::Context, old_path: &str, path: &Path) {
        let new_path = path.to_string_lossy().to_string();
        let entity_updates: Vec<(EntityId, cad_core::Image)> = self
            .doc
            .entities()
            .filter_map(|(id, entity)| match entity.geometry() {
                Geometry::Image(image) if image.path == old_path => Some((id, image.clone())),
                _ => None,
            })
            .collect();
        let block_updates: Vec<(uuid::Uuid, Vec<BlockComponent>)> = self
            .doc
            .blocks()
            .filter_map(|definition| {
                let mut changed = false;
                let components: Vec<BlockComponent> = definition
                    .components()
                    .iter()
                    .map(|component| {
                        let mut component = component.clone();
                        if let Geometry::Image(image) = &mut component.geometry {
                            if image.path == old_path {
                                image.path = new_path.clone();
                                changed = true;
                            }
                        }
                        component
                    })
                    .collect();
                if changed {
                    Some((definition.persistent_id(), components))
                } else {
                    None
                }
            })
            .collect();
        if entity_updates.is_empty() && block_updates.is_empty() {
            self.status = "未找到匹配的图像参照".to_string();
            return;
        }
        let mut updated = 0usize;
        let result = self.doc.transact(|tx| {
            for (id, mut image) in entity_updates {
                image.path = new_path.clone();
                tx.update_geometry(id, Geometry::Image(image))?;
                updated += 1;
            }
            for (uuid, components) in block_updates {
                tx.replace_block_definition(uuid, components)?;
                updated += 1;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status = format!("已重新定位图像参照（更新 {updated} 处）");
                self.toast_message(ctx, format!("已重新定位图像参照（更新 {updated} 处）"));
            }
            Err(error) => {
                self.status = format!("重新定位图像失败: {error}");
                self.toast_message(ctx, format!("重新定位图像失败: {error}"));
            }
        }
    }

    fn rebind_xref(&mut self, ctx: &egui::Context, name: &str, path: &Path) {
        let Some(record) = self
            .doc
            .xrefs()
            .iter()
            .find(|record| record.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        let components = match self.load_xref_components(path) {
            Ok(components) => components,
            Err(error) => {
                self.status = format!("绑定外部参照失败: {error}");
                self.toast_message(ctx, format!("绑定外部参照失败: {error}"));
                return;
            }
        };
        let path_string = path.to_string_lossy().to_string();
        let updated = XrefRecord {
            name: record.name.clone(),
            path: path_string,
            block: record.block,
        };
        let result = self.doc.transact(|tx| {
            tx.replace_block_definition(record.block, components)?;
            tx.save_xref_record(updated.clone())?;
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status = format!("已重新绑定外部参照「{}」", record.name);
                self.toast_message(ctx, format!("已重新绑定外部参照「{}」", record.name));
            }
            Err(error) => {
                self.status = format!("绑定外部参照失败: {error}");
                self.toast_message(ctx, format!("绑定外部参照失败: {error}"));
            }
        }
    }

    fn detach_xref(&mut self, name: &str) {
        let Some(record) = self
            .doc
            .xrefs()
            .iter()
            .find(|record| record.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        let ids: Vec<EntityId> = self
            .doc
            .entities()
            .filter_map(|(id, entity)| {
                matches!(entity.geometry(), Geometry::Block(r) if r.block == record.block)
                    .then_some(id)
            })
            .collect();
        let result = self.doc.transact(|tx| {
            for id in &ids {
                tx.remove_entity(*id)?;
            }
            tx.remove_xref_record(&record.name)?;
            tx.remove_block_definition(record.block)?;
            Ok(())
        });
        match result {
            Ok(()) => {
                self.prune_selection();
                self.status = format!("已分离外部参照「{}」", record.name);
            }
            Err(error) => self.status = format!("分离外部参照失败: {error}"),
        }
    }

    fn commit_table_dialog(&mut self, state: ui::TableDialogState) -> Result<(), String> {
        let table = Table {
            origin: state.origin,
            rotation: state.rotation_deg.to_radians(),
            rows: state.rows,
            cols: state.cols,
            row_height: state.row_height,
            col_width: state.col_width,
            text_height: state.text_height,
            cells: state.cells.clone(),
        };
        table.validate().map_err(|error| error.to_string())?;
        let geometry = Geometry::Table(table);
        match state.edit_target {
            Some(id) => {
                self.doc
                    .transact(|tx| tx.update_geometry(id, geometry))
                    .map_err(|error| format!("更新表格失败: {error}"))?;
                self.selection = vec![id];
                self.status = "已更新表格".to_string();
            }
            None => {
                let layer = self.current_layer;
                match self.doc.transact(|tx| tx.add_entity(geometry, layer)) {
                    Ok(id) => {
                        self.selection = vec![id];
                        self.status = "已创建表格".to_string();
                    }
                    Err(error) => return Err(format!("创建表格失败: {error}")),
                }
            }
        }
        self.table_dialog = None;
        Ok(())
    }

    fn open_table_edit_dialog(&mut self, id: EntityId) {
        let Some(entity) = self.doc.entity(id).cloned() else {
            return;
        };
        let Geometry::Table(table) = entity.geometry() else {
            return;
        };
        self.table_dialog = Some(ui::TableDialogState {
            edit_target: Some(id),
            origin: table.origin,
            rotation_deg: table.rotation.to_degrees(),
            rows: table.rows,
            cols: table.cols,
            row_height: table.row_height,
            col_width: table.col_width,
            text_height: table.text_height,
            cells: table.cells.clone(),
            error: None,
        });
    }

    fn attach_image_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("图像 (PNG/JPEG)", &["png", "jpg", "jpeg"])
            .pick_file()
        else {
            return;
        };
        let Ok((pixel_width, pixel_height)) = image::image_dimensions(&path) else {
            let message = "无法读取图像文件或格式不受支持".to_string();
            self.status = message.clone();
            self.toast_message(ctx, message);
            return;
        };
        if pixel_width == 0 || pixel_height == 0 {
            return;
        }
        let width = self.zoom_tol(420.0);
        let height = width * pixel_height as f64 / pixel_width as f64;
        self.box_select = None;
        self.grip_drag = None;
        self.current_snap = None;
        self.hover_grip = None;
        self.zoom_window = false;
        self.measure_result = None;
        self.dyn_input_editing = false;
        self.dyn_input_buf.clear();
        self.dyn_input_anchor = None;
        self.command = Command::Image {
            path: path.to_string_lossy().to_string(),
            width,
            height,
            pdf_page: None,
        };
        self.status = "附着图像：指定图像左下角插入点（Esc 取消）".to_string();
    }

    fn attach_pdf_underlay_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF 文件 (*.pdf)", &["pdf"])
            .pick_file()
        else {
            return;
        };
        let path_string = path.to_string_lossy().to_string();
        let Some(info) = cad_render::pdf_page_info(&path_string, 0) else {
            let message = "无法读取 PDF 文件（可能已损坏、加密或格式不受支持）".to_string();
            self.status = message.clone();
            self.toast_message(ctx, message);
            return;
        };
        if !(info.width_pt.is_finite()
            && info.height_pt.is_finite()
            && info.width_pt > 0.0
            && info.height_pt > 0.0)
        {
            return;
        }
        let width = self.zoom_tol(420.0);
        let height = width * info.height_pt as f64 / info.width_pt as f64;
        if !(height.is_finite() && height > 0.0) {
            return;
        }
        self.box_select = None;
        self.grip_drag = None;
        self.current_snap = None;
        self.hover_grip = None;
        self.zoom_window = false;
        self.measure_result = None;
        self.dyn_input_editing = false;
        self.dyn_input_buf.clear();
        self.dyn_input_anchor = None;
        self.command = Command::Image {
            path: path_string,
            width,
            height,
            pdf_page: Some(0),
        };
        self.status = format!(
            "附着 PDF 底图（共 {} 页，当前第 1 页）：指定左下角插入点（Esc 取消）",
            info.page_count.max(1)
        );
    }

    fn open_layout_dialog(&mut self) {
        self.layout_dialog = Some(ui::LayoutEditorState::from_doc(&self.doc));
    }

    fn open_sheets_dialog(&mut self) {
        self.sheet_title_draft = self.doc.sheet_set_title().to_string();
        self.sheets_dialog = true;
    }

    fn open_external_into_app(&mut self, path: &Path) {
        match Self::load_external_document(path) {
            Ok(doc) => {
                let ext = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                self.doc = doc;
                self.doc_generation = self.doc_generation.wrapping_add(1);
                self.saved_revision = self.doc.revision();
                self.selection.clear();
                self.reset_interaction();
                self.current_layer = self.doc.default_layer();
                self.layer_rename = None;
                self.text_edit = None;
                self.current_path = if ext == "rcad" {
                    Some(path.to_path_buf())
                } else {
                    None
                };
                self.pending_fit = true;
                self.sheets_dialog = false;
                self.status = format!("已打开 {}", path.display());
            }
            Err(error) => {
                self.status = format!("打开失败: {error}");
            }
        }
    }

    fn compare_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CAD 图纸 (.rcad/.dxf)", &["rcad", "dxf"])
            .pick_file()
        else {
            return;
        };
        let other = match Self::load_external_document(&path) {
            Ok(doc) => doc,
            Err(error) => {
                let message = format!("比较失败：无法读取对比图纸（{error}）");
                self.compare_report = Some(message.clone());
                self.status = message;
                self.toast_message(ctx, "比较失败：无法读取对比图纸");
                return;
            }
        };
        let diff = compare_documents(&self.doc, &other);
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("对比图纸");
        let mut report = format!("当前图纸  vs  {file_name}\n");
        if diff.is_identical() {
            report.push_str("\n两份图纸内容一致，未发现差异。");
            self.status = "图纸比较：两份图纸一致".to_string();
        } else {
            report.push_str(&format!(
                "\n对比图纸新增实体：{} 个\n当前图纸独有实体：{} 个\n图层差异：{} 项\n",
                diff.added.len(),
                diff.removed.len(),
                diff.layer_changes.len()
            ));
            if !diff.added.is_empty() {
                report.push_str("\n【对比图纸新增】\n");
                for item in diff.added.iter().take(40) {
                    report.push_str(&format!("· {item}\n"));
                }
                if diff.added.len() > 40 {
                    report.push_str(&format!("… 其余 {} 项\n", diff.added.len() - 40));
                }
            }
            if !diff.removed.is_empty() {
                report.push_str("\n【当前图纸独有】\n");
                for item in diff.removed.iter().take(40) {
                    report.push_str(&format!("· {item}\n"));
                }
                if diff.removed.len() > 40 {
                    report.push_str(&format!("… 其余 {} 项\n", diff.removed.len() - 40));
                }
            }
            if !diff.layer_changes.is_empty() {
                report.push_str("\n【图层差异】\n");
                for item in &diff.layer_changes {
                    report.push_str(&format!("· {item}\n"));
                }
            }
            self.status = format!(
                "图纸比较完成：新增 {} / 独有 {} / 图层差异 {}",
                diff.added.len(),
                diff.removed.len(),
                diff.layer_changes.len()
            );
        }
        self.compare_report = Some(report);
    }

    fn batch_publish_files(&mut self, ctx: &egui::Context) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter("CAD 图纸 (.rcad/.dxf)", &["rcad", "dxf"])
            .pick_files()
        else {
            return;
        };
        let paths: Vec<String> = files
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        self.batch_publish_paths(ctx, &paths);
    }

    fn batch_publish_paths(&mut self, ctx: &egui::Context, paths: &[String]) {
        if paths.is_empty() {
            self.toast_message(ctx, "没有可发布的图纸");
            return;
        }
        if self.batch_publish_job.is_some() || self.pdf_export_job.is_some() {
            self.toast_message(ctx, "正在导出 PDF，请稍候…");
            return;
        }
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let paths_vec = paths.to_vec();
        let setup = self.print_setup;
        let worker_dir = dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("batch-publish".to_string())
            .spawn(move || {
                let report = print::publish_pdfs_batch(&paths_vec, &worker_dir, &setup);
                let _ = tx.send(Ok(BatchPublishOutcome {
                    success: report.success,
                    failures: report.failures,
                    dir: worker_dir,
                }));
                repaint_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.batch_publish_job = Some(BatchPublishJob { rx });
                self.status = format!("正在批量发布 {} 个 PDF…", paths.len());
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(error) => {
                let message = format!("无法启动批量发布线程: {error}");
                tracing::warn!(%error, "failed to spawn batch publish thread");
                self.status = message.clone();
                self.toast_message(ctx, message);
            }
        }
    }

    fn finish_spline(&mut self, points: Vec<Point2>, closed: bool) {
        if points.len() >= 2 {
            let closed = closed && points.len() >= 3;
            self.add_geometry(Geometry::Spline(Spline::new(points, closed)));
        }
        self.command = Command::Spline { points: Vec::new() };
        self.current_snap = None;
    }

    fn finish_spline_open(&mut self) {
        let command = std::mem::replace(&mut self.command, Command::None);
        if let Command::Spline { points } = command {
            if points.len() >= 2 {
                self.finish_spline(points, false);
            } else {
                self.command = Command::Spline { points };
            }
        } else {
            self.command = command;
        }
    }

    fn finish_leader(&mut self, points: Vec<Point2>) {
        if points.len() >= 2 {
            let leader = Leader {
                points,
                text: "注释".to_string(),
                text_height: self.leader_text_height(),
                arrow_size: self.leader_arrow_size(),
            };
            self.add_geometry(Geometry::Leader(leader));
        }
        self.command = Command::Leader { points: Vec::new() };
        self.current_snap = None;
    }

    fn finish_leader_open(&mut self) {
        let command = std::mem::replace(&mut self.command, Command::None);
        if let Command::Leader { points } = command {
            if points.len() >= 2 {
                self.finish_leader(points);
            } else {
                self.command = Command::Leader { points };
            }
        } else {
            self.command = command;
        }
    }

    fn insert_field_token(&mut self, token: &str) {
        if self.selection.len() == 1 {
            let id = self.selection[0];
            if let Some(entity) = self.doc.entity(id).cloned() {
                match entity.geometry() {
                    Geometry::Text(text) => {
                        let content = if text.content.trim().is_empty() {
                            token.to_string()
                        } else {
                            format!("{} {}", text.content, token)
                        };
                        let geometry =
                            Geometry::Text(Text::new(text.position, text.height, content));
                        match self.doc.transact(|tx| tx.update_geometry(id, geometry)) {
                            Ok(()) => {
                                self.status = format!("已在选中文字中插入字段 {token}");
                            }
                            Err(error) => {
                                self.status = format!("插入字段失败: {error}");
                            }
                        }
                        return;
                    }
                    Geometry::Leader(leader) => {
                        let content = if leader.text.trim().is_empty() {
                            token.to_string()
                        } else {
                            format!("{} {}", leader.text, token)
                        };
                        let geometry = Geometry::Leader(Leader {
                            points: leader.points.clone(),
                            text: content,
                            text_height: leader.text_height,
                            arrow_size: leader.arrow_size,
                        });
                        match self.doc.transact(|tx| tx.update_geometry(id, geometry)) {
                            Ok(()) => {
                                self.status = format!("已在选中引线中插入字段 {token}");
                            }
                            Err(error) => {
                                self.status = format!("插入字段失败: {error}");
                            }
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        let height = self.text_style_height();
        let position = self.camera.center;
        if self.add_geometry(Geometry::Text(Text::new(position, height, token))) {
            self.status = format!("已插入字段 {token}（会自动展开为当前值）");
        }
    }

    fn commit_break(&mut self, id: EntityId, p1: Point2, p2: Option<Point2>) -> bool {
        let Some(entity) = self.doc.entity(id).cloned() else {
            self.status = "打断失败：实体不存在".to_string();
            return false;
        };
        let Some(pieces) = break_geometry(entity.geometry(), p1, p2) else {
            self.status = "打断：该位置无法打断（可能位于端点或无法分段）".to_string();
            return false;
        };
        let layer = entity.layer();
        let style = entity.style();
        let count = pieces.len();
        let result = self.doc.transact(|tx| {
            if pieces.is_empty() {
                tx.remove_entity(id)?;
            } else {
                tx.update_geometry(id, pieces[0].clone())?;
                for piece in &pieces[1..] {
                    let new_id = tx.add_entity(piece.clone(), layer)?;
                    if style != EntityStyle::BY_LAYER {
                        tx.set_entity_style(new_id, style)?;
                    }
                }
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status = if count == 0 {
                    "已打断（整段删除）".to_string()
                } else {
                    format!("已打断，剩余 {count} 段")
                };
                self.prune_selection();
                true
            }
            Err(error) => {
                self.status = format!("打断失败: {error}");
                false
            }
        }
    }

    fn finish_revision_cloud(&mut self, points: Vec<Point2>, closed: bool) {
        let radius = 14.0 / self.camera.zoom;
        if points.len() >= 2 {
            if let Some(geometry) = revision_cloud(&points, closed && points.len() >= 3, radius) {
                self.add_geometry(geometry);
            }
        }
        self.command = Command::RevisionCloud { points: Vec::new() };
        self.current_snap = None;
    }

    fn finish_revision_cloud_open(&mut self) {
        let command = std::mem::replace(&mut self.command, Command::None);
        if let Command::RevisionCloud { points } = command {
            self.finish_revision_cloud(points, false);
        } else {
            self.command = command;
        }
    }

    fn join_selection(&mut self, ctx: &egui::Context) {
        let geometries: Vec<Geometry> = self
            .selection
            .iter()
            .filter_map(|id| self.doc.entity(*id).map(|e| e.geometry().clone()))
            .collect();
        if geometries.len() < 2 {
            self.status = "请先选择至少两个要合并的直线、圆弧或多段线".to_string();
            self.toast_message(ctx, "请先选择至少两个要合并的对象");
            return;
        }
        let Some(joined) = join_geometries(&geometries) else {
            self.status = "合并失败：对象类型不同、不相连或不在同一直线/圆上".to_string();
            self.toast_message(ctx, "合并失败：对象类型不同或不相连");
            return;
        };
        let ids = self.selection.clone();
        let first = ids[0];
        let result = self.doc.transact(|tx| {
            tx.update_geometry(first, joined)?;
            for id in &ids[1..] {
                tx.remove_entity(*id)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.selection = vec![first];
                self.status = format!("已合并 {} 个对象", ids.len());
            }
            Err(error) => self.status = format!("合并失败: {error}"),
        }
    }

    fn open_array_dialog(&mut self, ctx: &egui::Context) {
        if self.selection.is_empty() {
            self.toast_message(ctx, "请先选择要阵列的对象");
            return;
        }
        let mut bounds: Option<Aabb> = None;
        for id in &self.selection {
            if let Some(entity) = self.doc.entity(*id) {
                if let Some(bbox) = self.doc.geometry_bounds(entity.geometry()) {
                    bounds = Some(match bounds {
                        Some(current) => current.union(&bbox),
                        None => bbox,
                    });
                }
            }
        }
        let (center, width, height) = match bounds {
            Some(bbox) => (bbox.center(), bbox.width(), bbox.height()),
            None => (pt(0.0, 0.0), 0.0, 0.0),
        };
        let col_spacing = if width > 1e-9 {
            width * 1.2
        } else {
            self.zoom_tol(40.0)
        };
        let row_spacing = if height > 1e-9 {
            height * 1.2
        } else {
            self.zoom_tol(40.0)
        };
        self.array_dialog = Some(ui::ArrayDialogState {
            mode: ui::ArrayMode::Rectangular,
            rows: 2,
            cols: 2,
            row_spacing,
            col_spacing,
            center,
            count: 4,
            angle_deg: 360.0,
            error: None,
        });
    }

    fn apply_array(&mut self, state: &ui::ArrayDialogState) -> Result<(), String> {
        let sources: Vec<(Geometry, LayerId, EntityStyle)> = self
            .selection
            .iter()
            .filter_map(|id| {
                self.doc
                    .entity(*id)
                    .map(|entity| (entity.geometry().clone(), entity.layer(), entity.style()))
            })
            .collect();
        if sources.is_empty() {
            return Err("请先选择要阵列的对象".to_string());
        }
        let transforms: Vec<Transform2> = match state.mode {
            ui::ArrayMode::Rectangular => {
                if state.rows == 0 || state.cols == 0 {
                    return Err("行数和列数至少为 1".to_string());
                }
                if state.rows as usize * state.cols as usize > 2000 {
                    return Err("阵列总数量过多（最多 2000）".to_string());
                }
                if !(state.row_spacing.is_finite() && state.col_spacing.is_finite()) {
                    return Err("行距和列距必须是有限数值".to_string());
                }
                let mut ts = Vec::new();
                for row in 0..state.rows {
                    for col in 0..state.cols {
                        if row == 0 && col == 0 {
                            continue;
                        }
                        ts.push(Transform2::translation(
                            pt(
                                col as f64 * state.col_spacing,
                                row as f64 * state.row_spacing,
                            ) - pt(0.0, 0.0),
                        ));
                    }
                }
                ts
            }
            ui::ArrayMode::Polar => {
                if state.count < 2 {
                    return Err("环形阵列项目数至少为 2".to_string());
                }
                if state.count > 500 {
                    return Err("环形阵列项目数过多（最多 500）".to_string());
                }
                if !state.angle_deg.is_finite() {
                    return Err("填充角度必须是有限数值".to_string());
                }
                let full = (state.angle_deg.abs() - 360.0).abs() < 1e-6;
                let mut ts = Vec::new();
                for k in 1..state.count {
                    let angle = if full {
                        k as f64 * 360.0 / state.count as f64
                    } else if state.count > 1 {
                        k as f64 * state.angle_deg / (state.count as f64 - 1.0)
                    } else {
                        0.0
                    };
                    ts.push(Transform2::rotation_about(state.center, angle.to_radians()));
                }
                ts
            }
        };
        let original = self.selection.clone();
        let result = self.doc.transact(|tx| {
            let mut ids = original.clone();
            for transform in &transforms {
                for (geometry, layer, style) in &sources {
                    let transformed = geometry
                        .try_transformed(transform)
                        .ok_or(DocumentError::InvalidTransform)?;
                    let id = tx.add_entity(transformed, *layer)?;
                    if *style != EntityStyle::BY_LAYER {
                        tx.set_entity_style(id, *style)?;
                    }
                    ids.push(id);
                }
            }
            Ok(ids)
        });
        match result {
            Ok(ids) => {
                self.status = format!("阵列完成：共 {} 个对象", ids.len());
                self.selection = ids;
                self.array_dialog = None;
                Ok(())
            }
            Err(error) => Err(format!("阵列失败: {error}")),
        }
    }

    fn open_fillet_dialog(&mut self, _ctx: &egui::Context) {
        self.fillet_dialog = Some(ui::FilletDialogState {
            radius: self.fillet_radius,
            trim: self.fillet_trim,
            error: None,
        });
    }

    fn open_chamfer_dialog(&mut self, _ctx: &egui::Context) {
        self.chamfer_dialog = Some(ui::ChamferDialogState {
            d1: self.chamfer_d1,
            d2: self.chamfer_d2,
            trim: self.chamfer_trim,
            error: None,
        });
    }

    fn start_export_image(&mut self, ctx: &egui::Context) {
        if self.pending_image_export.is_some() {
            self.status = "正在导出图像…".to_string();
            return;
        }
        let default_name = self
            .current_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
            .map(|stem| format!("{stem}.png"))
            .unwrap_or_else(|| "rustcad.png".to_string());
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(default_name)
            .add_filter("PNG 图像", &["png"])
            .save_file()
        else {
            return;
        };
        self.pending_image_export = Some(path);
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        self.status = "正在导出图像…".to_string();
    }

    fn finish_export_image(&mut self, image: &egui::ColorImage, pixels_per_point: f32) {
        let Some(path) = self.pending_image_export.take() else {
            return;
        };
        let rect = self.last_canvas_rect;
        let img_w = image.size[0];
        let img_h = image.size[1];
        let to_px = |value: f32, max: usize| -> usize {
            (value * pixels_per_point).round().clamp(0.0, max as f32) as usize
        };
        let x0 = to_px(rect.left(), img_w);
        let x1 = to_px(rect.right(), img_w);
        let y0 = to_px(rect.top(), img_h);
        let y1 = to_px(rect.bottom(), img_h);
        let (x0, x1, y0, y1) = if x1 > x0 && y1 > y0 {
            (x0, x1, y0, y1)
        } else {
            (0, img_w, 0, img_h)
        };
        let width = x1 - x0;
        let height = y1 - y0;
        let mut pixels = Vec::with_capacity(width * height);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = image.pixels[y * img_w + x];
                pixels.push([c.r(), c.g(), c.b()]);
            }
        }
        match crate::image_export::write_png(&path, width as u32, height as u32, &pixels) {
            Ok(()) => {
                self.status = format!("已导出图像：{}（{}×{}）", path.display(), width, height);
            }
            Err(error) => self.status = format!("导出图像失败: {error}"),
        }
    }

    fn commit_grip(&mut self, world: Point2) {
        let Some(drag) = self.grip_drag.take() else {
            return;
        };
        let Some(entity) = self.doc.entity(drag.entity) else {
            return;
        };
        let Some(new_geometry) = entity.geometry().move_grip(drag.grip, world) else {
            self.status = "夹点编辑无效（半径或角度退化）".to_string();
            return;
        };
        if new_geometry == *entity.geometry() {
            return;
        }
        match self
            .doc
            .transact(|tx| tx.update_geometry(drag.entity, new_geometry))
        {
            Ok(()) => {
                if self.doc.constraints().is_empty() {
                    self.status.clear();
                } else {
                    let _ = self.solve_constraints_now();
                }
            }
            Err(error) => self.status = format!("编辑失败: {error}"),
        }
    }

    fn finish_polyline(&mut self, points: Vec<Point2>, closed: bool) {
        if points.len() >= 2 {
            self.add_geometry(Geometry::Polyline(Polyline::new(points, closed)));
        }
        // 留在多段线工具，便于连续绘制
        self.command = Command::Polyline { points: Vec::new() };
        self.current_snap = None;
    }

    fn finish_polyline_open(&mut self) {
        let command = std::mem::replace(&mut self.command, Command::None);
        if let Command::Polyline { points } = command {
            self.finish_polyline(points, false);
        } else {
            self.command = command;
        }
    }

    /// 当前命令/夹点拖拽的方向约束基准点（用于正交模式）。
    fn active_base_point(&self) -> Option<Point2> {
        if let Some(drag) = &self.grip_drag {
            return Some(drag.origin);
        }
        match &self.command {
            Command::Line { start: Some(p) } => Some(*p),
            Command::Polyline { points }
            | Command::RevisionCloud { points }
            | Command::Spline { points }
            | Command::Leader { points }
            | Command::Ellipse { points } => points.last().copied(),
            Command::Rect { first: Some(p) } => Some(*p),
            Command::Circle { center: Some(c) } => Some(*c),
            Command::Arc { center, start } => (*start).or(*center),
            Command::Rotate { base: Some(b) } | Command::Scale { base: Some(b) } => Some(*b),
            Command::Mirror { first: Some(p) } => Some(*p),
            Command::Move { base: Some(b) } | Command::Copy { base: Some(b) } => Some(*b),
            Command::Break {
                target: Some(_),
                first: Some(p),
            } => Some(*p),
            Command::Stretch { base: Some(b), .. } => Some(*b),
            Command::Stretch {
                start: Some(s),
                end: None,
                ..
            } => Some(*s),
            Command::Stretch { end: Some(e), .. } => Some(*e),
            Command::LinearDim { p1, p2 } | Command::AlignedDim { p1, p2 } => (*p2).or(*p1),
            Command::AngularDim { vertex, p1 } => (*p1).or(*vertex),
            Command::DimContinue { last } => *last,
            Command::OrdinateDim { point } => *point,
            _ => None,
        }
    }

    /// 缩放工具的参考距离：基点到最后选中实体首个夹点的距离。
    fn scale_reference(&self, base: Point2) -> f64 {
        self.selection
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .find_map(|entity| {
                entity
                    .geometry()
                    .grips()
                    .first()
                    .map(|g| distance(base, *g))
            })
            .filter(|d| *d > 1e-9)
            .unwrap_or_else(|| self.zoom_tol(60.0))
    }

    fn format_number(&self, value_mm: f64) -> String {
        let units = self.doc.units();
        let converted = units.unit.from_millimeters(value_mm);
        format!("{:.*}", units.decimals as usize, converted)
    }

    fn format_length(&self, value_mm: f64) -> String {
        let units = self.doc.units();
        let converted = units.unit.from_millimeters(value_mm);
        let symbol = units.unit.symbol();
        if symbol.is_empty() {
            format!("{:.*}", units.decimals as usize, converted)
        } else {
            format!("{:.*} {}", units.decimals as usize, converted, symbol)
        }
    }

    fn unit_label(&self) -> &'static str {
        self.doc.units().unit.label()
    }

    /// 强制重建场景快照（REGEN）。
    fn regenerate(&mut self) {
        self.rebuild_scene_full();
        self.status = format!("已重生成：{} 个实体", self.scene.entities().len());
    }

    /// 清理未使用的图层与块定义。
    fn purge_document(&mut self) {
        let default_layer = self.doc.default_layer();
        let current_layer = self.current_layer;
        let block_component_layers: Vec<String> = self
            .doc
            .blocks()
            .flat_map(|block| block.components().iter())
            .map(|component| component.layer_name.trim().to_ascii_lowercase())
            .collect();
        let unused_layers: Vec<LayerId> = self
            .doc
            .layers()
            .filter(|(id, layer)| {
                *id != default_layer
                    && *id != current_layer
                    && !self.doc.entities().any(|(_, e)| e.layer() == *id)
                    && !block_component_layers
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(layer.name()))
            })
            .map(|(id, _)| id)
            .collect();
        let unused_blocks: Vec<_> = self
            .doc
            .blocks()
            .filter(|block| {
                let uuid = block.persistent_id();
                !self.doc.entities().any(|(_, entity)| {
                    matches!(entity.geometry(), Geometry::Block(r) if r.block == uuid)
                })
            })
            .map(|block| block.persistent_id())
            .collect();
        let layer_count = unused_layers.len();
        let block_count = unused_blocks.len();
        if layer_count == 0 && block_count == 0 {
            self.status = "清理完成：没有可清理项".to_string();
            return;
        }
        let result = self.doc.transact(|tx| {
            for id in &unused_layers {
                tx.remove_layer(*id)?;
            }
            for uuid in &unused_blocks {
                tx.remove_block_definition(*uuid)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.status = format!(
                    "清理完成：删除 {layer_count} 个未使用图层、{block_count} 个未使用块定义"
                );
            }
            Err(error) => self.status = format!("清理失败: {error}"),
        }
    }

    /// 文档完整性审计，结果写入报告窗口。
    fn audit_document(&mut self) {
        let mut issues: Vec<String> = Vec::new();
        let mut entity_count = 0usize;
        for (id, entity) in self.doc.entities() {
            entity_count += 1;
            if let Err(error) = entity.geometry().validate() {
                issues.push(format!("实体 {id:?}: 几何非法（{error}）"));
            }
            if self.doc.layer(entity.layer()).is_none() {
                issues.push(format!("实体 {id:?}: 引用不存在的图层"));
            }
            if let Geometry::Block(block_ref) = entity.geometry() {
                if self.doc.block_by_uuid(block_ref.block).is_none() {
                    issues.push(format!(
                        "实体 {id:?}: 引用不存在的块定义 {}",
                        block_ref.block
                    ));
                }
            }
        }
        let mut layer_names: Vec<String> = Vec::new();
        for (_, layer) in self.doc.layers() {
            let name = layer.name().trim().to_ascii_lowercase();
            if name.is_empty() {
                issues.push("存在空名称图层".to_string());
            } else if layer_names.contains(&name) {
                issues.push(format!("图层名称重复：{}", layer.name()));
            } else {
                layer_names.push(name);
            }
            if !cad_core::is_valid_lineweight(layer.lineweight()) {
                issues.push(format!("图层 {} 线宽非法", layer.name()));
            }
            if !cad_core::is_valid_transparency(layer.transparency()) {
                issues.push(format!("图层 {} 透明度非法", layer.name()));
            }
        }
        let mut block_names: Vec<String> = Vec::new();
        for block in self.doc.blocks() {
            let name = block.name().trim().to_ascii_lowercase();
            if name.is_empty() {
                issues.push("存在空名称块定义".to_string());
            } else if block_names.contains(&name) {
                issues.push(format!("块名称重复：{}", block.name()));
            } else {
                block_names.push(name);
            }
            if block.components().is_empty() {
                issues.push(format!("块「{}」没有成员实体", block.name()));
            }
            for component in block.components() {
                if let Err(error) = component.geometry.validate() {
                    issues.push(format!("块「{}」组件几何非法：{error}", block.name()));
                }
            }
        }
        if self.doc.named_views().iter().any(|v| v.validate().is_err()) {
            issues.push("命名视图数据非法".to_string());
        }
        if self
            .doc
            .layer_states()
            .iter()
            .any(|s| s.validate().is_err())
        {
            issues.push("图层状态数据非法".to_string());
        }
        if self.doc.units().validate().is_err() {
            issues.push("单位设置非法".to_string());
        }
        let report = if issues.is_empty() {
            format!(
                "审计完成：未发现错误。\n实体 {entity_count} 个，图层 {} 个，块定义 {} 个，命名视图 {} 个，图层状态 {} 个。",
                self.doc.layer_count(),
                self.doc.block_count(),
                self.doc.named_views().len(),
                self.doc.layer_states().len()
            )
        } else {
            let mut text = format!("发现 {} 个问题：\n", issues.len());
            for issue in &issues {
                text.push_str("· ");
                text.push_str(issue);
                text.push('\n');
            }
            text
        };
        self.status = if issues.is_empty() {
            "图形审计完成：无错误".to_string()
        } else {
            format!("图形审计完成：发现 {} 个问题", issues.len())
        };
        self.audit_report = Some(report);
    }

    /// 在命令状态下处理一次点击（坐标已应用对象捕捉）。
    fn handle_click(&mut self, world: Point2, raw_world: Point2) {
        let click_tag = dim_command_tag(&self.command);
        if click_tag == 0 || click_tag != self.pending_dim_tag {
            self.pending_dim_links.clear();
            self.pending_dim_target_entity = None;
            self.pending_dim_tag = click_tag;
        }
        if let Some(role) = dim_click_role(&self.command) {
            if let Some(link) = self.dim_link_from_snap(world, role) {
                self.pending_dim_links
                    .retain(|existing| existing.role != role);
                self.pending_dim_links.push(link);
            }
        }
        let command = std::mem::replace(&mut self.command, Command::None);
        match command {
            Command::None => {}
            Command::Line { start } => match start {
                None => self.command = Command::Line { start: Some(world) },
                Some(start_point) => {
                    if distance(start_point, world) > 0.0 {
                        self.add_geometry(Geometry::Line(Segment::new(start_point, world)));
                    }
                    self.command = Command::Line { start: None };
                }
            },
            Command::Circle { center } => match center {
                None => {
                    self.command = Command::Circle {
                        center: Some(world),
                    }
                }
                Some(center_point) => {
                    let radius = distance(center_point, world);
                    if radius > 0.0 {
                        match Circle::new(center_point, radius) {
                            Ok(circle) => {
                                self.add_geometry(Geometry::Circle(circle));
                            }
                            Err(error) => self.status = format!("创建失败: {error}"),
                        }
                        self.command = Command::Circle { center: None };
                    }
                }
            },
            Command::Arc { center, start } => match (center, start) {
                (None, _) => {
                    self.command = Command::Arc {
                        center: Some(world),
                        start: None,
                    }
                }
                (Some(center_point), None) => {
                    if distance(center_point, world) > 0.0 {
                        self.command = Command::Arc {
                            center: Some(center_point),
                            start: Some(world),
                        };
                    }
                }
                (Some(center_point), Some(start_point)) => {
                    let radius = distance(center_point, start_point);
                    let start_angle =
                        (start_point.y - center_point.y).atan2(start_point.x - center_point.x);
                    let end_angle = (world.y - center_point.y).atan2(world.x - center_point.x);
                    let sweep = (end_angle - start_angle).rem_euclid(TAU);
                    if sweep > 1e-12 && sweep < TAU - 1e-12 {
                        match Arc::new(center_point, radius, start_angle, sweep) {
                            Ok(arc) => {
                                self.add_geometry(Geometry::Arc(arc));
                            }
                            Err(error) => self.status = format!("创建失败: {error}"),
                        }
                        self.command = Command::Arc {
                            center: None,
                            start: None,
                        };
                    } else {
                        self.status =
                            "圆弧：终点方向与起点重合，请重新点击终点（Esc 取消）".to_string();
                        self.command = Command::Arc {
                            center: Some(center_point),
                            start: Some(start_point),
                        };
                    }
                }
            },
            Command::Polyline { mut points } => {
                // 点回起点：闭合并提交
                if let Some(&first) = points.first() {
                    if points.len() >= 2 && distance(first, world) <= self.zoom_tol(PICK_PIXELS) {
                        self.finish_polyline(points, true);
                        return;
                    }
                }
                let duplicate = points.last().is_some_and(|&last| {
                    distance(last, world) <= 1e-9 * (1.0 + world.x.abs().max(world.y.abs()))
                });
                if !duplicate {
                    points.push(world);
                }
                self.command = Command::Polyline { points };
            }
            Command::Rect { first } => match first {
                None => self.command = Command::Rect { first: Some(world) },
                Some(a) => {
                    if (world.x - a.x).abs() > 0.0 && (world.y - a.y).abs() > 0.0 {
                        let points = rectangle_points(a, world);
                        self.add_geometry(Geometry::Polyline(Polyline::new(points, true)));
                        self.command = Command::Rect { first: None };
                    } else {
                        self.status = "矩形：宽高不能为 0，请重新指定对角点".to_string();
                        self.command = Command::Rect { first: Some(a) };
                    }
                }
            },
            Command::Measure { mut points, line } => {
                // 已有第一点：测两点距离 / ΔX / ΔY / 倾角
                if points.len() == 1 {
                    let a = points[0];
                    let len = distance(a, world);
                    if len > 0.0 {
                        let dx = world.x - a.x;
                        let dy = world.y - a.y;
                        let angle = dy.atan2(dx).to_degrees();
                        let len_text = self.format_length(len);
                        let dx_text = self.format_number(dx);
                        let dy_text = self.format_number(dy);
                        let text = format!(
                            "距离 {len_text}   ΔX {dx_text}   ΔY {dy_text}   倾角 {angle:.2}°"
                        );
                        self.status = format!("测量：距离 {len_text}，倾角 {angle:.2}°");
                        self.measure_result = Some(text);
                        self.command = Command::Measure {
                            points: Vec::new(),
                            line: None,
                        };
                    }
                    return;
                }
                // 已拾取第一条直线：再点一条直线测夹角
                if let Some((p1, p2)) = line {
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| self.doc.entity(id).map(|e| e.geometry().clone()));
                    if let Some(Geometry::Line(seg)) = picked {
                        let (v1x, v1y) = (p2.x - p1.x, p2.y - p1.y);
                        let (v2x, v2y) = (seg.end.x - seg.start.x, seg.end.y - seg.start.y);
                        let n1 = (v1x * v1x + v1y * v1y).sqrt();
                        let n2 = (v2x * v2x + v2y * v2y).sqrt();
                        if n1 > 0.0 && n2 > 0.0 {
                            let cos = ((v1x * v2x + v1y * v2y) / (n1 * n2)).clamp(-1.0, 1.0);
                            let angle = cos.acos().to_degrees();
                            self.status = format!("测量：两直线夹角 {angle:.2}°");
                            self.measure_result = Some(format!("两直线夹角 {angle:.2}°"));
                            self.command = Command::Measure {
                                points: Vec::new(),
                                line: None,
                            };
                            return;
                        }
                    }
                    points.clear();
                    self.status = "测量：指定第二点（测距离）".to_string();
                    self.command = Command::Measure {
                        points: vec![world],
                        line: None,
                    };
                    return;
                }
                // 无待测状态：先尝试拾取圆 / 圆弧 / 直线
                let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                    .and_then(|id| self.doc.entity(id).map(|e| e.geometry().clone()));
                match picked {
                    Some(Geometry::Circle(circle)) => {
                        let r_text = self.format_length(circle.radius());
                        let d_text = self.format_length(circle.radius() * 2.0);
                        let text = format!("圆  半径 {r_text}   直径 {d_text}");
                        self.status = format!("测量：{text}");
                        self.measure_result = Some(text);
                        self.command = Command::Measure {
                            points: Vec::new(),
                            line: None,
                        };
                    }
                    Some(Geometry::Arc(arc)) => {
                        let r_text = self.format_length(arc.radius());
                        let d_text = self.format_length(arc.radius() * 2.0);
                        let len_text = self.format_length(arc.length());
                        let text = format!("圆弧  半径 {r_text}   直径 {d_text}   弧长 {len_text}");
                        self.status = format!("测量：{text}");
                        self.measure_result = Some(text);
                        self.command = Command::Measure {
                            points: Vec::new(),
                            line: None,
                        };
                    }
                    Some(Geometry::Line(seg)) => {
                        let len = seg.length();
                        let angle = (seg.end.y - seg.start.y)
                            .atan2(seg.end.x - seg.start.x)
                            .to_degrees();
                        let len_text = self.format_length(len);
                        let text = format!("直线  长度 {len_text}   倾角 {angle:.2}°");
                        self.status = "测量：再次点击另一条直线可测夹角".to_string();
                        self.measure_result = Some(text);
                        self.command = Command::Measure {
                            points: Vec::new(),
                            line: Some((seg.start, seg.end)),
                        };
                    }
                    _ => {
                        self.status = "测量：指定第二点（测距离）".to_string();
                        self.command = Command::Measure {
                            points: vec![world],
                            line: None,
                        };
                    }
                }
            }
            Command::Point => {
                self.add_geometry(Geometry::Point(world));
                self.command = Command::Point;
            }
            Command::DiameterDim { target } => match target {
                None => {
                    self.pending_dim_target_entity = None;
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| self.doc.entity(id).map(|e| (id, e.geometry().clone())))
                        .and_then(|(id, geometry)| match geometry {
                            Geometry::Circle(circle) => {
                                Some((circle.center(), circle.radius(), id))
                            }
                            Geometry::Arc(arc) => Some((arc.center(), arc.radius(), id)),
                            _ => None,
                        });
                    match picked {
                        Some((center, radius, entity)) => {
                            self.pending_dim_target_entity = Some(entity);
                            self.status = "直径标注：点击放置尺寸线方向".to_string();
                            self.command = Command::DiameterDim {
                                target: Some((center, radius)),
                            };
                        }
                        None => {
                            self.status = "直径标注：请点击圆或圆弧".to_string();
                            self.command = Command::DiameterDim { target: None };
                        }
                    }
                }
                Some((center, radius)) => {
                    if distance(center, world) > 0.0 {
                        let angle = (world.y - center.y).atan2(world.x - center.x);
                        self.add_dimension(DimensionKind::Diameter {
                            center,
                            radius,
                            angle,
                        });
                    }
                    self.command = Command::DiameterDim { target: None };
                }
            },
            Command::Ellipse { mut points } => match points.len() {
                0 => {
                    points.push(world);
                    self.status = "椭圆：指定轴第二个端点".to_string();
                    self.command = Command::Ellipse { points };
                }
                1 => {
                    if distance(points[0], world) > 0.0 {
                        points.push(world);
                        self.status = "椭圆：指定另一轴的距离".to_string();
                    }
                    self.command = Command::Ellipse { points };
                }
                _ => {
                    let a = points[0];
                    let b = points[1];
                    let center = pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                    let v = b - a;
                    let len = v.norm();
                    if len > 0.0 {
                        let rx = len * 0.5;
                        let rotation = v.y.atan2(v.x);
                        let ux = rotation.cos();
                        let uy = rotation.sin();
                        let perp = ((world.x - center.x) * (-uy) + (world.y - center.y) * ux).abs();
                        let ry = if perp > 1e-9 {
                            perp
                        } else {
                            distance(center, world)
                        };
                        if ry > 0.0 {
                            match Ellipse::new(center, rx, ry, rotation) {
                                Ok(ellipse) => {
                                    self.add_geometry(Geometry::Ellipse(ellipse));
                                }
                                Err(error) => {
                                    self.status = format!("创建椭圆失败: {error}");
                                }
                            }
                        }
                    }
                    self.command = Command::Ellipse { points: Vec::new() };
                }
            },
            Command::ArcLengthDim { target } => match target {
                None => {
                    self.pending_dim_target_entity = None;
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| self.doc.entity(id).map(|e| (id, e.geometry().clone())))
                        .and_then(|(id, geometry)| match geometry {
                            Geometry::Arc(arc) => Some((
                                (
                                    arc.center(),
                                    arc.radius(),
                                    arc.start_angle(),
                                    arc.sweep_angle(),
                                ),
                                id,
                            )),
                            _ => None,
                        });
                    match picked {
                        Some((target, entity)) => {
                            self.pending_dim_target_entity = Some(entity);
                            self.status = "弧长标注：指定尺寸弧位置".to_string();
                            self.command = Command::ArcLengthDim {
                                target: Some(target),
                            };
                        }
                        None => {
                            self.status = "弧长标注：请点击圆弧".to_string();
                            self.command = Command::ArcLengthDim { target: None };
                        }
                    }
                }
                Some((center, radius, start, sweep)) => {
                    let dim_radius = distance(center, world);
                    if dim_radius > 0.0 {
                        self.add_dimension(DimensionKind::ArcLength {
                            center,
                            radius,
                            start_angle: start,
                            sweep_angle: sweep,
                            dim_radius,
                        });
                    }
                    self.command = Command::ArcLengthDim { target: None };
                }
            },
            Command::OrdinateDim { point } => match point {
                None => {
                    self.status = "坐标标注：指定引线终点（水平显 X / 垂直显 Y）".to_string();
                    self.command = Command::OrdinateDim { point: Some(world) };
                }
                Some(p) => {
                    if distance(p, world) > 0.0 {
                        let axis = if (world.x - p.x).abs() >= (world.y - p.y).abs() {
                            OrdinateAxis::X
                        } else {
                            OrdinateAxis::Y
                        };
                        self.add_dimension(DimensionKind::Ordinate {
                            point: p,
                            leader_point: world,
                            axis,
                        });
                    }
                    self.command = Command::OrdinateDim { point: None };
                }
            },
            Command::DimContinue { last } => {
                let Some(anchor) = self.last_linear_dim else {
                    self.status = "连续标注：请先创建一个线性标注".to_string();
                    self.command = Command::DimContinue { last: None };
                    return;
                };
                let p1 = last.unwrap_or(anchor.last_point);
                if distance(p1, world) > 0.0 {
                    let added = self.add_dimension(DimensionKind::Linear {
                        p1,
                        p2: world,
                        line_point: anchor.line_point,
                        axis: anchor.axis,
                    });
                    if added {
                        self.last_linear_dim = Some(LinearDimAnchor {
                            last_point: world,
                            line_point: anchor.line_point,
                            axis: anchor.axis,
                        });
                    }
                    self.command = Command::DimContinue { last: Some(world) };
                } else {
                    self.command = Command::DimContinue { last };
                }
            }
            Command::Leader { mut points } => {
                let duplicate = points.last().is_some_and(|&last| {
                    distance(last, world) <= 1e-9 * (1.0 + world.x.abs().max(world.y.abs()))
                });
                if !duplicate {
                    points.push(world);
                }
                self.command = Command::Leader { points };
            }
            Command::Spline { mut points } => {
                if let Some(&first) = points.first() {
                    if points.len() >= 3 && distance(first, world) <= self.zoom_tol(PICK_PIXELS) {
                        self.finish_spline(points, true);
                        return;
                    }
                }
                let duplicate = points.last().is_some_and(|&last| {
                    distance(last, world) <= 1e-9 * (1.0 + world.x.abs().max(world.y.abs()))
                });
                if !duplicate {
                    points.push(world);
                }
                self.command = Command::Spline { points };
            }
            Command::AddMarkup => {
                self.markup_input = Some(ui::MarkupInputState {
                    position: world,
                    text: String::new(),
                    error: None,
                });
                self.command = Command::AddMarkup;
            }
            Command::Rotate { base } => match base {
                None => self.command = Command::Rotate { base: Some(world) },
                Some(base_point) => {
                    if distance(base_point, world) > 0.0 && !self.selection.is_empty() {
                        let angle = (world.y - base_point.y).atan2(world.x - base_point.x);
                        let transform = Transform2::rotation_about(base_point, angle);
                        let ids = self.selection.clone();
                        let result = self.doc.transact(|tx| {
                            for id in &ids {
                                tx.transform_entity(*id, &transform)?;
                            }
                            Ok(ids.len())
                        });
                        match result {
                            Ok(count) => {
                                self.status =
                                    format!("已旋转 {count} 个实体（{:.2}°）", angle.to_degrees())
                            }
                            Err(error) => self.status = format!("旋转失败: {error}"),
                        }
                    }
                }
            },
            Command::Scale { base } => match base {
                None => self.command = Command::Scale { base: Some(world) },
                Some(base_point) => {
                    let dist = distance(base_point, world);
                    let reference = self.scale_reference(base_point);
                    if dist > 0.0 && reference > 0.0 && !self.selection.is_empty() {
                        let factor = dist / reference;
                        if factor.is_finite() && factor > 0.0 {
                            let transform = Transform2::scaling_about(base_point, factor, factor);
                            let ids = self.selection.clone();
                            let result = self.doc.transact(|tx| {
                                for id in &ids {
                                    tx.transform_entity(*id, &transform)?;
                                }
                                Ok(ids.len())
                            });
                            match result {
                                Ok(count) => {
                                    self.status =
                                        format!("已缩放 {count} 个实体（比例 {factor:.4}）")
                                }
                                Err(error) => self.status = format!("缩放失败: {error}"),
                            }
                        }
                    }
                }
            },
            Command::Mirror { first } => match first {
                None => self.command = Command::Mirror { first: Some(world) },
                Some(a) => {
                    if distance(a, world) > 0.0 && !self.selection.is_empty() {
                        let transform = reflection_transform(a, world);
                        let sources: Vec<(Geometry, LayerId, EntityStyle)> = self
                            .selection
                            .iter()
                            .filter_map(|id| {
                                self.doc.entity(*id).map(|entity| {
                                    (entity.geometry().clone(), entity.layer(), entity.style())
                                })
                            })
                            .collect();
                        let result = self.doc.transact(|tx| {
                            let mut ids = Vec::with_capacity(sources.len());
                            for (geometry, layer, style) in &sources {
                                let transformed = geometry
                                    .try_transformed(&transform)
                                    .ok_or(DocumentError::InvalidTransform)?;
                                let id = tx.add_entity(transformed, *layer)?;
                                if *style != EntityStyle::BY_LAYER {
                                    tx.set_entity_style(id, *style)?;
                                }
                                ids.push(id);
                            }
                            Ok(ids)
                        });
                        match result {
                            Ok(ids) => {
                                let count = ids.len();
                                self.selection = ids;
                                self.status = format!("已镜像 {count} 个实体（保留原对象）");
                            }
                            Err(error) => self.status = format!("镜像失败: {error}"),
                        }
                    }
                }
            },
            Command::Match { source } => match source {
                None => {
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| {
                            self.doc
                                .entity(id)
                                .map(|entity| (entity.style(), entity.layer()))
                        });
                    match picked {
                        Some((style, layer)) => {
                            self.status =
                                "特性匹配：点击目标对象应用特性（Esc / 右键结束）".to_string();
                            self.command = Command::Match {
                                source: Some((style, layer)),
                            };
                        }
                        None => {
                            self.status = "特性匹配：请点击源对象".to_string();
                            self.command = Command::Match { source: None };
                        }
                    }
                }
                Some((style, layer)) => {
                    if let Some(target) =
                        pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                    {
                        let result = self.doc.transact(|tx| {
                            tx.set_entity_layer(target, layer)?;
                            tx.set_entity_style(target, style)?;
                            Ok(())
                        });
                        match result {
                            Ok(()) => self.status = "特性匹配：已应用源对象特性".to_string(),
                            Err(error) => self.status = format!("特性匹配失败: {error}"),
                        }
                    }
                    self.command = Command::Match {
                        source: Some((style, layer)),
                    };
                }
            },
            Command::Offset { source } => match source {
                None => {
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| {
                            self.doc.entity(id).map(|entity| {
                                (entity.geometry().clone(), entity.layer(), entity.style())
                            })
                        })
                        .filter(|(geometry, _, _)| {
                            matches!(
                                geometry,
                                Geometry::Line(_)
                                    | Geometry::Circle(_)
                                    | Geometry::Arc(_)
                                    | Geometry::Polyline(_)
                            )
                        });
                    match picked {
                        Some(source) => {
                            self.status =
                                "偏移：在目标侧点击确定偏移距离与方向（Esc 取消）".to_string();
                            self.command = Command::Offset {
                                source: Some(source),
                            };
                        }
                        None => {
                            self.status = "偏移：请点击直线、圆、圆弧或多段线".to_string();
                            self.command = Command::Offset { source: None };
                        }
                    }
                }
                Some((source_geometry, layer, style)) => {
                    let dist = source_geometry.distance_to_point(world);
                    if dist > 1e-9 {
                        if let Some(offset) = offset_geometry(&source_geometry, dist, world) {
                            let result = self.doc.transact(|tx| {
                                let id = tx.add_entity(offset, layer)?;
                                if style != EntityStyle::BY_LAYER {
                                    tx.set_entity_style(id, style)?;
                                }
                                Ok(id)
                            });
                            match result {
                                Ok(id) => {
                                    self.selection = vec![id];
                                    self.status = format!("已偏移（距离 {dist:.3} mm）");
                                }
                                Err(error) => self.status = format!("偏移失败: {error}"),
                            }
                        } else {
                            self.status =
                                "偏移：无法生成偏移几何（距离过大或类型不支持）".to_string();
                        }
                    } else {
                        self.status = "偏移：请在目标侧点击（距离需大于 0）".to_string();
                    }
                    self.command = Command::Offset { source: None };
                }
            },
            Command::Trim => {
                self.command = Command::Trim;
                let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                else {
                    self.status = "修剪：请点击要修剪的实体".to_string();
                    return;
                };
                let Some(entity) = self.doc.entity(id).cloned() else {
                    return;
                };
                if !matches!(
                    entity.geometry(),
                    Geometry::Line(_)
                        | Geometry::Circle(_)
                        | Geometry::Arc(_)
                        | Geometry::Polyline(_)
                ) {
                    self.status = "修剪：仅支持直线、圆、圆弧与多段线".to_string();
                    return;
                }
                let boundaries = self.boundaries_excluding(id);
                match trim_geometry(entity.geometry(), raw_world, &boundaries) {
                    Some(pieces) => {
                        let layer = entity.layer();
                        let style = entity.style();
                        let result = self.doc.transact(|tx| {
                            if pieces.is_empty() {
                                tx.remove_entity(id)?;
                            } else {
                                tx.update_geometry(id, pieces[0].clone())?;
                                for piece in &pieces[1..] {
                                    let new_id = tx.add_entity(piece.clone(), layer)?;
                                    if style != EntityStyle::BY_LAYER {
                                        tx.set_entity_style(new_id, style)?;
                                    }
                                }
                            }
                            Ok(())
                        });
                        match result {
                            Ok(()) => {
                                self.prune_selection();
                                self.status = if pieces.is_empty() {
                                    "已修剪（整段删除）".to_string()
                                } else {
                                    format!("已修剪，保留 {} 段", pieces.len())
                                };
                            }
                            Err(error) => self.status = format!("修剪失败: {error}"),
                        }
                    }
                    None => {
                        self.status = "修剪：点击位置没有可修剪的交点或边界".to_string();
                    }
                }
            }
            Command::Extend => {
                self.command = Command::Extend;
                let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                else {
                    self.status = "延伸：请点击要延伸的实体".to_string();
                    return;
                };
                let Some(entity) = self.doc.entity(id).cloned() else {
                    return;
                };
                if !matches!(
                    entity.geometry(),
                    Geometry::Line(_) | Geometry::Arc(_) | Geometry::Polyline(_)
                ) {
                    self.status = "延伸：仅支持直线、圆弧与开放多段线".to_string();
                    return;
                }
                let boundaries = self.boundaries_excluding(id);
                match extend_geometry(entity.geometry(), raw_world, &boundaries) {
                    Some(new_geometry) => {
                        match self.doc.transact(|tx| tx.update_geometry(id, new_geometry)) {
                            Ok(()) => {
                                self.status = "已延伸到最近边界".to_string();
                            }
                            Err(error) => self.status = format!("延伸失败: {error}"),
                        }
                    }
                    None => {
                        self.status = "延伸：该方向没有可延伸到的边界交点".to_string();
                    }
                }
            }
            Command::InsertBlock { block } => {
                let Some(block_uuid) = self
                    .doc
                    .block_by_name(&block)
                    .map(|definition| definition.persistent_id())
                else {
                    self.status = format!("插入块失败：未找到块「{block}」");
                    self.command = Command::None;
                    return;
                };
                let geometry = Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(world - pt(0.0, 0.0)),
                    attributes: Vec::new(),
                });
                let layer = self.current_layer;
                match self.doc.transact(|tx| tx.add_entity(geometry, layer)) {
                    Ok(id) => {
                        self.selection = vec![id];
                        self.status = format!("已插入块「{block}」");
                        self.insert_block = None;
                        self.command = Command::None;
                    }
                    Err(error) => {
                        self.status = format!("插入块失败: {error}");
                        self.command = Command::InsertBlock { block };
                    }
                }
            }
            Command::Break { target, first } => match (target, first) {
                (None, _) => {
                    let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                    else {
                        self.status = "打断：请点击要打断的实体".to_string();
                        self.command = Command::Break {
                            target: None,
                            first: None,
                        };
                        return;
                    };
                    let supported = self.doc.entity(id).is_some_and(|entity| {
                        matches!(
                            entity.geometry(),
                            Geometry::Line(_)
                                | Geometry::Arc(_)
                                | Geometry::Circle(_)
                                | Geometry::Polyline(_)
                        )
                    });
                    if !supported {
                        self.status = "打断：仅支持直线、圆、圆弧与多段线".to_string();
                        self.command = Command::Break {
                            target: None,
                            first: None,
                        };
                        return;
                    }
                    self.status = "打断：指定第一个断点（Enter 结束）".to_string();
                    self.command = Command::Break {
                        target: Some(id),
                        first: None,
                    };
                }
                (Some(id), None) => {
                    self.status = "打断：指定第二个断点（Enter / 右键仅单点打断）".to_string();
                    self.command = Command::Break {
                        target: Some(id),
                        first: Some(world),
                    };
                }
                (Some(id), Some(p1)) => {
                    self.commit_break(id, p1, Some(world));
                    self.command = Command::Break {
                        target: None,
                        first: None,
                    };
                }
            },
            Command::Stretch { start, end, base } => match (start, end, base) {
                (None, _, _) => {
                    self.status = "拉伸：指定交叉窗口第一个角点".to_string();
                    self.command = Command::Stretch {
                        start: Some(world),
                        end: None,
                        base: None,
                    };
                }
                (Some(a), None, _) => {
                    if distance(a, world) > 0.0 {
                        let count = Aabb::from_points([a, world]).map_or(0, |window| {
                            self.doc
                                .entities()
                                .filter(|(_, entity)| {
                                    let editable =
                                        self.doc.layer(entity.layer()).is_some_and(|layer| {
                                            layer.is_visible() && !layer.is_locked()
                                        });
                                    editable
                                        && self
                                            .doc
                                            .geometry_bounds(entity.geometry())
                                            .is_some_and(|bounds| bounds.intersects(&window))
                                })
                                .count()
                        });
                        self.status = format!("拉伸：窗口内有 {count} 个实体，指定拉伸基点");
                        self.command = Command::Stretch {
                            start: Some(a),
                            end: Some(world),
                            base: None,
                        };
                    }
                }
                (Some(a), Some(b), None) => {
                    self.status = "拉伸：指定目标点".to_string();
                    self.command = Command::Stretch {
                        start: Some(a),
                        end: Some(b),
                        base: Some(world),
                    };
                }
                (Some(a), Some(b), Some(base_point)) => {
                    let delta = world - base_point;
                    let mut candidates = Vec::new();
                    if let Some(window) = Aabb::from_points([a, b]) {
                        for (id, entity) in self.doc.entities() {
                            let editable = self
                                .doc
                                .layer(entity.layer())
                                .is_some_and(|layer| layer.is_visible() && !layer.is_locked());
                            if !editable {
                                continue;
                            }
                            if let Some(geometry) =
                                stretch_geometry(entity.geometry(), &window, delta)
                            {
                                candidates.push((id, geometry));
                            }
                        }
                    }
                    if candidates.is_empty() {
                        self.status = "拉伸：窗口内没有可移动的顶点".to_string();
                    } else {
                        let ids: Vec<EntityId> = candidates.iter().map(|(id, _)| *id).collect();
                        let result = self.doc.transact(|tx| {
                            for (id, geometry) in &candidates {
                                tx.update_geometry(*id, geometry.clone())?;
                            }
                            Ok(())
                        });
                        match result {
                            Ok(()) => {
                                self.selection = ids;
                                self.status = format!("已拉伸 {} 个实体", candidates.len());
                            }
                            Err(error) => self.status = format!("拉伸失败: {error}"),
                        }
                    }
                    self.command = Command::None;
                }
            },
            Command::RevisionCloud { mut points } => {
                if let Some(&first) = points.first() {
                    if points.len() >= 3 && distance(first, world) <= self.zoom_tol(PICK_PIXELS) {
                        self.finish_revision_cloud(points, true);
                        return;
                    }
                }
                let duplicate = points.last().is_some_and(|&last| {
                    distance(last, world) <= 1e-9 * (1.0 + world.x.abs().max(world.y.abs()))
                });
                if !duplicate {
                    points.push(world);
                }
                self.command = Command::RevisionCloud { points };
            }
            Command::Chamfer {
                d1,
                d2,
                trim,
                first,
            } => {
                let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                else {
                    self.status = "倒角：请点击直线".to_string();
                    self.command = Command::Chamfer {
                        d1,
                        d2,
                        trim,
                        first,
                    };
                    return;
                };
                let Some(entity) = self.doc.entity(id).cloned() else {
                    return;
                };
                let Geometry::Line(segment2) = entity.geometry() else {
                    self.status = "倒角：仅支持直线".to_string();
                    self.command = Command::Chamfer {
                        d1,
                        d2,
                        trim,
                        first,
                    };
                    return;
                };
                match first {
                    None => {
                        self.status = "倒角：选择第二条直线".to_string();
                        self.command = Command::Chamfer {
                            d1,
                            d2,
                            trim,
                            first: Some((id, raw_world)),
                        };
                    }
                    Some((id1, pick1)) => {
                        if id1 == id {
                            self.status = "倒角：请选择另一条直线".to_string();
                            self.command = Command::Chamfer {
                                d1,
                                d2,
                                trim,
                                first,
                            };
                            return;
                        }
                        let Some(entity1) = self.doc.entity(id1).cloned() else {
                            self.command = Command::Chamfer {
                                d1,
                                d2,
                                trim,
                                first: None,
                            };
                            return;
                        };
                        let Geometry::Line(segment1) = entity1.geometry() else {
                            self.command = Command::Chamfer {
                                d1,
                                d2,
                                trim,
                                first: None,
                            };
                            return;
                        };
                        match chamfer_lines(*segment1, pick1, *segment2, raw_world, d1, d2, trim) {
                            Some(result) => {
                                let layer = entity1.layer();
                                let style = entity1.style();
                                let outcome = self.doc.transact(|tx| {
                                    if trim {
                                        tx.update_geometry(id1, Geometry::Line(result.line1))?;
                                        tx.update_geometry(id, Geometry::Line(result.line2))?;
                                    }
                                    let chamfer_id =
                                        tx.add_entity(Geometry::Line(result.chamfer), layer)?;
                                    if style != EntityStyle::BY_LAYER {
                                        tx.set_entity_style(chamfer_id, style)?;
                                    }
                                    Ok(())
                                });
                                match outcome {
                                    Ok(()) => {
                                        let d1_txt = self.format_length(d1);
                                        let d2_txt = self.format_length(d2);
                                        self.status = format!("已倒角（{d1_txt} / {d2_txt}）");
                                        self.selection.clear();
                                    }
                                    Err(error) => self.status = format!("倒角失败: {error}"),
                                }
                            }
                            None => {
                                self.status = "倒角：两直线平行或倒角距离超出直线长度".to_string();
                            }
                        }
                        self.command = Command::Chamfer {
                            d1,
                            d2,
                            trim,
                            first: None,
                        };
                    }
                }
            }
            Command::Fillet {
                radius,
                trim,
                first,
            } => {
                let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                else {
                    self.status = "圆角：请点击直线".to_string();
                    self.command = Command::Fillet {
                        radius,
                        trim,
                        first,
                    };
                    return;
                };
                let Some(entity) = self.doc.entity(id).cloned() else {
                    return;
                };
                let Geometry::Line(segment2) = entity.geometry() else {
                    self.status = "圆角：仅支持直线".to_string();
                    self.command = Command::Fillet {
                        radius,
                        trim,
                        first,
                    };
                    return;
                };
                match first {
                    None => {
                        self.status = "圆角：选择第二条直线".to_string();
                        self.command = Command::Fillet {
                            radius,
                            trim,
                            first: Some((id, raw_world)),
                        };
                    }
                    Some((id1, pick1)) => {
                        if id1 == id {
                            self.status = "圆角：请选择另一条直线".to_string();
                            self.command = Command::Fillet {
                                radius,
                                trim,
                                first,
                            };
                            return;
                        }
                        let Some(entity1) = self.doc.entity(id1).cloned() else {
                            self.command = Command::Fillet {
                                radius,
                                trim,
                                first: None,
                            };
                            return;
                        };
                        let Geometry::Line(segment1) = entity1.geometry() else {
                            self.command = Command::Fillet {
                                radius,
                                trim,
                                first: None,
                            };
                            return;
                        };
                        match fillet_lines(*segment1, pick1, *segment2, raw_world, radius, trim) {
                            Some(result) => {
                                let layer = entity1.layer();
                                let style = entity1.style();
                                let outcome = self.doc.transact(|tx| {
                                    if trim {
                                        tx.update_geometry(id1, Geometry::Line(result.line1))?;
                                        tx.update_geometry(id, Geometry::Line(result.line2))?;
                                    }
                                    let arc_id = tx.add_entity(Geometry::Arc(result.arc), layer)?;
                                    if style != EntityStyle::BY_LAYER {
                                        tx.set_entity_style(arc_id, style)?;
                                    }
                                    Ok(())
                                });
                                match outcome {
                                    Ok(()) => {
                                        let radius_txt = self.format_length(radius);
                                        self.status = format!("已圆角（半径 {radius_txt}）");
                                        self.selection.clear();
                                    }
                                    Err(error) => self.status = format!("圆角失败: {error}"),
                                }
                            }
                            None => {
                                self.status = "圆角：两直线平行或半径超出直线长度".to_string();
                            }
                        }
                        self.command = Command::Fillet {
                            radius,
                            trim,
                            first: None,
                        };
                    }
                }
            }
            Command::TablePlace => {
                let style = self
                    .doc
                    .current_table_style()
                    .cloned()
                    .unwrap_or_else(cad_core::TableStyle::standard);
                let rows = 3usize;
                let cols = 3usize;
                self.table_dialog = Some(ui::TableDialogState {
                    edit_target: None,
                    origin: world,
                    rotation_deg: 0.0,
                    rows,
                    cols,
                    row_height: style.row_height,
                    col_width: style.col_width,
                    text_height: style.text_height,
                    cells: vec![String::new(); rows * cols],
                    error: None,
                });
                self.command = Command::TablePlace;
            }
            Command::Hatch => {
                let Some(id) = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                else {
                    self.status = "图案填充：请点击闭合多段线、圆或椭圆".to_string();
                    self.command = Command::Hatch;
                    return;
                };
                let Some(entity) = self.doc.entity(id).cloned() else {
                    return;
                };
                let boundary = closed_polygon_for_geometry(entity.geometry());
                match boundary {
                    Some(boundary) => {
                        // 收集其它可见闭合图元，检测完全位于边界内部的孤岛
                        let candidates: Vec<Vec<Point2>> = self
                            .doc
                            .entities()
                            .filter(|(other_id, _)| *other_id != id)
                            .filter_map(|(_, other)| {
                                let layer = self.doc.layer(other.layer())?;
                                if !layer.is_visible() {
                                    return None;
                                }
                                closed_polygon_for_geometry(other.geometry())
                            })
                            .collect();
                        let islands = cad_core::detect_hatch_islands(&boundary, &candidates);
                        let island_count = islands.len();
                        let hatch = Hatch {
                            boundary,
                            angle: 0.0,
                            spacing: self.zoom_tol(14.0).max(1e-6),
                            double: false,
                            pattern: "ANSI31".to_string(),
                            islands,
                            island_mode: cad_core::IslandMode::Normal,
                        };
                        let geometry = Geometry::Hatch(hatch);
                        match self
                            .doc
                            .transact(|tx| tx.add_entity(geometry, self.current_layer))
                        {
                            Ok(new_id) => {
                                self.selection = vec![new_id];
                                self.status = if island_count > 0 {
                                    format!(
                                        "已创建图案填充（检测到 {island_count} 个孤岛，可在特性面板修改图案/角度/间距/孤岛模式）"
                                    )
                                } else {
                                    "已创建图案填充（可在特性面板修改图案/角度/间距）".to_string()
                                };
                            }
                            Err(error) => {
                                self.status = format!("图案填充失败: {error}");
                            }
                        }
                    }
                    None => {
                        self.status =
                            "图案填充：仅支持闭合多段线、圆、椭圆或闭合样条作为边界".to_string();
                    }
                }
                self.command = Command::Hatch;
            }
            Command::Image {
                path,
                width,
                height,
                pdf_page,
            } => {
                let geometry = Geometry::Image(Image {
                    path: path.clone(),
                    insertion: world,
                    width,
                    height,
                    rotation: 0.0,
                    opacity: 1.0,
                    pdf_page,
                });
                match self
                    .doc
                    .transact(|tx| tx.add_entity(geometry, self.current_layer))
                {
                    Ok(new_id) => {
                        self.selection = vec![new_id];
                        self.status = if pdf_page.is_some() {
                            format!("已附着 PDF 底图：{path}")
                        } else {
                            format!("已附着图像：{path}")
                        };
                    }
                    Err(error) => self.status = format!("附着失败: {error}"),
                }
                self.command = Command::None;
            }
            Command::Move { base } => match base {
                None => self.command = Command::Move { base: Some(world) },
                Some(base_point) => {
                    let delta = world - base_point;
                    if !self.selection.is_empty() && (delta.x != 0.0 || delta.y != 0.0) {
                        let ids = self.selection.clone();
                        let result = self.doc.transact(|tx| {
                            for id in &ids {
                                tx.translate_entity(*id, delta)?;
                            }
                            Ok(ids.len())
                        });
                        match result {
                            Ok(count) => self.status = format!("已移动 {count} 个实体"),
                            Err(error) => self.status = format!("移动失败: {error}"),
                        }
                    }
                    // 完成后回到选择模式（选中集合保持不变）
                }
            },
            Command::Copy { base } => match base {
                None => self.command = Command::Copy { base: Some(world) },
                Some(base_point) => {
                    let delta = world - base_point;
                    let sources: Vec<(Geometry, LayerId)> = self
                        .selection
                        .iter()
                        .filter_map(|id| {
                            self.doc
                                .entity(*id)
                                .map(|entity| (entity.geometry().clone(), entity.layer()))
                        })
                        .collect();
                    if !sources.is_empty() && (delta.x != 0.0 || delta.y != 0.0) {
                        let transform = Transform2::translation(delta);
                        let result = self.doc.transact(|tx| {
                            let mut new_ids = Vec::with_capacity(sources.len());
                            for (geometry, layer) in &sources {
                                let translated = geometry
                                    .try_transformed(&transform)
                                    .ok_or(DocumentError::InvalidTransform)?;
                                new_ids.push(tx.add_entity(translated, *layer)?);
                            }
                            Ok(new_ids)
                        });
                        match result {
                            Ok(new_ids) => {
                                self.status = format!("已复制 {} 个实体", new_ids.len());
                                self.selection = new_ids;
                            }
                            Err(error) => self.status = format!("复制失败: {error}"),
                        }
                    }
                }
            },
            Command::Text => {
                let height = self.text_style_height();
                self.add_geometry(Geometry::Text(Text::new(world, height, "文字")));
                self.command = Command::Text;
            }
            Command::LinearDim { p1, p2 } => match (p1, p2) {
                (None, _) => {
                    self.command = Command::LinearDim {
                        p1: Some(world),
                        p2: None,
                    }
                }
                (Some(a), None) => {
                    if distance(a, world) > 0.0 {
                        self.command = Command::LinearDim {
                            p1: Some(a),
                            p2: Some(world),
                        };
                    } else {
                        self.command = Command::LinearDim {
                            p1: Some(a),
                            p2: None,
                        };
                    }
                }
                (Some(a), Some(b)) => {
                    let mid = pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                    let axis = if (world.y - mid.y).abs() >= (world.x - mid.x).abs() {
                        LinearAxis::Horizontal
                    } else {
                        LinearAxis::Vertical
                    };
                    if self.add_dimension(DimensionKind::Linear {
                        p1: a,
                        p2: b,
                        line_point: world,
                        axis,
                    }) {
                        self.last_linear_dim = Some(LinearDimAnchor {
                            last_point: b,
                            line_point: world,
                            axis,
                        });
                    }
                    self.command = Command::LinearDim { p1: None, p2: None };
                }
            },
            Command::AlignedDim { p1, p2 } => match (p1, p2) {
                (None, _) => {
                    self.command = Command::AlignedDim {
                        p1: Some(world),
                        p2: None,
                    }
                }
                (Some(a), None) => {
                    if distance(a, world) > 0.0 {
                        self.command = Command::AlignedDim {
                            p1: Some(a),
                            p2: Some(world),
                        };
                    } else {
                        self.command = Command::AlignedDim {
                            p1: Some(a),
                            p2: None,
                        };
                    }
                }
                (Some(a), Some(b)) => {
                    self.add_dimension(DimensionKind::Linear {
                        p1: a,
                        p2: b,
                        line_point: world,
                        axis: LinearAxis::Aligned,
                    });
                    self.command = Command::AlignedDim { p1: None, p2: None };
                }
            },
            Command::AngularDim { vertex, p1 } => match (vertex, p1) {
                (None, _) => {
                    self.command = Command::AngularDim {
                        vertex: Some(world),
                        p1: None,
                    }
                }
                (Some(v), None) => {
                    if distance(v, world) > 0.0 {
                        self.command = Command::AngularDim {
                            vertex: Some(v),
                            p1: Some(world),
                        };
                    }
                }
                (Some(v), Some(ray1)) => {
                    let radius = distance(v, world);
                    if radius > 0.0 {
                        self.add_dimension(DimensionKind::Angular {
                            vertex: v,
                            p1: ray1,
                            p2: world,
                            radius,
                        });
                    }
                    self.command = Command::AngularDim {
                        vertex: None,
                        p1: None,
                    };
                }
            },
            Command::RadiusDim { target } => match target {
                None => {
                    self.pending_dim_target_entity = None;
                    let picked = pick_topmost(&self.doc, raw_world, self.zoom_tol(PICK_PIXELS))
                        .and_then(|id| {
                            self.doc
                                .entity(id)
                                .map(|entity| (id, entity.geometry().clone()))
                        })
                        .and_then(|(id, geometry)| match geometry {
                            Geometry::Circle(circle) => {
                                Some((circle.center(), circle.radius(), id))
                            }
                            Geometry::Arc(arc) => Some((arc.center(), arc.radius(), id)),
                            _ => None,
                        });
                    match picked {
                        Some((center, radius, entity)) => {
                            self.pending_dim_target_entity = Some(entity);
                            self.status = "半径标注：点击放置引线方向".to_string();
                            self.command = Command::RadiusDim {
                                target: Some((center, radius)),
                            };
                        }
                        None => {
                            self.status = "半径标注：请点击圆或圆弧".to_string();
                            self.command = Command::RadiusDim { target: None };
                        }
                    }
                }
                Some((center, radius)) => {
                    if distance(center, world) > 0.0 {
                        let angle = (world.y - center.y).atan2(world.x - center.x);
                        self.add_dimension(DimensionKind::Radial {
                            center,
                            radius,
                            angle,
                        });
                    }
                    self.command = Command::RadiusDim { target: None };
                }
            },
        }
    }

    // ---------- 预览与提示 ----------

    fn preview_geometries(&self, cursor: Point2) -> Vec<Geometry> {
        match &self.command {
            Command::Line { start: Some(start) } => {
                vec![Geometry::Line(Segment::new(*start, cursor))]
            }
            Command::Circle {
                center: Some(center),
            } => {
                let radius = distance(*center, cursor);
                Circle::new(*center, radius)
                    .ok()
                    .map(Geometry::Circle)
                    .into_iter()
                    .collect()
            }
            Command::Arc {
                center: Some(center),
                start: Some(start),
            } => {
                let radius = distance(*center, *start);
                let start_angle = (start.y - center.y).atan2(start.x - center.x);
                let end_angle = (cursor.y - center.y).atan2(cursor.x - center.x);
                let sweep = (end_angle - start_angle).rem_euclid(TAU);
                let mut out = vec![Geometry::Line(Segment::new(*center, cursor))];
                if sweep > 1e-12 && sweep < TAU - 1e-12 {
                    if let Ok(arc) = Arc::new(*center, radius, start_angle, sweep) {
                        out.push(Geometry::Arc(arc));
                    }
                }
                out
            }
            Command::Arc {
                center: Some(center),
                start: None,
            } => vec![Geometry::Line(Segment::new(*center, cursor))],
            Command::Polyline { points } if !points.is_empty() => {
                let mut pts = points.clone();
                pts.push(cursor);
                vec![Geometry::Polyline(Polyline::new(pts, false))]
            }
            Command::RevisionCloud { points } if !points.is_empty() => {
                let mut pts = points.clone();
                pts.push(cursor);
                let radius = 14.0 / self.camera.zoom;
                revision_cloud(&pts, false, radius).into_iter().collect()
            }
            Command::Rect { first: Some(a) } => {
                if (cursor.x - a.x).abs() > 0.0 && (cursor.y - a.y).abs() > 0.0 {
                    vec![Geometry::Polyline(Polyline::new(
                        rectangle_points(*a, cursor),
                        true,
                    ))]
                } else {
                    Vec::new()
                }
            }
            Command::Measure { points, .. } if points.len() == 1 => {
                vec![Geometry::Line(Segment::new(points[0], cursor))]
            }
            Command::DiameterDim {
                target: Some((center, radius)),
            } => {
                if distance(*center, cursor) > 0.0 {
                    let angle = (cursor.y - center.y).atan2(cursor.x - center.x);
                    let dim = Dimension {
                        kind: DimensionKind::Diameter {
                            center: *center,
                            radius: *radius,
                            angle,
                        },
                        style: self.annotation_style(),
                        associations: Vec::new(),
                    };
                    vec![Geometry::Dimension(dim)]
                } else {
                    Vec::new()
                }
            }
            Command::Ellipse { points } if !points.is_empty() => {
                if points.len() == 1 {
                    vec![Geometry::Line(Segment::new(points[0], cursor))]
                } else {
                    let a = points[0];
                    let b = points[1];
                    let center = pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                    let v = b - a;
                    let len = v.norm();
                    if len > 0.0 {
                        let rx = len * 0.5;
                        let rotation = v.y.atan2(v.x);
                        let perp = ((cursor.x - center.x) * (-rotation.sin())
                            + (cursor.y - center.y) * rotation.cos())
                        .abs();
                        let ry = if perp > 1e-9 {
                            perp
                        } else {
                            distance(center, cursor)
                        };
                        if ry > 0.0 {
                            Ellipse::new(center, rx, ry, rotation)
                                .ok()
                                .map(Geometry::Ellipse)
                                .into_iter()
                                .collect()
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    }
                }
            }
            Command::ArcLengthDim {
                target: Some((center, radius, start, sweep)),
            } => {
                let dim_radius = distance(*center, cursor);
                if dim_radius > 0.0 {
                    let dim = Dimension {
                        kind: DimensionKind::ArcLength {
                            center: *center,
                            radius: *radius,
                            start_angle: *start,
                            sweep_angle: *sweep,
                            dim_radius,
                        },
                        style: self.annotation_style(),
                        associations: Vec::new(),
                    };
                    vec![Geometry::Dimension(dim)]
                } else {
                    Vec::new()
                }
            }
            Command::OrdinateDim { point: Some(p) } => {
                if distance(*p, cursor) > 0.0 {
                    let axis = if (cursor.x - p.x).abs() >= (cursor.y - p.y).abs() {
                        OrdinateAxis::X
                    } else {
                        OrdinateAxis::Y
                    };
                    let dim = Dimension {
                        kind: DimensionKind::Ordinate {
                            point: *p,
                            leader_point: cursor,
                            axis,
                        },
                        style: self.annotation_style(),
                        associations: Vec::new(),
                    };
                    vec![Geometry::Dimension(dim)]
                } else {
                    Vec::new()
                }
            }
            Command::DimContinue { last } => {
                if let Some(anchor) = self.last_linear_dim {
                    let p1 = last.unwrap_or(anchor.last_point);
                    if distance(p1, cursor) > 0.0 {
                        let dim = Dimension {
                            kind: DimensionKind::Linear {
                                p1,
                                p2: cursor,
                                line_point: anchor.line_point,
                                axis: anchor.axis,
                            },
                            style: self.annotation_style(),
                            associations: Vec::new(),
                        };
                        return vec![Geometry::Dimension(dim)];
                    }
                }
                Vec::new()
            }
            Command::Leader { points } if !points.is_empty() => {
                let mut pts = points.clone();
                pts.push(cursor);
                vec![Geometry::Leader(Leader {
                    points: pts,
                    text: "注释".to_string(),
                    text_height: self.leader_text_height(),
                    arrow_size: self.leader_arrow_size(),
                })]
            }
            Command::Spline { points } if !points.is_empty() => {
                let mut pts = points.clone();
                pts.push(cursor);
                vec![Geometry::Spline(Spline::new(pts, false))]
            }
            Command::Image {
                path,
                width,
                height,
                pdf_page,
            } => vec![Geometry::Image(Image {
                path: path.clone(),
                insertion: cursor,
                width: *width,
                height: *height,
                rotation: 0.0,
                opacity: 1.0,
                pdf_page: *pdf_page,
            })],
            Command::Rotate { base: Some(base) } => {
                if distance(*base, cursor) > 0.0 {
                    let angle = (cursor.y - base.y).atan2(cursor.x - base.x);
                    let transform = Transform2::rotation_about(*base, angle);
                    self.selection
                        .iter()
                        .filter_map(|id| {
                            self.doc.entity(*id)?.geometry().try_transformed(&transform)
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            Command::Scale { base: Some(base) } => {
                let reference = self.scale_reference(*base);
                let dist = distance(*base, cursor);
                if reference > 0.0 && dist > 0.0 {
                    let factor = dist / reference;
                    let transform = Transform2::scaling_about(*base, factor, factor);
                    self.selection
                        .iter()
                        .filter_map(|id| {
                            self.doc.entity(*id)?.geometry().try_transformed(&transform)
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            Command::Mirror { first: Some(first) } => {
                if distance(*first, cursor) > 0.0 {
                    let transform = reflection_transform(*first, cursor);
                    let mut out: Vec<Geometry> = self
                        .selection
                        .iter()
                        .filter_map(|id| {
                            self.doc.entity(*id)?.geometry().try_transformed(&transform)
                        })
                        .collect();
                    out.push(Geometry::Line(Segment::new(*first, cursor)));
                    out
                } else {
                    Vec::new()
                }
            }
            Command::Offset {
                source: Some((geometry, _, _)),
            } => {
                let dist = geometry.distance_to_point(cursor);
                offset_geometry(geometry, dist, cursor)
                    .into_iter()
                    .collect()
            }
            Command::InsertBlock { block } => self
                .doc
                .block_by_name(block)
                .map(|definition| {
                    vec![Geometry::Block(BlockRef {
                        block: definition.persistent_id(),
                        transform: Transform2::translation(cursor - pt(0.0, 0.0)),
                        attributes: Vec::new(),
                    })]
                })
                .unwrap_or_default(),
            Command::Move { base: Some(base) } | Command::Copy { base: Some(base) } => {
                let transform = Transform2::translation(cursor - base);
                self.selection
                    .iter()
                    .filter_map(|id| self.doc.entity(*id)?.geometry().try_transformed(&transform))
                    .collect()
            }
            Command::LinearDim {
                p1: Some(a),
                p2: None,
            } => vec![Geometry::Line(Segment::new(*a, cursor))],
            Command::LinearDim {
                p1: Some(a),
                p2: Some(b),
            } => {
                let mid = pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                let axis = if (cursor.y - mid.y).abs() >= (cursor.x - mid.x).abs() {
                    LinearAxis::Horizontal
                } else {
                    LinearAxis::Vertical
                };
                let dim = Dimension {
                    kind: DimensionKind::Linear {
                        p1: *a,
                        p2: *b,
                        line_point: cursor,
                        axis,
                    },
                    style: self.annotation_style(),
                    associations: Vec::new(),
                };
                dim.validate()
                    .ok()
                    .map(|()| vec![Geometry::Dimension(dim)])
                    .unwrap_or_default()
            }
            Command::AlignedDim {
                p1: Some(a),
                p2: None,
            } => vec![Geometry::Line(Segment::new(*a, cursor))],
            Command::AlignedDim {
                p1: Some(a),
                p2: Some(b),
            } => {
                let dim = Dimension {
                    kind: DimensionKind::Linear {
                        p1: *a,
                        p2: *b,
                        line_point: cursor,
                        axis: LinearAxis::Aligned,
                    },
                    style: self.annotation_style(),
                    associations: Vec::new(),
                };
                dim.validate()
                    .ok()
                    .map(|()| vec![Geometry::Dimension(dim)])
                    .unwrap_or_default()
            }
            Command::AngularDim {
                vertex: Some(v),
                p1: None,
            } => vec![Geometry::Line(Segment::new(*v, cursor))],
            Command::AngularDim {
                vertex: Some(v),
                p1: Some(ray1),
            } => {
                let radius = distance(*v, cursor);
                if radius > 0.0 {
                    let dim = Dimension {
                        kind: DimensionKind::Angular {
                            vertex: *v,
                            p1: *ray1,
                            p2: cursor,
                            radius,
                        },
                        style: self.annotation_style(),
                        associations: Vec::new(),
                    };
                    dim.validate()
                        .ok()
                        .map(|()| vec![Geometry::Dimension(dim)])
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            }
            Command::RadiusDim {
                target: Some((center, radius)),
            } => {
                if distance(*center, cursor) > 0.0 {
                    let angle = (cursor.y - center.y).atan2(cursor.x - center.x);
                    let dim = Dimension {
                        kind: DimensionKind::Radial {
                            center: *center,
                            radius: *radius,
                            angle,
                        },
                        style: self.annotation_style(),
                        associations: Vec::new(),
                    };
                    vec![Geometry::Dimension(dim)]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    // ---------- 图层与样式 ----------

    fn layer_transaction(
        &mut self,
        what: &str,
        operation: impl FnOnce(&mut cad_core::Transaction<'_>) -> Result<(), DocumentError>,
    ) -> bool {
        match self.doc.transact(operation) {
            Ok(()) => {
                self.ensure_current_layer();
                self.prune_selection();
                true
            }
            Err(error) => {
                self.status = format!("{what}失败: {error}");
                false
            }
        }
    }

    fn add_new_layer(&mut self) {
        let mut index = 1usize;
        let name = loop {
            let candidate = format!("图层 {index}");
            if self.doc.layer_by_name(&candidate).is_none() {
                break candidate;
            }
            index += 1;
        };
        const PALETTE: [Color; 8] = [
            Color::rgb(130, 178, 255),
            Color::rgb(240, 180, 80),
            Color::rgb(110, 220, 150),
            Color::rgb(235, 120, 150),
            Color::rgb(180, 150, 255),
            Color::rgb(90, 210, 220),
            Color::rgb(250, 220, 110),
            Color::rgb(210, 210, 220),
        ];
        let color = PALETTE[index.saturating_sub(1) % PALETTE.len()];
        match self.doc.transact(|tx| tx.add_layer(name, color)) {
            Ok(layer) => {
                self.current_layer = layer;
                self.status = "已新建图层".to_string();
            }
            Err(error) => self.status = format!("新建图层失败: {error}"),
        }
    }

    fn update_selected_style(&mut self, update: impl Fn(EntityStyle) -> EntityStyle) {
        let updates: Vec<(EntityId, EntityStyle)> = self
            .selection
            .iter()
            .filter_map(|id| {
                self.doc
                    .entity(*id)
                    .map(|entity| (*id, update(entity.style())))
            })
            .collect();
        if updates.is_empty() {
            return;
        }
        let result = self.doc.transact(|tx| {
            for (id, style) in &updates {
                tx.set_entity_style(*id, *style)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            self.status = format!("修改样式失败: {error}");
        }
    }

    fn move_selected_to_layer(&mut self, layer: LayerId) {
        let ids = self.selection.clone();
        let result = self.doc.transact(|tx| {
            for id in &ids {
                tx.set_entity_layer(*id, layer)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => self.status = format!("已移动 {} 个实体到图层", ids.len()),
            Err(error) => self.status = format!("移动图层失败: {error}"),
        }
    }

    fn new_document(&mut self) {
        self.doc = Document::new();
        self.current_path = None;
        self.doc_generation = self.doc_generation.wrapping_add(1);
        self.saved_revision = self.doc.revision();
        self.force_unsaved = false;
        self.remove_current_autosave();
        self.last_autosave_revision = None;
        self.last_autosave_time = 0.0;
        self.selection.clear();
        self.reset_interaction();
        self.current_layer = self.doc.default_layer();
        self.layer_rename = None;
        self.text_edit = None;
        self.camera = Camera2d::default();
        self.pending_fit = false;
        self.cmd_input.clear();
        self.color_picker = None;
        self.insert_block = None;
        self.block_insert_dialog = false;
        self.block_create = None;
        self.print_preview = false;
        self.options_dialog = false;
        self.units_dialog = false;
        self.page_setup_dialog = false;
        self.named_views_dialog = false;
        self.layer_states_dialog = false;
        self.audit_report = None;
        self.array_dialog = None;
        self.chamfer_dialog = None;
        self.pending_image_export = None;
        self.last_linear_dim = None;
        self.markup_manager = false;
        self.markup_input = None;
        self.field_dialog = false;
        self.style_manager = None;
        self.fillet_dialog = None;
        self.table_dialog = None;
        self.layout_dialog = None;
        self.sheets_dialog = false;
        self.sheet_title_draft.clear();
        self.compare_report = None;
        self.xref_dialog = false;
        self.geo_constraint_dialog = false;
        self.dim_constraint_dialog = None;
        self.constraint_delete_dialog = false;
        self.parameter_dialog = false;
        self.param_error = None;
        self.status = "已新建图纸".to_string();
    }

    fn toast_message(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        if !settings::show_toast() {
            return;
        }
        let text = msg.into();
        let now = ctx.input(|i| i.time);
        let duration = settings::toast_duration();
        self.toast = Some((text, now + duration));
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }

    fn execute_command(&mut self, ctx: &egui::Context, raw: &str) {
        let cmd = raw.trim().to_ascii_uppercase();
        let previous_command = self.last_command.clone();
        self.last_command = Some(raw.trim().to_string());
        match cmd.as_str() {
            "L" | "LINE" => self.set_tool(ToolKind::Line),
            "PL" | "PLINE" | "POLYLINE" => self.set_tool(ToolKind::Polyline),
            "REC" | "RECT" | "RECTANG" | "RECTANGLE" => self.set_tool(ToolKind::Rect),
            "MEASURE" | "MEA" | "ME" | "DIST" | "DI" | "MEASUREGEOM" => {
                self.set_tool(ToolKind::Measure)
            }
            "C" | "CIRCLE" => self.set_tool(ToolKind::Circle),
            "PO" | "POINT" => self.set_tool(ToolKind::Point),
            "A" | "ARC" => self.set_tool(ToolKind::Arc),
            "T" | "TEXT" | "MTEXT" | "DTEXT" => self.set_tool(ToolKind::Text),
            "DIM" | "DIMLINEAR" | "DLI" => self.set_tool(ToolKind::LinearDim),
            "DIMALIGNED" | "DAL" => self.set_tool(ToolKind::AlignedDim),
            "DIMANGULAR" | "DAN" => self.set_tool(ToolKind::AngularDim),
            "DIMRADIUS" | "DRA" => self.set_tool(ToolKind::RadiusDim),
            "DIMDIAMETER" | "DDI" => self.set_tool(ToolKind::DiameterDim),
            "REGEN" | "RE" => self.regenerate(),
            "PURGE" => self.purge_document(),
            "AUDIT" => self.audit_document(),
            "UNITS" | "UN" => self.units_dialog = true,
            "OPTIONS" | "OP" => self.options_dialog = true,
            "PAGESETUP" => self.page_setup_dialog = true,
            "VIEW" => self.named_views_dialog = true,
            "LAYERSTATE" => self.layer_states_dialog = true,
            "M" | "MOVE" => self.set_tool(ToolKind::Move),
            "CO" | "CP" | "COPY" => self.set_tool(ToolKind::Copy),
            "RO" | "ROTATE" => self.set_tool(ToolKind::Rotate),
            "SC" | "SCALE" => self.set_tool(ToolKind::Scale),
            "MI" | "MIRROR" => self.set_tool(ToolKind::Mirror),
            "MA" | "MATCH" | "MATCHPROP" => self.set_tool(ToolKind::MatchProps),
            "O" | "OFFSET" => self.set_tool(ToolKind::Offset),
            "TR" | "TRIM" => self.set_tool(ToolKind::Trim),
            "EX" | "EXTEND" => self.set_tool(ToolKind::Extend),
            "BR" | "BREAK" => self.set_tool(ToolKind::Break),
            "S" | "STRETCH" => self.set_tool(ToolKind::Stretch),
            "REVCLOUD" | "REVC" => self.set_tool(ToolKind::RevisionCloud),
            "CHA" | "CHAMFER" => self.open_chamfer_dialog(ctx),
            "AR" | "ARRAY" | "ARRAYRECT" | "ARRAYPOLAR" => self.open_array_dialog(ctx),
            "J" | "JOIN" => self.join_selection(ctx),
            "PNGOUT" | "JPGOUT" | "EXPORTIMAGE" => self.start_export_image(ctx),
            "EL" | "ELLIPSE" => self.set_tool(ToolKind::Ellipse),
            "TABLE" | "TB" => self.set_tool(ToolKind::Table),
            "H" | "HATCH" => self.set_tool(ToolKind::Hatch),
            "IMAGEATTACH" | "IAT" | "IMAGE" => self.attach_image_dialog(ctx),
            "PDFATTACH" | "PDF" => self.attach_pdf_underlay_dialog(ctx),
            "XREF" | "XR" => self.xref_dialog = true,
            "VPORTS" | "LAYOUT" => self.open_layout_dialog(),
            "SHEETSET" => self.open_sheets_dialog(),
            "PUBLISH" => self.batch_publish_files(ctx),
            "COMPARE" => self.compare_dialog(ctx),
            "SOLVE" | "CONSTRAINTSOLVE" => {
                if self.doc.constraints().is_empty() {
                    self.status = "当前文档没有约束".to_string();
                } else {
                    let report = self.solve_constraints_now();
                    self.toast_message(
                        ctx,
                        if report.converged {
                            "约束求解完成".to_string()
                        } else {
                            format!("约束未完全收敛（残差 {:.4}）", report.max_residual)
                        },
                    );
                }
            }
            "F" | "FILLET" => self.open_fillet_dialog(ctx),
            "DIMARC" | "DAR" => self.set_tool(ToolKind::ArcLengthDim),
            "DIMORDINATE" | "DOR" => self.set_tool(ToolKind::OrdinateDim),
            "DIMCONTINUE" | "DCO" => self.set_tool(ToolKind::DimContinue),
            "MLEADER" | "MLD" | "LEAD" => self.set_tool(ToolKind::Leader),
            "SPL" | "SPLINE" => self.set_tool(ToolKind::Spline),
            "MARKUP" => self.markup_manager = true,
            "FIELD" => self.field_dialog = true,
            "STYLE" | "TEXTSTYLE" => self.open_style_manager(ui::StyleKind::Text),
            "DIMSTYLE" | "DSTYLE" => self.open_style_manager(ui::StyleKind::Dimension),
            "MLEADERSTYLE" => self.open_style_manager(ui::StyleKind::Leader),
            "TABLESTYLE" => self.open_style_manager(ui::StyleKind::Table),
            "X" | "EXPLODE" => self.explode_selection(),
            "I" | "INSERT" => self.open_block_insert_dialog(ctx),
            "B" | "BLOCK" | "BMAKE" => self.open_block_create_dialog(ctx),
            "PRINT" | "PLOT" | "PREVIEW" => self.print_preview = true,
            "CUTCLIP" => self.copy_clipboard(true),
            "COPYCLIP" => self.copy_clipboard(false),
            "PASTECLIP" => self.paste_clipboard(),
            "E" | "ERASE" | "DELETE" | "DEL" => self.delete_selected(),
            "U" | "UNDO" => self.undo(),
            "REDO" => self.redo(),
            "Z" | "ZOOM" | "ZE" | "ZOOMFIT" | "FIT" => self.pending_fit = true,
            "SELECT" | "SEL" => self.set_tool(ToolKind::Select),
            "SAVE" | "QSAVE" => {
                self.save_current();
            }
            "OPEN" => self.open_dialog(ctx),
            "DXFOUT" | "EXPORT" => self.export_dxf_dialog(),
            "DXFIN" | "IMPORT" => self.import_dxf_dialog(ctx),
            "OSNAP" | "OS" => self.snap_enabled = !self.snap_enabled,
            "GRID" => self.grid_on = !self.grid_on,
            "ORTHO" => self.ortho_on = !self.ortho_on,
            "SNAP" => self.grid_snap_on = !self.grid_snap_on,
            "POLAR" => self.polar_on = !self.polar_on,
            "DYN" | "DYNMODE" => self.dyn_input_on = !self.dyn_input_on,
            "ESC" | "CANCEL" => self.handle_escape(),
            _ => {
                self.last_command = previous_command;
                self.status = format!("未知命令：{raw}");
                self.toast_message(ctx, format!("未知命令：{cmd}"));
                return;
            }
        }
        self.toast_message(ctx, format!("执行命令：{cmd}"));
    }

    /// 解析命令行中输入的点坐标：`x,y`（绝对）、`@dx,dy`（相对基点）、
    /// `距离<角度`（极坐标）以及带基点时的单个数值（长度 / 半径 / 角度 / 比例）。
    fn parse_command_coord(&self, raw: &str) -> Option<Point2> {
        // 中文输入法下容易输入全角标点，先统一转换为半角
        let normalized: String = raw
            .trim()
            .chars()
            .map(|c| match c {
                '，' | '、' => ',',
                '＠' => '@',
                '．' => '.',
                '－' => '-',
                '＋' => '+',
                '＜' => '<',
                '　' => ' ',
                '°' => '°',
                other => other,
            })
            .collect();
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return None;
        }
        let relative = trimmed.starts_with('@');
        let body = trimmed.trim_start_matches('@');
        if let Some((len_text, angle_text)) = body.split_once('<') {
            let len: f64 = len_text.trim().parse().ok()?;
            let angle: f64 = angle_text
                .trim()
                .trim_end_matches('°')
                .trim()
                .parse()
                .ok()?;
            if !len.is_finite() || !angle.is_finite() {
                return None;
            }
            let base = if relative {
                self.active_base_point()?
            } else {
                self.active_base_point().unwrap_or_else(|| pt(0.0, 0.0))
            };
            let rad = angle.to_radians();
            return Some(pt(base.x + len * rad.cos(), base.y + len * rad.sin()));
        }
        let parts: Vec<&str> = body
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .collect();
        match parts.as_slice() {
            [x, y] => {
                let xv: f64 = x.parse().ok()?;
                let yv: f64 = y.parse().ok()?;
                if !xv.is_finite() || !yv.is_finite() {
                    return None;
                }
                let base = if relative {
                    self.active_base_point()?
                } else {
                    pt(0.0, 0.0)
                };
                self.parse_dyn_input(trimmed, base)
            }
            [one] => {
                let value: f64 = one.parse().ok()?;
                if !value.is_finite() {
                    return None;
                }
                let base = self.active_base_point()?;
                self.parse_dyn_input(trimmed, base)
            }
            _ => None,
        }
    }

    /// 提交命令行输入：空闲时作为命令执行；处于绘图/编辑命令中时优先作为坐标、
    /// 长度、角度或比例输入交给当前命令。
    fn submit_command_input(&mut self, ctx: &egui::Context, raw: &str) {
        let trimmed = raw.trim();
        let command_active = !matches!(self.command, Command::None);
        if trimmed.is_empty() {
            if command_active {
                self.handle_enter();
            }
            return;
        }
        self.cmd_history.insert(0, trimmed.to_string());
        self.cmd_history.truncate(settings::cmd_history_limit());
        self.cmd_history_index = None;
        if command_active {
            if let Some(point) = self.parse_command_coord(trimmed) {
                self.dyn_input_editing = false;
                self.dyn_input_buf.clear();
                self.dyn_input_anchor = None;
                self.handle_click(point, point);
                return;
            }
            // 字母开头的输入允许直接切换/执行其他命令
            if trimmed
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                self.execute_command(ctx, trimmed);
            } else {
                self.status =
                    format!("输入无效：{trimmed}（坐标格式：x,y、@dx,dy、距离<角度 或单个数值）");
            }
            return;
        }
        self.execute_command(ctx, trimmed);
    }

    /// 解析动态输入：`x,y`（绝对坐标）、`@dx,dy`（相对基点）、单个数值
    /// （旋转为角度、缩放为比例，其余为沿当前光标方向的距离）。
    fn parse_dyn_input(&self, raw: &str, base: Point2) -> Option<Point2> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let relative = trimmed.starts_with('@');
        let body = trimmed.trim_start_matches('@');
        let parts: Vec<&str> = body
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .collect();
        match parts.as_slice() {
            [one] => {
                let value: f64 = one.parse().ok()?;
                if !value.is_finite() {
                    return None;
                }
                match self.command {
                    Command::Rotate { base: Some(_) } if !relative => {
                        let rad = value.to_radians();
                        Some(pt(base.x + rad.cos(), base.y + rad.sin()))
                    }
                    Command::Scale { base: Some(_) } if !relative => {
                        if value <= 0.0 {
                            return None;
                        }
                        let reference = self.scale_reference(base);
                        Some(pt(base.x + value * reference, base.y))
                    }
                    _ => {
                        let direction = self
                            .cursor_world
                            .filter(|w| distance(*w, base) > 1e-12)
                            .map(|w| {
                                let d = distance(base, w);
                                ((w.x - base.x) / d, (w.y - base.y) / d)
                            })
                            .unwrap_or((1.0, 0.0));
                        Some(pt(
                            base.x + direction.0 * value,
                            base.y + direction.1 * value,
                        ))
                    }
                }
            }
            [x, y] => {
                let xv: f64 = x.parse().ok()?;
                let yv: f64 = y.parse().ok()?;
                if !xv.is_finite() || !yv.is_finite() {
                    return None;
                }
                if relative {
                    Some(pt(base.x + xv, base.y + yv))
                } else {
                    Some(pt(xv, yv))
                }
            }
            _ => None,
        }
    }

    fn submit_dyn_input(&mut self, raw: &str, base: Point2) -> bool {
        if let Some(point) = self.parse_dyn_input(raw, base) {
            self.dyn_input_editing = false;
            self.dyn_input_buf.clear();
            self.dyn_input_anchor = None;
            self.handle_click(point, point);
            true
        } else {
            self.status = "动态输入：格式应为 x,y、@dx,dy 或单个数值".to_string();
            false
        }
    }

    fn prompt_text(&self) -> String {
        match &self.command {
            Command::None => {
                if self.selection.is_empty() {
                    "左键选择对象 / 拖拽框选；中键或空格+左键平移，滚轮缩放".to_string()
                } else {
                    format!(
                        "已选择 {} 个对象 — Del 删除 / 拖动夹点编辑 / 或选择移动·复制",
                        self.selection.len()
                    )
                }
            }
            Command::Line { start: None } => "直线  指定起点".to_string(),
            Command::Line { start: Some(_) } => "直线  指定下一点".to_string(),
            Command::Circle { center: None } => "圆  指定圆心".to_string(),
            Command::Circle { center: Some(_) } => "圆  指定半径".to_string(),
            Command::Arc { center: None, .. } => "圆弧  指定圆心".to_string(),
            Command::Arc {
                center: Some(_),
                start: None,
            } => "圆弧  指定起点".to_string(),
            Command::Arc {
                center: Some(_),
                start: Some(_),
            } => "圆弧  指定端点（逆时针）".to_string(),
            Command::Polyline { points } => {
                if points.is_empty() {
                    "多段线  指定起点".to_string()
                } else {
                    "多段线  指定下一点 [点回起点=闭合 / Enter·右键=完成]".to_string()
                }
            }
            Command::Rect { first: None } => "矩形  指定第一个角点".to_string(),
            Command::Rect { first: Some(_) } => "矩形  指定对角点".to_string(),
            Command::Point => "点  指定位置（可连续点击，Esc 结束）".to_string(),
            Command::DiameterDim { target: None } => "直径标注  选择圆或圆弧".to_string(),
            Command::DiameterDim { .. } => "直径标注  指定尺寸线方向".to_string(),
            Command::Measure { points, line } => {
                if !points.is_empty() {
                    "测量  指定第二点（距离 / ΔX / ΔY / 倾角）".to_string()
                } else if line.is_some() {
                    "测量  点击另一条直线测夹角，或点击空白处开始测距离".to_string()
                } else {
                    "测量  点击圆 / 圆弧测半径，点击直线测长度，或指定两点测距离".to_string()
                }
            }
            Command::Break { target: None, .. } => "打断  选择要打断的实体".to_string(),
            Command::Break {
                target: Some(_),
                first: None,
            } => "打断  指定第一个断点".to_string(),
            Command::Break { .. } => "打断  指定第二个断点（Enter / 右键 = 单点打断）".to_string(),
            Command::Stretch { start: None, .. } => "拉伸  指定交叉窗口第一个角点".to_string(),
            Command::Stretch { end: None, .. } => "拉伸  指定交叉窗口对角点".to_string(),
            Command::Stretch { base: None, .. } => "拉伸  指定基点".to_string(),
            Command::Stretch { .. } => "拉伸  指定目标点".to_string(),
            Command::RevisionCloud { points } => {
                if points.is_empty() {
                    "修订云线  指定起点".to_string()
                } else {
                    "修订云线  指定下一点 [点回起点=闭合 / Enter·右键=完成]".to_string()
                }
            }
            Command::Chamfer { first: None, .. } => "倒角  选择第一条直线".to_string(),
            Command::Chamfer { d1, d2, .. } => {
                format!("倒角  选择第二条直线（距离 {} / {}）", d1, d2)
            }
            Command::TablePlace => "表格  指定表格左下角插入点".to_string(),
            Command::Hatch => {
                "图案填充  点击闭合多段线 / 圆 / 椭圆作为边界（Esc 结束）".to_string()
            }
            Command::Image { pdf_page, .. } => {
                if pdf_page.is_some() {
                    "附着 PDF 底图  指定左下角插入点（Esc 取消）".to_string()
                } else {
                    "附着图像  指定图像左下角插入点（Esc 取消）".to_string()
                }
            }
            Command::Fillet { first: None, .. } => "圆角  选择第一条直线".to_string(),
            Command::Fillet { radius, .. } => {
                format!("圆角  选择第二条直线（半径 {radius}）")
            }
            Command::Ellipse { points } => match points.len() {
                0 => "椭圆  指定轴第一个端点".to_string(),
                1 => "椭圆  指定轴第二个端点".to_string(),
                _ => "椭圆  指定另一轴的距离".to_string(),
            },
            Command::ArcLengthDim { target: None } => "弧长标注  选择圆弧".to_string(),
            Command::ArcLengthDim { .. } => "弧长标注  指定尺寸弧位置".to_string(),
            Command::OrdinateDim { point: None } => "坐标标注  指定引线终点".to_string(),
            Command::OrdinateDim { .. } => "坐标标注  指定引线终点".to_string(),
            Command::DimContinue { .. } => {
                if self.last_linear_dim.is_some() {
                    "连续标注  指定下一点（Esc / 右键结束）".to_string()
                } else {
                    "连续标注  请先创建一个线性标注".to_string()
                }
            }
            Command::Leader { points } => {
                if points.is_empty() {
                    "多重引线  指定箭头位置".to_string()
                } else {
                    "多重引线  指定下一点 [Enter·右键·双击=完成]".to_string()
                }
            }
            Command::Spline { points } => {
                if points.is_empty() {
                    "样条曲线  指定第一个拟合点".to_string()
                } else {
                    "样条曲线  指定下一点 [点回起点=闭合 / Enter·右键=完成]".to_string()
                }
            }
            Command::AddMarkup => "批注  点击要放置批注的位置（Esc 结束）".to_string(),
            Command::Rotate { base: None } => "旋转  指定基点".to_string(),
            Command::Rotate { base: Some(_) } => "旋转  指定旋转角度（光标方向）".to_string(),
            Command::Scale { base: None } => "缩放  指定基点".to_string(),
            Command::Scale { base: Some(_) } => {
                "缩放  指定缩放比例（光标距基点 / 初始参考距离）".to_string()
            }
            Command::Mirror { first: None } => "镜像  指定镜像轴第一点".to_string(),
            Command::Mirror { first: Some(_) } => {
                "镜像  指定镜像轴第二点（保留原对象）".to_string()
            }
            Command::Match { source: None } => "特性匹配  选择源对象".to_string(),
            Command::Match { source: Some(_) } => {
                "特性匹配  点击目标对象应用特性（Esc / 右键结束）".to_string()
            }
            Command::Offset { source: None } => "偏移  选择要偏移的对象".to_string(),
            Command::Offset { source: Some(_) } => {
                "偏移  在目标侧点击确定偏移距离与方向（Esc 取消）".to_string()
            }
            Command::Trim => {
                "修剪  点击要剪掉的线段部分（以其他可见实体为边界，Esc / 右键结束）".to_string()
            }
            Command::Extend => {
                "延伸  点击实体靠近要延伸的端点（延伸至最近边界，Esc / 右键结束）".to_string()
            }
            Command::InsertBlock { block } => {
                format!("插入块「{block}」  指定插入点（Esc / 右键取消）")
            }
            Command::Move { base: None } => "移动  指定基点".to_string(),
            Command::Move { base: Some(_) } => "移动  指定目标点".to_string(),
            Command::Copy { base: None } => "复制  指定基点".to_string(),
            Command::Copy { base: Some(_) } => "复制  指定目标点".to_string(),
            Command::Text => "文字  指定插入点".to_string(),
            Command::LinearDim { p1: None, .. } => "线性标注  指定第一条尺寸界线原点".to_string(),
            Command::LinearDim { p2: None, .. } => "线性标注  指定第二条尺寸界线原点".to_string(),
            Command::LinearDim { .. } => {
                "线性标注  指定尺寸线位置（上下为水平 / 左右为垂直）".to_string()
            }
            Command::AlignedDim { p1: None, .. } => "对齐标注  指定第一条尺寸界线原点".to_string(),
            Command::AlignedDim { p2: None, .. } => "对齐标注  指定第二条尺寸界线原点".to_string(),
            Command::AlignedDim { .. } => "对齐标注  指定尺寸线位置".to_string(),
            Command::AngularDim { vertex: None, .. } => "角度标注  指定角的顶点".to_string(),
            Command::AngularDim { p1: None, .. } => "角度标注  指定第一条边上的点".to_string(),
            Command::AngularDim { .. } => {
                "角度标注  指定第二条边上的点（同时确定圆弧半径）".to_string()
            }
            Command::RadiusDim { target: None } => "半径标注  选择圆或圆弧".to_string(),
            Command::RadiusDim { .. } => "半径标注  指定引线位置".to_string(),
        }
    }
}

// ---------- 叠加层绘制辅助 ----------

fn draw_geometry_overlay(
    painter: &egui::Painter,
    doc: &Document,
    camera: &Camera2d,
    canvas_rect: Rect,
    pixels_per_point: f32,
    geometry: &Geometry,
    stroke: Stroke,
) {
    let mut segments: Vec<Segment> = Vec::new();
    for part in doc.flatten_geometry(geometry) {
        tessellate_geometry(&part, camera.zoom * pixels_per_point as f64, &mut segments);
    }
    let canvas = [canvas_rect.width() as f64, canvas_rect.height() as f64];
    for segment in segments {
        let a = camera.world_to_screen(segment.start, canvas);
        let b = camera.world_to_screen(segment.end, canvas);
        let pa = Pos2::new(
            canvas_rect.left() + a[0] as f32,
            canvas_rect.top() + a[1] as f32,
        );
        let pb = Pos2::new(
            canvas_rect.left() + b[0] as f32,
            canvas_rect.top() + b[1] as f32,
        );
        painter.line_segment([pa, pb], stroke);
    }
}

fn snap_label(kind: SnapType) -> &'static str {
    match kind {
        SnapType::Endpoint => "端点",
        SnapType::Midpoint => "中点",
        SnapType::Center => "圆心",
        SnapType::Intersection => "交点",
        SnapType::Quadrant => "象限",
    }
}

/// 在画布上绘制圆角胶囊文字（可带图标），返回胶囊矩形。
fn paint_pill(
    painter: &egui::Painter,
    top_left: Pos2,
    galley: std::sync::Arc<egui::Galley>,
    color: Color32,
) -> Rect {
    let margin = vec2(7.0, 3.0);
    let rect = Rect::from_min_size(top_left, galley.size() + margin * 2.0);
    painter.rect_filled(rect, egui::CornerRadius::same(2), settings::pill_bg());
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(2),
        Stroke::new(1.0_f32, settings::pill_border()),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + margin, galley, color);
    rect
}

fn draw_snap_marker(painter: &egui::Painter, pos: Pos2, kind: SnapType) {
    let stroke = Stroke::new(1.6_f32, SNAP_COLOR);
    let size = 5.0_f32;
    match kind {
        SnapType::Endpoint => {
            painter.rect_stroke(
                Rect::from_center_size(pos, Vec2::splat(size * 2.0)),
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        SnapType::Midpoint => {
            let pts = vec![
                pos + vec2(0.0, -size - 1.0),
                pos + vec2(size + 1.0, size),
                pos + vec2(-size - 1.0, size),
            ];
            painter.add(egui::Shape::convex_polygon(
                pts,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
        SnapType::Center => {
            painter.circle_stroke(pos, size, stroke);
        }
        SnapType::Intersection => {
            painter.line_segment([pos + vec2(-size, -size), pos + vec2(size, size)], stroke);
            painter.line_segment([pos + vec2(-size, size), pos + vec2(size, -size)], stroke);
        }
        SnapType::Quadrant => {
            let points = vec![
                pos + vec2(0.0, -size - 1.0),
                pos + vec2(size + 1.0, 0.0),
                pos + vec2(0.0, size + 1.0),
                pos + vec2(-size - 1.0, 0.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                points,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
    }
    let label = snap_label(kind).to_string();
    let galley = painter.layout_no_wrap(label, FontId::proportional(11.5), SNAP_COLOR);
    let width = galley.size().x + 14.0;
    paint_pill(
        painter,
        Pos2::new(pos.x - width * 0.5, pos.y - 30.0),
        galley,
        SNAP_COLOR,
    );
}

fn fnv1a_hash(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

impl Drop for CadApp {
    fn drop(&mut self) {
        if let Some(mut managed) = self.mcp_child.take() {
            managed.stop();
        }
    }
}

impl CadApp {
    // ---------- MCP 服务子进程 ----------

    /// 子进程意外退出时记录错误并提示（每帧轮询，开销极小）。
    fn poll_mcp_service(&mut self, ctx: &egui::Context) {
        let Some(managed) = self.mcp_child.as_mut() else {
            return;
        };
        let Some(status) = managed.exited() else {
            return;
        };
        let log_path = managed.log_path.clone();
        let port = managed.port;
        self.mcp_child = None;
        let tail = mcp::service::read_log_tail(&log_path, 2048);
        let message = if tail.is_empty() {
            format!("MCP 服务（端口 {port}）已退出：{status}")
        } else {
            format!("MCP 服务（端口 {port}）异常退出（{status}）：{tail}")
        };
        tracing::warn!("{message}");
        let enabled = settings::get().mcp_enabled;
        self.mcp_error = Some(message);
        if enabled {
            self.mcp_error_dialog = true;
            self.toast_message(ctx, "MCP 服务启动失败，请在 设置 → MCP 服务 查看详情");
        }
    }

    /// 根据当前设置同步 MCP 子进程状态：关闭时停止；开启且配置变化时重启。
    pub(crate) fn sync_mcp_service(&mut self, ctx: &egui::Context, announce: bool) {
        let st = settings::get();
        if !st.mcp_enabled {
            let had_child = if let Some(mut managed) = self.mcp_child.take() {
                managed.stop();
                true
            } else {
                false
            };
            self.mcp_error = None;
            if announce && had_child {
                self.toast_message(ctx, "MCP 服务已关闭");
            }
            return;
        }
        let token: String = st
            .mcp_token
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if let Some(managed) = self.mcp_child.as_ref() {
            if managed.port == st.mcp_port && managed.token == token {
                return;
            }
        }
        let was_running = self.mcp_child.is_some();
        if let Some(mut managed) = self.mcp_child.take() {
            managed.stop();
        }
        self.mcp_error = None;
        let bridge = self
            .mcp_bridge
            .as_ref()
            .map(|server| (server.port, server.token.clone()));
        match mcp::service::start(
            st.mcp_port,
            &token,
            bridge.as_ref().map(|(port, token)| (*port, token.as_str())),
        ) {
            Ok(managed) => {
                self.mcp_child = Some(managed);
                self.mcp_error = None;
                self.mcp_error_dialog = false;
                if announce {
                    let msg = if was_running {
                        format!(
                            "MCP 服务已按新配置重启：http://127.0.0.1:{}/mcp",
                            st.mcp_port
                        )
                    } else {
                        format!("MCP 服务已启动：http://127.0.0.1:{}/mcp", st.mcp_port)
                    };
                    self.toast_message(ctx, msg);
                }
            }
            Err(error) => {
                tracing::warn!("MCP 服务启动失败：{error}");
                self.mcp_error = Some(error.clone());
                self.mcp_error_dialog = true;
                if announce {
                    self.toast_message(ctx, format!("MCP 服务启动失败：{error}"));
                }
            }
        }
    }

    /// 强制重启 MCP 服务（设置页「重启服务」按钮）。
    pub(crate) fn restart_mcp_service(&mut self, ctx: &egui::Context) {
        if let Some(mut managed) = self.mcp_child.take() {
            managed.stop();
        }
        self.mcp_error = None;
        self.sync_mcp_service(ctx, true);
    }
}

fn bridge_resolve_path(args: &Value) -> Result<PathBuf, String> {
    let text = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| "缺少路径参数：path".to_string())?;
    let path = Path::new(text);
    Ok(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

impl CadApp {
    // ---------- MCP 本地桥接（cad-mcp → 当前 GUI 文档） ----------

    /// 在主线程处理来自 cad-mcp 的工具调用，使修改立即出现在画布上。
    fn poll_mcp_bridge(&mut self, ctx: &egui::Context) {
        let mut requests = Vec::new();
        if let Some(rx) = self.mcp_bridge_rx.as_ref() {
            for _ in 0..64 {
                match rx.try_recv() {
                    Ok(request) => requests.push(request),
                    Err(_) => break,
                }
            }
        }
        if requests.is_empty() {
            return;
        }
        let mut any_ok = false;
        for request in requests {
            let mcp::bridge::BridgeRequest { tool, args, reply } = request;
            // MCP 打开 DXF 同样走后台导入，避免阻塞 GUI；结果完成后回传
            if tool == "open_document" {
                let dxf_path = bridge_resolve_path(&args).ok().filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("dxf"))
                });
                if let Some(path) = dxf_path {
                    if self.pending_dxf_import.is_some() {
                        let _ = reply.send(Err("正在导入 DXF，请稍候…".to_string()));
                    } else if let Err(error) = self.spawn_dxf_import(ctx, path, None) {
                        let _ = reply.send(Err(error));
                    } else if let Some(pending) = self.pending_dxf_import.as_mut() {
                        pending.bridge_reply = Some(reply);
                    }
                    continue;
                }
            }
            let result = self.execute_bridge_tool(&tool, &args);
            if result.is_ok() {
                any_ok = true;
            }
            let _ = reply.send(result);
        }
        if any_ok {
            self.prune_selection();
            self.ensure_current_layer();
            self.status = "MCP 已更新图纸".to_string();
            ctx.request_repaint();
        }
    }

    fn execute_bridge_tool(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        match tool {
            "new_document" => {
                self.new_document();
                self.status = "MCP 已新建图纸".to_string();
                Ok(json!({
                    "ok": true,
                    "revision": self.doc.revision().value(),
                    "entity_count": self.doc.entity_count(),
                    "layer_count": self.doc.layer_count(),
                }))
            }
            "open_document" => self.bridge_open_document(args),
            "save_document" => self.bridge_save_document(args),
            "export_dxf" => self.bridge_export_dxf(args),
            "undo" => {
                let changed = self.doc.undo().is_some();
                if changed {
                    self.after_history_change();
                    self.status = "MCP 已撤销".to_string();
                }
                Ok(json!({
                    "ok": true,
                    "changed": changed,
                    "revision": self.doc.revision().value(),
                    "can_undo": self.doc.can_undo(),
                    "can_redo": self.doc.can_redo(),
                }))
            }
            "redo" => {
                let changed = self.doc.redo().is_some();
                if changed {
                    self.after_history_change();
                    self.status = "MCP 已重做".to_string();
                }
                Ok(json!({
                    "ok": true,
                    "changed": changed,
                    "revision": self.doc.revision().value(),
                    "can_undo": self.doc.can_undo(),
                    "can_redo": self.doc.can_redo(),
                }))
            }
            _ => {
                let selected: Vec<Uuid> = self
                    .selection
                    .iter()
                    .filter_map(|id| self.doc.entity(*id).map(|e| e.persistent_id()))
                    .collect();
                let ctx = agent::ToolContext {
                    current_layer: self.current_layer,
                    selected,
                };
                let mut value = agent::execute_tool(&mut self.doc, &ctx, tool, args)?;
                if tool == "get_document_info" {
                    if let Some(object) = value.as_object_mut() {
                        object.insert(
                            "path".to_string(),
                            self.current_path
                                .as_ref()
                                .map(|path| Value::String(path.display().to_string()))
                                .unwrap_or(Value::Null),
                        );
                        object.insert("dirty".to_string(), Value::Bool(self.is_dirty()));
                        object.insert("can_undo".to_string(), Value::Bool(self.doc.can_undo()));
                        object.insert("can_redo".to_string(), Value::Bool(self.doc.can_redo()));
                    }
                }
                Ok(value)
            }
        }
    }

    fn bridge_open_document(&mut self, args: &Value) -> Result<Value, String> {
        let path = bridge_resolve_path(args)?;
        let is_dxf = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dxf"));
        if is_dxf {
            let import = cad_io::import_dxf_file(&path)
                .map_err(|error| format!("导入 DXF 失败（{}）：{error}", path.display()))?;
            let warnings: Vec<String> = import.warnings.iter().take(30).cloned().collect();
            self.doc = import.document;
            self.current_path = None;
            self.doc_generation = self.doc_generation.wrapping_add(1);
            self.saved_revision = self.doc.revision();
            self.force_unsaved = true;
            self.remove_current_autosave();
            self.last_autosave_revision = None;
            self.last_autosave_time = 0.0;
            self.selection.clear();
            self.reset_interaction();
            self.current_layer = self.doc.default_layer();
            self.layer_rename = None;
            self.text_edit = None;
            self.pending_fit = true;
            let entity_count = self.doc.entity_count();
            let layer_count = self.doc.layer_count();
            self.status = format!("MCP 已导入 DXF {}", path.display());
            Ok(json!({
                "ok": true,
                "format": "dxf",
                "path": path.display().to_string(),
                "entity_count": entity_count,
                "layer_count": layer_count,
                "warnings": warnings,
            }))
        } else {
            let doc = load_from_file(&path)
                .map_err(|error| format!("打开工程失败（{}）：{error}", path.display()))?;
            let entity_count = doc.entity_count();
            let layer_count = doc.layer_count();
            self.install_loaded_document(doc, Some(path.clone()), false);
            self.status = format!("MCP 已打开 {}", path.display());
            Ok(json!({
                "ok": true,
                "format": "rcad",
                "path": path.display().to_string(),
                "revision": self.doc.revision().value(),
                "entity_count": entity_count,
                "layer_count": layer_count,
            }))
        }
    }

    fn bridge_save_document(&mut self, args: &Value) -> Result<Value, String> {
        let has_path = args
            .get("path")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty());
        let path = if has_path {
            bridge_resolve_path(args)?
        } else {
            self.current_path
                .clone()
                .ok_or_else(|| "当前文档尚未指定保存路径，请提供 path 参数".to_string())?
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("创建目录失败（{}）：{error}", parent.display()))?;
            }
        }
        if self.save_to_path(&path) {
            Ok(json!({
                "ok": true,
                "path": path.display().to_string(),
                "revision": self.doc.revision().value(),
            }))
        } else {
            Err(format!("保存工程失败（{}）", path.display()))
        }
    }

    fn bridge_export_dxf(&mut self, args: &Value) -> Result<Value, String> {
        let path = bridge_resolve_path(args)?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("创建目录失败（{}）：{error}", parent.display()))?;
            }
        }
        cad_io::export_dxf_file(&self.doc, &path)
            .map_err(|error| format!("导出 DXF 失败（{}）：{error}", path.display()))?;
        self.status = format!("MCP 已导出 DXF 到 {}", path.display());
        Ok(json!({
            "ok": true,
            "path": path.display().to_string(),
            "entity_count": self.doc.entity_count(),
        }))
    }
}

impl eframe::App for CadApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = settings::background();
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _span = tracing::debug_span!("render_frame").entered();
        self.handle_window_resize(ctx);
        self.ensure_current_layer();
        self.poll_agent(ctx);
        self.poll_dxf_import(ctx);
        if cad_render::take_pdf_underlay_updates() > 0 {
            // PDF 底图后台渲染完成（或失败）：下次 sync_scene 重建场景并拾取缓存纹理
            self.scene_revision = None;
        }
        if cad_render::pdf_underlay_work_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.poll_mcp_service(ctx);
        self.poll_mcp_bridge(ctx);
        self.poll_preview_job(ctx);
        self.poll_pdf_jobs(ctx);
        self.poll_autosave_job(ctx);
        self.handle_autosave(ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && (self.is_dirty() || self.any_inactive_tab_dirty() || self.close_confirm_open)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.is_dirty() || self.any_inactive_tab_dirty() {
                self.close_confirm_open = true;
            }
        }
        if self.pending_image_export.is_some() {
            let screenshot = ctx.input(|i| {
                i.events.iter().find_map(|event| {
                    if let egui::Event::Screenshot { image, .. } = event {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(image) = screenshot {
                let ppp = ctx.pixels_per_point();
                self.finish_export_image(&image, ppp);
            }
        }

        // ---------- F 键状态开关（正交 F8 / 栅格 F7 / 捕捉 F9 / 对象捕捉 F3 / 极轴 F10）----------
        let (f3, f7, f8, f9, f10) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::F3),
                i.key_pressed(egui::Key::F7),
                i.key_pressed(egui::Key::F8),
                i.key_pressed(egui::Key::F9),
                i.key_pressed(egui::Key::F10),
            )
        });
        if f3 {
            self.snap_enabled = !self.snap_enabled;
            let on = self.snap_enabled;
            self.toast_message(
                ctx,
                format!("对象捕捉：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if f7 {
            self.grid_on = !self.grid_on;
            let on = self.grid_on;
            self.toast_message(ctx, format!("栅格：{}", if on { "开启" } else { "关闭" }));
        }
        if f8 {
            self.ortho_on = !self.ortho_on;
            let on = self.ortho_on;
            self.toast_message(ctx, format!("正交：{}", if on { "开启" } else { "关闭" }));
        }
        if f9 {
            self.grid_snap_on = !self.grid_snap_on;
            let on = self.grid_snap_on;
            self.toast_message(
                ctx,
                format!("栅格捕捉：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if f10 {
            self.polar_on = !self.polar_on;
            let on = self.polar_on;
            self.toast_message(
                ctx,
                format!("极轴追踪：{}", if on { "开启" } else { "关闭" }),
            );
        }

        // ---------- 键盘快捷键（文本输入聚焦时让位）----------
        let text_focus = ctx.memory(|m| m.focused().is_some());
        let (
            undo_key,
            redo_key,
            save_key,
            save_as_key,
            new_key,
            open_key,
            select_all_key,
            delete_key,
            escape_key,
            enter_key,
            cut_key,
            copy_key,
            paste_key,
            print_key,
            f2_key,
            f11_key,
            f12_key,
            ctrl_tab_key,
            space_released,
        ) = ctx.input(|i| {
            let ctrl = i.modifiers.command;
            (
                ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                ctrl && ((i.modifiers.shift && i.key_pressed(egui::Key::Z))
                    || i.key_pressed(egui::Key::Y)),
                ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::S),
                ctrl && i.modifiers.shift && i.key_pressed(egui::Key::S),
                ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::N),
                ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::O),
                ctrl && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Enter),
                ctrl && i.key_pressed(egui::Key::X),
                ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::C),
                ctrl && i.key_pressed(egui::Key::V),
                ctrl && i.key_pressed(egui::Key::P),
                i.key_pressed(egui::Key::F2),
                i.key_pressed(egui::Key::F11),
                i.key_pressed(egui::Key::F12),
                ctrl && i.key_pressed(egui::Key::Tab),
                i.key_released(egui::Key::Space),
            )
        });
        if save_key {
            if text_focus {
                // 文本编辑中不保存，避免输入框里的快捷键误触发
            } else {
                self.save_current();
            }
        }
        if save_as_key && !text_focus {
            self.save_as();
        }
        if new_key && !text_focus {
            self.new_tab(ctx);
        }
        if open_key && !text_focus {
            self.open_dialog(ctx);
        }
        if f11_key {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if f12_key && !text_focus {
            self.dyn_input_on = !self.dyn_input_on;
            let on = self.dyn_input_on;
            self.toast_message(
                ctx,
                format!("动态输入：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if f2_key && !text_focus {
            self.cmd_history_window = !self.cmd_history_window;
        }
        if ctrl_tab_key && !text_focus {
            let total = self.tabs.len() + 1;
            if total > 1 {
                let next = (self.active_tab_index + 1) % total;
                self.activate_tab(next, ctx);
            }
        }
        if !text_focus && self.layer_rename.is_none() && self.text_edit.is_none() {
            if undo_key {
                self.undo();
            }
            if redo_key {
                self.redo();
            }
            if escape_key {
                self.handle_escape();
            }
            if enter_key {
                if matches!(self.command, Command::None) && self.cmd_input.is_empty() {
                    self.repeat_last_command(ctx);
                } else {
                    self.handle_enter();
                }
            }
            if select_all_key {
                self.selection = self.doc.entities().map(|(id, _)| id).collect();
                let count = self.selection.len();
                self.status = format!("已全选 {count} 个实体");
            }
            if space_released
                && !self.space_pan_gesture
                && matches!(self.command, Command::None)
                && self.cmd_input.is_empty()
            {
                self.repeat_last_command(ctx);
            }
            if delete_key {
                self.delete_selected();
            }
            if cut_key {
                self.copy_clipboard(true);
            }
            if copy_key {
                self.copy_clipboard(false);
            }
            if paste_key {
                self.paste_clipboard();
            }
            if print_key {
                self.print_preview = true;
            }
        }
        self.space_pan_gesture = false;
        if !text_focus
            && self.layer_rename.is_none()
            && self.text_edit.is_none()
            && ctx
                .input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::A))
        {
            if self.right_panel_open && self.agent.open {
                self.right_panel_open = false;
            } else {
                self.right_panel_open = true;
                self.agent.open = true;
                self.right_tab_system = false;
                self.agent.unread = false;
            }
        }

        // ---------- 任意位置键入命令（AutoCAD 习惯：无需先点击命令行输入框）----------
        if !text_focus
            && self.layer_rename.is_none()
            && self.text_edit.is_none()
            && !self.command_type_blocked()
            && !(self.dyn_input_on
                && !self.dyn_input_editing
                && !self.zoom_window
                && self.active_base_point().is_some())
        {
            let typed: String = ctx.input(|i| {
                if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt {
                    return String::new();
                }
                let mut out = String::new();
                for event in &i.events {
                    if let egui::Event::Text(text) = event {
                        out.push_str(text);
                    }
                }
                out
            });
            if typed.chars().any(|c| !c.is_whitespace()) {
                // 吃掉本帧文本事件，避免命令输入框获得焦点后重复插入
                ctx.input_mut(|i| {
                    i.events
                        .retain(|event| !matches!(event, egui::Event::Text(_)));
                });
                self.cmd_input.push_str(&typed);
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("cmd_input")));
                ctx.request_repaint();
            }
        }

        // ---------- 动态输入：有基准点时直接键入数字开始编辑 ----------
        if self.dyn_input_on
            && !self.dyn_input_editing
            && !text_focus
            && !self.zoom_window
            && self.active_base_point().is_some()
        {
            let typed: String = ctx.input(|i| {
                if i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt {
                    return String::new();
                }
                let mut out = String::new();
                for event in &i.events {
                    if let egui::Event::Text(text) = event {
                        for c in text.chars() {
                            if c.is_ascii_digit() || matches!(c, '.' | '-' | '@' | ',') {
                                out.push(c);
                            }
                        }
                    }
                }
                out
            });
            if !typed.is_empty() {
                self.dyn_input_editing = true;
                self.dyn_input_buf = typed;
                self.dyn_input_anchor = ctx.input(|i| i.pointer.hover_pos());
            }
        }

        // ---------- 界面骨架（按 HTML 设计稿）----------
        self.ui_apply_window_title(ctx);
        self.ui_titlebar(ctx);
        if settings::show_ribbon() {
            self.ui_ribbon(ctx);
        }
        self.ui_doc_tabs(ctx);
        if settings::show_statusbar() {
            self.ui_statusbar(ctx);
        }
        self.ui_cmdline(ctx);
        if settings::show_left_rail() {
            self.ui_left_rail(ctx);
        }
        if settings::show_layer_panel() {
            self.ui_layer_panel(ctx);
        }
        if settings::show_inspector() {
            self.ui_inspector(ctx);
        }
        self.sync_scene();

        // ---------- 中央画布 ----------
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(settings::background()))
            .show(ctx, |ui| {
                let available = ui.available_size();
                if available.x < 1.0 || available.y < 1.0 {
                    return;
                }
                let (response, painter) =
                    ui.allocate_painter(available, egui::Sense::click_and_drag());
                let rect = response.rect;
                let canvas = [rect.width() as f64, rect.height() as f64];
                self.last_canvas = canvas;
                self.last_canvas_rect = rect;
                let hud_zoom_rect = crate::ui::hud_regions(rect);
                let over_hud = |pos: Pos2| hud_zoom_rect.contains(pos);
                let ppp = ctx.pixels_per_point();

                // ---- 平移：中键拖拽，或空格 + 左键拖拽 ----
                let (middle_down, space_down, primary_down, pointer_delta) = ui.input(|i| {
                    (
                        i.pointer.middle_down(),
                        i.key_down(egui::Key::Space),
                        i.pointer.primary_down(),
                        i.pointer.delta(),
                    )
                });
                let pan_wanted = middle_down || (space_down && primary_down);
                if space_down && primary_down {
                    self.space_pan_gesture = true;
                }
                if pan_wanted && (response.contains_pointer() || self.pan_active) {
                    if !self.pan_active {
                        self.pan_active = true;
                        self.box_select = None;
                        self.grip_drag = None;
                    }
                    if pointer_delta != Vec2::ZERO {
                        self.camera
                            .pan_by_screen([pointer_delta.x as f64, pointer_delta.y as f64]);
                    }
                } else {
                    self.pan_active = false;
                }

                // ---- 缩放：滚轮 / 捏合 / Ctrl+滚轮，以光标为锚点 ----
                let hover_pos = response.hover_pos();
                if response.hovered() && !self.pan_active {
                    let (scroll_y, zoom_delta) =
                        ui.input(|i| (i.raw_scroll_delta.y as f64, i.zoom_delta() as f64));
                    let scroll_y = if settings::invert_wheel_zoom() {
                        -scroll_y
                    } else {
                        scroll_y
                    };
                    let factor = if (zoom_delta - 1.0).abs() > 1e-6 {
                        zoom_delta
                    } else {
                        (scroll_y * 0.0025 * settings::wheel_zoom_strength()).exp()
                    };
                    if (factor - 1.0).abs() > 1e-9 {
                        let anchor = match hover_pos {
                            Some(pos) => {
                                [(pos.x - rect.left()) as f64, (pos.y - rect.top()) as f64]
                            }
                            None => [canvas[0] * 0.5, canvas[1] * 0.5],
                        };
                        self.camera.zoom_at_screen(factor, anchor, canvas);
                    }
                }

                // ---- 延迟执行的「缩放适配」 ----
                if self.pending_fit {
                    self.pending_fit = false;
                    match visible_bounds(&self.doc) {
                        Some(bounds) => self.camera.fit_bounds(&bounds, canvas),
                        None => self.camera = Camera2d::default(),
                    }
                }

                // ---- 光标世界坐标 & 对象捕捉 ----
                let pointer_pos = response.interact_pointer_pos().or(hover_pos);
                let raw_world = pointer_pos.map(|pos| self.screen_to_world(pos, &rect));
                let snap_active = self.snap_enabled
                    && (!matches!(self.command, Command::None) || self.grip_drag.is_some());
                let snap_options = SnapOptions {
                    endpoint: settings::snap_endpoint(),
                    midpoint: settings::snap_midpoint(),
                    center: settings::snap_center(),
                    intersection: settings::snap_intersection(),
                    quadrant: settings::snap_quadrant(),
                };
                let object_snap = if snap_active {
                    raw_world.and_then(|world| {
                        snap(
                            &self.doc,
                            world,
                            self.zoom_tol(self.snap_tolerance_px),
                            snap_options,
                        )
                    })
                } else {
                    None
                };
                // 对象捕捉 > 栅格捕捉 > 原始位置；正交再约束到基准点的水平/垂直方向
                let mut cursor_world = match object_snap {
                    Some(s) => Some(s.point),
                    None => raw_world.map(|world| {
                        if self.grid_snap_on {
                            let step = cad_render::grid::nice_grid_step(
                                cad_render::grid::TARGET_GRID_SPACING_PX,
                                self.camera.zoom,
                            );
                            if step > 0.0 {
                                pt(
                                    (world.x / step).round() * step,
                                    (world.y / step).round() * step,
                                )
                            } else {
                                world
                            }
                        } else {
                            world
                        }
                    }),
                };
                if object_snap.is_none() {
                    if let (Some(p), Some(base)) = (cursor_world, self.active_base_point()) {
                        if self.ortho_on {
                            cursor_world = Some(if (p.x - base.x).abs() >= (p.y - base.y).abs() {
                                pt(p.x, base.y)
                            } else {
                                pt(base.x, p.y)
                            });
                        } else if self.polar_on {
                            let dx = p.x - base.x;
                            let dy = p.y - base.y;
                            let len = (dx * dx + dy * dy).sqrt();
                            if len > 1e-12 {
                                let step = settings::polar_angle_rad().max(1e-6); // 极轴角度增量
                                let angle = (dy.atan2(dx) / step).round() * step;
                                cursor_world = Some(pt(
                                    base.x + angle.cos() * len,
                                    base.y + angle.sin() * len,
                                ));
                            }
                        }
                    }
                }
                self.current_snap = object_snap;
                self.cursor_world = cursor_world;

                let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);

                // ---- 夹点悬停 ----
                if matches!(self.command, Command::None)
                    && !self.pan_active
                    && self.grip_drag.is_none()
                {
                    self.hover_grip = raw_world
                        .and_then(|world| self.find_grip_at(world, self.zoom_tol(GRIP_PIXELS)))
                        .map(|(id, index, _)| (id, index));
                } else {
                    self.hover_grip = None;
                }

                // ---- 鼠标交互 ----
                if !self.pan_active {
                    let primary_drag_started =
                        response.drag_started_by(egui::PointerButton::Primary);
                    let primary_dragged = response.dragged_by(egui::PointerButton::Primary);
                    let primary_drag_stopped =
                        response.drag_stopped_by(egui::PointerButton::Primary);
                    let clicked = response.clicked_by(egui::PointerButton::Primary);
                    let double_clicked = response.double_clicked();
                    let secondary_clicked = response.secondary_clicked();

                    if primary_drag_started && matches!(self.command, Command::None) {
                        let press_pos = ui
                            .input(|i| i.pointer.press_origin())
                            .or_else(|| response.interact_pointer_pos());
                        if let Some(press_pos) = press_pos.filter(|p| !over_hud(*p)) {
                            let press_world = self.screen_to_world(press_pos, &rect);
                            if self.zoom_window {
                                self.box_select = Some(BoxSelect {
                                    start_screen: press_pos,
                                    current_screen: press_pos,
                                });
                                self.grip_drag = None;
                            } else if let Some((entity, grip, origin)) =
                                self.find_grip_at(press_world, self.zoom_tol(GRIP_PIXELS))
                            {
                                self.grip_drag = Some(GripDrag {
                                    entity,
                                    grip,
                                    origin,
                                    preview: None,
                                });
                                self.box_select = None;
                            } else {
                                self.box_select = Some(BoxSelect {
                                    start_screen: press_pos,
                                    current_screen: press_pos,
                                });
                                self.grip_drag = None;
                            }
                        }
                    }
                    if primary_dragged {
                        if let Some(drag) = &mut self.grip_drag {
                            if let Some(world) = cursor_world {
                                let preview = self.doc.entity(drag.entity).and_then(|entity| {
                                    entity.geometry().move_grip(drag.grip, world)
                                });
                                drag.preview = preview;
                            }
                        } else if let Some(selection_box) = &mut self.box_select {
                            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                                selection_box.current_screen = pos;
                            }
                        }
                    }
                    if primary_drag_stopped {
                        if self.grip_drag.is_some() {
                            if let Some(world) = cursor_world {
                                self.commit_grip(world);
                            } else {
                                self.grip_drag = None;
                            }
                        } else if let Some(selection_box) = self.box_select.take() {
                            let moved = (selection_box.current_screen - selection_box.start_screen)
                                .length();
                            if self.zoom_window {
                                self.zoom_window = false;
                                if moved >= DRAG_THRESHOLD_PIXELS {
                                    let w1 =
                                        self.screen_to_world(selection_box.start_screen, &rect);
                                    let w2 =
                                        self.screen_to_world(selection_box.current_screen, &rect);
                                    if let Some(bounds) = Aabb::from_points([w1, w2]) {
                                        self.camera.fit_bounds(&bounds, canvas);
                                        self.status = "已缩放到窗口".to_string();
                                    }
                                } else {
                                    self.status.clear();
                                }
                            } else if moved >= DRAG_THRESHOLD_PIXELS {
                                self.finish_box_select(
                                    selection_box.start_screen,
                                    selection_box.current_screen,
                                    &rect,
                                    additive,
                                );
                            }
                        }
                    }

                    let polyline_double_click =
                        double_clicked && matches!(self.command, Command::Polyline { .. });
                    let cloud_double_click =
                        double_clicked && matches!(self.command, Command::RevisionCloud { .. });
                    let spline_double_click =
                        double_clicked && matches!(self.command, Command::Spline { .. });
                    let leader_double_click =
                        double_clicked && matches!(self.command, Command::Leader { .. });
                    let single_click = clicked && !double_clicked;
                    let effective_click = single_click || double_clicked;

                    if secondary_clicked {
                        if self.zoom_window {
                            self.zoom_window = false;
                            self.box_select = None;
                            self.status.clear();
                        } else {
                            match self.command.clone() {
                                Command::Polyline { points } if points.len() >= 2 => {
                                    self.finish_polyline_open();
                                }
                                Command::RevisionCloud { points } if points.len() >= 2 => {
                                    self.finish_revision_cloud_open();
                                }
                                Command::Spline { points } if points.len() >= 2 => {
                                    self.finish_spline_open();
                                }
                                Command::Leader { points } if points.len() >= 2 => {
                                    self.finish_leader_open();
                                }
                                Command::Break {
                                    target: Some(id),
                                    first: Some(p1),
                                } => {
                                    self.commit_break(id, p1, None);
                                    self.current_snap = None;
                                    self.command = Command::Break {
                                        target: None,
                                        first: None,
                                    };
                                }
                                Command::None => {
                                    self.selection.clear();
                                    self.status.clear();
                                }
                                Command::Measure { .. } => {
                                    self.command = Command::Measure {
                                        points: Vec::new(),
                                        line: None,
                                    };
                                    self.current_snap = None;
                                    self.status.clear();
                                }
                                _ => {
                                    self.command = Command::None;
                                    self.current_snap = None;
                                    self.status.clear();
                                }
                            }
                        }
                    } else if polyline_double_click {
                        if let Some(world) = cursor_world {
                            let raw = response
                                .interact_pointer_pos()
                                .map(|p| self.screen_to_world(p, &rect))
                                .unwrap_or(world);
                            self.handle_click(world, raw);
                        }
                        self.finish_polyline_open();
                    } else if cloud_double_click {
                        if let Some(world) = cursor_world {
                            let raw = response
                                .interact_pointer_pos()
                                .map(|p| self.screen_to_world(p, &rect))
                                .unwrap_or(world);
                            self.handle_click(world, raw);
                        }
                        self.finish_revision_cloud_open();
                    } else if spline_double_click {
                        if let Some(world) = cursor_world {
                            let raw = response
                                .interact_pointer_pos()
                                .map(|p| self.screen_to_world(p, &rect))
                                .unwrap_or(world);
                            self.handle_click(world, raw);
                        }
                        self.finish_spline_open();
                    } else if leader_double_click {
                        if let Some(world) = cursor_world {
                            let raw = response
                                .interact_pointer_pos()
                                .map(|p| self.screen_to_world(p, &rect))
                                .unwrap_or(world);
                            self.handle_click(world, raw);
                        }
                        self.finish_leader_open();
                    } else if effective_click && !self.zoom_window {
                        if let Some(click_pos) = response
                            .interact_pointer_pos()
                            .or(hover_pos)
                            .filter(|p| !over_hud(*p))
                        {
                            let click_world = self.screen_to_world(click_pos, &rect);
                            if matches!(self.command, Command::None) {
                                match pick_topmost(
                                    &self.doc,
                                    click_world,
                                    self.zoom_tol(PICK_PIXELS),
                                ) {
                                    Some(id) => {
                                        if additive {
                                            self.toggle_selection(id);
                                        } else {
                                            self.select_only(Some(id));
                                        }
                                    }
                                    None => {
                                        if !additive {
                                            self.selection.clear();
                                        }
                                    }
                                }
                            } else {
                                let world = cursor_world.unwrap_or(click_world);
                                self.handle_click(world, click_world);
                            }
                        }
                    }
                }

                // ---- 右键上下文菜单 ----
                response.context_menu(|ui| {
                    ui.set_min_width(170.0);
                    if !matches!(self.command, Command::None) {
                        if ui.button("结束当前命令 (Enter)").clicked() {
                            ui.close();
                            self.handle_enter();
                        }
                        if ui.button("取消当前命令 (Esc)").clicked() {
                            ui.close();
                            self.handle_escape();
                        }
                        ui.separator();
                    }
                    let has_selection = !self.selection.is_empty();
                    if ui
                        .add_enabled(has_selection, egui::Button::new("剪切    Ctrl+X"))
                        .clicked()
                    {
                        ui.close();
                        self.copy_clipboard(true);
                    }
                    if ui
                        .add_enabled(has_selection, egui::Button::new("复制    Ctrl+C"))
                        .clicked()
                    {
                        ui.close();
                        self.copy_clipboard(false);
                    }
                    if ui
                        .add_enabled(
                            !self.clipboard.is_empty(),
                            egui::Button::new("粘贴    Ctrl+V"),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.paste_clipboard();
                    }
                    if ui
                        .add_enabled(has_selection, egui::Button::new("删除    Delete"))
                        .clicked()
                    {
                        ui.close();
                        self.delete_selected();
                    }
                    ui.separator();
                    if ui.button("全选    Ctrl+A").clicked() {
                        ui.close();
                        self.selection = self.doc.entities().map(|(id, _)| id).collect();
                        let count = self.selection.len();
                        self.status = format!("已全选 {count} 个实体");
                    }
                    if ui.button("缩放适配    Z").clicked() {
                        ui.close();
                        self.pending_fit = true;
                    }
                    let repeat_label = self
                        .last_command
                        .as_ref()
                        .map(|command| format!("重复上一命令：{command}"))
                        .unwrap_or_else(|| "重复上一命令".to_string());
                    if ui
                        .add_enabled(
                            self.last_command.is_some() && matches!(self.command, Command::None),
                            egui::Button::new(repeat_label),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.repeat_last_command(ctx);
                    }
                });

                // 文档可能刚被编辑：同步场景后再提交 wgpu 回调
                self.sync_scene();

                // ---- wgpu 场景（实体 + 网格）----
                let (grid_color, grid_major_color) = settings::canvas_grid_colors();
                painter.add(eframe::egui_wgpu::Callback::new_paint_callback(
                    rect,
                    CadPaintCallback {
                        camera: self.camera,
                        scene: Some(self.scene.clone()),
                        canvas_size_logical: [rect.width(), rect.height()],
                        show_grid: self.grid_on,
                        grid_color,
                        grid_major_color,
                        truncated: self.render_truncated.clone(),
                    },
                ));

                // ---- 叠加层（egui Painter）----
                if self
                    .render_truncated
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    let message = "当前视口图形过多，已截断显示，请放大查看";
                    let galley = painter.layout_no_wrap(
                        message.to_string(),
                        FontId::proportional(11.0),
                        settings::warn_color(),
                    );
                    let center = egui::pos2(rect.center().x, rect.top() + 18.0);
                    let bg = Rect::from_center_size(center, galley.size() + vec2(16.0, 8.0));
                    painter.rect_filled(bg, 3.0, settings::pill_bg());
                    painter.galley(bg.min + vec2(8.0, 4.0), galley, settings::warn_color());
                }

                // 选中高亮
                let selected_stroke = Stroke::new(2.5_f32, settings::selected_color());
                for &id in &self.selection {
                    if let Some(entity) = self.doc.entity(id) {
                        draw_geometry_overlay(
                            &painter,
                            &self.doc,
                            &self.camera,
                            rect,
                            ppp,
                            entity.geometry(),
                            selected_stroke,
                        );
                        if let Geometry::Text(text) = entity.geometry() {
                            let bbox = text.bounding_box();
                            let min = self.world_to_screen(bbox.min, &rect);
                            let max = self.world_to_screen(bbox.max, &rect);
                            painter.rect_stroke(
                                Rect::from_two_pos(min, max),
                                egui::CornerRadius::same(3),
                                Stroke::new(1.5_f32, settings::selected_color()),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }

                // 夹点
                if settings::show_grips()
                    && matches!(self.command, Command::None)
                    && self.grip_drag.is_none()
                {
                    for &id in &self.selection {
                        let Some(entity) = self.doc.entity(id) else {
                            continue;
                        };
                        for (index, grip) in entity.geometry().grips().into_iter().enumerate() {
                            let pos = self.world_to_screen(grip, &rect);
                            let hovered = self.hover_grip == Some((id, index));
                            let half = if hovered { 5.0_f32 } else { 3.5_f32 };
                            let grip_rect = Rect::from_center_size(pos, Vec2::splat(half * 2.0));
                            painter.rect_filled(
                                grip_rect,
                                egui::CornerRadius::ZERO,
                                if hovered {
                                    settings::accent_light()
                                } else {
                                    Color32::from_rgb(56, 138, 230)
                                },
                            );
                            painter.rect_stroke(
                                grip_rect,
                                egui::CornerRadius::ZERO,
                                Stroke::new(1.0_f32, Color32::from_rgb(24, 52, 92)),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }

                // 夹点拖拽预览 + 引导线
                if let Some(drag) = &self.grip_drag {
                    if let Some(preview) = &drag.preview {
                        draw_geometry_overlay(
                            &painter,
                            &self.doc,
                            &self.camera,
                            rect,
                            ppp,
                            preview,
                            Stroke::new(2.0_f32, settings::preview_color()),
                        );
                    }
                    if let Some(world) = cursor_world {
                        let a = self.world_to_screen(drag.origin, &rect);
                        let b = self.world_to_screen(world, &rect);
                        painter
                            .line_segment([a, b], Stroke::new(1.0_f32, settings::preview_color()));
                    }
                }

                // 橡皮筋预览
                if let Some(world) = cursor_world {
                    let preview_stroke = Stroke::new(1.6_f32, settings::preview_color());
                    let previews = self.preview_geometries(world);
                    for geometry in &previews {
                        draw_geometry_overlay(
                            &painter,
                            &self.doc,
                            &self.camera,
                            rect,
                            ppp,
                            geometry,
                            preview_stroke,
                        );
                        if let Geometry::Dimension(dimension) = geometry {
                            let graphics = dimension.graphics();
                            let pos = self.world_to_screen(graphics.text_anchor, &rect);
                            let font_px = (graphics.text_height * self.camera.zoom) as f32;
                            if font_px >= 6.0 {
                                painter.text(
                                    pos,
                                    egui::Align2::CENTER_CENTER,
                                    graphics.text,
                                    FontId::proportional(font_px.min(48.0)),
                                    settings::preview_color(),
                                );
                            }
                        }
                    }
                }

                // 文档批注标记（叠加层）
                if settings::show_markups() {
                    self.draw_markups(&painter, rect);
                }
                if self.show_constraints {
                    self.draw_constraints(&painter, rect);
                }

                // 框选框（左→右蓝色窗选，右→左绿色交叉选）
                if let Some(selection_box) = &self.box_select {
                    let drag_rect = Rect::from_two_pos(
                        selection_box.start_screen,
                        selection_box.current_screen,
                    );
                    let crossing = !self.zoom_window
                        && selection_box.current_screen.x < selection_box.start_screen.x;
                    let color = if self.zoom_window {
                        settings::accent_light()
                    } else if crossing {
                        CROSSING_COLOR
                    } else {
                        settings::accent()
                    };
                    painter.rect_filled(
                        drag_rect,
                        egui::CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26),
                    );
                    painter.rect_stroke(
                        drag_rect,
                        egui::CornerRadius::same(4),
                        Stroke::new(1.2_f32, color),
                        egui::StrokeKind::Inside,
                    );
                }

                // 捕捉标记
                if settings::show_snap_marker() {
                    if let Some(snap_result) = self.current_snap {
                        let pos = self.world_to_screen(snap_result.point, &rect);
                        draw_snap_marker(&painter, pos, snap_result.kind);
                    }
                }

                // 全窗口十字光标 + 拾取框（悬停在 HUD 上时隐藏）
                if settings::show_crosshair() {
                    if let Some(pos) = hover_pos {
                        if !self.pan_active && !over_hud(pos) {
                            let (hair, pick_color) = if settings::canvas_is_light() {
                                (
                                    Color32::from_rgba_unmultiplied(40, 48, 60, 64),
                                    Color32::from_rgba_unmultiplied(40, 48, 60, 150),
                                )
                            } else {
                                (
                                    Color32::from_rgba_unmultiplied(220, 228, 238, 46),
                                    Color32::from_rgba_unmultiplied(220, 228, 238, 130),
                                )
                            };
                            let hair = Stroke::new(1.0_f32, hair);
                            painter.line_segment(
                                [
                                    Pos2::new(rect.left(), pos.y),
                                    Pos2::new(rect.right(), pos.y),
                                ],
                                hair,
                            );
                            painter.line_segment(
                                [
                                    Pos2::new(pos.x, rect.top()),
                                    Pos2::new(pos.x, rect.bottom()),
                                ],
                                hair,
                            );
                            let pick_half = settings::pickbox_size();
                            painter.rect_stroke(
                                Rect::from_center_size(pos, Vec2::splat(pick_half * 2.0)),
                                egui::CornerRadius::ZERO,
                                Stroke::new(1.0_f32, pick_color),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }

                // HUD：坐标、轴标、缩放按钮组
                self.draw_canvas_hud(ctx, ui, &painter, rect, canvas, cursor_world);
            });
        self.ui_dynamic_input(ctx);
        self.ui_overlays(ctx);
        self.ui_lifecycle_dialogs(ctx);
        self.ui_agent_add_model_dialog(ctx);
    }
}

/// 关于过两点直线的反射变换。
fn reflection_transform(p1: Point2, p2: Point2) -> Transform2 {
    let angle = (p2.y - p1.y).atan2(p2.x - p1.x);
    Transform2::translation(-p1.coords)
        .then(&Transform2::rotation(-angle))
        .then(&Transform2::mirror_x())
        .then(&Transform2::rotation(angle))
        .then(&Transform2::translation(p1.coords))
}

/// 由两个对角点生成轴对齐矩形的四个角点（首尾闭合顺序）。
fn rectangle_points(a: Point2, b: Point2) -> Vec<Point2> {
    vec![pt(a.x, a.y), pt(b.x, a.y), pt(b.x, b.y), pt(a.x, b.y)]
}

/// 所有可见图层上实体的总包围盒。
fn visible_bounds(doc: &Document) -> Option<Aabb> {
    let mut bounds: Option<Aabb> = None;
    for (_, entity) in doc.entities() {
        let visible = doc
            .layer(entity.layer())
            .is_some_and(|layer| layer.is_visible());
        if !visible {
            continue;
        }
        if let Some(bbox) = doc.geometry_bounds(entity.geometry()) {
            bounds = Some(match bounds {
                Some(current) => current.union(&bbox),
                None => bbox,
            });
        }
    }
    bounds
}

fn linetype_name(linetype: LineType) -> &'static str {
    match linetype {
        LineType::Continuous => "实线",
        LineType::Dashed => "虚线",
        LineType::DashDot => "点划线",
        LineType::Dotted => "点线",
    }
}

fn lineweight_text(lineweight: f32) -> String {
    format!("{lineweight:.2} mm")
}

/// 加载设计稿指定字体：Segoe UI（界面）/ Consolas（等宽）/ 微软雅黑（中文后备）。
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let try_add = |fonts: &mut egui::FontDefinitions, name: &str, candidates: &[&str]| -> bool {
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts.font_data.insert(
                    name.to_owned(),
                    SharedArc::new(egui::FontData::from_owned(bytes)),
                );
                return true;
            }
        }
        false
    };
    let has_ui = try_add(
        &mut fonts,
        "ui",
        &[
            "C:/Windows/Fonts/segoeui.ttf",
            "C:/Windows/Fonts/segoeuib.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ],
    );
    let has_cjk = try_add(
        &mut fonts,
        "cjk",
        &[
            "C:/Windows/Fonts/msyh.ttc",
            "C:/Windows/Fonts/simhei.ttf",
            "C:/Windows/Fonts/simsun.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
            "/System/Library/Fonts/PingFang.ttc",
        ],
    );
    let has_mono = try_add(
        &mut fonts,
        "mono",
        &[
            "C:/Windows/Fonts/consola.ttf",
            "C:/Windows/Fonts/CascadiaMono.ttf",
            "C:/Windows/Fonts/cour.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        ],
    );
    let mut proportional = Vec::new();
    if has_ui {
        proportional.push("ui".to_owned());
    }
    if has_cjk {
        proportional.push("cjk".to_owned());
    }
    if let Some(existing) = fonts.families.get(&egui::FontFamily::Proportional) {
        proportional.extend(existing.iter().cloned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Proportional, proportional);
    let mut monospace = Vec::new();
    if has_mono {
        monospace.push("mono".to_owned());
    }
    if has_cjk {
        monospace.push("cjk".to_owned());
    }
    if let Some(existing) = fonts.families.get(&egui::FontFamily::Monospace) {
        monospace.extend(existing.iter().cloned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Monospace, monospace);
    ctx.set_fonts(fonts);
    tracing::info!(
        ui = has_ui,
        cjk = has_cjk,
        mono = has_mono,
        "fonts installed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{Color, Geometry, Segment, pt};

    fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
        Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1)))
    }

    #[test]
    fn visible_bounds_ignores_hidden_layers() {
        let mut doc = Document::new();
        let hidden = doc
            .transact(|tx| tx.add_layer("Hidden", Color::WHITE))
            .unwrap();
        doc.transact(|tx| {
            tx.add_entity(line(0.0, 0.0, 2.0, 2.0), hidden)?;
            tx.add_entity(line(10.0, 10.0, 20.0, 15.0), tx.default_layer())?;
            tx.set_layer_visible(hidden, false)?;
            Ok(())
        })
        .unwrap();

        let bounds = visible_bounds(&doc).unwrap();
        assert_eq!(bounds.min, pt(10.0, 10.0));
        assert_eq!(bounds.max, pt(20.0, 15.0));

        // 恢复隐藏图层后，包围盒并入其几何
        doc.transact(|tx| tx.set_layer_visible(hidden, true))
            .unwrap();
        let bounds = visible_bounds(&doc).unwrap();
        assert_eq!(bounds.min, pt(0.0, 0.0));
        assert_eq!(bounds.max, pt(20.0, 15.0));

        // 全部隐藏 → None
        let layer = doc.default_layer();
        doc.transact(|tx| {
            tx.set_layer_visible(layer, false)?;
            tx.set_layer_visible(hidden, false)
        })
        .unwrap();
        assert!(visible_bounds(&doc).is_none());

        // 空文档 → None
        assert!(visible_bounds(&Document::new()).is_none());
    }
}
