//! 空间索引模块：`rstar` 只在本模块出现。
//!
//! 索引是基于实体包围盒的派生结构，不参与序列化；普通实体增删改由
//! [`Document`](crate::doc::Document) 增量更新，块/图层等全局变更或初始加载时用
//! `bulk_load` 整体重建。

use crate::doc::{EntityId, Revision};
use crate::geom::{Aabb, Point2};
use rstar::{AABB, PointDistance, RTree, RTreeObject};
use std::collections::HashMap;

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
    /// 当前已索引实体的包围盒，用于增量更新时定位并移除旧条目。
    bounds: HashMap<EntityId, Aabb>,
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
        let bounds: HashMap<EntityId, Aabb> =
            elements.iter().map(|item| (item.id, item.bbox)).collect();
        let tree = RTree::bulk_load(elements);
        tracing::debug!(count, "spatial index rebuilt");
        Self {
            revision,
            tree,
            bounds,
        }
    }

    /// 按实体增量更新索引：`None` 表示移除该实体条目；包围盒未变化时跳过树操作。
    pub(crate) fn apply_updates<I>(&mut self, revision: Revision, updates: I)
    where
        I: IntoIterator<Item = (EntityId, Option<Aabb>)>,
    {
        let mut changed = 0usize;
        for (id, new_bounds) in updates {
            let old_bounds = self.bounds.get(&id).copied();
            if old_bounds == new_bounds {
                continue;
            }
            if let Some(old_bbox) = old_bounds {
                let removed = self.tree.remove(&EntityEnvelope { id, bbox: old_bbox });
                debug_assert!(removed.is_some(), "spatial index entry must exist");
                self.bounds.remove(&id);
            }
            if let Some(bbox) = new_bounds {
                self.tree.insert(EntityEnvelope { id, bbox });
                self.bounds.insert(id, bbox);
            }
            changed += 1;
        }
        self.revision = revision;
        if changed > 0 {
            tracing::debug!(
                changed,
                indexed = self.bounds.len(),
                revision = revision.value(),
                "spatial index updated incrementally"
            );
        }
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

#[cfg(test)]
mod tests {
    use crate::doc::Document;
    use crate::geom::pt;

    #[test]
    fn incremental_updates_reflect_edits_and_undo_redo() {
        let mut doc = Document::new();
        let layer = doc.default_layer();
        let a = doc
            .transact(|tx| tx.add_entity(crate::doc::Geometry::Point(pt(0.0, 0.0)), layer))
            .unwrap();
        let b = doc
            .transact(|tx| tx.add_entity(crate::doc::Geometry::Point(pt(10.0, 10.0)), layer))
            .unwrap();
        let c = doc
            .transact(|tx| tx.add_entity(crate::doc::Geometry::Point(pt(20.0, 20.0)), layer))
            .unwrap();
        assert_eq!(doc.spatial_index().len(), 3);
        assert_eq!(doc.spatial_index().query_point(pt(10.0, 10.0)), vec![b]);

        // 单事务内：移动 a、删除 b，并新增 d（走增量路径）
        let d = doc
            .transact(|tx| {
                tx.update_geometry(a, crate::doc::Geometry::Point(pt(50.0, 50.0)))?;
                tx.remove_entity(b)?;
                tx.add_entity(crate::doc::Geometry::Point(pt(-30.0, -30.0)), layer)
            })
            .unwrap();
        let index = doc.spatial_index();
        assert_eq!(index.revision(), doc.revision());
        assert_eq!(index.len(), 3);
        assert!(index.query_point(pt(0.0, 0.0)).is_empty());
        assert_eq!(index.query_point(pt(50.0, 50.0)), vec![a]);
        assert!(index.query_point(pt(10.0, 10.0)).is_empty());
        assert_eq!(index.query_point(pt(-30.0, -30.0)), vec![d]);
        assert_eq!(index.query_point(pt(20.0, 20.0)), vec![c]);

        // 撤销 / 重做后索引仍与最终文档一致
        doc.undo().unwrap();
        assert_eq!(doc.spatial_index().query_point(pt(0.0, 0.0)), vec![a]);
        assert_eq!(doc.spatial_index().query_point(pt(10.0, 10.0)), vec![b]);
        assert!(doc.spatial_index().query_point(pt(50.0, 50.0)).is_empty());
        doc.redo().unwrap();
        assert_eq!(doc.spatial_index().query_point(pt(50.0, 50.0)), vec![a]);
        assert!(doc.spatial_index().query_point(pt(10.0, 10.0)).is_empty());
    }

    #[test]
    fn block_definition_change_rebuilds_index_for_block_refs() {
        use crate::doc::{BlockComponent, BlockRef, EntityStyle, Geometry};
        use crate::geom::{Segment, Transform2, Vector2};

        let mut doc = Document::new();
        let default = doc.default_layer();
        let block_uuid = doc
            .transact(|tx| {
                tx.add_block_definition(
                    "B",
                    pt(0.0, 0.0),
                    vec![BlockComponent {
                        layer_name: "0".to_string(),
                        style: EntityStyle::default(),
                        geometry: Geometry::Line(Segment::new(pt(0.0, 0.0), pt(1.0, 0.0))),
                    }],
                )
            })
            .unwrap();
        let insert = doc
            .transact(|tx| {
                tx.add_entity(
                    Geometry::Block(BlockRef {
                        block: block_uuid,
                        transform: Transform2::translation(Vector2::new(100.0, 0.0)),
                        attributes: Vec::new(),
                    }),
                    default,
                )
            })
            .unwrap();
        assert_eq!(
            doc.spatial_index().query_point(pt(100.5, 0.0)),
            vec![insert]
        );

        // 替换块定义使块参照包围盒整体移动，索引应回退整体重建
        doc.transact(|tx| {
            tx.replace_block_definition(
                block_uuid,
                vec![BlockComponent {
                    layer_name: "0".to_string(),
                    style: EntityStyle::default(),
                    geometry: Geometry::Line(Segment::new(pt(500.0, 0.0), pt(501.0, 0.0))),
                }],
            )
        })
        .unwrap();
        assert!(doc.spatial_index().query_point(pt(100.5, 0.0)).is_empty());
        assert_eq!(
            doc.spatial_index().query_point(pt(600.5, 0.0)),
            vec![insert]
        );
        assert_eq!(doc.spatial_index().revision(), doc.revision());
    }
}
