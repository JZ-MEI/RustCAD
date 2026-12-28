//! 块定义与块参照数据模型。

use super::entity::{EntityStyle, Geometry};
use super::layer::{is_valid_lineweight, is_valid_transparency};
use crate::error::DocumentError;
use crate::geom::{Aabb, Point2, Transform2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 块参照的持久化表示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockRef {
    /// 引用的块定义持久化 ID。
    pub block: Uuid,
    /// 局部坐标（相对块基点）→ 世界坐标的相似变换。
    pub transform: Transform2,
}

impl BlockRef {
    /// 块参照插入点（局部原点变换后的世界坐标）。
    pub fn insertion_point(&self) -> Point2 {
        self.transform.transform_point(Point2::new(0.0, 0.0))
    }
}

/// 块定义中的组成实体（几何相对块基点存储）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockComponent {
    /// 组件所属图层名（插入时按当前文档图层名解析；不存在时回退到块参照样式）。
    pub layer_name: String,
    #[serde(default)]
    pub style: EntityStyle,
    pub geometry: Geometry,
}

/// 块的持久化表示（存放在原生格式二进制几何载荷中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockData {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub base_point: Point2,
    pub components: Vec<BlockComponent>,
}

/// 块定义（运行时模型）。
#[derive(Debug, Clone, PartialEq)]
pub struct BlockDefinition {
    pub(crate) persistent_id: Uuid,
    pub(crate) name: String,
    pub(crate) base_point: Point2,
    pub(crate) components: Vec<BlockComponent>,
}

impl BlockDefinition {
    pub(crate) fn new(
        name: String,
        base_point: Point2,
        components: Vec<BlockComponent>,
    ) -> Result<Self, DocumentError> {
        validate_block_base(base_point)?;
        validate_block_components(&components)?;
        Ok(Self {
            persistent_id: Uuid::now_v7(),
            name,
            base_point,
            components,
        })
    }

    pub fn from_data(data: BlockData) -> Result<Self, DocumentError> {
        validate_block_base(data.base_point)?;
        validate_block_components(&data.components)?;
        Ok(Self {
            persistent_id: data.id,
            name: data.name.trim().to_string(),
            base_point: data.base_point,
            components: data.components,
        })
    }

    pub fn to_data(&self) -> BlockData {
        BlockData {
            id: self.persistent_id,
            name: self.name.clone(),
            base_point: self.base_point,
            components: self.components.clone(),
        }
    }

    pub fn persistent_id(&self) -> Uuid {
        self.persistent_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn base_point(&self) -> Point2 {
        self.base_point
    }

    pub fn components(&self) -> &[BlockComponent] {
        &self.components
    }

    /// 组件局部几何的总包围盒。
    pub fn local_bounds(&self) -> Option<Aabb> {
        components_bounds(&self.components)
    }
}

pub(crate) fn components_bounds(components: &[BlockComponent]) -> Option<Aabb> {
    let mut out: Option<Aabb> = None;
    for component in components {
        if let Some(bbox) = component.geometry.bounding_box() {
            out = Some(match out {
                Some(current) => current.union(&bbox),
                None => bbox,
            });
        }
    }
    out
}

fn validate_block_base(base: Point2) -> Result<(), DocumentError> {
    if base.x.is_finite() && base.y.is_finite() {
        Ok(())
    } else {
        Err(DocumentError::NonFiniteGeometry)
    }
}

pub(crate) fn validate_block_components(
    components: &[BlockComponent],
) -> Result<(), DocumentError> {
    if components.is_empty() {
        return Err(DocumentError::InvalidBlock(
            "block must contain at least one entity",
        ));
    }
    for component in components {
        if matches!(component.geometry, Geometry::Block(_)) {
            return Err(DocumentError::InvalidBlock(
                "nested blocks are not supported",
            ));
        }
        component.geometry.validate()?;
        if let Some(lineweight) = component.style.lineweight {
            if !is_valid_lineweight(lineweight) {
                return Err(DocumentError::InvalidLineweight(lineweight));
            }
        }
        if let Some(transparency) = component.style.transparency {
            if !is_valid_transparency(transparency) {
                return Err(DocumentError::InvalidTransparency(transparency));
            }
        }
    }
    Ok(())
}

impl TryFrom<BlockData> for BlockDefinition {
    type Error = DocumentError;

    fn try_from(data: BlockData) -> Result<Self, Self::Error> {
        Self::from_data(data)
    }
}

/// 校验块参照变换是否为合法相似变换。
pub(crate) fn validate_block_transform(transform: &Transform2) -> Result<(), DocumentError> {
    if transform.similarity().is_none() {
        return Err(DocumentError::InvalidTransform);
    }
    Ok(())
}
