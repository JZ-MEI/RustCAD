//! 多文档标签页管理：非活动标签状态、新建/打开/切换/关闭与退出保存。

use crate::{CadApp, save_to_file, settings};
use cad_core::{Document, EntityId, LayerId, Revision};
use cad_io::load_from_file;
use cad_render::Camera2d;
use eframe::egui;
use std::path::{Path, PathBuf};

/// 非活动文档标签页保存的完整文档状态。
pub(crate) struct DocumentTab {
    pub(crate) doc: Document,
    pub(crate) current_path: Option<PathBuf>,
    pub(crate) saved_revision: Revision,
    pub(crate) force_unsaved: bool,
    pub(crate) camera: Camera2d,
    pub(crate) selection: Vec<EntityId>,
    pub(crate) current_layer: LayerId,
    pub(crate) last_autosave_time: f64,
    pub(crate) last_autosave_revision: Option<Revision>,
    pub(crate) last_autosave_file: Option<PathBuf>,
    pub(crate) autosave_untitled_id: Option<String>,
    pub(crate) untitled_no: usize,
}

impl CadApp {
    pub(crate) fn any_inactive_tab_dirty(&self) -> bool {
        self.tabs
            .iter()
            .any(|tab| tab.force_unsaved || tab.doc.revision() != tab.saved_revision)
    }

    pub(crate) fn tab_display_title(path: Option<&Path>, untitled_no: usize) -> String {
        path.and_then(|p| p.file_name())
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("未命名-{untitled_no}"))
    }

    pub(crate) fn active_tab_title(&self) -> String {
        Self::tab_display_title(self.current_path.as_deref(), self.untitled_no)
    }

    /// 取出当前活动文档并替换为空白文档（仅用于切换/关闭标签页）。
    fn take_active_tab(&mut self) -> DocumentTab {
        let doc = std::mem::replace(&mut self.doc, Document::new());
        DocumentTab {
            doc,
            current_path: self.current_path.take(),
            saved_revision: self.saved_revision,
            force_unsaved: self.force_unsaved,
            camera: self.camera,
            selection: std::mem::take(&mut self.selection),
            current_layer: self.current_layer,
            last_autosave_time: self.last_autosave_time,
            last_autosave_revision: self.last_autosave_revision.take(),
            last_autosave_file: self.last_autosave_file.take(),
            autosave_untitled_id: self.autosave_untitled_id.take(),
            untitled_no: self.untitled_no,
        }
    }

    fn reset_active_tab_fields(&mut self) {
        self.doc = Document::new();
        self.current_path = None;
        self.saved_revision = self.doc.revision();
        self.force_unsaved = false;
        self.camera = Camera2d::default();
        self.selection.clear();
        self.current_layer = self.doc.default_layer();
        self.last_autosave_time = 0.0;
        self.last_autosave_revision = None;
        self.last_autosave_file = None;
        self.autosave_untitled_id = None;
        self.doc_generation = self.doc_generation.wrapping_add(1);
        self.scene_revision = None;
        self.pending_fit = false;
        self.print_preview = false;
        self.print_preview_cache = None;
        self.preview_job = None;
        self.preview_error = None;
        self.reset_interaction();
        self.layer_rename = None;
        self.text_edit = None;
        self.insert_block = None;
        self.block_insert_dialog = false;
        self.block_create = None;
    }

    fn apply_tab(&mut self, tab: DocumentTab) {
        self.doc = tab.doc;
        self.current_path = tab.current_path;
        self.saved_revision = tab.saved_revision;
        self.force_unsaved = tab.force_unsaved;
        self.camera = tab.camera;
        self.selection = tab.selection;
        self.current_layer = tab.current_layer;
        self.last_autosave_time = tab.last_autosave_time;
        self.last_autosave_revision = tab.last_autosave_revision;
        self.last_autosave_file = tab.last_autosave_file;
        self.autosave_untitled_id = tab.autosave_untitled_id;
        self.untitled_no = tab.untitled_no;
        self.doc_generation = self.doc_generation.wrapping_add(1);
        self.scene_revision = None;
        self.pending_fit = false;
        self.print_preview = false;
        self.print_preview_cache = None;
        self.preview_job = None;
        self.preview_error = None;
        self.reset_interaction();
        self.layer_rename = None;
        self.text_edit = None;
        self.insert_block = None;
        self.block_insert_dialog = false;
        self.block_create = None;
        self.ensure_current_layer();
        self.prune_selection();
    }

    /// 新建标签页（保留当前文档）。
    pub(crate) fn new_tab(&mut self, ctx: &egui::Context) {
        let old = self.take_active_tab();
        self.tabs.push(old);
        self.active_tab_index = self.tabs.len();
        self.reset_active_tab_fields();
        self.untitled_no = self.next_untitled_no;
        self.next_untitled_no += 1;
        self.status = "已新建图纸（新标签页）".to_string();
        ctx.request_repaint();
    }

    /// 在新建标签页中打开 `.rcad` 工程文件。
    pub(crate) fn open_in_new_tab(&mut self, ctx: &egui::Context, path: &Path) {
        match load_from_file(path) {
            Ok(doc) => {
                let count = doc.entity_count();
                let old = self.take_active_tab();
                self.tabs.push(old);
                self.active_tab_index = self.tabs.len();
                self.reset_active_tab_fields();
                self.untitled_no = self.next_untitled_no;
                self.next_untitled_no += 1;
                self.install_loaded_document(doc, Some(path.to_path_buf()), false);
                settings::add_recent_file(path);
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("工程");
                self.status = format!("已打开 {name}（{count} 个实体）");
                ctx.request_repaint();
            }
            Err(error) => {
                self.status = format!("打开失败: {error}");
                self.toast_message(ctx, format!("打开失败：{error}"));
                tracing::warn!(%error, "failed to open project");
            }
        }
    }

    /// 切换活动标签页（`visual` 为包含活动页在内的视觉索引）。
    pub(crate) fn activate_tab(&mut self, visual: usize, ctx: &egui::Context) {
        let total = self.tabs.len() + 1;
        if visual >= total || visual == self.active_tab_index {
            return;
        }
        let old = self.take_active_tab();
        let mut all = std::mem::take(&mut self.tabs);
        let active = self.active_tab_index.min(all.len());
        all.insert(active, old);
        let target = all.remove(visual);
        self.tabs = all;
        self.active_tab_index = visual;
        self.apply_tab(target);
        self.status = format!("已切换到 {}", self.active_tab_title());
        ctx.request_repaint();
    }

    pub(crate) fn confirm_close_active_tab(&mut self, ctx: &egui::Context) {
        self.pending_close_tab = None;
        if self.tabs.is_empty() {
            self.remove_current_autosave();
            self.reset_active_tab_fields();
            self.untitled_no = self.next_untitled_no;
            self.next_untitled_no += 1;
            self.status = "已关闭标签页".to_string();
        } else {
            let total = self.tabs.len();
            let idx = if self.active_tab_index < total {
                self.active_tab_index
            } else {
                total - 1
            };
            let target = self.tabs.remove(idx);
            self.active_tab_index = idx.min(self.tabs.len());
            self.apply_tab(target);
            self.status = format!("已关闭标签页，当前：{}", self.active_tab_title());
        }
        ctx.request_repaint();
    }

    /// 请求关闭某标签页；有未保存修改时先激活并弹出确认。
    pub(crate) fn request_close_tab(&mut self, visual: usize, ctx: &egui::Context) {
        let total = self.tabs.len() + 1;
        if visual >= total {
            return;
        }
        if visual != self.active_tab_index {
            let inactive_idx = if visual < self.active_tab_index {
                visual
            } else {
                visual - 1
            };
            let dirty = self
                .tabs
                .get(inactive_idx)
                .is_some_and(|tab| tab.force_unsaved || tab.doc.revision() != tab.saved_revision);
            if dirty {
                self.activate_tab(visual, ctx);
            } else {
                self.tabs.remove(inactive_idx);
                if inactive_idx < self.active_tab_index {
                    self.active_tab_index -= 1;
                }
                ctx.request_repaint();
                return;
            }
        }
        if self.is_dirty() {
            self.pending_close_tab = Some(self.active_tab_index);
        } else {
            self.confirm_close_active_tab(ctx);
        }
    }

    /// 退出前保存所有活动与非活动标签页；遇到无法自动保存的未命名脏标签返回 false。
    pub(crate) fn save_all_open_tabs(&mut self) -> bool {
        if !self.save_current() {
            return false;
        }
        for tab in &mut self.tabs {
            let dirty = tab.force_unsaved || tab.doc.revision() != tab.saved_revision;
            if !dirty {
                continue;
            }
            let Some(path) = tab.current_path.clone() else {
                self.status =
                    "仍有未保存的未命名标签页，请先切换到该标签页保存或关闭后再退出".to_string();
                return false;
            };
            if let Err(error) = save_to_file(&tab.doc, &path) {
                self.status = format!("保存 {} 失败: {error}", path.display());
                return false;
            }
            settings::add_recent_file(&path);
            tab.saved_revision = tab.doc.revision();
            tab.force_unsaved = false;
            if let Some(file) = tab.last_autosave_file.take() {
                if file.is_file() {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
        true
    }
}
