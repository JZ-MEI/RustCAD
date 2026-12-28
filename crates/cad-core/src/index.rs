//! 空间索引模块：`rstar` 只在本模块出现。
//!
//! 索引是基于实体包围盒的派生结构，不参与序列化；每次文档修订由
//! [`Document`](crate::doc::Document) 用 `bulk_load` 整体重建。

use crate::doc::{EntityId, Revision};
use crate::geom::{Aabb, Point2};
use rstar::{AABB, PointDistance, RTree, RTreeObject};

#[derive(Debug, Clone, Copy, PartialEq)]
struct EntityEnvelope {
    id: EntityId,
    bbox: Aabb,
}

impl RTreeObject for EntityEnvelope {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners(
            [self.bbox.min.x, self.bbox.min.y],
            [self.bbox.max.x, self.bbox.max.y],
        )
    }
}

impl PointDistance for EntityEnvelope {
    /// 点到包围盒的最短距离平方。
    fn distance_2(&self, point: &[f64; 2]) -> f64 {
        let dx = if point[0] < self.bbox.min.x {
            self.bbox.min.x - point[0]
        } else if point[0] > self.bbox.max.x {
            point[0] - self.bbox.max.x
        } else {
            0.0
        };
        let dy = if point[1] < self.bbox.min.y {
            self.bbox.min.y - point[1]
        } else if point[1] > self.bbox.max.y {
            point[1] - self.bbox.max.y
        } else {
            0.0
        };
        dx * dx + dy * dy
    }
}

/// 文档的空间索引（按包围盒查询的粗筛结构）。
#[derive(Debug)]
pub struct SpatialIndex {
    revision: Revision,
    tree: RTree<EntityEnvelope>,
}

impl SpatialIndex {
    /// 由 `(EntityId, 包围盒)` 列表整体重建（`bulk_load`）。
    pub(crate) fn build<I>(revision: Revision, items: I) -> Self
    where
        I: IntoIterator<Item = (EntityId, Aabb)>,
    {
        let _span =
            tracing::debug_span!("spatial_index_build", revision = revision.value()).entered();
        let elements: Vec<EntityEnvelope> = items
            .into_iter()
            .map(|(id, bbox)| EntityEnvelope { id, bbox })
            .collect();
        let count = elements.len();
        let tree = RTree::bulk_load(elements);
        tracing::debug!(count, "spatial index rebuilt");
        Self { revision, tree }
    }

    /// 索引对应的文档修订号。
    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.tree.size()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.size() == 0
    }

    /// 包围盒与 `rect` 相交（含边界接触）的实体；结果按 `EntityId` 排序。
    pub fn query_rect(&self, rect: &Aabb) -> Vec<EntityId> {
        let envelope = AABB::from_corners([rect.min.x, rect.min.y], [rect.max.x, rect.max.y]);
        let mut ids: Vec<EntityId> = self
            .tree
            .locate_in_envelope_intersecting(envelope)
            .map(|item| item.id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// 包围盒包含 `point`（含边界）的实体；结果按 `EntityId` 排序。
    pub fn query_point(&self, point: Point2) -> Vec<EntityId> {
        let envelope = AABB::from_corners([point.x, point.y], [point.x, point.y]);
        let mut ids: Vec<EntityId> = self
            .tree
            .locate_in_envelope_intersecting(envelope)
            .map(|item| item.id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// 包围盒离 `point` 最近的实体，以及点到该包围盒的距离；索引为空返回 `None`。
    pub fn nearest(&self, point: Point2) -> Option<(EntityId, f64)> {
        self.tree
            .nearest_neighbor_with_distance_2([point.x, point.y])
            .map(|(item, dist_sq)| (item.id, dist_sq.sqrt()))
    }
}
