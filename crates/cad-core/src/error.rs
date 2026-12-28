use crate::doc::{EntityId, LayerId};
use thiserror::Error;
use uuid::Uuid;

/// 几何构造与计算错误。
#[derive(Debug, Clone, PartialEq, Error)]
pub enum GeomError {
    /// 坐标或角度参数不是有限值（NaN / ±∞）。
    #[error("coordinate must be finite")]
    NonFinite,
    /// 半径必须为有限正数。
    #[error("radius must be positive and finite, got {0}")]
    InvalidRadius(f64),
    /// 圆心角扫描量必须有限、非零且 `|sweep| <= 2π`。
    #[error("sweep angle must be finite, non-zero and within [-2π, 2π], got {0}")]
    InvalidSweep(f64),
    /// Aabb 的最小值大于最大值。
    #[error("invalid aabb: min > max on {0} axis")]
    InvalidAabb(&'static str),
}

/// 文档与事务操作错误。
#[derive(Debug, Clone, PartialEq, Error)]
pub enum DocumentError {
    /// 实体句柄不存在或已删除。
    #[error("entity not found: {0:?}")]
    EntityNotFound(EntityId),
    /// 图层句柄不存在或已删除。
    #[error("layer not found: {0:?}")]
    LayerNotFound(LayerId),
    /// 图层已锁定，禁止增删改其上的实体。
    #[error("layer is locked: {0:?}")]
    LayerLocked(LayerId),
    /// 图层仍被实体引用，不能删除。
    #[error("layer {layer:?} is in use by {count} entities")]
    LayerInUse { layer: LayerId, count: usize },
    /// 默认图层（"0"）不可删除。
    #[error("default layer cannot be removed")]
    CannotRemoveDefaultLayer,
    /// 图层名为空。
    #[error("layer name must not be empty")]
    EmptyLayerName,
    /// 图层名重复（不区分 ASCII 大小写）。
    #[error("layer name already exists: {0}")]
    DuplicateLayerName(String),
    /// 多段线至少需要 2 个点。
    #[error("polyline needs at least 2 points")]
    PolylineTooShort,
    /// 几何坐标含 NaN / ±∞。
    #[error("geometry contains non-finite coordinates")]
    NonFiniteGeometry,
    /// 变换不是相似变换，无法作用于圆 / 圆弧。
    #[error("transform is not a similarity; circle and arc require similarity transforms")]
    InvalidTransform,
    /// 工程数据不包含任何图层。
    #[error("project data contains no layers")]
    NoLayers,
    /// 工程数据的默认图层不在图层列表中。
    #[error("project data default layer {0} is missing from layers")]
    MissingDefaultLayer(Uuid),
    /// 工程数据中的实体引用了不存在的图层。
    #[error("project data references unknown layer {0}")]
    UnknownLayer(Uuid),
    /// 持久化 ID 重复。
    #[error("project data contains duplicate persistent id {0}")]
    DuplicatePersistentId(Uuid),
    /// 线宽必须有限且位于 `[0, 10]` 毫米。
    #[error("lineweight must be finite and within [0, 10] mm, got {0}")]
    InvalidLineweight(f32),
    /// 文字或标注参数非法。
    #[error("invalid annotation: {0}")]
    InvalidAnnotation(&'static str),
    /// 透明度必须有限且位于 `[0, 1]`。
    #[error("transparency must be finite and within [0, 1], got {0}")]
    InvalidTransparency(f32),
    /// 块定义不存在。
    #[error("block definition not found: {0}")]
    BlockNotFound(Uuid),
    /// 块仍被实体引用，不能删除。
    #[error("block {0} is still referenced by entities")]
    BlockInUse(Uuid),
    /// 块名为空。
    #[error("block name must not be empty")]
    EmptyBlockName,
    /// 块名重复（不区分 ASCII 大小写）。
    #[error("block name already exists: {0}")]
    DuplicateBlockName(String),
    /// 块定义内容非法（空、嵌套块等）。
    #[error("invalid block definition: {0}")]
    InvalidBlock(&'static str),
}
