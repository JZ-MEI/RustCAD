use super::entity::EntityId;
use super::layer::LayerId;
use super::transaction::Edit;
use std::fmt;
use uuid::Uuid;

/// 文档修订号：每次提交非空事务、撤销或重做后递增。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Revision(u64);

impl Revision {
    pub const INITIAL: Self = Self(0);

    pub const fn value(self) -> u64 {
        self.0
    }

    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "r{}", self.0)
    }
}

/// 变更来源：事务提交 / 撤销 / 重做。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeSource {
    Edit,
    Undo,
    Redo,
}

/// 实体的净变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityChange {
    Added(EntityId),
    Removed(EntityId),
    Updated(EntityId),
}

impl EntityChange {
    pub fn entity_id(&self) -> EntityId {
        match self {
            EntityChange::Added(id) | EntityChange::Removed(id) | EntityChange::Updated(id) => *id,
        }
    }

    fn inverted(self) -> Self {
        match self {
            EntityChange::Added(id) => EntityChange::Removed(id),
            EntityChange::Removed(id) => EntityChange::Added(id),
            EntityChange::Updated(id) => EntityChange::Updated(id),
        }
    }
}

/// 图层的净变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerChange {
    Added(LayerId),
    Removed(LayerId),
    Updated(LayerId),
}

impl LayerChange {
    pub fn layer_id(&self) -> LayerId {
        match self {
            LayerChange::Added(id) | LayerChange::Removed(id) | LayerChange::Updated(id) => *id,
        }
    }

    fn inverted(self) -> Self {
        match self {
            LayerChange::Added(id) => LayerChange::Removed(id),
            LayerChange::Removed(id) => LayerChange::Added(id),
            LayerChange::Updated(id) => LayerChange::Updated(id),
        }
    }
}

/// 一次已提交变更的摘要（供渲染失效、UI 刷新等观察者使用）。
///
/// 同一事务内的多次修改会按对象合并成净变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    pub revision: Revision,
    pub source: ChangeSource,
    pub entities: Vec<EntityChange>,
    pub layers: Vec<LayerChange>,
    /// 发生变化（新增/删除/修改）的块定义 UUID（用于场景按块引用定向失效）。
    pub blocks: Vec<Uuid>,
    /// 文档元数据（样式、当前文字/标注样式等）是否发生变化。
    pub meta_changed: bool,
}

impl ChangeSet {
    /// 由编辑列表计算净变化（正向语义）。
    pub(crate) fn from_edits(revision: Revision, source: ChangeSource, edits: &[Edit]) -> Self {
        let mut entities: Vec<EntityChange> = Vec::new();
        let mut layers: Vec<LayerChange> = Vec::new();
        let mut blocks: Vec<Uuid> = Vec::new();
        let mut meta_changed = false;
        for edit in edits {
            match edit {
                Edit::EntityAdded { id, .. } => {
                    push_entity(&mut entities, EntityChange::Added(*id))
                }
                Edit::EntityRemoved { id, .. } => {
                    push_entity(&mut entities, EntityChange::Removed(*id))
                }
                Edit::EntityChanged { id, .. } => {
                    push_entity(&mut entities, EntityChange::Updated(*id))
                }
                Edit::LayerAdded { id, .. } => push_layer(&mut layers, LayerChange::Added(*id)),
                Edit::LayerRemoved { id, .. } => push_layer(&mut layers, LayerChange::Removed(*id)),
                Edit::LayerChanged { id, .. } => push_layer(&mut layers, LayerChange::Updated(*id)),
                Edit::BlockAdded { block } => {
                    push_block(&mut blocks, block.persistent_id());
                }
                Edit::BlockRemoved { block } => {
                    push_block(&mut blocks, block.persistent_id());
                }
                Edit::BlockChanged { after, .. } => {
                    push_block(&mut blocks, after.persistent_id());
                }
                Edit::MetaChanged { .. } => meta_changed = true,
            }
        }
        Self {
            revision,
            source,
            entities,
            layers,
            blocks,
            meta_changed,
        }
    }

    /// 翻转为反向语义（撤销时使用：Added ↔ Removed）。
    pub(crate) fn invert(&mut self) {
        for change in &mut self.entities {
            *change = change.inverted();
        }
        for change in &mut self.layers {
            *change = change.inverted();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
            && self.layers.is_empty()
            && self.blocks.is_empty()
            && !self.meta_changed
    }
}

fn push_block(list: &mut Vec<Uuid>, id: Uuid) {
    if !list.contains(&id) {
        list.push(id);
    }
}

fn push_entity(list: &mut Vec<EntityChange>, next: EntityChange) {
    let id = next.entity_id();
    if let Some(pos) = list.iter().position(|c| c.entity_id() == id) {
        match merge_entity(list[pos], next) {
            Some(merged) => list[pos] = merged,
            None => {
                list.remove(pos);
            }
        }
    } else {
        list.push(next);
    }
}

fn push_layer(list: &mut Vec<LayerChange>, next: LayerChange) {
    let id = next.layer_id();
    if let Some(pos) = list.iter().position(|c| c.layer_id() == id) {
        match merge_layer(list[pos], next) {
            Some(merged) => list[pos] = merged,
            None => {
                list.remove(pos);
            }
        }
    } else {
        list.push(next);
    }
}

fn merge_entity(existing: EntityChange, next: EntityChange) -> Option<EntityChange> {
    use EntityChange::{Added, Removed, Updated};
    match (existing, next) {
        (a, b) if a == b => Some(a),
        (Added(id), Updated(_)) | (Updated(_), Added(id)) => Some(Added(id)),
        (Removed(id), Updated(_)) | (Updated(_), Removed(id)) => Some(Removed(id)),
        // 先增后删 = 净无变化
        (Added(_), Removed(_)) => None,
        // 同句柄先删后增在模型中不会出现，按新增处理
        (Removed(_), Added(id)) => Some(Added(id)),
        _ => Some(next),
    }
}

fn merge_layer(existing: LayerChange, next: LayerChange) -> Option<LayerChange> {
    use LayerChange::{Added, Removed, Updated};
    match (existing, next) {
        (a, b) if a == b => Some(a),
        (Added(id), Updated(_)) | (Updated(_), Added(id)) => Some(Added(id)),
        (Removed(id), Updated(_)) | (Updated(_), Removed(id)) => Some(Removed(id)),
        (Added(_), Removed(_)) => None,
        (Removed(_), Added(id)) => Some(Added(id)),
        _ => Some(next),
    }
}
