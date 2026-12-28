//! 文档比较：按规范化实体键与图层属性比较两份文档。

use super::document::Document;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct DocumentCompare {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub layer_changes: Vec<String>,
}

impl DocumentCompare {
    pub fn is_identical(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.layer_changes.is_empty()
    }
}

fn entity_key(doc: &Document, entity: &super::entity::Entity) -> String {
    let layer = doc
        .layer(entity.layer())
        .map(|l| l.name().to_string())
        .unwrap_or_else(|| "?".to_string());
    format!("{:?}|{}|{:?}", entity.geometry(), layer, entity.style())
}

fn entity_kind(geometry: &super::entity::Geometry) -> &'static str {
    match geometry {
        super::entity::Geometry::Line(_) => "直线",
        super::entity::Geometry::Circle(_) => "圆",
        super::entity::Geometry::Arc(_) => "圆弧",
        super::entity::Geometry::Polyline(_) => "多段线",
        super::entity::Geometry::Text(_) => "文字",
        super::entity::Geometry::Dimension(_) => "标注",
        super::entity::Geometry::Block(_) => "块参照",
        super::entity::Geometry::Point(_) => "点",
        super::entity::Geometry::Ellipse(_) => "椭圆",
        super::entity::Geometry::Leader(_) => "多重引线",
        super::entity::Geometry::Spline(_) => "样条曲线",
        super::entity::Geometry::Table(_) => "表格",
        super::entity::Geometry::Hatch(_) => "填充",
        super::entity::Geometry::Image(_) => "图像",
    }
}

fn key_description(doc: &Document, key: &str) -> String {
    for (_, entity) in doc.entities() {
        if entity_key(doc, entity) == key {
            return format!(
                "{}（图层 {}）",
                entity_kind(entity.geometry()),
                doc.layer(entity.layer()).map(|l| l.name()).unwrap_or("?")
            );
        }
    }
    "实体".to_string()
}

/// 比较 `current` 与 `other`：`added` 为 other 中存在而 current 不存在的内容，
/// `removed` 为 current 中存在而 other 中不存在的内容。
pub fn compare_documents(current: &Document, other: &Document) -> DocumentCompare {
    let mut count_a: BTreeMap<String, usize> = BTreeMap::new();
    for (_, entity) in current.entities() {
        *count_a.entry(entity_key(current, entity)).or_insert(0) += 1;
    }
    let mut count_b: BTreeMap<String, usize> = BTreeMap::new();
    for (_, entity) in other.entities() {
        *count_b.entry(entity_key(other, entity)).or_insert(0) += 1;
    }
    let mut report = DocumentCompare::default();
    for (key, count_b) in &count_b {
        let count_a = count_a.get(key).copied().unwrap_or(0);
        if *count_b > count_a {
            let label = key_description(other, key);
            for _ in 0..(count_b - count_a) {
                report.added.push(label.clone());
            }
        }
    }
    for (key, count_a) in &count_a {
        let count_b = count_b.get(key).copied().unwrap_or(0);
        if *count_a > count_b {
            let label = key_description(current, key);
            for _ in 0..(count_a - count_b) {
                report.removed.push(label.clone());
            }
        }
    }
    for (_, layer_a) in current.layers() {
        if let Some(layer_b) = other.layer_by_name(layer_a.name()) {
            if let Some(layer_b) = other.layer(layer_b) {
                let differs = layer_a.color() != layer_b.color()
                    || layer_a.linetype() != layer_b.linetype()
                    || (layer_a.lineweight() - layer_b.lineweight()).abs() > 1e-6
                    || (layer_a.transparency() - layer_b.transparency()).abs() > 1e-6
                    || layer_a.is_visible() != layer_b.is_visible()
                    || layer_a.is_locked() != layer_b.is_locked();
                if differs {
                    report
                        .layer_changes
                        .push(format!("图层「{}」属性不同", layer_a.name()));
                }
            }
        } else {
            report
                .layer_changes
                .push(format!("当前图纸独有图层「{}」", layer_a.name()));
        }
    }
    for (_, layer_b) in other.layers() {
        if current.layer_by_name(layer_b.name()).is_none() {
            report
                .layer_changes
                .push(format!("对比图纸独有图层「{}」", layer_b.name()));
        }
    }
    report
}
