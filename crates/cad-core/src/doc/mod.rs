//! 文档模型：实体、图层、事务 / 撤销 / 重做与变更通知。

mod annotation;
mod block;
mod change;
mod compare;
mod constraints;
mod document;
mod entity;
mod layer;
mod meta;
mod modify;
mod project;
mod shapes;
mod transaction;

pub use annotation::{
    Dimension, DimensionAssociationRecord, DimensionGraphics, DimensionKind, DimensionLink,
    DimensionLinkRole, DimensionStyle, LinearAxis, NamedDimensionStyle, OrdinateAxis, Text,
    estimate_text_width, text_geometry,
};
pub use block::{
    AttributeDefinition, BlockAttributeDefinitionRecord, BlockAttributeValue,
    BlockAttributeValueRecord, BlockComponent, BlockData, BlockDefinition, BlockRef,
};
pub use change::{ChangeSet, ChangeSource, EntityChange, LayerChange, Revision};
pub use compare::{DocumentCompare, compare_documents};
pub use constraints::{
    Constraint, ConstraintKind, Parameter, PointPart, PointRef, SolveReport, evaluate_expression,
    evaluate_parameters, solve_constraints,
};
pub use document::{Document, ResolvedStyle};
pub use entity::{Entity, EntityId, EntityStyle, Geometry};
pub use layer::{
    Color, DEFAULT_LINE_WEIGHT, LINE_WEIGHT_PRESETS, Layer, LayerId, LineType, MAX_LINE_WEIGHT,
    is_valid_lineweight, is_valid_transparency,
};
pub use meta::{
    DocumentMeta, LayerState, LayerStateEntry, Layout, LeaderStyle, LengthUnit, Markup, NamedView,
    SheetEntry, TableStyle, TextStyle, UnitSettings, Viewport, XrefRecord,
};
pub use modify::{
    ChamferResult, FilletResult, break_geometry, chamfer_lines, extend_geometry, fillet_lines,
    join_geometries, offset_geometry, revision_cloud, stretch_geometry, trim_geometry,
};
pub use project::{EntityData, EntityStyleData, LayerData, ProjectData};
pub use shapes::{
    Hatch, HatchPatternRecord, Image, IslandMode, Leader, PdfUnderlayPageRecord, Spline, Table,
    detect_hatch_islands, point_in_polygon,
};
pub use transaction::Transaction;
