use super::annotation::{
    Dimension, DimensionAssociationRecord, DimensionKind, DimensionLink, DimensionLinkRole,
    NamedDimensionStyle, Text,
};
use super::block::{
    AttributeDefinition, BlockAttributeDefinitionRecord, BlockAttributeValue,
    BlockAttributeValueRecord, BlockComponent, BlockData, BlockDefinition, BlockRef,
    validate_attribute_definitions,
};
use super::change::{ChangeSet, ChangeSource, Revision};
use super::constraints::{Constraint, Parameter};
use super::entity::{Entity, EntityId, EntityStyle, Geometry};
use super::layer::{Color, Layer, LayerId, LineType, is_valid_lineweight, is_valid_transparency};
use super::meta::{DocumentMeta, LeaderStyle, Markup, TableStyle, TextStyle};
use super::project::{EntityData, EntityStyleData, LayerData, ProjectData};
use super::shapes::{HatchPatternRecord, PdfUnderlayPageRecord};
use super::transaction::{Edit, Transaction};
use crate::error::DocumentError;
use crate::geom::{Aabb, Point2, Transform2};
use crate::index::SpatialIndex;
use slotmap::SlotMap;
use std::collections::HashMap;
use std::fmt;
use uuid::Uuid;

/// 撤销 / 重做历史最大保留步数（避免大文档历史无限占用内存）。
const MAX_HISTORY_STEPS: usize = 200;
/// 撤销 / 重做栈中累计编辑记录上限（避免单次批量操作包含海量实体克隆时内存暴涨）。
const MAX_HISTORY_TOTAL_EDITS: usize = 2_000_000;

fn trim_history_to(stack: &mut Vec<Vec<Edit>>, max_steps: usize, max_total_edits: usize) {
    while stack.len() > max_steps {
        stack.remove(0);
    }
    while stack.len() > 1 {
        let total: usize = stack.iter().map(Vec::len).sum();
        if total <= max_total_edits {
            break;
        }
        stack.remove(0);
    }
}

fn trim_history(stack: &mut Vec<Vec<Edit>>) {
    trim_history_to(stack, MAX_HISTORY_STEPS, MAX_HISTORY_TOTAL_EDITS);
}

/// 二维 CAD 文档：实体、图层、撤销/重做栈、派生空间索引与变更通知队列。
///
/// - 所有修改必须经 [`Document::transact`] / [`Document::begin_transaction`] 完成。
/// - 实体、图层槽位只分配不回收（删除后保留墓碑），因此 `EntityId` / `LayerId`
///   句柄在 undo / redo 全过程保持稳定。
/// - 每次修订自动重建空间索引（`bulk_load`）；空间查询统一走 [`Document::spatial_index`]。
/// - 每次非空提交、撤销、重做都会向通知队列推入一条 [`ChangeSet`]，
///   观察者通过 [`Document::take_changes`] 取走。
pub struct Document {
    pub(crate) entities: SlotMap<EntityId, Option<Entity>>,
    pub(crate) layers: SlotMap<LayerId, Option<Layer>>,
    /// 持久化 UUID → 运行时句柄（仅存活实体 / 图层）。
    entity_uuids: HashMap<Uuid, EntityId>,
    layer_uuids: HashMap<Uuid, LayerId>,
    pub(crate) blocks: HashMap<Uuid, BlockDefinition>,
    pub(crate) meta: DocumentMeta,
    default_layer: LayerId,
    alive_entities: usize,
    revision: Revision,
    undo_stack: Vec<Vec<Edit>>,
    redo_stack: Vec<Vec<Edit>>,
    index: SpatialIndex,
    pending_changes: Vec<ChangeSet>,
}

/// 实体解析后的有效绘制样式（已逐项合并图层默认值与实体覆盖）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedStyle {
    pub color: Color,
    pub linetype: LineType,
    pub lineweight: f32,
    /// 透明度：0 = 不透明，1 = 完全透明。
    pub transparency: f32,
}

/// 解析块属性定义对应的文字实体：优先使用块参照上的值，否则回退到默认值。
fn block_attribute_text(
    _definition: &BlockDefinition,
    block_ref: &BlockRef,
    attribute: &AttributeDefinition,
) -> Option<Text> {
    if !attribute.visible {
        return None;
    }
    let value = block_ref
        .attribute_value(&attribute.tag)
        .unwrap_or(attribute.default_value.as_str());
    if value.trim().is_empty() {
        return None;
    }
    let text = Text::new(attribute.position, attribute.height, value.to_string());
    text.validate().ok().map(|()| text)
}

impl Document {
    /// 新建空文档，自带默认图层 "0"（白色、可见、未锁定）。
    pub fn new() -> Self {
        let mut layers: SlotMap<LayerId, Option<Layer>> = SlotMap::with_key();
        let default_layer = Layer::new("0".to_string(), Color::WHITE);
        let default_uuid = default_layer.persistent_id;
        let default_id = layers.insert(Some(default_layer));
        let mut layer_uuids = HashMap::new();
        layer_uuids.insert(default_uuid, default_id);

        Self {
            entities: SlotMap::with_key(),
            layers,
            entity_uuids: HashMap::new(),
            layer_uuids,
            blocks: HashMap::new(),
            meta: DocumentMeta::default(),
            default_layer: default_id,
            alive_entities: 0,
            revision: Revision::INITIAL,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            index: SpatialIndex::build(Revision::INITIAL, std::iter::empty()),
            pending_changes: Vec::new(),
        }
    }

    // ---------- 查询 ----------

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn default_layer(&self) -> LayerId {
        self.default_layer
    }

    pub fn entity_count(&self) -> usize {
        self.alive_entities
    }

    pub fn layer_count(&self) -> usize {
        self.layers.values().flatten().count()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn entity(&self, id: EntityId) -> Option<&Entity> {
        self.entities.get(id).and_then(Option::as_ref)
    }

    /// 遍历存活实体。
    pub fn entities(&self) -> impl Iterator<Item = (EntityId, &Entity)> + '_ {
        self.entities
            .iter()
            .filter_map(|(id, slot)| slot.as_ref().map(|entity| (id, entity)))
    }

    pub fn entity_by_uuid(&self, uuid: Uuid) -> Option<EntityId> {
        self.entity_uuids.get(&uuid).copied()
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.get(id).and_then(Option::as_ref)
    }

    /// 遍历存活图层。
    pub fn layers(&self) -> impl Iterator<Item = (LayerId, &Layer)> + '_ {
        self.layers
            .iter()
            .filter_map(|(id, slot)| slot.as_ref().map(|layer| (id, layer)))
    }

    pub fn layer_by_uuid(&self, uuid: Uuid) -> Option<LayerId> {
        self.layer_uuids.get(&uuid).copied()
    }

    /// 按名称查找图层（去除首尾空白、不区分 ASCII 大小写）。
    pub fn layer_by_name(&self, name: &str) -> Option<LayerId> {
        let needle = name.trim();
        self.layers()
            .find(|(_, layer)| layer.name.eq_ignore_ascii_case(needle))
            .map(|(id, _)| id)
    }

    // ---------- 块定义查询与展开 ----------

    pub fn blocks(&self) -> impl Iterator<Item = &BlockDefinition> {
        self.blocks.values()
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub fn block_by_uuid(&self, uuid: Uuid) -> Option<&BlockDefinition> {
        self.blocks.get(&uuid)
    }

    pub fn block_by_name(&self, name: &str) -> Option<&BlockDefinition> {
        let needle = name.trim();
        self.blocks
            .values()
            .find(|block| block.name.eq_ignore_ascii_case(needle))
    }

    /// 单位显示设置。
    pub fn units(&self) -> super::meta::UnitSettings {
        self.meta.units
    }

    /// 命名视图列表。
    pub fn named_views(&self) -> &[super::meta::NamedView] {
        &self.meta.named_views
    }

    /// 图层状态列表。
    pub fn layer_states(&self) -> &[super::meta::LayerState] {
        &self.meta.layer_states
    }

    /// 画布批注列表。
    pub fn markups(&self) -> &[Markup] {
        &self.meta.markups
    }

    pub fn text_styles(&self) -> &[TextStyle] {
        &self.meta.text_styles
    }

    pub fn current_text_style(&self) -> Option<&TextStyle> {
        self.meta.text_styles.iter().find(|style| {
            style
                .name
                .eq_ignore_ascii_case(self.meta.current_text_style.trim())
        })
    }

    pub fn leader_styles(&self) -> &[LeaderStyle] {
        &self.meta.leader_styles
    }

    pub fn current_leader_style(&self) -> Option<&LeaderStyle> {
        self.meta.leader_styles.iter().find(|style| {
            style
                .name
                .eq_ignore_ascii_case(self.meta.current_leader_style.trim())
        })
    }

    pub fn table_styles(&self) -> &[TableStyle] {
        &self.meta.table_styles
    }

    pub fn current_table_style(&self) -> Option<&TableStyle> {
        self.meta.table_styles.iter().find(|style| {
            style
                .name
                .eq_ignore_ascii_case(self.meta.current_table_style.trim())
        })
    }

    pub fn dimension_styles(&self) -> &[NamedDimensionStyle] {
        &self.meta.dimension_styles
    }

    pub fn current_dimension_style(&self) -> Option<&NamedDimensionStyle> {
        self.meta.dimension_styles.iter().find(|style| {
            style
                .name
                .eq_ignore_ascii_case(self.meta.current_dimension_style.trim())
        })
    }

    pub fn layouts(&self) -> &[super::meta::Layout] {
        &self.meta.layouts
    }

    pub fn current_layout(&self) -> &str {
        &self.meta.current_layout
    }

    pub fn sheets(&self) -> &[super::meta::SheetEntry] {
        &self.meta.sheets
    }

    pub fn sheet_set_title(&self) -> &str {
        &self.meta.sheet_set_title
    }

    pub fn xrefs(&self) -> &[super::meta::XrefRecord] {
        &self.meta.xrefs
    }

    pub fn constraints(&self) -> &[Constraint] {
        &self.meta.constraints
    }

    pub fn parameters(&self) -> &[Parameter] {
        &self.meta.parameters
    }

    fn collect_expanded_geometry(
        &self,
        geometry: &Geometry,
        transform: &Transform2,
        depth: usize,
        out: &mut Vec<Geometry>,
    ) {
        if depth > 8 {
            return;
        }
        match geometry {
            Geometry::Block(block_ref) => {
                if let Some(definition) = self.blocks.get(&block_ref.block) {
                    let combined = block_ref.transform.then(transform);
                    if combined.is_similarity() {
                        for component in &definition.components {
                            if !component.layer_name.eq_ignore_ascii_case("0") {
                                if let Some(layer_id) = self.layer_by_name(&component.layer_name) {
                                    if self
                                        .layer(layer_id)
                                        .is_some_and(|layer| !layer.is_visible())
                                    {
                                        continue;
                                    }
                                }
                            }
                            self.collect_expanded_geometry(
                                &component.geometry,
                                &combined,
                                depth + 1,
                                out,
                            );
                        }
                        for attribute in &definition.attributes {
                            if let Some(text) =
                                block_attribute_text(definition, block_ref, attribute)
                            {
                                if let Some(transformed) =
                                    Geometry::Text(text).try_transformed(&combined)
                                {
                                    out.push(transformed);
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                if let Some(transformed) = geometry.try_transformed(transform) {
                    out.push(transformed);
                }
            }
        }
    }

    /// 展开单个块参照上可见的属性文字（已按块参照变换到世界坐标）。
    pub fn expanded_block_attribute_geometries(&self, block_ref: &BlockRef) -> Vec<Geometry> {
        let Some(definition) = self.blocks.get(&block_ref.block) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for attribute in &definition.attributes {
            if let Some(text) = block_attribute_text(definition, block_ref, attribute) {
                if let Some(transformed) =
                    Geometry::Text(text).try_transformed(&block_ref.transform)
                {
                    out.push(transformed);
                }
            }
        }
        out
    }

    /// 把块参照展开为世界坐标的基本几何列表（非块几何返回自身副本）。
    pub fn flatten_geometry(&self, geometry: &Geometry) -> Vec<Geometry> {
        let mut out = Vec::new();
        self.collect_expanded_geometry(geometry, &Transform2::identity(), 0, &mut out);
        out
    }

    fn resolve_component_style(
        &self,
        component: &BlockComponent,
        fallback: ResolvedStyle,
    ) -> Option<ResolvedStyle> {
        let base = if component.layer_name.eq_ignore_ascii_case("0") {
            fallback
        } else if let Some(layer_id) = self.layer_by_name(&component.layer_name) {
            let layer = self.layer(layer_id)?;
            if !layer.is_visible() {
                return None;
            }
            ResolvedStyle {
                color: layer.color,
                linetype: layer.linetype,
                lineweight: layer.lineweight,
                transparency: layer.transparency,
            }
        } else {
            fallback
        };
        Some(ResolvedStyle {
            color: component.style.color.unwrap_or(base.color),
            linetype: component.style.linetype.unwrap_or(base.linetype),
            lineweight: component.style.lineweight.unwrap_or(base.lineweight),
            transparency: component.style.transparency.unwrap_or(base.transparency),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_expanded_styled(
        &self,
        geometry: &Geometry,
        transform: &Transform2,
        style: ResolvedStyle,
        depth: usize,
        out: &mut Vec<(Geometry, ResolvedStyle)>,
    ) {
        if depth > 8 {
            return;
        }
        match geometry {
            Geometry::Block(block_ref) => {
                if let Some(definition) = self.blocks.get(&block_ref.block) {
                    let combined = block_ref.transform.then(transform);
                    if combined.is_similarity() {
                        for component in &definition.components {
                            if let Some(component_style) =
                                self.resolve_component_style(component, style)
                            {
                                self.collect_expanded_styled(
                                    &component.geometry,
                                    &combined,
                                    component_style,
                                    depth + 1,
                                    out,
                                );
                            }
                        }
                        for attribute in &definition.attributes {
                            if let Some(text) =
                                block_attribute_text(definition, block_ref, attribute)
                            {
                                if let Some(transformed) =
                                    Geometry::Text(text).try_transformed(&combined)
                                {
                                    out.push((transformed, style));
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                if let Some(transformed) = geometry.try_transformed(transform) {
                    out.push((transformed, style));
                }
            }
        }
    }

    /// 展开块参照并解析每个组成实体的最终样式（供渲染 / 打印）。
    pub fn flatten_styled(
        &self,
        geometry: &Geometry,
        fallback: ResolvedStyle,
    ) -> Vec<(Geometry, ResolvedStyle)> {
        let mut out = Vec::new();
        self.collect_expanded_styled(geometry, &Transform2::identity(), fallback, 0, &mut out);
        out
    }

    /// 块感知的几何包围盒。
    pub fn geometry_bounds(&self, geometry: &Geometry) -> Option<Aabb> {
        if matches!(geometry, Geometry::Block(_)) {
            let mut bounds: Option<Aabb> = None;
            for part in self.flatten_geometry(geometry) {
                if let Some(bbox) = part.bounding_box() {
                    bounds = Some(match bounds {
                        Some(current) => current.union(&bbox),
                        None => bbox,
                    });
                }
            }
            bounds
        } else {
            geometry.bounding_box()
        }
    }

    /// 块感知的点到几何距离（拾取用）。
    pub fn distance_to_geometry(&self, geometry: &Geometry, point: Point2) -> f64 {
        if matches!(geometry, Geometry::Block(_)) {
            self.flatten_geometry(geometry)
                .iter()
                .map(|part| part.distance_to_point(point))
                .fold(f64::INFINITY, f64::min)
        } else {
            geometry.distance_to_point(point)
        }
    }

    /// 当前修订对应的派生空间索引（每次提交 / 撤销 / 重做后自动重建）。
    pub fn spatial_index(&self) -> &SpatialIndex {
        &self.index
    }

    /// 取走自上次调用以来的所有变更通知。
    pub fn take_changes(&mut self) -> Vec<ChangeSet> {
        std::mem::take(&mut self.pending_changes)
    }

    // ---------- 持久化边界（运行时句柄 ↔ UUID）----------

    /// 解析实体在当前文档中的有效绘制样式：逐项“随层”回退到所属图层。
    pub fn resolved_style(&self, id: EntityId) -> Option<ResolvedStyle> {
        let entity = self.entity(id)?;
        let layer = self.layer(entity.layer)?;
        let style = entity.style;
        Some(ResolvedStyle {
            color: style.color.unwrap_or(layer.color),
            linetype: style.linetype.unwrap_or(layer.linetype),
            lineweight: style.lineweight.unwrap_or(layer.lineweight),
            transparency: style.transparency.unwrap_or(layer.transparency),
        })
    }

    /// 导出与运行时句柄无关的持久化快照（只包含存活图层与实体）。
    pub fn to_project(&self) -> ProjectData {
        let layers = self
            .layers()
            .map(|(_, layer)| LayerData {
                id: layer.persistent_id,
                name: layer.name.clone(),
                color: layer.color,
                linetype: layer.linetype,
                lineweight: layer.lineweight,
                transparency: layer.transparency,
                visible: layer.visible,
                locked: layer.locked,
            })
            .collect();
        let mut entity_styles = Vec::new();
        let entities = self
            .entities()
            .map(|(_, entity)| {
                if !entity.style.is_by_layer() {
                    entity_styles.push(EntityStyleData {
                        id: entity.persistent_id,
                        color: entity.style.color,
                        linetype: entity.style.linetype,
                        lineweight: entity.style.lineweight,
                        transparency: entity.style.transparency,
                    });
                }
                EntityData {
                    id: entity.persistent_id,
                    layer: self
                        .layer(entity.layer)
                        .expect("entity layer invariant: layer handle must be alive")
                        .persistent_id,
                    geometry: entity.geometry.clone(),
                }
            })
            .collect();
        let mut blocks: Vec<BlockData> =
            self.blocks.values().map(BlockDefinition::to_data).collect();
        blocks.sort_by(|a, b| a.name.cmp(&b.name));
        let mut block_definition_attributes: Vec<BlockAttributeDefinitionRecord> = self
            .blocks
            .values()
            .filter(|block| !block.attributes.is_empty())
            .map(|block| BlockAttributeDefinitionRecord {
                block: block.persistent_id,
                attributes: block.attributes.clone(),
            })
            .collect();
        block_definition_attributes.sort_by_key(|record| record.block);
        let mut block_ref_attributes: Vec<BlockAttributeValueRecord> = Vec::new();
        let mut dimension_associations: Vec<DimensionAssociationRecord> = Vec::new();
        let mut pdf_underlay_pages: Vec<PdfUnderlayPageRecord> = Vec::new();
        let mut hatch_patterns: Vec<HatchPatternRecord> = Vec::new();
        for (_, entity) in self.entities() {
            match &entity.geometry {
                Geometry::Image(image) if image.is_pdf_underlay() => {
                    pdf_underlay_pages.push(PdfUnderlayPageRecord {
                        entity: entity.persistent_id,
                        page: image.pdf_page_index(),
                    });
                }
                Geometry::Hatch(hatch)
                    if !hatch.pattern.is_empty()
                        || !hatch.islands.is_empty()
                        || hatch.island_mode != crate::doc::shapes::IslandMode::Normal =>
                {
                    hatch_patterns.push(HatchPatternRecord {
                        entity: entity.persistent_id,
                        pattern: hatch.pattern.clone(),
                        islands: hatch.islands.clone(),
                        island_mode: hatch.island_mode,
                    });
                }
                Geometry::Block(block_ref) if !block_ref.attributes.is_empty() => {
                    block_ref_attributes.push(BlockAttributeValueRecord {
                        entity: entity.persistent_id,
                        attributes: block_ref.attributes.clone(),
                    });
                }
                Geometry::Dimension(dimension) if !dimension.associations.is_empty() => {
                    dimension_associations.push(DimensionAssociationRecord {
                        entity: entity.persistent_id,
                        links: dimension.associations.clone(),
                    });
                }
                _ => {}
            }
        }
        ProjectData {
            default_layer: self
                .layer(self.default_layer)
                .expect("default layer invariant: default layer must be alive")
                .persistent_id,
            layers,
            entities,
            entity_styles,
            blocks,
            units: self.meta.units,
            named_views: self.meta.named_views.clone(),
            layer_states: self.meta.layer_states.clone(),
            markups: self.meta.markups.clone(),
            text_styles: self.meta.text_styles.clone(),
            current_text_style: self.meta.current_text_style.clone(),
            leader_styles: self.meta.leader_styles.clone(),
            current_leader_style: self.meta.current_leader_style.clone(),
            table_styles: self.meta.table_styles.clone(),
            current_table_style: self.meta.current_table_style.clone(),
            layouts: self.meta.layouts.clone(),
            current_layout: self.meta.current_layout.clone(),
            sheets: self.meta.sheets.clone(),
            sheet_set_title: self.meta.sheet_set_title.clone(),
            xrefs: self.meta.xrefs.clone(),
            constraints: self.meta.constraints.clone(),
            parameters: self.meta.parameters.clone(),
            block_definition_attributes,
            block_ref_attributes,
            dimension_associations,
            dimension_styles: self.meta.dimension_styles.clone(),
            current_dimension_style: self.meta.current_dimension_style.clone(),
            pdf_underlay_pages,
            hatch_patterns,
        }
    }

    /// 从持久化快照重建文档：保留全部 UUID，句柄重新分配，修订号从 `Revision::INITIAL` 开始，
    /// 撤销/重做栈为空，空间索引按实体重建。
    ///
    /// 校验：图层非空且名称合法/唯一、默认图层存在、ID 不重复、实体引用的图层存在、几何合法。
    pub fn from_project(data: ProjectData) -> Result<Self, DocumentError> {
        if data.layers.is_empty() {
            return Err(DocumentError::NoLayers);
        }
        for (i, layer) in data.layers.iter().enumerate() {
            let trimmed = layer.name.trim();
            if trimmed.is_empty() {
                return Err(DocumentError::EmptyLayerName);
            }
            if data.layers[..i]
                .iter()
                .any(|prev| prev.name.trim().eq_ignore_ascii_case(trimmed))
            {
                return Err(DocumentError::DuplicateLayerName(layer.name.clone()));
            }
        }

        let mut layers: SlotMap<LayerId, Option<Layer>> = SlotMap::with_key();
        let mut layer_uuids: HashMap<Uuid, LayerId> = HashMap::new();
        let mut default_layer: Option<LayerId> = None;
        for layer in &data.layers {
            if layer_uuids.contains_key(&layer.id) {
                return Err(DocumentError::DuplicatePersistentId(layer.id));
            }
            if !is_valid_lineweight(layer.lineweight) {
                return Err(DocumentError::InvalidLineweight(layer.lineweight));
            }
            if !is_valid_transparency(layer.transparency) {
                return Err(DocumentError::InvalidTransparency(layer.transparency));
            }
            let id = layers.insert(Some(Layer {
                persistent_id: layer.id,
                name: layer.name.clone(),
                color: layer.color,
                linetype: layer.linetype,
                lineweight: layer.lineweight,
                transparency: layer.transparency,
                visible: layer.visible,
                locked: layer.locked,
            }));
            layer_uuids.insert(layer.id, id);
            if layer.id == data.default_layer {
                default_layer = Some(id);
            }
        }
        let default_layer =
            default_layer.ok_or(DocumentError::MissingDefaultLayer(data.default_layer))?;

        // 实体样式覆盖表（忽略引用了不存在实体的陈旧记录）
        let mut styles: HashMap<Uuid, EntityStyle> = HashMap::new();
        for record in &data.entity_styles {
            if let Some(lineweight) = record.lineweight {
                if !is_valid_lineweight(lineweight) {
                    return Err(DocumentError::InvalidLineweight(lineweight));
                }
            }
            if let Some(transparency) = record.transparency {
                if !is_valid_transparency(transparency) {
                    return Err(DocumentError::InvalidTransparency(transparency));
                }
            }
            styles.insert(
                record.id,
                EntityStyle {
                    color: record.color,
                    linetype: record.linetype,
                    lineweight: record.lineweight,
                    transparency: record.transparency,
                },
            );
        }

        let mut block_attr_defs: HashMap<Uuid, Vec<AttributeDefinition>> = HashMap::new();
        for record in &data.block_definition_attributes {
            validate_attribute_definitions(&record.attributes)?;
            block_attr_defs.insert(record.block, record.attributes.clone());
        }
        let mut block_attr_values: HashMap<Uuid, Vec<BlockAttributeValue>> = HashMap::new();
        for record in &data.block_ref_attributes {
            for value in &record.attributes {
                if value.tag.trim().is_empty() || value.tag.chars().any(|c| c.is_control()) {
                    return Err(DocumentError::InvalidBlock("attribute tag is invalid"));
                }
            }
            block_attr_values.insert(record.entity, record.attributes.clone());
        }
        let mut dimension_links: HashMap<Uuid, Vec<DimensionLink>> = HashMap::new();
        for record in &data.dimension_associations {
            for link in &record.links {
                if !(link.point.x.is_finite() && link.point.y.is_finite()) {
                    return Err(DocumentError::NonFiniteGeometry);
                }
            }
            dimension_links.insert(record.entity, record.links.clone());
        }
        let mut pdf_pages: HashMap<Uuid, u32> = HashMap::new();
        for record in &data.pdf_underlay_pages {
            pdf_pages.insert(record.entity, record.page);
        }
        let mut hatch_records: HashMap<Uuid, HatchPatternRecord> = HashMap::new();
        for record in &data.hatch_patterns {
            if record.pattern.chars().any(|c| c.is_control()) || record.pattern.len() > 64 {
                return Err(DocumentError::InvalidAnnotation(
                    "hatch pattern name is invalid",
                ));
            }
            for island in &record.islands {
                if island.len() < 3 {
                    return Err(DocumentError::InvalidAnnotation(
                        "hatch island boundary needs at least 3 points",
                    ));
                }
                if island.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
                    return Err(DocumentError::NonFiniteGeometry);
                }
            }
            hatch_records.insert(record.entity, record.clone());
        }
        let mut meta = DocumentMeta {
            units: data.units,
            named_views: data.named_views,
            layer_states: data.layer_states,
            markups: data.markups,
            text_styles: data.text_styles,
            current_text_style: data.current_text_style,
            leader_styles: data.leader_styles,
            current_leader_style: data.current_leader_style,
            table_styles: data.table_styles,
            current_table_style: data.current_table_style,
            layouts: data.layouts,
            current_layout: data.current_layout,
            sheets: data.sheets,
            sheet_set_title: data.sheet_set_title,
            xrefs: data.xrefs,
            constraints: data.constraints,
            parameters: data.parameters,
            block_definition_attributes: Vec::new(),
            block_ref_attributes: Vec::new(),
            dimension_associations: Vec::new(),
            dimension_styles: data.dimension_styles,
            current_dimension_style: data.current_dimension_style,
            pdf_underlay_pages: Vec::new(),
            hatch_patterns: Vec::new(),
        };
        // 旧版本/缺失样式时补全 Standard
        if meta.text_styles.is_empty() {
            meta.text_styles.push(TextStyle::standard());
        }
        if !meta
            .text_styles
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(meta.current_text_style.trim()))
        {
            meta.current_text_style = meta.text_styles[0].name.clone();
        }
        if meta.leader_styles.is_empty() {
            meta.leader_styles.push(LeaderStyle::standard());
        }
        if !meta.leader_styles.iter().any(|s| {
            s.name
                .eq_ignore_ascii_case(meta.current_leader_style.trim())
        }) {
            meta.current_leader_style = meta.leader_styles[0].name.clone();
        }
        if meta.table_styles.is_empty() {
            meta.table_styles.push(TableStyle::standard());
        }
        if !meta
            .table_styles
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(meta.current_table_style.trim()))
        {
            meta.current_table_style = meta.table_styles[0].name.clone();
        }
        if meta.dimension_styles.is_empty() {
            meta.dimension_styles.push(NamedDimensionStyle::standard());
        }
        if !meta.dimension_styles.iter().any(|s| {
            s.name
                .eq_ignore_ascii_case(meta.current_dimension_style.trim())
        }) {
            meta.current_dimension_style = meta.dimension_styles[0].name.clone();
        }
        if !meta.current_layout.trim().is_empty()
            && !meta
                .layouts
                .iter()
                .any(|l| l.name.eq_ignore_ascii_case(meta.current_layout.trim()))
        {
            meta.current_layout.clear();
        }
        meta.validate()?;

        // 块定义（v4）；校验名称与组件
        let mut blocks: HashMap<Uuid, BlockDefinition> = HashMap::new();
        for block_data in data.blocks {
            let name = block_data.name.trim().to_string();
            if name.is_empty() {
                return Err(DocumentError::EmptyBlockName);
            }
            if blocks
                .values()
                .any(|prev| prev.name.trim().eq_ignore_ascii_case(&name))
            {
                return Err(DocumentError::DuplicateBlockName(name));
            }
            if blocks.contains_key(&block_data.id) {
                return Err(DocumentError::DuplicatePersistentId(block_data.id));
            }
            let normalized = BlockData { name, ..block_data };
            let mut definition = BlockDefinition::from_data(normalized)?;
            if let Some(attributes) = block_attr_defs.remove(&definition.persistent_id()) {
                definition.set_attributes(attributes)?;
            }
            if definition.components().is_empty() && definition.attributes().is_empty() {
                return Err(DocumentError::InvalidBlock(
                    "block must contain at least one entity",
                ));
            }
            blocks.insert(definition.persistent_id(), definition);
        }

        let mut entities: SlotMap<EntityId, Option<Entity>> = SlotMap::with_key();
        let mut entity_uuids: HashMap<Uuid, EntityId> = HashMap::new();
        for entity in &data.entities {
            if entity_uuids.contains_key(&entity.id) {
                return Err(DocumentError::DuplicatePersistentId(entity.id));
            }
            let mut geometry = entity.geometry.clone();
            match &mut geometry {
                Geometry::Block(block_ref) => {
                    if !blocks.contains_key(&block_ref.block) {
                        return Err(DocumentError::BlockNotFound(block_ref.block));
                    }
                    if let Some(attributes) = block_attr_values.remove(&entity.id) {
                        block_ref.attributes = attributes;
                    }
                }
                Geometry::Dimension(dimension) => {
                    if let Some(links) = dimension_links.remove(&entity.id) {
                        dimension.associations = links;
                    }
                }
                Geometry::Image(image) => {
                    if let Some(page) = pdf_pages.get(&entity.id) {
                        image.pdf_page = Some(*page);
                    }
                }
                Geometry::Hatch(hatch) => {
                    if let Some(record) = hatch_records.get(&entity.id) {
                        hatch.pattern = record.pattern.clone();
                        hatch.islands = record.islands.clone();
                        hatch.island_mode = record.island_mode;
                    }
                }
                _ => {}
            }
            geometry.validate()?;
            let layer = *layer_uuids
                .get(&entity.layer)
                .ok_or(DocumentError::UnknownLayer(entity.layer))?;
            let style = styles.get(&entity.id).copied().unwrap_or_default();
            let id = entities.insert(Some(Entity {
                persistent_id: entity.id,
                layer,
                style,
                geometry,
            }));
            entity_uuids.insert(entity.id, id);
        }
        let alive_entities = entity_uuids.len();

        let mut doc = Self {
            entities,
            layers,
            entity_uuids,
            layer_uuids,
            blocks,
            meta,
            default_layer,
            alive_entities,
            revision: Revision::INITIAL,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            index: SpatialIndex::build(Revision::INITIAL, std::iter::empty()),
            pending_changes: Vec::new(),
        };
        doc.rebuild_index();
        Ok(doc)
    }

    // ---------- 编辑入口 ----------

    /// 开始一个事务；不调用 `commit` 而直接丢弃会自动回滚。
    pub fn begin_transaction(&mut self) -> Transaction<'_> {
        Transaction::new(self)
    }

    /// 在事务中执行 `f` 并自动提交；`f` 返回错误时回滚全部修改。
    pub fn transact<T>(
        &mut self,
        f: impl FnOnce(&mut Transaction<'_>) -> Result<T, DocumentError>,
    ) -> Result<T, DocumentError> {
        let mut tx = self.begin_transaction();
        let output = f(&mut tx)?;
        tx.commit();
        Ok(output)
    }

    /// 撤销最近一次提交的事务；无可撤销内容时返回 `None`。
    /// 同步所有关联标注：当被关联实体几何变化后，重新解析锚点并更新标注几何。
    /// 由事务提交时调用，更新操作会并入同一撤销步骤。
    pub(crate) fn sync_associative_dimensions(&mut self, edits: &mut Vec<Edit>) {
        let dimension_ids: Vec<EntityId> = self
            .entities()
            .filter_map(|(id, entity)| match &entity.geometry {
                Geometry::Dimension(dimension) if !dimension.associations.is_empty() => Some(id),
                _ => None,
            })
            .collect();
        for id in dimension_ids {
            let Some(before) = self.entity(id).cloned() else {
                continue;
            };
            let Geometry::Dimension(dimension) = before.geometry.clone() else {
                continue;
            };
            let mut links = dimension.associations.clone();
            let original_links = links.clone();
            let mut new_kind = dimension.kind;
            // 先移除指向已删除实体的关联，并刷新点类锚点
            links.retain(|link| self.entity_by_uuid(link.entity).is_some());
            for link in &mut links {
                if link.role == DimensionLinkRole::Target {
                    continue;
                }
                let Some(entity_id) = self.entity_by_uuid(link.entity) else {
                    continue;
                };
                let Some(entity) = self.entity(entity_id) else {
                    continue;
                };
                if let Some(snap) = link.snap {
                    if let Some(point) =
                        self.resolve_link_point(entity.geometry(), snap, link.point)
                    {
                        link.point = point;
                    }
                }
            }
            match &mut new_kind {
                DimensionKind::Linear { p1, p2, .. } => {
                    if let Some(point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Point1)
                        .map(|l| l.point)
                    {
                        *p1 = point;
                    }
                    if let Some(point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Point2)
                        .map(|l| l.point)
                    {
                        *p2 = point;
                    }
                }
                DimensionKind::Angular { vertex, p1, p2, .. } => {
                    if let Some(point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Vertex)
                        .map(|l| l.point)
                    {
                        *vertex = point;
                    }
                    if let Some(point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Point1)
                        .map(|l| l.point)
                    {
                        *p1 = point;
                    }
                    if let Some(point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Point2)
                        .map(|l| l.point)
                    {
                        *p2 = point;
                    }
                }
                DimensionKind::Ordinate { point, .. } => {
                    if let Some(new_point) = links
                        .iter()
                        .find(|l| l.role == DimensionLinkRole::Point1)
                        .map(|l| l.point)
                    {
                        *point = new_point;
                    }
                }
                DimensionKind::Radial { center, radius, .. } => {
                    if let Some(link) = links
                        .iter_mut()
                        .find(|l| l.role == DimensionLinkRole::Target)
                    {
                        if let Some((new_center, new_radius)) =
                            self.resolve_circle_link(link.entity, link.point)
                        {
                            *center = new_center;
                            *radius = new_radius;
                            link.point = new_center;
                        }
                    }
                }
                DimensionKind::Diameter { center, radius, .. } => {
                    if let Some(link) = links
                        .iter_mut()
                        .find(|l| l.role == DimensionLinkRole::Target)
                    {
                        if let Some((new_center, new_radius)) =
                            self.resolve_circle_link(link.entity, link.point)
                        {
                            *center = new_center;
                            *radius = new_radius;
                            link.point = new_center;
                        }
                    }
                }
                DimensionKind::ArcLength {
                    center,
                    radius,
                    start_angle,
                    sweep_angle,
                    ..
                } => {
                    if let Some(link) = links
                        .iter_mut()
                        .find(|l| l.role == DimensionLinkRole::Target)
                    {
                        if let Some(arc_info) = self.resolve_arc_link(link.entity, link.point) {
                            *center = arc_info.0;
                            *radius = arc_info.1;
                            *start_angle = arc_info.2;
                            *sweep_angle = arc_info.3;
                            link.point = arc_info.0;
                        }
                    }
                }
            }
            if new_kind == dimension.kind && links == original_links {
                continue;
            }
            let after = Entity {
                geometry: Geometry::Dimension(Dimension {
                    kind: new_kind,
                    style: dimension.style,
                    associations: links,
                }),
                ..before.clone()
            };
            self.raw_put_entity(id, Some(after.clone()));
            edits.push(Edit::EntityChanged { id, before, after });
        }
    }

    /// 在实体（含块展开）几何中按捕捉类型寻找离旧锚点最近的新锚点。
    fn resolve_link_point(
        &self,
        geometry: &Geometry,
        snap: super::super::snap::SnapType,
        previous: Point2,
    ) -> Option<Point2> {
        use super::super::snap::SnapType;
        let flattened = self.flatten_geometry(geometry);
        let mut best: Option<(f64, Point2)> = None;
        let mut consider = |point: Point2| {
            if !(point.x.is_finite() && point.y.is_finite()) {
                return;
            }
            let d = crate::geom::distance(point, previous);
            if best.is_none_or(|(best_d, _)| d < best_d) {
                best = Some((d, point));
            }
        };
        for part in &flattened {
            match part {
                Geometry::Line(segment) => {
                    if snap == SnapType::Endpoint {
                        consider(segment.start);
                        consider(segment.end);
                    } else if snap == SnapType::Midpoint {
                        consider(segment.midpoint());
                    }
                }
                Geometry::Circle(circle) => {
                    if snap == SnapType::Center {
                        consider(circle.center());
                    }
                }
                Geometry::Arc(arc) => match snap {
                    SnapType::Center => consider(arc.center()),
                    SnapType::Endpoint => {
                        consider(arc.start_point());
                        consider(arc.end_point());
                    }
                    SnapType::Midpoint => consider(arc.point_at(0.5)),
                    SnapType::Intersection => {}
                },
                Geometry::Polyline(polyline) => {
                    if snap == SnapType::Endpoint {
                        for &vertex in &polyline.points {
                            consider(vertex);
                        }
                    } else if snap == SnapType::Midpoint {
                        for segment in polyline.segments() {
                            consider(segment.midpoint());
                        }
                    }
                }
                Geometry::Point(point) => {
                    if snap == SnapType::Endpoint {
                        consider(*point);
                    }
                }
                Geometry::Ellipse(ellipse) => {
                    if snap == SnapType::Center {
                        consider(ellipse.center());
                    } else if snap == SnapType::Endpoint {
                        for t in [0.0, 0.25, 0.5, 0.75] {
                            consider(ellipse.point_at(t));
                        }
                    }
                }
                Geometry::Spline(spline) => {
                    if snap == SnapType::Endpoint {
                        if let Some(&first) = spline.points.first() {
                            consider(first);
                        }
                        if let Some(&last) = spline.points.last() {
                            consider(last);
                        }
                    }
                }
                Geometry::Leader(leader) => {
                    if snap == SnapType::Endpoint {
                        for &point in &leader.points {
                            consider(point);
                        }
                    } else if snap == SnapType::Midpoint {
                        for pair in leader.points.windows(2) {
                            consider(crate::geom::pt(
                                (pair[0].x + pair[1].x) * 0.5,
                                (pair[0].y + pair[1].y) * 0.5,
                            ));
                        }
                    }
                }
                Geometry::Table(table) => {
                    if snap == SnapType::Endpoint {
                        for grip in table.grips() {
                            consider(grip);
                        }
                    } else if snap == SnapType::Center {
                        consider(table.local_to_world(crate::geom::pt(
                            table.total_width() * 0.5,
                            table.total_height() * 0.5,
                        )));
                    }
                }
                Geometry::Hatch(hatch) => {
                    if snap == SnapType::Endpoint {
                        for &vertex in &hatch.boundary {
                            consider(vertex);
                        }
                    } else if snap == SnapType::Midpoint {
                        for segment in hatch.boundary_segments() {
                            consider(segment.midpoint());
                        }
                    }
                }
                Geometry::Image(image) => {
                    if snap == SnapType::Endpoint {
                        for corner in image.corners() {
                            consider(corner);
                        }
                    } else if snap == SnapType::Center {
                        consider(image.bounding_box().center());
                    }
                }
                Geometry::Text(_) | Geometry::Dimension(_) | Geometry::Block(_) => {}
            }
        }
        best.map(|(_, point)| point)
    }

    /// 解析整实体关联的圆/圆弧（块展开后的第一个匹配圆或圆弧，优先离旧中心最近者）。
    fn resolve_circle_link(&self, uuid: Uuid, previous_center: Point2) -> Option<(Point2, f64)> {
        let entity_id = self.entity_by_uuid(uuid)?;
        let entity = self.entity(entity_id)?;
        let flattened = self.flatten_geometry(entity.geometry());
        let mut best: Option<(f64, Point2, f64)> = None;
        for part in &flattened {
            let (center, radius) = match part {
                Geometry::Circle(circle) => (circle.center(), circle.radius()),
                Geometry::Arc(arc) => (arc.center(), arc.radius()),
                _ => continue,
            };
            let d = crate::geom::distance(center, previous_center);
            if best.is_none_or(|(best_d, _, _)| d < best_d) {
                best = Some((d, center, radius));
            }
        }
        best.map(|(_, center, radius)| (center, radius))
    }

    fn resolve_arc_link(
        &self,
        uuid: Uuid,
        previous_center: Point2,
    ) -> Option<(Point2, f64, f64, f64)> {
        let entity_id = self.entity_by_uuid(uuid)?;
        let entity = self.entity(entity_id)?;
        let flattened = self.flatten_geometry(entity.geometry());
        let mut best: Option<(f64, Point2, f64, f64, f64)> = None;
        for part in &flattened {
            let Geometry::Arc(arc) = part else {
                continue;
            };
            let d = crate::geom::distance(arc.center(), previous_center);
            if best.is_none_or(|(best_d, _, _, _, _)| d < best_d) {
                best = Some((
                    d,
                    arc.center(),
                    arc.radius(),
                    arc.start_angle(),
                    arc.sweep_angle(),
                ));
            }
        }
        best.map(|(_, center, radius, start, sweep)| (center, radius, start, sweep))
    }

    pub fn undo(&mut self) -> Option<ChangeSet> {
        let edits = self.undo_stack.pop()?;
        let _span = tracing::debug_span!(
            "undo",
            from_revision = self.revision.value(),
            edits = edits.len()
        )
        .entered();
        for edit in edits.iter().rev() {
            edit.revert(self);
        }
        let revision = self.revision.next();
        let mut change_set = ChangeSet::from_edits(revision, ChangeSource::Undo, &edits);
        change_set.invert();
        self.redo_stack.push(edits);
        trim_history(&mut self.redo_stack);
        Some(self.finish_revision(revision, change_set))
    }

    /// 重做最近一次被撤销的事务；无可重做内容时返回 `None`。
    pub fn redo(&mut self) -> Option<ChangeSet> {
        let edits = self.redo_stack.pop()?;
        let _span = tracing::debug_span!(
            "redo",
            from_revision = self.revision.value(),
            edits = edits.len()
        )
        .entered();
        for edit in edits.iter() {
            edit.apply(self);
        }
        let revision = self.revision.next();
        let change_set = ChangeSet::from_edits(revision, ChangeSource::Redo, &edits);
        self.undo_stack.push(edits);
        trim_history(&mut self.undo_stack);
        Some(self.finish_revision(revision, change_set))
    }

    /// 事务提交结果：递增修订号、压入撤销栈（清空重做栈）、重建索引、发出通知。
    pub(crate) fn finish_edit(&mut self, edits: Vec<Edit>) -> ChangeSet {
        let revision = self.revision.next();
        let change_set = ChangeSet::from_edits(revision, ChangeSource::Edit, &edits);
        let _span = tracing::debug_span!(
            "transaction_commit",
            revision = revision.value(),
            edits = edits.len()
        )
        .entered();
        self.undo_stack.push(edits);
        trim_history(&mut self.undo_stack);
        self.redo_stack.clear();
        self.finish_revision(revision, change_set)
    }

    fn finish_revision(&mut self, revision: Revision, change_set: ChangeSet) -> ChangeSet {
        self.revision = revision;
        self.rebuild_index();
        self.pending_changes.push(change_set.clone());
        change_set
    }

    fn rebuild_index(&mut self) {
        let items: Vec<(EntityId, Aabb)> = self
            .entities()
            .filter_map(|(id, entity)| {
                self.geometry_bounds(entity.geometry())
                    .map(|bbox| (id, bbox))
            })
            .collect();
        self.index = SpatialIndex::build(self.revision, items);
    }

    // ---------- 内部原始操作（不校验权限、不记录撤销；仅供事务与 undo/redo 使用）----------

    pub(crate) fn raw_insert_new_entity(&mut self, entity: Entity) -> EntityId {
        let uuid = entity.persistent_id;
        let id = self.entities.insert(Some(entity));
        self.entity_uuids.insert(uuid, id);
        self.alive_entities += 1;
        id
    }

    /// 写入或清空实体槽位（墓碑保留，句柄不变）。
    pub(crate) fn raw_put_entity(&mut self, id: EntityId, value: Option<Entity>) {
        let Some(slot) = self.entities.get_mut(id) else {
            tracing::error!(
                ?id,
                "raw_put_entity: entity slot missing (invariant violated)"
            );
            return;
        };
        if let Some(prev) = slot.take() {
            self.entity_uuids.remove(&prev.persistent_id);
            self.alive_entities -= 1;
        }
        if let Some(new) = value {
            self.entity_uuids.insert(new.persistent_id, id);
            self.alive_entities += 1;
            *slot = Some(new);
        }
    }

    pub(crate) fn raw_put_meta(&mut self, meta: DocumentMeta) {
        self.meta = meta;
    }

    pub(crate) fn raw_put_block(&mut self, uuid: Uuid, value: Option<BlockDefinition>) {
        match value {
            Some(block) => {
                self.blocks.insert(uuid, block);
            }
            None => {
                self.blocks.remove(&uuid);
            }
        }
    }

    pub(crate) fn raw_insert_new_layer(&mut self, layer: Layer) -> LayerId {
        let uuid = layer.persistent_id;
        let id = self.layers.insert(Some(layer));
        self.layer_uuids.insert(uuid, id);
        id
    }

    /// 写入或清空图层槽位（墓碑保留，句柄不变）。
    pub(crate) fn raw_put_layer(&mut self, id: LayerId, value: Option<Layer>) {
        let Some(slot) = self.layers.get_mut(id) else {
            tracing::error!(
                ?id,
                "raw_put_layer: layer slot missing (invariant violated)"
            );
            return;
        };
        if let Some(prev) = slot.take() {
            self.layer_uuids.remove(&prev.persistent_id);
        }
        if let Some(new) = value {
            self.layer_uuids.insert(new.persistent_id, id);
            *slot = Some(new);
        }
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("revision", &self.revision)
            .field("entities", &self.alive_entities)
            .field("layers", &self.layer_count())
            .field("undo_depth", &self.undo_stack.len())
            .field("redo_depth", &self.redo_stack.len())
            .finish()
    }
}

#[cfg(test)]
mod history_limit_tests {
    use super::*;

    fn make_edits(count: usize) -> Vec<Edit> {
        let doc = Document::new();
        let layer = doc.default_layer();
        let mut edits = Vec::new();
        for _ in 0..count {
            let entity = Entity {
                persistent_id: Uuid::now_v7(),
                layer,
                style: EntityStyle::BY_LAYER,
                geometry: Geometry::Point(Point2::new(0.0, 0.0)),
            };
            edits.push(Edit::EntityAdded {
                id: EntityId::default(),
                entity,
            });
        }
        edits
    }

    #[test]
    fn history_is_trimmed_by_step_and_total_edit_budgets() {
        let mut stack: Vec<Vec<Edit>> = (0..5).map(|_| make_edits(1)).collect();
        trim_history_to(&mut stack, 3, 100);
        assert_eq!(stack.len(), 3);
        assert_eq!(stack.iter().map(Vec::len).sum::<usize>(), 3);

        // 每步编辑数很大时按总编辑数从最旧步骤淘汰，且至少保留最近一步
        let mut stack_cache: Vec<Vec<Edit>> = Vec::new();
        let step = make_edits(10);
        stack_cache.push(step.clone());
        stack_cache.push(step.clone());
        stack_cache.push(step);
        trim_history_to(&mut stack_cache, 200, 15);
        assert_eq!(stack_cache.len(), 1);
        assert_eq!(stack_cache[0].len(), 10);
    }
}
