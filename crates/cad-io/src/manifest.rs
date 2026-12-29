//! 原生工程容器布局与 `manifest.json` 结构。
//!
//! 容器为 zip 归档，包含两个条目：
//! - `manifest.json`：格式版本、应用信息、图层定义、几何数据描述；
//! - `geometry.bin`：postcard 编码的 `Vec<EntityData>`（二进制几何）。

use cad_core::{
    BlockAttributeDefinitionRecord, BlockAttributeValueRecord, BlockData, Constraint,
    DimensionAssociationRecord, EntityData, EntityStyleData, HatchPatternRecord, LayerData,
    LayerState, Layout, LeaderStyle, Markup, NamedDimensionStyle, NamedView, Parameter,
    PdfUnderlayPageRecord, SheetEntry, TableStyle, TextStyle, UnitSettings, XrefRecord,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 当前原生工程格式版本。
pub const CURRENT_FORMAT_VERSION: u32 = 11;
/// 应用名称（写入 manifest）。
pub const APP_NAME: &str = "RustCAD";
/// manifest 条目名。
pub const MANIFEST_ENTRY: &str = "manifest.json";
/// 几何数据条目名。
pub const GEOMETRY_ENTRY: &str = "geometry.bin";
/// 几何数据编码标识。
pub const GEOMETRY_ENCODING: &str = "postcard";

/// `manifest.json` 顶层结构。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format_version: u32,
    pub app: AppInfo,
    pub document: DocumentManifest,
    pub geometry: GeometryInfo,
}

/// 应用信息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

/// 文档元数据：默认图层引用 + 图层定义列表。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentManifest {
    pub default_layer: Uuid,
    pub layers: Vec<LayerData>,
    /// 实体样式覆盖（v2 新增；未列出的实体全部随层）。
    #[serde(default)]
    pub entity_styles: Vec<EntityStyleData>,
    /// 单位显示设置（v5 新增）。
    #[serde(default)]
    pub units: UnitSettings,
    /// 命名视图（v5 新增）。
    #[serde(default)]
    pub named_views: Vec<NamedView>,
    /// 图层状态（v5 新增）。
    #[serde(default)]
    pub layer_states: Vec<LayerState>,
    /// 批注标记（v6 新增）。
    #[serde(default)]
    pub markups: Vec<Markup>,
    /// 文字样式（v6 新增）。
    #[serde(default)]
    pub text_styles: Vec<TextStyle>,
    #[serde(default)]
    pub current_text_style: String,
    /// 多重引线样式（v6 新增）。
    #[serde(default)]
    pub leader_styles: Vec<LeaderStyle>,
    #[serde(default)]
    pub current_leader_style: String,
    /// 表格样式（v6 新增）。
    #[serde(default)]
    pub table_styles: Vec<TableStyle>,
    #[serde(default)]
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
    /// 块定义属性定义（v10 新增）。
    #[serde(default)]
    pub block_definition_attributes: Vec<BlockAttributeDefinitionRecord>,
    /// 块参照属性值（v10 新增）。
    #[serde(default)]
    pub block_ref_attributes: Vec<BlockAttributeValueRecord>,
    /// 标注关联锚点（v10 新增）。
    #[serde(default)]
    pub dimension_associations: Vec<DimensionAssociationRecord>,
    /// 命名标注样式（v10 新增）。
    #[serde(default = "default_dimension_styles")]
    pub dimension_styles: Vec<NamedDimensionStyle>,
    #[serde(default = "default_style_name")]
    pub current_dimension_style: String,
    /// PDF 底图页码（v11 新增）。
    #[serde(default)]
    pub pdf_underlay_pages: Vec<PdfUnderlayPageRecord>,
    /// HATCH 图案与孤岛（v11 新增）。
    #[serde(default)]
    pub hatch_patterns: Vec<HatchPatternRecord>,
}

fn default_dimension_styles() -> Vec<NamedDimensionStyle> {
    vec![NamedDimensionStyle::standard()]
}

fn default_style_name() -> String {
    "Standard".to_string()
}

/// `geometry.bin` 载荷结构（v4 起包含实体与块定义）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryPayload {
    pub entities: Vec<EntityData>,
    #[serde(default)]
    pub blocks: Vec<BlockData>,
}

/// 几何数据载荷描述。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryInfo {
    /// 归档内的载荷条目名。
    pub file: String,
    /// 载荷编码（当前仅支持 [`GEOMETRY_ENCODING`]）。
    pub encoding: String,
    /// 载荷中的实体条数（用于读取时校验）。
    pub count: usize,
}
