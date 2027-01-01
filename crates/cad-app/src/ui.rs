//! 新版界面（按 HTML 设计稿）：标题栏 + 功能区 Ribbon + 左侧图标轨 / 图层面板 +
//! 画布 HUD（坐标、轴标、缩放按钮）+ 右侧特性面板 + 命令行 + 状态栏。

use super::*;
use crate::icons::{self, Icon};
use eframe::egui::pos2;

const RIBBON_BODY_H: f32 = 88.0;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ColorPickerTarget {
    Layer(LayerId),
    Entities,
}

#[derive(Clone, Copy)]
pub(crate) struct ColorPickerState {
    pub pos: Pos2,
    pub target: ColorPickerTarget,
}

pub(crate) struct BlockCreateDialog {
    pub name: String,
    pub source_ids: Vec<EntityId>,
    pub base_point: Point2,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct BlockAttributeDraft {
    pub tag: String,
    pub prompt: String,
    pub default_value: String,
    pub x: f64,
    pub y: f64,
    pub height: f64,
    pub visible: bool,
}

pub(crate) struct BlockAttributeDialogState {
    pub block: uuid::Uuid,
    pub block_name: String,
    pub attrs: Vec<BlockAttributeDraft>,
    pub error: Option<String>,
}

pub(crate) struct BatchPublishResultDialog {
    pub output_dir: String,
    pub success: usize,
    pub failures: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayMode {
    Rectangular,
    Polar,
}

pub(crate) struct ArrayDialogState {
    pub mode: ArrayMode,
    pub rows: u32,
    pub cols: u32,
    pub row_spacing: f64,
    pub col_spacing: f64,
    pub center: Point2,
    pub count: u32,
    pub angle_deg: f64,
    pub error: Option<String>,
}

pub(crate) struct ChamferDialogState {
    pub d1: f64,
    pub d2: f64,
    pub trim: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct DimOption {
    pub label: String,
    pub kind: cad_core::ConstraintKind,
    pub default_value: f64,
}

pub(crate) struct DimConstraintDialogState {
    pub options: Vec<DimOption>,
    pub selected: usize,
    pub expression: String,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct TableDialogState {
    pub edit_target: Option<EntityId>,
    pub origin: Point2,
    pub rotation_deg: f64,
    pub rows: usize,
    pub cols: usize,
    pub row_height: f64,
    pub col_width: f64,
    pub text_height: f64,
    pub cells: Vec<String>,
    pub error: Option<String>,
}

/// 按新行列数重排单元格，保留交集区域内容（按行列坐标迁移）。
fn resize_table_cells(
    cells: &mut Vec<String>,
    old_rows: usize,
    old_cols: usize,
    new_rows: usize,
    new_cols: usize,
) {
    let old_cells = cells.clone();
    cells.clear();
    cells.resize(new_rows * new_cols, String::new());
    for row in 0..new_rows.min(old_rows) {
        for col in 0..new_cols.min(old_cols) {
            let old_index = row * old_cols + col;
            if let Some(value) = old_cells.get(old_index) {
                cells[row * new_cols + col] = value.clone();
            }
        }
    }
}

fn append_table_row(dialog: &mut TableDialogState) {
    if dialog.rows >= 50 {
        return;
    }
    dialog.rows += 1;
    dialog
        .cells
        .resize(dialog.rows * dialog.cols, String::new());
}

fn remove_table_row(dialog: &mut TableDialogState) {
    if dialog.rows <= 1 {
        return;
    }
    dialog.rows -= 1;
    dialog.cells.truncate(dialog.rows * dialog.cols);
}

fn append_table_col(dialog: &mut TableDialogState) {
    if dialog.cols >= 50 {
        return;
    }
    let old_rows = dialog.rows;
    let old_cols = dialog.cols;
    resize_table_cells(
        &mut dialog.cells,
        old_rows,
        old_cols,
        old_rows,
        old_cols + 1,
    );
    dialog.cols += 1;
}

fn remove_table_col(dialog: &mut TableDialogState) {
    if dialog.cols <= 1 {
        return;
    }
    let old_rows = dialog.rows;
    let old_cols = dialog.cols;
    resize_table_cells(
        &mut dialog.cells,
        old_rows,
        old_cols,
        old_rows,
        old_cols - 1,
    );
    dialog.cols -= 1;
}

pub(crate) struct LayoutEditorState {
    pub selected: Option<usize>,
    pub draft: Option<cad_core::Layout>,
    pub error: Option<String>,
}

impl LayoutEditorState {
    pub fn from_doc(doc: &Document) -> Self {
        let layouts = doc.layouts();
        if layouts.is_empty() {
            return Self {
                selected: None,
                draft: None,
                error: None,
            };
        }
        let index = layouts
            .iter()
            .position(|layout| layout.name.eq_ignore_ascii_case(doc.current_layout()))
            .unwrap_or(0);
        Self {
            selected: Some(index),
            draft: Some(layouts[index].clone()),
            error: None,
        }
    }
}

pub(crate) struct FilletDialogState {
    pub radius: f64,
    pub trim: bool,
    pub error: Option<String>,
}

pub(crate) struct MarkupInputState {
    pub position: Point2,
    pub text: String,
    pub error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StyleKind {
    Text,
    Dimension,
    Leader,
    Table,
}

pub(crate) struct StyleManagerState {
    pub kind: StyleKind,
    pub name: String,
    pub font_family: String,
    pub height: f64,
    pub width_factor: f64,
    pub oblique_angle: f64,
    pub arrow_size: f64,
    pub row_height: f64,
    pub col_width: f64,
    pub table_text_height: f64,
    pub dimension_ext_offset: f64,
    pub dimension_ext_overshoot: f64,
    pub dimension_decimals: u8,
    pub error: Option<String>,
}

impl StyleManagerState {
    fn new(kind: StyleKind) -> Self {
        Self {
            kind,
            name: String::new(),
            font_family: String::new(),
            height: 0.0,
            width_factor: 1.0,
            oblique_angle: 0.0,
            arrow_size: 0.0,
            row_height: 8.0,
            col_width: 30.0,
            table_text_height: 3.5,
            dimension_ext_offset: 3.0,
            dimension_ext_overshoot: 4.0,
            dimension_decimals: 2,
            error: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Act {
    Tool(ToolKind),
    NewDoc,
    Open,
    Save,
    Export,
    Print,
    PrintDirect,
    Undo,
    Redo,
    ZoomFit,
    ZoomIn,
    ZoomOut,
    ResetView,
    WindowZoom,
    ToggleSnap,
    TogglePolar,
    ToggleGrid,
    ToggleOrtho,
    ToggleGridSnap,
    ToggleDynInput,
    SaveAs,
    ImportDxf,
    NewLayer,
    OpenOptions,
    OpenUnits,
    OpenPageSetup,
    PublishPdf,
    Purge,
    Audit,
    OpenNamedViews,
    OpenLayerStates,
    Regen,
    OpenArray,
    OpenChamferDialog,
    OpenFilletDialog,
    JoinSelected,
    ExportImage,
    OpenFieldDialog,
    MarkupManager,
    OpenStyleManager(StyleKind),
    OpenXrefs,
    AttachImage,
    AttachPdfUnderlay,
    OpenLayouts,
    OpenSheets,
    BatchPublish,
    CompareDrawings,
    OpenGeoConstraints,
    OpenDimConstraints,
    AutoConstraints,
    ToggleShowConstraints,
    OpenDeleteConstraints,
    OpenParameters,
    CutClipboard,
    CopyClipboard,
    PasteClipboard,
    OpenBlockCreate,
    OpenBlockInsert,
    ExplodeSelected,
    OpenAgent,
    Placeholder(&'static str),
}

fn to_color32(color: Color) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

/// 过渡动画辅助：返回 0..=1 的缓动值；关闭动画时直接返回目标值。
fn anim_bool(ctx: &egui::Context, id: impl std::hash::Hash, on: bool, dur: f32) -> f32 {
    if crate::settings::animations_enabled() {
        ctx.animate_bool_with_time(egui::Id::new(id), on, dur)
    } else if on {
        1.0
    } else {
        0.0
    }
}

fn ease_smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn right_rail_button(ui: &mut egui::Ui, icon: Icon, active: bool, hint: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::click());
    let hovered = response.hovered();
    let hover_t = anim_bool(ui.ctx(), response.id.with("rrail_hover"), hovered, 0.14);
    let active_t = anim_bool(ui.ctx(), response.id.with("rrail_active"), active, 0.16);
    let hover_alpha = hover_t * (1.0 - active_t);
    if hover_alpha > 0.001 {
        ui.painter().rect_filled(
            rect,
            3,
            crate::settings::panel2().gamma_multiply(hover_alpha),
        );
    }
    if active_t > 0.001 {
        ui.painter().rect_filled(
            rect,
            3,
            crate::settings::accent_tint().gamma_multiply(active_t),
        );
    }
    let hover_color = mix_color(
        crate::settings::text_muted(),
        crate::settings::text_primary(),
        hover_t,
    );
    let color = mix_color(hover_color, crate::settings::accent(), active_t);
    icons::draw(ui.painter(), rect.shrink(6.5), icon, color);
    if active_t > 0.001 {
        let bar_h = 16.0 * active_t;
        let bar = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - bar_h * 0.5),
            vec2(2.0, bar_h),
        );
        ui.painter()
            .rect_filled(bar, 1, crate::settings::accent().gamma_multiply(active_t));
    }
    response.on_hover_text(hint)
}

fn ribbon_menu_button(
    ui: &mut egui::Ui,
    label: &str,
    color: Color32,
    add: impl FnOnce(&mut egui::Ui),
) {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.hovered.weak_bg_fill = crate::settings::panel2();
        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.active.weak_bg_fill = crate::settings::panel2();
        ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
        ui.spacing_mut().button_padding = vec2(9.0, 4.0);
        ui.menu_button(egui::RichText::new(label).size(11.5).color(color), add);
    });
}

fn ellipsize_middle(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let head = max_chars / 2;
    let tail = max_chars.saturating_sub(head + 1);
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}…{end}")
}

fn text_width(ui: &egui::Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

impl CadApp {
    // ---------- 窗口标题 ----------
    pub(crate) fn ui_apply_window_title(&mut self, ctx: &egui::Context) {
        let doc_title = match &self.current_path {
            Some(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("未命名")
                .to_string(),
            None => "未命名".to_string(),
        };
        let desired = format!(
            "{}{} - RustCAD {}",
            doc_title,
            if self.is_dirty() { "*" } else { "" },
            env!("CARGO_PKG_VERSION")
        );
        if desired != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(desired.clone()));
            self.window_title = desired;
        }
    }

    // ---------- 无边框窗口边缘缩放 ----------
    pub(crate) fn handle_window_resize(&mut self, ctx: &egui::Context) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        let (screen, pointer, pressed) = ctx.input(|i| {
            (
                i.screen_rect(),
                i.pointer.hover_pos(),
                i.pointer.primary_pressed(),
            )
        });
        let Some(p) = pointer else { return };
        let m = 4.0_f32;
        let left = p.x <= screen.left() + m;
        let right = p.x >= screen.right() - m;
        let top = p.y <= screen.top() + m;
        let bottom = p.y >= screen.bottom() - m;
        if !(left || right || top || bottom) {
            return;
        }
        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => egui::ResizeDirection::NorthWest,
            (_, true, true, _) => egui::ResizeDirection::NorthEast,
            (true, _, _, true) => egui::ResizeDirection::SouthWest,
            (_, true, _, true) => egui::ResizeDirection::SouthEast,
            (true, _, _, _) => egui::ResizeDirection::West,
            (_, true, _, _) => egui::ResizeDirection::East,
            (_, _, true, _) => egui::ResizeDirection::North,
            _ => egui::ResizeDirection::South,
        };
        use egui::ResizeDirection as RD;
        let cursor = match dir {
            RD::North | RD::South => egui::CursorIcon::ResizeVertical,
            RD::East | RD::West => egui::CursorIcon::ResizeHorizontal,
            RD::NorthEast | RD::SouthWest => egui::CursorIcon::ResizeNeSw,
            RD::NorthWest | RD::SouthEast => egui::CursorIcon::ResizeNwSe,
        };
        ctx.set_cursor_icon(cursor);
        if pressed {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }

    // ---------- 标题栏 ----------
    // ---------- 文档标签栏 ----------
    pub(crate) fn ui_doc_tabs(&mut self, ctx: &egui::Context) {
        let mut select: Option<usize> = None;
        let mut close: Option<usize> = None;
        let mut add = false;
        egui::TopBottomPanel::top("doc_tabs")
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_chrome())
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .stroke(Stroke::new(1.0_f32, crate::settings::border())),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let total = self.tabs.len() + 1;
                    for pos in 0..total {
                        let (title, dirty, active) = if pos == self.active_tab_index {
                            (self.active_tab_title(), self.is_dirty(), true)
                        } else {
                            let idx = if pos < self.active_tab_index {
                                pos
                            } else {
                                pos - 1
                            };
                            let tab = &self.tabs[idx];
                            (
                                Self::tab_display_title(
                                    tab.current_path.as_deref(),
                                    tab.untitled_no,
                                ),
                                tab.force_unsaved || tab.doc.revision() != tab.saved_revision,
                                false,
                            )
                        };
                        let fill = if active {
                            crate::settings::panel_bg()
                        } else {
                            crate::settings::bg_chrome()
                        };
                        let stroke = if active {
                            crate::settings::accent_dim()
                        } else {
                            crate::settings::border()
                        };
                        egui::Frame::NONE
                            .fill(fill)
                            .stroke(Stroke::new(1.0_f32, stroke))
                            .corner_radius(3)
                            .inner_margin(egui::Margin::symmetric(9, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let label = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(ellipsize_middle(&title, 26))
                                                .size(10.5)
                                                .color(if active {
                                                    crate::settings::text_hi()
                                                } else {
                                                    crate::settings::text_muted()
                                                }),
                                        )
                                        .sense(egui::Sense::click()),
                                    );
                                    if label.on_hover_text(&title).clicked() {
                                        select = Some(pos);
                                    }
                                    if dirty {
                                        ui.label(
                                            egui::RichText::new("●")
                                                .size(7.0)
                                                .color(crate::settings::accent()),
                                        )
                                        .on_hover_text("有未保存修改");
                                    }
                                    let close_response = ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("×")
                                                    .size(13.0)
                                                    .color(crate::settings::text_dim()),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("关闭标签页");
                                    if close_response.clicked() {
                                        close = Some(pos);
                                    }
                                });
                            });
                    }
                    let add_response = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("＋")
                                    .size(13.0)
                                    .color(crate::settings::text_muted()),
                            )
                            .frame(false),
                        )
                        .on_hover_text("新建标签页 (Ctrl+N)");
                    if add_response.clicked() {
                        add = true;
                    }
                });
            });
        if let Some(pos) = select {
            self.activate_tab(pos, ctx);
        }
        if let Some(pos) = close {
            self.request_close_tab(pos, ctx);
        }
        if add {
            self.new_tab(ctx);
        }
    }

    fn menu_file(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("新建标签页    Ctrl+N").clicked() {
            ui.close();
            self.new_tab(ctx);
        }
        if ui.button("打开工程…    Ctrl+O").clicked() {
            ui.close();
            self.open_dialog(ctx);
        }
        let recent = crate::settings::get().recent_files;
        if !recent.is_empty() {
            ui.menu_button("最近打开", |ui| {
                for path in &recent {
                    let label = ellipsize_middle(path, 52);
                    if ui.button(label).on_hover_text(path).clicked() {
                        ui.close();
                        self.open_in_new_tab(ctx, std::path::Path::new(path));
                    }
                }
            });
        }
        ui.separator();
        if ui.button("导入 DXF…").clicked() {
            ui.close();
            self.import_dxf_dialog(ctx);
        }
        if ui.button("导出 DXF…").clicked() {
            ui.close();
            self.export_dxf_dialog();
        }
        ui.separator();
        if ui.button("保存    Ctrl+S").clicked() {
            ui.close();
            self.save_current();
        }
        if ui.button("另存为…").clicked() {
            ui.close();
            self.save_as();
        }
        if ui
            .add_enabled(self.current_path.is_some(), egui::Button::new("重新加载"))
            .clicked()
        {
            ui.close();
            self.reload();
        }
        ui.separator();
        if ui.button("打印…").clicked() {
            ui.close();
            self.print_document_dialog(ctx);
        }
        if ui.button("打印预览…    Ctrl+P").clicked() {
            ui.close();
            self.print_preview = true;
        }
        ui.separator();
        if ui.button("设置…").clicked() {
            ui.close();
            self.options_dialog = true;
        }
        ui.separator();
        if ui.button("退出").clicked() {
            ui.close();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn menu_edit(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        if ui
            .add_enabled(self.doc.can_undo(), egui::Button::new("撤销    Ctrl+Z"))
            .clicked()
        {
            ui.close();
            self.undo();
        }
        if ui
            .add_enabled(self.doc.can_redo(), egui::Button::new("重做    Ctrl+Y"))
            .clicked()
        {
            ui.close();
            self.redo();
        }
        ui.separator();
        if ui
            .add_enabled(
                !self.selection.is_empty(),
                egui::Button::new("剪切    Ctrl+X"),
            )
            .clicked()
        {
            ui.close();
            self.copy_clipboard(true);
        }
        if ui
            .add_enabled(
                !self.selection.is_empty(),
                egui::Button::new("复制    Ctrl+C"),
            )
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
        ui.separator();
        if ui
            .add_enabled(
                !self.selection.is_empty(),
                egui::Button::new("删除选中    Del"),
            )
            .clicked()
        {
            ui.close();
            self.delete_selected();
        }
    }

    fn menu_tools(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("测量    MEASURE").clicked() {
            ui.close();
            self.set_tool(ToolKind::Measure);
        }
        ui.separator();
        if ui.button("对象捕捉    F3").clicked() {
            ui.close();
            self.snap_enabled = !self.snap_enabled;
            let on = self.snap_enabled;
            self.toast_message(
                ctx,
                format!("对象捕捉：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if ui.button("正交    F8").clicked() {
            ui.close();
            self.ortho_on = !self.ortho_on;
            let on = self.ortho_on;
            self.toast_message(ctx, format!("正交：{}", if on { "开启" } else { "关闭" }));
        }
        if ui.button("栅格    F7").clicked() {
            ui.close();
            self.grid_on = !self.grid_on;
            let on = self.grid_on;
            self.toast_message(ctx, format!("栅格：{}", if on { "开启" } else { "关闭" }));
        }
        if ui.button("栅格捕捉    F9").clicked() {
            ui.close();
            self.grid_snap_on = !self.grid_snap_on;
            let on = self.grid_snap_on;
            self.toast_message(
                ctx,
                format!("栅格捕捉：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if ui.button("极轴追踪    F10").clicked() {
            ui.close();
            self.polar_on = !self.polar_on;
            let on = self.polar_on;
            self.toast_message(
                ctx,
                format!("极轴追踪：{}", if on { "开启" } else { "关闭" }),
            );
        }
        if ui.button("动态输入").clicked() {
            ui.close();
            self.dyn_input_on = !self.dyn_input_on;
            let on = self.dyn_input_on;
            if !on {
                self.dyn_input_editing = false;
                self.dyn_input_buf.clear();
                self.dyn_input_anchor = None;
            }
            self.toast_message(
                ctx,
                format!("动态输入：{}", if on { "开启" } else { "关闭" }),
            );
        }
    }

    fn menu_help(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("关于 RustCAD").clicked() {
            ui.close();
            self.toast_message(
                ctx,
                format!("RustCAD {} — 二维 CAD", env!("CARGO_PKG_VERSION")),
            );
        }
    }

    pub(crate) fn ui_titlebar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("titlebar")
            .exact_height(34.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_chrome())
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.max_rect();
                let mut drag_left = panel_rect.left() + 260.0;
                let show_logo = crate::settings::show_logo();
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if show_logo {
                        // 徽标
                        let (lr, _) =
                            ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                        ui.painter().rect_filled(lr, 3, crate::settings::surface());
                        ui.painter().rect_stroke(
                            lr,
                            3,
                            Stroke::new(1.0_f32, crate::settings::border()),
                            egui::StrokeKind::Inside,
                        );
                        icons::draw(
                            ui.painter(),
                            lr.shrink(4.0),
                            Icon::Logo,
                            crate::settings::text_primary(),
                        );
                        let brand = if crate::settings::show_version() {
                            format!("RustCAD {}", env!("CARGO_PKG_VERSION"))
                        } else {
                            "RustCAD".to_string()
                        };
                        ui.label(
                            egui::RichText::new(brand)
                                .size(12.5)
                                .strong()
                                .color(crate::settings::text_hi()),
                        );
                    }
                    drag_left = panel_rect.left() + if show_logo { 190.0 } else { 24.0 };
                });

                // 窗口控制按钮（— □ ✕）
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let btn_w = 34.0_f32;
                let btn_h = 24.0_f32;
                let btn_gap = 1.0_f32;
                let total = btn_w * 3.0 + btn_gap * 2.0;
                let ctrl_x = panel_rect.right() - total;
                let ctrl_y = panel_rect.center().y - btn_h * 0.5;
                for i in 0..3usize {
                    let rect = egui::Rect::from_min_size(
                        pos2(ctrl_x + i as f32 * (btn_w + btn_gap), ctrl_y),
                        vec2(btn_w, btn_h),
                    );
                    let response = ui.interact(
                        rect,
                        egui::Id::new(("win_control", i)),
                        egui::Sense::click(),
                    );
                    let hover = response.hovered();
                    let hover_t = anim_bool(ctx, ("win_ctrl_hover", i), hover, 0.14);
                    let close_t = anim_bool(ctx, ("win_ctrl_close", i), i == 2 && hover, 0.16);
                    if hover_t > 0.001 {
                        let bg = mix_color(
                            crate::settings::panel2(),
                            Color32::from_rgb(0x5a, 0x20, 0x20),
                            close_t,
                        );
                        ui.painter()
                            .rect_filled(rect, 3.0, bg.gamma_multiply(hover_t));
                    }
                    let hover_fg = mix_color(
                        crate::settings::text_primary(),
                        Color32::from_rgb(0xf0, 0xf0, 0xf0),
                        close_t,
                    );
                    let fg = mix_color(crate::settings::text_dim(), hover_fg, hover_t);
                    let c = rect.center();
                    let stroke = Stroke::new(1.15_f32, fg);
                    let p = ui.painter();
                    match i {
                        0 => {
                            p.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], stroke);
                        }
                        1 => {
                            if maximized {
                                let r1 = egui::Rect::from_min_size(
                                    pos2(c.x - 5.0, c.y - 5.0),
                                    vec2(8.0, 8.0),
                                );
                                let r2 = egui::Rect::from_min_size(
                                    pos2(c.x - 3.0, c.y - 3.0),
                                    vec2(8.0, 8.0),
                                );
                                p.rect_stroke(r1, 0.0, stroke, egui::StrokeKind::Middle);
                                p.rect_stroke(r2, 0.0, stroke, egui::StrokeKind::Middle);
                            } else {
                                let r = egui::Rect::from_min_size(
                                    pos2(c.x - 5.0, c.y - 5.0),
                                    vec2(10.0, 10.0),
                                );
                                p.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
                            }
                        }
                        _ => {
                            p.line_segment(
                                [pos2(c.x - 5.0, c.y - 5.0), pos2(c.x + 5.0, c.y + 5.0)],
                                stroke,
                            );
                            p.line_segment(
                                [pos2(c.x + 5.0, c.y - 5.0), pos2(c.x - 5.0, c.y + 5.0)],
                                stroke,
                            );
                        }
                    }
                    if response.clicked() {
                        match i {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized))
                            }
                            _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        }
                    }
                }

                // 拖动标题栏移动窗口，双击切换最大化
                if drag_left < ctrl_x - 6.0 {
                    let drag_rect = egui::Rect::from_min_max(
                        pos2(drag_left, panel_rect.top()),
                        pos2(ctrl_x - 6.0, panel_rect.bottom()),
                    );
                    let drag_response = ui.interact(
                        drag_rect,
                        egui::Id::new("titlebar_drag"),
                        egui::Sense::click_and_drag(),
                    );
                    if drag_response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_response.double_clicked()
                        && crate::settings::double_click_title_maximize()
                    {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                }
                // 居中文档标题
                let doc_title = match &self.current_path {
                    Some(path) => path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("未保存")
                        .to_string(),
                    None => "未命名图纸".to_string(),
                };
                let title = format!("{}{}", doc_title, if self.is_dirty() { "*" } else { "" });
                let state = if crate::settings::show_titlebar_state() {
                    format!(
                        " — {} · 模型空间",
                        if self.is_dirty() {
                            "未保存"
                        } else {
                            "已保存"
                        }
                    )
                } else {
                    String::new()
                };
                let g1 = ui.painter().layout_no_wrap(
                    title,
                    FontId::proportional(11.0),
                    crate::settings::text_primary(),
                );
                let g2 = ui.painter().layout_no_wrap(
                    state,
                    FontId::proportional(11.0),
                    crate::settings::text_dim(),
                );
                let total = g1.size().x + g2.size().x;
                let x0 = panel_rect.center().x - total * 0.5;
                let y = panel_rect.center().y - g1.size().y * 0.5;
                let w1 = g1.size().x;
                ui.painter()
                    .galley(pos2(x0, y), g1, crate::settings::text_primary());
                ui.painter()
                    .galley(pos2(x0 + w1, y), g2, crate::settings::text_dim());
            });
    }

    // ---------- 功能区 Ribbon ----------
    pub(crate) fn ui_ribbon(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("ribbon")
            .exact_height(26.0 + RIBBON_BODY_H)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_ribbon())
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                // 导航行：文件菜单 + 功能区标签页 + 右侧菜单（与标题栏统一底色）
                egui::Frame::NONE
                    .fill(crate::settings::bg_chrome())
                    .inner_margin(egui::Margin::symmetric(10, 0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.0;
                            ribbon_menu_button(ui, "文件", crate::settings::text_primary(), |ui| {
                                self.menu_file(ui, ctx);
                            });
                            let (sep_rect, _) = ui.allocate_exact_size(
                                vec2(9.0, 16.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                Rect::from_center_size(sep_rect.center(), vec2(1.0, 14.0)),
                                0,
                                crate::settings::panel3(),
                            );
                            for (index, name) in [
                                "常用",
                                "绘图",
                                "修改",
                                "注释",
                                "插入",
                                "参数化",
                                "视图",
                                "管理",
                                "输出",
                                "协作",
                            ]
                            .iter()
                            .enumerate()
                            {
                                let active = self.ribbon_tab == index;
                                let font = FontId::proportional(11.0);
                                let w = text_width(ui, name, font.clone()) + 28.0;
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(w, 26.0), egui::Sense::click());
                                let hover_t = anim_bool(
                                    ui.ctx(),
                                    ("ribbon_tab_hover", index),
                                    response.hovered(),
                                    0.14,
                                );
                                let active_t =
                                    anim_bool(ui.ctx(), ("ribbon_tab_active", index), active, 0.16);
                                let base_color = mix_color(
                                    crate::settings::text_muted(),
                                    crate::settings::text_primary(),
                                    hover_t,
                                );
                                let color =
                                    mix_color(base_color, crate::settings::text_hi(), active_t);
                                if active_t > 0.001 {
                                    let bg = mix_color(
                                        crate::settings::bg_chrome(),
                                        crate::settings::bg_ribbon(),
                                        active_t,
                                    );
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            rect.left_top(),
                                            pos2(rect.right(), rect.bottom() + 1.0),
                                        ),
                                        egui::CornerRadius {
                                            nw: 3,
                                            ne: 3,
                                            sw: 0,
                                            se: 0,
                                        },
                                        bg,
                                    );
                                }
                                let hover_alpha = hover_t * (1.0 - active_t);
                                if hover_alpha > 0.001 {
                                    ui.painter().rect_filled(
                                        rect.shrink2(vec2(0.0, 2.0)),
                                        3,
                                        crate::settings::hover_overlay().gamma_multiply(hover_alpha),
                                    );
                                }
                                let galley = ui.painter().layout_no_wrap(
                                    name.to_string(),
                                    font.clone(),
                                    color,
                                );
                                ui.painter().galley(
                                    pos2(
                                        rect.center().x - galley.size().x * 0.5,
                                        rect.center().y - galley.size().y * 0.5,
                                    ),
                                    galley,
                                    color,
                                );
                                if active_t > 0.001 {
                                    let bar_w = w * active_t;
                                    let bar_left = rect.center().x - bar_w * 0.5;
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            pos2(bar_left, rect.bottom() - 2.0),
                                            pos2(bar_left + bar_w, rect.bottom()),
                                        ),
                                        1,
                                        crate::settings::accent(),
                                    );
                                }
                                if response.clicked() && self.ribbon_tab != index {
                                    self.ribbon_tab = index;
                                    self.ribbon_tab_anim_start = ui.ctx().input(|i| i.time);
                                }
                            }
                            if crate::settings::show_nav_menus() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        ribbon_menu_button(
                                            ui,
                                            "帮助",
                                            crate::settings::text_muted(),
                                            |ui| {
                                                self.menu_help(ui, ctx);
                                            },
                                        );
                                        ribbon_menu_button(
                                            ui,
                                            "工具",
                                            crate::settings::text_muted(),
                                            |ui| {
                                                self.menu_tools(ui, ctx);
                                            },
                                        );
                                        ribbon_menu_button(
                                            ui,
                                            "编辑",
                                            crate::settings::text_muted(),
                                            |ui| {
                                                self.menu_edit(ui, ctx);
                                            },
                                        );
                                        let (sep_rect, _) = ui.allocate_exact_size(
                                            vec2(9.0, 16.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            Rect::from_center_size(
                                                sep_rect.center(),
                                                vec2(1.0, 14.0),
                                            ),
                                            0,
                                            crate::settings::panel3(),
                                        );
                                    },
                                );
                            }
                        });
                    });
                // 面板主体（固定高度，切换标签页时 Ribbon 不抖动）
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), RIBBON_BODY_H),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(RIBBON_BODY_H);
                        ui.set_max_height(RIBBON_BODY_H);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                if crate::settings::animations_enabled() {
                                    let now = ui.ctx().input(|i| i.time);
                                    let t = ((now - self.ribbon_tab_anim_start) / 0.16)
                                        .clamp(0.0, 1.0);
                                    if t < 1.0 {
                                        ui.ctx().request_repaint();
                                    }
                                    ui.multiply_opacity(0.4 + 0.6 * ease_smooth(t as f32));
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                                    match self.ribbon_tab {
                                    0 => {
                                    // --- 文件 ---
                                    ribbon_group(ui, "文件", 5, |ui| {
                                        for (icon, label, act) in [
                                            (Icon::New, "新建", Act::NewDoc),
                                            (Icon::Open, "打开", Act::Open),
                                            (Icon::Save, "保存", Act::Save),
                                            (Icon::Export, "导出", Act::Export),
                                            (Icon::Print, "打印", Act::PrintDirect),
                                        ] {
                                            if ribbon_tool(ui, icon, label, false, true)
                                                .on_hover_text(label)
                                                .clicked()
                                            {
                                                self.perform(ctx, act);
                                            }
                                        }
                                    });
                                    // --- 编辑 ---
                                    ribbon_group(ui, "编辑", 5, |ui| {
                                        for (icon, label, hint, act, enabled) in [
                                            (
                                                Icon::Undo,
                                                "撤销",
                                                "UNDO 撤销 (Ctrl+Z)",
                                                Act::Undo,
                                                self.doc.can_undo(),
                                            ),
                                            (
                                                Icon::Redo,
                                                "重做",
                                                "REDO 重做 (Ctrl+Y)",
                                                Act::Redo,
                                                self.doc.can_redo(),
                                            ),
                                            (
                                                Icon::Cut,
                                                "剪切",
                                                "CUTCLIP 剪切到剪贴板 (Ctrl+X)",
                                                Act::CutClipboard,
                                                !self.selection.is_empty(),
                                            ),
                                            (
                                                Icon::Copy,
                                                "复制",
                                                "COPYCLIP 复制到剪贴板 (Ctrl+C)",
                                                Act::CopyClipboard,
                                                !self.selection.is_empty(),
                                            ),
                                            (
                                                Icon::Paste,
                                                "粘贴",
                                                "PASTECLIP 粘贴剪贴板 (Ctrl+V)",
                                                Act::PasteClipboard,
                                                !self.clipboard.is_empty(),
                                            ),
                                        ] {
                                            if ribbon_tool(ui, icon, label, false, enabled)
                                                .on_hover_text(hint)
                                                .clicked()
                                            {
                                                self.perform(ctx, act);
                                            }
                                        }
                                    });
                                    // --- 图层 / 块 ---
                                    ribbon_group(ui, "图层 / 块", 5, |ui| {
                                        for (icon, label, hint, act) in [
                                            (
                                                Icon::Layers,
                                                "图层",
                                                "图层特性管理器 (LA)",
                                                Act::Placeholder("图层面板已停靠在左侧"),
                                            ),
                                            (
                                                Icon::Block,
                                                "创建块",
                                                "BLOCK 以选中对象创建块 (B)",
                                                Act::OpenBlockCreate,
                                            ),
                                            (
                                                Icon::Plus,
                                                "插入块",
                                                "INSERT 插入已定义块 (I)",
                                                Act::OpenBlockInsert,
                                            ),
                                            (
                                                Icon::Bolt,
                                                "炸开",
                                                "EXPLODE 炸开选中块参照 (X)",
                                                Act::ExplodeSelected,
                                            ),
                                            (
                                                Icon::Match,
                                                "匹配",
                                                "MATCHPROP 特性匹配 (MA)",
                                                Act::Tool(ToolKind::MatchProps),
                                            ),
                                        ] {
                                            if ribbon_tool(ui, icon, label, false, true)
                                                .on_hover_text(hint)
                                                .clicked()
                                            {
                                                self.perform(ctx, act);
                                            }
                                        }
                                    });
                                    }
                                    1 => {
                                        // 绘图
                                        let active = self.tool_kind();
                                        ribbon_group(ui, "基本图元", 6, |ui| {
                                            let active = self.tool_kind();
                                            for (icon, label, hint, act) in [
                                                (Icon::Line, "直线", "LINE 直线", Act::Tool(ToolKind::Line)),
                                                (Icon::Poly, "多段线", "PLINE 多段线", Act::Tool(ToolKind::Polyline)),
                                                (Icon::Rect, "矩形", "RECTANG 矩形 (REC)", Act::Tool(ToolKind::Rect)),
                                                (Icon::Circle, "圆", "CIRCLE 圆", Act::Tool(ToolKind::Circle)),
                                                (Icon::Arc, "圆弧", "ARC 圆弧", Act::Tool(ToolKind::Arc)),
                                                (Icon::Point, "点", "POINT 点 (PO)", Act::Tool(ToolKind::Point)),
                                            ] {
                                                let is_active = matches!(act, Act::Tool(k) if k == active);
                                                if ribbon_tool(ui, icon, label, is_active, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "曲线", 3, |ui| {
                                            let active = self.tool_kind();
                                            for (icon, label, hint, act) in [
                                                (Icon::Ellipse, "椭圆", "ELLIPSE 椭圆 (EL)", Act::Tool(ToolKind::Ellipse)),
                                                (Icon::Spline, "样条曲线", "SPLINE 样条曲线 (SPL)", Act::Tool(ToolKind::Spline)),
                                                (Icon::Cloud, "修订云线", "REVCLOUD 修订云线", Act::Tool(ToolKind::RevisionCloud)),
                                            ] {
                                                let is_active = matches!(act, Act::Tool(k) if k == active);
                                                if ribbon_tool(ui, icon, label, is_active, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "填充", 1, |ui| {
                                            if ribbon_tool(
                                                ui,
                                                Icon::Hatch,
                                                "图案填充",
                                                active == ToolKind::Hatch,
                                                true,
                                            )
                                            .on_hover_text("HATCH 图案填充 (H)")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Hatch);
                                            }
                                        });
                                    }
                                    2 => {
                                        // 修改
                                        ribbon_group(ui, "变换", 8, |ui| {
                                            let active = self.tool_kind();
                                            for (icon, label, hint, act, has_selection) in [
                                                (Icon::Move, "移动", "MOVE 移动 (M)", Act::Tool(ToolKind::Move), true),
                                                (Icon::Copy, "复制", "COPY 复制对象 (CO)", Act::Tool(ToolKind::Copy), true),
                                                (Icon::Rot, "旋转", "ROTATE 旋转 (RO)", Act::Tool(ToolKind::Rotate), true),
                                                (Icon::Scale, "缩放", "SCALE 缩放 (SC)", Act::Tool(ToolKind::Scale), true),
                                                (Icon::Mirror, "镜像", "MIRROR 镜像 (MI，保留原对象)", Act::Tool(ToolKind::Mirror), true),
                                                (Icon::Array, "阵列", "ARRAY 阵列 (AR)", Act::OpenArray, true),
                                                (Icon::Stretch, "拉伸", "STRETCH 拉伸 (S)", Act::Tool(ToolKind::Stretch), false),
                                                (Icon::Match, "匹配", "MATCHPROP 特性匹配 (MA)", Act::Tool(ToolKind::MatchProps), false),
                                            ] {
                                                let enabled = !has_selection
                                                    || !self.selection.is_empty()
                                                    || matches!(act, Act::Placeholder(_));
                                                let is_active = matches!(act, Act::Tool(k) if k == active);
                                                if ribbon_tool(ui, icon, label, is_active, enabled)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "编辑", 7, |ui| {
                                            let active = self.tool_kind();
                                            for (icon, label, hint, act, has_selection) in [
                                                (Icon::Trim, "修剪", "TRIM 修剪 (TR)", Act::Tool(ToolKind::Trim), true),
                                                (Icon::Extend, "延伸", "EXTEND 延伸 (EX)", Act::Tool(ToolKind::Extend), true),
                                                (Icon::Offset, "偏移", "OFFSET 偏移 (O)", Act::Tool(ToolKind::Offset), true),
                                                (Icon::Fillet, "圆角", "FILLET 圆角 (F)", Act::OpenFilletDialog, false),
                                                (Icon::Chamfer, "倒角", "CHAMFER 倒角 (CHA)", Act::OpenChamferDialog, false),
                                                (Icon::Join, "合并", "JOIN 合并选中对象 (J)", Act::JoinSelected, true),
                                                (Icon::Break, "打断", "BREAK 打断 (BR)", Act::Tool(ToolKind::Break), false),
                                            ] {
                                                let enabled = !has_selection
                                                    || !self.selection.is_empty()
                                                    || matches!(act, Act::Placeholder(_));
                                                let is_active = matches!(act, Act::Tool(k) if k == active);
                                                if ribbon_tool(ui, icon, label, is_active, enabled)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    }
                                    3 => {
                                        // 注释
                                        let active = self.tool_kind();
                                        ribbon_group(ui, "文字", 3, |ui| {
                                            if ribbon_tool(
                                                ui,
                                                Icon::Text,
                                                "文字",
                                                active == ToolKind::Text,
                                                true,
                                            )
                                            .on_hover_text("TEXT 文字 (T)")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Text);
                                            }
                                            if ribbon_tool(
                                                ui,
                                                Icon::Leader,
                                                "引线",
                                                active == ToolKind::Leader,
                                                true,
                                            )
                                            .on_hover_text("MLEADER 多重引线 (MLD)")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Leader);
                                            }
                                            if ribbon_tool(
                                                ui,
                                                Icon::Table,
                                                "表格",
                                                active == ToolKind::Table,
                                                true,
                                            )
                                            .on_hover_text("TABLE 创建表格 (TB)")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Table);
                                            }
                                        });
                                        ribbon_group(ui, "标注", 8, |ui| {
                                            for (icon, label, hint, kind) in [
                                                (
                                                    Icon::Dim,
                                                    "线性",
                                                    "DIMLINEAR 线性标注 (DIM / DLI)",
                                                    ToolKind::LinearDim,
                                                ),
                                                (
                                                    Icon::DimAligned,
                                                    "对齐",
                                                    "DIMALIGNED 对齐标注 (DAL)",
                                                    ToolKind::AlignedDim,
                                                ),
                                                (
                                                    Icon::DimAngular,
                                                    "角度",
                                                    "DIMANGULAR 角度标注 (DAN)",
                                                    ToolKind::AngularDim,
                                                ),
                                                (
                                                    Icon::DimRadius,
                                                    "半径",
                                                    "DIMRADIUS 半径标注 (DRA)",
                                                    ToolKind::RadiusDim,
                                                ),
                                                (
                                                    Icon::DimDiameter,
                                                    "直径",
                                                    "DIMDIAMETER 直径标注 (DDI)",
                                                    ToolKind::DiameterDim,
                                                ),
                                            ] {
                                                if ribbon_tool(
                                                    ui,
                                                    icon,
                                                    label,
                                                    active == kind,
                                                    true,
                                                )
                                                .on_hover_text(hint)
                                                .clicked()
                                                {
                                                    self.set_tool(kind);
                                                }
                                            }
                                            for (icon, label, hint, kind) in [
                                                (
                                                    Icon::Arc,
                                                    "弧长",
                                                    "DIMARC 弧长标注 (DAR)",
                                                    ToolKind::ArcLengthDim,
                                                ),
                                                (
                                                    Icon::DimOrdinate,
                                                    "坐标",
                                                    "DIMORDINATE 坐标标注 (DOR)",
                                                    ToolKind::OrdinateDim,
                                                ),
                                                (
                                                    Icon::DimContinuous,
                                                    "连续",
                                                    "DIMCONTINUE 连续标注 (DCO)",
                                                    ToolKind::DimContinue,
                                                ),
                                            ] {
                                                if ribbon_tool(
                                                    ui,
                                                    icon,
                                                    label,
                                                    active == kind,
                                                    true,
                                                )
                                                .on_hover_text(hint)
                                                .clicked()
                                                {
                                                    self.set_tool(kind);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "测量", 1, |ui| {
                                            if ribbon_tool(
                                                ui,
                                                Icon::Measure,
                                                "测量",
                                                active == ToolKind::Measure,
                                                true,
                                            )
                                            .on_hover_text("MEASURE 测量（距离 / 半径 / 角度）")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Measure);
                                            }
                                        });
                                    }
                                    4 => {
                                        // 插入
                                        ribbon_group(ui, "块", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Block,
                                                    "创建块",
                                                    "BLOCK 以选中对象创建块 (B)",
                                                    Act::OpenBlockCreate,
                                                ),
                                                (
                                                    Icon::Plus,
                                                    "插入块",
                                                    "INSERT 插入已定义块 (I)",
                                                    Act::OpenBlockInsert,
                                                ),
                                                (
                                                    Icon::Bolt,
                                                    "炸开",
                                                    "EXPLODE 炸开选中块参照 (X)",
                                                    Act::ExplodeSelected,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "参照", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Xref,
                                                    "外部参照",
                                                    "XREF 外部参照与图像路径管理 (XR)",
                                                    Act::OpenXrefs,
                                                ),
                                                (
                                                    Icon::Image,
                                                    "附着图像",
                                                    "IMAGEATTACH 附着光栅图像 (IAT)",
                                                    Act::AttachImage,
                                                ),
                                                (
                                                    Icon::Image,
                                                    "PDF 底图",
                                                    "PDFATTACH 附着 PDF 页面作为底图",
                                                    Act::AttachPdfUnderlay,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "数据", 2, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Open,
                                                    "导入 DXF",
                                                    "DXFIN 导入 DXF 文件",
                                                    Act::ImportDxf,
                                                ),
                                                (
                                                    Icon::Export,
                                                    "导出 DXF",
                                                    "DXFOUT 导出 DXF 文件",
                                                    Act::Export,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "实体", 1, |ui| {
                                            let active = self.tool_kind();
                                            if ribbon_tool(
                                                ui,
                                                Icon::Text,
                                                "文字",
                                                active == ToolKind::Text,
                                                true,
                                            )
                                            .on_hover_text("TEXT 文字 (T)")
                                            .clicked()
                                            {
                                                self.set_tool(ToolKind::Text);
                                            }
                                        });
                                        ribbon_group(ui, "字段", 1, |ui| {
                                            if ribbon_tool(
                                                ui,
                                                Icon::Field,
                                                "字段",
                                                false,
                                                true,
                                            )
                                            .on_hover_text("FIELD 插入动态字段（日期/文件名/统计）")
                                            .clicked()
                                            {
                                                self.perform(ctx, Act::OpenFieldDialog);
                                            }
                                        });
                                    }
                                    5 => {
                                        // 参数化
                                        ribbon_group(ui, "约束", 6, |ui| {
                                            for (icon, label, hint, act, active) in [
                                                (
                                                    Icon::Lock,
                                                    "几何约束",
                                                    "添加几何约束（需先选择对象）",
                                                    Act::OpenGeoConstraints,
                                                    false,
                                                ),
                                                (
                                                    Icon::Dim,
                                                    "尺寸约束",
                                                    "添加驱动尺寸约束（直线/圆/圆弧/两直线）",
                                                    Act::OpenDimConstraints,
                                                    false,
                                                ),
                                                (
                                                    Icon::Gear,
                                                    "自动约束",
                                                    "自动识别并添加几何约束",
                                                    Act::AutoConstraints,
                                                    false,
                                                ),
                                                (
                                                    Icon::Eye,
                                                    "显示约束",
                                                    "显示 / 隐藏约束标记",
                                                    Act::ToggleShowConstraints,
                                                    self.show_constraints,
                                                ),
                                                (
                                                    Icon::Trash,
                                                    "删除约束",
                                                    "查看并删除约束",
                                                    Act::OpenDeleteConstraints,
                                                    false,
                                                ),
                                                (
                                                    Icon::Params,
                                                    "参数管理",
                                                    "命名参数与表达式管理",
                                                    Act::OpenParameters,
                                                    false,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, active, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    }
                                    6 => {
                                        // 视图
                                        ribbon_group(ui, "缩放", 4, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Extents,
                                                    "范围缩放",
                                                    "缩放适配全部图形",
                                                    Act::ZoomFit,
                                                ),
                                                (
                                                    Icon::ZoomIn,
                                                    "放大",
                                                    "放大视图",
                                                    Act::ZoomIn,
                                                ),
                                                (
                                                    Icon::ZoomOut,
                                                    "缩小",
                                                    "缩小视图",
                                                    Act::ZoomOut,
                                                ),
                                                (
                                                    Icon::SelRect,
                                                    "窗口缩放",
                                                    "拖拽框选要放大的区域",
                                                    Act::WindowZoom,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "视图", 4, |ui| {
                                            if ribbon_tool(
                                                ui,
                                                Icon::Zoom,
                                                "重置视图",
                                                false,
                                                true,
                                            )
                                            .on_hover_text("重置视图为中心原点、100% 缩放")
                                            .clicked()
                                            {
                                                self.perform(ctx, Act::ResetView);
                                            }
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::NamedView,
                                                    "命名视图",
                                                    "VIEW 命名视图（保存 / 恢复视图）",
                                                    Act::OpenNamedViews,
                                                ),
                                                (
                                                    Icon::Regen,
                                                    "重生成",
                                                    "REGEN 重生成图形",
                                                    Act::Regen,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                            if ribbon_tool(
                                                ui,
                                                Icon::Viewport,
                                                "视口",
                                                false,
                                                true,
                                            )
                                            .on_hover_text("VPORTS 布局与视口配置")
                                            .clicked()
                                            {
                                                self.perform(ctx, Act::OpenLayouts);
                                            }
                                        });
                                        ribbon_group(ui, "显示", 6, |ui| {
                                            for (icon, label, hint, act, on) in [
                                                (
                                                    Icon::Rect,
                                                    "栅格",
                                                    "栅格显示 (F7)",
                                                    Act::ToggleGrid,
                                                    self.grid_on,
                                                ),
                                                (
                                                    Icon::Line,
                                                    "正交",
                                                    "正交模式 (F8)",
                                                    Act::ToggleOrtho,
                                                    self.ortho_on,
                                                ),
                                                (
                                                    Icon::Polar,
                                                    "极轴",
                                                    "极轴追踪 (F10)",
                                                    Act::TogglePolar,
                                                    self.polar_on,
                                                ),
                                                (
                                                    Icon::SelRect,
                                                    "栅格捕捉",
                                                    "捕捉到网格 (F9)",
                                                    Act::ToggleGridSnap,
                                                    self.grid_snap_on,
                                                ),
                                                (
                                                    Icon::Osnap,
                                                    "对象捕捉",
                                                    "对象捕捉 (F3)",
                                                    Act::ToggleSnap,
                                                    self.snap_enabled,
                                                ),
                                                (
                                                    Icon::Text,
                                                    "动态输入",
                                                    "光标旁动态输入",
                                                    Act::ToggleDynInput,
                                                    self.dyn_input_on,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, on, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    // --- 辅助开关 ---
                                    ribbon_group(ui, "辅助", 3, |ui| {
                                        for (icon, label, hint, act, active) in [
                                            (
                                                Icon::Osnap,
                                                "对象捕捉",
                                                "对象捕捉 (F3)",
                                                Act::ToggleSnap,
                                                self.snap_enabled,
                                            ),
                                            (
                                                Icon::Polar,
                                                "极轴追踪",
                                                "极轴追踪 (F10)",
                                                Act::TogglePolar,
                                                self.polar_on,
                                            ),
                                            (
                                                Icon::Text,
                                                "动态输入",
                                                "光标旁动态输入",
                                                Act::ToggleDynInput,
                                                self.dyn_input_on,
                                            ),
                                        ] {
                                            if ribbon_tool(ui, icon, label, active, true)
                                                .on_hover_text(hint)
                                                .clicked()
                                            {
                                                self.perform(ctx, act);
                                            }
                                        }
                                    });
                                    }
                                    7 => {
                                        // 管理
                                        ribbon_group(ui, "图层", 5, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Plus,
                                                    "新建图层",
                                                    "新建图层",
                                                    Act::NewLayer,
                                                ),
                                                (
                                                    Icon::Layers,
                                                    "图层特性",
                                                    "图层特性管理器（面板停靠在左侧）",
                                                    Act::Placeholder("图层面板已停靠在左侧"),
                                                ),
                                                (
                                                    Icon::Linetype,
                                                    "线型管理",
                                                    "在左侧图层特性面板或右侧特性面板设置",
                                                    Act::Placeholder(
                                                        "线型在左侧图层特性面板或右侧特性面板中设置",
                                                    ),
                                                ),
                                                (
                                                    Icon::Lineweight,
                                                    "线宽设置",
                                                    "在左侧图层特性面板或右侧特性面板设置",
                                                    Act::Placeholder(
                                                        "线宽在左侧图层特性面板或右侧特性面板中设置",
                                                    ),
                                                ),
                                                (
                                                    Icon::LayerStates,
                                                    "图层状态",
                                                    "LAYERSTATE 图层状态管理器",
                                                    Act::OpenLayerStates,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "样式", 4, |ui| {
                                            for (icon, label, hint, kind) in [
                                                (
                                                    Icon::Dim,
                                                    "标注样式",
                                                    "DIMSTYLE 标注样式管理器",
                                                    StyleKind::Dimension,
                                                ),
                                                (
                                                    Icon::Text,
                                                    "文字样式",
                                                    "STYLE 文字样式管理器",
                                                    StyleKind::Text,
                                                ),
                                                (
                                                    Icon::Leader,
                                                    "引线样式",
                                                    "MLEADERSTYLE 多重引线样式管理器",
                                                    StyleKind::Leader,
                                                ),
                                                (
                                                    Icon::Table,
                                                    "表格样式",
                                                    "TABLESTYLE 表格样式管理器",
                                                    StyleKind::Table,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, Act::OpenStyleManager(kind));
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "块", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Block,
                                                    "创建块",
                                                    "BLOCK 以选中对象创建块 (B)",
                                                    Act::OpenBlockCreate,
                                                ),
                                                (
                                                    Icon::Plus,
                                                    "插入块",
                                                    "INSERT 插入已定义块 (I)",
                                                    Act::OpenBlockInsert,
                                                ),
                                                (
                                                    Icon::Bolt,
                                                    "炸开",
                                                    "EXPLODE 炸开选中块参照 (X)",
                                                    Act::ExplodeSelected,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "实用工具", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Units,
                                                    "单位",
                                                    "UNITS 图形单位",
                                                    Act::OpenUnits,
                                                ),
                                                (
                                                    Icon::Purge,
                                                    "清理",
                                                    "PURGE 清理未使用项目",
                                                    Act::Purge,
                                                ),
                                                (
                                                    Icon::Audit,
                                                    "审计",
                                                    "AUDIT 图形审计",
                                                    Act::Audit,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    }
                                    8 => {
                                        // 输出
                                        ribbon_group(ui, "文件", 4, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Save,
                                                    "保存",
                                                    "保存工程 (Ctrl+S)",
                                                    Act::Save,
                                                ),
                                                (
                                                    Icon::Export,
                                                    "另存为",
                                                    "另存为新的工程文件",
                                                    Act::SaveAs,
                                                ),
                                                (
                                                    Icon::Print,
                                                    "打印预览",
                                                    "打印预览 / 输出 PDF (Ctrl+P)",
                                                    Act::Print,
                                                ),
                                                (
                                                    Icon::Print,
                                                    "打印",
                                                    "打开系统打印对话框并打印",
                                                    Act::PrintDirect,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "数据交换", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Open,
                                                    "导入 DXF",
                                                    "DXFIN 导入 DXF 文件",
                                                    Act::ImportDxf,
                                                ),
                                                (
                                                    Icon::Export,
                                                    "导出 DXF",
                                                    "DXFOUT 导出 DXF 文件",
                                                    Act::Export,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                            if ribbon_tool(
                                                ui,
                                                Icon::ExportImage,
                                                "导出图像",
                                                false,
                                                true,
                                            )
                                            .on_hover_text("PNGOUT 导出当前画布视图为 PNG")
                                            .clicked()
                                            {
                                                self.perform(ctx, Act::ExportImage);
                                            }
                                        });
                                        ribbon_group(ui, "发布", 4, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Publish,
                                                    "批量打印",
                                                    "PUBLISH 批量发布多个图纸为 PDF",
                                                    Act::BatchPublish,
                                                ),
                                                (
                                                    Icon::Pdf,
                                                    "发布 PDF",
                                                    "按当前页面设置发布 PDF",
                                                    Act::PublishPdf,
                                                ),
                                                (
                                                    Icon::Table,
                                                    "页面设置",
                                                    "PAGESETUP 页面设置",
                                                    Act::OpenPageSetup,
                                                ),
                                                (
                                                    Icon::SheetSet,
                                                    "图纸集",
                                                    "SHEETSET 图纸集管理器",
                                                    Act::OpenSheets,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    }
                                    _ => {
                                        // 协作
                                        ribbon_group(ui, "剪贴板", 3, |ui| {
                                            for (icon, label, hint, act, enabled) in [
                                                (
                                                    Icon::Cut,
                                                    "剪切",
                                                    "CUTCLIP 剪切到剪贴板 (Ctrl+X)",
                                                    Act::CutClipboard,
                                                    !self.selection.is_empty(),
                                                ),
                                                (
                                                    Icon::Copy,
                                                    "复制",
                                                    "COPYCLIP 复制到剪贴板 (Ctrl+C)",
                                                    Act::CopyClipboard,
                                                    !self.selection.is_empty(),
                                                ),
                                                (
                                                    Icon::Paste,
                                                    "粘贴",
                                                    "PASTECLIP 粘贴剪贴板 (Ctrl+V)",
                                                    Act::PasteClipboard,
                                                    !self.clipboard.is_empty(),
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, enabled)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                        ribbon_group(ui, "协作", 3, |ui| {
                                            for (icon, label, hint, act) in [
                                                (
                                                    Icon::Compare,
                                                    "比较图纸",
                                                    "COMPARE 图纸比较",
                                                    Act::CompareDrawings,
                                                ),
                                                (
                                                    Icon::Markup,
                                                    "添加批注",
                                                    "MARKUP 添加 / 管理批注",
                                                    Act::MarkupManager,
                                                ),
                                                (
                                                    Icon::Ai,
                                                    "AI 助手",
                                                    "在右侧面板打开 AI 助手 (Ctrl+Shift+A)",
                                                    Act::OpenAgent,
                                                ),
                                            ] {
                                                if ribbon_tool(ui, icon, label, false, true)
                                                    .on_hover_text(hint)
                                                    .clicked()
                                                {
                                                    self.perform(ctx, act);
                                                }
                                            }
                                        });
                                    }
                                    }
                                });
                            });
                    },
                );
            });
    }

    // ---------- 左侧图标轨 ----------
    pub(crate) fn ui_left_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("left_rail")
            .resizable(false)
            .exact_width(38.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::panel_bg())
                    .inner_margin(egui::Margin::symmetric(0, 7))
                    .stroke(Stroke::new(1.0_f32, crate::settings::border())),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
                    let active = self.tool_kind();
                    for (icon, hint, act) in [
                        (Icon::Select, "选择", Act::Tool(ToolKind::Select)),
                        (Icon::Line, "直线", Act::Tool(ToolKind::Line)),
                        (Icon::Rect, "矩形 (RECTANG)", Act::Tool(ToolKind::Rect)),
                        (Icon::Circle, "圆", Act::Tool(ToolKind::Circle)),
                        (Icon::Poly, "多段线", Act::Tool(ToolKind::Polyline)),
                    ] {
                        let on = matches!(act, Act::Tool(k) if k == active);
                        if rail_button(ui, icon, on, hint).clicked() {
                            self.perform(ctx, act);
                        }
                    }
                    ui.add_space(4.0);
                    ui.allocate_exact_size(vec2(20.0, 1.0), egui::Sense::hover());
                    let sep_rect = Rect::from_min_size(
                        pos2(ui.cursor().left() - 14.0, ui.cursor().top()),
                        vec2(20.0, 1.0),
                    );
                    ui.painter()
                        .rect_filled(sep_rect, 0, crate::settings::border());
                    ui.add_space(5.0);
                    for (icon, hint, act) in [
                        (
                            Icon::Dim,
                            "线性标注 (DIMLINEAR)",
                            Act::Tool(ToolKind::LinearDim),
                        ),
                        (Icon::Text, "文字 (TEXT)", Act::Tool(ToolKind::Text)),
                        (
                            Icon::Measure,
                            "测量（距离 / 半径 / 角度）",
                            Act::Tool(ToolKind::Measure),
                        ),
                    ] {
                        let on = matches!(act, Act::Tool(k) if k == active);
                        if rail_button(ui, icon, on, hint).clicked() {
                            self.perform(ctx, act);
                        }
                    }
                    ui.add_space(4.0);
                    ui.allocate_exact_size(vec2(20.0, 1.0), egui::Sense::hover());
                    ui.add_space(4.0);
                    for (icon, hint, act) in [
                        (
                            Icon::Hand,
                            "平移（中键或空格+左键）",
                            Act::Placeholder("平移：按住中键或空格+左键拖动"),
                        ),
                        (Icon::Zoom, "缩放（滚轮）", Act::ZoomFit),
                    ] {
                        if rail_button(ui, icon, false, hint).clicked() {
                            self.perform(ctx, act);
                        }
                    }
                    let remaining = ui.available_height() - 34.0;
                    if remaining > 0.0 {
                        ui.add_space(remaining);
                    }
                    if rail_button(ui, Icon::Gear, false, "全局设置").clicked() {
                        self.perform(ctx, Act::OpenOptions);
                    }
                });
            });
    }

    // ---------- 左侧图层特性面板 ----------
    pub(crate) fn ui_layer_panel(&mut self, ctx: &egui::Context) {
        // 左侧图层特性面板可拖动右边缘调整宽度（200–420px）
        let panel = egui::SidePanel::left("layer_panel")
            .resizable(true)
            .default_width(crate::settings::get().layer_panel_width)
            .width_range(200.0..=420.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::panel_bg())
                    .inner_margin(egui::Margin::ZERO)
                    .stroke(Stroke::new(1.0_f32, crate::settings::border())),
            )
            .show(ctx, |ui| {
                // 面板头
                let header = egui::Frame::NONE
                    .fill(crate::settings::panel2())
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("图层特性")
                                    .size(10.5)
                                    .strong()
                                    .color(crate::settings::text_hi()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 1.0;
                                    let can_delete = {
                                        let current = self.current_layer;
                                        current != self.doc.default_layer()
                                            && self.doc.layer(current).is_some()
                                            && !self
                                                .doc
                                                .entities()
                                                .any(|(_, e)| e.layer() == current)
                                    };
                                    if icons::icon_button(
                                        ui,
                                        vec2(20.0, 20.0),
                                        Icon::Trash,
                                        if can_delete {
                                            crate::settings::text_primary()
                                        } else {
                                            crate::settings::text_dim()
                                        },
                                        Some(crate::settings::panel3()),
                                    )
                                    .on_hover_text("删除当前图层")
                                    .clicked()
                                        && can_delete
                                    {
                                        let id = self.current_layer;
                                        self.layer_transaction("删除图层", |tx| {
                                            tx.remove_layer(id)
                                        });
                                    }
                                    if icons::icon_button(
                                        ui,
                                        vec2(20.0, 20.0),
                                        Icon::Plus,
                                        crate::settings::text_dim(),
                                        Some(crate::settings::panel3()),
                                    )
                                    .on_hover_text("新建图层")
                                    .clicked()
                                    {
                                        self.add_new_layer();
                                    }
                                },
                            );
                        });
                    });
                ui.painter().line_segment(
                    [
                        header.response.rect.left_bottom(),
                        header.response.rect.right_bottom(),
                    ],
                    Stroke::new(1.0_f32, crate::settings::border()),
                );

                egui::ScrollArea::vertical()
                    .id_salt("layer_panel_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let layers: Vec<(LayerId, String, Color, bool, bool)> = self
                            .doc
                            .layers()
                            .map(|(id, layer)| {
                                (
                                    id,
                                    layer.name().to_string(),
                                    layer.color(),
                                    layer.is_visible(),
                                    layer.is_locked(),
                                )
                            })
                            .collect();
                        for (id, name, color, visible, locked) in layers {
                            let is_current = id == self.current_layer;
                            let current_t =
                                anim_bool(ui.ctx(), ("layer_row_current", id), is_current, 0.16);
                            let row_fill = crate::settings::accent_tint().gamma_multiply(current_t);
                            let row = egui::Frame::NONE
                                .fill(row_fill)
                                .inner_margin(egui::Margin::symmetric(10, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        // 色块
                                        let (srect, sresp) = ui.allocate_exact_size(
                                            vec2(12.0, 12.0),
                                            egui::Sense::click(),
                                        );
                                        ui.painter().rect_filled(srect, 2, to_color32(color));
                                        ui.painter().rect_stroke(
                                            srect,
                                            2,
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 40),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        if sresp.on_hover_text("图层颜色").clicked() {
                                            self.color_picker = Some(ColorPickerState {
                                                pos: srect.left_bottom() + vec2(0.0, 4.0),
                                                target: ColorPickerTarget::Layer(id),
                                            });
                                            self.color_picker_fresh = true;
                                        }
                                        // 名称（点击设为当前图层）
                                        let name_resp = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&name).size(11.0).color(
                                                    if locked {
                                                        crate::settings::text_dim()
                                                    } else {
                                                        crate::settings::text_primary()
                                                    },
                                                ),
                                            )
                                            .sense(egui::Sense::click())
                                            .truncate(),
                                        );
                                        if name_resp
                                            .on_hover_text(format!("{name}（点击设为当前图层）"))
                                            .clicked()
                                        {
                                            self.current_layer = id;
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let lock_icon =
                                                    if locked { Icon::Lock } else { Icon::Unlock };
                                                if icons::icon_button(
                                                    ui,
                                                    vec2(15.0, 15.0),
                                                    lock_icon,
                                                    crate::settings::text_dim(),
                                                    None,
                                                )
                                                .on_hover_text(if locked {
                                                    "解锁图层"
                                                } else {
                                                    "锁定图层"
                                                })
                                                .clicked()
                                                {
                                                    self.layer_transaction(
                                                        "修改图层锁定",
                                                        |tx| tx.set_layer_locked(id, !locked),
                                                    );
                                                }
                                                let eye_icon =
                                                    if visible { Icon::Eye } else { Icon::EyeOff };
                                                if icons::icon_button(
                                                    ui,
                                                    vec2(15.0, 15.0),
                                                    eye_icon,
                                                    if visible {
                                                        crate::settings::text_primary()
                                                    } else {
                                                        crate::settings::text_dim()
                                                    },
                                                    None,
                                                )
                                                .on_hover_text(if visible {
                                                    "隐藏图层"
                                                } else {
                                                    "显示图层"
                                                })
                                                .clicked()
                                                {
                                                    self.layer_transaction(
                                                        "修改图层可见性",
                                                        |tx| tx.set_layer_visible(id, !visible),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            let rect = row.response.rect;
                            if is_current {
                                ui.painter().rect_filled(
                                    Rect::from_min_size(rect.left_top(), vec2(2.0, rect.height())),
                                    0,
                                    crate::settings::accent(),
                                );
                            }
                            ui.painter().line_segment(
                                [rect.left_bottom(), rect.right_bottom()],
                                Stroke::new(1.0_f32, crate::settings::line_soft()),
                            );
                        }

                        // 块
                        let head = egui::Frame::NONE
                            .fill(crate::settings::panel2())
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("块")
                                            .size(10.5)
                                            .strong()
                                            .color(crate::settings::text_hi()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 1.0;
                                            if icons::icon_button(
                                                ui,
                                                vec2(20.0, 20.0),
                                                Icon::Plus,
                                                crate::settings::text_dim(),
                                                Some(crate::settings::panel3()),
                                            )
                                            .on_hover_text("以选中对象创建块")
                                            .clicked()
                                            {
                                                self.open_block_create_dialog(ctx);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.painter().line_segment(
                            [
                                head.response.rect.left_bottom(),
                                head.response.rect.right_bottom(),
                            ],
                            Stroke::new(1.0_f32, crate::settings::border()),
                        );
                        ui.add_space(3.0);
                        let mut blocks: Vec<(String, usize)> = self
                            .doc
                            .blocks()
                            .map(|block| (block.name().to_string(), block.components().len()))
                            .collect();
                        blocks.sort_by(|a, b| a.0.cmp(&b.0));
                        if blocks.is_empty() {
                            let (rect, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 30.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().text(
                                pos2(rect.left() + 14.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                "未定义块（选中对象后点击 + 创建）",
                                FontId::proportional(10.5),
                                crate::settings::text_dim(),
                            );
                        } else {
                            for (index, (name, count)) in blocks.iter().enumerate() {
                                let row = egui::Frame::NONE
                                    .inner_margin(egui::Margin::symmetric(12, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 7.0;
                                            let (ir, _) = ui.allocate_exact_size(
                                                vec2(13.0, 13.0),
                                                egui::Sense::hover(),
                                            );
                                            icons::draw(
                                                ui.painter(),
                                                ir,
                                                Icon::Block,
                                                crate::settings::text_dim(),
                                            );
                                            ui.label(
                                                egui::RichText::new(name)
                                                    .size(11.0)
                                                    .color(crate::settings::text_primary()),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!("{count}"))
                                                            .size(10.0)
                                                            .color(crate::settings::text_dim()),
                                                    );
                                                },
                                            );
                                        });
                                    });
                                let rect = row.response.rect;
                                let resp = ui.interact(
                                    rect,
                                    ui.id().with(("block_item", index)),
                                    egui::Sense::click(),
                                );
                                if resp.on_hover_text("点击插入该块").clicked() {
                                    self.begin_insert_block(name.clone());
                                }
                            }
                        }
                        ui.add_space(6.0);
                    });
            });
        let width = panel.response.rect.width();
        if ctx.input(|i| i.pointer.any_released()) {
            let current = crate::settings::get().layer_panel_width;
            if (current - width).abs() > 0.5 {
                let mut st = crate::settings::get();
                st.layer_panel_width = width.clamp(200.0, 420.0);
                crate::settings::store(st);
            }
        }
    }

    // ---------- 右侧面板（特性 / AI 助手 共用，最右侧为纵向图标栏） ----------
    pub(crate) fn ui_inspector(&mut self, ctx: &egui::Context) {
        // 最右侧纵向图标栏（类似 VS Code Activity Bar）
        egui::SidePanel::right("right_rail")
            .resizable(false)
            .exact_width(36.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_chrome())
                    .inner_margin(egui::Margin::symmetric(0, 8))
                    .stroke(Stroke::new(1.0_f32, crate::settings::border())),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                    let props_active =
                        self.right_panel_open && !self.agent.open && !self.right_tab_system;
                    let props_hint = if props_active {
                        "隐藏特性面板"
                    } else {
                        "显示特性面板"
                    };
                    if right_rail_button(ui, Icon::Params, props_active, props_hint).clicked() {
                        if props_active {
                            self.right_panel_open = false;
                        } else {
                            self.right_panel_open = true;
                            self.agent.open = false;
                            self.right_tab_system = false;
                        }
                    }
                    let ai_active = self.right_panel_open && self.agent.open;
                    let ai_hint = if ai_active {
                        "隐藏 AI 助手 (Ctrl+Shift+A)"
                    } else {
                        "AI 助手 (Ctrl+Shift+A)"
                    };
                    let ai_response = right_rail_button(ui, Icon::Ai, ai_active, ai_hint);
                    if self.agent.unread {
                        ui.painter().circle_filled(
                            pos2(ai_response.rect.right() - 5.0, ai_response.rect.top() + 5.0),
                            2.8,
                            crate::settings::accent(),
                        );
                    }
                    if ai_response.clicked() {
                        if ai_active {
                            self.right_panel_open = false;
                        } else {
                            self.right_panel_open = true;
                            self.agent.open = true;
                            self.right_tab_system = false;
                            self.agent.unread = false;
                        }
                    }
                    let sys_active = self.right_panel_open && self.right_tab_system;
                    let sys_hint = if sys_active {
                        "隐藏系统资源"
                    } else {
                        "系统资源监视"
                    };
                    if right_rail_button(ui, Icon::Activity, sys_active, sys_hint).clicked() {
                        if sys_active {
                            self.right_panel_open = false;
                        } else {
                            self.right_panel_open = true;
                            self.right_tab_system = true;
                            self.agent.open = false;
                        }
                    }
                });
            });

        if !self.right_panel_open {
            return;
        }
        // 内容面板可拖动左边缘调整宽度（220–560px），宽度在拖动结束后写入设置
        let panel = egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(crate::settings::get().inspector_width)
            .width_range(220.0..=560.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::panel_bg())
                    .inner_margin(egui::Margin::ZERO)
                    .stroke(Stroke::new(1.0_f32, crate::settings::border())),
            )
            .show(ctx, |ui| {
                let header = egui::Frame::NONE
                    .fill(crate::settings::panel2())
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(if self.agent.open {
                                    "AI 助手"
                                } else if self.right_tab_system {
                                    "系统资源"
                                } else {
                                    "特性"
                                })
                                .size(10.5)
                                .strong()
                                .color(crate::settings::text_hi()),
                            );
                            if !self.agent.open && !self.right_tab_system {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        let any_open = self.prop_open.iter().any(|&open| open);
                                        let target_open = !any_open;
                                        let dots_tip = if any_open {
                                            "折叠全部分组"
                                        } else {
                                            "展开全部分组"
                                        };
                                        if icons::icon_button(
                                            ui,
                                            vec2(20.0, 20.0),
                                            Icon::Dots,
                                            crate::settings::text_dim(),
                                            Some(crate::settings::panel3()),
                                        )
                                        .on_hover_text(dots_tip)
                                        .clicked()
                                        {
                                            self.prop_open = [target_open; 4];
                                        }
                                        let pinned = self.inspector_pinned;
                                        if icons::icon_button(
                                            ui,
                                            vec2(20.0, 20.0),
                                            Icon::Pin,
                                            if pinned {
                                                crate::settings::accent()
                                            } else {
                                                crate::settings::text_dim()
                                            },
                                            Some(crate::settings::panel3()),
                                        )
                                        .on_hover_text(if pinned {
                                            "取消固定面板"
                                        } else {
                                            "固定面板"
                                        })
                                        .clicked()
                                        {
                                            self.inspector_pinned = !pinned;
                                        }
                                    },
                                );
                            } else if self.agent.open {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        let can_clear = !self.agent.busy;
                                        if icons::icon_button(
                                            ui,
                                            vec2(20.0, 20.0),
                                            Icon::Trash,
                                            if can_clear {
                                                crate::settings::text_dim()
                                            } else {
                                                crate::settings::panel3()
                                            },
                                            Some(crate::settings::panel3()),
                                        )
                                        .on_hover_text("清空对话")
                                        .clicked()
                                            && can_clear
                                        {
                                            if let Some(cancel) = self.agent_cancel.take() {
                                                cancel.store(
                                                    true,
                                                    std::sync::atomic::Ordering::Relaxed,
                                                );
                                            }
                                            self.agent_active_request = None;
                                            self.agent.busy = false;
                                            self.agent.clear();
                                        }
                                        if icons::icon_button(
                                            ui,
                                            vec2(20.0, 20.0),
                                            Icon::Gear,
                                            crate::settings::text_dim(),
                                            Some(crate::settings::panel3()),
                                        )
                                        .on_hover_text("AI 助手设置")
                                        .clicked()
                                        {
                                            self.settings_page = 5;
                                            self.options_dialog = true;
                                        }
                                    },
                                );
                            }
                        });
                    });
                ui.painter().line_segment(
                    [
                        header.response.rect.left_bottom(),
                        header.response.rect.right_bottom(),
                    ],
                    Stroke::new(1.0_f32, crate::settings::border()),
                );

                if self.agent.open {
                    self.ui_agent_panel(ctx, ui);
                } else if self.right_tab_system {
                    self.ui_system_panel(ui);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("inspector_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if self.selection.is_empty() {
                                self.inspector_current_layer(ui);
                            } else {
                                self.inspector_selection(ui);
                            }
                            // 统计
                            ui.add_space(4.0);
                            prop_section_header(ui, &mut self.prop_open[3], "统计");
                            if self.prop_open[3] {
                                egui::Frame::NONE
                                    .inner_margin(egui::Margin::symmetric(11, 4))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        plain_row(
                                            ui,
                                            "实体总数",
                                            &self.doc.entity_count().to_string(),
                                        );
                                        plain_row(
                                            ui,
                                            "图层数",
                                            &self.doc.layer_count().to_string(),
                                        );
                                        plain_row(
                                            ui,
                                            "选中数量",
                                            &self.selection.len().to_string(),
                                        );
                                    });
                            }
                            ui.add_space(8.0);
                        });
                }
            });
        let width = panel.response.rect.width();
        if ctx.input(|i| i.pointer.any_released()) {
            let current = crate::settings::get().inspector_width;
            if (current - width).abs() > 0.5 {
                let mut st = crate::settings::get();
                st.inspector_width = width.clamp(220.0, 560.0);
                crate::settings::store(st);
            }
        }
    }

    // ---------- 右侧「系统资源」面板 ----------
    fn ui_system_panel(&mut self, ui: &mut egui::Ui) {
        self.sys_monitor.refresh();
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
        let snapshot = self.sys_monitor.snapshot().clone();
        egui::ScrollArea::vertical()
            .id_salt("system_monitor_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                selection_card(
                    ui,
                    Icon::Activity,
                    "资源监视",
                    "系统 / RustCAD 进程 · 每 0.5 秒刷新",
                );
                crate::agent::agent_section_header(ui, "系统资源");
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        if snapshot.supported {
                            resource_usage_row(
                                ui,
                                "CPU 占用",
                                &if snapshot.cpu_ready {
                                    format!("{:.1}%", snapshot.sys_cpu_percent)
                                } else {
                                    "采样中…".to_string()
                                },
                                &format!("{} 个逻辑核心", snapshot.logical_cpus),
                                if snapshot.cpu_ready {
                                    crate::sys_monitor::percent_ratio(snapshot.sys_cpu_percent)
                                } else {
                                    0.0
                                },
                                snapshot.cpu_ready,
                            );
                            resource_usage_row(
                                ui,
                                "物理内存",
                                &format!(
                                    "{} / {}",
                                    crate::sys_monitor::format_bytes(snapshot.sys_mem_used),
                                    crate::sys_monitor::format_bytes(snapshot.sys_mem_total)
                                ),
                                &format!(
                                    "{:.1}% · 可用 {}",
                                    if snapshot.sys_mem_total > 0 {
                                        snapshot.sys_mem_used as f64
                                            / snapshot.sys_mem_total as f64
                                            * 100.0
                                    } else {
                                        0.0
                                    },
                                    crate::sys_monitor::format_bytes(
                                        snapshot.sys_mem_total.saturating_sub(snapshot.sys_mem_used)
                                    )
                                ),
                                crate::sys_monitor::usage_ratio(
                                    snapshot.sys_mem_used,
                                    snapshot.sys_mem_total,
                                ),
                                snapshot.sys_mem_total > 0,
                            );
                            resource_usage_row(
                                ui,
                                "提交内存（页面文件）",
                                &format!(
                                    "{} / {}",
                                    crate::sys_monitor::format_bytes(snapshot.sys_commit_used),
                                    crate::sys_monitor::format_bytes(snapshot.sys_commit_total)
                                ),
                                "",
                                crate::sys_monitor::usage_ratio(
                                    snapshot.sys_commit_used,
                                    snapshot.sys_commit_total,
                                ),
                                snapshot.sys_commit_total > 0,
                            );
                            resource_usage_row(
                                ui,
                                "系统盘",
                                &format!(
                                    "{} / {}",
                                    crate::sys_monitor::format_bytes(snapshot.disk_used),
                                    crate::sys_monitor::format_bytes(snapshot.disk_total)
                                ),
                                &format!(
                                    "已用 {:.1}% · 可用 {}",
                                    if snapshot.disk_total > 0 {
                                        snapshot.disk_used as f64 / snapshot.disk_total as f64
                                            * 100.0
                                    } else {
                                        0.0
                                    },
                                    crate::sys_monitor::format_bytes(
                                        snapshot.disk_total.saturating_sub(snapshot.disk_used)
                                    )
                                ),
                                crate::sys_monitor::usage_ratio(
                                    snapshot.disk_used,
                                    snapshot.disk_total,
                                ),
                                snapshot.disk_total > 0,
                            );
                        } else {
                            ui.label(
                                egui::RichText::new("当前平台暂不支持完整的系统资源采集")
                                    .size(11.0)
                                    .color(crate::settings::text_dim()),
                            );
                        }
                    });
                crate::agent::agent_section_header(ui, "RustCAD 当前进程");
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        resource_usage_row(
                            ui,
                            "CPU 占用",
                            &if snapshot.cpu_ready {
                                format!("{:.1}%", snapshot.proc_cpu_percent)
                            } else {
                                "采样中…".to_string()
                            },
                            "占系统总算力（与任务管理器口径一致）",
                            if snapshot.cpu_ready {
                                crate::sys_monitor::percent_ratio(snapshot.proc_cpu_percent)
                            } else {
                                0.0
                            },
                            snapshot.cpu_ready,
                        );
                        sys_stat_row(
                            ui,
                            "工作集（物理内存）",
                            &crate::sys_monitor::format_bytes(snapshot.proc_working_set),
                        );
                        sys_stat_row(
                            ui,
                            "私有内存",
                            &crate::sys_monitor::format_bytes(snapshot.proc_private),
                        );
                        sys_stat_row(
                            ui,
                            "峰值工作集",
                            &crate::sys_monitor::format_bytes(snapshot.proc_peak_working_set),
                        );
                        sys_stat_row(ui, "句柄数", &snapshot.proc_handles.to_string());
                        sys_stat_row(
                            ui,
                            "运行时间",
                            &crate::sys_monitor::format_uptime(snapshot.uptime_secs),
                        );
                    });
                crate::agent::agent_section_header(ui, "说明");
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 6))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "· CPU 使用率为两次采样间隔（约 0.5 秒）内的平均占用；\n· 系统资源来自各平台原生接口（Windows 原生 API / Linux /proc / macOS sysctl+mach），RustCAD 进程数据来自当前进程；\n· 大图纸重建顶点缓冲或生成打印预览时，进程 CPU/内存会短暂上升。",
                            )
                            .size(10.0)
                            .color(crate::settings::text_dim()),
                        );
                    });
                ui.add_space(8.0);
            });
    }

    fn inspector_current_layer(&mut self, ui: &mut egui::Ui) {
        let Some((name, color, linetype, lineweight, transparency, entity_count)) =
            self.doc.layer(self.current_layer).map(|layer| {
                let count = self
                    .doc
                    .entities()
                    .filter(|(_, e)| e.layer() == self.current_layer)
                    .count();
                (
                    layer.name().to_string(),
                    layer.color(),
                    layer.linetype(),
                    layer.lineweight(),
                    layer.transparency(),
                    count,
                )
            })
        else {
            return;
        };
        selection_card(
            ui,
            Icon::Layers,
            &format!("图层 · {name}"),
            &format!("当前图层 · {entity_count} 个实体"),
        );
        prop_section_header(ui, &mut self.prop_open[0], "常规");
        if !self.prop_open[0] {
            return;
        }
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(11, 3))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let layer_id = self.current_layer;
                // 图层名
                value_row(ui, "图层名", |ui| {
                    let mut buffer = self
                        .layer_rename
                        .take()
                        .filter(|(id, _)| *id == layer_id)
                        .map(|(_, b)| b)
                        .unwrap_or_else(|| name.clone());
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut buffer)
                            .frame(false)
                            .desired_width(ui.available_width())
                            .font(FontId::monospace(11.0))
                            .text_color(crate::settings::text_primary()),
                    );
                    if response.lost_focus() {
                        let new_name = buffer.trim().to_string();
                        if !new_name.is_empty() && new_name != name {
                            self.layer_transaction("重命名图层", |tx| {
                                tx.rename_layer(layer_id, new_name)
                            });
                        }
                    } else if response.has_focus() {
                        self.layer_rename = Some((layer_id, buffer));
                    }
                });
                // 颜色
                value_row(ui, "颜色", |ui| {
                    let hex = format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b);
                    if swatch_button(ui, color, &hex).clicked() {
                        self.color_picker = Some(ColorPickerState {
                            pos: ui.cursor().left_top(),
                            target: ColorPickerTarget::Layer(layer_id),
                        });
                        self.color_picker_fresh = true;
                    }
                });
                // 线型
                value_row(ui, "线型", |ui| {
                    let options: Vec<(LineType, String)> = LineType::ALL
                        .iter()
                        .map(|lt| (*lt, linetype_name(*lt).to_string()))
                        .collect();
                    if let Some(chosen) = row_combo(
                        ui,
                        "layer_linetype",
                        linetype_name(linetype).to_string(),
                        linetype,
                        &options,
                    ) {
                        self.layer_transaction("修改图层线型", |tx| {
                            tx.set_layer_linetype(layer_id, chosen)
                        });
                    }
                });
                // 线宽
                value_row(ui, "线宽", |ui| {
                    let options: Vec<(f32, String)> = LINE_WEIGHT_PRESETS
                        .iter()
                        .map(|w| (*w, lineweight_text(*w)))
                        .collect();
                    if let Some(chosen) = row_combo(
                        ui,
                        "layer_lineweight",
                        lineweight_text(lineweight),
                        lineweight,
                        &options,
                    ) {
                        self.layer_transaction("修改图层线宽", |tx| {
                            tx.set_layer_lineweight(layer_id, chosen)
                        });
                    }
                });
                // 透明度（百分比）
                value_row(ui, "透明度", |ui| {
                    let mut pct = (transparency * 100.0).round();
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct)
                                .speed(1.0)
                                .range(0.0..=100.0)
                                .suffix(" %"),
                        )
                        .changed()
                    {
                        self.layer_transaction("修改图层透明度", |tx| {
                            tx.set_layer_transparency(layer_id, (pct / 100.0).clamp(0.0, 1.0))
                        });
                    }
                });
            });
    }

    fn inspector_selection(&mut self, ui: &mut egui::Ui) {
        let ids = self.selection.clone();
        let single = (ids.len() == 1)
            .then(|| self.doc.entity(ids[0]).cloned())
            .flatten();
        let (icon, title, subtitle) = match &single {
            Some(entity) => {
                let (icon, kind, detail) = describe_geometry(entity.geometry());
                let id_short = entity
                    .persistent_id()
                    .simple()
                    .to_string()
                    .chars()
                    .take(8)
                    .collect::<String>()
                    .to_uppercase();
                (
                    icon,
                    format!("{kind} · 已选中"),
                    format!("ID {id_short} · {detail}"),
                )
            }
            None => {
                let first = ids
                    .first()
                    .and_then(|id| self.doc.entity(*id))
                    .map(|e| e.persistent_id().simple().to_string())
                    .unwrap_or_default();
                let short = first.chars().take(8).collect::<String>().to_uppercase();
                (
                    Icon::Select,
                    format!("已选择 {} 个对象", ids.len()),
                    format!("ID {short} …"),
                )
            }
        };
        selection_card(ui, icon, &title, &subtitle);

        let first_entity = single.clone();
        let style0 = first_entity
            .as_ref()
            .map(|e| e.style())
            .unwrap_or(EntityStyle::BY_LAYER);
        let resolved0 = ids
            .first()
            .and_then(|id| self.doc.resolved_style(*id))
            .unwrap_or(ResolvedStyle {
                color: Color::WHITE,
                linetype: LineType::Continuous,
                lineweight: cad_core::DEFAULT_LINE_WEIGHT,
                transparency: 0.0,
            });
        let mixed_color = ids
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .any(|e| e.style().color != style0.color);
        let mixed_linetype = ids
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .any(|e| e.style().linetype != style0.linetype);
        let mixed_lineweight = ids
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .any(|e| e.style().lineweight != style0.lineweight);
        let mixed_layer = ids
            .iter()
            .filter_map(|id| self.doc.entity(*id))
            .any(|e| e.layer() != first_entity.as_ref().map(|f| f.layer()).unwrap_or_default());
        let mixed_transparency = ids
            .iter()
            .filter_map(|id| self.doc.resolved_style(*id))
            .any(|s| s.transparency != resolved0.transparency);
        let layer_default = first_entity
            .as_ref()
            .and_then(|e| self.doc.layer(e.layer()))
            .map(|layer| {
                (
                    layer.name().to_string(),
                    layer.linetype(),
                    layer.lineweight(),
                )
            })
            .unwrap_or((
                "0".into(),
                LineType::Continuous,
                cad_core::DEFAULT_LINE_WEIGHT,
            ));
        let layers: Vec<(LayerId, String)> = self
            .doc
            .layers()
            .map(|(id, layer)| (id, layer.name().to_string()))
            .collect();

        // ---- 常规 ----
        prop_section_header(ui, &mut self.prop_open[0], "常规");
        if self.prop_open[0] {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(11, 3))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    // 颜色
                    value_row(ui, "颜色", |ui| {
                        let (swatch, label) = if mixed_color {
                            (resolved0.color, "多种".to_string())
                        } else {
                            match style0.color {
                                None => (resolved0.color, "ByLayer".to_string()),
                                Some(c) => (c, format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)),
                            }
                        };
                        if swatch_button(ui, swatch, &label).clicked() {
                            self.color_picker = Some(ColorPickerState {
                                pos: ui.cursor().left_top(),
                                target: ColorPickerTarget::Entities,
                            });
                            self.color_picker_fresh = true;
                        }
                    });
                    // 图层
                    value_row(ui, "图层", |ui| {
                        let current = first_entity.as_ref().map(|e| e.layer()).unwrap_or_default();
                        let label = if mixed_layer {
                            "多种".to_string()
                        } else {
                            layer_default.0.clone()
                        };
                        if let Some(chosen) = row_combo(ui, "prop_layer", label, current, &layers) {
                            if chosen != current || mixed_layer {
                                self.move_selected_to_layer(chosen);
                            }
                        }
                    });
                    // 线型
                    value_row(ui, "线型", |ui| {
                        let label = if mixed_linetype {
                            "多种".to_string()
                        } else {
                            match style0.linetype {
                                None => format!("ByLayer（{}）", linetype_name(layer_default.1)),
                                Some(lt) => linetype_name(lt).to_string(),
                            }
                        };
                        let mut options: Vec<(Option<LineType>, String)> =
                            vec![(None, "ByLayer".to_string())];
                        options.extend(
                            LineType::ALL
                                .iter()
                                .map(|lt| (Some(*lt), linetype_name(*lt).to_string())),
                        );
                        let current = if mixed_linetype {
                            None
                        } else {
                            style0.linetype
                        };
                        if let Some(chosen) =
                            row_combo(ui, "prop_linetype", label, current, &options)
                        {
                            self.update_selected_style(|mut s| {
                                s.linetype = chosen;
                                s
                            });
                        }
                    });
                    // 线宽
                    value_row(ui, "线宽", |ui| {
                        let label = if mixed_lineweight {
                            "多种".to_string()
                        } else {
                            match style0.lineweight {
                                None => {
                                    format!("ByLayer（{}）", lineweight_text(layer_default.2))
                                }
                                Some(w) => lineweight_text(w),
                            }
                        };
                        let mut options: Vec<(Option<f32>, String)> =
                            vec![(None, "ByLayer".to_string())];
                        options.extend(
                            LINE_WEIGHT_PRESETS
                                .iter()
                                .map(|w| (Some(*w), lineweight_text(*w))),
                        );
                        let current = if mixed_lineweight {
                            None
                        } else {
                            style0.lineweight
                        };
                        if let Some(chosen) =
                            row_combo(ui, "prop_lineweight", label, current, &options)
                        {
                            self.update_selected_style(|mut s| {
                                s.lineweight = chosen;
                                s
                            });
                        }
                    });
                    // 透明度（百分比）
                    value_row(ui, "透明度", |ui| {
                        let mut pct = (resolved0.transparency * 100.0).round();
                        if mixed_transparency {
                            ui.label(
                                egui::RichText::new("多种")
                                    .size(11.0)
                                    .color(crate::settings::text_dim()),
                            );
                        }
                        if ui
                            .add(
                                egui::DragValue::new(&mut pct)
                                    .speed(1.0)
                                    .range(0.0..=100.0)
                                    .suffix(" %"),
                            )
                            .changed()
                        {
                            let value = (pct / 100.0).clamp(0.0, 1.0);
                            self.update_selected_style(|mut s| {
                                s.transparency = Some(value);
                                s
                            });
                        }
                    });
                });
            // 重置为随层
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(11, 2))
                .show(ui, |ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 22.0],
                            egui::Button::new(
                                egui::RichText::new("重置为 ByLayer")
                                    .size(11.0)
                                    .color(crate::settings::text_primary()),
                            )
                            .fill(crate::settings::panel2())
                            .stroke(Stroke::new(1.0_f32, crate::settings::line_soft())),
                        )
                        .clicked()
                    {
                        self.update_selected_style(|_| EntityStyle::BY_LAYER);
                    }
                });
        }

        // ---- 几何图形 / 文字 ----
        let section1_title = match &single {
            Some(e) => match e.geometry() {
                Geometry::Text(_) => "文字",
                _ => "几何图形",
            },
            None => "",
        };
        if !section1_title.is_empty() {
            prop_section_header(ui, &mut self.prop_open[1], section1_title);
            if self.prop_open[1] {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if let Some(entity) = &single {
                            match entity.geometry() {
                                Geometry::Line(seg) => {
                                    plain_mono_row(ui, "起点 X", &format!("{:.3}", seg.start.x));
                                    plain_mono_row(ui, "起点 Y", &format!("{:.3}", seg.start.y));
                                    plain_mono_row(ui, "端点 X", &format!("{:.3}", seg.end.x));
                                    plain_mono_row(ui, "端点 Y", &format!("{:.3}", seg.end.y));
                                    plain_hi_row(ui, "长度", &self.format_length(seg.length()));
                                }
                                Geometry::Circle(circle) => {
                                    plain_mono_row(
                                        ui,
                                        "圆心 X",
                                        &format!("{:.3}", circle.center().x),
                                    );
                                    plain_mono_row(
                                        ui,
                                        "圆心 Y",
                                        &format!("{:.3}", circle.center().y),
                                    );
                                    plain_hi_row(ui, "半径", &self.format_length(circle.radius()));
                                    plain_hi_row(
                                        ui,
                                        "周长",
                                        &self.format_length(circle.circumference()),
                                    );
                                }
                                Geometry::Arc(arc) => {
                                    plain_mono_row(ui, "圆心 X", &format!("{:.3}", arc.center().x));
                                    plain_mono_row(ui, "圆心 Y", &format!("{:.3}", arc.center().y));
                                    plain_hi_row(ui, "半径", &self.format_length(arc.radius()));
                                    plain_mono_row(
                                        ui,
                                        "起始角",
                                        &format!("{:.2}°", arc.start_angle().to_degrees()),
                                    );
                                    plain_mono_row(
                                        ui,
                                        "终止角",
                                        &format!("{:.2}°", arc.end_angle().to_degrees()),
                                    );
                                    plain_hi_row(ui, "弧长", &self.format_length(arc.length()));
                                }
                                Geometry::Polyline(polyline) => {
                                    plain_mono_row(
                                        ui,
                                        "顶点数",
                                        &polyline.point_count().to_string(),
                                    );
                                    plain_hi_row(
                                        ui,
                                        "长度",
                                        &self.format_length(polyline.length()),
                                    );
                                    value_row(ui, "闭合", |ui| {
                                        let mut closed = polyline.closed;
                                        let changed =
                                            ui.selectable_value(&mut closed, true, "是").clicked()
                                                || ui
                                                    .selectable_value(&mut closed, false, "否")
                                                    .clicked();
                                        if changed && closed != polyline.closed {
                                            {
                                                let new_geometry = Geometry::Polyline(
                                                    Polyline::new(polyline.points.clone(), closed),
                                                );
                                                if let Err(error) = self.doc.transact(|tx| {
                                                    tx.update_geometry(ids[0], new_geometry)
                                                }) {
                                                    self.status = format!("修改失败: {error}");
                                                }
                                            }
                                        }
                                        ui.add_space(2.0);
                                    });
                                }
                                Geometry::Text(text) => {
                                    value_row(ui, "内容", |ui| {
                                        let was_editing = self
                                            .text_edit
                                            .as_ref()
                                            .is_some_and(|(id, _)| *id == ids[0]);
                                        let mut buffer = self
                                            .text_edit
                                            .take()
                                            .filter(|(id, _)| *id == ids[0])
                                            .map(|(_, b)| b)
                                            .unwrap_or_else(|| text.content.clone());
                                        let response = ui.add(
                                            egui::TextEdit::multiline(&mut buffer)
                                                .desired_rows(3)
                                                .frame(false)
                                                .desired_width(ui.available_width())
                                                .font(FontId::monospace(11.0))
                                                .text_color(crate::settings::text_primary()),
                                        );
                                        let ctrl = ui.input(|i| i.modifiers.command);
                                        let enter = response.has_focus()
                                            && ctrl
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let escape = response.has_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Escape));
                                        if escape {
                                        } else if enter || (was_editing && response.lost_focus()) {
                                            let new_content = buffer.trim().to_string();
                                            if !new_content.is_empty()
                                                && new_content != text.content
                                            {
                                                let new_geometry = Geometry::Text(Text::new(
                                                    text.position,
                                                    text.height,
                                                    new_content,
                                                ));
                                                if let Err(error) = self.doc.transact(|tx| {
                                                    tx.update_geometry(ids[0], new_geometry)
                                                }) {
                                                    self.status = format!("编辑文字失败: {error}");
                                                }
                                            }
                                        } else if response.has_focus() {
                                            self.text_edit = Some((ids[0], buffer));
                                        }
                                    });
                                    value_row(ui, "字高", |ui| {
                                        let mut height = text.height;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut height)
                                                    .speed(0.1)
                                                    .range(0.01..=1.0e9),
                                            )
                                            .changed()
                                        {
                                            let new_geometry = Geometry::Text(Text::new(
                                                text.position,
                                                height,
                                                text.content.clone(),
                                            ));
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], new_geometry)
                                            }) {
                                                self.status = format!("修改字高失败: {error}");
                                            }
                                        }
                                    });
                                    plain_mono_row(
                                        ui,
                                        "位置 X",
                                        &format!("{:.3}", text.position.x),
                                    );
                                    plain_mono_row(
                                        ui,
                                        "位置 Y",
                                        &format!("{:.3}", text.position.y),
                                    );
                                }
                                Geometry::Block(block_ref) => {
                                    let (name, definitions) = self
                                        .doc
                                        .block_by_uuid(block_ref.block)
                                        .map(|b| (b.name().to_string(), b.attributes().to_vec()))
                                        .unwrap_or_else(|| ("未知块".to_string(), Vec::new()));
                                    plain_row(ui, "块名", &name);
                                    let pos = block_ref.insertion_point();
                                    plain_mono_row(ui, "插入 X", &format!("{:.3}", pos.x));
                                    plain_mono_row(ui, "插入 Y", &format!("{:.3}", pos.y));
                                    ui.horizontal(|ui| {
                                        if ui
                                            .small_button("编辑属性定义…")
                                            .on_hover_text("添加/编辑块属性定义（ATTDEF）")
                                            .clicked()
                                        {
                                            self.block_attr_dialog =
                                                Some(BlockAttributeDialogState {
                                                    block: block_ref.block,
                                                    block_name: name.clone(),
                                                    attrs: definitions
                                                        .iter()
                                                        .map(|attr| BlockAttributeDraft {
                                                            tag: attr.tag.clone(),
                                                            prompt: attr.prompt.clone(),
                                                            default_value: attr
                                                                .default_value
                                                                .clone(),
                                                            x: attr.position.x,
                                                            y: attr.position.y,
                                                            height: attr.height,
                                                            visible: attr.visible,
                                                        })
                                                        .collect(),
                                                    error: None,
                                                });
                                        }
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} 个属性",
                                                definitions.len()
                                            ))
                                            .size(10.0)
                                            .color(crate::settings::text_dim()),
                                        );
                                    });
                                    if !definitions.is_empty() {
                                        ui.label(
                                            egui::RichText::new("块属性值（ATTRIB）")
                                                .size(10.5)
                                                .color(crate::settings::text_dim()),
                                        );
                                    }
                                    for attribute in &definitions {
                                        let tag = attribute.tag.clone();
                                        let current_value = block_ref
                                            .attribute_value(&tag)
                                            .unwrap_or(&attribute.default_value)
                                            .to_string();
                                        let label = if attribute.prompt.trim().is_empty() {
                                            tag.clone()
                                        } else {
                                            format!("{} ({})", attribute.prompt.trim(), tag)
                                        };
                                        value_row(ui, &label, |ui| {
                                            let matches_edit =
                                                |edit: &Option<(EntityId, String, String)>| {
                                                    edit.as_ref().is_some_and(
                                                        |(id, edit_tag, _)| {
                                                            *id == ids[0] && edit_tag == &tag
                                                        },
                                                    )
                                                };
                                            let was_editing = matches_edit(&self.block_attr_edit);
                                            let mut buffer = self
                                                .block_attr_edit
                                                .take()
                                                .filter(|(id, edit_tag, _)| {
                                                    *id == ids[0] && edit_tag == &tag
                                                })
                                                .map(|(_, _, b)| b)
                                                .unwrap_or_else(|| current_value.clone());
                                            let response = ui.add(
                                                egui::TextEdit::singleline(&mut buffer)
                                                    .frame(false)
                                                    .desired_width(ui.available_width())
                                                    .font(FontId::monospace(11.0))
                                                    .text_color(crate::settings::text_primary()),
                                            );
                                            let enter = response.has_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            let escape = response.has_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Escape));
                                            if escape {
                                            } else if enter
                                                || (was_editing && response.lost_focus())
                                            {
                                                if buffer != current_value {
                                                    if let Err(error) = self.doc.transact(|tx| {
                                                        tx.set_block_attribute_value(
                                                            ids[0],
                                                            &tag,
                                                            buffer.clone(),
                                                        )
                                                    }) {
                                                        self.status =
                                                            format!("修改块属性失败: {error}");
                                                    }
                                                }
                                            } else if response.has_focus() {
                                                self.block_attr_edit =
                                                    Some((ids[0], tag.clone(), buffer));
                                            }
                                        });
                                    }
                                    if !block_ref.attributes.is_empty()
                                        && ui.small_button("清除属性覆盖值").clicked()
                                    {
                                        if let Err(error) = self.doc.transact(|tx| {
                                            tx.update_geometry(
                                                ids[0],
                                                Geometry::Block(BlockRef {
                                                    block: block_ref.block,
                                                    transform: block_ref.transform,
                                                    attributes: Vec::new(),
                                                }),
                                            )
                                        }) {
                                            self.status = format!("清除块属性失败: {error}");
                                        }
                                    }
                                }
                                Geometry::Point(point) => {
                                    plain_mono_row(ui, "X", &format!("{:.3}", point.x));
                                    plain_mono_row(ui, "Y", &format!("{:.3}", point.y));
                                }
                                Geometry::Ellipse(ellipse) => {
                                    plain_mono_row(
                                        ui,
                                        "中心 X",
                                        &format!("{:.3}", ellipse.center().x),
                                    );
                                    plain_mono_row(
                                        ui,
                                        "中心 Y",
                                        &format!("{:.3}", ellipse.center().y),
                                    );
                                    plain_hi_row(ui, "半轴 X", &self.format_length(ellipse.rx()));
                                    plain_hi_row(ui, "半轴 Y", &self.format_length(ellipse.ry()));
                                    plain_mono_row(
                                        ui,
                                        "旋转角",
                                        &format!("{:.2}°", ellipse.rotation().to_degrees()),
                                    );
                                }
                                Geometry::Spline(spline) => {
                                    plain_mono_row(
                                        ui,
                                        "拟合点数",
                                        &spline.points.len().to_string(),
                                    );
                                    value_row(ui, "闭合", |ui| {
                                        let mut closed = spline.closed;
                                        let changed =
                                            ui.selectable_value(&mut closed, true, "是").clicked()
                                                || ui
                                                    .selectable_value(&mut closed, false, "否")
                                                    .clicked();
                                        if changed && closed != spline.closed {
                                            let new_geometry =
                                                Geometry::Spline(cad_core::Spline::new(
                                                    spline.points.clone(),
                                                    closed,
                                                ));
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], new_geometry)
                                            }) {
                                                self.status = format!("修改失败: {error}");
                                            }
                                        }
                                        ui.add_space(2.0);
                                    });
                                }
                                Geometry::Leader(leader) => {
                                    value_row(ui, "内容", |ui| {
                                        let was_editing = self
                                            .text_edit
                                            .as_ref()
                                            .is_some_and(|(id, _)| *id == ids[0]);
                                        let mut buffer = self
                                            .text_edit
                                            .take()
                                            .filter(|(id, _)| *id == ids[0])
                                            .map(|(_, b)| b)
                                            .unwrap_or_else(|| leader.text.clone());
                                        let response = ui.add(
                                            egui::TextEdit::singleline(&mut buffer)
                                                .frame(false)
                                                .desired_width(ui.available_width())
                                                .font(FontId::monospace(11.0))
                                                .text_color(crate::settings::text_primary()),
                                        );
                                        let enter = response.has_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                        let escape = response.has_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Escape));
                                        if escape {
                                        } else if enter || (was_editing && response.lost_focus()) {
                                            let new_content = buffer.trim().to_string();
                                            if !new_content.is_empty() && new_content != leader.text
                                            {
                                                let new_geometry =
                                                    Geometry::Leader(cad_core::Leader::new(
                                                        leader.points.clone(),
                                                        new_content,
                                                        leader.text_height,
                                                    ));
                                                if let Err(error) = self.doc.transact(|tx| {
                                                    tx.update_geometry(ids[0], new_geometry)
                                                }) {
                                                    self.status =
                                                        format!("编辑引线文字失败: {error}");
                                                }
                                            }
                                        } else if response.has_focus() {
                                            self.text_edit = Some((ids[0], buffer));
                                        }
                                    });
                                    value_row(ui, "字高", |ui| {
                                        let mut height = leader.text_height;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut height)
                                                    .speed(0.1)
                                                    .range(0.01..=1.0e9),
                                            )
                                            .changed()
                                        {
                                            let new_geometry =
                                                Geometry::Leader(cad_core::Leader::new(
                                                    leader.points.clone(),
                                                    leader.text.clone(),
                                                    height,
                                                ));
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], new_geometry)
                                            }) {
                                                self.status = format!("修改字高失败: {error}");
                                            }
                                        }
                                    });
                                    plain_mono_row(ui, "折点数", &leader.points.len().to_string());
                                }
                                Geometry::Table(table) => {
                                    plain_row(
                                        ui,
                                        "行数 / 列数",
                                        &format!("{} × {}", table.rows, table.cols),
                                    );
                                    plain_hi_row(ui, "行高", &self.format_length(table.row_height));
                                    plain_hi_row(ui, "列宽", &self.format_length(table.col_width));
                                    plain_hi_row(
                                        ui,
                                        "字高",
                                        &self.format_length(table.text_height),
                                    );
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 22.0],
                                            egui::Button::new("编辑表格…"),
                                        )
                                        .clicked()
                                    {
                                        self.open_table_edit_dialog(ids[0]);
                                    }
                                }
                                Geometry::Hatch(hatch) => {
                                    let pattern_label = |name: &str| -> &'static str {
                                        match name.to_ascii_uppercase().as_str() {
                                            "" => "传统平行线/交叉线",
                                            "ANSI31" => "ANSI31 斜线",
                                            "ANSI32" => "ANSI32 双线",
                                            "ANSI33" => "ANSI33 交叉斜线",
                                            "ANSI37" => "ANSI37 交叉网格",
                                            "ANSI38" => "ANSI38 三线网",
                                            "CROSS" => "CROSS 十字",
                                            "NET" => "NET 密网",
                                            "HONEYCOMB" | "HEX" => "HONEYCOMB 蜂窝",
                                            "TRIPLE" => "TRIPLE 三向网",
                                            "DIAGONAL" => "DIAGONAL 对角线",
                                            "HORIZONTAL" => "HORIZONTAL 水平线",
                                            "VERTICAL" => "VERTICAL 竖直线",
                                            _ => "自定义图案",
                                        }
                                    };
                                    value_row(ui, "图案", |ui| {
                                        let current = hatch.pattern.clone();
                                        egui::ComboBox::from_id_salt("hatch_pattern_combo")
                                            .selected_text(pattern_label(&current))
                                            .width(140.0)
                                            .show_ui(ui, |ui| {
                                                for (name, label) in [
                                                    ("", "传统平行线/交叉线"),
                                                    ("ANSI31", "ANSI31 斜线"),
                                                    ("ANSI32", "ANSI32 双线"),
                                                    ("ANSI33", "ANSI33 交叉斜线"),
                                                    ("ANSI37", "ANSI37 交叉网格"),
                                                    ("ANSI38", "ANSI38 三线网"),
                                                    ("CROSS", "CROSS 十字"),
                                                    ("NET", "NET 密网"),
                                                    ("HONEYCOMB", "HONEYCOMB 蜂窝"),
                                                    ("TRIPLE", "TRIPLE 三向网"),
                                                    ("DIAGONAL", "DIAGONAL 对角线"),
                                                    ("HORIZONTAL", "HORIZONTAL 水平线"),
                                                    ("VERTICAL", "VERTICAL 竖直线"),
                                                ] {
                                                    let selected =
                                                        current.eq_ignore_ascii_case(name);
                                                    if ui
                                                        .selectable_label(selected, label)
                                                        .clicked()
                                                        && !selected
                                                    {
                                                        let mut next = hatch.clone();
                                                        next.pattern = name.to_string();
                                                        // 命名图案使用标准方向，角度归零；传统模式保留原角度
                                                        if !name.is_empty() {
                                                            next.angle = 0.0;
                                                        }
                                                        if let Err(error) =
                                                            self.doc.transact(|tx| {
                                                                tx.update_geometry(
                                                                    ids[0],
                                                                    Geometry::Hatch(next),
                                                                )
                                                            })
                                                        {
                                                            self.status =
                                                                format!("修改填充失败: {error}");
                                                        }
                                                    }
                                                }
                                            });
                                    });
                                    value_row(ui, "角度(°)", |ui| {
                                        let mut deg = hatch.angle.to_degrees();
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut deg)
                                                    .speed(1.0)
                                                    .range(-360.0..=360.0),
                                            )
                                            .changed()
                                        {
                                            let mut next = hatch.clone();
                                            next.angle = deg.to_radians();
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], Geometry::Hatch(next))
                                            }) {
                                                self.status = format!("修改填充失败: {error}");
                                            }
                                        }
                                    });
                                    value_row(ui, "间距", |ui| {
                                        let mut spacing = hatch.spacing;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut spacing)
                                                    .speed(0.1)
                                                    .range(0.0001..=1.0e9),
                                            )
                                            .changed()
                                        {
                                            let mut next = hatch.clone();
                                            next.spacing = spacing;
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], Geometry::Hatch(next))
                                            }) {
                                                self.status = format!("修改填充失败: {error}");
                                            }
                                        }
                                    });
                                    if hatch.pattern.is_empty() {
                                        value_row(ui, "交叉线", |ui| {
                                            let mut double = hatch.double;
                                            if ui.checkbox(&mut double, "").changed() {
                                                let mut next = hatch.clone();
                                                next.double = double;
                                                if let Err(error) = self.doc.transact(|tx| {
                                                    tx.update_geometry(
                                                        ids[0],
                                                        Geometry::Hatch(next),
                                                    )
                                                }) {
                                                    self.status = format!("修改填充失败: {error}");
                                                }
                                            }
                                        });
                                    }
                                    value_row(ui, "孤岛模式", |ui| {
                                        let current = hatch.island_mode;
                                        egui::ComboBox::from_id_salt("hatch_island_mode")
                                            .selected_text(current.label())
                                            .width(160.0)
                                            .show_ui(ui, |ui| {
                                                for mode in cad_core::IslandMode::ALL {
                                                    if ui
                                                        .selectable_label(
                                                            current == mode,
                                                            mode.label(),
                                                        )
                                                        .clicked()
                                                        && current != mode
                                                    {
                                                        let mut next = hatch.clone();
                                                        next.island_mode = mode;
                                                        if let Err(error) =
                                                            self.doc.transact(|tx| {
                                                                tx.update_geometry(
                                                                    ids[0],
                                                                    Geometry::Hatch(next),
                                                                )
                                                            })
                                                        {
                                                            self.status =
                                                                format!("修改填充失败: {error}");
                                                        }
                                                    }
                                                }
                                            });
                                    });
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "检测到 {} 个内部孤岛边界（新建填充时自动识别）",
                                            hatch.islands.len()
                                        ))
                                        .size(9.5)
                                        .color(crate::settings::text_dim()),
                                    );
                                }
                                Geometry::Image(image) => {
                                    let short_path = image
                                        .path
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .unwrap_or(&image.path);
                                    plain_row(ui, "文件", short_path);
                                    if !std::path::Path::new(&image.path).exists() {
                                        ui.label(
                                            egui::RichText::new(if image.is_pdf_underlay() {
                                                "底图文件缺失或无法访问"
                                            } else {
                                                "图像文件缺失或无法访问"
                                            })
                                            .size(10.0)
                                            .color(crate::settings::warn_color()),
                                        );
                                    }
                                    if image.is_pdf_underlay() {
                                        plain_row(ui, "类型", "PDF 底图");
                                        let pdf_page = image.pdf_page_index();
                                        if cad_render::pdf_underlay_pending(&image.path, pdf_page) {
                                            ui.label(
                                                egui::RichText::new("正在后台渲染 PDF 页面…")
                                                    .size(10.0)
                                                    .color(crate::settings::text_dim()),
                                            );
                                        } else if cad_render::pdf_underlay_failed(
                                            &image.path,
                                            pdf_page,
                                        ) {
                                            ui.label(
                                                egui::RichText::new(
                                                    "PDF 页面渲染失败（可能损坏、加密或页码无效）",
                                                )
                                                .size(10.0)
                                                .color(crate::settings::warn_color()),
                                            );
                                        }
                                        let page_count = cad_render::pdf_page_info(
                                            &image.path,
                                            image.pdf_page_index(),
                                        )
                                        .map(|info| info.page_count)
                                        .unwrap_or(0);
                                        value_row(ui, "页码", |ui| {
                                            let mut page_no = image.pdf_page_index() as i64 + 1;
                                            let max_page = page_count.max(1) as i64;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut page_no)
                                                        .speed(0.25)
                                                        .range(1..=max_page),
                                                )
                                                .changed()
                                            {
                                                let mut next = image.clone();
                                                next.pdf_page = Some((page_no.max(1) - 1) as u32);
                                                if let Err(error) = self.doc.transact(|tx| {
                                                    tx.update_geometry(
                                                        ids[0],
                                                        Geometry::Image(next),
                                                    )
                                                }) {
                                                    self.status =
                                                        format!("修改 PDF 页码失败: {error}");
                                                }
                                            }
                                        });
                                    }
                                    value_row(ui, "宽度", |ui| {
                                        let mut width = image.width;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut width)
                                                    .speed(0.5)
                                                    .range(0.001..=1.0e9),
                                            )
                                            .changed()
                                        {
                                            let mut next = image.clone();
                                            next.width = width;
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], Geometry::Image(next))
                                            }) {
                                                self.status = format!("修改图像失败: {error}");
                                            }
                                        }
                                    });
                                    value_row(ui, "高度", |ui| {
                                        let mut height = image.height;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut height)
                                                    .speed(0.5)
                                                    .range(0.001..=1.0e9),
                                            )
                                            .changed()
                                        {
                                            let mut next = image.clone();
                                            next.height = height;
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], Geometry::Image(next))
                                            }) {
                                                self.status = format!("修改图像失败: {error}");
                                            }
                                        }
                                    });
                                    value_row(ui, "不透明度", |ui| {
                                        let mut opacity = image.opacity;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut opacity)
                                                    .speed(0.02)
                                                    .range(0.0..=1.0),
                                            )
                                            .changed()
                                        {
                                            let mut next = image.clone();
                                            next.opacity = opacity;
                                            if let Err(error) = self.doc.transact(|tx| {
                                                tx.update_geometry(ids[0], Geometry::Image(next))
                                            }) {
                                                self.status = format!("修改图像失败: {error}");
                                            }
                                        }
                                    });
                                }
                                Geometry::Dimension(dimension) => {
                                    let kind_name = match dimension.kind {
                                        DimensionKind::Linear {
                                            axis: LinearAxis::Horizontal,
                                            ..
                                        } => "线性（水平）",
                                        DimensionKind::Linear {
                                            axis: LinearAxis::Vertical,
                                            ..
                                        } => "线性（垂直）",
                                        DimensionKind::Linear {
                                            axis: LinearAxis::Aligned,
                                            ..
                                        } => "对齐",
                                        DimensionKind::Angular { .. } => "角度",
                                        DimensionKind::Radial { .. } => "半径",
                                        DimensionKind::Diameter { .. } => "直径",
                                        DimensionKind::ArcLength { .. } => "弧长",
                                        DimensionKind::Ordinate { .. } => "坐标",
                                    };
                                    plain_row(ui, "类型", kind_name);
                                    plain_hi_row(ui, "测量值", &dimension.label());
                                }
                            }
                        }
                    });
            }
        }

        // ---- 标注样式（仅单个标注） ----
        if let Some(Geometry::Dimension(dimension)) = single.as_ref().map(|e| e.geometry()) {
            prop_section_header(ui, &mut self.prop_open[2], "标注样式");
            if self.prop_open[2] {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(11, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let style_name = self
                            .doc
                            .dimension_styles()
                            .iter()
                            .find(|entry| entry.style == dimension.style)
                            .map(|entry| entry.name.clone())
                            .unwrap_or_else(|| "自定义".to_string());
                        plain_row(ui, "样式", &style_name);
                        if !dimension.associations.is_empty() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "关联标注（{} 个锚点）",
                                        dimension.associations.len()
                                    ))
                                    .size(10.5),
                                );
                                if ui.small_button("取消关联").clicked() {
                                    if let Err(error) = self.doc.transact(|tx| {
                                        tx.set_dimension_associations(ids[0], Vec::new())
                                    }) {
                                        self.status = format!("取消关联失败: {error}");
                                    }
                                }
                            });
                        }
                        value_row(ui, "精度", |ui| {
                            let mut decimals = dimension.style.decimal_places;
                            if ui
                                .add(egui::DragValue::new(&mut decimals).speed(0.05).range(0..=6))
                                .changed()
                            {
                                let mut style = dimension.style;
                                style.decimal_places = decimals;
                                let new_geometry = Geometry::Dimension(Dimension {
                                    kind: dimension.kind,
                                    style,
                                    associations: dimension.associations.clone(),
                                });
                                if let Err(error) = self
                                    .doc
                                    .transact(|tx| tx.update_geometry(ids[0], new_geometry))
                                {
                                    self.status = format!("修改标注样式失败: {error}");
                                }
                            }
                        });
                        value_row(ui, "文字高", |ui| {
                            let mut height = dimension.style.text_height;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut height)
                                        .speed(0.2)
                                        .range(0.01..=1.0e9),
                                )
                                .changed()
                            {
                                let mut style = dimension.style;
                                style.text_height = height;
                                let new_geometry = Geometry::Dimension(Dimension {
                                    kind: dimension.kind,
                                    style,
                                    associations: dimension.associations.clone(),
                                });
                                if let Err(error) = self
                                    .doc
                                    .transact(|tx| tx.update_geometry(ids[0], new_geometry))
                                {
                                    self.status = format!("修改标注样式失败: {error}");
                                }
                            }
                        });
                        value_row(ui, "箭头", |ui| {
                            let mut arrow = dimension.style.arrow_size;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut arrow)
                                        .speed(0.2)
                                        .range(0.0..=1.0e9),
                                )
                                .changed()
                            {
                                let mut style = dimension.style;
                                style.arrow_size = arrow;
                                let new_geometry = Geometry::Dimension(Dimension {
                                    kind: dimension.kind,
                                    style,
                                    associations: dimension.associations.clone(),
                                });
                                if let Err(error) = self
                                    .doc
                                    .transact(|tx| tx.update_geometry(ids[0], new_geometry))
                                {
                                    self.status = format!("修改标注样式失败: {error}");
                                }
                            }
                        });
                    });
            }
        } else if !matches!(
            single.as_ref().map(|entity| entity.geometry()),
            Some(Geometry::Text(_) | Geometry::Leader(_))
        ) {
            self.text_edit = None;
        }
        if !matches!(
            single.as_ref().map(|entity| entity.geometry()),
            Some(Geometry::Block(_))
        ) {
            self.block_attr_edit = None;
        }
    }

    // ---------- 底部命令行 + 状态栏 ----------
    pub(crate) fn ui_cmdline(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("cmdline")
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_input())
                    .inner_margin(egui::Margin::symmetric(12, 5)),
            )
            .show(ctx, |ui| {
                let hint = self.prompt_text();
                // 在 TextEdit 处理事件前捕获 Enter：单行输入框会在本帧吞掉 Enter 并提交输入法组合文本
                let cmd_enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.0;
                    ui.label(
                        egui::RichText::new("命令:")
                            .color(crate::settings::accent())
                            .monospace()
                            .strong()
                            .size(11.5),
                    );
                    let reserved = 78.0;
                    let width = (ui.available_width() - reserved).max(120.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.cmd_input)
                            .id(egui::Id::new("cmd_input"))
                            .frame(false)
                            .desired_width(width)
                            .font(FontId::monospace(11.5))
                            .text_color(crate::settings::text_hi())
                            .hint_text(
                                egui::RichText::new(if matches!(self.command, Command::None) {
                                    format!(
                                        "{hint}   （命令：LINE / PLINE / RECTANG / CIRCLE / ARC / TEXT / DIMLINEAR / DIMRADIUS / MOVE / COPY / ROTATE / SCALE / MIRROR / OFFSET / TRIM / EXTEND / MATCHPROP / BLOCK / INSERT / EXPLODE / MEASURE / UNDO / SAVE …）"
                                    )
                                } else {
                                    format!(
                                        "{hint}   （可直接输入坐标：x,y、@dx,dy、距离<角度 或数值，回车确认）"
                                    )
                                })
                                .color(crate::settings::text_dim())
                                .font(FontId::monospace(11.0)),
                            ),
                    );
                    let (enter_now, up, down, esc) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::Enter),
                            i.key_pressed(egui::Key::ArrowUp),
                            i.key_pressed(egui::Key::ArrowDown),
                            i.key_pressed(egui::Key::Escape),
                        )
                    });
                    let enter_key = enter_now || cmd_enter_pressed;
                    let cmd_active = response.has_focus() || (response.lost_focus() && enter_key);
                    if cmd_active {
                        let enter = enter_key;
                        if enter {
                            let raw = std::mem::take(&mut self.cmd_input);
                            self.submit_command_input(ctx, &raw);
                            response.request_focus();
                        } else if up && !self.cmd_history.is_empty() {
                            let next = match self.cmd_history_index {
                                None => 0,
                                Some(i) => (i + 1).min(self.cmd_history.len() - 1),
                            };
                            self.cmd_history_index = Some(next);
                            self.cmd_input = self.cmd_history[next].clone();
                        } else if down {
                            match self.cmd_history_index {
                                Some(i) if i > 0 => {
                                    let next = i - 1;
                                    self.cmd_history_index = Some(next);
                                    self.cmd_input = self.cmd_history[next].clone();
                                }
                                _ => {
                                    self.cmd_history_index = None;
                                    self.cmd_input.clear();
                                }
                            }
                        } else if esc {
                            self.cmd_input.clear();
                            self.cmd_history_index = None;
                            self.status = "已取消".to_string();
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(
                            egui::RichText::new(format!("历史 {} 条", self.cmd_history.len()))
                                .size(10.5)
                                .color(crate::settings::text_dim())
                                .monospace(),
                        );
                    });
                });
            });
    }

    pub(crate) fn ui_statusbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(crate::settings::bg_chrome())
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // 状态信息
                    let msg = if self.status.is_empty() {
                        "就绪".to_string()
                    } else {
                        self.status.clone()
                    };
                    let is_problem = self.status.contains("失败")
                        || self.status.contains("无效")
                        || self.status.contains("没有")
                        || self.status.contains("请先");
                    status_message_cell(ui, &msg, is_problem);
                    // 坐标
                    if crate::settings::show_status_coords() {
                        let (x, y) = self.cursor_world.map(|p| (p.x, p.y)).unwrap_or((0.0, 0.0));
                        let units = self.doc.units();
                        let decimals = units.decimals as usize;
                        let coord_text = format!(
                            "{:.*}, {:.*}, {:.*}",
                            decimals,
                            units.unit.from_millimeters(x),
                            decimals,
                            units.unit.from_millimeters(y),
                            decimals,
                            0.0_f64
                        );
                        status_kv_cell(ui, "坐标", &coord_text, true);
                    }
                    // 开关
                    if status_toggle_cell(ui, "正交", Some("F8"), self.ortho_on).clicked() {
                        self.ortho_on = !self.ortho_on;
                        let on = self.ortho_on;
                        self.toast_message(
                            ctx,
                            format!("正交：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    if status_toggle_cell(ui, "栅格", Some("F7"), self.grid_on).clicked() {
                        self.grid_on = !self.grid_on;
                        let on = self.grid_on;
                        self.toast_message(
                            ctx,
                            format!("栅格：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    if status_toggle_cell(ui, "捕捉", Some("F9"), self.grid_snap_on).clicked() {
                        self.grid_snap_on = !self.grid_snap_on;
                        let on = self.grid_snap_on;
                        self.toast_message(
                            ctx,
                            format!("栅格捕捉：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    if status_toggle_cell(ui, "对象捕捉", Some("F3"), self.snap_enabled).clicked()
                    {
                        self.snap_enabled = !self.snap_enabled;
                        let on = self.snap_enabled;
                        self.toast_message(
                            ctx,
                            format!("对象捕捉：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    if status_toggle_cell(ui, "极轴", Some("F10"), self.polar_on).clicked() {
                        self.polar_on = !self.polar_on;
                        let on = self.polar_on;
                        self.toast_message(
                            ctx,
                            format!("极轴追踪：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    if status_toggle_cell(ui, "动态输入", None, self.dyn_input_on).clicked() {
                        self.dyn_input_on = !self.dyn_input_on;
                        let on = self.dyn_input_on;
                        if !on {
                            self.dyn_input_editing = false;
                            self.dyn_input_buf.clear();
                            self.dyn_input_anchor = None;
                        }
                        self.toast_message(
                            ctx,
                            format!("动态输入：{}", if on { "开启" } else { "关闭" }),
                        );
                    }
                    // 占位空白
                    let used = ui.min_rect().width();
                    let total = ui.max_rect().width();
                    let _ = used;
                    let _ = total;
                    let unit_label = self.unit_label();
                    let grid_step = cad_render::grid::nice_grid_step(
                        cad_render::grid::TARGET_GRID_SPACING_PX,
                        self.camera.zoom,
                    );
                    let grid_text = self.format_number(grid_step);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        status_text_cell(ui, unit_label, None, false);
                        status_kv_cell(ui, "栅格", &grid_text, false);
                        status_kv_cell(
                            ui,
                            "缩放",
                            &format!("{:.0}%", self.camera.zoom * 100.0),
                            false,
                        );
                    });
                });
            });
    }

    // ---------- Toast 与取色浮窗 ----------

    /// 唤起系统打印对话框并直接打印当前文档（与预览共用页面设置）。
    fn print_document_dialog(&mut self, ctx: &egui::Context) {
        match crate::print::print_document(&self.doc, &self.print_setup) {
            Ok(crate::print::PrintOutcome::Printed) => {
                self.status = "打印任务已发送到打印机".to_string();
                self.toast_message(ctx, "已发送到打印机");
            }
            Ok(crate::print::PrintOutcome::Cancelled) => {
                self.status = "已取消打印".to_string();
            }
            Err(error) => {
                self.status = format!("打印失败: {error}");
                self.toast_message(ctx, format!("打印失败：{error}"));
            }
        }
    }

    // ---------- 全局设置 ----------
    pub(crate) fn ui_settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.options_dialog {
            return;
        }
        let mut st = crate::settings::get();
        let mut changed = false;
        let mut reset = false;
        let mut close = false;
        let mut open = true;
        let mut mcp_toggle_changed = false;
        let mut mcp_restart = false;
        let pages = [
            "外观",
            "画布",
            "绘图辅助",
            "打印",
            "行为",
            "AI 助手",
            "MCP 服务",
        ];
        self.settings_page = self.settings_page.min(pages.len() - 1);
        let body_h = 440.0_f32;
        egui::Window::new("全局设置")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(900.0);
                let mut nav_sep_rect: Option<Rect> = None;
                let top_out = ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(128.0);
                        ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
                        ui.add_space(4.0);
                        for (idx, label) in pages.iter().enumerate() {
                            let selected = self.settings_page == idx;
                            if ui
                                .add_sized(
                                    vec2(120.0, 32.0),
                                    egui::Button::selectable(
                                        selected,
                                        egui::RichText::new(*label).size(13.0),
                                    ),
                                )
                                .clicked()
                            {
                                self.settings_page = idx;
                            }
                        }
                    });
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(11.0, 24.0), egui::Sense::hover());
                    nav_sep_rect = Some(sep_rect);
                    ui.vertical(|ui| {
                        ui.set_width(720.0);
                        egui::ScrollArea::vertical()
                            .id_salt("settings_scroll")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                match self.settings_page {
                                    0 => {
                                        settings_header(ui, "主题与配色");
                                        ui.horizontal(|ui| {
                                            ui.label("主题模式");
                                            ui.add_space(12.0);
                                            for mode in crate::settings::ThemeMode::ALL {
                                                if ui
                                                    .selectable_label(
                                                        st.theme == mode,
                                                        mode.label(),
                                                    )
                                                    .clicked()
                                                    && st.theme != mode
                                                {
                                                    st.theme = mode;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("强调色");
                                            ui.add_space(12.0);
                                            for accent in crate::settings::AccentChoice::ALL {
                                                let (r, g, b) = accent.rgb();
                                                let color = Color32::from_rgb(r, g, b);
                                                let selected = st.accent == accent;
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        egui::RichText::new(format!(
                                                            "● {}",
                                                            accent.label()
                                                        ))
                                                        .color(color),
                                                    )
                                                    .clicked()
                                                    && !selected
                                                {
                                                    st.accent = accent;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        ui.separator();
                                        settings_header(ui, "界面布局");
                                        ui.horizontal(|ui| {
                                            ui.label("界面密度");
                                            ui.add_space(12.0);
                                            for density in crate::settings::UiDensity::ALL {
                                                if ui
                                                    .selectable_label(
                                                        st.density == density,
                                                        density.label(),
                                                    )
                                                    .clicked()
                                                    && st.density != density
                                                {
                                                    st.density = density;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("界面圆角");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.corner_radius,
                                                        0..=12,
                                                    )
                                                    .suffix(" px"),
                                                )
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("界面缩放");
                                            ui.add_space(12.0);
                                            const SCALES: [f32; 6] =
                                                [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];
                                            for scale in SCALES {
                                                let selected = (st.ui_scale - scale).abs() < 0.005;
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        format!("{:.0}%", scale * 100.0),
                                                    )
                                                    .clicked()
                                                    && !selected
                                                {
                                                    st.ui_scale = scale;
                                                    changed = true;
                                                }
                                            }
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "当前 {:.0}%",
                                                    st.ui_scale * 100.0
                                                ))
                                                .size(10.5)
                                                .color(crate::settings::text_muted()),
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("基础字号");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.font_size,
                                                        11.0..=16.0,
                                                    )
                                                    .step_by(0.5)
                                                    .suffix(" px"),
                                                )
                                                .changed();
                                        });
                                        ui.separator();
                                        settings_header(ui, "界面细节");
                                        changed |= ui
                                            .checkbox(&mut st.animations, "启用界面动画")
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_ribbon_captions,
                                                "工具按钮下方显示文字标签",
                                            )
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("工具提示延迟");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.tooltip_delay,
                                                        0.0..=2.0,
                                                    )
                                                    .step_by(0.05)
                                                    .suffix(" 秒"),
                                                )
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("工具按钮图标大小");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.ribbon_icon_size,
                                                        12.0..=24.0,
                                                    )
                                                    .step_by(1.0)
                                                    .suffix(" px"),
                                                )
                                                .changed();
                                        });
                                        ui.separator();
                                        settings_header(ui, "窗口与导航");
                                        changed |= ui
                                            .checkbox(&mut st.show_logo, "显示标题栏徽标与名称")
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_version,
                                                "标题栏名称后显示版本号",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_nav_menus,
                                                "顶部标签栏右侧显示 编辑 / 工具 / 帮助 菜单",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_ribbon, "显示顶部工具栏")
                                            .changed();
                                    }
                                    1 => {
                                        settings_header(ui, "画布背景");
                                        ui.horizontal_wrapped(|ui| {
                                            for preset in crate::settings::CanvasPreset::ALL {
                                                let (r, g, b) = preset.rgb();
                                                let color = Color32::from_rgb(r, g, b);
                                                let selected = st.canvas_bg == preset;
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        egui::RichText::new(format!(
                                                            "■ {}",
                                                            preset.label()
                                                        ))
                                                        .color(color),
                                                    )
                                                    .clicked()
                                                    && !selected
                                                {
                                                    st.canvas_bg = preset;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        ui.add_space(6.0);
                                        let (r, g, b) = st.canvas_bg.rgb();
                                        let (preview_rect, _) = ui.allocate_exact_size(
                                            vec2(280.0, 54.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            preview_rect,
                                            3,
                                            Color32::from_rgb(r, g, b),
                                        );
                                        ui.painter().rect_stroke(
                                            preview_rect,
                                            3,
                                            Stroke::new(1.0_f32, crate::settings::border()),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            preview_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            st.canvas_bg.label(),
                                            FontId::proportional(11.0),
                                            crate::settings::text_muted(),
                                        );
                                        ui.separator();
                                        settings_header(ui, "画布叠加层");
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_coord_hud,
                                                "显示坐标读数（画布左上角）",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_axis, "显示轴标（画布左下角）")
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_zoom_buttons,
                                                "显示缩放按钮组（画布右下角）",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_crosshair,
                                                "显示十字光标与拾取框",
                                            )
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("拾取框大小");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.pickbox_size,
                                                        3.0..=12.0,
                                                    )
                                                    .step_by(0.5)
                                                    .suffix(" px"),
                                                )
                                                .changed();
                                        });
                                        changed |= ui
                                            .checkbox(&mut st.show_snap_marker, "显示对象捕捉标记")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_grips, "选中对象时显示夹点")
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_measure_overlay,
                                                "显示测量结果浮层",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_markups, "显示批注标记")
                                            .changed();
                                        let constraints_changed = ui
                                            .checkbox(
                                                &mut self.show_constraints,
                                                "显示几何约束标记",
                                            )
                                            .changed();
                                        changed |= constraints_changed;
                                    }
                                    2 => {
                                        settings_header(ui, "绘图辅助（同时作用于当前会话）");
                                        changed |= ui
                                            .checkbox(&mut self.grid_on, "显示栅格 (F7)")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut self.snap_enabled, "对象捕捉 (F3)")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut self.ortho_on, "正交模式 (F8)")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut self.polar_on, "极轴追踪 (F10)")
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("极轴角度增量");
                                            ui.add_space(12.0);
                                            for angle in crate::settings::PolarAngle::ALL {
                                                if ui
                                                    .selectable_label(
                                                        st.polar_angle == angle,
                                                        angle.label(),
                                                    )
                                                    .clicked()
                                                    && st.polar_angle != angle
                                                {
                                                    st.polar_angle = angle;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        changed |= ui
                                            .checkbox(&mut self.grid_snap_on, "栅格捕捉 (F9)")
                                            .changed();
                                        let dyn_changed = ui
                                            .checkbox(&mut self.dyn_input_on, "动态输入")
                                            .changed();
                                        if dyn_changed && !self.dyn_input_on {
                                            self.dyn_input_editing = false;
                                            self.dyn_input_buf.clear();
                                            self.dyn_input_anchor = None;
                                        }
                                        changed |= dyn_changed;
                                        ui.separator();
                                        settings_header(ui, "对象捕捉类型");
                                        ui.horizontal(|ui| {
                                            changed |= ui
                                                .checkbox(&mut st.snap_endpoint, "端点")
                                                .changed();
                                            changed |= ui
                                                .checkbox(&mut st.snap_midpoint, "中点")
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            changed |=
                                                ui.checkbox(&mut st.snap_center, "圆心").changed();
                                            changed |= ui
                                                .checkbox(&mut st.snap_quadrant, "象限")
                                                .changed();
                                            changed |= ui
                                                .checkbox(&mut st.snap_intersection, "交点")
                                                .changed();
                                        });
                                        ui.separator();
                                        ui.horizontal(|ui| {
                                            ui.label("对象捕捉半径");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::DragValue::new(
                                                        &mut self.snap_tolerance_px,
                                                    )
                                                    .speed(1.0)
                                                    .range(4.0..=40.0)
                                                    .suffix(" px"),
                                                )
                                                .changed();
                                        });
                                    }
                                    3 => {
                                        settings_header(ui, "打印默认值");
                                        ui.horizontal(|ui| {
                                            ui.label("默认纸张");
                                            ui.add_space(12.0);
                                            for (idx, paper) in
                                                crate::print::PaperSize::ALL.iter().enumerate()
                                            {
                                                let selected = st.print_paper == idx;
                                                if ui
                                                    .selectable_label(selected, paper.label())
                                                    .clicked()
                                                    && !selected
                                                {
                                                    st.print_paper = idx;
                                                    self.print_setup.paper = *paper;
                                                    changed = true;
                                                }
                                            }
                                        });
                                        changed |= ui
                                            .checkbox(
                                                &mut self.print_setup.landscape,
                                                "默认横向打印",
                                            )
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("默认页边距");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::DragValue::new(
                                                        &mut self.print_setup.margin_mm,
                                                    )
                                                    .speed(0.5)
                                                    .range(0.0..=40.0)
                                                    .suffix(" mm"),
                                                )
                                                .changed();
                                        });
                                    }
                                    4 => {
                                        settings_header(ui, "界面行为");
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_titlebar_state,
                                                "标题栏显示保存状态与模型空间",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.show_status_coords,
                                                "状态栏显示坐标读数",
                                            )
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_left_rail, "显示左侧图标工具栏")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_layer_panel, "显示图层面板")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_inspector, "显示右侧侧边栏（特性 / AI 助手）")
                                            .changed();
                                        changed |= ui
                                            .checkbox(&mut st.show_statusbar, "显示底部状态栏")
                                            .changed();
                                        changed |= ui
                                            .checkbox(
                                                &mut st.double_click_title_maximize,
                                                "双击标题栏最大化 / 还原窗口",
                                            )
                                            .changed();
                                        ui.separator();
                                        settings_header(ui, "消息提示");
                                        changed |= ui
                                            .checkbox(&mut st.show_toast, "启用屏幕提示消息")
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("提示停留时长");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.toast_duration,
                                                        0.8..=5.0,
                                                    )
                                                    .step_by(0.1)
                                                    .suffix(" 秒"),
                                                )
                                                .changed();
                                        });
                                        ui.separator();
                                        settings_header(ui, "自动保存");
                                        changed |= ui
                                            .checkbox(
                                                &mut st.autosave_enabled,
                                                "启用自动保存",
                                            )
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("自动保存间隔");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.autosave_interval_secs,
                                                        10..=300,
                                                    )
                                                    .suffix(" 秒"),
                                                )
                                                .changed();
                                        });
                                        ui.add_space(2.0);
                                        ui.label(
                                            egui::RichText::new("保存方式")
                                                .size(11.0)
                                                .color(crate::settings::text_muted()),
                                        );
                                        for mode in crate::settings::AutoSaveMode::ALL {
                                            if ui
                                                .radio(
                                                    st.autosave_mode == mode,
                                                    mode.label(),
                                                )
                                                .clicked()
                                                && st.autosave_mode != mode
                                            {
                                                st.autosave_mode = mode;
                                                changed = true;
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new(
                                                "固定目录：定时写入独立命名的恢复副本，不覆盖源文件；\n直接覆盖：有源文件时定时保存直接写入源文件并清除未保存状态，未命名图纸仍写入恢复目录。",
                                            )
                                            .size(10.5)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.add_space(2.0);
                                        ui.horizontal(|ui| {
                                            ui.label("恢复副本目录");
                                            ui.add_space(6.0);
                                            let default_dir =
                                                crate::settings::default_autosave_dir();
                                            changed |= ui
                                                .add(
                                                    egui::TextEdit::singleline(
                                                        &mut st.autosave_dir,
                                                    )
                                                    .desired_width(300.0)
                                                    .hint_text(default_dir.display().to_string()),
                                                )
                                                .changed();
                                            if ui.button("浏览…").clicked() {
                                                if let Some(dir) =
                                                    rfd::FileDialog::new().pick_folder()
                                                {
                                                    st.autosave_dir = dir.display().to_string();
                                                    changed = true;
                                                }
                                            }
                                            if ui
                                                .add_enabled(
                                                    !st.autosave_dir.trim().is_empty(),
                                                    egui::Button::new("默认"),
                                                )
                                                .clicked()
                                            {
                                                st.autosave_dir.clear();
                                                changed = true;
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "默认目录：{}",
                                                crate::settings::default_autosave_dir().display()
                                            ))
                                            .size(10.0)
                                            .color(crate::settings::text_dim()),
                                        );
                                        ui.separator();
                                        settings_header(ui, "文件与缩放");
                                        changed |= ui
                                            .checkbox(
                                                &mut st.backup_on_save,
                                                "覆盖保存前自动备份原文件",
                                            )
                                            .changed();
                                        ui.horizontal(|ui| {
                                            ui.label("滚轮缩放灵敏度");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.wheel_zoom_strength,
                                                        0.3..=2.2,
                                                    )
                                                    .step_by(0.05)
                                                    .suffix(" ×"),
                                                )
                                                .changed();
                                        });
                                        changed |= ui
                                            .checkbox(&mut st.invert_wheel_zoom, "反转滚轮缩放方向")
                                            .changed();
                                        ui.separator();
                                        settings_header(ui, "命令行");
                                        ui.horizontal(|ui| {
                                            ui.label("历史记录上限");
                                            ui.add_space(12.0);
                                            changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut st.cmd_history_limit,
                                                        5..=200,
                                                    )
                                                    .suffix(" 条"),
                                                )
                                                .changed();
                                        });
                                        ui.separator();
                                        settings_header(ui, "关于设置");
                                        ui.label(
                                            egui::RichText::new(
                                                "所有设置即时生效，并自动保存到本机配置文件。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                    }
                                    5 => {
                                        settings_header(ui, "模型接口（OpenAI 兼容）");
                                        ui.label(
                                            egui::RichText::new(
                                                "支持 OpenAI 兼容的 Chat Completions + 工具调用接口，每个模型可单独保存 Base URL、API Key 与模型名称。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.separator();
                                        settings_header(ui, "已添加模型");
                                        ui.label(
                                            egui::RichText::new(
                                                "选择用于 AI 助手的当前模型；可添加多个不同服务商或模型，并在 AI 助手底部下拉框切换。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.add_space(4.0);
                                        let models_snapshot = st.agent_models.clone();
                                        let mut remove_index: Option<usize> = None;
                                        egui::Grid::new("settings_agent_models_grid")
                                            .num_columns(4)
                                            .striped(true)
                                            .spacing([12.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new("当前")
                                                        .size(10.5)
                                                        .color(crate::settings::text_dim()),
                                                );
                                                ui.label(
                                                    egui::RichText::new("模型名称")
                                                        .size(10.5)
                                                        .color(crate::settings::text_dim()),
                                                );
                                                ui.label(
                                                    egui::RichText::new("Base URL")
                                                        .size(10.5)
                                                        .color(crate::settings::text_dim()),
                                                );
                                                ui.label(
                                                    egui::RichText::new("操作")
                                                        .size(10.5)
                                                        .color(crate::settings::text_dim()),
                                                );
                                                ui.end_row();
                                                for (index, entry) in
                                                    models_snapshot.iter().enumerate()
                                                {
                                                    let selected = st.agent_selected == index;
                                                    if ui.radio(selected, "").clicked()
                                                        && !selected
                                                    {
                                                        st.agent_selected = index;
                                                        changed = true;
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(&entry.model)
                                                            .size(11.0)
                                                            .monospace()
                                                            .color(crate::settings::text_primary()),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(ellipsize_middle(
                                                            &entry.base_url,
                                                            30,
                                                        ))
                                                        .size(10.5)
                                                        .monospace()
                                                        .color(crate::settings::text_muted()),
                                                    );
                                                    if icons::icon_button(
                                                        ui,
                                                        vec2(20.0, 20.0),
                                                        Icon::Trash,
                                                        crate::settings::text_dim(),
                                                        Some(crate::settings::panel3()),
                                                    )
                                                    .on_hover_text("删除该模型")
                                                    .clicked()
                                                    {
                                                        remove_index = Some(index);
                                                    }
                                                    ui.end_row();
                                                }
                                            });
                                        if let Some(index) = remove_index {
                                            if index < st.agent_models.len() {
                                                st.agent_models.remove(index);
                                                if st.agent_models.is_empty() {
                                                    st.agent_selected = 0;
                                                } else if st.agent_selected >= st.agent_models.len() {
                                                    st.agent_selected = st.agent_models.len() - 1;
                                                }
                                                changed = true;
                                            }
                                        }
                                        ui.add_space(4.0);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("＋ 添加模型").clicked() {
                                                    let (base_url, api_key) = st
                                                        .agent_models
                                                        .get(st.agent_selected)
                                                        .map(|entry| {
                                                            (
                                                                entry.base_url.clone(),
                                                                entry.api_key.clone(),
                                                            )
                                                        })
                                                        .unwrap_or_else(|| {
                                                            (
                                                                "https://api.openai.com/v1"
                                                                    .to_string(),
                                                                String::new(),
                                                            )
                                                        });
                                                    self.agent_add_model_dialog =
                                                        Some(crate::settings::AgentAddModelState {
                                                            base_url,
                                                            api_key,
                                                            model_name: String::new(),
                                                        });
                                                    self.fetched_models.clear();
                                                    self.model_fetch_error = None;
                                                }
                                            },
                                        );
                                        ui.separator();
                                        settings_header(ui, "使用说明");
                                        ui.label(
                                            egui::RichText::new(
                                                "· 点击最右侧纵向图标栏中的 AI 图标或按 Ctrl+Shift+A 在特性与 AI 助手之间切换；
· API Key 仅保存在本机设置文件中，请勿同步或分享该配置文件；
· 在「已添加模型」中点击「＋ 添加模型」，可填写 Base URL、API Key 并手动输入或查询模型；
· 云端模型会收到图纸摘要与工具结果，敏感图纸建议使用本地模型；
· 删除实体、删除图层、清空图纸等危险操作执行前会弹出确认。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                    }
                                    _ => {
                                        settings_header(ui, "HTTP MCP 服务");
                                        ui.label(
                                            egui::RichText::new(
                                                "RustCAD 内置的 MCP 服务：启用后在后台自动启动同目录的 cad-mcp 程序，退出 RustCAD 时自动结束，无需单独打开第二个程序。MCP 工具调用会实时作用于当前窗口的图纸并立即刷新画布（可撤销/重做）。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                "服务默认仅监听本机 127.0.0.1；所有 /mcp 请求必须携带请求头 Authorization: Bearer <Token>。MCP 工具接口版本 v1.0（30 个工具，/health 返回 toolset_version）。",
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if ui
                                                .checkbox(&mut st.mcp_enabled, "启用 MCP 服务")
                                                .changed()
                                            {
                                                changed = true;
                                                mcp_toggle_changed = true;
                                            }
                                            ui.label(
                                                egui::RichText::new(
                                                    "（随 RustCAD 自动启动 / 停止）",
                                                )
                                                .size(10.5)
                                                .color(crate::settings::text_dim()),
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("运行状态");
                                            ui.add_space(12.0);
                                            let token: String = st
                                                .mcp_token
                                                .chars()
                                                .filter(|c| !c.is_whitespace())
                                                .collect();
                                            if !st.mcp_enabled {
                                                ui.label(
                                                    egui::RichText::new("已关闭").size(11.0).color(
                                                        crate::settings::text_dim(),
                                                    ),
                                                );
                                            } else if let Some(child) = self.mcp_child.as_ref()
                                            {
                                                if child.port != st.mcp_port
                                                    || child.token != token
                                                {
                                                    ui.label(
                                                        egui::RichText::new(
                                                            "运行中（端口 / Token 已修改，关闭设置窗口后自动重启）",
                                                        )
                                                        .size(11.0)
                                                        .color(crate::settings::warn_color()),
                                                    );
                                                } else {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "运行中 · PID {} · http://127.0.0.1:{}/mcp",
                                                            child.pid(),
                                                            child.port
                                                        ))
                                                        .size(11.0)
                                                        .color(crate::settings::accent()),
                                                    );
                                                }
                                            } else if let Some(error) = self.mcp_error.as_ref()
                                            {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "启动失败：{}",
                                                        ellipsize_middle(error, 80)
                                                    ))
                                                    .size(11.0)
                                                    .color(crate::settings::warn_color()),
                                                )
                                                .on_hover_text(error);
                                            } else {
                                                ui.label(
                                                    egui::RichText::new("正在启动…")
                                                        .size(11.0)
                                                        .color(crate::settings::text_muted()),
                                                );
                                            }
                                            if ui
                                                .add_enabled(
                                                    st.mcp_enabled,
                                                    egui::Button::new("重启服务"),
                                                )
                                                .clicked()
                                            {
                                                mcp_restart = true;
                                            }
                                        });
                                        if st.mcp_enabled && self.mcp_error.is_some() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "日志：{}",
                                                    crate::mcp::service::log_path().display()
                                                ))
                                                .size(10.5)
                                                .color(crate::settings::text_dim()),
                                            );
                                        }
                                        ui.separator();
                                        settings_header(ui, "监听端口与端点");
                                        ui.horizontal(|ui| {
                                            ui.label("监听端口");
                                            ui.add_space(12.0);
                                            let before = st.mcp_port;
                                            ui.add(
                                                egui::DragValue::new(&mut st.mcp_port)
                                                    .speed(1.0)
                                                    .range(1024..=65535),
                                            );
                                            if st.mcp_port != before {
                                                changed = true;
                                            }
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "默认 {}（高位冷门端口，降低与其他服务冲突的概率）",
                                                    crate::settings::DEFAULT_MCP_PORT
                                                ))
                                                .size(10.5)
                                                .color(crate::settings::text_dim()),
                                            );
                                        });
                                        let endpoint =
                                            format!("http://127.0.0.1:{}/mcp", st.mcp_port);
                                        ui.horizontal(|ui| {
                                            ui.label("MCP 端点");
                                            ui.add_space(12.0);
                                            ui.label(
                                                egui::RichText::new(&endpoint)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(crate::settings::text_primary()),
                                            );
                                            if ui.button("复制").clicked() {
                                                ctx.copy_text(endpoint.clone());
                                                self.toast_message(ctx, "已复制 MCP 端点");
                                            }
                                        });
                                        ui.separator();
                                        settings_header(ui, "Bearer Token 鉴权");
                                        ui.horizontal(|ui| {
                                            ui.label("访问 Token");
                                            ui.add_space(12.0);
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(&mut st.mcp_token)
                                                    .desired_width(360.0)
                                                    .font(egui::FontId::monospace(11.0))
                                                    .hint_text("输入或生成 Bearer Token"),
                                            );
                                            if resp.changed() {
                                                changed = true;
                                            }
                                            if ui.button("复制").clicked() {
                                                ctx.copy_text(st.mcp_token.clone());
                                                self.toast_message(ctx, "已复制 Token");
                                            }
                                            if ui.button("重置 Token")
                                                .on_hover_text(
                                                    "生成新的随机 Bearer Token；关闭设置窗口后会自动重启服务，请同步更新客户端的 Authorization 配置",
                                                )
                                                .clicked()
                                            {
                                                st.mcp_token =
                                                    crate::settings::generate_mcp_token();
                                                changed = true;
                                                self.toast_message(
                                                    ctx,
                                                    "已重置 Token；关闭设置窗口后自动重启服务，请更新客户端配置",
                                                );
                                            }
                                        });
                                        let token_ok = !st.mcp_token.is_empty()
                                            && !st.mcp_token.chars().any(char::is_whitespace);
                                        if !token_ok {
                                            ui.label(
                                                egui::RichText::new(
                                                    "Token 不能为空或包含空白字符；留空时将在关闭设置窗口后自动生成新 Token。",
                                                )
                                                .size(10.5)
                                                .color(crate::settings::warn_color()),
                                            );
                                        }
                                        let header_line =
                                            format!("Authorization: Bearer {}", st.mcp_token);
                                        ui.horizontal(|ui| {
                                            ui.label("请求 Header");
                                            ui.add_space(12.0);
                                            ui.label(
                                                egui::RichText::new(ellipsize_middle(
                                                    &header_line,
                                                    64,
                                                ))
                                                .size(10.5)
                                                .monospace()
                                                .color(crate::settings::text_muted()),
                                            );
                                            if ui.button("复制").clicked() {
                                                ctx.copy_text(header_line.clone());
                                                self.toast_message(ctx, "已复制请求 Header");
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(
                                                "修改端口、Token 或开关后自动生效（启用状态下关闭设置窗口时会按新配置自动重启后台服务）；Token 保存在本机 settings.ini，请勿分享该配置文件。",
                                            )
                                            .size(10.5)
                                            .color(crate::settings::text_dim()),
                                        );
                                        ui.separator();
                                        settings_header(ui, "运行方式");
                                        ui.label(
                                            egui::RichText::new(
                                                format!(
                                                    "启用后由 RustCAD 在后台自动启动同目录的 {}（隐藏窗口），退出 RustCAD 或关闭本开关时自动结束。启动失败日志：",
                                                    crate::mcp::service::mcp_exe_name()
                                                ),
                                            )
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                crate::mcp::service::log_path().display().to_string(),
                                            )
                                            .size(10.5)
                                            .monospace()
                                            .color(crate::settings::text_dim()),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "开发环境调试可在终端手动运行：{} --port {} --token <Token>；还支持 --host <地址>、--transport http、--help。",
                                                crate::mcp::service::mcp_exe_name(),
                                                st.mcp_port
                                            ))
                                            .size(10.5)
                                            .color(crate::settings::text_dim()),
                                        );
                                        ui.separator();
                                        settings_header(ui, "MCP 客户端配置示例");
                                        let snippet_value = serde_json::json!({
                                            "mcpServers": {
                                                "rustcad": {
                                                    "type": "http",
                                                    "url": format!("http://127.0.0.1:{}/mcp", st.mcp_port),
                                                    "headers": {
                                                        "Authorization": format!("Bearer {}", st.mcp_token)
                                                    }
                                                }
                                            }
                                        });
                                        let snippet = serde_json::to_string_pretty(&snippet_value)
                                            .unwrap_or_default();
                                        egui::Frame::NONE
                                            .fill(crate::settings::bg_input())
                                            .stroke(egui::Stroke::new(
                                                1.0_f32,
                                                crate::settings::line_soft(),
                                            ))
                                            .corner_radius(3)
                                            .inner_margin(egui::Margin::symmetric(9, 8))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.label(
                                                    egui::RichText::new(&snippet)
                                                        .size(10.0)
                                                        .monospace()
                                                        .color(crate::settings::text_primary()),
                                                );
                                            });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("复制配置").clicked() {
                                                    ctx.copy_text(snippet.clone());
                                                    self.toast_message(ctx, "已复制 MCP 客户端配置");
                                                }
                                            },
                                        );
                                        ui.separator();
                                        settings_header(ui, "可用工具（30 个）");
                                        ui.label(
                                            egui::RichText::new(
                                                "文档：get_document_info / new_document / open_document / save_document / export_dxf / undo / redo
图层：list_layers / create_layer / update_layer / delete_layer
查询：list_entities / get_entity
绘图：create_line / create_polyline / create_rectangle / create_circle / create_arc / create_ellipse / create_point / create_text / create_spline / create_entities_batch
修改：move_entities / copy_entities / rotate_entities / scale_entities / update_entity_style / delete_entities / clear_document",
                                            )
                                            .size(10.5)
                                            .color(crate::settings::text_muted()),
                                        );
                                        ui.separator();
                                        settings_header(ui, "配置文件");
                                        ui.label(
                                            egui::RichText::new(
                                                "%APPDATA%/RustCAD/settings.ini（mcp_port / mcp_token）",
                                            )
                                            .size(10.5)
                                            .monospace()
                                            .color(crate::settings::text_dim()),
                                        );
                                    }
                                }
                            });
                    });
                });
                if let Some(sep_rect) = nav_sep_rect {
                    let top_rect = top_out.response.rect;
                    ui.painter().vline(
                        sep_rect.center().x,
                        (top_rect.top() + 4.0)..=(top_rect.bottom() - 4.0),
                        ui.visuals().widgets.noninteractive.bg_stroke,
                    );
                }
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("打开日志目录")
                        .on_hover_text("查看运行日志与崩溃诊断文件")
                        .clicked()
                    {
                        if let Err(error) = crate::logging::open_log_dir() {
                            self.status = error;
                        }
                    }
                    if ui.button("恢复默认设置").clicked() {
                        reset = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                        ui.label(
                            egui::RichText::new("设置自动保存")
                                .size(10.5)
                                .color(crate::settings::text_dim()),
                        );
                    });
                });
            });
        if reset {
            // 恢复默认设置时保留当前 MCP Token，避免已配置的客户端突然失效
            let keep_token = st.mcp_token.clone();
            st = crate::settings::AppSettings::default();
            if !keep_token.trim().is_empty() {
                st.mcp_token = keep_token;
            }
            self.show_constraints = st.show_constraints;
            changed = true;
        }
        // 同步由 app 状态承载的设置项
        self.grid_on = if reset { st.grid_on } else { self.grid_on };
        self.snap_enabled = if reset {
            st.snap_enabled
        } else {
            self.snap_enabled
        };
        self.ortho_on = if reset { st.ortho_on } else { self.ortho_on };
        self.polar_on = if reset { st.polar_on } else { self.polar_on };
        self.grid_snap_on = if reset {
            st.grid_snap_on
        } else {
            self.grid_snap_on
        };
        self.dyn_input_on = if reset {
            st.dyn_input_on
        } else {
            self.dyn_input_on
        };
        self.snap_tolerance_px = if reset {
            st.snap_tolerance_px
        } else {
            self.snap_tolerance_px
        };
        if reset {
            self.print_setup = crate::print::PrintSetup {
                paper: crate::print::PaperSize::ALL[st.print_paper.min(3)],
                landscape: st.print_landscape,
                margin_mm: st.print_margin_mm,
            };
        }
        st.grid_on = self.grid_on;
        st.snap_enabled = self.snap_enabled;
        st.ortho_on = self.ortho_on;
        st.polar_on = self.polar_on;
        st.grid_snap_on = self.grid_snap_on;
        st.dyn_input_on = self.dyn_input_on;
        st.snap_tolerance_px = self.snap_tolerance_px;
        st.show_constraints = self.show_constraints;
        st.print_landscape = self.print_setup.landscape;
        st.print_margin_mm = self.print_setup.margin_mm;
        if let Some(idx) = crate::print::PaperSize::ALL
            .iter()
            .position(|p| *p == self.print_setup.paper)
        {
            st.print_paper = idx;
        }
        if (close || !open) && st.mcp_token.trim().is_empty() {
            st.mcp_token = crate::settings::generate_mcp_token();
            changed = true;
        }
        st.mcp_token = st
            .mcp_token
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if changed || reset {
            crate::settings::store(st.clone());
            crate::settings::apply_theme(ctx, &st);
        }
        if reset || mcp_toggle_changed {
            self.sync_mcp_service(ctx, true);
        }
        if mcp_restart {
            self.restart_mcp_service(ctx);
        }
        if close || !open {
            // 关闭设置窗口时应用端口/Token 修改（配置一致时内部直接返回）
            self.sync_mcp_service(ctx, true);
            self.options_dialog = false;
        }
    }

    pub(crate) fn ui_overlays(&mut self, ctx: &egui::Context) {
        // ---------- DXF 后台导入进度 / 结果告警 ----------
        if let Some(pending) = self.pending_dxf_import.as_ref() {
            let file_name = pending
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("DXF")
                .to_string();
            let elapsed = pending.started.elapsed().as_secs_f64();
            egui::Window::new("导入 DXF")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!("正在导入 {file_name}…"))
                                .size(12.0)
                                .color(crate::settings::text_primary()),
                        );
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "已用时 {elapsed:.1} 秒；大文件解析期间界面保持响应，请稍候。"
                        ))
                        .size(10.5)
                        .color(crate::settings::text_dim()),
                    );
                });
        }
        if let Some(warnings) = self.dxf_import_warnings.as_ref() {
            let mut close_warnings = false;
            egui::Window::new("DXF 导入提示")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(560.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "导入完成，但有 {} 条提示（部分内容可能被简化或跳过）：",
                            warnings.len()
                        ))
                        .size(11.5)
                        .color(crate::settings::text_primary()),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for warning in warnings {
                                ui.label(
                                    egui::RichText::new(format!("· {warning}"))
                                        .size(11.0)
                                        .color(crate::settings::text_muted()),
                                );
                            }
                        });
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("确定").clicked() {
                            close_warnings = true;
                        }
                    });
                });
            if close_warnings {
                self.dxf_import_warnings = None;
            }
        }
        // ---------- 批量发布结果 ----------
        if self.batch_publish_result.is_some() {
            let mut close_result = false;
            if let Some(result) = self.batch_publish_result.as_ref() {
                egui::Window::new("批量发布结果")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.set_min_width(440.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "成功 {} 个 PDF，失败 {} 个",
                                result.success,
                                result.failures.len()
                            ))
                            .size(12.0)
                            .color(crate::settings::text_primary()),
                        );
                        ui.label(
                            egui::RichText::new(format!("输出目录：{}", result.output_dir))
                                .size(10.5)
                                .color(crate::settings::text_dim()),
                        );
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .show(ui, |ui| {
                                for failure in &result.failures {
                                    ui.label(
                                        egui::RichText::new(format!("· {failure}"))
                                            .size(11.0)
                                            .color(crate::settings::text_muted()),
                                    );
                                }
                            });
                        ui.separator();
                        if ui.button("关闭").clicked() {
                            close_result = true;
                        }
                    });
            }
            if close_result {
                self.batch_publish_result = None;
            }
        }
        // ---------- F2 命令历史 ----------
        if self.cmd_history_window {
            let mut close = false;
            let mut clear = false;
            egui::Window::new("命令历史 (F2)")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(420.0);
                    if self.cmd_history.is_empty() {
                        ui.label(
                            egui::RichText::new("暂无命令历史")
                                .size(11.0)
                                .color(crate::settings::text_dim()),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(300.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (index, entry) in self.cmd_history.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!("{:>3}", index + 1))
                                                .size(10.0)
                                                .monospace()
                                                .color(crate::settings::text_dim()),
                                        );
                                        ui.label(
                                            egui::RichText::new(entry)
                                                .size(11.0)
                                                .monospace()
                                                .color(crate::settings::text_primary()),
                                        );
                                    });
                                }
                            });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.cmd_history.is_empty(),
                                egui::Button::new("清空历史"),
                            )
                            .clicked()
                        {
                            clear = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("关闭").clicked() {
                                close = true;
                            }
                        });
                    });
                });
            if clear {
                self.cmd_history.clear();
                self.cmd_history_index = None;
            }
            if close {
                self.cmd_history_window = false;
            }
        }

        // ---------- 关闭未保存标签页确认 ----------
        if let Some(pos) = self.pending_close_tab {
            let title = if pos == self.active_tab_index {
                self.active_tab_title()
            } else {
                self.tabs
                    .get(if pos < self.active_tab_index {
                        pos
                    } else {
                        pos.saturating_sub(1)
                    })
                    .map(|tab| {
                        Self::tab_display_title(tab.current_path.as_deref(), tab.untitled_no)
                    })
                    .unwrap_or_else(|| "未命名".to_string())
            };
            let mut save_close = false;
            let mut discard_close = false;
            let mut cancel = false;
            egui::Window::new("关闭标签页")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(
                        egui::RichText::new(format!("「{title}」有未保存的修改，是否保存后关闭？"))
                            .size(12.0)
                            .color(crate::settings::text_primary()),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("保存并关闭").clicked() {
                            save_close = true;
                        }
                        if ui.button("不保存关闭").clicked() {
                            discard_close = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save_close {
                if pos == self.active_tab_index {
                    if self.save_current() {
                        self.confirm_close_active_tab(ctx);
                    }
                } else {
                    self.confirm_close_active_tab(ctx);
                }
            } else if discard_close {
                if pos == self.active_tab_index {
                    self.remove_current_autosave();
                    self.confirm_close_active_tab(ctx);
                } else {
                    self.confirm_close_active_tab(ctx);
                }
            } else if cancel {
                self.pending_close_tab = None;
            }
        }

        // ---------- MCP 服务启动失败提示 ----------
        if self.mcp_error_dialog {
            if let Some(error) = self.mcp_error.clone() {
                let mut open_settings = false;
                let mut retry = false;
                let mut dismiss = false;
                let port_conflict =
                    error.contains("无法监听") || error.contains("10048") || error.contains("端口");
                egui::Window::new("MCP 服务启动失败")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.set_max_width(520.0);
                        if port_conflict {
                            ui.label(
                                egui::RichText::new("MCP 监听端口可能已被其他程序占用")
                                    .size(12.0)
                                    .strong()
                                    .color(crate::settings::warn_color()),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "请打开「设置 → MCP 服务」更换端口（或关闭占用该端口的程序），然后点击“重试”。",
                                )
                                .size(11.0)
                                .color(crate::settings::text_muted()),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new("MCP 后台服务未能正常启动")
                                    .size(12.0)
                                    .strong()
                                    .color(crate::settings::warn_color()),
                            );
                        }
                        egui::Frame::NONE
                            .fill(crate::settings::bg_input())
                            .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
                            .corner_radius(3)
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(&error)
                                        .size(10.0)
                                        .monospace()
                                        .color(crate::settings::text_muted()),
                                );
                            });
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("打开 MCP 设置").clicked() {
                                open_settings = true;
                            }
                            if ui.button("重试").clicked() {
                                retry = true;
                            }
                            if ui.button("关闭").clicked() {
                                dismiss = true;
                            }
                        });
                    });
                if open_settings {
                    self.mcp_error_dialog = false;
                    self.settings_page = 6;
                    self.options_dialog = true;
                }
                if retry {
                    self.mcp_error_dialog = false;
                    self.restart_mcp_service(ctx);
                }
                if dismiss {
                    self.mcp_error_dialog = false;
                }
            } else {
                self.mcp_error_dialog = false;
            }
        }

        let picker_fresh = std::mem::take(&mut self.color_picker_fresh);
        if let Some(picker) = self.color_picker {
            let mut color32 = match picker.target {
                ColorPickerTarget::Layer(id) => self
                    .doc
                    .layer(id)
                    .map(|layer| to_color32(layer.color()))
                    .unwrap_or(Color32::WHITE),
                ColorPickerTarget::Entities => self
                    .selection
                    .first()
                    .and_then(|id| self.doc.resolved_style(*id))
                    .map(|style| to_color32(style.color))
                    .unwrap_or(Color32::WHITE),
            };
            let mut changed = false;
            let area = egui::Area::new(egui::Id::new("color_picker_popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(picker.pos)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(crate::settings::panel2())
                        .stroke(Stroke::new(1.0_f32, crate::settings::border()))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(196.0);
                            if egui::color_picker::color_picker_color32(
                                ui,
                                &mut color32,
                                egui::color_picker::Alpha::Opaque,
                            ) {
                                changed = true;
                            }
                            ui.label(
                                egui::RichText::new("点击空白处关闭")
                                    .size(10.0)
                                    .color(crate::settings::text_dim()),
                            );
                        });
                });
            if changed {
                let color = Color::rgb(color32.r(), color32.g(), color32.b());
                match picker.target {
                    ColorPickerTarget::Layer(id) => {
                        self.layer_transaction("修改图层颜色", |tx| {
                            tx.set_layer_color(id, color)
                        });
                    }
                    ColorPickerTarget::Entities => {
                        self.update_selected_style(|mut style| {
                            style.color = Some(color);
                            style
                        });
                    }
                }
            }
            let clicked_outside = !picker_fresh
                && ctx.input(|i| i.pointer.any_click())
                && ctx
                    .input(|i| i.pointer.interact_pos())
                    .is_some_and(|p| !area.response.rect.contains(p));
            if clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.color_picker = None;
            }
        }
        // ---------- 创建块对话框 ----------
        if self.block_create.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.block_create.as_mut() {
                egui::Window::new("创建块")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("块名");
                            ui.add(
                                egui::TextEdit::singleline(&mut dialog.name)
                                    .desired_width(220.0)
                                    .font(FontId::monospace(11.5)),
                            );
                        });
                        ui.label(
                            egui::RichText::new(format!(
                                "基点 {:.3}, {:.3} · 选中 {} 个对象（创建后替换为块参照）",
                                dialog.base_point.x,
                                dialog.base_point.y,
                                dialog.source_ids.len()
                            ))
                            .size(10.5)
                            .color(crate::settings::text_dim()),
                        );
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("创建").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.block_create = None;
            } else if submit {
                if let Some(dialog) = self.block_create.take() {
                    if let Err(error) = self.create_block_from_dialog(
                        dialog.name.clone(),
                        dialog.source_ids.clone(),
                        dialog.base_point,
                    ) {
                        self.block_create = Some(BlockCreateDialog {
                            error: Some(error),
                            ..dialog
                        });
                    }
                }
            }
        }

        // ---------- 块属性定义对话框 ----------
        if self.block_attr_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            let mut add = false;
            let mut remove_index: Option<usize> = None;
            if let Some(dialog) = self.block_attr_dialog.as_mut() {
                egui::Window::new("块属性定义")
                    .collapsible(false)
                    .resizable(true)
                    .default_width(520.0)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "块「{}」的属性定义（ATTDEF）",
                                dialog.block_name
                            ))
                            .size(11.0)
                            .color(crate::settings::text_dim()),
                        );
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .max_height(320.0)
                            .show(ui, |ui| {
                                for (index, attr) in dialog.attrs.iter_mut().enumerate() {
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label("标签");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut attr.tag)
                                                    .desired_width(100.0),
                                            );
                                            ui.label("提示");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut attr.prompt)
                                                    .desired_width(120.0),
                                            );
                                            if ui.small_button("删除").clicked() {
                                                remove_index = Some(index);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("默认值");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut attr.default_value)
                                                    .desired_width(150.0),
                                            );
                                            ui.checkbox(&mut attr.visible, "可见");
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("位置 X");
                                            ui.add(
                                                egui::DragValue::new(&mut attr.x)
                                                    .speed(0.5)
                                                    .range(-1.0e9..=1.0e9),
                                            );
                                            ui.label("Y");
                                            ui.add(
                                                egui::DragValue::new(&mut attr.y)
                                                    .speed(0.5)
                                                    .range(-1.0e9..=1.0e9),
                                            );
                                            ui.label("字高");
                                            ui.add(
                                                egui::DragValue::new(&mut attr.height)
                                                    .speed(0.1)
                                                    .range(0.01..=1.0e9),
                                            );
                                        });
                                    });
                                }
                            });
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("添加属性").clicked() {
                                add = true;
                            }
                            if ui.button("保存").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if let Some(index) = remove_index {
                if let Some(dialog) = self.block_attr_dialog.as_mut() {
                    if index < dialog.attrs.len() {
                        dialog.attrs.remove(index);
                    }
                }
            }
            if add {
                if let Some(dialog) = self.block_attr_dialog.as_mut() {
                    dialog.attrs.push(BlockAttributeDraft {
                        tag: format!("TAG{}", dialog.attrs.len() + 1),
                        prompt: String::new(),
                        default_value: String::new(),
                        x: 0.0,
                        y: 0.0,
                        height: 2.5,
                        visible: true,
                    });
                }
            }
            if cancel {
                self.block_attr_dialog = None;
            } else if submit {
                if let Some(mut dialog) = self.block_attr_dialog.take() {
                    let attributes: Vec<cad_core::AttributeDefinition> = dialog
                        .attrs
                        .iter()
                        .map(|attr| cad_core::AttributeDefinition {
                            tag: attr.tag.trim().to_string(),
                            prompt: attr.prompt.trim().to_string(),
                            default_value: attr.default_value.clone(),
                            position: cad_core::pt(attr.x, attr.y),
                            height: attr.height,
                            visible: attr.visible,
                        })
                        .collect();
                    let block = dialog.block;
                    match self.doc.transact(|tx| {
                        tx.set_block_definition_attributes(block, attributes.clone())
                    }) {
                        Ok(()) => {
                            self.status = format!(
                                "已保存块「{}」的 {} 个属性定义",
                                dialog.block_name,
                                attributes.len()
                            );
                        }
                        Err(error) => {
                            dialog.error = Some(format!("保存失败: {error}"));
                            self.block_attr_dialog = Some(dialog);
                        }
                    }
                }
            }
        }

        // ---------- 插入块对话框 ----------
        if self.block_insert_dialog {
            let mut blocks: Vec<(String, usize)> = self
                .doc
                .blocks()
                .map(|block| (block.name().to_string(), block.components().len()))
                .collect();
            blocks.sort_by(|a, b| a.0.cmp(&b.0));
            let mut close = false;
            let mut selected: Option<String> = None;
            egui::Window::new("插入块")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("选择要插入的块（点击后在画布指定插入点）：");
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (name, count) in &blocks {
                                if ui.button(format!("{name}  （{count} 个对象）")).clicked() {
                                    selected = Some(name.clone());
                                }
                            }
                        });
                    ui.separator();
                    if ui.button("取消").clicked() {
                        close = true;
                    }
                });
            if close {
                self.block_insert_dialog = false;
            }
            if let Some(name) = selected {
                self.begin_insert_block(name);
            }
        }

        // ---------- 打印预览 ----------
        if !self.print_preview {
            self.print_preview_cache = None;
            self.preview_job = None;
            self.preview_error = None;
        }
        if self.print_preview {
            // 预览在后台线程计算位图，完成后在主线程上传为纹理；文档/页面变化时重新提交
            let key = self.current_preview_key();
            let stale = self
                .print_preview_cache
                .as_ref()
                .is_none_or(|cache| cache.key != key);
            if stale {
                self.print_preview_cache = None;
                let errored = self
                    .preview_error
                    .as_ref()
                    .is_some_and(|(error_key, _)| *error_key == key);
                if !errored {
                    self.spawn_preview_job(ctx, key.clone());
                }
            }
            let preview_pending = self.preview_job.as_ref().is_some_and(|job| job.key == key);
            let preview_error = self
                .preview_error
                .as_ref()
                .filter(|(error_key, _)| *error_key == key)
                .map(|(_, error)| error.clone());
            if preview_pending {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            let cache = self.print_preview_cache.take();
            let mut close = false;
            let mut export = false;
            let mut export_layouts = false;
            let mut print_now = false;
            egui::Window::new("打印预览")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.print_setup.landscape, "横向");
                        let geometry_count = cache
                            .as_ref()
                            .map(|cache| cache.geometry_count)
                            .unwrap_or(0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {} · 边距 {:.1} mm · {} 个几何（PDF 矢量文字/中文转曲）",
                                self.print_setup.paper.label(),
                                if self.print_setup.landscape {
                                    "横向"
                                } else {
                                    "纵向"
                                },
                                self.print_setup.margin_mm,
                                geometry_count
                            ))
                            .size(10.5)
                            .color(crate::settings::text_dim()),
                        );
                        if ui.button("打印…").clicked() {
                            print_now = true;
                        }
                        if ui.button("输出 PDF…").clicked() {
                            export = true;
                        }
                        if !self.doc.layouts().is_empty()
                            && ui
                                .button("按布局输出多页 PDF…")
                                .on_hover_text("每个布局输出一页，按视口范围裁剪并映射比例")
                                .clicked()
                        {
                            export_layouts = true;
                        }
                        if ui.button("页面设置…").clicked() {
                            self.page_setup_dialog = true;
                        }
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                    ui.separator();
                    let k = crate::print::preview_scale(&self.print_setup);
                    let page = self.print_setup.page_size();
                    let size = vec2((page.0 * k) as f32, (page.1 * k) as f32);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 0, Color32::from_rgb(250, 250, 250));
                    if let Some(cache) = cache.as_ref() {
                        painter.image(
                            cache.texture.id(),
                            rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if cache.fitted {
                            for text in &cache.texts {
                                let font_px = (text.font_size_pt * k) as f32;
                                if font_px < 1.0 {
                                    continue;
                                }
                                let x = rect.left()
                                    + ((text.x_pt / cache.page.0) as f32) * rect.width();
                                let y = rect.bottom()
                                    - ((text.y_pt / cache.page.1) as f32) * rect.height();
                                painter.text(
                                    pos2(x, y),
                                    egui::Align2::CENTER_CENTER,
                                    &text.content,
                                    FontId::proportional(font_px.min(64.0)),
                                    Color32::from_rgb(25, 25, 25),
                                );
                            }
                        } else {
                            painter.text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "当前没有可见图形",
                                FontId::proportional(12.0),
                                crate::settings::text_dim(),
                            );
                        }
                    } else if preview_pending {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "正在后台生成打印预览…",
                            FontId::proportional(12.0),
                            crate::settings::text_dim(),
                        );
                    } else if let Some(error) = &preview_error {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("打印预览生成失败：{error}"),
                            FontId::proportional(11.0),
                            crate::settings::warn_color(),
                        );
                    }
                    painter.rect_stroke(
                        rect,
                        0,
                        Stroke::new(1.0_f32, Color32::from_rgb(120, 120, 120)),
                        egui::StrokeKind::Inside,
                    );
                });
            if print_now {
                self.print_document_dialog(ctx);
            }
            if export {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("rustcad-print.pdf")
                    .add_filter("PDF", &["pdf"])
                    .save_file()
                {
                    let success = format!("已输出 PDF: {}", path.display());
                    self.spawn_pdf_export(ctx, "输出 PDF", success, path, false);
                }
            }
            if export_layouts {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("rustcad-layouts.pdf")
                    .add_filter("PDF", &["pdf"])
                    .save_file()
                {
                    let layouts_count = self.doc.layouts().len();
                    let success = format!(
                        "已按 {layouts_count} 个布局输出多页 PDF: {}",
                        path.display()
                    );
                    self.spawn_pdf_export(ctx, "输出多页布局 PDF", success, path, true);
                }
            }
            if close {
                self.print_preview = false;
                self.print_preview_cache = None;
            } else {
                self.print_preview_cache = cache;
            }
        }

        // ---------- 全局设置 ----------
        self.ui_settings_dialog(ctx);

        // ---------- 图形单位 ----------
        if self.units_dialog {
            let mut units = self.doc.units();
            let mut changed = false;
            let mut close = false;
            egui::Window::new("图形单位")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("长度单位");
                        egui::ComboBox::from_id_salt("units_combo")
                            .selected_text(units.unit.label())
                            .show_ui(ui, |ui| {
                                for unit in LengthUnit::ALL {
                                    let label = if unit.symbol().is_empty() {
                                        unit.label().to_string()
                                    } else {
                                        format!("{} ({})", unit.label(), unit.symbol())
                                    };
                                    if ui.selectable_value(&mut units.unit, unit, label).clicked() {
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("小数位数");
                        if ui
                            .add(egui::DragValue::new(&mut units.decimals).range(0..=6))
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    let sample = units.unit.from_millimeters(100.0);
                    let suffix = units.unit.symbol();
                    ui.label(
                        egui::RichText::new(format!(
                            "示例：100 mm → {:.*} {}",
                            units.decimals as usize, sample, suffix
                        ))
                        .size(10.5)
                        .color(crate::settings::text_dim()),
                    );
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if changed {
                if let Err(error) = self.doc.transact(|tx| tx.set_units(units)) {
                    self.status = format!("修改单位失败: {error}");
                } else {
                    self.status = format!(
                        "单位已设置为 {}（{} 位小数）",
                        units.unit.label(),
                        units.decimals
                    );
                }
            }
            if close {
                self.units_dialog = false;
            }
        }

        // ---------- 页面设置 ----------
        if self.page_setup_dialog {
            let mut setup = self.print_setup;
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new("页面设置")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("纸张");
                        egui::ComboBox::from_id_salt("paper_combo")
                            .selected_text(setup.paper.label())
                            .show_ui(ui, |ui| {
                                for paper in crate::print::PaperSize::ALL {
                                    ui.selectable_value(&mut setup.paper, paper, paper.label());
                                }
                            });
                    });
                    ui.checkbox(&mut setup.landscape, "横向");
                    ui.horizontal(|ui| {
                        ui.label("页边距（毫米）");
                        ui.add(
                            egui::DragValue::new(&mut setup.margin_mm)
                                .speed(0.5)
                                .range(0.0..=50.0),
                        );
                    });
                    let (pw, ph) = setup.page_size();
                    ui.label(
                        egui::RichText::new(format!(
                            "页面尺寸：{:.1} × {:.1} pt（{:.1} × {:.1} mm）",
                            pw,
                            ph,
                            pw * 25.4 / 72.0,
                            ph * 25.4 / 72.0
                        ))
                        .size(10.5)
                        .color(crate::settings::text_dim()),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("确定").clicked() {
                            apply = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                self.print_setup = setup;
                self.page_setup_dialog = false;
                self.status = format!(
                    "页面设置：{} {}，边距 {:.1} mm",
                    setup.paper.label(),
                    if setup.landscape { "横向" } else { "纵向" },
                    setup.margin_mm
                );
            } else if cancel {
                self.page_setup_dialog = false;
            }
        }

        // ---------- 命名视图 ----------
        if self.named_views_dialog {
            let views = self.doc.named_views().to_vec();
            let mut close = false;
            let mut save = false;
            let mut restore: Option<String> = None;
            let mut remove: Option<String> = None;
            egui::Window::new("命名视图")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("名称");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.named_view_name)
                                .desired_width(180.0)
                                .hint_text("视图名称"),
                        );
                        if ui.button("保存当前视图").clicked() {
                            save = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            if views.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无命名视图")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for view in &views {
                                ui.horizontal(|ui| {
                                    ui.label(format!(
                                        "{}    ({:.1}, {:.1})  ×{:.3}",
                                        view.name, view.center.x, view.center.y, view.zoom
                                    ));
                                    if ui.button("恢复").clicked() {
                                        restore = Some(view.name.clone());
                                    }
                                    if ui.button("删除").clicked() {
                                        remove = Some(view.name.clone());
                                    }
                                });
                            }
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if save {
                let name = self.named_view_name.trim().to_string();
                if name.is_empty() {
                    self.status = "请输入视图名称".to_string();
                } else {
                    match self.doc.transact(|tx| {
                        tx.save_named_view(name.clone(), self.camera.center, self.camera.zoom)
                    }) {
                        Ok(()) => {
                            self.named_view_name.clear();
                            self.status = format!("已保存命名视图「{name}」");
                        }
                        Err(error) => self.status = format!("保存视图失败: {error}"),
                    }
                }
            }
            if let Some(name) = restore {
                if let Some(view) = self
                    .doc
                    .named_views()
                    .iter()
                    .find(|view| view.name.eq_ignore_ascii_case(name.trim()))
                    .cloned()
                {
                    self.camera = Camera2d::new(view.center, view.zoom);
                    self.status = format!("已恢复视图「{}」", view.name);
                }
            }
            if let Some(name) = remove {
                match self.doc.transact(|tx| tx.remove_named_view(&name)) {
                    Ok(()) => self.status = format!("已删除命名视图「{name}」"),
                    Err(error) => self.status = format!("删除视图失败: {error}"),
                }
            }
            if close {
                self.named_views_dialog = false;
            }
        }

        // ---------- 图层状态 ----------
        if self.layer_states_dialog {
            let states: Vec<(String, usize)> = self
                .doc
                .layer_states()
                .iter()
                .map(|state| (state.name.clone(), state.layers.len()))
                .collect();
            let mut close = false;
            let mut save = false;
            let mut restore: Option<String> = None;
            let mut remove: Option<String> = None;
            egui::Window::new("图层状态管理器")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("名称");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.layer_state_name)
                                .desired_width(180.0)
                                .hint_text("图层状态名称"),
                        );
                        if ui.button("保存当前状态").clicked() {
                            save = true;
                        }
                    });
                    ui.label(
                        egui::RichText::new(
                            "保存所有图层的颜色、线型、线宽、透明度、可见性与锁定状态",
                        )
                        .size(10.0)
                        .color(crate::settings::text_dim()),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            if states.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无图层状态")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for (name, count) in &states {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{name}    （{count} 个图层）"));
                                    if ui.button("恢复").clicked() {
                                        restore = Some(name.clone());
                                    }
                                    if ui.button("删除").clicked() {
                                        remove = Some(name.clone());
                                    }
                                });
                            }
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if save {
                let name = self.layer_state_name.trim().to_string();
                if name.is_empty() {
                    self.status = "请输入图层状态名称".to_string();
                } else {
                    match self.doc.transact(|tx| tx.save_layer_state(name.clone())) {
                        Ok(()) => {
                            self.layer_state_name.clear();
                            self.status = format!("已保存图层状态「{name}」");
                        }
                        Err(error) => self.status = format!("保存图层状态失败: {error}"),
                    }
                }
            }
            if let Some(name) = restore {
                match self.doc.transact(|tx| tx.restore_layer_state(&name)) {
                    Ok(count) => {
                        self.prune_selection();
                        self.status = format!("已恢复图层状态「{name}」（{count} 个图层）");
                    }
                    Err(error) => self.status = format!("恢复图层状态失败: {error}"),
                }
            }
            if let Some(name) = remove {
                match self.doc.transact(|tx| tx.remove_layer_state(&name)) {
                    Ok(()) => self.status = format!("已删除图层状态「{name}」"),
                    Err(error) => self.status = format!("删除图层状态失败: {error}"),
                }
            }
            if close {
                self.layer_states_dialog = false;
            }
        }

        // ---------- 审计报告 ----------
        if let Some(report) = self.audit_report.clone() {
            let mut close = false;
            egui::Window::new("图形审计")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.label(report);
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if close {
                self.audit_report = None;
            }
        }

        // ---------- 阵列 ----------
        if self.array_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.array_dialog.as_mut() {
                egui::Window::new("阵列")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("类型");
                            egui::ComboBox::from_id_salt("array_mode_combo")
                                .selected_text(match dialog.mode {
                                    ArrayMode::Rectangular => "矩形阵列",
                                    ArrayMode::Polar => "环形阵列",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut dialog.mode,
                                        ArrayMode::Rectangular,
                                        "矩形阵列",
                                    );
                                    ui.selectable_value(
                                        &mut dialog.mode,
                                        ArrayMode::Polar,
                                        "环形阵列",
                                    );
                                });
                        });
                        match dialog.mode {
                            ArrayMode::Rectangular => {
                                ui.horizontal(|ui| {
                                    ui.label("行数");
                                    ui.add(egui::DragValue::new(&mut dialog.rows).range(1..=200));
                                    ui.label("列数");
                                    ui.add(egui::DragValue::new(&mut dialog.cols).range(1..=200));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("行距");
                                    ui.add(
                                        egui::DragValue::new(&mut dialog.row_spacing)
                                            .speed(1.0)
                                            .range(0.0..=1.0e9),
                                    );
                                    ui.label("列距");
                                    ui.add(
                                        egui::DragValue::new(&mut dialog.col_spacing)
                                            .speed(1.0)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                let copies = u64::from(dialog.rows) * u64::from(dialog.cols);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "将生成 {} 个副本（共 {} 个对象）",
                                        copies.saturating_sub(1),
                                        copies
                                    ))
                                    .size(10.5)
                                    .color(crate::settings::text_dim()),
                                );
                            }
                            ArrayMode::Polar => {
                                ui.horizontal(|ui| {
                                    ui.label("中心 X");
                                    ui.add(egui::DragValue::new(&mut dialog.center.x).speed(1.0));
                                    ui.label("中心 Y");
                                    ui.add(egui::DragValue::new(&mut dialog.center.y).speed(1.0));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("项目数（含原对象）");
                                    ui.add(egui::DragValue::new(&mut dialog.count).range(2..=500));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("填充角度（°）");
                                    ui.add(
                                        egui::DragValue::new(&mut dialog.angle_deg)
                                            .speed(5.0)
                                            .range(-360.0..=360.0),
                                    );
                                });
                            }
                        }
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.array_dialog = None;
            } else if submit {
                if let Some(dialog) = self.array_dialog.take() {
                    if let Err(error) = self.apply_array(&dialog) {
                        self.array_dialog = Some(ArrayDialogState {
                            error: Some(error),
                            ..dialog
                        });
                    }
                }
            }
        }

        // ---------- 圆角 ----------
        if self.fillet_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.fillet_dialog.as_mut() {
                egui::Window::new("圆角")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("半径");
                            ui.add(
                                egui::DragValue::new(&mut dialog.radius)
                                    .speed(0.5)
                                    .range(0.001..=1.0e9),
                            );
                        });
                        ui.checkbox(&mut dialog.trim, "修剪 / 延伸原直线");
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.fillet_dialog = None;
            } else if submit {
                if let Some(dialog) = self.fillet_dialog.take() {
                    if !(dialog.radius.is_finite() && dialog.radius > 0.0) {
                        self.fillet_dialog = Some(FilletDialogState {
                            error: Some("圆角半径必须为正数".to_string()),
                            ..dialog
                        });
                    } else {
                        self.fillet_radius = dialog.radius;
                        self.fillet_trim = dialog.trim;
                        self.set_tool(ToolKind::Fillet);
                        self.status = "圆角：选择第一条直线".to_string();
                    }
                }
            }
        }

        // ---------- 倒角 ----------
        if self.chamfer_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.chamfer_dialog.as_mut() {
                egui::Window::new("倒角")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("距离 1");
                            ui.add(
                                egui::DragValue::new(&mut dialog.d1)
                                    .speed(0.5)
                                    .range(0.001..=1.0e9),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("距离 2");
                            ui.add(
                                egui::DragValue::new(&mut dialog.d2)
                                    .speed(0.5)
                                    .range(0.001..=1.0e9),
                            );
                        });
                        ui.checkbox(&mut dialog.trim, "修剪 / 延伸原直线");
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.chamfer_dialog = None;
            } else if submit {
                if let Some(dialog) = self.chamfer_dialog.take() {
                    if !(dialog.d1.is_finite()
                        && dialog.d2.is_finite()
                        && dialog.d1 > 0.0
                        && dialog.d2 > 0.0)
                    {
                        self.chamfer_dialog = Some(ChamferDialogState {
                            error: Some("倒角距离必须为正数".to_string()),
                            ..dialog
                        });
                    } else {
                        self.chamfer_d1 = dialog.d1;
                        self.chamfer_d2 = dialog.d2;
                        self.chamfer_trim = dialog.trim;
                        self.set_tool(ToolKind::Chamfer);
                        self.status = "倒角：选择第一条直线".to_string();
                    }
                }
            }
        }

        // ---------- 批注管理 ----------
        if self.markup_manager {
            let markups = self.doc.markups().to_vec();
            let mut close = false;
            let mut add_mode = false;
            let mut remove: Option<usize> = None;
            let mut locate: Option<Point2> = None;
            egui::Window::new("批注")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    if ui.button("在画布上点击放置批注").clicked() {
                        add_mode = true;
                        close = true;
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            if markups.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无批注")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for (index, markup) in markups.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!(
                                        "#{} ({:.1}, {:.1}) {}",
                                        index + 1,
                                        markup.position.x,
                                        markup.position.y,
                                        markup.text
                                    ));
                                    if ui.button("定位").clicked() {
                                        locate = Some(markup.position);
                                    }
                                    if ui.button("删除").clicked() {
                                        remove = Some(index);
                                    }
                                });
                            }
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if let Some(position) = locate {
                self.camera.center = position;
                self.status = "已定位到批注位置".to_string();
            }
            if let Some(index) = remove {
                match self.doc.transact(|tx| tx.remove_markup(index)) {
                    Ok(()) => self.status = "已删除批注".to_string(),
                    Err(error) => self.status = format!("删除批注失败: {error}"),
                }
            }
            if add_mode {
                self.markup_manager = false;
                self.set_tool(ToolKind::AddMarkup);
                self.status = "批注：点击要放置批注的位置".to_string();
            } else if close {
                self.markup_manager = false;
            }
        }

        // ---------- 批注输入 ----------
        if self.markup_input.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(input) = self.markup_input.as_mut() {
                egui::Window::new("添加批注")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "位置：{:.2}, {:.2}",
                                input.position.x, input.position.y
                            ))
                            .size(10.5)
                            .color(crate::settings::text_dim()),
                        );
                        ui.add(
                            egui::TextEdit::multiline(&mut input.text)
                                .desired_rows(3)
                                .desired_width(260.0),
                        );
                        if let Some(error) = &input.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.markup_input = None;
                self.markup_manager = true;
            } else if submit {
                if let Some(input) = self.markup_input.take() {
                    let text = input.text.trim().to_string();
                    if text.is_empty() {
                        self.markup_input = Some(MarkupInputState {
                            error: Some("批注内容不能为空".to_string()),
                            ..input
                        });
                    } else {
                        match self
                            .doc
                            .transact(|tx| tx.add_markup(input.position, text.clone()))
                        {
                            Ok(()) => {
                                self.status = "已添加批注".to_string();
                                self.markup_manager = true;
                            }
                            Err(error) => {
                                self.markup_input = Some(MarkupInputState {
                                    error: Some(format!("添加批注失败: {error}")),
                                    ..input
                                });
                            }
                        }
                    }
                }
            }
        }

        // ---------- 插入字段 ----------
        if self.field_dialog {
            let ctx_field = crate::field::context_for(&self.doc, self.current_path.as_deref());
            let mut close = false;
            let mut insert_token: Option<&'static str> = None;
            egui::Window::new("插入字段")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("选中文字或多重引线时追加到内容，否则新建文字：");
                    ui.separator();
                    for (token, description) in crate::field::FIELD_TOKENS {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(token)
                                    .monospace()
                                    .size(11.5)
                                    .color(crate::settings::text_hi()),
                            );
                            ui.label(
                                egui::RichText::new(description)
                                    .size(10.5)
                                    .color(crate::settings::text_dim()),
                            );
                            if ui.button("插入").clicked() {
                                insert_token = Some(token);
                            }
                        });
                        let preview = crate::field::expand(token, &ctx_field);
                        ui.label(
                            egui::RichText::new(format!("  示例：{preview}"))
                                .size(10.0)
                                .color(crate::settings::text_muted()),
                        );
                    }
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if let Some(token) = insert_token {
                self.insert_field_token(token);
            }
            if close || insert_token.is_some() {
                self.field_dialog = false;
            }
        }

        // ---------- 样式管理器 ----------
        if self.style_manager.is_some() {
            let text_styles: Vec<String> = self
                .doc
                .text_styles()
                .iter()
                .map(|style| style.name.clone())
                .collect();
            let dimension_styles: Vec<String> = self
                .doc
                .dimension_styles()
                .iter()
                .map(|style| style.name.clone())
                .collect();
            let leader_styles: Vec<String> = self
                .doc
                .leader_styles()
                .iter()
                .map(|style| style.name.clone())
                .collect();
            let table_styles: Vec<String> = self
                .doc
                .table_styles()
                .iter()
                .map(|style| style.name.clone())
                .collect();
            let current_text = self
                .doc
                .current_text_style()
                .map(|style| style.name.clone())
                .unwrap_or_default();
            let current_dimension = self
                .doc
                .current_dimension_style()
                .map(|style| style.name.clone())
                .unwrap_or_default();
            let current_leader = self
                .doc
                .current_leader_style()
                .map(|style| style.name.clone())
                .unwrap_or_default();
            let current_table = self
                .doc
                .current_table_style()
                .map(|style| style.name.clone())
                .unwrap_or_default();
            let mut state_opt = self.style_manager.take();
            let mut kind_switch: Option<StyleKind> = None;
            let mut select_style: Option<String> = None;
            let mut save = false;
            let mut set_current = false;
            let mut delete = false;
            let mut close = false;
            if let Some(state) = state_opt.as_mut() {
                egui::Window::new("样式管理器")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            for (kind, label) in [
                                (StyleKind::Text, "文字样式"),
                                (StyleKind::Dimension, "标注样式"),
                                (StyleKind::Leader, "多重引线样式"),
                                (StyleKind::Table, "表格样式"),
                            ] {
                                if ui.selectable_label(state.kind == kind, label).clicked() {
                                    kind_switch = Some(kind);
                                }
                            }
                        });
                        ui.separator();
                        let (names, current): (&[String], &str) = match state.kind {
                            StyleKind::Text => (&text_styles, &current_text),
                            StyleKind::Dimension => (&dimension_styles, &current_dimension),
                            StyleKind::Leader => (&leader_styles, &current_leader),
                            StyleKind::Table => (&table_styles, &current_table),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label("样式：");
                            for name in names {
                                let label = if name.eq_ignore_ascii_case(current) {
                                    format!("{name}（当前）")
                                } else {
                                    name.clone()
                                };
                                if ui.selectable_label(false, label).clicked() {
                                    select_style = Some(name.clone());
                                }
                            }
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label("名称");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.name).desired_width(170.0),
                            );
                        });
                        match state.kind {
                            StyleKind::Text => {
                                ui.horizontal(|ui| {
                                    ui.label("字体族（留空=系统默认）");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.font_family)
                                            .desired_width(170.0)
                                            .hint_text(
                                                "例如 Microsoft YaHei / SimSun / DejaVu Sans",
                                            ),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("字高（0=自适应）");
                                    ui.add(
                                        egui::DragValue::new(&mut state.height)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("宽度因子");
                                    ui.add(
                                        egui::DragValue::new(&mut state.width_factor)
                                            .speed(0.05)
                                            .range(0.05..=10.0),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("倾斜角（°）");
                                    ui.add(
                                        egui::DragValue::new(&mut state.oblique_angle)
                                            .speed(1.0)
                                            .range(-89.0..=89.0),
                                    );
                                });
                            }
                            StyleKind::Dimension => {
                                ui.horizontal(|ui| {
                                    ui.label("文字高度");
                                    ui.add(
                                        egui::DragValue::new(&mut state.height)
                                            .speed(0.1)
                                            .range(0.01..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("箭头大小");
                                    ui.add(
                                        egui::DragValue::new(&mut state.arrow_size)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("界线偏移");
                                    ui.add(
                                        egui::DragValue::new(&mut state.dimension_ext_offset)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("界线超出");
                                    ui.add(
                                        egui::DragValue::new(&mut state.dimension_ext_overshoot)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("小数位数");
                                    ui.add(
                                        egui::DragValue::new(&mut state.dimension_decimals)
                                            .speed(0.05)
                                            .range(0..=6),
                                    );
                                });
                            }
                            StyleKind::Leader => {
                                ui.horizontal(|ui| {
                                    ui.label("箭头大小（0=自适应）");
                                    ui.add(
                                        egui::DragValue::new(&mut state.arrow_size)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("文字高度（0=自适应）");
                                    ui.add(
                                        egui::DragValue::new(&mut state.height)
                                            .speed(0.1)
                                            .range(0.0..=1.0e9),
                                    );
                                });
                            }
                            StyleKind::Table => {
                                ui.horizontal(|ui| {
                                    ui.label("行高");
                                    ui.add(
                                        egui::DragValue::new(&mut state.row_height)
                                            .speed(0.2)
                                            .range(0.01..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("列宽");
                                    ui.add(
                                        egui::DragValue::new(&mut state.col_width)
                                            .speed(0.5)
                                            .range(0.01..=1.0e9),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("文字高度");
                                    ui.add(
                                        egui::DragValue::new(&mut state.table_text_height)
                                            .speed(0.1)
                                            .range(0.01..=1.0e9),
                                    );
                                });
                            }
                        }
                        if let Some(error) = &state.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("保存").clicked() {
                                save = true;
                            }
                            if ui.button("设为当前").clicked() {
                                set_current = true;
                            }
                            if ui.button("删除").clicked() {
                                delete = true;
                            }
                            if ui.button("关闭").clicked() {
                                close = true;
                            }
                        });
                        ui.label(
                            egui::RichText::new(
                                "修改名称后保存可新建样式；Standard 与当前样式不可删除",
                            )
                            .size(10.0)
                            .color(crate::settings::text_dim()),
                        );
                    });
            }
            if let Some(kind) = kind_switch {
                self.style_manager = None;
                self.open_style_manager(kind);
            } else if let Some(name) = select_style {
                self.style_manager = state_opt;
                self.load_style_into_manager(&name);
            } else if let Some(mut state) = state_opt {
                if save {
                    let name = state.name.trim().to_string();
                    let result = match state.kind {
                        StyleKind::Text => self.doc.transact(|tx| {
                            tx.save_text_style(cad_core::TextStyle {
                                name: name.clone(),
                                font_family: state.font_family.trim().to_string(),
                                height: state.height,
                                width_factor: state.width_factor,
                                oblique_angle: state.oblique_angle,
                            })
                        }),
                        StyleKind::Dimension => self.doc.transact(|tx| {
                            tx.save_dimension_style(cad_core::NamedDimensionStyle {
                                name: name.clone(),
                                style: cad_core::DimensionStyle {
                                    text_height: state.height,
                                    arrow_size: state.arrow_size,
                                    extension_offset: state.dimension_ext_offset,
                                    extension_overshoot: state.dimension_ext_overshoot,
                                    decimal_places: state.dimension_decimals,
                                },
                            })
                        }),
                        StyleKind::Leader => self.doc.transact(|tx| {
                            tx.save_leader_style(cad_core::LeaderStyle {
                                name: name.clone(),
                                arrow_size: state.arrow_size,
                                text_height: state.height,
                            })
                        }),
                        StyleKind::Table => self.doc.transact(|tx| {
                            tx.save_table_style(cad_core::TableStyle {
                                name: name.clone(),
                                row_height: state.row_height,
                                col_width: state.col_width,
                                text_height: state.table_text_height,
                            })
                        }),
                    };
                    match result {
                        Ok(()) => {
                            state.name = name.clone();
                            state.error = None;
                            self.status = format!("已保存样式「{name}」");
                        }
                        Err(error) => state.error = Some(format!("保存失败: {error}")),
                    }
                    self.style_manager = Some(state);
                } else if set_current {
                    let name = state.name.trim().to_string();
                    let result = match state.kind {
                        StyleKind::Text => self.doc.transact(|tx| tx.set_current_text_style(&name)),
                        StyleKind::Dimension => self
                            .doc
                            .transact(|tx| tx.set_current_dimension_style(&name)),
                        StyleKind::Leader => {
                            self.doc.transact(|tx| tx.set_current_leader_style(&name))
                        }
                        StyleKind::Table => {
                            self.doc.transact(|tx| tx.set_current_table_style(&name))
                        }
                    };
                    match result {
                        Ok(()) => {
                            state.error = None;
                            self.status = format!("已设为当前样式「{name}」");
                        }
                        Err(error) => state.error = Some(format!("设为当前失败: {error}")),
                    }
                    self.style_manager = Some(state);
                } else if delete {
                    let name = state.name.trim().to_string();
                    let result = match state.kind {
                        StyleKind::Text => self.doc.transact(|tx| tx.remove_text_style(&name)),
                        StyleKind::Dimension => {
                            self.doc.transact(|tx| tx.remove_dimension_style(&name))
                        }
                        StyleKind::Leader => self.doc.transact(|tx| tx.remove_leader_style(&name)),
                        StyleKind::Table => self.doc.transact(|tx| tx.remove_table_style(&name)),
                    };
                    match result {
                        Ok(()) => {
                            state.error = None;
                            self.status = format!("已删除样式「{name}」");
                        }
                        Err(error) => state.error = Some(format!("删除失败: {error}")),
                    }
                    self.style_manager = Some(state);
                } else if close {
                    self.style_manager = None;
                } else {
                    self.style_manager = Some(state);
                }
            }
        }

        // ---------- 表格编辑 ----------
        if self.table_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.table_dialog.as_mut() {
                egui::Window::new("表格")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("行数");
                            let old_rows = dialog.rows;
                            let old_cols = dialog.cols;
                            let rows_changed = ui
                                .add(egui::DragValue::new(&mut dialog.rows).range(1..=50))
                                .changed();
                            ui.label("列数");
                            let cols_changed = ui
                                .add(egui::DragValue::new(&mut dialog.cols).range(1..=50))
                                .changed();
                            if rows_changed || cols_changed {
                                resize_table_cells(
                                    &mut dialog.cells,
                                    old_rows,
                                    old_cols,
                                    dialog.rows,
                                    dialog.cols,
                                );
                            }
                            if ui
                                .small_button("＋行")
                                .on_hover_text("末尾增加一行")
                                .clicked()
                            {
                                append_table_row(dialog);
                            }
                            if ui
                                .small_button("－行")
                                .on_hover_text("删除最后一行")
                                .clicked()
                            {
                                remove_table_row(dialog);
                            }
                            if ui
                                .small_button("＋列")
                                .on_hover_text("末尾增加一列")
                                .clicked()
                            {
                                append_table_col(dialog);
                            }
                            if ui
                                .small_button("－列")
                                .on_hover_text("删除最后一列")
                                .clicked()
                            {
                                remove_table_col(dialog);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("行高");
                            ui.add(
                                egui::DragValue::new(&mut dialog.row_height)
                                    .speed(0.2)
                                    .range(0.01..=1.0e9),
                            );
                            ui.label("列宽");
                            ui.add(
                                egui::DragValue::new(&mut dialog.col_width)
                                    .speed(0.5)
                                    .range(0.01..=1.0e9),
                            );
                            ui.label("字高");
                            ui.add(
                                egui::DragValue::new(&mut dialog.text_height)
                                    .speed(0.1)
                                    .range(0.01..=1.0e9),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("旋转角(°)");
                            ui.add(
                                egui::DragValue::new(&mut dialog.rotation_deg)
                                    .speed(1.0)
                                    .range(-360.0..=360.0),
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::both().max_height(230.0).show(ui, |ui| {
                            let rows = dialog.rows;
                            let cols = dialog.cols;
                            for row in 0..rows {
                                ui.horizontal(|ui| {
                                    for col in 0..cols {
                                        let index = row * cols + col;
                                        ui.add(
                                            egui::TextEdit::singleline(&mut dialog.cells[index])
                                                .desired_width(92.0)
                                                .font(FontId::monospace(11.0)),
                                        );
                                    }
                                });
                            }
                        });
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.table_dialog = None;
            } else if submit {
                if let Some(state) = self.table_dialog.take() {
                    if let Err(error) = self.commit_table_dialog(state.clone()) {
                        self.table_dialog = Some(TableDialogState {
                            error: Some(error),
                            ..state
                        });
                    }
                }
            }
        }

        // ---------- 布局与视口 ----------
        if self.layout_dialog.is_some() {
            let preview_geoms = crate::print::collect_geometries(&self.doc);
            let layout_names: Vec<String> = self
                .doc
                .layouts()
                .iter()
                .map(|layout| layout.name.clone())
                .collect();
            let current_layout = self.doc.current_layout().to_string();
            let mut state_opt = self.layout_dialog.take();
            let mut select_index: Option<usize> = None;
            let mut new_layout = false;
            let mut delete_layout = false;
            let mut save_layout = false;
            let mut make_current = false;
            let mut close = false;
            if let Some(state) = state_opt.as_mut() {
                egui::Window::new("视口配置")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.set_max_width(560.0);
                        ui.horizontal(|ui| {
                            if ui.button("新建布局").clicked() {
                                new_layout = true;
                            }
                            if ui.button("删除当前布局").clicked() {
                                delete_layout = true;
                            }
                            ui.separator();
                            ui.label("布局：");
                            for (index, name) in layout_names.iter().enumerate() {
                                let label = if name.eq_ignore_ascii_case(&current_layout) {
                                    format!("{name}（当前）")
                                } else {
                                    name.clone()
                                };
                                if ui
                                    .selectable_label(state.selected == Some(index), label)
                                    .clicked()
                                {
                                    select_index = Some(index);
                                }
                            }
                        });
                        ui.separator();
                        if let Some(draft) = state.draft.as_mut() {
                            ui.horizontal(|ui| {
                                ui.label("名称");
                                ui.add(
                                    egui::TextEdit::singleline(&mut draft.name)
                                        .desired_width(140.0),
                                );
                                ui.label("纸张宽(mm)");
                                ui.add(
                                    egui::DragValue::new(&mut draft.paper_width)
                                        .speed(1.0)
                                        .range(10.0..=10000.0),
                                );
                                ui.label("高(mm)");
                                ui.add(
                                    egui::DragValue::new(&mut draft.paper_height)
                                        .speed(1.0)
                                        .range(10.0..=10000.0),
                                );
                            });
                            ui.separator();
                            let mut remove_viewport: Option<usize> = None;
                            egui::ScrollArea::vertical()
                                .max_height(170.0)
                                .show(ui, |ui| {
                                    for (index, vp) in draft.viewports.iter_mut().enumerate() {
                                        ui.group(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(format!("视口 {}", index + 1));
                                                ui.label("中心");
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.center.x)
                                                        .speed(1.0),
                                                );
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.center.y)
                                                        .speed(1.0),
                                                );
                                                ui.label("宽高");
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.width)
                                                        .speed(1.0)
                                                        .range(1.0..=10000.0),
                                                );
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.height)
                                                        .speed(1.0)
                                                        .range(1.0..=10000.0),
                                                );
                                                if ui.button("删除").clicked() {
                                                    remove_viewport = Some(index);
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label("模型中心");
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.model_center.x)
                                                        .speed(1.0),
                                                );
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.model_center.y)
                                                        .speed(1.0),
                                                );
                                                ui.label("比例(mm/单位)");
                                                ui.add(
                                                    egui::DragValue::new(&mut vp.scale)
                                                        .speed(0.01)
                                                        .range(0.0001..=100.0),
                                                );
                                            });
                                        });
                                    }
                                });
                            if let Some(index) = remove_viewport {
                                draft.viewports.remove(index);
                            }
                            if ui.button("添加视口").clicked() {
                                draft.viewports.push(cad_core::Viewport {
                                    center: pt(draft.paper_width * 0.5, draft.paper_height * 0.5),
                                    width: (draft.paper_width - 20.0).max(20.0),
                                    height: (draft.paper_height - 20.0).max(20.0),
                                    model_center: self.camera.center,
                                    scale: (0.35 / self.camera.zoom).max(0.01),
                                });
                            }
                            ui.separator();
                            // 纸张预览
                            let page_w = draft.paper_width.max(1.0);
                            let page_h = draft.paper_height.max(1.0);
                            let k = (460.0_f64 / page_w).min(260.0_f64 / page_h);
                            let size = vec2((page_w * k) as f32, (page_h * k) as f32);
                            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            let painter = ui.painter_at(rect);
                            painter.rect_filled(rect, 0, Color32::from_rgb(250, 250, 250));
                            painter.rect_stroke(
                                rect,
                                0,
                                Stroke::new(1.0_f32, Color32::from_rgb(150, 150, 150)),
                                egui::StrokeKind::Inside,
                            );
                            for vp in &draft.viewports {
                                let left = vp.center.x - vp.width * 0.5;
                                let right = vp.center.x + vp.width * 0.5;
                                let bottom = vp.center.y - vp.height * 0.5;
                                let top = vp.center.y + vp.height * 0.5;
                                let vp_rect = Rect::from_min_max(
                                    pos2(
                                        rect.left() + (left * k) as f32,
                                        rect.bottom() - (top * k) as f32,
                                    ),
                                    pos2(
                                        rect.left() + (right * k) as f32,
                                        rect.bottom() - (bottom * k) as f32,
                                    ),
                                );
                                if vp_rect.width() <= 1.0 || vp_rect.height() <= 1.0 {
                                    continue;
                                }
                                let clip_rect = vp_rect.intersect(rect);
                                let clipped = painter.with_clip_rect(clip_rect);
                                let density = (vp.scale * k * 2.0).max(1.0);
                                let map = |p: Point2| -> Pos2 {
                                    let paper_x =
                                        vp.center.x + (p.x - vp.model_center.x) * vp.scale;
                                    let paper_y =
                                        vp.center.y + (p.y - vp.model_center.y) * vp.scale;
                                    pos2(
                                        rect.left() + (paper_x * k) as f32,
                                        rect.bottom() - (paper_y * k) as f32,
                                    )
                                };
                                for geometry in &preview_geoms {
                                    let mut segments = Vec::new();
                                    tessellate_geometry(geometry, density, &mut segments);
                                    for segment in segments {
                                        clipped.line_segment(
                                            [map(segment.start), map(segment.end)],
                                            Stroke::new(1.0_f32, Color32::from_rgb(40, 40, 40)),
                                        );
                                    }
                                    if let Geometry::Table(table) = geometry {
                                        for row in 0..table.rows {
                                            for col in 0..table.cols {
                                                let text = table.cell(row, col);
                                                if !text.is_empty() {
                                                    let size_px =
                                                        (table.text_height * vp.scale * k) as f32;
                                                    if size_px >= 1.0 {
                                                        clipped.text(
                                                            map(table.cell_center(row, col)),
                                                            egui::Align2::CENTER_CENTER,
                                                            text,
                                                            FontId::proportional(size_px.min(48.0)),
                                                            Color32::from_rgb(40, 40, 40),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                painter.rect_stroke(
                                    vp_rect,
                                    0,
                                    Stroke::new(1.2_f32, crate::settings::accent()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        } else {
                            ui.label(
                                egui::RichText::new("请先新建布局")
                                    .size(11.0)
                                    .color(crate::settings::text_dim()),
                            );
                        }
                        if let Some(error) = &state.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("保存布局").clicked() {
                                save_layout = true;
                            }
                            if ui.button("设为当前布局").clicked() {
                                make_current = true;
                            }
                            if ui.button("关闭").clicked() {
                                close = true;
                            }
                        });
                    });
            }
            if let Some(mut state) = state_opt {
                if let Some(index) = select_index {
                    if let Some(layout) = self.doc.layouts().get(index).cloned() {
                        state.selected = Some(index);
                        state.draft = Some(layout);
                        state.error = None;
                    }
                }
                if new_layout {
                    let mut index = self.doc.layouts().len() + 1;
                    let name = loop {
                        let candidate = format!("布局 {index}");
                        if self
                            .doc
                            .layouts()
                            .iter()
                            .all(|l| !l.name.eq_ignore_ascii_case(&candidate))
                        {
                            break candidate;
                        }
                        index += 1;
                    };
                    let layout = cad_core::Layout {
                        name,
                        paper_width: 297.0,
                        paper_height: 210.0,
                        viewports: vec![cad_core::Viewport {
                            center: pt(148.5, 105.0),
                            width: 277.0,
                            height: 190.0,
                            model_center: self.camera.center,
                            scale: (0.35 / self.camera.zoom).max(0.01),
                        }],
                    };
                    match self.doc.transact(|tx| tx.save_layout(layout.clone())) {
                        Ok(()) => {
                            state.selected = self
                                .doc
                                .layouts()
                                .iter()
                                .position(|l| l.name.eq_ignore_ascii_case(&layout.name));
                            state.draft = Some(layout);
                            state.error = None;
                            self.status = "已新建布局".to_string();
                        }
                        Err(error) => state.error = Some(format!("新建布局失败: {error}")),
                    }
                }
                if delete_layout {
                    if let Some(draft) = state.draft.clone() {
                        match self.doc.transact(|tx| tx.remove_layout(&draft.name)) {
                            Ok(()) => {
                                state.selected = None;
                                state.draft = None;
                                state.error = None;
                                self.status = format!("已删除布局「{}」", draft.name);
                            }
                            Err(error) => state.error = Some(format!("删除布局失败: {error}")),
                        }
                    }
                }
                if let Some(draft) = state.draft.clone() {
                    if save_layout {
                        match self.doc.transact(|tx| tx.save_layout(draft.clone())) {
                            Ok(()) => {
                                state.error = None;
                                if let Some(index) = self
                                    .doc
                                    .layouts()
                                    .iter()
                                    .position(|l| l.name.eq_ignore_ascii_case(&draft.name))
                                {
                                    state.selected = Some(index);
                                }
                                self.status = format!("已保存布局「{}」", draft.name);
                            }
                            Err(error) => state.error = Some(format!("保存布局失败: {error}")),
                        }
                    }
                    if make_current {
                        let saved = self
                            .doc
                            .transact(|tx| tx.save_layout(draft.clone()))
                            .and_then(|()| {
                                self.doc.transact(|tx| tx.set_current_layout(&draft.name))
                            });
                        match saved {
                            Ok(()) => {
                                state.error = None;
                                self.status = format!("当前布局：{}", draft.name);
                            }
                            Err(error) => state.error = Some(format!("设为当前失败: {error}")),
                        }
                    }
                }
                self.layout_dialog = if close { None } else { Some(state) };
            }
        }

        // ---------- 图纸集 ----------
        if self.sheets_dialog {
            let sheets = self.doc.sheets().to_vec();
            let mut close = false;
            let mut save_title = false;
            let mut add_files = false;
            let mut publish = false;
            let mut remove_index: Option<usize> = None;
            let mut open_path: Option<String> = None;
            egui::Window::new("图纸集")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(520.0);
                    ui.horizontal(|ui| {
                        ui.label("图纸集名称");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.sheet_title_draft)
                                .desired_width(200.0),
                        );
                        if ui.button("保存名称").clicked() {
                            save_title = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(230.0)
                        .show(ui, |ui| {
                            if sheets.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无图纸，点击“添加图纸…”")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for (index, sheet) in sheets.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!(
                                        "{}  {}  —  {}",
                                        sheet.number, sheet.title, sheet.path
                                    ));
                                    if ui.button("打开").clicked() {
                                        open_path = Some(sheet.path.clone());
                                    }
                                    if ui.button("移除").clicked() {
                                        remove_index = Some(index);
                                    }
                                });
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("添加图纸…").clicked() {
                            add_files = true;
                        }
                        if ui.button("批量发布图纸集…").clicked() {
                            publish = true;
                        }
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                });
            if save_title {
                if let Err(error) = self
                    .doc
                    .transact(|tx| tx.save_sheet_set_title(self.sheet_title_draft.clone()))
                {
                    self.status = format!("保存图纸集名称失败: {error}");
                } else {
                    self.status = "已保存图纸集名称".to_string();
                }
            }
            if add_files {
                if let Some(files) = rfd::FileDialog::new()
                    .add_filter("CAD 图纸 (.rcad/.dxf)", &["rcad", "dxf"])
                    .pick_files()
                {
                    let mut added = 0usize;
                    for path in files {
                        let title = path
                            .file_stem()
                            .and_then(|stem| stem.to_str())
                            .unwrap_or("图纸")
                            .to_string();
                        let number = format!("{:02}", self.doc.sheets().len() + 1);
                        let entry = cad_core::SheetEntry {
                            number,
                            title,
                            path: path.to_string_lossy().to_string(),
                        };
                        match self.doc.transact(|tx| tx.add_sheet(entry)) {
                            Ok(()) => added += 1,
                            Err(error) => self.status = format!("添加图纸失败: {error}"),
                        }
                    }
                    self.status = format!("已添加 {added} 张图纸");
                }
            }
            if let Some(index) = remove_index {
                match self.doc.transact(|tx| tx.remove_sheet(index)) {
                    Ok(()) => self.status = "已移除图纸".to_string(),
                    Err(error) => self.status = format!("移除图纸失败: {error}"),
                }
            }
            let opened_sheet = open_path.is_some();
            if let Some(path) = open_path {
                self.open_external_into_app(std::path::Path::new(&path));
            }
            if publish {
                let paths: Vec<String> = self
                    .doc
                    .sheets()
                    .iter()
                    .map(|sheet| sheet.path.clone())
                    .collect();
                self.batch_publish_paths(ctx, &paths);
            }
            if close || opened_sheet {
                self.sheets_dialog = false;
            }
        }

        // ---------- 图纸比较报告 ----------
        if let Some(report) = self.compare_report.clone() {
            let mut close = false;
            egui::Window::new("图纸比较")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(420.0);
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            ui.label(report);
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if close {
                self.compare_report = None;
            }
        }

        // ---------- 外部参照与图像路径管理 ----------
        if self.xref_dialog {
            let xrefs = self.doc.xrefs().to_vec();
            let images = self.image_path_summary();
            let missing_images = images
                .iter()
                .filter(|(path, _)| !std::path::Path::new(path).is_file())
                .count();
            let mut close = false;
            let mut attach = false;
            let mut reload: Option<String> = None;
            let mut rebind: Option<String> = None;
            let mut detach: Option<String> = None;
            let mut rebind_image: Option<String> = None;
            egui::Window::new("外部参照与图像路径")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(540.0);
                    ui.label(egui::RichText::new("外部参照").strong());
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            if xrefs.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无外部参照")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for record in &xrefs {
                                let path = std::path::Path::new(&record.path);
                                let exists = path.is_file();
                                let ext = path
                                    .extension()
                                    .and_then(|value| value.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                let supported = ext == "dxf" || ext == "rcad";
                                let status = if !exists {
                                    "文件缺失"
                                } else if !supported {
                                    "格式不支持"
                                } else {
                                    "正常"
                                };
                                ui.horizontal(|ui| {
                                    ui.label(format!("{}  [{}]", record.name, status));
                                    ui.label(
                                        egui::RichText::new(&record.path)
                                            .size(10.0)
                                            .color(crate::settings::text_dim()),
                                    );
                                    if ui
                                        .add_enabled(exists && supported, egui::Button::new("重载"))
                                        .clicked()
                                    {
                                        reload = Some(record.name.clone());
                                    }
                                    if ui.button("重新绑定…").clicked() {
                                        rebind = Some(record.name.clone());
                                    }
                                    if ui.button("分离").clicked() {
                                        detach = Some(record.name.clone());
                                    }
                                });
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("附着外部参照…").clicked() {
                            attach = true;
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("图像参照").strong());
                        if missing_images > 0 {
                            ui.label(
                                egui::RichText::new(format!("缺失 {missing_images} 个"))
                                    .size(11.0)
                                    .color(crate::settings::warn_color()),
                            );
                        }
                    });
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            if images.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无图像参照")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for (path, count) in &images {
                                let exists = std::path::Path::new(path).is_file();
                                ui.horizontal(|ui| {
                                    let status = if exists { "正常" } else { "文件缺失" };
                                    ui.label(format!("[{status}] ×{count}"));
                                    ui.label(
                                        egui::RichText::new(path)
                                            .size(10.0)
                                            .color(crate::settings::text_dim()),
                                    );
                                    if ui.button("重新定位…").clicked() {
                                        rebind_image = Some(path.clone());
                                    }
                                });
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                });
            if attach {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("CAD 图纸 (.rcad/.dxf)", &["rcad", "dxf"])
                    .pick_file()
                {
                    self.attach_xref_file(ctx, &path);
                }
            }
            if let Some(name) = reload {
                self.reload_xref(ctx, &name);
            }
            if let Some(name) = rebind {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("CAD 图纸 (.rcad/.dxf)", &["rcad", "dxf"])
                    .pick_file()
                {
                    self.rebind_xref(ctx, &name, &path);
                }
            }
            if let Some(old_path) = rebind_image {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        "图像 (.png/.jpg/.jpeg/.bmp/.gif/.webp/.pdf)",
                        &["png", "jpg", "jpeg", "bmp", "gif", "webp", "pdf"],
                    )
                    .pick_file()
                {
                    self.rebind_image_path(ctx, &old_path, &path);
                }
            }
            if let Some(name) = detach {
                self.detach_xref(&name);
            }
            if close {
                self.xref_dialog = false;
            }
        }

        // ---------- 几何约束 ----------
        if self.geo_constraint_dialog {
            let candidates = self.geometric_constraint_candidates();
            let mut picked: Option<cad_core::ConstraintKind> = None;
            let mut close = false;
            egui::Window::new("几何约束")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    if candidates.is_empty() {
                        ui.label("请选择 1 条直线，或 2 个可约束对象（直线/圆/圆弧/多段线）");
                    } else {
                        ui.label("为当前选择添加以下几何约束：");
                        ui.horizontal_wrapped(|ui| {
                            for (label, kind) in &candidates {
                                if ui.button(*label).clicked() {
                                    picked = Some(kind.clone());
                                }
                            }
                        });
                    }
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if let Some(kind) = picked {
                self.geo_constraint_dialog = false;
                if self.add_constraint_and_solve(vec![Constraint::geometric(kind)]) {
                    self.toast_message(ctx, "已添加几何约束并求解");
                }
            } else if close {
                self.geo_constraint_dialog = false;
            }
        }

        // ---------- 尺寸约束 ----------
        if self.dim_constraint_dialog.is_some() {
            let mut submit = false;
            let mut cancel = false;
            if let Some(dialog) = self.dim_constraint_dialog.as_mut() {
                egui::Window::new("尺寸约束")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        for (index, option) in dialog.options.iter().enumerate() {
                            let label =
                                format!("{}（当前 {:.3}）", option.label, option.default_value);
                            if ui
                                .selectable_label(dialog.selected == index, label)
                                .clicked()
                            {
                                dialog.selected = index;
                                dialog.expression = format!("{:.3}", option.default_value);
                                dialog.error = None;
                            }
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label("表达式 / 数值");
                            ui.add(
                                egui::TextEdit::singleline(&mut dialog.expression)
                                    .desired_width(200.0)
                                    .font(FontId::monospace(11.5)),
                            );
                        });
                        ui.label(
                            egui::RichText::new(
                                "支持数字、参数名、+ - * / ( ) 与 sqrt/sin/cos/tan/abs/pi",
                            )
                            .size(10.0)
                            .color(crate::settings::text_dim()),
                        );
                        if let Some(error) = &dialog.error {
                            ui.colored_label(crate::settings::warn_color(), error);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("确定").clicked() {
                                submit = true;
                            }
                            if ui.button("取消").clicked() {
                                cancel = true;
                            }
                        });
                    });
            }
            if cancel {
                self.dim_constraint_dialog = None;
            } else if submit {
                if let Some(mut state) = self.dim_constraint_dialog.take() {
                    let expr = state.expression.trim().to_string();
                    if expr.is_empty() {
                        state.error = Some("请输入数值或表达式".to_string());
                        self.dim_constraint_dialog = Some(state);
                    } else if let Err(error) = evaluate_expression(&expr, self.doc.parameters()) {
                        state.error = Some(format!("表达式无效: {error}"));
                        self.dim_constraint_dialog = Some(state);
                    } else if let Some(option) = state.options.get(state.selected).cloned() {
                        let constraint = Constraint::dimensional(option.kind, expr);
                        if self.add_constraint_and_solve(vec![constraint]) {
                            self.toast_message(ctx, "已添加尺寸约束并求解");
                        } else {
                            state.error = Some(self.status.clone());
                            self.dim_constraint_dialog = Some(state);
                        }
                    }
                }
            }
        }

        // ---------- 删除约束 ----------
        if self.constraint_delete_dialog {
            let constraints = self.doc.constraints().to_vec();
            let parameters = self.doc.parameters().to_vec();
            let selected_uuids: Vec<uuid::Uuid> = self
                .selection
                .iter()
                .filter_map(|id| self.doc.entity(*id).map(|e| e.persistent_id()))
                .collect();
            let mut remove_one: Option<usize> = None;
            let mut remove_selected = false;
            let mut close = false;
            egui::Window::new("删除约束")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(420.0);
                    ui.horizontal(|ui| {
                        ui.label(format!("当前共 {} 条约束", constraints.len()));
                        if !selected_uuids.is_empty() && ui.button("删除选中对象的约束").clicked()
                        {
                            remove_selected = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            if constraints.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无约束")
                                        .size(11.0)
                                        .color(crate::settings::text_dim()),
                                );
                            }
                            for (index, constraint) in constraints.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(constraint_description(constraint, &parameters));
                                    if ui.button("删除").clicked() {
                                        remove_one = Some(index);
                                    }
                                });
                            }
                        });
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if remove_selected {
                let indices: Vec<usize> = constraints
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| selected_uuids.iter().any(|u| c.kind.uses_entity(*u)))
                    .map(|(i, _)| i)
                    .collect();
                self.remove_constraint_indices(indices);
            }
            if let Some(index) = remove_one {
                self.remove_constraint_indices(vec![index]);
            }
            if close {
                self.constraint_delete_dialog = false;
            }
        }

        // ---------- 参数管理器 ----------
        if self.parameter_dialog {
            let parameters = self.doc.parameters().to_vec();
            let evaluated = cad_core::evaluate_parameters(&parameters).ok();
            let mut save = false;
            let mut remove: Option<String> = None;
            let mut edit: Option<(String, String)> = None;
            let mut close = false;
            egui::Window::new("参数管理器")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(460.0);
                    ui.label(
                        egui::RichText::new(
                            "命名参数可由表达式驱动（+ - * / ( )，sqrt/sin/cos/tan/abs/ceil/floor/round/pi），尺寸约束可引用参数名",
                        )
                        .size(10.0)
                        .color(crate::settings::text_dim()),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            if parameters.is_empty() {
                                ui.label(
                                    egui::RichText::new("暂无参数").size(11.0).color(crate::settings::text_dim()),
                                );
                            }
                            for parameter in &parameters {
                                ui.horizontal(|ui| {
                                    ui.label(format!(
                                        "{} = {}",
                                        parameter.name, parameter.expression
                                    ));
                                    if let Some(value) = evaluated
                                        .as_ref()
                                        .and_then(|map| map.get(parameter.name.trim()))
                                    {
                                        ui.label(
                                            egui::RichText::new(format!("→ {value:.4}"))
                                                .color(crate::settings::accent()),
                                        );
                                    }
                                    if ui.button("编辑").clicked() {
                                        edit = Some((
                                            parameter.name.clone(),
                                            parameter.expression.clone(),
                                        ));
                                    }
                                    if ui.button("删除").clicked() {
                                        remove = Some(parameter.name.clone());
                                    }
                                });
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("名称");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.param_name)
                                .desired_width(100.0)
                                .font(FontId::monospace(11.0)),
                        );
                        ui.label("表达式");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.param_expr)
                                .desired_width(170.0)
                                .font(FontId::monospace(11.0)),
                        );
                        if ui.button("保存").clicked() {
                            save = true;
                        }
                    });
                    if let Some(error) = &self.param_error {
                        ui.colored_label(crate::settings::warn_color(), error);
                    }
                    ui.separator();
                    if ui.button("关闭").clicked() {
                        close = true;
                    }
                });
            if let Some((name, expression)) = edit {
                self.param_name = name;
                self.param_expr = expression;
                self.param_error = None;
            }
            if save {
                let parameter = Parameter {
                    name: self.param_name.trim().to_string(),
                    expression: self.param_expr.trim().to_string(),
                };
                match self.doc.transact(|tx| tx.save_parameter(parameter)) {
                    Ok(()) => {
                        self.param_error = None;
                        self.param_name.clear();
                        self.param_expr.clear();
                        let _ = self.solve_constraints_now();
                        self.toast_message(ctx, "参数已保存并驱动约束求解");
                    }
                    Err(error) => {
                        self.param_error = Some(format!("保存失败: {error}"));
                    }
                }
            }
            if let Some(name) = remove {
                match self.doc.transact(|tx| tx.remove_parameter(&name)) {
                    Ok(()) => {
                        self.param_error = None;
                        let _ = self.solve_constraints_now();
                    }
                    Err(error) => {
                        self.param_error = Some(format!("删除失败: {error}"));
                    }
                }
            }
            if close {
                self.parameter_dialog = false;
            }
        }

        let toast_enabled = crate::settings::show_toast();
        let toast_duration = crate::settings::toast_duration();
        if toast_enabled {
            if let Some((text, until)) = self.toast.clone() {
                let now = ctx.input(|i| i.time);
                if now <= until {
                    let screen = ctx.screen_rect();
                    let painter = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::new("toast_layer"),
                    ));
                    let animate = crate::settings::animations_enabled();
                    let age = now - (until - toast_duration);
                    let remain = until - now;
                    let t_in = if animate {
                        ease_smooth((age / 0.18) as f32)
                    } else {
                        1.0
                    };
                    let t_out = if animate {
                        ease_smooth((remain / 0.24) as f32)
                    } else {
                        1.0
                    };
                    let alpha = (t_in * t_out).clamp(0.0, 1.0);
                    let slide = (1.0 - t_in) * 10.0;
                    let fg = crate::settings::text_hi().gamma_multiply(alpha);
                    let galley = painter.layout_no_wrap(text, FontId::proportional(11.5), fg);
                    let size = galley.size() + vec2(36.0, 14.0);
                    let rect = Rect::from_min_size(
                        pos2(
                            screen.center().x - size.x * 0.5,
                            screen.bottom() - 78.0 - size.y + slide,
                        ),
                        size,
                    );
                    painter.rect_filled(rect, 3, crate::settings::pill_bg().gamma_multiply(alpha));
                    painter.rect_stroke(
                        rect,
                        3,
                        Stroke::new(1.0_f32, crate::settings::border().gamma_multiply(alpha)),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(rect.min + vec2(18.0, 7.0), galley, fg);
                    let repaint_ms = if animate && (age < 0.18 || remain < 0.24) {
                        16
                    } else {
                        120
                    };
                    ctx.request_repaint_after(std::time::Duration::from_millis(repaint_ms));
                } else {
                    self.toast = None;
                }
            }
        }
    }

    // ---------- 画布 HUD 叠加层 ----------
    pub(crate) fn draw_canvas_hud(
        &mut self,
        _ctx: &egui::Context,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        canvas: [f64; 2],
        hover_world: Option<Point2>,
    ) {
        // HUD 交互区域判定（供画布点击穿透跳过）
        let zoom_rect = hud_regions(rect);

        // 1. 坐标 HUD（左上，按文档单位与小数位显示）
        if crate::settings::show_coord_hud() {
            let world = hover_world.unwrap_or_else(|| pt(0.0, 0.0));
            let units = self.doc.units();
            let decimals = units.decimals as usize;
            let x_text = format!("{:.*}", decimals, units.unit.from_millimeters(world.x));
            let y_text = format!("{:.*}", decimals, units.unit.from_millimeters(world.y));
            let z_text = format!("{:.*}", decimals, 0.0_f64);
            let suffix = units.unit.symbol();
            let suffix_pad = if suffix.is_empty() {
                "    ".to_string()
            } else {
                format!(" {suffix}   ")
            };
            let parts: [(&str, Color32, FontId); 8] = [
                ("X ", crate::settings::text_dim(), FontId::monospace(11.0)),
                (&x_text, crate::settings::text_hi(), FontId::monospace(11.0)),
                (
                    &suffix_pad,
                    crate::settings::text_dim(),
                    FontId::monospace(11.0),
                ),
                ("Y ", crate::settings::text_dim(), FontId::monospace(11.0)),
                (&y_text, crate::settings::text_hi(), FontId::monospace(11.0)),
                (
                    &suffix_pad,
                    crate::settings::text_dim(),
                    FontId::monospace(11.0),
                ),
                ("Z ", crate::settings::text_dim(), FontId::monospace(11.0)),
                (&z_text, crate::settings::text_hi(), FontId::monospace(11.0)),
            ];
            draw_hud_text(painter, rect.left_top() + vec2(12.0, 12.0), &parts);
        }

        // 1b. 测量结果（只读浮层）
        if crate::settings::show_measure_overlay() {
            if let Some(result) = &self.measure_result {
                let parts: [(&str, Color32, FontId); 2] = [
                    ("测量  ", crate::settings::accent(), FontId::monospace(11.0)),
                    (
                        result.as_str(),
                        crate::settings::text_hi(),
                        FontId::monospace(11.0),
                    ),
                ];
                draw_hud_text(painter, rect.left_top() + vec2(12.0, 42.0), &parts);
            }
        }

        // 2. 轴标（左下）
        if crate::settings::show_axis() {
            let origin = pos2(rect.left() + 14.0 + 14.0, rect.bottom() - 14.0 - 14.0);
            let line = Stroke::new(1.2_f32, Color32::from_rgb(143, 143, 143));
            let axis_len = 30.0_f32;
            painter.line_segment([origin, pos2(origin.x + axis_len, origin.y)], line);
            painter.line_segment([origin, pos2(origin.x, origin.y - axis_len)], line);
            let x_tip = pos2(origin.x + axis_len + 2.0, origin.y);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    x_tip,
                    pos2(x_tip.x - 5.0, x_tip.y - 2.2),
                    pos2(x_tip.x - 5.0, x_tip.y + 2.2),
                ],
                Color32::from_rgb(143, 143, 143),
                Stroke::NONE,
            ));
            let y_tip = pos2(origin.x, origin.y - axis_len - 2.0);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    y_tip,
                    pos2(y_tip.x - 2.2, y_tip.y + 5.0),
                    pos2(y_tip.x + 2.2, y_tip.y + 5.0),
                ],
                Color32::from_rgb(143, 143, 143),
                Stroke::NONE,
            ));
            painter.text(
                origin + vec2(axis_len + 5.0, 3.0),
                egui::Align2::LEFT_CENTER,
                "X",
                FontId::monospace(8.5),
                Color32::from_rgb(122, 122, 122),
            );
            painter.text(
                origin + vec2(-4.0, -axis_len - 6.0),
                egui::Align2::CENTER_CENTER,
                "Y",
                FontId::monospace(8.5),
                Color32::from_rgb(122, 122, 122),
            );
            painter.circle_filled(origin, 2.0, crate::settings::accent());
        }

        // 4. 缩放按钮组（右下）
        if crate::settings::show_zoom_buttons() {
            painter.rect_filled(zoom_rect, 3, crate::settings::pill_bg());
            painter.rect_stroke(
                zoom_rect,
                3,
                Stroke::new(1.0_f32, crate::settings::border()),
                egui::StrokeKind::Inside,
            );
            let actions: [(Icon, &str); 4] = [
                (Icon::ZoomIn, "放大"),
                (Icon::ZoomOut, "缩小"),
                (Icon::Extents, "范围缩放"),
                (Icon::SelRect, "窗口缩放"),
            ];
            for (index, (icon, hint)) in actions.iter().enumerate() {
                let top = zoom_rect.top() + 2.0 + index as f32 * 26.0;
                let btn = Rect::from_min_size(pos2(zoom_rect.left() + 0.0, top), vec2(28.0, 25.0));
                if index > 0 {
                    painter.line_segment(
                        [
                            pos2(zoom_rect.left(), top - 0.5),
                            pos2(zoom_rect.right(), top - 0.5),
                        ],
                        Stroke::new(1.0_f32, crate::settings::border()),
                    );
                }
                let response = ui
                    .interact(btn, ui.id().with(("hud_zoom", index)), egui::Sense::click())
                    .on_hover_text(*hint);
                let hover_t = anim_bool(
                    ui.ctx(),
                    ("hud_zoom_hover", index),
                    response.hovered(),
                    0.12,
                );
                if hover_t > 0.001 {
                    painter.rect_filled(
                        btn.shrink(1.0),
                        2,
                        crate::settings::panel2().gamma_multiply(hover_t),
                    );
                }
                icons::draw(
                    painter,
                    btn.shrink(7.5),
                    *icon,
                    mix_color(
                        crate::settings::text_muted(),
                        crate::settings::text_primary(),
                        hover_t,
                    ),
                );
                if response.clicked() {
                    let center = [canvas[0] * 0.5, canvas[1] * 0.5];
                    match index {
                        0 => self.camera.zoom_at_screen(1.25, center, canvas),
                        1 => self.camera.zoom_at_screen(0.8, center, canvas),
                        2 => self.pending_fit = true,
                        _ => self.begin_window_zoom(),
                    }
                }
            }
        }
    }

    pub(crate) fn open_style_manager(&mut self, kind: StyleKind) {
        let mut state = StyleManagerState::new(kind);
        match kind {
            StyleKind::Text => {
                if let Some(style) = self.doc.current_text_style().cloned() {
                    state.name = style.name;
                    state.height = style.height;
                    state.width_factor = style.width_factor;
                    state.oblique_angle = style.oblique_angle;
                }
            }
            StyleKind::Dimension => {
                if let Some(entry) = self.doc.current_dimension_style().cloned() {
                    state.name = entry.name;
                    state.height = entry.style.text_height;
                    state.arrow_size = entry.style.arrow_size;
                    state.dimension_ext_offset = entry.style.extension_offset;
                    state.dimension_ext_overshoot = entry.style.extension_overshoot;
                    state.dimension_decimals = entry.style.decimal_places;
                }
            }
            StyleKind::Leader => {
                if let Some(style) = self.doc.current_leader_style().cloned() {
                    state.name = style.name;
                    state.arrow_size = style.arrow_size;
                    state.height = style.text_height;
                }
            }
            StyleKind::Table => {
                if let Some(style) = self.doc.current_table_style().cloned() {
                    state.name = style.name;
                    state.row_height = style.row_height;
                    state.col_width = style.col_width;
                    state.table_text_height = style.text_height;
                }
            }
        }
        self.style_manager = Some(state);
    }

    fn load_style_into_manager(&mut self, name: &str) {
        let Some(kind) = self.style_manager.as_ref().map(|state| state.kind) else {
            return;
        };
        match kind {
            StyleKind::Text => {
                let loaded = self
                    .doc
                    .text_styles()
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .cloned();
                if let Some(style) = loaded {
                    if let Some(state) = self.style_manager.as_mut() {
                        state.name = style.name;
                        state.font_family = style.font_family;
                        state.height = style.height;
                        state.width_factor = style.width_factor;
                        state.oblique_angle = style.oblique_angle;
                        state.error = None;
                    }
                }
            }
            StyleKind::Dimension => {
                let loaded = self
                    .doc
                    .dimension_styles()
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .cloned();
                if let Some(entry) = loaded {
                    if let Some(state) = self.style_manager.as_mut() {
                        state.name = entry.name;
                        state.height = entry.style.text_height;
                        state.arrow_size = entry.style.arrow_size;
                        state.dimension_ext_offset = entry.style.extension_offset;
                        state.dimension_ext_overshoot = entry.style.extension_overshoot;
                        state.dimension_decimals = entry.style.decimal_places;
                        state.error = None;
                    }
                }
            }
            StyleKind::Leader => {
                let loaded = self
                    .doc
                    .leader_styles()
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .cloned();
                if let Some(style) = loaded {
                    if let Some(state) = self.style_manager.as_mut() {
                        state.name = style.name;
                        state.arrow_size = style.arrow_size;
                        state.height = style.text_height;
                        state.error = None;
                    }
                }
            }
            StyleKind::Table => {
                let loaded = self
                    .doc
                    .table_styles()
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .cloned();
                if let Some(style) = loaded {
                    if let Some(state) = self.style_manager.as_mut() {
                        state.name = style.name;
                        state.row_height = style.row_height;
                        state.col_width = style.col_width;
                        state.table_text_height = style.text_height;
                        state.error = None;
                    }
                }
            }
        }
    }

    pub(crate) fn draw_constraints(&self, painter: &egui::Painter, rect: Rect) {
        let parameters = self.doc.parameters();
        for constraint in self.doc.constraints() {
            let Some((symbol, anchor)) = constraint_badge(&self.doc, constraint, parameters) else {
                continue;
            };
            let screen = self.world_to_screen(anchor, &rect) + vec2(10.0, -12.0);
            if !rect.expand(40.0).contains(screen) {
                continue;
            }
            let galley = painter.layout_no_wrap(
                symbol,
                FontId::proportional(10.5),
                Color32::from_rgb(200, 226, 250),
            );
            let badge = Rect::from_min_size(screen, galley.size() + vec2(10.0, 4.0));
            painter.rect_filled(badge, 3, Color32::from_rgba_unmultiplied(28, 46, 64, 235));
            painter.rect_stroke(
                badge,
                3,
                Stroke::new(1.0_f32, crate::settings::accent_dim()),
                egui::StrokeKind::Inside,
            );
            painter.galley(badge.min + vec2(5.0, 2.0), galley, Color32::WHITE);
        }
    }

    pub(crate) fn draw_markups(&self, painter: &egui::Painter, rect: Rect) {
        for (index, markup) in self.doc.markups().iter().enumerate() {
            let pos = self.world_to_screen(markup.position, &rect);
            if !rect.expand(40.0).contains(pos) {
                continue;
            }
            painter.circle_filled(pos, 9.0, Color32::from_rgb(224, 150, 60));
            painter.circle_stroke(
                pos,
                9.0,
                Stroke::new(1.0_f32, Color32::from_rgb(255, 220, 160)),
            );
            painter.text(
                pos + vec2(0.0, -0.5),
                egui::Align2::CENTER_CENTER,
                format!("{}", index + 1),
                FontId::proportional(10.0),
                Color32::from_rgb(20, 20, 20),
            );
            let galley = painter.layout_no_wrap(
                markup.text.clone(),
                FontId::proportional(11.0),
                crate::settings::text_hi(),
            );
            let box_rect =
                Rect::from_min_size(pos + vec2(13.0, -12.0), galley.size() + vec2(12.0, 8.0));
            painter.rect_filled(
                box_rect,
                3,
                Color32::from_rgba_unmultiplied(30, 30, 30, 232),
            );
            painter.rect_stroke(
                box_rect,
                3,
                Stroke::new(1.0_f32, crate::settings::border()),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                box_rect.min + vec2(6.0, 4.0),
                galley,
                crate::settings::text_hi(),
            );
        }
    }

    pub(crate) fn begin_window_zoom(&mut self) {
        self.zoom_window = true;
        self.command = Command::None;
        self.current_snap = None;
        self.box_select = None;
        self.grip_drag = None;
        self.measure_result = None;
        self.status = "窗口缩放：拖拽框选要放大的区域（Esc 取消）".to_string();
    }

    // ---------- 动态输入浮层 ----------
    pub(crate) fn ui_dynamic_input(&mut self, ctx: &egui::Context) {
        let base = self.active_base_point();
        let Some(base) = base.filter(|_| self.dyn_input_on) else {
            if self.dyn_input_editing {
                self.dyn_input_editing = false;
                self.dyn_input_buf.clear();
                self.dyn_input_anchor = None;
            }
            return;
        };
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let anchor = if self.dyn_input_editing {
            self.dyn_input_anchor.or(pointer)
        } else {
            pointer
        };
        let Some(anchor) = anchor else { return };
        let screen = ctx.screen_rect();
        let x = (anchor.x + 18.0)
            .min(screen.right() - 200.0)
            .max(screen.left() + 4.0);
        let y = (anchor.y + 18.0)
            .min(screen.bottom() - 90.0)
            .max(screen.top() + 4.0);
        let mut cancel = false;
        let mut commit = false;
        egui::Area::new(egui::Id::new("dyn_input_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(crate::settings::bg_input())
                    .stroke(Stroke::new(1.0_f32, crate::settings::accent_dim()))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new("动态")
                                    .size(10.0)
                                    .color(crate::settings::accent()),
                            );
                            if self.dyn_input_editing {
                                let response = ui.add(
                                    egui::TextEdit::singleline(&mut self.dyn_input_buf)
                                        .id(egui::Id::new("dyn_input_edit"))
                                        .frame(false)
                                        .desired_width(140.0)
                                        .font(FontId::monospace(11.5))
                                        .text_color(crate::settings::text_hi())
                                        .hint_text("x,y 或 @dx,dy"),
                                );
                                if !response.has_focus() {
                                    response.request_focus();
                                }
                                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                    cancel = true;
                                }
                                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    commit = true;
                                }
                            } else {
                                let world = self.cursor_world.unwrap_or(base);
                                ui.label(
                                    egui::RichText::new(format!("{:.3}, {:.3}", world.x, world.y))
                                        .monospace()
                                        .size(11.5)
                                        .color(crate::settings::text_hi()),
                                );
                            }
                        });
                    });
            });
        if cancel {
            self.dyn_input_editing = false;
            self.dyn_input_buf.clear();
            self.dyn_input_anchor = None;
        } else if commit {
            let raw = self.dyn_input_buf.clone();
            self.submit_dyn_input(&raw, base);
        }
    }

    // ---------- 二级弹窗：添加模型 ----------
    pub(crate) fn ui_agent_add_model_dialog(&mut self, ctx: &egui::Context) {
        if !self.options_dialog {
            self.agent_add_model_dialog = None;
            return;
        }
        let Some(mut dlg) = self.agent_add_model_dialog.take() else {
            return;
        };
        let mut close = false;
        let mut add = false;
        let mut start_query = false;
        egui::Window::new("添加模型")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(
                    egui::RichText::new("Base URL")
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut dlg.base_url)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://api.openai.com/v1"),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("API Key")
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut dlg.api_key)
                        .password(true)
                        .desired_width(f32::INFINITY)
                        .hint_text("sk-...（本地服务可留空）"),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("模型名称（可手动输入，或从下方查询结果中选择）")
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut dlg.model_name)
                        .desired_width(f32::INFINITY)
                        .hint_text("例如 deepseek-chat / gpt-4o-mini"),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let can_query = !self.model_fetch_pending && !dlg.base_url.trim().is_empty();
                    let query_label = if self.model_fetch_pending {
                        "正在查询…"
                    } else {
                        "查询支持的模型"
                    };
                    if ui
                        .add_enabled(can_query, egui::Button::new(query_label))
                        .clicked()
                    {
                        start_query = true;
                    }
                });
                if let Some(error) = self.model_fetch_error.clone() {
                    ui.colored_label(crate::settings::warn_color(), error);
                }
                if !self.fetched_models.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "查询到 {} 个模型，点击选择：",
                            self.fetched_models.len()
                        ))
                        .size(10.5)
                        .color(crate::settings::text_muted()),
                    );
                    let fetched = self.fetched_models.clone();
                    egui::ScrollArea::vertical()
                        .id_salt("add_model_fetch_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for model in fetched {
                                let selected = dlg.model_name == model;
                                if ui
                                    .selectable_label(
                                        selected,
                                        egui::RichText::new(&model).monospace().size(11.0),
                                    )
                                    .clicked()
                                {
                                    dlg.model_name = model;
                                }
                            }
                        });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let can_add =
                        !dlg.base_url.trim().is_empty() && !dlg.model_name.trim().is_empty();
                    if ui
                        .add_enabled(can_add, egui::Button::new("添加模型"))
                        .clicked()
                    {
                        add = true;
                    }
                    if ui.button("取消").clicked() {
                        close = true;
                    }
                });
            });
        if start_query {
            self.start_model_fetch(ctx, &dlg.base_url, &dlg.api_key);
        }
        if add {
            let entry = crate::settings::AgentModelEntry {
                base_url: dlg.base_url.trim().to_string(),
                api_key: dlg.api_key.trim().to_string(),
                model: dlg.model_name.trim().to_string(),
            };
            let mut st = crate::settings::get();
            let existing = st
                .agent_models
                .iter()
                .position(|item| item.model == entry.model && item.base_url == entry.base_url);
            if let Some(index) = existing {
                st.agent_models[index] = entry;
                st.agent_selected = index;
            } else {
                st.agent_models.push(entry);
                st.agent_selected = st.agent_models.len() - 1;
            }
            crate::settings::store(st);
            close = true;
            self.fetched_models.clear();
            self.model_fetch_error = None;
        }
        if close {
            self.agent_add_model_dialog = None;
            self.fetched_models.clear();
            self.model_fetch_error = None;
        } else {
            self.agent_add_model_dialog = Some(dlg);
        }
    }

    // ---------- 退出确认与自动保存恢复 ----------
    pub(crate) fn ui_lifecycle_dialogs(&mut self, ctx: &egui::Context) {
        if !self.recovery_files.is_empty() {
            let files = self.recovery_files.clone();
            let mut restore_path: Option<PathBuf> = None;
            let mut delete_path: Option<PathBuf> = None;
            let mut delete_all = false;
            egui::Window::new("恢复自动保存")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_width(480.0);
                    ui.label("检测到以下上次自动保存的恢复文件：");
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("recovery_files_scroll")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for path in &files {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        let name = path
                                            .file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("autosave.rcad");
                                        ui.label(
                                            egui::RichText::new(name)
                                                .size(11.0)
                                                .monospace()
                                                .color(crate::settings::text_primary()),
                                        );
                                        let size =
                                            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{:.1} KB · {}",
                                                size as f64 / 1024.0,
                                                path.display()
                                            ))
                                            .size(9.5)
                                            .color(crate::settings::text_dim()),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("删除").clicked() {
                                                delete_path = Some(path.clone());
                                            }
                                            if ui.small_button("恢复").clicked() {
                                                restore_path = Some(path.clone());
                                            }
                                        },
                                    );
                                });
                                ui.add_space(2.0);
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("全部忽略并删除").clicked() {
                            delete_all = true;
                        }
                        ui.label(
                            egui::RichText::new("恢复后建议另存为工程文件")
                                .size(10.0)
                                .color(crate::settings::text_dim()),
                        );
                    });
                });
            if let Some(path) = restore_path {
                if self.restore_recovered_document(&path) {
                    self.recovery_files.clear();
                } else {
                    let _ = std::fs::remove_file(&path);
                    self.recovery_files.retain(|item| item != &path);
                }
            }
            if let Some(path) = delete_path {
                let _ = std::fs::remove_file(&path);
                self.recovery_files.retain(|item| item != &path);
            }
            if delete_all {
                for path in &self.recovery_files {
                    let _ = std::fs::remove_file(path);
                }
                self.recovery_files.clear();
                self.status = "已忽略并删除自动保存恢复文件".to_string();
            }
        }

        if self.close_confirm_open {
            let doc_title = match &self.current_path {
                Some(path) => path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("未保存")
                    .to_string(),
                None => "未命名图纸".to_string(),
            };
            let mut action = 0u8;
            egui::Window::new("未保存的更改")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("“{doc_title}”有尚未保存的修改，退出前是否保存？"));
                    if self.any_inactive_tab_dirty() {
                        ui.label(
                            egui::RichText::new(
                                "其他标签页也有未保存修改；已命名的图纸会一并保存，未命名标签页需先手动保存。",
                            )
                            .size(10.5)
                            .color(crate::settings::warn_color()),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("保存并退出").clicked() {
                            action = 1;
                        }
                        if ui.button("不保存退出").clicked() {
                            action = 2;
                        }
                        if ui.button("取消").clicked() {
                            action = 3;
                        }
                    });
                });
            match action {
                1 => {
                    if self.save_all_open_tabs() {
                        self.close_confirm_open = false;
                        self.allow_close = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                2 => {
                    self.remove_current_autosave();
                    self.close_confirm_open = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                3 => {
                    self.close_confirm_open = false;
                }
                _ => {}
            }
        }
    }

    // ---------- 动作派发 ----------
    fn perform(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Tool(kind) => self.set_tool(kind),
            Act::NewDoc => self.new_tab(ctx),
            Act::Open => self.open_dialog(ctx),
            Act::Save => {
                self.save_current();
            }
            Act::Export => self.export_dxf_dialog(),
            Act::Print => self.print_preview = true,
            Act::PrintDirect => self.print_document_dialog(ctx),
            Act::Undo => self.undo(),
            Act::Redo => self.redo(),
            Act::ZoomFit => self.pending_fit = true,
            Act::ZoomIn => {
                let center = [self.last_canvas[0] * 0.5, self.last_canvas[1] * 0.5];
                self.camera.zoom_at_screen(1.25, center, self.last_canvas);
            }
            Act::ZoomOut => {
                let center = [self.last_canvas[0] * 0.5, self.last_canvas[1] * 0.5];
                self.camera.zoom_at_screen(0.8, center, self.last_canvas);
            }
            Act::ResetView => {
                self.camera = Camera2d::default();
                self.status = "已重置视图".to_string();
            }
            Act::WindowZoom => self.begin_window_zoom(),
            Act::ToggleGrid => {
                self.grid_on = !self.grid_on;
                let on = self.grid_on;
                self.toast_message(ctx, format!("栅格：{}", if on { "开启" } else { "关闭" }));
            }
            Act::ToggleOrtho => {
                self.ortho_on = !self.ortho_on;
                let on = self.ortho_on;
                self.toast_message(ctx, format!("正交：{}", if on { "开启" } else { "关闭" }));
            }
            Act::ToggleGridSnap => {
                self.grid_snap_on = !self.grid_snap_on;
                let on = self.grid_snap_on;
                self.toast_message(
                    ctx,
                    format!("栅格捕捉：{}", if on { "开启" } else { "关闭" }),
                );
            }
            Act::ToggleDynInput => {
                self.dyn_input_on = !self.dyn_input_on;
                let on = self.dyn_input_on;
                if !on {
                    self.dyn_input_editing = false;
                    self.dyn_input_buf.clear();
                    self.dyn_input_anchor = None;
                }
                self.toast_message(
                    ctx,
                    format!("动态输入：{}", if on { "开启" } else { "关闭" }),
                );
            }
            Act::SaveAs => {
                self.save_as();
            }
            Act::ImportDxf => {
                self.import_dxf_dialog(ctx);
            }
            Act::NewLayer => {
                self.add_new_layer();
            }
            Act::OpenOptions => self.options_dialog = true,
            Act::OpenAgent => {
                self.right_panel_open = true;
                self.agent.open = true;
                self.right_tab_system = false;
                self.agent.unread = false;
            }
            Act::OpenUnits => self.units_dialog = true,
            Act::OpenPageSetup => self.page_setup_dialog = true,
            Act::PublishPdf => {
                let default_name = self
                    .current_path
                    .as_ref()
                    .and_then(|path| path.file_stem())
                    .and_then(|stem| stem.to_str())
                    .map(|stem| format!("{stem}.pdf"))
                    .unwrap_or_else(|| "rustcad.pdf".to_string());
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(default_name)
                    .add_filter("PDF", &["pdf"])
                    .save_file()
                {
                    let layouts = !self.doc.layouts().is_empty();
                    let layouts_count = self.doc.layouts().len();
                    let description = if layouts {
                        "发布多页布局 PDF"
                    } else {
                        "发布 PDF"
                    };
                    let success = if layouts {
                        format!("已发布 PDF（{layouts_count} 个布局）: {}", path.display())
                    } else {
                        format!("已发布 PDF: {}", path.display())
                    };
                    self.spawn_pdf_export(ctx, description, success, path, layouts);
                }
            }
            Act::Purge => self.purge_document(),
            Act::Audit => self.audit_document(),
            Act::OpenNamedViews => self.named_views_dialog = true,
            Act::OpenLayerStates => self.layer_states_dialog = true,
            Act::Regen => self.regenerate(),
            Act::OpenArray => self.open_array_dialog(ctx),
            Act::OpenChamferDialog => self.open_chamfer_dialog(ctx),
            Act::OpenFilletDialog => self.open_fillet_dialog(ctx),
            Act::JoinSelected => self.join_selection(ctx),
            Act::ExportImage => self.start_export_image(ctx),
            Act::OpenFieldDialog => self.field_dialog = true,
            Act::MarkupManager => self.markup_manager = true,
            Act::OpenStyleManager(kind) => self.open_style_manager(kind),
            Act::OpenXrefs => self.xref_dialog = true,
            Act::AttachImage => self.attach_image_dialog(ctx),
            Act::AttachPdfUnderlay => self.attach_pdf_underlay_dialog(ctx),
            Act::OpenLayouts => self.open_layout_dialog(),
            Act::OpenSheets => self.open_sheets_dialog(),
            Act::BatchPublish => self.batch_publish_files(ctx),
            Act::CompareDrawings => self.compare_dialog(ctx),
            Act::OpenGeoConstraints => {
                if self.selection.is_empty() {
                    self.toast_message(ctx, "请先选择对象，再添加几何约束");
                } else {
                    self.geo_constraint_dialog = true;
                }
            }
            Act::OpenDimConstraints => self.open_dim_constraint_dialog(ctx),
            Act::AutoConstraints => self.auto_constraints(ctx),
            Act::ToggleShowConstraints => {
                self.show_constraints = !self.show_constraints;
                let on = self.show_constraints;
                self.toast_message(
                    ctx,
                    format!("约束显示：{}", if on { "开启" } else { "关闭" }),
                );
            }
            Act::OpenDeleteConstraints => self.constraint_delete_dialog = true,
            Act::OpenParameters => {
                self.parameter_dialog = true;
                self.param_error = None;
            }
            Act::ToggleSnap => {
                self.snap_enabled = !self.snap_enabled;
                let on = self.snap_enabled;
                self.toast_message(
                    ctx,
                    format!("对象捕捉：{}", if on { "开启" } else { "关闭" }),
                );
            }
            Act::TogglePolar => {
                self.polar_on = !self.polar_on;
                let on = self.polar_on;
                self.toast_message(
                    ctx,
                    format!("极轴追踪：{}", if on { "开启" } else { "关闭" }),
                );
            }
            Act::CutClipboard => self.copy_clipboard(true),
            Act::CopyClipboard => self.copy_clipboard(false),
            Act::PasteClipboard => self.paste_clipboard(),
            Act::OpenBlockCreate => self.open_block_create_dialog(ctx),
            Act::OpenBlockInsert => self.open_block_insert_dialog(ctx),
            Act::ExplodeSelected => self.explode_selection(),
            Act::Placeholder(name) => {
                let msg =
                    if name.contains("已停靠") || name.contains("平移") || name.contains("中设置")
                    {
                        name.to_string()
                    } else {
                        format!("{name}：功能待实现")
                    };
                self.toast_message(ctx, msg);
            }
        }
    }
}

// ---------- 便捷函数 ----------

/// 画布内 HUD 缩放按钮组的可交互区域。
fn settings_header(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(title)
            .size(12.5)
            .strong()
            .color(crate::settings::text_hi()),
    );
    ui.add_space(6.0);
}

pub(crate) fn hud_regions(canvas_rect: Rect) -> Rect {
    if !crate::settings::show_zoom_buttons() {
        return Rect::NOTHING;
    }
    Rect::from_min_size(
        pos2(
            canvas_rect.right() - 14.0 - 28.0,
            canvas_rect.bottom() - 14.0 - 107.0,
        ),
        vec2(28.0, 107.0),
    )
}

fn ribbon_group(ui: &mut egui::Ui, _label: &str, count: usize, add: impl FnOnce(&mut egui::Ui)) {
    let width = count as f32 * 50.0 + (count as f32 - 1.0) * 2.0 + 4.0;
    ui.allocate_ui_with_layout(
        vec2(width, 70.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                ui.add_space(4.0);
                add(ui);
            });
        },
    );
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 68.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0, crate::settings::line_soft());
    ui.add_space(6.0);
}

fn ribbon_tool(
    ui: &mut egui::Ui,
    icon: Icon,
    caption: &str,
    active: bool,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(50.0, 62.0), egui::Sense::click());
    let hovered = response.hovered();
    let hover_t = anim_bool(
        ui.ctx(),
        response.id.with("tool_hover"),
        hovered && enabled,
        0.12,
    );
    let active_t = anim_bool(
        ui.ctx(),
        response.id.with("tool_active"),
        active && enabled,
        0.15,
    );
    let hover_alpha = hover_t * (1.0 - active_t);
    if hover_alpha > 0.001 {
        ui.painter().rect_filled(
            rect.shrink(1.0),
            3,
            crate::settings::panel2().gamma_multiply(hover_alpha),
        );
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            3,
            Stroke::new(
                1.0_f32,
                crate::settings::border().gamma_multiply(hover_alpha),
            ),
            egui::StrokeKind::Inside,
        );
    }
    if active_t > 0.001 {
        ui.painter().rect_filled(
            rect.shrink(1.0),
            3,
            crate::settings::accent_tint().gamma_multiply(active_t),
        );
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            3,
            Stroke::new(
                1.0_f32,
                crate::settings::accent_dim().gamma_multiply(active_t),
            ),
            egui::StrokeKind::Inside,
        );
    }
    let show_caption = crate::settings::show_ribbon_captions();
    let icon_color = if !enabled {
        crate::settings::text_dim()
    } else {
        let hover_color = mix_color(
            crate::settings::text_primary(),
            crate::settings::text_hi(),
            hover_t,
        );
        mix_color(hover_color, crate::settings::accent_light(), active_t)
    };
    let icon_size = crate::settings::ribbon_icon_size();
    let icon_cy = if show_caption {
        rect.top() + 21.0 + icon_size * 0.2
    } else {
        rect.center().y
    };
    let icon_rect =
        Rect::from_center_size(pos2(rect.center().x, icon_cy), vec2(icon_size, icon_size));
    icons::draw(ui.painter(), icon_rect, icon, icon_color);
    if show_caption {
        let cap_color = if !enabled {
            crate::settings::text_dim()
        } else {
            let hover_color = mix_color(
                crate::settings::text_muted(),
                crate::settings::text_primary(),
                hover_t,
            );
            mix_color(hover_color, crate::settings::text_primary(), active_t)
        };
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 10.0),
            egui::Align2::CENTER_CENTER,
            caption,
            FontId::proportional(10.0),
            cap_color,
        );
    }
    response
}

fn rail_button(ui: &mut egui::Ui, icon: Icon, active: bool, hint: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::click());
    let hovered = response.hovered();
    let hover_t = anim_bool(ui.ctx(), response.id.with("rail_hover"), hovered, 0.14);
    let active_t = anim_bool(ui.ctx(), response.id.with("rail_active"), active, 0.16);
    let hover_alpha = hover_t * (1.0 - active_t);
    if hover_alpha > 0.001 {
        ui.painter().rect_filled(
            rect,
            3,
            crate::settings::panel2().gamma_multiply(hover_alpha),
        );
    }
    if active_t > 0.001 {
        ui.painter().rect_filled(
            rect,
            3,
            crate::settings::accent_tint().gamma_multiply(active_t),
        );
    }
    let hover_color = mix_color(
        crate::settings::text_muted(),
        crate::settings::text_primary(),
        hover_t,
    );
    let color = mix_color(hover_color, crate::settings::accent(), active_t);
    icons::draw(ui.painter(), rect.shrink(6.0), icon, color);
    if active_t > 0.001 {
        let bar_h = 16.0 * active_t;
        let bar = Rect::from_min_size(
            pos2(rect.left() - 5.0, rect.center().y - bar_h * 0.5),
            vec2(2.0, bar_h),
        );
        ui.painter()
            .rect_filled(bar, 1, crate::settings::accent().gamma_multiply(active_t));
    }
    response.on_hover_text(hint)
}

fn selection_card(ui: &mut egui::Ui, icon: Icon, title: &str, subtitle: &str) {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(9, 9))
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(crate::settings::bg_input())
                .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(9, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(r, 3, crate::settings::accent_tint());
                        ui.painter().rect_stroke(
                            r,
                            3,
                            Stroke::new(1.0_f32, crate::settings::accent_dim()),
                            egui::StrokeKind::Inside,
                        );
                        icons::draw(ui.painter(), r.shrink(7.0), icon, crate::settings::accent());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(
                                egui::RichText::new(title)
                                    .size(11.5)
                                    .strong()
                                    .color(crate::settings::text_hi()),
                            );
                            ui.label(
                                egui::RichText::new(subtitle)
                                    .size(10.0)
                                    .monospace()
                                    .color(crate::settings::text_dim()),
                            );
                        });
                    });
                });
        });
}

fn prop_section_header(ui: &mut egui::Ui, open: &mut bool, title: &str) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::click());
    ui.painter().rect_filled(rect, 0, crate::settings::panel2());
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0_f32, crate::settings::line_soft()),
    );
    let caret = if *open { "▾" } else { "▸" };
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        caret,
        FontId::proportional(8.0),
        crate::settings::text_dim(),
    );
    ui.painter().text(
        pos2(rect.left() + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::proportional(10.5),
        crate::settings::text_hi(),
    );
    if response.clicked() {
        *open = !*open;
    }
}

fn value_row(ui: &mut egui::Ui, key: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.allocate_ui_with_layout(
            vec2(66.0, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(1.0);
                ui.label(
                    egui::RichText::new(key)
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
            },
        );
        let avail = ui.available_width().max(40.0);
        egui::Frame::NONE
            .fill(crate::settings::bg_input())
            .stroke(Stroke::new(1.0_f32, crate::settings::line_soft()))
            .corner_radius(3)
            .inner_margin(egui::Margin::symmetric(5, 1))
            .show(ui, |ui| {
                ui.set_min_size(vec2(avail - 12.0, 18.0));
                ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                add(ui);
            });
    });
}

/// 资源占用行：左侧名称、右侧数值、下方细进度条与说明文字。
fn resource_usage_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    detail: &str,
    ratio: f32,
    ready: bool,
) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(11.0)
                .color(crate::settings::text_muted()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(11.0)
                    .monospace()
                    .strong()
                    .color(crate::settings::text_hi()),
            );
        });
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 2.5, crate::settings::panel3());
    if ready && ratio > 0.0 {
        let clamped = ratio.clamp(0.0, 1.0);
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * clamped, rect.height()));
        let color = if clamped >= 0.85 {
            crate::settings::warn_color()
        } else {
            crate::settings::accent()
        };
        ui.painter().rect_filled(fill, 2.5, color);
    }
    if !detail.is_empty() {
        ui.label(
            egui::RichText::new(detail)
                .size(9.5)
                .color(crate::settings::text_dim()),
        );
    }
    ui.add_space(2.0);
}

/// 进程资源统计行：名称与右对齐的等宽数值。
fn sys_stat_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(label)
                .size(11.0)
                .color(crate::settings::text_muted()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(11.0)
                    .monospace()
                    .color(crate::settings::text_primary()),
            );
        });
    });
}

fn plain_row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.allocate_ui_with_layout(
            vec2(66.0, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(1.0);
                ui.label(
                    egui::RichText::new(key)
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
            },
        );
        ui.label(
            egui::RichText::new(value)
                .size(11.0)
                .monospace()
                .color(crate::settings::text_primary()),
        );
    });
}

fn plain_mono_row(ui: &mut egui::Ui, key: &str, value: &str) {
    plain_row(ui, key, value);
}

fn plain_hi_row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.allocate_ui_with_layout(
            vec2(66.0, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(1.0);
                ui.label(
                    egui::RichText::new(key)
                        .size(11.0)
                        .color(crate::settings::text_muted()),
                );
            },
        );
        ui.label(
            egui::RichText::new(value)
                .size(11.0)
                .monospace()
                .color(crate::settings::text_hi()),
        );
    });
}

fn swatch_button(ui: &mut egui::Ui, color: Color, text: &str) -> egui::Response {
    let width = ui.available_width().max(40.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 18.0), egui::Sense::click());
    let painter = ui.painter();
    let sw = Rect::from_min_size(
        pos2(rect.left() + 1.0, rect.center().y - 5.5),
        vec2(11.0, 11.0),
    );
    painter.rect_filled(sw, 2, to_color32(color));
    painter.rect_stroke(
        sw,
        2,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 56)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 18.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.0),
        crate::settings::text_primary(),
    );
    painter.text(
        pos2(rect.right() - 2.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        "▾",
        FontId::proportional(8.0),
        crate::settings::text_dim(),
    );
    response
}

fn row_combo<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    id: &str,
    selected: String,
    current: T,
    options: &[(T, String)],
) -> Option<T> {
    let mut chosen = current.clone();
    let mut picked = false;
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.weak_bg_fill = crate::settings::panel3();
        visuals.widgets.hovered.bg_fill = crate::settings::panel3();
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        ui.spacing_mut().button_padding = vec2(2.0, 1.0);
        ui.spacing_mut().interact_size = vec2(10.0, 18.0);
        egui::ComboBox::from_id_salt(id)
            .selected_text(
                egui::RichText::new(selected)
                    .size(11.0)
                    .color(crate::settings::text_primary()),
            )
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (value, label) in options {
                    if ui
                        .selectable_value(&mut chosen, value.clone(), label)
                        .clicked()
                    {
                        picked = true;
                    }
                }
            });
    });
    picked.then_some(chosen)
}

/// 用纯 Painter 绘制的 HUD 文本，返回占用宽度。
fn draw_hud_text(
    painter: &egui::Painter,
    top_left: Pos2,
    parts: &[(&str, Color32, FontId)],
) -> f32 {
    let pad = vec2(10.0, 4.0);
    let mut galleys = Vec::with_capacity(parts.len());
    let mut width = 0.0_f32;
    let mut height = 0.0_f32;
    for (text, color, font) in parts {
        let galley = painter.layout_no_wrap(text.to_string(), font.clone(), *color);
        width += galley.size().x;
        height = height.max(galley.size().y);
        galleys.push(galley);
    }
    let rect = Rect::from_min_size(top_left, vec2(width + pad.x * 2.0, height + pad.y * 2.0));
    painter.rect_filled(rect, 3, Color32::from_rgba_unmultiplied(26, 26, 26, 230));
    painter.rect_stroke(
        rect,
        3,
        Stroke::new(1.0_f32, crate::settings::border()),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + pad.x;
    for galley in galleys {
        let w = galley.size().x;
        let h = galley.size().y;
        painter.galley(
            pos2(x, rect.top() + pad.y + (height - h) * 0.5),
            galley,
            crate::settings::text_hi(),
        );
        x += w;
    }
    width
}

// ---------- 状态栏单元格 ----------

fn status_right_border(painter: &egui::Painter, rect: Rect) {
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0_f32, crate::settings::line_soft()),
    );
}

fn status_message_cell(ui: &mut egui::Ui, text: &str, problem: bool) {
    let font = FontId::proportional(10.5);
    let w = text_width(ui, text, font.clone()) + 28.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::hover());
    status_right_border(ui.painter(), rect);
    let dot = pos2(rect.left() + 12.0, rect.center().y);
    ui.painter().circle_filled(
        dot,
        2.5,
        if problem {
            crate::settings::warn_color()
        } else {
            crate::settings::accent()
        },
    );
    ui.painter().text(
        pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        if problem {
            crate::settings::warn_color()
        } else {
            crate::settings::text_primary()
        },
    );
}

fn status_kv_cell(ui: &mut egui::Ui, label: &str, value: &str, grow: bool) -> egui::Response {
    let font = FontId::monospace(10.5);
    let lw = text_width(ui, label, font.clone());
    let vw = text_width(ui, value, font.clone());
    let w = if grow { 180.0 } else { lw + vw + 34.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::hover());
    let painter = ui.painter();
    status_right_border(painter, rect);
    let hover_t = anim_bool(
        ui.ctx(),
        response.id.with("kv_hover"),
        response.hovered(),
        0.12,
    );
    if hover_t > 0.001 {
        painter.rect_filled(
            rect,
            0,
            crate::settings::hover_overlay().gamma_multiply(hover_t),
        );
    }
    let mut x = rect.left() + 10.0;
    painter.text(
        pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font.clone(),
        crate::settings::text_dim(),
    );
    x += lw + 6.0;
    painter.text(
        pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        value,
        font,
        crate::settings::text_hi(),
    );
    response
}

fn status_toggle_cell(
    ui: &mut egui::Ui,
    label: &str,
    key: Option<&str>,
    on: bool,
) -> egui::Response {
    let font = FontId::proportional(10.5);
    let lw = text_width(ui, label, font.clone());
    let kw = key
        .map(|k| text_width(ui, k, FontId::proportional(9.0)) + 6.0)
        .unwrap_or(0.0);
    let w = lw + kw + 32.0;
    let (rect, response) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::click());
    let painter = ui.painter();
    status_right_border(painter, rect);
    let hover_t = anim_bool(
        ui.ctx(),
        response.id.with("toggle_hover"),
        response.hovered(),
        0.12,
    );
    let on_t = anim_bool(ui.ctx(), response.id.with("toggle_on"), on, 0.16);
    if hover_t > 0.001 {
        painter.rect_filled(
            rect,
            0,
            crate::settings::hover_overlay().gamma_multiply(hover_t),
        );
    }
    if on_t > 0.001 {
        painter.rect_filled(
            rect,
            0,
            crate::settings::accent_tint().gamma_multiply(on_t * 0.65),
        );
    }
    let dot = pos2(rect.left() + 12.0, rect.center().y);
    painter.circle_filled(
        dot,
        2.5 + 0.5 * on_t,
        mix_color(crate::settings::text_dim(), crate::settings::accent(), on_t),
    );
    let text_color = mix_color(
        crate::settings::text_dim(),
        crate::settings::text_primary(),
        on_t,
    );
    let mut x = rect.left() + 20.0;
    painter.text(
        pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        text_color,
    );
    x += lw + 5.0;
    if let Some(k) = key {
        painter.text(
            pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            k,
            FontId::proportional(9.0).clone(),
            crate::settings::text_dim(),
        );
    }
    response
}

fn status_text_cell(ui: &mut egui::Ui, label: &str, _key: Option<&str>, _on: bool) {
    let font = FontId::proportional(10.5);
    let w = text_width(ui, label, font.clone()) + 22.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::hover());
    let painter = ui.painter();
    status_right_border(painter, rect);
    painter.text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        crate::settings::text_dim(),
    );
}

fn describe_geometry(geometry: &Geometry) -> (Icon, &'static str, String) {
    match geometry {
        Geometry::Line(seg) => (Icon::Line, "直线", format!("长度 {:.3}", seg.length())),
        Geometry::Circle(c) => (Icon::Circle, "圆", format!("半径 {:.3}", c.radius())),
        Geometry::Arc(a) => (
            Icon::Arc,
            "圆弧",
            format!(
                "半径 {:.3} · {:.1}°",
                a.radius(),
                a.sweep_angle().to_degrees().abs()
            ),
        ),
        Geometry::Polyline(p) => (
            Icon::Poly,
            "多段线",
            format!(
                "顶点 ×{} · {}",
                p.point_count(),
                if p.closed { "闭合" } else { "开放" }
            ),
        ),
        Geometry::Text(t) => (
            Icon::Text,
            "文字",
            format!("字高 {:.3} · {}", t.height, t.content),
        ),
        Geometry::Table(t) => (
            Icon::Table,
            "表格",
            format!("{} × {} · 字高 {:.3}", t.rows, t.cols, t.text_height),
        ),
        Geometry::Hatch(h) => (
            Icon::Hatch,
            "图案填充",
            format!(
                "角度 {:.0}° · 间距 {:.3}{}",
                h.angle.to_degrees(),
                h.spacing,
                if h.double { " · 交叉线" } else { "" }
            ),
        ),
        Geometry::Image(i) => (
            Icon::Image,
            "图像",
            format!(
                "{:.1} × {:.1} · 不透明度 {:.0}%",
                i.width,
                i.height,
                i.opacity * 100.0
            ),
        ),
        Geometry::Dimension(d) => (Icon::Dim, "标注", format!("测量值 {}", d.label())),
        Geometry::Block(_) => (Icon::Block, "块参照", "块实例".to_string()),
        Geometry::Point(p) => (Icon::Point, "点", format!("({:.3}, {:.3})", p.x, p.y)),
        Geometry::Ellipse(e) => (
            Icon::Ellipse,
            "椭圆",
            format!("半轴 {:.3} × {:.3}", e.rx(), e.ry()),
        ),
        Geometry::Leader(l) => (
            Icon::Leader,
            "多重引线",
            format!("字高 {:.3} · {}", l.text_height, l.text),
        ),
        Geometry::Spline(s) => (
            Icon::Spline,
            "样条曲线",
            format!(
                "拟合点 ×{} · {}",
                s.points.len(),
                if s.closed { "闭合" } else { "开放" }
            ),
        ),
    }
}

fn constraint_kind_name(kind: &cad_core::ConstraintKind) -> &'static str {
    use cad_core::ConstraintKind as K;
    match kind {
        K::Horizontal { .. } => "水平",
        K::Vertical { .. } => "竖直",
        K::Parallel { .. } => "平行",
        K::Perpendicular { .. } => "垂直",
        K::Collinear { .. } => "共线",
        K::Concentric { .. } => "同心",
        K::Equal { .. } => "等长/等半径",
        K::Tangent { .. } => "相切",
        K::Coincident { .. } => "重合",
        K::Distance { .. } => "距离",
        K::HorizontalDistance { .. } => "水平距离",
        K::VerticalDistance { .. } => "垂直距离",
        K::Radius { .. } => "半径",
        K::Diameter { .. } => "直径",
        K::Angle { .. } => "夹角",
    }
}

fn constraint_description(constraint: &cad_core::Constraint, parameters: &[Parameter]) -> String {
    let name = constraint_kind_name(&constraint.kind);
    match &constraint.expression {
        Some(expression) => {
            let value = evaluate_expression(expression, parameters)
                .map(|v| format!("{v:.4}"))
                .unwrap_or_else(|_| "表达式错误".to_string());
            if expression.trim() == value {
                format!("{name} = {value}")
            } else {
                format!("{name} = {expression} → {value}")
            }
        }
        None => name.to_string(),
    }
}

fn point_ref_position(doc: &Document, pref: cad_core::PointRef) -> Option<Point2> {
    let id = doc.entity_by_uuid(pref.entity)?;
    let entity = doc.entity(id)?;
    match (entity.geometry(), pref.part) {
        (Geometry::Line(seg), PointPart::Start) => Some(seg.start),
        (Geometry::Line(seg), PointPart::End) => Some(seg.end),
        (Geometry::Line(seg), PointPart::Center) => Some(pt(
            (seg.start.x + seg.end.x) * 0.5,
            (seg.start.y + seg.end.y) * 0.5,
        )),
        (Geometry::Arc(arc), PointPart::Start) => Some(arc.start_point()),
        (Geometry::Arc(arc), PointPart::End) => Some(arc.end_point()),
        (Geometry::Arc(arc), PointPart::Center) => Some(arc.center()),
        (Geometry::Circle(circle), PointPart::Center) => Some(circle.center()),
        (Geometry::Polyline(polyline), PointPart::Vertex(i)) => polyline.points.get(i).copied(),
        (Geometry::Polyline(polyline), PointPart::Start) => polyline.points.first().copied(),
        (Geometry::Polyline(polyline), PointPart::End) => polyline.points.last().copied(),
        (Geometry::Point(point), _) => Some(*point),
        _ => None,
    }
}

fn geometry_anchor_position(geometry: &Geometry) -> Option<Point2> {
    match geometry {
        Geometry::Line(seg) => Some(pt(
            (seg.start.x + seg.end.x) * 0.5,
            (seg.start.y + seg.end.y) * 0.5,
        )),
        Geometry::Circle(c) => Some(c.center()),
        Geometry::Arc(a) => Some(a.center()),
        Geometry::Polyline(p) => p.bounding_box().map(|b| b.center()),
        Geometry::Point(p) => Some(*p),
        Geometry::Ellipse(e) => Some(e.center()),
        Geometry::Leader(l) => l.points.first().copied(),
        Geometry::Spline(s) => s.points.first().copied(),
        Geometry::Table(t) => Some(t.bounding_box().center()),
        Geometry::Hatch(h) => h.bounding_box().map(|b| b.center()),
        Geometry::Image(i) => Some(i.bounding_box().center()),
        Geometry::Text(t) => Some(t.position),
        Geometry::Dimension(d) => Some(d.graphics().text_anchor),
        Geometry::Block(b) => Some(b.insertion_point()),
    }
}

fn entity_anchor(doc: &Document, uuid: uuid::Uuid) -> Option<Point2> {
    doc.entity_by_uuid(uuid)
        .and_then(|id| doc.entity(id))
        .and_then(|entity| geometry_anchor_position(entity.geometry()))
}

fn constraint_badge(
    doc: &Document,
    constraint: &cad_core::Constraint,
    parameters: &[Parameter],
) -> Option<(String, Point2)> {
    use cad_core::ConstraintKind as K;
    let value_text = |prefix: &str| -> String {
        let value = constraint
            .expression
            .as_deref()
            .and_then(|expr| evaluate_expression(expr, parameters).ok())
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "?".to_string());
        format!("{prefix}{value}")
    };
    match &constraint.kind {
        K::Horizontal { entity } => Some(("H".to_string(), entity_anchor(doc, *entity)?)),
        K::Vertical { entity } => Some(("V".to_string(), entity_anchor(doc, *entity)?)),
        K::Parallel { a, b } => Some((
            "∥".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Perpendicular { a, b } => Some((
            "⊥".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Collinear { a, b } => Some((
            "≡".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Concentric { a, b } => Some((
            "◎".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Equal { a, b } => Some((
            "=".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Tangent { a, b } => Some((
            "T".to_string(),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
        K::Coincident { a, b } => Some((
            "●".to_string(),
            midpoint_of(point_ref_position(doc, *a)?, point_ref_position(doc, *b)?),
        )),
        K::Distance { a, b } => Some((
            value_text("d="),
            midpoint_of(point_ref_position(doc, *a)?, point_ref_position(doc, *b)?),
        )),
        K::HorizontalDistance { a, b } => Some((
            value_text("dx="),
            midpoint_of(point_ref_position(doc, *a)?, point_ref_position(doc, *b)?),
        )),
        K::VerticalDistance { a, b } => Some((
            value_text("dy="),
            midpoint_of(point_ref_position(doc, *a)?, point_ref_position(doc, *b)?),
        )),
        K::Radius { entity } => Some((value_text("R"), entity_anchor(doc, *entity)?)),
        K::Diameter { entity } => Some((value_text("Ø"), entity_anchor(doc, *entity)?)),
        K::Angle { a, b } => Some((
            format!(
                "{}°",
                constraint
                    .expression
                    .as_deref()
                    .and_then(|expr| evaluate_expression(expr, parameters).ok())
                    .map(|v| format!("{v:.1}"))
                    .unwrap_or_else(|| "?".to_string())
            ),
            midpoint_of(entity_anchor(doc, *a)?, entity_anchor(doc, *b)?),
        )),
    }
}

fn midpoint_of(a: Point2, b: Point2) -> Point2 {
    pt((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn table_resize_and_row_col_preserve_cells() {
        let mut cells: Vec<String> = vec!["A", "B", "C", "D"]
            .into_iter()
            .map(str::to_string)
            .collect();
        resize_table_cells(&mut cells, 2, 2, 3, 3);
        assert_eq!(cells.len(), 9);
        assert_eq!(cells[0], "A");
        assert_eq!(cells[1], "B");
        assert_eq!(cells[3], "C");
        assert_eq!(cells[4], "D");
        assert_eq!(cells[2], "");

        let mut dialog = TableDialogState {
            edit_target: None,
            origin: Point2::origin(),
            rotation_deg: 0.0,
            rows: 2,
            cols: 2,
            row_height: 10.0,
            col_width: 20.0,
            text_height: 4.0,
            cells: vec!["1".into(), "2".into(), "3".into(), "4".into()],
            error: None,
        };
        append_table_col(&mut dialog);
        assert_eq!((dialog.rows, dialog.cols), (2, 3));
        assert_eq!(dialog.cells[0], "1");
        assert_eq!(dialog.cells[1], "2");
        assert_eq!(dialog.cells[2], "");
        assert_eq!(dialog.cells[3], "3");
        assert_eq!(dialog.cells[4], "4");
        remove_table_col(&mut dialog);
        assert_eq!(dialog.cells, vec!["1", "2", "3", "4"]);
        append_table_row(&mut dialog);
        assert_eq!((dialog.rows, dialog.cols), (3, 2));
        assert_eq!(dialog.cells.len(), 6);
        remove_table_row(&mut dialog);
        assert_eq!(dialog.cells, vec!["1", "2", "3", "4"]);
    }
}
