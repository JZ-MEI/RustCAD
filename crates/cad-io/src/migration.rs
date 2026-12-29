//! 格式版本迁移框架。
//!
//! 读取流程先解出 [`RawProject`]（原始 manifest JSON + 几何二进制），
//! 再按版本号逐级调用迁移函数升级到 [`CURRENT_FORMAT_VERSION`](crate::CURRENT_FORMAT_VERSION)，
//! 最后才解析为强类型结构。这样旧版本文件只需提供 `vN → vN+1` 的单步迁移。

use crate::error::IoError;
use crate::manifest::GeometryPayload;
use cad_core::EntityData;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// 原始工程数据（迁移函数的输入 / 输出）。
#[derive(Debug, Clone, PartialEq)]
pub struct RawProject {
    pub format_version: u32,
    /// 未解析为强类型的 manifest JSON，迁移函数可直接改写其结构。
    pub manifest: Value,
    /// 几何二进制载荷（内容编码由 manifest 描述，迁移函数可改写）。
    pub geometry: Vec<u8>,
}

/// 将 `format_version` 从 `N` 升级到 `N + 1` 的单步迁移函数。
///
/// 约定：返回的新 [`RawProject`] 必须把 `format_version` 置为 `N + 1`，
/// 并同步更新 `manifest["format_version"]`，否则 [`migrate`] 返回错误。
pub type MigrationFn = fn(RawProject) -> Result<RawProject, IoError>;

/// 格式 v1 → v2：新增图层线型 / 线宽属性与实体样式覆盖表。
///
/// v2 只是在 manifest 中追加带默认值的可选字段，`geometry.bin` 布局不变，
/// 因此迁移只需补全默认值并升级版本号。
fn migrate_v1_to_v2(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 2;
    raw.manifest["format_version"] = json!(2);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("entity_styles".to_string())
            .or_insert_with(|| json!([]));
        if let Some(layers) = document.get_mut("layers").and_then(Value::as_array_mut) {
            for layer in layers {
                if let Some(object) = layer.as_object_mut() {
                    object
                        .entry("linetype".to_string())
                        .or_insert_with(|| json!("Continuous"));
                    object
                        .entry("lineweight".to_string())
                        .or_insert_with(|| json!(0.5));
                }
            }
        }
    }
    Ok(raw)
}

/// 格式 v2 → v3：新增文字与尺寸标注实体（几何枚举在末尾追加变体，旧载荷仍可解码）。
/// manifest 结构不变，只需提升版本号。
fn migrate_v2_to_v3(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 3;
    raw.manifest["format_version"] = json!(3);
    Ok(raw)
}

/// 格式 v3 → v4：新增图层 / 实体透明度与块定义。
///
/// - manifest：图层补全 `transparency` 默认值；
/// - `geometry.bin`：由 `Vec<EntityData>` 改为 `GeometryPayload { entities, blocks }`。
fn migrate_v3_to_v4(mut raw: RawProject) -> Result<RawProject, IoError> {
    let entities: Vec<EntityData> = postcard::from_bytes(&raw.geometry)
        .map_err(|error| IoError::GeometryCodec(error.to_string()))?;
    let payload = GeometryPayload {
        entities,
        blocks: Vec::new(),
    };
    raw.geometry = postcard::to_allocvec(&payload)
        .map_err(|error| IoError::GeometryCodec(error.to_string()))?;
    raw.format_version = 4;
    raw.manifest["format_version"] = json!(4);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        if let Some(layers) = document.get_mut("layers").and_then(Value::as_array_mut) {
            for layer in layers {
                if let Some(object) = layer.as_object_mut() {
                    object
                        .entry("transparency".to_string())
                        .or_insert_with(|| json!(0.0));
                }
            }
        }
    }
    Ok(raw)
}

/// 格式 v4 → v5：新增点实体（几何枚举末尾追加变体）与文档元数据
/// （单位设置、命名视图、图层状态）。旧载荷仍可解码，manifest 补全默认值。
fn migrate_v4_to_v5(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 5;
    raw.manifest["format_version"] = json!(5);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("units".to_string())
            .or_insert_with(|| json!({ "unit": "Millimeter", "decimals": 3 }));
        document
            .entry("named_views".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("layer_states".to_string())
            .or_insert_with(|| json!([]));
    }
    Ok(raw)
}

/// 格式 v5 → v6：新增椭圆 / 多重引线 / 样条曲线几何变体，
/// 以及批注标记与文字 / 多重引线 / 表格样式元数据。
fn migrate_v5_to_v6(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 6;
    raw.manifest["format_version"] = json!(6);
    let standard_text = json!({
        "name": "Standard", "height": 0.0, "width_factor": 1.0, "oblique_angle": 0.0
    });
    let standard_leader = json!({ "name": "Standard", "arrow_size": 0.0, "text_height": 0.0 });
    let standard_table = json!({
        "name": "Standard", "row_height": 8.0, "col_width": 30.0, "text_height": 3.5
    });
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("markups".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("text_styles".to_string())
            .or_insert_with(|| json!([standard_text]));
        document
            .entry("current_text_style".to_string())
            .or_insert_with(|| json!("Standard"));
        document
            .entry("leader_styles".to_string())
            .or_insert_with(|| json!([standard_leader]));
        document
            .entry("current_leader_style".to_string())
            .or_insert_with(|| json!("Standard"));
        document
            .entry("table_styles".to_string())
            .or_insert_with(|| json!([standard_table]));
        document
            .entry("current_table_style".to_string())
            .or_insert_with(|| json!("Standard"));
    }
    Ok(raw)
}

/// 格式 v6 → v7：新增表格 / 图案填充 / 光栅图像几何变体，
/// 以及布局视口、图纸集与外部参照元数据。
fn migrate_v6_to_v7(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 7;
    raw.manifest["format_version"] = json!(7);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("layouts".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("current_layout".to_string())
            .or_insert_with(|| json!(""));
        document
            .entry("sheets".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("sheet_set_title".to_string())
            .or_insert_with(|| json!("图纸集"));
        document
            .entry("xrefs".to_string())
            .or_insert_with(|| json!([]));
    }
    Ok(raw)
}

/// 格式 v7 → v8：新增参数化几何/尺寸约束与命名参数。
fn migrate_v7_to_v8(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 8;
    raw.manifest["format_version"] = json!(8);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("constraints".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("parameters".to_string())
            .or_insert_with(|| json!([]));
    }
    Ok(raw)
}

/// 格式 v8 → v9：文字样式新增字体族字段 `font_family`（空字符串表示系统默认字体）。
fn migrate_v8_to_v9(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 9;
    raw.manifest["format_version"] = json!(9);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        if let Some(styles) = document
            .get_mut("text_styles")
            .and_then(Value::as_array_mut)
        {
            for style in styles {
                if let Some(object) = style.as_object_mut() {
                    object
                        .entry("font_family".to_string())
                        .or_insert_with(|| json!(""));
                }
            }
        }
    }
    Ok(raw)
}

/// 格式 v9 → v10：新增块属性（ATTDEF/ATTRIB）、关联标注锚点与命名标注样式字段。
fn migrate_v9_to_v10(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 10;
    raw.manifest["format_version"] = json!(10);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("block_definition_attributes".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("block_ref_attributes".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("dimension_associations".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("dimension_styles".to_string())
            .or_insert_with(|| {
                json!([{
                    "name": "Standard",
                    "text_height": 10.0,
                    "arrow_size": 6.0,
                    "extension_offset": 3.0,
                    "extension_overshoot": 4.0,
                    "decimal_places": 2
                }])
            });
        document
            .entry("current_dimension_style".to_string())
            .or_insert_with(|| json!("Standard"));
    }
    Ok(raw)
}

/// 格式 v10 → v11：新增 PDF 底图页码与 HATCH 图案/孤岛侧车记录字段。
fn migrate_v10_to_v11(mut raw: RawProject) -> Result<RawProject, IoError> {
    raw.format_version = 11;
    raw.manifest["format_version"] = json!(11);
    if let Some(document) = raw
        .manifest
        .get_mut("document")
        .and_then(Value::as_object_mut)
    {
        document
            .entry("pdf_underlay_pages".to_string())
            .or_insert_with(|| json!([]));
        document
            .entry("hatch_patterns".to_string())
            .or_insert_with(|| json!([]));
    }
    Ok(raw)
}

/// 当前发布版本包含的迁移表：`v1 → ... → v10 → v11`（以后每次定义新格式版本时在此登记 `N → N + 1`）。
pub fn default_migrations() -> BTreeMap<u32, MigrationFn> {
    BTreeMap::from([
        (1u32, migrate_v1_to_v2 as MigrationFn),
        (2u32, migrate_v2_to_v3 as MigrationFn),
        (3u32, migrate_v3_to_v4 as MigrationFn),
        (4u32, migrate_v4_to_v5 as MigrationFn),
        (5u32, migrate_v5_to_v6 as MigrationFn),
        (6u32, migrate_v6_to_v7 as MigrationFn),
        (7u32, migrate_v7_to_v8 as MigrationFn),
        (8u32, migrate_v8_to_v9 as MigrationFn),
        (9u32, migrate_v9_to_v10 as MigrationFn),
        (10u32, migrate_v10_to_v11 as MigrationFn),
    ])
}

/// 把 `raw` 沿 `migrations` 表逐版本升级到 `target_version`。
pub fn migrate(
    mut raw: RawProject,
    target_version: u32,
    migrations: &BTreeMap<u32, MigrationFn>,
) -> Result<RawProject, IoError> {
    if raw.format_version > target_version {
        return Err(IoError::UnsupportedVersion {
            found: raw.format_version,
            supported: target_version,
        });
    }
    while raw.format_version < target_version {
        let from = raw.format_version;
        let expected = from + 1;
        let step = migrations
            .get(&from)
            .ok_or(IoError::MissingMigration { from, to: expected })?;
        let next = step(raw)?;
        let manifest_version = next.manifest.get("format_version").and_then(Value::as_u64);
        if next.format_version != expected || manifest_version != Some(u64::from(expected)) {
            return Err(IoError::MigrationVersionMismatch {
                from,
                produced: next.format_version,
                expected,
            });
        }
        raw = next;
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raw_v0() -> RawProject {
        RawProject {
            format_version: 0,
            manifest: json!({
                "format_version": 0,
                "document": { "root_layer": "00000000-0000-0000-0000-000000000001" },
            }),
            geometry: vec![1, 2, 3],
        }
    }

    fn v0_to_v1(mut raw: RawProject) -> Result<RawProject, IoError> {
        let document = raw.manifest["document"].as_object_mut().unwrap();
        let root = document.remove("root_layer").unwrap();
        document.insert("default_layer".to_string(), root);
        raw.manifest["format_version"] = json!(1);
        raw.format_version = 1;
        Ok(raw)
    }

    fn v0_bad_version(raw: RawProject) -> Result<RawProject, IoError> {
        // 声称完成迁移但版本号没改
        Ok(raw)
    }

    fn v0_forget_manifest(raw: RawProject) -> Result<RawProject, IoError> {
        let mut next = raw;
        next.format_version = 1;
        Ok(next)
    }

    fn registry() -> BTreeMap<u32, MigrationFn> {
        BTreeMap::from([(0u32, v0_to_v1 as MigrationFn)])
    }

    #[test]
    fn upgrades_step_by_step() {
        let raw = raw_v0();
        let out = migrate(raw, 1, &registry()).unwrap();
        assert_eq!(out.format_version, 1);
        assert_eq!(out.manifest["format_version"], json!(1));
        assert_eq!(
            out.manifest["document"]["default_layer"],
            json!("00000000-0000-0000-0000-000000000001")
        );
        assert!(out.manifest["document"].get("root_layer").is_none());
        assert_eq!(out.geometry, vec![1, 2, 3]);
    }

    #[test]
    fn v1_raw_passes_through_untouched() {
        let raw = RawProject {
            format_version: 1,
            manifest: json!({ "format_version": 1 }),
            geometry: vec![],
        };
        assert_eq!(migrate(raw.clone(), 1, &registry()).unwrap(), raw);
    }

    #[test]
    fn missing_step_is_reported() {
        let raw = RawProject {
            format_version: 0,
            manifest: json!({ "format_version": 0 }),
            geometry: vec![],
        };
        let err = migrate(raw, 1, &default_migrations()).unwrap_err();
        assert!(matches!(err, IoError::MissingMigration { from: 0, to: 1 }));
    }

    #[test]
    fn future_version_is_rejected() {
        let raw = RawProject {
            format_version: 2,
            manifest: json!({ "format_version": 2 }),
            geometry: vec![],
        };
        let err = migrate(raw, 1, &default_migrations()).unwrap_err();
        assert!(matches!(
            err,
            IoError::UnsupportedVersion {
                found: 2,
                supported: 1
            }
        ));
    }

    #[test]
    fn default_migrations_upgrade_v1_layers_and_add_entity_styles() {
        let raw = RawProject {
            format_version: 1,
            manifest: json!({
                "format_version": 1,
                "document": {
                    "default_layer": "00000000-0000-0000-0000-000000000001",
                    "layers": [
                        { "id": "00000000-0000-0000-0000-000000000001", "name": "0", "color": {"r":255,"g":255,"b":255}, "visible": true, "locked": false },
                        { "id": "00000000-0000-0000-0000-000000000002", "name": "Walls", "color": {"r":200,"g":0,"b":0}, "visible": true, "locked": false, "linetype": "Dashed", "lineweight": 1.0 }
                    ]
                }
            }),
            geometry: vec![9, 8, 7],
        };
        let out = migrate(raw, 2, &default_migrations()).unwrap();
        assert_eq!(out.format_version, 2);
        assert_eq!(out.manifest["format_version"], json!(2));
        assert_eq!(
            out.geometry,
            vec![9, 8, 7],
            "geometry payload must stay untouched"
        );
        assert_eq!(out.manifest["document"]["entity_styles"], json!([]));
        let layers = out.manifest["document"]["layers"].as_array().unwrap();
        // 旧图层补全默认值
        assert_eq!(layers[0]["linetype"], json!("Continuous"));
        assert_eq!(layers[0]["lineweight"], json!(0.5));
        // 已存在的属性保持不变
        assert_eq!(layers[1]["linetype"], json!("Dashed"));
        assert_eq!(layers[1]["lineweight"], json!(1.0));
    }

    #[test]
    fn default_migrations_add_font_family_to_text_styles_for_v8() {
        let raw = RawProject {
            format_version: 8,
            manifest: json!({
                "format_version": 8,
                "document": {
                    "text_styles": [
                        { "name": "Standard", "height": 0.0, "width_factor": 1.0, "oblique_angle": 0.0 },
                        { "name": "Bold", "height": 5.0, "width_factor": 1.2, "oblique_angle": 15.0 }
                    ]
                }
            }),
            geometry: vec![1, 2],
        };
        let out = migrate(raw, 9, &default_migrations()).unwrap();
        assert_eq!(out.format_version, 9);
        assert_eq!(out.manifest["format_version"], json!(9));
        assert_eq!(out.geometry, vec![1, 2]);
        let styles = out.manifest["document"]["text_styles"].as_array().unwrap();
        assert_eq!(styles[0]["font_family"], json!(""));
        assert_eq!(styles[0]["width_factor"], json!(1.0));
        assert_eq!(styles[1]["font_family"], json!(""));
        assert_eq!(styles[1]["width_factor"], json!(1.2));
        assert_eq!(styles[1]["oblique_angle"], json!(15.0));
    }

    #[test]
    fn default_migrations_add_v10_fields_for_v9() {
        let raw = RawProject {
            format_version: 9,
            manifest: json!({
                "format_version": 9,
                "document": {
                    "text_styles": [
                        { "name": "Standard", "font_family": "", "height": 0.0, "width_factor": 1.0, "oblique_angle": 0.0 }
                    ]
                }
            }),
            geometry: vec![4, 5],
        };
        let out = migrate(raw, 10, &default_migrations()).unwrap();
        assert_eq!(out.format_version, 10);
        assert_eq!(out.manifest["format_version"], json!(10));
        assert_eq!(out.geometry, vec![4, 5]);
        let document = &out.manifest["document"];
        assert_eq!(document["block_definition_attributes"], json!([]));
        assert_eq!(document["block_ref_attributes"], json!([]));
        assert_eq!(document["dimension_associations"], json!([]));
        assert_eq!(document["current_dimension_style"], json!("Standard"));
        let styles = document["dimension_styles"].as_array().unwrap();
        assert_eq!(styles.len(), 1);
        assert_eq!(styles[0]["name"], json!("Standard"));
        assert_eq!(styles[0]["text_height"], json!(10.0));
    }

    #[test]
    fn default_migrations_add_v11_fields_for_v10() {
        let raw = RawProject {
            format_version: 10,
            manifest: json!({ "format_version": 10, "document": {} }),
            geometry: vec![7],
        };
        let out = migrate(raw, 11, &default_migrations()).unwrap();
        assert_eq!(out.format_version, 11);
        assert_eq!(out.manifest["format_version"], json!(11));
        assert_eq!(out.geometry, vec![7]);
        let document = &out.manifest["document"];
        assert_eq!(document["pdf_underlay_pages"], json!([]));
        assert_eq!(document["hatch_patterns"], json!([]));
    }

    #[test]
    fn migration_must_bump_version_consistently() {
        let bad = BTreeMap::from([(0u32, v0_bad_version as MigrationFn)]);
        let err = migrate(raw_v0(), 1, &bad).unwrap_err();
        assert!(matches!(
            err,
            IoError::MigrationVersionMismatch {
                from: 0,
                produced: 0,
                expected: 1
            }
        ));

        let forgetful = BTreeMap::from([(0u32, v0_forget_manifest as MigrationFn)]);
        let err = migrate(raw_v0(), 1, &forgetful).unwrap_err();
        assert!(matches!(
            err,
            IoError::MigrationVersionMismatch {
                from: 0,
                produced: 1,
                expected: 1
            }
        ));
    }
}
