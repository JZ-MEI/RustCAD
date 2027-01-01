//! 应用级全局设置：界面主题、强调色、密度、画布与绘图辅助等个性化选项。
//!
//! 设置持久化在 `%APPDATA%/RustCAD/settings.ini`（Linux/macOS：`~/.rustcad/settings.ini`，纯文本 key=value）。
//! MCP Token 与 AI 模型 API Key 不写入该文件：优先保存到系统安全存储（Windows Credential Manager /
//! macOS Keychain / Linux Secret Service），不可用时仅回退到权限受限的本地凭据文件；旧版设置中的
//! 明文凭据会在加载时自动迁移并从 `settings.ini` 清理。

use eframe::egui::{self, Color32, FontId, Stroke, TextStyle, vec2};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThemeMode {
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub(crate) const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Dark => "暗色",
            Self::Light => "亮色",
            Self::System => "跟随系统",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiDensity {
    Compact,
    Normal,
    Spacious,
}

impl UiDensity {
    pub(crate) const ALL: [Self; 3] = [Self::Compact, Self::Normal, Self::Spacious];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Normal => "标准",
            Self::Spacious => "宽松",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Normal => "normal",
            Self::Spacious => "spacious",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "compact" => Some(Self::Compact),
            "normal" => Some(Self::Normal),
            "spacious" => Some(Self::Spacious),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccentChoice {
    Blue,
    Cyan,
    Green,
    Amber,
    Rose,
    Violet,
}

impl AccentChoice {
    pub(crate) const ALL: [Self; 6] = [
        Self::Blue,
        Self::Cyan,
        Self::Green,
        Self::Amber,
        Self::Rose,
        Self::Violet,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Blue => "灰蓝",
            Self::Cyan => "天青",
            Self::Green => "翠绿",
            Self::Amber => "琥珀",
            Self::Rose => "玫红",
            Self::Violet => "紫罗兰",
        }
    }

    pub(crate) fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Blue => (111, 159, 212),
            Self::Cyan => (72, 178, 194),
            Self::Green => (96, 180, 122),
            Self::Amber => (214, 164, 74),
            Self::Rose => (208, 110, 134),
            Self::Violet => (154, 130, 216),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Cyan => "cyan",
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Rose => "rose",
            Self::Violet => "violet",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.key() == text.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CanvasPreset {
    Charcoal,
    Black,
    Blueprint,
    Navy,
    Forest,
    Espresso,
    Light,
}

impl CanvasPreset {
    pub(crate) const ALL: [Self; 7] = [
        Self::Charcoal,
        Self::Black,
        Self::Blueprint,
        Self::Navy,
        Self::Forest,
        Self::Espresso,
        Self::Light,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Charcoal => "深灰",
            Self::Black => "纯黑",
            Self::Blueprint => "蓝图",
            Self::Navy => "墨蓝",
            Self::Forest => "墨绿",
            Self::Espresso => "深棕",
            Self::Light => "浅色",
        }
    }

    pub(crate) fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Charcoal => (19, 19, 19),
            Self::Black => (4, 4, 4),
            Self::Blueprint => (24, 54, 86),
            Self::Navy => (10, 24, 44),
            Self::Forest => (16, 34, 26),
            Self::Espresso => (34, 27, 22),
            Self::Light => (244, 244, 239),
        }
    }

    /// 网格细/主线的 RGB 颜色，按背景明暗和色调调整对比度。
    pub(crate) fn grid_rgb(self) -> ((u8, u8, u8), (u8, u8, u8)) {
        match self {
            Self::Charcoal => ((44, 44, 44), (62, 62, 62)),
            Self::Black => ((32, 32, 32), (48, 48, 48)),
            Self::Blueprint => ((64, 106, 146), (100, 148, 190)),
            Self::Navy => ((34, 56, 86), (52, 82, 118)),
            Self::Forest => ((40, 72, 58), (60, 100, 82)),
            Self::Espresso => ((68, 56, 46), (92, 76, 62)),
            Self::Light => ((214, 214, 207), (184, 184, 176)),
        }
    }

    pub(crate) fn is_light(self) -> bool {
        matches!(self, Self::Light)
    }

    fn key(self) -> &'static str {
        match self {
            Self::Charcoal => "charcoal",
            Self::Black => "black",
            Self::Blueprint => "blueprint",
            Self::Navy => "navy",
            Self::Forest => "forest",
            Self::Espresso => "espresso",
            Self::Light => "light",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.key() == text.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PolarAngle {
    Deg5,
    Deg10,
    Deg15,
    Deg30,
    Deg45,
}

impl PolarAngle {
    pub(crate) const ALL: [Self; 5] = [
        Self::Deg5,
        Self::Deg10,
        Self::Deg15,
        Self::Deg30,
        Self::Deg45,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Deg5 => "5°",
            Self::Deg10 => "10°",
            Self::Deg15 => "15°",
            Self::Deg30 => "30°",
            Self::Deg45 => "45°",
        }
    }

    pub(crate) fn radians(self) -> f64 {
        (self.degrees() as f64).to_radians()
    }

    fn degrees(self) -> u32 {
        match self {
            Self::Deg5 => 5,
            Self::Deg10 => 10,
            Self::Deg15 => 15,
            Self::Deg30 => 30,
            Self::Deg45 => 45,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Deg5 => "5",
            Self::Deg10 => "10",
            Self::Deg15 => "15",
            Self::Deg30 => "30",
            Self::Deg45 => "45",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == text.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoSaveMode {
    /// 固定写入恢复目录，不覆盖源文件
    FixedFolder,
    /// 有源文件时直接覆盖源文件，未命名图纸仍写入恢复目录
    OverwriteSource,
}

impl AutoSaveMode {
    pub(crate) const ALL: [Self; 2] = [Self::FixedFolder, Self::OverwriteSource];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::FixedFolder => "固定保存到恢复目录（不覆盖源文件）",
            Self::OverwriteSource => "有源文件时直接覆盖源文件",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::FixedFolder => "fixed",
            Self::OverwriteSource => "overwrite",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "fixed" => Some(Self::FixedFolder),
            "overwrite" => Some(Self::OverwriteSource),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentModelEntry {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AgentModelEntry {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: String::new(),
            model: "gpt-4o-mini".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct AgentAddModelState {
    pub base_url: String,
    pub api_key: String,
    pub model_name: String,
}

/// MCP 服务默认端口（与 `cad-mcp` 的 `config::DEFAULT_MCP_PORT` 保持一致）。
pub(crate) const DEFAULT_MCP_PORT: u16 = 47921;

/// 生成新的 MCP Bearer Token（`rcad_` + 32 位十六进制随机数）。
pub(crate) fn generate_mcp_token() -> String {
    format!("rcad_{}", uuid::Uuid::new_v4().simple())
}

#[derive(Debug, Clone)]
pub(crate) struct AppSettings {
    // 外观
    pub theme: ThemeMode,
    pub accent: AccentChoice,
    pub density: UiDensity,
    pub corner_radius: u8,
    pub ui_scale: f32,
    pub font_size: f32,
    pub animations: bool,
    pub tooltip_delay: f32,
    pub show_ribbon_captions: bool,
    pub show_titlebar_state: bool,
    pub show_logo: bool,
    pub show_version: bool,
    pub show_nav_menus: bool,
    pub ribbon_icon_size: f32,
    pub show_ribbon: bool,
    // 画布与窗口
    pub canvas_bg: CanvasPreset,
    pub show_coord_hud: bool,
    pub show_axis: bool,
    pub show_zoom_buttons: bool,
    pub show_status_coords: bool,
    pub show_left_rail: bool,
    pub show_layer_panel: bool,
    pub show_inspector: bool,
    /// 右侧「特性 / AI 助手」面板宽度（可拖动调整）。
    pub inspector_width: f32,
    /// 左侧「图层特性」面板宽度（可拖动调整）。
    pub layer_panel_width: f32,
    pub show_statusbar: bool,
    pub double_click_title_maximize: bool,
    pub show_crosshair: bool,
    pub pickbox_size: f32,
    pub show_snap_marker: bool,
    pub show_grips: bool,
    pub show_measure_overlay: bool,
    pub show_markups: bool,
    pub show_constraints: bool,
    // 绘图辅助
    pub grid_on: bool,
    pub snap_enabled: bool,
    pub ortho_on: bool,
    pub polar_on: bool,
    pub polar_angle: PolarAngle,
    pub grid_snap_on: bool,
    pub dyn_input_on: bool,
    pub snap_tolerance_px: f64,
    pub snap_endpoint: bool,
    pub snap_midpoint: bool,
    pub snap_center: bool,
    pub snap_intersection: bool,
    pub snap_quadrant: bool,
    // 打印
    pub print_paper: usize,
    pub print_landscape: bool,
    pub print_margin_mm: f64,
    // 行为
    pub cmd_history_limit: usize,
    pub autosave_enabled: bool,
    pub autosave_interval_secs: u64,
    pub autosave_mode: AutoSaveMode,
    /// 恢复副本目录；留空表示使用默认目录。
    pub autosave_dir: String,
    pub show_toast: bool,
    pub toast_duration: f32,
    pub backup_on_save: bool,
    pub wheel_zoom_strength: f32,
    pub invert_wheel_zoom: bool,
    /// 最近打开的工程文件路径（最新在前，最多 8 条）。
    pub recent_files: Vec<String>,
    // AI 助手（OpenAI 兼容 Chat Completions）：每个模型可独立配置地址、密钥和模型名
    pub agent_models: Vec<AgentModelEntry>,
    pub agent_selected: usize,
    // MCP 服务（由 RustCAD 在后台自动拉起同目录的 cad-mcp 子进程）
    pub mcp_enabled: bool,
    pub mcp_port: u16,
    pub mcp_token: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            accent: AccentChoice::Blue,
            density: UiDensity::Normal,
            corner_radius: 3,
            ui_scale: 1.0,
            font_size: 12.5,
            animations: true,
            tooltip_delay: 0.5,
            show_ribbon_captions: true,
            show_titlebar_state: true,
            show_logo: true,
            show_version: false,
            show_nav_menus: true,
            ribbon_icon_size: 20.0,
            show_ribbon: true,
            canvas_bg: CanvasPreset::Charcoal,
            show_coord_hud: true,
            show_axis: true,
            show_zoom_buttons: true,
            show_status_coords: true,
            show_left_rail: true,
            show_layer_panel: true,
            show_inspector: true,
            inspector_width: 300.0,
            layer_panel_width: 236.0,
            show_statusbar: true,
            double_click_title_maximize: true,
            show_crosshair: true,
            pickbox_size: 5.0,
            show_snap_marker: true,
            show_grips: true,
            show_measure_overlay: true,
            show_markups: true,
            show_constraints: true,
            grid_on: true,
            snap_enabled: true,
            ortho_on: false,
            polar_on: false,
            polar_angle: PolarAngle::Deg15,
            grid_snap_on: false,
            dyn_input_on: false,
            snap_tolerance_px: 12.0,
            snap_endpoint: true,
            snap_midpoint: true,
            snap_center: true,
            snap_intersection: true,
            snap_quadrant: true,
            print_paper: 1,
            print_landscape: true,
            print_margin_mm: 10.0,
            cmd_history_limit: 50,
            autosave_enabled: true,
            autosave_interval_secs: 60,
            autosave_mode: AutoSaveMode::FixedFolder,
            autosave_dir: String::new(),
            show_toast: true,
            toast_duration: 1.8,
            backup_on_save: false,
            wheel_zoom_strength: 1.0,
            invert_wheel_zoom: false,
            recent_files: Vec::new(),
            agent_models: vec![AgentModelEntry::default()],
            agent_selected: 0,
            mcp_enabled: false,
            mcp_port: DEFAULT_MCP_PORT,
            mcp_token: generate_mcp_token(),
        }
    }
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    config_path().and_then(|path| path.parent().map(Path::to_path_buf))
}

fn config_path() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return Some(PathBuf::from(appdata).join("RustCAD").join("settings.ini"));
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .map(|home| PathBuf::from(home).join(".rustcad").join("settings.ini"))
}

/// 模型条目的稳定指纹（地址 + 模型名；重复条目追加序号），用于在安全存储中检索对应 API Key。
fn agent_entry_fingerprint(base_url: &str, model: &str, occurrence: usize) -> String {
    let base_url = base_url.trim();
    let model = model.trim();
    if occurrence == 0 {
        format!("{base_url}\n{model}")
    } else {
        format!("{base_url}\n{model}\n#{occurrence}")
    }
}

/// 收集需要写入安全存储的 API Key（仅包含非空密钥）。
fn collect_agent_api_keys(
    entries: &[AgentModelEntry],
) -> std::collections::BTreeMap<String, String> {
    let mut occurrences: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut keys = std::collections::BTreeMap::new();
    for entry in entries {
        let pair = (
            entry.base_url.trim().to_string(),
            entry.model.trim().to_string(),
        );
        let index = occurrences.entry(pair.clone()).or_insert(0);
        let fingerprint = agent_entry_fingerprint(&pair.0, &pair.1, *index);
        *index += 1;
        let api_key = entry.api_key.trim();
        if !api_key.is_empty() {
            keys.insert(fingerprint, api_key.to_string());
        }
    }
    keys
}

/// 用安全存储中读取到的 API Key 覆盖设置条目（保留无法匹配的历史条目密钥）。
fn apply_stored_agent_keys(
    entries: &mut [AgentModelEntry],
    stored: &std::collections::BTreeMap<String, String>,
) {
    let mut occurrences: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    for entry in entries {
        let pair = (
            entry.base_url.trim().to_string(),
            entry.model.trim().to_string(),
        );
        let index = occurrences.entry(pair.clone()).or_insert(0);
        let fingerprint = agent_entry_fingerprint(&pair.0, &pair.1, *index);
        *index += 1;
        if let Some(api_key) = stored
            .get(&fingerprint)
            .filter(|key| !key.trim().is_empty())
        {
            entry.api_key = api_key.trim().to_string();
        }
    }
}

/// 原子写入私有文件：同目录临时文件 + `sync_all` + rename；Unix 下目录 0700、文件 0600。
pub(crate) fn atomic_write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "目标路径缺少父目录")
    })?;
    std::fs::create_dir_all(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "rustcad".to_string());
    let temp = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));
    let _ = std::fs::remove_file(&temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
    }
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

impl AppSettings {
    pub(crate) fn load() -> Self {
        let mut settings = Self::default();
        let Some(path) = config_path() else {
            return settings;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            // 首次启动：立即写入默认配置（含自动生成的 MCP Token），供 cad-mcp 共用
            settings.save();
            return settings;
        };
        let mut saw_entries = false;
        let mut saw_legacy = false;
        let mut saw_plaintext_secret = false;
        let mut legacy_base = String::new();
        let mut legacy_key = String::new();
        let mut legacy_model = String::new();
        let mut legacy_models: Vec<String> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "agent_model_entries" => {
                    if let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(value.trim())
                    {
                        let mut entries = Vec::new();
                        for item in items {
                            let base_url = item
                                .get("base_url")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or_default()
                                .trim()
                                .to_string();
                            let api_key = item
                                .get("api_key")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or_default()
                                .trim()
                                .to_string();
                            if !api_key.is_empty() {
                                saw_plaintext_secret = true;
                            }
                            let model = item
                                .get("model")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or_default()
                                .trim()
                                .to_string();
                            if !model.is_empty() || !base_url.is_empty() {
                                entries.push(AgentModelEntry {
                                    base_url,
                                    api_key,
                                    model,
                                });
                            }
                        }
                        settings.agent_models = entries;
                        saw_entries = true;
                    }
                }
                "agent_selected" => {
                    settings.agent_selected = value.trim().parse().unwrap_or(0);
                }
                // 兼容旧版本的单模型/模型名列表配置
                "agent_base_url" => {
                    legacy_base = value.trim().to_string();
                    saw_legacy = true;
                }
                "agent_api_key" => {
                    legacy_key = value.trim().to_string();
                    if !legacy_key.is_empty() {
                        saw_plaintext_secret = true;
                    }
                    saw_legacy = true;
                }
                "agent_model" => {
                    legacy_model = value.trim().to_string();
                    saw_legacy = true;
                }
                "agent_models" => {
                    if let Ok(models) = serde_json::from_str::<Vec<String>>(value.trim()) {
                        legacy_models = models;
                    } else {
                        legacy_models = value
                            .split(',')
                            .map(|m| m.trim().to_string())
                            .filter(|m| !m.is_empty())
                            .collect();
                    }
                    saw_legacy = true;
                }
                "mcp_port" => {
                    if let Ok(port) = value.trim().parse::<u16>() {
                        if port > 0 {
                            settings.mcp_port = port;
                        }
                    }
                }
                "recent_files" => {
                    if let Ok(items) = serde_json::from_str::<Vec<String>>(value.trim()) {
                        settings.recent_files = items
                            .into_iter()
                            .filter(|path| !path.trim().is_empty())
                            .take(8)
                            .collect();
                    }
                }
                "mcp_token" => {
                    let token = value.trim();
                    if !token.is_empty() {
                        settings.mcp_token = token.to_string();
                        saw_plaintext_secret = true;
                    }
                }
                _ => settings.apply_key_value(key.trim(), value.trim()),
            }
        }
        if !saw_entries && saw_legacy {
            settings.agent_models.clear();
            if legacy_models.is_empty() && !legacy_model.is_empty() {
                legacy_models.push(legacy_model.clone());
            }
            for model in legacy_models {
                let model = model.trim().to_string();
                if model.is_empty() {
                    continue;
                }
                if !settings
                    .agent_models
                    .iter()
                    .any(|entry| entry.model == model)
                {
                    settings.agent_models.push(AgentModelEntry {
                        base_url: legacy_base.clone(),
                        api_key: legacy_key.clone(),
                        model,
                    });
                }
            }
            if !legacy_model.is_empty() {
                if let Some(index) = settings
                    .agent_models
                    .iter()
                    .position(|entry| entry.model == legacy_model)
                {
                    settings.agent_selected = index;
                }
            }
        }
        // 安全存储中的凭据优先于旧版 settings.ini 明文（明文条目随后会在保存时迁移并清理）。
        let mut has_secure_token = false;
        if let Some(token) = crate::credential::load_secret("mcp_token") {
            let token: String = token.chars().filter(|c| !c.is_whitespace()).collect();
            if !token.is_empty() {
                settings.mcp_token = token;
                has_secure_token = true;
            }
        }
        if let Some(raw) = crate::credential::load_secret("agent_api_keys") {
            match serde_json::from_str::<std::collections::BTreeMap<String, String>>(&raw) {
                Ok(stored) => apply_stored_agent_keys(&mut settings.agent_models, &stored),
                Err(error) => tracing::warn!("忽略损坏的 API Key 凭据记录：{error}"),
            }
        }
        settings.ui_scale = settings.ui_scale.clamp(0.75, 1.6);
        settings.font_size = settings.font_size.clamp(10.0, 20.0);
        settings.tooltip_delay = settings.tooltip_delay.clamp(0.0, 3.0);
        settings.corner_radius = settings.corner_radius.min(16);
        settings.snap_tolerance_px = settings.snap_tolerance_px.clamp(4.0, 40.0);
        settings.print_margin_mm = settings.print_margin_mm.clamp(0.0, 50.0);
        settings.print_paper = settings.print_paper.min(3);
        settings.cmd_history_limit = settings.cmd_history_limit.clamp(5, 500);
        settings.autosave_interval_secs = settings.autosave_interval_secs.clamp(10, 3600);
        settings.ribbon_icon_size = settings.ribbon_icon_size.clamp(12.0, 24.0);
        if (settings.ribbon_icon_size - 17.0).abs() < 0.01 {
            // 旧默认值 17px 迁移到新默认值 20px
            settings.ribbon_icon_size = 20.0;
        }
        settings.pickbox_size = settings.pickbox_size.clamp(3.0, 12.0);
        settings.inspector_width = settings.inspector_width.clamp(220.0, 560.0);
        settings.layer_panel_width = settings.layer_panel_width.clamp(200.0, 420.0);
        settings.toast_duration = settings.toast_duration.clamp(0.8, 5.0);
        settings.wheel_zoom_strength = settings.wheel_zoom_strength.clamp(0.3, 2.5);
        settings.agent_selected = if settings.agent_models.is_empty() {
            0
        } else {
            settings
                .agent_selected
                .min(settings.agent_models.len().saturating_sub(1))
        };
        if settings.mcp_port == 0 {
            settings.mcp_port = DEFAULT_MCP_PORT;
        }
        settings.mcp_token = settings
            .mcp_token
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if settings.mcp_token.is_empty() {
            settings.mcp_token = generate_mcp_token();
        }
        if !has_secure_token || saw_plaintext_secret {
            // 首次生成 Token / 旧版明文凭据迁移：持久化到安全存储并清理 settings.ini 中的明文
            settings.save();
        }
        settings
    }

    fn apply_key_value(&mut self, key: &str, value: &str) {
        match key {
            "theme" => {
                if let Some(v) = ThemeMode::parse(value) {
                    self.theme = v;
                }
            }
            "accent" => {
                if let Some(v) = AccentChoice::parse(value) {
                    self.accent = v;
                }
            }
            "density" => {
                if let Some(v) = UiDensity::parse(value) {
                    self.density = v;
                }
            }
            "canvas_bg" => {
                if let Some(v) = CanvasPreset::parse(value) {
                    self.canvas_bg = v;
                }
            }
            "corner_radius" => self.corner_radius = value.parse().unwrap_or(self.corner_radius),
            "ui_scale" => self.ui_scale = value.parse().unwrap_or(self.ui_scale),
            "font_size" => self.font_size = value.parse().unwrap_or(self.font_size),
            "animations" => self.animations = parse_bool(value, self.animations),
            "tooltip_delay" => self.tooltip_delay = value.parse().unwrap_or(self.tooltip_delay),
            "show_ribbon_captions" => {
                self.show_ribbon_captions = parse_bool(value, self.show_ribbon_captions);
            }
            "show_titlebar_state" => {
                self.show_titlebar_state = parse_bool(value, self.show_titlebar_state);
            }
            "show_coord_hud" => self.show_coord_hud = parse_bool(value, self.show_coord_hud),
            "show_axis" => self.show_axis = parse_bool(value, self.show_axis),
            "show_zoom_buttons" => {
                self.show_zoom_buttons = parse_bool(value, self.show_zoom_buttons);
            }
            "show_status_coords" => {
                self.show_status_coords = parse_bool(value, self.show_status_coords);
            }
            "show_left_rail" => self.show_left_rail = parse_bool(value, self.show_left_rail),
            "double_click_title_maximize" => {
                self.double_click_title_maximize =
                    parse_bool(value, self.double_click_title_maximize);
            }
            "grid_on" => self.grid_on = parse_bool(value, self.grid_on),
            "snap_enabled" => self.snap_enabled = parse_bool(value, self.snap_enabled),
            "ortho_on" => self.ortho_on = parse_bool(value, self.ortho_on),
            "polar_on" => self.polar_on = parse_bool(value, self.polar_on),
            "grid_snap_on" => self.grid_snap_on = parse_bool(value, self.grid_snap_on),
            "dyn_input_on" => self.dyn_input_on = parse_bool(value, self.dyn_input_on),
            "snap_tolerance_px" => {
                self.snap_tolerance_px = value.parse().unwrap_or(self.snap_tolerance_px);
            }
            "print_paper" => self.print_paper = value.parse().unwrap_or(self.print_paper),
            "print_landscape" => {
                self.print_landscape = parse_bool(value, self.print_landscape);
            }
            "print_margin_mm" => {
                self.print_margin_mm = value.parse().unwrap_or(self.print_margin_mm);
            }
            "cmd_history_limit" => {
                self.cmd_history_limit = value.parse().unwrap_or(self.cmd_history_limit);
            }
            "autosave_enabled" => {
                self.autosave_enabled = parse_bool(value, self.autosave_enabled);
            }
            "autosave_mode" => {
                if let Some(mode) = AutoSaveMode::parse(value) {
                    self.autosave_mode = mode;
                }
            }
            "autosave_dir" => self.autosave_dir = value.to_string(),
            "autosave_interval_secs" => {
                self.autosave_interval_secs = value.parse().unwrap_or(self.autosave_interval_secs);
            }
            "show_logo" => self.show_logo = parse_bool(value, self.show_logo),
            "show_version" => self.show_version = parse_bool(value, self.show_version),
            "show_nav_menus" => self.show_nav_menus = parse_bool(value, self.show_nav_menus),
            "ribbon_icon_size" => {
                self.ribbon_icon_size = value.parse().unwrap_or(self.ribbon_icon_size);
            }
            "show_ribbon" => self.show_ribbon = parse_bool(value, self.show_ribbon),
            "show_layer_panel" => {
                self.show_layer_panel = parse_bool(value, self.show_layer_panel);
            }
            "show_inspector" => self.show_inspector = parse_bool(value, self.show_inspector),
            "show_statusbar" => self.show_statusbar = parse_bool(value, self.show_statusbar),
            "show_crosshair" => self.show_crosshair = parse_bool(value, self.show_crosshair),
            "pickbox_size" => self.pickbox_size = value.parse().unwrap_or(self.pickbox_size),
            "inspector_width" => {
                self.inspector_width = value.parse().unwrap_or(self.inspector_width);
            }
            "layer_panel_width" => {
                self.layer_panel_width = value.parse().unwrap_or(self.layer_panel_width);
            }
            "show_snap_marker" => {
                self.show_snap_marker = parse_bool(value, self.show_snap_marker);
            }
            "show_grips" => self.show_grips = parse_bool(value, self.show_grips),
            "show_measure_overlay" => {
                self.show_measure_overlay = parse_bool(value, self.show_measure_overlay);
            }
            "show_markups" => self.show_markups = parse_bool(value, self.show_markups),
            "show_constraints" => {
                self.show_constraints = parse_bool(value, self.show_constraints);
            }
            "polar_angle" => {
                if let Some(v) = PolarAngle::parse(value) {
                    self.polar_angle = v;
                }
            }
            "snap_endpoint" => self.snap_endpoint = parse_bool(value, self.snap_endpoint),
            "snap_midpoint" => self.snap_midpoint = parse_bool(value, self.snap_midpoint),
            "snap_center" => self.snap_center = parse_bool(value, self.snap_center),
            "snap_quadrant" => {
                self.snap_quadrant = parse_bool(value, self.snap_quadrant);
            }
            "snap_intersection" => {
                self.snap_intersection = parse_bool(value, self.snap_intersection);
            }
            "show_toast" => self.show_toast = parse_bool(value, self.show_toast),
            "toast_duration" => self.toast_duration = value.parse().unwrap_or(self.toast_duration),
            "backup_on_save" => self.backup_on_save = parse_bool(value, self.backup_on_save),
            "wheel_zoom_strength" => {
                self.wheel_zoom_strength = value.parse().unwrap_or(self.wheel_zoom_strength);
            }
            "invert_wheel_zoom" => {
                self.invert_wheel_zoom = parse_bool(value, self.invert_wheel_zoom);
            }
            "mcp_enabled" => {
                self.mcp_enabled = parse_bool(value, self.mcp_enabled);
            }
            _ => {}
        }
    }

    pub(crate) fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        let mcp_token: String = self
            .mcp_token
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if !mcp_token.is_empty() {
            if let Err(error) = crate::credential::store_secret("mcp_token", &mcp_token) {
                tracing::warn!("保存 MCP Token 到安全存储失败：{error}");
            }
        }
        let api_keys = collect_agent_api_keys(&self.agent_models);
        if api_keys.is_empty() {
            if let Err(error) = crate::credential::delete_secret("agent_api_keys") {
                tracing::warn!("清理 API Key 安全存储失败：{error}");
            }
        } else {
            match serde_json::to_string(&api_keys) {
                Ok(json) => {
                    if let Err(error) = crate::credential::store_secret("agent_api_keys", &json) {
                        tracing::warn!("保存 API Key 到安全存储失败：{error}");
                    }
                }
                Err(error) => tracing::warn!("序列化 API Key 失败：{error}"),
            }
        }
        let text = self.render_settings_ini();
        if let Err(error) = atomic_write_private(&path, &text) {
            tracing::warn!("写入设置文件 {} 失败：{error}", path.display());
        }
    }

    fn render_settings_ini(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        lines.push("# RustCAD 全局设置（自动生成）".to_string());
        lines.push(format!("theme={}", self.theme.key()));
        lines.push(format!("accent={}", self.accent.key()));
        lines.push(format!("density={}", self.density.key()));
        lines.push(format!("canvas_bg={}", self.canvas_bg.key()));
        lines.push(format!("corner_radius={}", self.corner_radius));
        lines.push(format!("ui_scale={:.2}", self.ui_scale));
        lines.push(format!("font_size={:.1}", self.font_size));
        lines.push(format!("animations={}", self.animations));
        lines.push(format!("tooltip_delay={:.2}", self.tooltip_delay));
        lines.push(format!(
            "show_ribbon_captions={}",
            self.show_ribbon_captions
        ));
        lines.push(format!("show_titlebar_state={}", self.show_titlebar_state));
        lines.push(format!("show_logo={}", self.show_logo));
        lines.push(format!("show_version={}", self.show_version));
        lines.push(format!("show_nav_menus={}", self.show_nav_menus));
        lines.push(format!("ribbon_icon_size={:.1}", self.ribbon_icon_size));
        lines.push(format!("show_ribbon={}", self.show_ribbon));
        lines.push(format!("show_coord_hud={}", self.show_coord_hud));
        lines.push(format!("show_axis={}", self.show_axis));
        lines.push(format!("show_zoom_buttons={}", self.show_zoom_buttons));
        lines.push(format!("show_status_coords={}", self.show_status_coords));
        lines.push(format!("show_left_rail={}", self.show_left_rail));
        lines.push(format!("show_layer_panel={}", self.show_layer_panel));
        lines.push(format!("show_inspector={}", self.show_inspector));
        lines.push(format!("show_statusbar={}", self.show_statusbar));
        lines.push(format!(
            "double_click_title_maximize={}",
            self.double_click_title_maximize
        ));
        lines.push(format!("show_crosshair={}", self.show_crosshair));
        lines.push(format!("pickbox_size={:.1}", self.pickbox_size));
        lines.push(format!("inspector_width={:.1}", self.inspector_width));
        lines.push(format!("layer_panel_width={:.1}", self.layer_panel_width));
        lines.push(format!("show_snap_marker={}", self.show_snap_marker));
        lines.push(format!("show_grips={}", self.show_grips));
        lines.push(format!(
            "show_measure_overlay={}",
            self.show_measure_overlay
        ));
        lines.push(format!("show_markups={}", self.show_markups));
        lines.push(format!("show_constraints={}", self.show_constraints));
        lines.push(format!("grid_on={}", self.grid_on));
        lines.push(format!("snap_enabled={}", self.snap_enabled));
        lines.push(format!("ortho_on={}", self.ortho_on));
        lines.push(format!("polar_on={}", self.polar_on));
        lines.push(format!("polar_angle={}", self.polar_angle.key()));
        lines.push(format!("grid_snap_on={}", self.grid_snap_on));
        lines.push(format!("dyn_input_on={}", self.dyn_input_on));
        lines.push(format!("snap_tolerance_px={:.1}", self.snap_tolerance_px));
        lines.push(format!("snap_endpoint={}", self.snap_endpoint));
        lines.push(format!("snap_midpoint={}", self.snap_midpoint));
        lines.push(format!("snap_center={}", self.snap_center));
        lines.push(format!("snap_intersection={}", self.snap_intersection));
        lines.push(format!("snap_quadrant={}", self.snap_quadrant));
        lines.push(format!("print_paper={}", self.print_paper));
        lines.push(format!("print_landscape={}", self.print_landscape));
        lines.push(format!("print_margin_mm={:.1}", self.print_margin_mm));
        lines.push(format!("cmd_history_limit={}", self.cmd_history_limit));
        lines.push(format!("autosave_enabled={}", self.autosave_enabled));
        lines.push(format!("autosave_mode={}", self.autosave_mode.key()));
        lines.push(format!(
            "autosave_dir={}",
            self.autosave_dir.replace(['\r', '\n'], "")
        ));
        lines.push(format!(
            "autosave_interval_secs={}",
            self.autosave_interval_secs
        ));
        lines.push(format!("show_toast={}", self.show_toast));
        lines.push(format!("toast_duration={:.2}", self.toast_duration));
        lines.push(format!("backup_on_save={}", self.backup_on_save));
        lines.push(format!(
            "wheel_zoom_strength={:.2}",
            self.wheel_zoom_strength
        ));
        lines.push(format!("invert_wheel_zoom={}", self.invert_wheel_zoom));
        lines.push(format!(
            "recent_files={}",
            serde_json::to_string(&self.recent_files).unwrap_or_else(|_| "[]".to_string())
        ));
        lines.push(format!("mcp_enabled={}", self.mcp_enabled));
        lines.push(format!("mcp_port={}", self.mcp_port));
        // 凭据（mcp_token / api_key）仅保存在系统安全存储，绝不写入 settings.ini。
        let entries: Vec<serde_json::Value> = self
            .agent_models
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "base_url": entry.base_url.replace(['\r', '\n'], ""),
                    "model": entry.model.replace(['\r', '\n'], ""),
                })
            })
            .collect();
        lines.push(format!(
            "agent_model_entries={}",
            serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string())
        ));
        lines.push(format!("agent_selected={}", self.agent_selected));
        lines.join("\n") + "\n"
    }
}

fn parse_bool(text: &str, fallback: bool) -> bool {
    match text.trim() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => fallback,
    }
}

/// 当前主题调色板（由 `apply_theme` 根据主题/强调色/画布预设重建）。
#[derive(Debug, Clone, Copy)]
struct Palette {
    canvas_bg: Color32,
    bg_chrome: Color32,
    bg_ribbon: Color32,
    panel_bg: Color32,
    panel2: Color32,
    panel3: Color32,
    surface: Color32,
    surface_hover: Color32,
    border: Color32,
    bg_input: Color32,
    line_soft: Color32,
    accent: Color32,
    accent_light: Color32,
    accent_dim: Color32,
    accent_tint: Color32,
    text_primary: Color32,
    text_muted: Color32,
    text_dim: Color32,
    text_hi: Color32,
    warn_color: Color32,
    pill_bg: Color32,
    pill_border: Color32,
    selected: Color32,
    preview: Color32,
    hover_overlay: Color32,
}

fn lighten((r, g, b): (u8, u8, u8), amount: f32) -> Color32 {
    let mix = |c: u8| (c as f32 + (255.0 - c as f32) * amount).round() as u8;
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

fn darken((r, g, b): (u8, u8, u8), amount: f32) -> Color32 {
    let mix = |c: u8| (c as f32 * (1.0 - amount)).round() as u8;
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

fn build_palette(settings: &AppSettings, dark: bool) -> Palette {
    let accent_rgb = settings.accent.rgb();
    let accent = Color32::from_rgb(accent_rgb.0, accent_rgb.1, accent_rgb.2);
    let accent_light = lighten(accent_rgb, if dark { 0.45 } else { 0.25 });
    let accent_dim = darken(accent_rgb, if dark { 0.42 } else { 0.28 });
    let tint_alpha = if dark { 34 } else { 44 };
    let accent_tint = Color32::from_rgba_premultiplied(
        (accent_rgb.0 as u16 * tint_alpha as u16 / 255) as u8,
        (accent_rgb.1 as u16 * tint_alpha as u16 / 255) as u8,
        (accent_rgb.2 as u16 * tint_alpha as u16 / 255) as u8,
        tint_alpha,
    );
    let bg_rgb = settings.canvas_bg.rgb();
    let canvas_bg = Color32::from_rgb(bg_rgb.0, bg_rgb.1, bg_rgb.2);

    if dark {
        Palette {
            canvas_bg,
            bg_chrome: Color32::from_rgb(22, 22, 22),
            bg_ribbon: Color32::from_rgb(33, 33, 33),
            panel_bg: Color32::from_rgb(35, 35, 35),
            panel2: Color32::from_rgb(42, 42, 42),
            panel3: Color32::from_rgb(50, 50, 50),
            surface: Color32::from_rgb(42, 42, 42),
            surface_hover: Color32::from_rgb(50, 50, 50),
            border: Color32::from_rgb(50, 50, 50),
            bg_input: Color32::from_rgb(23, 23, 23),
            line_soft: Color32::from_rgb(40, 40, 40),
            accent,
            accent_light,
            accent_dim,
            accent_tint,
            text_primary: Color32::from_rgb(196, 196, 196),
            text_muted: Color32::from_rgb(134, 134, 134),
            text_dim: Color32::from_rgb(92, 92, 92),
            text_hi: Color32::from_rgb(236, 236, 236),
            warn_color: Color32::from_rgb(201, 111, 111),
            pill_bg: Color32::from_rgba_premultiplied(26, 26, 26, 236),
            pill_border: Color32::from_rgb(50, 50, 50),
            selected: accent,
            preview: accent_light,
            hover_overlay: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        }
    } else {
        Palette {
            canvas_bg,
            bg_chrome: Color32::from_rgb(218, 218, 218),
            bg_ribbon: Color32::from_rgb(240, 240, 240),
            panel_bg: Color32::from_rgb(236, 236, 236),
            panel2: Color32::from_rgb(222, 222, 222),
            panel3: Color32::from_rgb(204, 204, 204),
            surface: Color32::from_rgb(228, 228, 228),
            surface_hover: Color32::from_rgb(214, 214, 214),
            border: Color32::from_rgb(184, 184, 184),
            bg_input: Color32::from_rgb(250, 250, 250),
            line_soft: Color32::from_rgb(210, 210, 210),
            accent,
            accent_light,
            accent_dim,
            accent_tint,
            text_primary: Color32::from_rgb(42, 42, 42),
            text_muted: Color32::from_rgb(96, 96, 96),
            text_dim: Color32::from_rgb(132, 132, 132),
            text_hi: Color32::from_rgb(16, 16, 16),
            warn_color: Color32::from_rgb(188, 68, 68),
            pill_bg: Color32::from_rgba_premultiplied(248, 248, 248, 242),
            pill_border: Color32::from_rgb(184, 184, 184),
            selected: darken(accent_rgb, 0.12),
            preview: accent,
            hover_overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 16),
        }
    }
}

static SETTINGS: OnceLock<RwLock<AppSettings>> = OnceLock::new();
static PALETTE: OnceLock<RwLock<Palette>> = OnceLock::new();

fn settings_cell() -> &'static RwLock<AppSettings> {
    SETTINGS.get_or_init(|| RwLock::new(AppSettings::load()))
}

fn palette_cell() -> &'static RwLock<Palette> {
    PALETTE.get_or_init(|| {
        let settings = settings_cell()
            .read()
            .map(|s| s.clone())
            .unwrap_or_default();
        RwLock::new(build_palette(&settings, true))
    })
}

/// 读取当前设置的副本。
pub(crate) fn get() -> AppSettings {
    settings_cell()
        .read()
        .map(|s| s.clone())
        .unwrap_or_default()
}

/// 保存并更新内存中的设置（不负责重新应用主题，主题由 `apply_theme` 应用）。
pub(crate) fn store(settings: AppSettings) {
    if let Ok(mut guard) = settings_cell().write() {
        *guard = settings.clone();
    }
    settings.save();
}

/// 记录最近打开/保存的工程文件（最新在前，去重，最多 8 条）。
pub(crate) fn add_recent_file(path: &Path) {
    let text = path.to_string_lossy().to_string();
    if text.trim().is_empty() {
        return;
    }
    let mut settings = get();
    settings
        .recent_files
        .retain(|item| !item.eq_ignore_ascii_case(&text));
    settings.recent_files.insert(0, text);
    settings.recent_files.truncate(8);
    store(settings);
}

/// 将设置应用到 egui 上下文（主题、强调色、密度、圆角、缩放、字号、动画）。
pub(crate) fn apply_theme(ctx: &egui::Context, settings: &AppSettings) {
    let prefer = match settings.theme {
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::System => egui::ThemePreference::System,
    };
    ctx.set_theme(prefer);
    let resolved_dark = match settings.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => ctx.system_theme().unwrap_or(egui::Theme::Dark) == egui::Theme::Dark,
    };
    let palette = build_palette(settings, resolved_dark);
    if let Ok(mut guard) = palette_cell().write() {
        *guard = palette;
    }

    let mut visuals = if resolved_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = resolved_dark;
    let radius = egui::CornerRadius::same(settings.corner_radius.min(16));
    visuals.panel_fill = palette.panel_bg;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.faint_bg_color = palette.surface;
    visuals.extreme_bg_color = palette.bg_input;
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        palette.accent.r(),
        palette.accent.g(),
        palette.accent.b(),
        76,
    );
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);

    visuals.widgets.noninteractive.bg_fill = palette.panel_bg;
    visuals.widgets.noninteractive.weak_bg_fill = palette.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.noninteractive.corner_radius = radius;

    // 滑块轨道与控件常态底色：轨道需要与面板背景拉开对比，否则只剩圆点可见
    visuals.widgets.inactive.bg_fill = if resolved_dark {
        Color32::from_rgb(78, 78, 78)
    } else {
        Color32::from_rgb(170, 170, 170)
    };
    visuals.slider_trailing_fill = true;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::TRANSPARENT);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = palette.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text_hi);
    visuals.widgets.hovered.corner_radius = radius;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = palette.accent_dim;
    visuals.widgets.active.weak_bg_fill = palette.accent_dim;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, palette.text_hi);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = palette.surface;
    visuals.widgets.open.weak_bg_fill = palette.surface;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.open.corner_radius = radius;
    ctx.set_visuals(visuals);

    let (item_spacing, button_padding, interact_size, menu_margin, window_margin) =
        match settings.density {
            UiDensity::Compact => (vec2(3.0, 2.0), vec2(4.0, 1.0), vec2(20.0, 18.0), 3, 4),
            UiDensity::Normal => (vec2(4.0, 3.0), vec2(6.0, 2.0), vec2(24.0, 20.0), 4, 6),
            UiDensity::Spacious => (vec2(6.0, 4.0), vec2(9.0, 4.0), vec2(30.0, 24.0), 6, 8),
        };
    let font = settings.font_size;
    ctx.style_mut(|style| {
        style.spacing.item_spacing = item_spacing;
        style.spacing.button_padding = button_padding;
        style.spacing.interact_size = interact_size;
        style.spacing.slider_width = 160.0;
        style.spacing.menu_margin = egui::Margin::same(menu_margin);
        style.spacing.menu_spacing = 2.0;
        style.spacing.window_margin = egui::Margin::same(window_margin);
        style.animation_time = if settings.animations { 0.16 } else { 0.0 };
        style.interaction.tooltip_delay = settings.tooltip_delay;
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(font));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(font));
        style.text_styles.insert(
            TextStyle::Small,
            FontId::proportional((font - 2.0).max(8.0)),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::monospace((font - 0.5).max(8.0)),
        );
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(font + 5.0));
    });
    ctx.set_zoom_factor(settings.ui_scale);
}

fn pal() -> Palette {
    palette_cell()
        .read()
        .map(|p| *p)
        .unwrap_or_else(|_| build_palette(&AppSettings::default(), true))
}

// ---------- 调色板访问函数（替代原常量，供 UI/绘制代码调用） ----------
pub(crate) fn canvas_grid_colors() -> ([f32; 4], [f32; 4]) {
    let preset = settings_cell()
        .read()
        .map(|s| s.canvas_bg)
        .unwrap_or(CanvasPreset::Charcoal);
    let (minor, major) = preset.grid_rgb();
    (
        [
            minor.0 as f32 / 255.0,
            minor.1 as f32 / 255.0,
            minor.2 as f32 / 255.0,
            1.0,
        ],
        [
            major.0 as f32 / 255.0,
            major.1 as f32 / 255.0,
            major.2 as f32 / 255.0,
            1.0,
        ],
    )
}

pub(crate) fn canvas_is_light() -> bool {
    settings_cell()
        .read()
        .map(|s| s.canvas_bg.is_light())
        .unwrap_or(false)
}

pub(crate) fn background() -> Color32 {
    pal().canvas_bg
}
pub(crate) fn bg_chrome() -> Color32 {
    pal().bg_chrome
}
pub(crate) fn bg_ribbon() -> Color32 {
    pal().bg_ribbon
}
pub(crate) fn panel_bg() -> Color32 {
    pal().panel_bg
}
pub(crate) fn panel2() -> Color32 {
    pal().panel2
}
pub(crate) fn panel3() -> Color32 {
    pal().panel3
}
pub(crate) fn surface() -> Color32 {
    pal().surface
}
pub(crate) fn border() -> Color32 {
    pal().border
}
pub(crate) fn bg_input() -> Color32 {
    pal().bg_input
}
pub(crate) fn line_soft() -> Color32 {
    pal().line_soft
}
pub(crate) fn accent() -> Color32 {
    pal().accent
}
pub(crate) fn accent_light() -> Color32 {
    pal().accent_light
}
pub(crate) fn accent_dim() -> Color32 {
    pal().accent_dim
}
pub(crate) fn accent_tint() -> Color32 {
    pal().accent_tint
}
pub(crate) fn text_primary() -> Color32 {
    pal().text_primary
}
pub(crate) fn text_muted() -> Color32 {
    pal().text_muted
}
pub(crate) fn text_dim() -> Color32 {
    pal().text_dim
}
pub(crate) fn text_hi() -> Color32 {
    pal().text_hi
}
pub(crate) fn warn_color() -> Color32 {
    pal().warn_color
}
pub(crate) fn pill_bg() -> Color32 {
    pal().pill_bg
}
pub(crate) fn pill_border() -> Color32 {
    pal().pill_border
}
pub(crate) fn selected_color() -> Color32 {
    pal().selected
}
pub(crate) fn preview_color() -> Color32 {
    pal().preview
}
pub(crate) fn hover_overlay() -> Color32 {
    pal().hover_overlay
}

// ---------- 热路径标志访问 ----------
pub(crate) fn animations_enabled() -> bool {
    settings_cell().read().map(|s| s.animations).unwrap_or(true)
}
pub(crate) fn show_ribbon_captions() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_ribbon_captions)
        .unwrap_or(true)
}
pub(crate) fn show_titlebar_state() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_titlebar_state)
        .unwrap_or(true)
}
pub(crate) fn show_coord_hud() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_coord_hud)
        .unwrap_or(true)
}
pub(crate) fn show_axis() -> bool {
    settings_cell().read().map(|s| s.show_axis).unwrap_or(true)
}
pub(crate) fn show_zoom_buttons() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_zoom_buttons)
        .unwrap_or(true)
}
pub(crate) fn show_status_coords() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_status_coords)
        .unwrap_or(true)
}
pub(crate) fn show_left_rail() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_left_rail)
        .unwrap_or(true)
}
pub(crate) fn double_click_title_maximize() -> bool {
    settings_cell()
        .read()
        .map(|s| s.double_click_title_maximize)
        .unwrap_or(true)
}
pub(crate) fn cmd_history_limit() -> usize {
    settings_cell()
        .read()
        .map(|s| s.cmd_history_limit)
        .unwrap_or(50)
}

pub(crate) fn show_logo() -> bool {
    settings_cell().read().map(|s| s.show_logo).unwrap_or(true)
}
pub(crate) fn show_version() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_version)
        .unwrap_or(false)
}
pub(crate) fn show_nav_menus() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_nav_menus)
        .unwrap_or(true)
}
pub(crate) fn ribbon_icon_size() -> f32 {
    settings_cell()
        .read()
        .map(|s| s.ribbon_icon_size)
        .unwrap_or(20.0)
}
pub(crate) fn show_ribbon() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_ribbon)
        .unwrap_or(true)
}
pub(crate) fn show_layer_panel() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_layer_panel)
        .unwrap_or(true)
}
pub(crate) fn show_inspector() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_inspector)
        .unwrap_or(true)
}
pub(crate) fn show_statusbar() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_statusbar)
        .unwrap_or(true)
}
pub(crate) fn show_crosshair() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_crosshair)
        .unwrap_or(true)
}
pub(crate) fn pickbox_size() -> f32 {
    settings_cell()
        .read()
        .map(|s| s.pickbox_size)
        .unwrap_or(5.0)
}
pub(crate) fn show_snap_marker() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_snap_marker)
        .unwrap_or(true)
}
pub(crate) fn show_grips() -> bool {
    settings_cell().read().map(|s| s.show_grips).unwrap_or(true)
}
pub(crate) fn show_measure_overlay() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_measure_overlay)
        .unwrap_or(true)
}
pub(crate) fn show_markups() -> bool {
    settings_cell()
        .read()
        .map(|s| s.show_markups)
        .unwrap_or(true)
}
pub(crate) fn polar_angle_rad() -> f64 {
    settings_cell()
        .read()
        .map(|s| s.polar_angle.radians())
        .unwrap_or_else(|_| PolarAngle::Deg15.radians())
}
pub(crate) fn snap_endpoint() -> bool {
    settings_cell()
        .read()
        .map(|s| s.snap_endpoint)
        .unwrap_or(true)
}
pub(crate) fn snap_midpoint() -> bool {
    settings_cell()
        .read()
        .map(|s| s.snap_midpoint)
        .unwrap_or(true)
}
pub(crate) fn snap_center() -> bool {
    settings_cell()
        .read()
        .map(|s| s.snap_center)
        .unwrap_or(true)
}
pub(crate) fn snap_intersection() -> bool {
    settings_cell()
        .read()
        .map(|s| s.snap_intersection)
        .unwrap_or(true)
}
pub(crate) fn snap_quadrant() -> bool {
    settings_cell()
        .read()
        .map(|s| s.snap_quadrant)
        .unwrap_or(true)
}
pub(crate) fn autosave_mode() -> AutoSaveMode {
    settings_cell()
        .read()
        .map(|s| s.autosave_mode)
        .unwrap_or(AutoSaveMode::FixedFolder)
}

pub(crate) fn default_autosave_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("RustCAD").join("autosave")
}

pub(crate) fn autosave_dir() -> PathBuf {
    let raw = settings_cell()
        .read()
        .map(|s| s.autosave_dir.trim().to_string())
        .unwrap_or_default();
    if raw.is_empty() {
        default_autosave_dir()
    } else {
        PathBuf::from(raw)
    }
}

pub(crate) fn autosave_enabled() -> bool {
    settings_cell()
        .read()
        .map(|s| s.autosave_enabled)
        .unwrap_or(true)
}
pub(crate) fn autosave_interval_secs() -> u64 {
    settings_cell()
        .read()
        .map(|s| s.autosave_interval_secs)
        .unwrap_or(60)
}
pub(crate) fn show_toast() -> bool {
    settings_cell().read().map(|s| s.show_toast).unwrap_or(true)
}
pub(crate) fn toast_duration() -> f64 {
    settings_cell()
        .read()
        .map(|s| s.toast_duration as f64)
        .unwrap_or(1.8)
}
pub(crate) fn backup_on_save() -> bool {
    settings_cell()
        .read()
        .map(|s| s.backup_on_save)
        .unwrap_or(false)
}
pub(crate) fn wheel_zoom_strength() -> f64 {
    settings_cell()
        .read()
        .map(|s| s.wheel_zoom_strength as f64)
        .unwrap_or(1.0)
}
pub(crate) fn invert_wheel_zoom() -> bool {
    settings_cell()
        .read()
        .map(|s| s.invert_wheel_zoom)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_settings_never_contains_secrets() {
        let settings = AppSettings {
            mcp_token: "rcad_secret_token".to_string(),
            agent_models: vec![AgentModelEntry {
                base_url: "https://api.example.com/v1".to_string(),
                api_key: "sk-super-secret".to_string(),
                model: "demo-model".to_string(),
            }],
            ..Default::default()
        };
        let text = settings.render_settings_ini();
        assert!(!text.contains("mcp_token="));
        assert!(!text.contains("rcad_secret_token"));
        assert!(!text.contains("api_key"));
        assert!(!text.contains("sk-super-secret"));
        assert!(text.contains("mcp_port="));
        assert!(text.contains("https://api.example.com/v1"));
        assert!(text.contains("demo-model"));
    }

    #[test]
    fn agent_api_key_mapping_roundtrip_including_duplicates() {
        let entries = vec![
            AgentModelEntry {
                base_url: "https://api.example.com/v1".to_string(),
                api_key: "sk-one".to_string(),
                model: "demo".to_string(),
            },
            AgentModelEntry {
                base_url: "https://api.example.com/v1".to_string(),
                api_key: "sk-two".to_string(),
                model: "demo".to_string(),
            },
            AgentModelEntry {
                base_url: "https://other.example.com/v1".to_string(),
                api_key: String::new(),
                model: "other".to_string(),
            },
        ];
        let stored = collect_agent_api_keys(&entries);
        assert_eq!(stored.len(), 2);
        let mut loaded = entries.clone();
        for entry in &mut loaded {
            entry.api_key.clear();
        }
        apply_stored_agent_keys(&mut loaded, &stored);
        assert_eq!(loaded[0].api_key, "sk-one");
        assert_eq!(loaded[1].api_key, "sk-two");
        assert_eq!(loaded[2].api_key, "");
    }

    #[test]
    fn atomic_write_private_replaces_existing_file() {
        let dir = std::env::temp_dir().join(format!(
            "rustcad-settings-atomic-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        atomic_write_private(&path, "first=1\n").unwrap();
        atomic_write_private(&path, "second=2\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second=2\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
