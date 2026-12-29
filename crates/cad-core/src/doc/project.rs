//! 持久化快照模型：只含 UUID 引用，与运行时句柄（`EntityId` / `LayerId`）无关。
//!
//! 保存时由 [`Document::to_project`](super::Document::to_project) 导出，
//! 加载时由 [`Document::from_project`](super::Document::from_project) 重建文档。

use super::annotation::{DimensionAssociationRecord, NamedDimensionStyle};
use super::block::{BlockAttributeDefinitionRecord, BlockAttributeValueRecord, BlockData};
use super::constraints::{Constraint, Parameter};
use super::entity::Geometry;
use super::layer::{Color, DEFAULT_LINE_WEIGHT, LineType};
use super::meta::{
    LayerState, Layout, LeaderStyle, Markup, NamedView, SheetEntry, TableStyle, TextStyle,
    UnitSettings, XrefRecord,
};
use super::shapes::{HatchPatternRecord, PdfUnderlayPageRecord};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 完整工程数据快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectData {
    /// 默认图层（"0"）的持久化 ID。
    pub default_layer: Uuid,
    pub layers: Vec<LayerData>,
    pub entities: Vec<EntityData>,
    /// 实体样式覆盖（只记录非“随层”的项）。
    #[serde(default)]
    pub entity_styles: Vec<EntityStyleData>,
    /// 块定义列表（v4 新增；旧版本文件缺省为空）。
    #[serde(default)]
    pub blocks: Vec<BlockData>,
    /// 单位显示设置（v5 新增）。
    #[serde(default)]
    pub units: UnitSettings,
    /// 命名视图（v5 新增）。
    #[serde(default)]
    pub named_views: Vec<NamedView>,
    /// 图层状态（v5 新增）。
    #[serde(default)]
    pub layer_states: Vec<LayerState>,
    /// 画布批注标记（v6 新增）。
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
    /// 块定义属性定义（v10 新增，manifest 侧车）。
    #[serde(default)]
    pub block_definition_attributes: Vec<BlockAttributeDefinitionRecord>,
    /// 块参照属性值（v10 新增，manifest 侧车）。
    #[serde(default)]
    pub block_ref_attributes: Vec<BlockAttributeValueRecord>,
    /// 标注关联锚点（v10 新增，manifest 侧车）。
    #[serde(default)]
    pub dimension_associations: Vec<DimensionAssociationRecord>,
    /// 命名标注样式（v10 新增）。
    #[serde(default)]
    pub dimension_styles: Vec<NamedDimensionStyle>,
    #[serde(default)]
    pub current_dimension_style: String,
    #[serde(default)]
    pub pdf_underlay_pages: Vec<PdfUnderlayPageRecord>,
    #[serde(default)]
    pub hatch_patterns: Vec<HatchPatternRecord>,
}

/// 图层的持久化表示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerData {
    pub id: Uuid,
    pub name: String,
    pub color: Color,
    /// 图层默认线型（旧版本文件缺省为 Continuous）。
    #[serde(default)]
    pub linetype: LineType,
    /// 图层默认线宽，毫米（旧版本文件缺省为 0.5）。
    #[serde(default = "default_lineweight")]
    pub lineweight: f32,
    /// 图层默认透明度：0 = 不透明，1 = 完全透明（旧版本文件缺省为 0）。
    #[serde(default)]
    pub transparency: f32,
    pub visible: bool,
    pub locked: bool,
}

fn default_lineweight() -> f32 {
    DEFAULT_LINE_WEIGHT
}

/// 实体的持久化表示（图层用 UUID 引用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityData {
    pub id: Uuid,
    pub layer: Uuid,
    pub geometry: Geometry,
}

/// 实体样式覆盖的持久化表示；未出现的项表示“随层”。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityStyleData {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linetype: Option<LineType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineweight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparency: Option<f32>,
}
