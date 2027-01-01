//! 块定义与块参照数据模型。

use super::entity::{EntityStyle, Geometry};
use super::layer::{is_valid_lineweight, is_valid_transparency};
use crate::error::DocumentError;
use crate::geom::{Aabb, Point2, Transform2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 块属性定义（对应 DXF ATTDEF），位置为块局部坐标（相对块基点）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttributeDefinition {
    /// 属性标签（不可为空，块内唯一，不区分大小写）。
    pub tag: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub default_value: String,
    pub position: Point2,
    #[serde(default = "default_attribute_height")]
    pub height: f64,
    #[serde(default = "default_attribute_visible")]
    pub visible: bool,
}

fn default_attribute_height() -> f64 {
    2.5
}

fn default_attribute_visible() -> bool {
    true
}

impl AttributeDefinition {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if self.tag.trim().is_empty() {
            return Err(DocumentError::InvalidBlock(
                "attribute tag must not be empty",
            ));
        }
        if self.tag.chars().any(|c| c.is_control()) || self.tag.len() > 128 {
            return Err(DocumentError::InvalidBlock("attribute tag is invalid"));
        }
        if !(self.position.x.is_finite() && self.position.y.is_finite()) {
            return Err(DocumentError::NonFiniteGeometry);
        }
        if !(self.height.is_finite() && self.height > 0.0) {
            return Err(DocumentError::InvalidBlock(
                "attribute height must be positive",
            ));
        }
        Ok(())
    }
}

/// 块参照上的属性值（对应 DXF ATTRIB，按 tag 与属性定义匹配）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockAttributeValue {
    pub tag: String,
    #[serde(default)]
    pub value: String,
}

/// 块定义属性定义的持久化记录（按块 UUID 关联，存放在文档元数据中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockAttributeDefinitionRecord {
    pub block: Uuid,
    #[serde(default)]
    pub attributes: Vec<AttributeDefinition>,
}

/// 块参照属性值的持久化记录（按实体 UUID 关联，存放在文档元数据中）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockAttributeValueRecord {
    pub entity: Uuid,
    #[serde(default)]
    pub attributes: Vec<BlockAttributeValue>,
}

/// 块参照的持久化表示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockRef {
    /// 引用的块定义持久化 ID。
    pub block: Uuid,
    /// 局部坐标（相对块基点）→ 世界坐标的相似变换。
    pub transform: Transform2,
    /// 块参照上的属性值（运行时持久化到 manifest，不进入几何二进制载荷）。
    #[serde(skip)]
    pub attributes: Vec<BlockAttributeValue>,
}

impl BlockRef {
    /// 块参照插入点（局部原点变换后的世界坐标）。
    pub fn insertion_point(&self) -> Point2 {
        self.transform.transform_point(Point2::new(0.0, 0.0))
    }

    /// 按 tag（不区分 ASCII 大小写）查找属性值。
    pub fn attribute_value(&self, tag: &str) -> Option<&str> {
        let needle = tag.trim();
        self.attributes
            .iter()
            .find(|item| item.tag.trim().eq_ignore_ascii_case(needle))
            .map(|item| item.value.as_str())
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
    pub(crate) attributes: Vec<AttributeDefinition>,
}

impl BlockDefinition {
    pub(crate) fn new_with_attributes(
        name: String,
        base_point: Point2,
        components: Vec<BlockComponent>,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<Self, DocumentError> {
        Self::new_with_id(Uuid::now_v7(), name, base_point, components, attributes)
    }

    pub(crate) fn new_with_id(
        persistent_id: Uuid,
        name: String,
        base_point: Point2,
        components: Vec<BlockComponent>,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<Self, DocumentError> {
        validate_block_base(base_point)?;
        validate_block_components(&components)?;
        validate_attribute_definitions(&attributes)?;
        if components.is_empty() && attributes.is_empty() {
            return Err(DocumentError::InvalidBlock(
                "block must contain at least one entity",
            ));
        }
        Ok(Self {
            persistent_id,
            name,
            base_point,
            components,
            attributes,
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
            attributes: Vec::new(),
        })
    }

    /// 设置属性定义（校验标签唯一性等）。
    pub(crate) fn set_attributes(
        &mut self,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<(), DocumentError> {
        validate_attribute_definitions(&attributes)?;
        self.attributes = attributes;
        Ok(())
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

    pub fn attributes(&self) -> &[AttributeDefinition] {
        &self.attributes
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
    for component in components {
        // 嵌套块参照（Geometry::Block）允许作为组件；展开时由 Document 的深度上限
        // 与相似变换校验防护循环引用。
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

/// 校验属性定义列表：每个定义合法且 tag 在块内唯一（不区分 ASCII 大小写）。
pub(crate) fn validate_attribute_definitions(
    attributes: &[AttributeDefinition],
) -> Result<(), DocumentError> {
    for (index, attribute) in attributes.iter().enumerate() {
        attribute.validate()?;
        let tag = attribute.tag.trim();
        if attributes[..index]
            .iter()
            .any(|prev| prev.tag.trim().eq_ignore_ascii_case(tag))
        {
            return Err(DocumentError::InvalidBlock("duplicate block attribute tag"));
        }
    }
    Ok(())
}

/// 校验块参照变换是否为合法相似变换。
pub(crate) fn validate_block_transform(transform: &Transform2) -> Result<(), DocumentError> {
    if transform.similarity().is_none() {
        return Err(DocumentError::InvalidTransform);
    }
    Ok(())
}
