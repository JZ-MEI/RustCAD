//! cad-core：几何原语、图元、文档模型、事务/撤销（无 GUI / 异步依赖）。
//! 约束见根目录 `ARCHITECTURE.md`。

pub mod doc;
pub mod error;
pub mod geom;
pub mod index;
pub mod pick;
pub mod snap;

pub use doc::{
    AttributeDefinition, BlockAttributeDefinitionRecord, BlockAttributeValue,
    BlockAttributeValueRecord, BlockComponent, BlockData, BlockDefinition, BlockRef, ChamferResult,
    ChangeSet, ChangeSource, Color, Constraint, ConstraintKind, DEFAULT_LINE_WEIGHT, Dimension,
    DimensionAssociationRecord, DimensionGraphics, DimensionKind, DimensionLink, DimensionLinkRole,
    DimensionStyle, Document, DocumentCompare, DocumentMeta, Entity, EntityChange, EntityData,
    EntityId, EntityStyle, EntityStyleData, FilletResult, Geometry, Hatch, HatchPatternRecord,
    Image, IslandMode, LINE_WEIGHT_PRESETS, Layer, LayerChange, LayerData, LayerId, LayerState,
    LayerStateEntry, Layout, Leader, LeaderStyle, LengthUnit, LineType, LinearAxis,
    MAX_LINE_WEIGHT, Markup, NamedDimensionStyle, NamedView, OrdinateAxis, Parameter,
    PdfUnderlayPageRecord, PointPart, PointRef, ProjectData, ResolvedStyle, Revision, SheetEntry,
    SolveReport, Spline, Table, TableStyle, Text, TextStyle, Transaction, UnitSettings, Viewport,
    XrefRecord, break_geometry, chamfer_lines, compare_documents, detect_hatch_islands,
    estimate_text_width, evaluate_expression, evaluate_parameters, extend_geometry, fillet_lines,
    is_valid_lineweight, is_valid_transparency, join_geometries, offset_geometry, revision_cloud,
    solve_constraints, stretch_geometry, text_geometry, trim_geometry,
};
pub use error::{DocumentError, GeomError};
pub use geom::{
    Aabb, Arc, Circle, Ellipse, Point2, Polyline, Segment, Similarity, Transform2, Vector2, cross,
    distance, distance_squared, dot, incircle, intersect_arc_arc, intersect_circle_arc,
    intersect_circle_circle, intersect_segment_arc, intersect_segment_circle, intersect_segments,
    lerp, midpoint, orient2d, pt, vec2,
};
pub use index::SpatialIndex;
pub use pick::{RectSelectMode, pick_in_rect, pick_topmost};
pub use snap::{SnapOptions, SnapResult, SnapType, snap};
