//! 文档元数据：图形单位、命名视图与图层状态。

use super::annotation::{DimensionAssociationRecord, NamedDimensionStyle};
use super::block::{BlockAttributeDefinitionRecord, BlockAttributeValueRecord};
use super::constraints::{Constraint, Parameter, evaluate_parameters};
use super::layer::{Color, LineType, is_valid_lineweight, is_valid_transparency};
use super::shapes::{HatchPatternRecord, PdfUnderlayPageRecord};
use crate::error::DocumentError;
use crate::geom::Point2;
use serde::{Deserialize, Serialize};

/// 长度显示单位（文档内部长度始终以毫米存储）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    #[default]
    Millimeter,
    Centimeter,
    Meter,
    Inch,
    Unitless,
}

impl LengthUnit {
    pub const ALL: [Self; 5] = [
        Self::Millimeter,
        Self::Centimeter,
        Self::Meter,
        Self::Inch,
        Self::Unitless,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Millimeter => "毫米",
            Self::Centimeter => "厘米",
            Self::Meter => "米",
            Self::Inch => "英寸",
            Self::Unitless => "无单位",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Meter => "m",
            Self::Inch => "in",
            Self::Unitless => "",
        }
    }

    /// 将毫米数值换算为当前显示单位。
    pub fn from_millimeters(self, value: f64) -> f64 {
        match self {
            Self::Millimeter | Self::Unitless => value,
            Self::Centimeter => value / 10.0,
            Self::Meter => value / 1000.0,
            Self::Inch => value / 25.4,
        }
    }

    /// 将当前显示单位的数值换算为毫米。
    pub fn to_millimeters(self, value: f64) -> f64 {
        match self {
            Self::Millimeter | Self::Unitless => value,
            Self::Centimeter => value * 10.0,
            Self::Meter => value * 1000.0,
            Self::Inch => value * 25.4,
        }
    }
}

fn default_unit_decimals() -> u8 {
    3
}

/// 单位显示设置。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UnitSettings {
    #[serde(default)]
    pub unit: LengthUnit,
    #[serde(default = "default_unit_decimals")]
    pub decimals: u8,
}

impl Default for UnitSettings {
    fn default() -> Self {
        Self {
            unit: LengthUnit::Millimeter,
            decimals: default_unit_decimals(),
        }
    }
}

impl UnitSettings {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.decimals > 6 {
            return Err(DocumentError::InvalidAnnotation(
                "unit decimals must be <= 6",
            ));
        }
        Ok(())
    }
}

/// 命名视图：保存的相机中心与缩放。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedView {
    pub name: String,
    pub center: Point2,
    pub zoom: f64,
}

impl NamedView {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "named view name must not be empty",
            ));
        }
        if !(self.center.x.is_finite() && self.center.y.is_finite()) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.zoom.is_finite() && self.zoom > 0.0) {
            return Err(DocumentError::InvalidAnnotation(
                "named view zoom must be positive and finite",
            ));
        }
        Ok(())
    }
}

/// 图层状态中的单个图层快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerStateEntry {
    pub name: String,
    pub color: Color,
    pub linetype: LineType,
    pub lineweight: f32,
    pub transparency: f32,
    pub visible: bool,
    pub locked: bool,
}

impl LayerStateEntry {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !is_valid_lineweight(self.lineweight) {
            return Err(DocumentError::InvalidLineweight(self.lineweight));
        }
        if !is_valid_transparency(self.transparency) {
            return Err(DocumentError::InvalidTransparency(self.transparency));
        }
        Ok(())
    }
}

/// 命名图层状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerState {
    pub name: String,
    pub layers: Vec<LayerStateEntry>,
}

impl LayerState {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "layer state name must not be empty",
            ));
        }
        for entry in &self.layers {
            entry.validate()?;
        }
        Ok(())
    }
}

/// 画布批注标记（位置 + 文本）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Markup {
    pub position: Point2,
    pub text: String,
}

impl Markup {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !(self.position.x.is_finite() && self.position.y.is_finite()) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if self.text.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "markup text must not be empty",
            ));
        }
        Ok(())
    }
}

fn default_width_factor() -> f64 {
    1.0
}

/// 文字样式（height <= 0 表示沿用随视图自适应的默认字高）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub name: String,
    /// 字体族名称（为空表示使用系统默认字体）。
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub height: f64,
    #[serde(default = "default_width_factor")]
    pub width_factor: f64,
    #[serde(default)]
    pub oblique_angle: f64,
}

impl TextStyle {
    pub fn standard() -> Self {
        Self {
            name: "Standard".to_string(),
            font_family: String::new(),
            height: 0.0,
            width_factor: 1.0,
            oblique_angle: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "text style name must not be empty",
            ));
        }
        if !self.height.is_finite() || self.height < 0.0 {
            return Err(DocumentError::InvalidAnnotation(
                "text style height must be non-negative",
            ));
        }
        if self.font_family.chars().any(|c| c.is_control()) || self.font_family.len() > 128 {
            return Err(DocumentError::InvalidAnnotation(
                "text style font family is invalid",
            ));
        }
        if !(self.width_factor.is_finite() && self.width_factor > 0.0) {
            return Err(DocumentError::InvalidAnnotation(
                "text style width factor must be positive",
            ));
        }
        if !self.oblique_angle.is_finite() || self.oblique_angle.abs() >= 90.0 {
            return Err(DocumentError::InvalidAnnotation(
                "text style oblique angle must be within (-90, 90)",
            ));
        }
        Ok(())
    }
}

/// 多重引线样式（尺寸为 0 表示自适应）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaderStyle {
    pub name: String,
    #[serde(default)]
    pub arrow_size: f64,
    #[serde(default)]
    pub text_height: f64,
}

impl LeaderStyle {
    pub fn standard() -> Self {
        Self {
            name: "Standard".to_string(),
            arrow_size: 0.0,
            text_height: 0.0,
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "leader style name must not be empty",
            ));
        }
        if !self.arrow_size.is_finite() || self.arrow_size < 0.0 {
            return Err(DocumentError::InvalidAnnotation(
                "leader style arrow size must be non-negative",
            ));
        }
        if !self.text_height.is_finite() || self.text_height < 0.0 {
            return Err(DocumentError::InvalidAnnotation(
                "leader style text height must be non-negative",
            ));
        }
        Ok(())
    }
}

/// 表格样式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableStyle {
    pub name: String,
    #[serde(default = "default_table_row_height")]
    pub row_height: f64,
    #[serde(default = "default_table_col_width")]
    pub col_width: f64,
    #[serde(default = "default_table_text_height")]
    pub text_height: f64,
}

fn default_table_row_height() -> f64 {
    8.0
}
fn default_table_col_width() -> f64 {
    30.0
}
fn default_table_text_height() -> f64 {
    3.5
}

impl TableStyle {
    pub fn standard() -> Self {
        Self {
            name: "Standard".to_string(),
            row_height: default_table_row_height(),
            col_width: default_table_col_width(),
            text_height: default_table_text_height(),
        }
    }

    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "table style name must not be empty",
            ));
        }
        for value in [self.row_height, self.col_width, self.text_height] {
            if !(value.is_finite() && value > 0.0) {
                return Err(DocumentError::InvalidAnnotation(
                    "table style dimensions must be positive",
                ));
            }
        }
        Ok(())
    }
}

fn default_style_name() -> String {
    "Standard".to_string()
}
fn default_text_styles() -> Vec<TextStyle> {
    vec![TextStyle::standard()]
}
fn default_leader_styles() -> Vec<LeaderStyle> {
    vec![LeaderStyle::standard()]
}
fn default_table_styles() -> Vec<TableStyle> {
    vec![TableStyle::standard()]
}

/// 布局中的浮动视口（坐标单位：纸张毫米）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    /// 视口中心（纸张坐标，mm）。
    pub center: Point2,
    pub width: f64,
    pub height: f64,
    /// 视口显示的模型中心（世界坐标）。
    pub model_center: Point2,
    /// 模型 → 纸张缩放：纸张 mm / 世界单位。
    pub scale: f64,
}

impl Viewport {
    pub fn validate(&self) -> Result<(), DocumentError> {
        let finite = |p: Point2| p.x.is_finite() && p.y.is_finite();
        if !(finite(self.center) && finite(self.model_center)) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.width.is_finite()
            && self.width > 0.0
            && self.height.is_finite()
            && self.height > 0.0
            && self.scale.is_finite()
            && self.scale > 0.0)
        {
            return Err(DocumentError::InvalidAnnotation(
                "viewport size and scale must be positive",
            ));
        }
        Ok(())
    }
}

/// 图纸布局（纸张 + 浮动视口）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub name: String,
    /// 纸张宽高（mm）。
    pub paper_width: f64,
    pub paper_height: f64,
    #[serde(default)]
    pub viewports: Vec<Viewport>,
}

impl Layout {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "layout name must not be empty",
            ));
        }
        if !(self.paper_width.is_finite()
            && self.paper_width > 0.0
            && self.paper_height.is_finite()
            && self.paper_height > 0.0)
        {
            return Err(DocumentError::InvalidAnnotation(
                "layout paper size must be positive",
            ));
        }
        for viewport in &self.viewports {
            viewport.validate()?;
        }
        Ok(())
    }
}

/// 图纸集中的图纸条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetEntry {
    pub number: String,
    pub title: String,
    pub path: String,
}

impl SheetEntry {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.title.trim().is_empty() || self.path.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "sheet title and path must not be empty",
            ));
        }
        Ok(())
    }
}

/// 外部参照记录：记录外部文件路径与承载其内容的块定义 UUID。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XrefRecord {
    pub name: String,
    pub path: String,
    pub block: uuid::Uuid,
}

impl XrefRecord {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.name.trim().is_empty() || self.path.trim().is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "xref name and path must not be empty",
            ));
        }
        Ok(())
    }
}

/// 文档级元数据（随原生工程一起持久化）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentMeta {
    #[serde(default)]
    pub units: UnitSettings,
    #[serde(default)]
    pub named_views: Vec<NamedView>,
    #[serde(default)]
    pub layer_states: Vec<LayerState>,
    #[serde(default)]
    pub markups: Vec<Markup>,
    #[serde(default = "default_text_styles")]
    pub text_styles: Vec<TextStyle>,
    #[serde(default = "default_style_name")]
    pub current_text_style: String,
    #[serde(default = "default_leader_styles")]
    pub leader_styles: Vec<LeaderStyle>,
    #[serde(default = "default_style_name")]
    pub current_leader_style: String,
    #[serde(default = "default_table_styles")]
    pub table_styles: Vec<TableStyle>,
    #[serde(default = "default_style_name")]
    pub current_table_style: String,
    #[serde(default)]
    pub layouts: Vec<Layout>,
    #[serde(default)]
    pub current_layout: String,
    #[serde(default)]
    pub sheets: Vec<SheetEntry>,
    #[serde(default)]
    pub sheet_set_title: String,
    #[serde(default)]
    pub xrefs: Vec<XrefRecord>,
    #[serde(default)]
    pub constraints: Vec<Constraint>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// 块定义属性定义（v10 新增，manifest 侧车记录）。
    #[serde(default)]
    pub block_definition_attributes: Vec<BlockAttributeDefinitionRecord>,
    /// 块参照属性值（v10 新增，manifest 侧车记录）。
    #[serde(default)]
    pub block_ref_attributes: Vec<BlockAttributeValueRecord>,
    /// 标注关联锚点（v10 新增，manifest 侧车记录）。
    #[serde(default)]
    pub dimension_associations: Vec<DimensionAssociationRecord>,
    /// 命名标注样式（v10 新增）。
    #[serde(default = "default_dimension_styles")]
    pub dimension_styles: Vec<NamedDimensionStyle>,
    #[serde(default = "default_style_name")]
    pub current_dimension_style: String,
    /// PDF 底图页码（v11 新增，manifest 侧车记录）。
    #[serde(default)]
    pub pdf_underlay_pages: Vec<PdfUnderlayPageRecord>,
    /// HATCH 图案与孤岛（v11 新增，manifest 侧车记录）。
    #[serde(default)]
    pub hatch_patterns: Vec<HatchPatternRecord>,
}

fn default_dimension_styles() -> Vec<NamedDimensionStyle> {
    vec![NamedDimensionStyle::standard()]
}

impl Default for DocumentMeta {
    fn default() -> Self {
        Self {
            units: UnitSettings::default(),
            named_views: Vec::new(),
            layer_states: Vec::new(),
            markups: Vec::new(),
            text_styles: default_text_styles(),
            current_text_style: default_style_name(),
            leader_styles: default_leader_styles(),
            current_leader_style: default_style_name(),
            table_styles: default_table_styles(),
            current_table_style: default_style_name(),
            layouts: Vec::new(),
            current_layout: String::new(),
            sheets: Vec::new(),
            sheet_set_title: "图纸集".to_string(),
            xrefs: Vec::new(),
            constraints: Vec::new(),
            parameters: Vec::new(),
            block_definition_attributes: Vec::new(),
            block_ref_attributes: Vec::new(),
            dimension_associations: Vec::new(),
            dimension_styles: default_dimension_styles(),
            current_dimension_style: default_style_name(),
            pdf_underlay_pages: Vec::new(),
            hatch_patterns: Vec::new(),
        }
    }
}

impl DocumentMeta {
    pub fn validate(&self) -> Result<(), DocumentError> {
        self.units.validate()?;
        for (i, view) in self.named_views.iter().enumerate() {
            view.validate()?;
            if self.named_views[..i]
                .iter()
                .any(|prev| prev.name.trim().eq_ignore_ascii_case(view.name.trim()))
            {
                return Err(DocumentError::InvalidAnnotation(
                    "duplicate named view name",
                ));
            }
        }
        for (i, state) in self.layer_states.iter().enumerate() {
            state.validate()?;
            if self.layer_states[..i]
                .iter()
                .any(|prev| prev.name.trim().eq_ignore_ascii_case(state.name.trim()))
            {
                return Err(DocumentError::InvalidAnnotation(
                    "duplicate layer state name",
                ));
            }
        }
        for markup in &self.markups {
            markup.validate()?;
        }
        let check_unique = |ok: bool| -> Result<(), DocumentError> {
            if ok {
                Ok(())
            } else {
                Err(DocumentError::InvalidAnnotation("duplicate style name"))
            }
        };
        let mut names: Vec<String> = Vec::new();
        for style in &self.text_styles {
            style.validate()?;
            check_unique(
                !names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(style.name.trim())),
            )?;
            names.push(style.name.trim().to_string());
        }
        if self.text_styles.is_empty()
            || !self
                .text_styles
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(self.current_text_style.trim()))
        {
            return Err(DocumentError::InvalidAnnotation(
                "current text style is missing",
            ));
        }
        names.clear();
        for style in &self.leader_styles {
            style.validate()?;
            check_unique(
                !names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(style.name.trim())),
            )?;
            names.push(style.name.trim().to_string());
        }
        if self.leader_styles.is_empty()
            || !self.leader_styles.iter().any(|s| {
                s.name
                    .eq_ignore_ascii_case(self.current_leader_style.trim())
            })
        {
            return Err(DocumentError::InvalidAnnotation(
                "current leader style is missing",
            ));
        }
        names.clear();
        for style in &self.table_styles {
            style.validate()?;
            check_unique(
                !names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(style.name.trim())),
            )?;
            names.push(style.name.trim().to_string());
        }
        if self.table_styles.is_empty()
            || !self
                .table_styles
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(self.current_table_style.trim()))
        {
            return Err(DocumentError::InvalidAnnotation(
                "current table style is missing",
            ));
        }
        names.clear();
        for layout in &self.layouts {
            layout.validate()?;
            check_unique(
                !names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(layout.name.trim())),
            )?;
            names.push(layout.name.trim().to_string());
        }
        if !self.current_layout.trim().is_empty()
            && !self
                .layouts
                .iter()
                .any(|l| l.name.eq_ignore_ascii_case(self.current_layout.trim()))
        {
            return Err(DocumentError::InvalidAnnotation(
                "current layout is missing",
            ));
        }
        for sheet in &self.sheets {
            sheet.validate()?;
        }
        for xref in &self.xrefs {
            xref.validate()?;
        }
        let mut param_names: Vec<String> = Vec::new();
        for parameter in &self.parameters {
            parameter.validate()?;
            let name = parameter.name.trim().to_string();
            if param_names.iter().any(|n| n == &name) {
                return Err(DocumentError::InvalidAnnotation("duplicate parameter name"));
            }
            param_names.push(name);
        }
        evaluate_parameters(&self.parameters)
            .map_err(|_| DocumentError::InvalidAnnotation("invalid parameter expression"))?;
        for constraint in &self.constraints {
            constraint.validate()?;
        }
        names.clear();
        for style in &self.dimension_styles {
            style.validate()?;
            check_unique(
                !names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(style.name.trim())),
            )?;
            names.push(style.name.trim().to_string());
        }
        if self.dimension_styles.is_empty()
            || !self.dimension_styles.iter().any(|s| {
                s.name
                    .eq_ignore_ascii_case(self.current_dimension_style.trim())
            })
        {
            return Err(DocumentError::InvalidAnnotation(
                "current dimension style is missing",
            ));
        }
        Ok(())
    }
}
