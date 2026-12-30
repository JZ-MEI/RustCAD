//! 原生工程格式 v11 冻结契约测试。
//!
//! 历史样例位于 `tests/fixtures/format/v1.rcad` … `v11.rcad`，分别使用各版本
//! 当时存在的 manifest 字段与几何载荷结构生成；这些文件用于保证加载器始终
//! 能够逐级迁移旧版本，修改格式时必须先审阅本测试。

use cad_core::{Document, Geometry};
use cad_io::{
    CURRENT_FORMAT_VERSION, GEOMETRY_ENTRY, MANIFEST_ENTRY, MIN_SUPPORTED_FORMAT_VERSION,
    default_migrations, load_from_bytes, save_to_bytes,
};
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const FORMAT_FIXTURES: &[(u32, &[u8])] = &[
    (1, include_bytes!("fixtures/format/v1.rcad")),
    (2, include_bytes!("fixtures/format/v2.rcad")),
    (3, include_bytes!("fixtures/format/v3.rcad")),
    (4, include_bytes!("fixtures/format/v4.rcad")),
    (5, include_bytes!("fixtures/format/v5.rcad")),
    (6, include_bytes!("fixtures/format/v6.rcad")),
    (7, include_bytes!("fixtures/format/v7.rcad")),
    (8, include_bytes!("fixtures/format/v8.rcad")),
    (9, include_bytes!("fixtures/format/v9.rcad")),
    (10, include_bytes!("fixtures/format/v10.rcad")),
    (11, include_bytes!("fixtures/format/v11.rcad")),
];

/// v11 冻结的 `manifest.document` 字段集合（按字典序）。
const FROZEN_DOCUMENT_KEYS: &[&str] = &[
    "block_definition_attributes",
    "block_ref_attributes",
    "constraints",
    "current_dimension_style",
    "current_layout",
    "current_leader_style",
    "current_table_style",
    "current_text_style",
    "default_layer",
    "dimension_associations",
    "dimension_styles",
    "entity_styles",
    "hatch_patterns",
    "layer_states",
    "layers",
    "layouts",
    "leader_styles",
    "markups",
    "named_views",
    "parameters",
    "pdf_underlay_pages",
    "sheet_set_title",
    "sheets",
    "table_styles",
    "text_styles",
    "units",
    "xrefs",
];

fn read_entry(archive_bytes: &[u8], name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(archive_bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut buffer = Vec::new();
    entry.read_to_end(&mut buffer).unwrap();
    buffer
}

#[test]
fn current_format_version_is_frozen() {
    // 1.0 起原生格式冻结为 v11；升级版本必须同步更新迁移、历史样例与格式说明
    assert_eq!(CURRENT_FORMAT_VERSION, 11);
    assert_eq!(MIN_SUPPORTED_FORMAT_VERSION, 1);
}

#[test]
fn migration_registry_covers_every_supported_version() {
    let migrations = default_migrations();
    for from in MIN_SUPPORTED_FORMAT_VERSION..CURRENT_FORMAT_VERSION {
        assert!(
            migrations.contains_key(&from),
            "missing migration step from v{from} to v{}",
            from + 1
        );
    }
}

#[test]
fn every_historical_version_fixture_loads_and_migrates() {
    for &(version, bytes) in FORMAT_FIXTURES {
        let doc = load_from_bytes(bytes)
            .unwrap_or_else(|error| panic!("v{version} fixture failed to load: {error}"));
        assert_eq!(doc.entity_count(), 1, "v{version} entity count");
        assert_eq!(doc.layer_count(), 1, "v{version} layer count");
        match doc.entities().next().unwrap().1.geometry() {
            Geometry::Line(segment) => {
                assert!((segment.start.x).abs() < 1e-9);
                assert!((segment.end.x - 10.0).abs() < 1e-9);
            }
            other => panic!("v{version} unexpected geometry: {other:?}"),
        }
        // 迁移后元数据补全为当前默认值
        let layer = doc.layers().next().unwrap().1;
        assert_eq!(layer.linetype(), cad_core::LineType::Continuous);
        assert!((layer.lineweight() - 0.5).abs() < 1e-9);
        assert_eq!(doc.units().unit, cad_core::LengthUnit::Millimeter);
        assert!(
            doc.text_styles()
                .iter()
                .any(|style| style.name == "Standard")
        );
        assert!(
            doc.leader_styles()
                .iter()
                .any(|style| style.name == "Standard")
        );
        assert!(
            doc.table_styles()
                .iter()
                .any(|style| style.name == "Standard")
        );
        assert!(
            doc.dimension_styles()
                .iter()
                .any(|style| style.name == "Standard"),
            "v{version} missing Standard dimension style after migration"
        );

        // 重新保存始终写入当前版本，并且再次加载无损
        let resaved = save_to_bytes(&doc).unwrap();
        let saved_manifest: Value =
            serde_json::from_slice(&read_entry(&resaved, MANIFEST_ENTRY)).unwrap();
        assert_eq!(
            saved_manifest["format_version"],
            json!(CURRENT_FORMAT_VERSION)
        );
        let reloaded = load_from_bytes(&resaved).unwrap();
        assert_eq!(reloaded.to_project(), doc.to_project());
    }
}

#[test]
fn v11_manifest_schema_is_frozen() {
    let bytes = save_to_bytes(&Document::new()).unwrap();
    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    let top_keys: Vec<&str> = manifest
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut expected_top = vec!["app", "document", "format_version", "geometry"];
    expected_top.sort_unstable();
    assert_eq!(top_keys, expected_top);
    let geometry_keys: Vec<&str> = manifest["geometry"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut expected_geometry = vec!["count", "encoding", "file"];
    expected_geometry.sort_unstable();
    assert_eq!(geometry_keys, expected_geometry);

    let mut actual_document_keys: Vec<&str> = manifest["document"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    actual_document_keys.sort_unstable();
    assert_eq!(
        actual_document_keys, FROZEN_DOCUMENT_KEYS,
        "manifest.document schema changed; bump FORMAT_VERSION and document migration"
    );
    let payload = read_entry(&bytes, GEOMETRY_ENTRY);
    assert!(!payload.is_empty());
}

#[test]
fn newer_format_version_is_rejected_with_clear_message() {
    let valid = save_to_bytes(&Document::new()).unwrap();
    let manifest_bytes = read_entry(&valid, MANIFEST_ENTRY);
    let mut manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    manifest["format_version"] = json!(99);
    let new_manifest = serde_json::to_vec(&manifest).unwrap();
    let geometry = read_entry(&valid, GEOMETRY_ENTRY);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    writer.start_file(MANIFEST_ENTRY, options).unwrap();
    writer.write_all(&new_manifest).unwrap();
    writer.start_file(GEOMETRY_ENTRY, options).unwrap();
    writer.write_all(&geometry).unwrap();
    let bytes = writer.finish().unwrap().into_inner();

    let error = load_from_bytes(&bytes).unwrap_err();
    assert!(matches!(
        error,
        cad_io::IoError::UnsupportedVersion {
            found: 99,
            supported: 11
        }
    ));
    let message = error.to_string();
    assert!(message.contains("99"), "{message}");
    assert!(message.contains("11"), "{message}");
    assert!(message.contains("升级 RustCAD"), "{message}");
    assert!(
        message.contains("unsupported project format version"),
        "{message}"
    );
    // 确保错误类型不会意外变成 zip 解析错误
    assert!(!matches!(error, cad_io::IoError::Zip(ZipError::Io(_))));
}
