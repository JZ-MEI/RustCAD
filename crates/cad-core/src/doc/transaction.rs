use super::annotation::{Dimension, NamedDimensionStyle};
use super::block::{
    AttributeDefinition, BlockAttributeValue, BlockComponent, BlockDefinition,
    validate_attribute_definitions, validate_block_components,
};
use super::change::ChangeSet;
use super::constraints::{Constraint, Parameter, evaluate_parameters};
use super::document::Document;
use super::entity::{Entity, EntityId, EntityStyle, Geometry};
use super::layer::{Color, Layer, LayerId, LineType, is_valid_lineweight, is_valid_transparency};
use super::meta::{
    DocumentMeta, LayerState, LayerStateEntry, Layout, LeaderStyle, Markup, NamedView, SheetEntry,
    TableStyle, TextStyle, UnitSettings, XrefRecord,
};
use crate::error::DocumentError;
use crate::geom::{Transform2, Vector2};
use uuid::Uuid;

/// 可撤销 / 可重做的原子编辑操作。
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Edit {
    EntityAdded {
        id: EntityId,
        entity: Entity,
    },
    EntityRemoved {
        id: EntityId,
        entity: Entity,
    },
    EntityChanged {
        id: EntityId,
        before: Entity,
        after: Entity,
    },
    LayerAdded {
        id: LayerId,
        layer: Layer,
    },
    LayerRemoved {
        id: LayerId,
        layer: Layer,
    },
    LayerChanged {
        id: LayerId,
        before: Layer,
        after: Layer,
    },
    BlockAdded {
        block: BlockDefinition,
    },
    BlockRemoved {
        block: BlockDefinition,
    },
    BlockChanged {
        before: BlockDefinition,
        after: BlockDefinition,
    },
    MetaChanged {
        before: DocumentMeta,
        after: DocumentMeta,
    },
}

impl Edit {
    /// 正向应用（redo 使用）。
    pub(crate) fn apply(&self, doc: &mut Document) {
        match self {
            Edit::EntityAdded { id, entity } => doc.raw_put_entity(*id, Some(entity.clone())),
            Edit::EntityRemoved { id, .. } => doc.raw_put_entity(*id, None),
            Edit::EntityChanged { id, after, .. } => doc.raw_put_entity(*id, Some(after.clone())),
            Edit::LayerAdded { id, layer } => doc.raw_put_layer(*id, Some(layer.clone())),
            Edit::LayerRemoved { id, .. } => doc.raw_put_layer(*id, None),
            Edit::LayerChanged { id, after, .. } => doc.raw_put_layer(*id, Some(after.clone())),
            Edit::BlockAdded { block } => {
                doc.raw_put_block(block.persistent_id, Some(block.clone()))
            }
            Edit::BlockRemoved { block } => doc.raw_put_block(block.persistent_id, None),
            Edit::BlockChanged { after, .. } => {
                doc.raw_put_block(after.persistent_id, Some(after.clone()))
            }
            Edit::MetaChanged { after, .. } => doc.raw_put_meta(after.clone()),
        }
    }

    /// 反向应用（undo 及事务回滚使用）。
    pub(crate) fn revert(&self, doc: &mut Document) {
        match self {
            Edit::EntityAdded { id, .. } => doc.raw_put_entity(*id, None),
            Edit::EntityRemoved { id, entity } => doc.raw_put_entity(*id, Some(entity.clone())),
            Edit::EntityChanged { id, before, .. } => doc.raw_put_entity(*id, Some(before.clone())),
            Edit::LayerAdded { id, .. } => doc.raw_put_layer(*id, None),
            Edit::LayerRemoved { id, layer } => doc.raw_put_layer(*id, Some(layer.clone())),
            Edit::LayerChanged { id, before, .. } => doc.raw_put_layer(*id, Some(before.clone())),
            Edit::BlockAdded { block } => doc.raw_put_block(block.persistent_id, None),
            Edit::BlockRemoved { block } => {
                doc.raw_put_block(block.persistent_id, Some(block.clone()))
            }
            Edit::BlockChanged { before, .. } => {
                doc.raw_put_block(before.persistent_id, Some(before.clone()))
            }
            Edit::MetaChanged { before, .. } => doc.raw_put_meta(before.clone()),
        }
    }
}

/// 事务：所有文档修改必须在其边界内完成。
///
/// 修改在事务内即时生效（以便后续步骤读取新状态与生成的句柄）；
/// 未调用 [`Transaction::commit`] 就被丢弃（包括闭包返回错误或 panic）时，自动回滚全部修改。
/// 提交时若没有任何有效修改，不递增修订号、不产生变更通知。
pub struct Transaction<'a> {
    doc: &'a mut Document,
    edits: Vec<Edit>,
    committed: bool,
}

impl<'a> Transaction<'a> {
    pub(crate) fn new(doc: &'a mut Document) -> Self {
        Self {
            doc,
            edits: Vec::new(),
            committed: false,
        }
    }

    /// 默认图层（"0"）的句柄。
    pub fn default_layer(&self) -> LayerId {
        self.doc.default_layer()
    }

    /// 提交事务，返回变更摘要；空事务返回 `None`。
    pub fn commit(mut self) -> Option<ChangeSet> {
        self.committed = true;
        if self.edits.is_empty() {
            return None;
        }
        let mut edits = std::mem::take(&mut self.edits);
        self.doc.sync_associative_dimensions(&mut edits);
        Some(self.doc.finish_edit(edits))
    }

    // ---------- 实体操作 ----------

    /// 新增实体到指定图层，返回新句柄。
    pub fn add_entity(
        &mut self,
        geometry: Geometry,
        layer: LayerId,
    ) -> Result<EntityId, DocumentError> {
        geometry.validate()?;
        self.ensure_block_refs(&geometry)?;
        self.ensure_layer_editable(layer)?;
        let entity = Entity::new(layer, geometry);
        let id = self.doc.raw_insert_new_entity(entity.clone());
        self.edits.push(Edit::EntityAdded { id, entity });
        Ok(id)
    }

    /// 删除实体，返回被删除实体的副本。句柄在撤销后可原样恢复。
    pub fn remove_entity(&mut self, id: EntityId) -> Result<Entity, DocumentError> {
        let entity = self.entity_clone(id)?;
        self.ensure_layer_editable(entity.layer)?;
        self.doc.raw_put_entity(id, None);
        self.edits.push(Edit::EntityRemoved {
            id,
            entity: entity.clone(),
        });
        Ok(entity)
    }

    /// 替换实体几何；几何未变化时不记录编辑。
    pub fn update_geometry(
        &mut self,
        id: EntityId,
        geometry: Geometry,
    ) -> Result<(), DocumentError> {
        geometry.validate()?;
        self.ensure_block_refs(&geometry)?;
        let before = self.entity_clone(id)?;
        self.ensure_layer_editable(before.layer)?;
        if before.geometry == geometry {
            return Ok(());
        }
        let after = Entity {
            geometry,
            ..before.clone()
        };
        self.doc.raw_put_entity(id, Some(after.clone()));
        self.edits.push(Edit::EntityChanged { id, before, after });
        Ok(())
    }

    /// 移动实体到另一图层；源图层与目标图层都必须存在且未锁定。
    pub fn set_entity_layer(&mut self, id: EntityId, layer: LayerId) -> Result<(), DocumentError> {
        let before = self.entity_clone(id)?;
        self.ensure_layer_editable(before.layer)?;
        self.ensure_layer_editable(layer)?;
        if before.layer == layer {
            return Ok(());
        }
        let after = Entity {
            layer,
            ..before.clone()
        };
        self.doc.raw_put_entity(id, Some(after.clone()));
        self.edits.push(Edit::EntityChanged { id, before, after });
        Ok(())
    }

    /// 用相似变换变换实体几何；对圆 / 圆弧施加非相似变换返回 [`DocumentError::InvalidTransform`]。
    pub fn transform_entity(
        &mut self,
        id: EntityId,
        transform: &Transform2,
    ) -> Result<(), DocumentError> {
        let current = self.entity_clone(id)?;
        let new_geometry = current
            .geometry
            .try_transformed(transform)
            .ok_or(DocumentError::InvalidTransform)?;
        self.update_geometry(id, new_geometry)
    }

    /// 平移实体。
    pub fn translate_entity(&mut self, id: EntityId, offset: Vector2) -> Result<(), DocumentError> {
        self.transform_entity(id, &Transform2::translation(offset))
    }

    // ---------- 图层操作 ----------

    /// 新增图层，名称去除首尾空白后不得为空，且在同一文档内唯一（不区分 ASCII 大小写）。
    pub fn add_layer(
        &mut self,
        name: impl Into<String>,
        color: Color,
    ) -> Result<LayerId, DocumentError> {
        let name = name.into().trim().to_string();
        self.validate_layer_name(&name, None)?;
        let layer = Layer::new(name, color);
        let id = self.doc.raw_insert_new_layer(layer.clone());
        self.edits.push(Edit::LayerAdded { id, layer });
        Ok(id)
    }

    /// 删除图层；默认图层 "0" 不可删，仍被实体引用的图层不可删。
    pub fn remove_layer(&mut self, id: LayerId) -> Result<(), DocumentError> {
        if id == self.doc.default_layer() {
            return Err(DocumentError::CannotRemoveDefaultLayer);
        }
        let layer = self
            .doc
            .layer(id)
            .cloned()
            .ok_or(DocumentError::LayerNotFound(id))?;
        let count = self
            .doc
            .entities()
            .filter(|(_, entity)| entity.layer == id)
            .count();
        if count > 0 {
            return Err(DocumentError::LayerInUse { layer: id, count });
        }
        self.doc.raw_put_layer(id, None);
        self.edits.push(Edit::LayerRemoved { id, layer });
        Ok(())
    }

    /// 重命名图层。
    pub fn rename_layer(
        &mut self,
        id: LayerId,
        name: impl Into<String>,
    ) -> Result<(), DocumentError> {
        if self.doc.layer(id).is_none() {
            return Err(DocumentError::LayerNotFound(id));
        }
        let name = name.into().trim().to_string();
        self.validate_layer_name(&name, Some(id))?;
        self.update_layer(id, |layer| layer.name = name)
    }

    pub fn set_layer_color(&mut self, id: LayerId, color: Color) -> Result<(), DocumentError> {
        self.update_layer(id, |layer| layer.color = color)
    }

    pub fn set_layer_visible(&mut self, id: LayerId, visible: bool) -> Result<(), DocumentError> {
        self.update_layer(id, |layer| layer.visible = visible)
    }

    /// 锁定 / 解锁图层。锁定后该图层上的实体不可被事务增删改。
    pub fn set_layer_locked(&mut self, id: LayerId, locked: bool) -> Result<(), DocumentError> {
        self.update_layer(id, |layer| layer.locked = locked)
    }

    /// 设置图层默认线型。
    pub fn set_layer_linetype(
        &mut self,
        id: LayerId,
        linetype: LineType,
    ) -> Result<(), DocumentError> {
        self.update_layer(id, |layer| layer.linetype = linetype)
    }

    /// 设置图层默认线宽（毫米，须位于 `[0, 10]`）。
    pub fn set_layer_lineweight(
        &mut self,
        id: LayerId,
        lineweight: f32,
    ) -> Result<(), DocumentError> {
        if !is_valid_lineweight(lineweight) {
            return Err(DocumentError::InvalidLineweight(lineweight));
        }
        self.update_layer(id, |layer| layer.lineweight = lineweight)
    }

    /// 设置图层默认透明度（0 = 不透明，1 = 完全透明）。
    pub fn set_layer_transparency(
        &mut self,
        id: LayerId,
        transparency: f32,
    ) -> Result<(), DocumentError> {
        if !is_valid_transparency(transparency) {
            return Err(DocumentError::InvalidTransparency(transparency));
        }
        self.update_layer(id, |layer| layer.transparency = transparency)
    }

    // ---------- 实体样式覆盖（None = 随层）----------

    /// 整体替换实体样式覆盖；所有项为 `None` 即恢复“随层”。
    pub fn set_entity_style(
        &mut self,
        id: EntityId,
        style: EntityStyle,
    ) -> Result<(), DocumentError> {
        if let Some(lineweight) = style.lineweight {
            if !is_valid_lineweight(lineweight) {
                return Err(DocumentError::InvalidLineweight(lineweight));
            }
        }
        if let Some(transparency) = style.transparency {
            if !is_valid_transparency(transparency) {
                return Err(DocumentError::InvalidTransparency(transparency));
            }
        }
        let before = self.entity_clone(id)?;
        self.ensure_layer_editable(before.layer)?;
        if before.style == style {
            return Ok(());
        }
        let after = Entity {
            style,
            ..before.clone()
        };
        self.doc.raw_put_entity(id, Some(after.clone()));
        self.edits.push(Edit::EntityChanged { id, before, after });
        Ok(())
    }

    /// 设置实体颜色覆盖；`None` 恢复随层。
    pub fn set_entity_color(
        &mut self,
        id: EntityId,
        color: Option<Color>,
    ) -> Result<(), DocumentError> {
        let mut style = self.entity_clone(id)?.style;
        style.color = color;
        self.set_entity_style(id, style)
    }

    /// 设置实体线型覆盖；`None` 恢复随层。
    pub fn set_entity_linetype(
        &mut self,
        id: EntityId,
        linetype: Option<LineType>,
    ) -> Result<(), DocumentError> {
        let mut style = self.entity_clone(id)?.style;
        style.linetype = linetype;
        self.set_entity_style(id, style)
    }

    /// 设置实体线宽覆盖（毫米）；`None` 恢复随层。
    pub fn set_entity_lineweight(
        &mut self,
        id: EntityId,
        lineweight: Option<f32>,
    ) -> Result<(), DocumentError> {
        let mut style = self.entity_clone(id)?.style;
        style.lineweight = lineweight;
        self.set_entity_style(id, style)
    }

    /// 设置实体透明度覆盖（0 = 不透明，1 = 完全透明）；`None` 恢复随层。
    pub fn set_entity_transparency(
        &mut self,
        id: EntityId,
        transparency: Option<f32>,
    ) -> Result<(), DocumentError> {
        let mut style = self.entity_clone(id)?.style;
        style.transparency = transparency;
        self.set_entity_style(id, style)
    }

    // ---------- 块定义操作 ----------

    /// 新增块定义，返回块的持久化 ID。组件几何应已相对块基点平移。
    pub fn add_block_definition(
        &mut self,
        name: impl Into<String>,
        base_point: crate::geom::Point2,
        components: Vec<BlockComponent>,
    ) -> Result<Uuid, DocumentError> {
        self.add_block_definition_with_attributes(name, base_point, components, Vec::new())
    }

    /// 新增带属性定义（ATTDEF）的块定义。
    pub fn add_block_definition_with_attributes(
        &mut self,
        name: impl Into<String>,
        base_point: crate::geom::Point2,
        components: Vec<BlockComponent>,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<Uuid, DocumentError> {
        let name = name.into().trim().to_string();
        if name.is_empty() {
            return Err(DocumentError::EmptyBlockName);
        }
        if self
            .doc
            .blocks
            .values()
            .any(|block| block.name.eq_ignore_ascii_case(&name))
        {
            return Err(DocumentError::DuplicateBlockName(name));
        }
        validate_block_components(&components)?;
        validate_attribute_definitions(&attributes)?;
        let definition =
            BlockDefinition::new_with_attributes(name, base_point, components, attributes)?;
        let uuid = definition.persistent_id();
        self.doc.raw_put_block(uuid, Some(definition.clone()));
        self.edits.push(Edit::BlockAdded { block: definition });
        Ok(uuid)
    }

    /// 以指定的持久化 ID 新增块定义（用于 DXF 嵌套块 / 外部参照的两阶段构建）。
    pub fn add_block_definition_with_uuid(
        &mut self,
        uuid: Uuid,
        name: impl Into<String>,
        base_point: crate::geom::Point2,
        components: Vec<BlockComponent>,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<(), DocumentError> {
        let name = name.into().trim().to_string();
        if name.is_empty() {
            return Err(DocumentError::EmptyBlockName);
        }
        if self.doc.blocks.contains_key(&uuid) {
            return Err(DocumentError::DuplicatePersistentId(uuid));
        }
        if self
            .doc
            .blocks
            .values()
            .any(|block| block.name.eq_ignore_ascii_case(&name))
        {
            return Err(DocumentError::DuplicateBlockName(name));
        }
        let definition =
            BlockDefinition::new_with_id(uuid, name, base_point, components, attributes)?;
        self.doc.raw_put_block(uuid, Some(definition.clone()));
        self.edits.push(Edit::BlockAdded { block: definition });
        Ok(())
    }

    /// 替换块定义的属性定义列表（保留块 UUID、名称、基点与组件）。
    pub fn set_block_definition_attributes(
        &mut self,
        uuid: Uuid,
        attributes: Vec<AttributeDefinition>,
    ) -> Result<(), DocumentError> {
        validate_attribute_definitions(&attributes)?;
        let before = self
            .doc
            .blocks
            .get(&uuid)
            .cloned()
            .ok_or(DocumentError::BlockNotFound(uuid))?;
        let mut after = before.clone();
        after.set_attributes(attributes)?;
        self.doc.raw_put_block(uuid, Some(after.clone()));
        self.edits.push(Edit::BlockChanged { before, after });
        Ok(())
    }

    /// 设置块参照上某个属性标签的值（不存在则新增；标签需在块属性定义中或已存在）。
    pub fn set_block_attribute_value(
        &mut self,
        id: EntityId,
        tag: &str,
        value: impl Into<String>,
    ) -> Result<(), DocumentError> {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err(DocumentError::InvalidBlock("attribute tag is empty"));
        }
        let before = self.entity_clone(id)?;
        let Geometry::Block(mut block_ref) = before.geometry.clone() else {
            return Err(DocumentError::InvalidBlock(
                "entity is not a block reference",
            ));
        };
        let definition = self
            .doc
            .blocks
            .get(&block_ref.block)
            .ok_or(DocumentError::BlockNotFound(block_ref.block))?;
        let canonical = definition
            .attributes
            .iter()
            .find(|attr| attr.tag.trim().eq_ignore_ascii_case(tag))
            .map(|attr| attr.tag.trim().to_string())
            .or_else(|| {
                block_ref
                    .attributes
                    .iter()
                    .find(|item| item.tag.trim().eq_ignore_ascii_case(tag))
                    .map(|item| item.tag.trim().to_string())
            })
            .ok_or(DocumentError::InvalidBlock("unknown block attribute tag"))?;
        let value = value.into();
        if let Some(existing) = block_ref
            .attributes
            .iter_mut()
            .find(|item| item.tag.eq_ignore_ascii_case(&canonical))
        {
            if existing.value == value {
                return Ok(());
            }
            existing.value = value;
        } else {
            block_ref.attributes.push(BlockAttributeValue {
                tag: canonical,
                value,
            });
        }
        let after = Entity {
            geometry: Geometry::Block(block_ref),
            ..before.clone()
        };
        self.doc.raw_put_entity(id, Some(after.clone()));
        self.edits.push(Edit::EntityChanged { id, before, after });
        Ok(())
    }

    /// 设置标注的关联锚点；空列表表示取消关联。
    pub fn set_dimension_associations(
        &mut self,
        id: EntityId,
        associations: Vec<super::annotation::DimensionLink>,
    ) -> Result<(), DocumentError> {
        for link in &associations {
            if !(link.point.x.is_finite() && link.point.y.is_finite()) {
                return Err(DocumentError::NonFiniteGeometry);
            }
        }
        let before = self.entity_clone(id)?;
        let Geometry::Dimension(mut dimension) = before.geometry.clone() else {
            return Err(DocumentError::InvalidAnnotation(
                "entity is not a dimension",
            ));
        };
        if dimension.associations == associations {
            return Ok(());
        }
        dimension.associations = associations;
        let after = Entity {
            geometry: Geometry::Dimension(Dimension {
                kind: dimension.kind,
                style: dimension.style,
                associations: dimension.associations,
            }),
            ..before.clone()
        };
        self.doc.raw_put_entity(id, Some(after.clone()));
        self.edits.push(Edit::EntityChanged { id, before, after });
        Ok(())
    }

    /// 删除块定义；仍被实体引用时拒绝。
    pub fn remove_block_definition(&mut self, uuid: Uuid) -> Result<(), DocumentError> {
        let block = self
            .doc
            .blocks
            .get(&uuid)
            .cloned()
            .ok_or(DocumentError::BlockNotFound(uuid))?;
        let used = self.doc.entities().any(
            |(_, entity)| matches!(entity.geometry, Geometry::Block(ref r) if r.block == uuid),
        );
        if used {
            return Err(DocumentError::BlockInUse(uuid));
        }
        self.doc.raw_put_block(uuid, None);
        self.edits.push(Edit::BlockRemoved { block });
        Ok(())
    }

    /// 用新组件替换已有块定义（保留名称/基点/UUID，用于外部参照重载）。
    pub fn replace_block_definition(
        &mut self,
        uuid: Uuid,
        components: Vec<BlockComponent>,
    ) -> Result<(), DocumentError> {
        validate_block_components(&components)?;
        let before = self
            .doc
            .blocks
            .get(&uuid)
            .cloned()
            .ok_or(DocumentError::BlockNotFound(uuid))?;
        let after = BlockDefinition {
            persistent_id: before.persistent_id,
            name: before.name.clone(),
            base_point: before.base_point,
            components,
            attributes: before.attributes.clone(),
        };
        self.doc.raw_put_block(uuid, Some(after.clone()));
        self.edits.push(Edit::BlockChanged { before, after });
        Ok(())
    }

    // ---------- 布局 / 图纸集 / 外部参照元数据 ----------

    pub fn save_layout(&mut self, layout: Layout) -> Result<(), DocumentError> {
        layout.validate()?;
        let name = layout.name.trim().to_string();
        self.update_meta(|meta| {
            let mut layout = layout;
            layout.name = name.clone();
            if let Some(existing) = meta
                .layouts
                .iter_mut()
                .find(|l| l.name.eq_ignore_ascii_case(&name))
            {
                *existing = layout;
            } else {
                meta.layouts.push(layout);
            }
            Ok(())
        })
    }

    pub fn remove_layout(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        self.update_meta(|meta| {
            meta.layouts
                .retain(|layout| !layout.name.eq_ignore_ascii_case(&needle));
            if meta.current_layout.eq_ignore_ascii_case(&needle) {
                meta.current_layout.clear();
            }
            Ok(())
        })
    }

    pub fn set_current_layout(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        if !needle.is_empty()
            && !self
                .doc
                .meta
                .layouts
                .iter()
                .any(|l| l.name.eq_ignore_ascii_case(&needle))
        {
            return Err(DocumentError::InvalidAnnotation("layout not found"));
        }
        self.update_meta(|meta| {
            meta.current_layout = if needle.is_empty() {
                String::new()
            } else {
                meta.layouts
                    .iter()
                    .find(|l| l.name.eq_ignore_ascii_case(&needle))
                    .map(|l| l.name.clone())
                    .unwrap_or(needle)
            };
            Ok(())
        })
    }

    pub fn save_sheet_set_title(&mut self, title: impl Into<String>) -> Result<(), DocumentError> {
        let title = title.into().trim().to_string();
        self.update_meta(|meta| {
            meta.sheet_set_title = title;
            Ok(())
        })
    }

    pub fn add_sheet(&mut self, sheet: SheetEntry) -> Result<(), DocumentError> {
        sheet.validate()?;
        self.update_meta(|meta| {
            if let Some(existing) = meta
                .sheets
                .iter_mut()
                .find(|s| s.number.eq_ignore_ascii_case(sheet.number.trim()))
            {
                *existing = sheet;
            } else {
                meta.sheets.push(sheet);
            }
            Ok(())
        })
    }

    pub fn remove_sheet(&mut self, index: usize) -> Result<(), DocumentError> {
        if index >= self.doc.meta.sheets.len() {
            return Err(DocumentError::InvalidAnnotation("sheet index out of range"));
        }
        self.update_meta(|meta| {
            if index < meta.sheets.len() {
                meta.sheets.remove(index);
            }
            Ok(())
        })
    }

    pub fn save_xref_record(&mut self, record: XrefRecord) -> Result<(), DocumentError> {
        record.validate()?;
        self.update_meta(|meta| {
            if let Some(existing) = meta
                .xrefs
                .iter_mut()
                .find(|x| x.name.eq_ignore_ascii_case(record.name.trim()))
            {
                *existing = record;
            } else {
                meta.xrefs.push(record);
            }
            Ok(())
        })
    }

    pub fn remove_xref_record(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        self.update_meta(|meta| {
            meta.xrefs.retain(|x| !x.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    // ---------- 参数化约束与命名参数 ----------

    pub fn add_constraint(&mut self, constraint: Constraint) -> Result<(), DocumentError> {
        constraint.validate()?;
        self.update_meta(|meta| {
            meta.constraints.push(constraint);
            Ok(())
        })
    }

    pub fn remove_constraint(&mut self, index: usize) -> Result<(), DocumentError> {
        if index >= self.doc.meta.constraints.len() {
            return Err(DocumentError::InvalidAnnotation(
                "constraint index out of range",
            ));
        }
        self.update_meta(|meta| {
            if index < meta.constraints.len() {
                meta.constraints.remove(index);
            }
            Ok(())
        })
    }

    pub fn save_parameter(&mut self, parameter: Parameter) -> Result<(), DocumentError> {
        parameter.validate()?;
        let name = parameter.name.trim().to_string();
        let mut trial = self.doc.meta.parameters.clone();
        if let Some(existing) = trial.iter_mut().find(|p| p.name.trim() == name) {
            *existing = Parameter {
                name: name.clone(),
                expression: parameter.expression.trim().to_string(),
            };
        } else {
            trial.push(Parameter {
                name: name.clone(),
                expression: parameter.expression.trim().to_string(),
            });
        }
        evaluate_parameters(&trial)
            .map_err(|_| DocumentError::InvalidAnnotation("invalid parameter expression"))?;
        self.update_meta(|meta| {
            let normalized = Parameter {
                name: name.clone(),
                expression: parameter.expression.trim().to_string(),
            };
            if let Some(existing) = meta.parameters.iter_mut().find(|p| p.name.trim() == name) {
                *existing = normalized;
            } else {
                meta.parameters.push(normalized);
            }
            Ok(())
        })
    }

    pub fn remove_parameter(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        self.update_meta(|meta| {
            meta.parameters.retain(|p| p.name.trim() != needle);
            Ok(())
        })
    }

    // ---------- 文档元数据（单位 / 命名视图 / 图层状态）----------

    pub fn set_units(&mut self, units: UnitSettings) -> Result<(), DocumentError> {
        units.validate()?;
        self.update_meta(|meta| {
            meta.units = units;
            Ok(())
        })
    }

    pub fn save_named_view(
        &mut self,
        name: impl Into<String>,
        center: crate::geom::Point2,
        zoom: f64,
    ) -> Result<(), DocumentError> {
        let name = name.into().trim().to_string();
        let view = NamedView {
            name: name.clone(),
            center,
            zoom,
        };
        view.validate()?;
        self.update_meta(|meta| {
            meta.named_views
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&name));
            meta.named_views.push(view);
            Ok(())
        })
    }

    pub fn remove_named_view(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        self.update_meta(|meta| {
            meta.named_views
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    /// 把当前所有图层属性保存为命名图层状态。
    pub fn save_layer_state(&mut self, name: impl Into<String>) -> Result<(), DocumentError> {
        let name = name.into().trim().to_string();
        if name.is_empty() {
            return Err(DocumentError::InvalidAnnotation(
                "layer state name must not be empty",
            ));
        }
        let layers: Vec<LayerStateEntry> = self
            .doc
            .layers()
            .map(|(_, layer)| LayerStateEntry {
                name: layer.name.clone(),
                color: layer.color,
                linetype: layer.linetype,
                lineweight: layer.lineweight,
                transparency: layer.transparency,
                visible: layer.visible,
                locked: layer.locked,
            })
            .collect();
        let state = LayerState {
            name: name.clone(),
            layers,
        };
        state.validate()?;
        self.update_meta(|meta| {
            meta.layer_states
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&name));
            meta.layer_states.push(state);
            Ok(())
        })
    }

    pub fn remove_layer_state(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        self.update_meta(|meta| {
            meta.layer_states
                .retain(|existing| !existing.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    // ---------- 批注与样式管理 ----------

    pub fn add_markup(
        &mut self,
        position: crate::geom::Point2,
        text: impl Into<String>,
    ) -> Result<(), DocumentError> {
        let markup = Markup {
            position,
            text: text.into(),
        };
        markup.validate()?;
        self.update_meta(|meta| {
            meta.markups.push(markup);
            Ok(())
        })
    }

    pub fn remove_markup(&mut self, index: usize) -> Result<(), DocumentError> {
        if index >= self.doc.meta.markups.len() {
            return Err(DocumentError::InvalidAnnotation(
                "markup index out of range",
            ));
        }
        self.update_meta(|meta| {
            if index < meta.markups.len() {
                meta.markups.remove(index);
            }
            Ok(())
        })
    }

    pub fn save_text_style(&mut self, style: TextStyle) -> Result<(), DocumentError> {
        style.validate()?;
        self.update_meta(|meta| {
            let name = style.name.trim().to_string();
            let mut style = style;
            style.name = name.clone();
            if let Some(existing) = meta
                .text_styles
                .iter_mut()
                .find(|s| s.name.eq_ignore_ascii_case(&name))
            {
                *existing = style;
            } else {
                meta.text_styles.push(style);
            }
            Ok(())
        })
    }

    pub fn remove_text_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        if needle.eq_ignore_ascii_case("Standard") {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove Standard text style",
            ));
        }
        if self
            .doc
            .meta
            .current_text_style
            .eq_ignore_ascii_case(&needle)
        {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove current text style",
            ));
        }
        self.update_meta(|meta| {
            meta.text_styles
                .retain(|s| !s.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    pub fn set_current_text_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim();
        let canonical = self
            .doc
            .meta
            .text_styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(needle))
            .map(|s| s.name.clone())
            .ok_or(DocumentError::InvalidAnnotation("text style not found"))?;
        self.update_meta(|meta| {
            meta.current_text_style = canonical;
            Ok(())
        })
    }

    pub fn save_dimension_style(
        &mut self,
        style: NamedDimensionStyle,
    ) -> Result<(), DocumentError> {
        style.validate()?;
        self.update_meta(|meta| {
            let name = style.name.trim().to_string();
            let mut style = style;
            style.name = name.clone();
            if let Some(existing) = meta
                .dimension_styles
                .iter_mut()
                .find(|s| s.name.eq_ignore_ascii_case(&name))
            {
                *existing = style;
            } else {
                meta.dimension_styles.push(style);
            }
            Ok(())
        })
    }

    pub fn remove_dimension_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        if needle.eq_ignore_ascii_case("Standard") {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove Standard dimension style",
            ));
        }
        if self
            .doc
            .meta
            .current_dimension_style
            .eq_ignore_ascii_case(&needle)
        {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove current dimension style",
            ));
        }
        self.update_meta(|meta| {
            meta.dimension_styles
                .retain(|s| !s.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    pub fn set_current_dimension_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim();
        let canonical = self
            .doc
            .meta
            .dimension_styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(needle))
            .map(|s| s.name.clone())
            .ok_or(DocumentError::InvalidAnnotation(
                "dimension style not found",
            ))?;
        self.update_meta(|meta| {
            meta.current_dimension_style = canonical;
            Ok(())
        })
    }

    pub fn save_leader_style(&mut self, style: LeaderStyle) -> Result<(), DocumentError> {
        style.validate()?;
        self.update_meta(|meta| {
            let name = style.name.trim().to_string();
            let mut style = style;
            style.name = name.clone();
            if let Some(existing) = meta
                .leader_styles
                .iter_mut()
                .find(|s| s.name.eq_ignore_ascii_case(&name))
            {
                *existing = style;
            } else {
                meta.leader_styles.push(style);
            }
            Ok(())
        })
    }

    pub fn remove_leader_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        if needle.eq_ignore_ascii_case("Standard") {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove Standard leader style",
            ));
        }
        if self
            .doc
            .meta
            .current_leader_style
            .eq_ignore_ascii_case(&needle)
        {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove current leader style",
            ));
        }
        self.update_meta(|meta| {
            meta.leader_styles
                .retain(|s| !s.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    pub fn set_current_leader_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim();
        let canonical = self
            .doc
            .meta
            .leader_styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(needle))
            .map(|s| s.name.clone())
            .ok_or(DocumentError::InvalidAnnotation("leader style not found"))?;
        self.update_meta(|meta| {
            meta.current_leader_style = canonical;
            Ok(())
        })
    }

    pub fn save_table_style(&mut self, style: TableStyle) -> Result<(), DocumentError> {
        style.validate()?;
        self.update_meta(|meta| {
            let name = style.name.trim().to_string();
            let mut style = style;
            style.name = name.clone();
            if let Some(existing) = meta
                .table_styles
                .iter_mut()
                .find(|s| s.name.eq_ignore_ascii_case(&name))
            {
                *existing = style;
            } else {
                meta.table_styles.push(style);
            }
            Ok(())
        })
    }

    pub fn remove_table_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim().to_string();
        if needle.eq_ignore_ascii_case("Standard") {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove Standard table style",
            ));
        }
        if self
            .doc
            .meta
            .current_table_style
            .eq_ignore_ascii_case(&needle)
        {
            return Err(DocumentError::InvalidAnnotation(
                "cannot remove current table style",
            ));
        }
        self.update_meta(|meta| {
            meta.table_styles
                .retain(|s| !s.name.eq_ignore_ascii_case(&needle));
            Ok(())
        })
    }

    pub fn set_current_table_style(&mut self, name: &str) -> Result<(), DocumentError> {
        let needle = name.trim();
        let canonical = self
            .doc
            .meta
            .table_styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(needle))
            .map(|s| s.name.clone())
            .ok_or(DocumentError::InvalidAnnotation("table style not found"))?;
        self.update_meta(|meta| {
            meta.current_table_style = canonical;
            Ok(())
        })
    }

    /// 恢复命名图层状态（按图层名匹配，应用到当前文档中存在的图层）。
    pub fn restore_layer_state(&mut self, name: &str) -> Result<usize, DocumentError> {
        let needle = name.trim();
        let state = self
            .doc
            .meta
            .layer_states
            .iter()
            .find(|state| state.name.eq_ignore_ascii_case(needle))
            .cloned()
            .ok_or(DocumentError::InvalidAnnotation("layer state not found"))?;
        let mut updated = 0usize;
        for entry in &state.layers {
            let Some(id) = self.doc.layer_by_name(&entry.name) else {
                continue;
            };
            let entry = entry.clone();
            self.update_layer(id, |layer| {
                layer.color = entry.color;
                layer.linetype = entry.linetype;
                layer.lineweight = entry.lineweight;
                layer.transparency = entry.transparency;
                layer.visible = entry.visible;
                layer.locked = entry.locked;
            })?;
            updated += 1;
        }
        Ok(updated)
    }

    fn update_meta(
        &mut self,
        change: impl FnOnce(&mut DocumentMeta) -> Result<(), DocumentError>,
    ) -> Result<(), DocumentError> {
        let before = self.doc.meta.clone();
        let mut after = before.clone();
        change(&mut after)?;
        if after != before {
            self.doc.raw_put_meta(after.clone());
            self.edits.push(Edit::MetaChanged { before, after });
        }
        Ok(())
    }

    // ---------- 内部辅助 ----------

    fn ensure_block_refs(&self, geometry: &Geometry) -> Result<(), DocumentError> {
        if let Geometry::Block(block_ref) = geometry {
            if !self.doc.blocks.contains_key(&block_ref.block) {
                return Err(DocumentError::BlockNotFound(block_ref.block));
            }
        }
        Ok(())
    }

    fn entity_clone(&self, id: EntityId) -> Result<Entity, DocumentError> {
        self.doc
            .entity(id)
            .cloned()
            .ok_or(DocumentError::EntityNotFound(id))
    }

    fn ensure_layer_editable(&self, layer: LayerId) -> Result<(), DocumentError> {
        match self.doc.layer(layer) {
            None => Err(DocumentError::LayerNotFound(layer)),
            Some(l) if l.locked => Err(DocumentError::LayerLocked(layer)),
            Some(_) => Ok(()),
        }
    }

    fn validate_layer_name(
        &self,
        name: &str,
        exclude: Option<LayerId>,
    ) -> Result<(), DocumentError> {
        if name.is_empty() {
            return Err(DocumentError::EmptyLayerName);
        }
        let duplicate = self
            .doc
            .layers()
            .any(|(id, layer)| Some(id) != exclude && layer.name.eq_ignore_ascii_case(name));
        if duplicate {
            return Err(DocumentError::DuplicateLayerName(name.to_string()));
        }
        Ok(())
    }

    fn update_layer(
        &mut self,
        id: LayerId,
        change: impl FnOnce(&mut Layer),
    ) -> Result<(), DocumentError> {
        let before = self
            .doc
            .layer(id)
            .cloned()
            .ok_or(DocumentError::LayerNotFound(id))?;
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return Ok(());
        }
        self.doc.raw_put_layer(id, Some(after.clone()));
        self.edits.push(Edit::LayerChanged { id, before, after });
        Ok(())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if self.committed || self.edits.is_empty() {
            return;
        }
        let count = self.edits.len();
        let _span = tracing::debug_span!("transaction_rollback", edits = count).entered();
        for edit in self.edits.drain(..).rev() {
            edit.revert(self.doc);
        }
        tracing::debug!("transaction rolled back");
    }
}
