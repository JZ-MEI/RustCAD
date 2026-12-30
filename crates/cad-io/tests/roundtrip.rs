//! 原生工程文件读写：往返、容器结构、错误处理与格式迁移接线。

use cad_core::{
    Arc, Circle, Color, DEFAULT_LINE_WEIGHT, Document, DocumentError, EntityData, Geometry,
    LineType, Polyline, Revision, Segment, pt,
};
use cad_io::{
    CURRENT_FORMAT_VERSION, GEOMETRY_ENTRY, GeometryPayload, IoError, MANIFEST_ENTRY,
    load_from_bytes, load_from_file, load_from_reader, save_to_bytes, save_to_file, save_to_writer,
};
use serde_json::{Value, json};
use std::io::{Cursor, Read, Write};
use uuid::Uuid;
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn sample_doc() -> Document {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let walls = tx.add_layer("Walls", Color::rgb(200, 100, 50))?;
        let hidden = tx.add_layer("Hidden", Color::rgb(1, 2, 3))?;
        tx.add_entity(line(0.0, 0.0, 10.0, 0.0), tx.default_layer())?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(5.0, 5.0), 2.5).unwrap()),
            walls,
        )?;
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(-3.0, 2.0), 4.0, 0.25, -1.5).unwrap()),
            walls,
        )?;
        tx.add_entity(
            Geometry::Polyline(Polyline::new(
                vec![pt(0.0, 0.0), pt(1.0, 1.0), pt(2.0, 0.0)],
                true,
            )),
            hidden,
        )?;
        tx.set_layer_visible(hidden, false)?;
        tx.set_layer_locked(walls, true)?;
        Ok(())
    })
    .unwrap();
    doc
}

fn read_entry(archive_bytes: &[u8], name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(archive_bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut buffer = Vec::new();
    entry.read_to_end(&mut buffer).unwrap();
    buffer
}

fn entry_names(archive_bytes: &[u8]) -> Vec<String> {
    let mut archive = ZipArchive::new(Cursor::new(archive_bytes)).unwrap();
    (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_string())
        .collect()
}

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn rewrite_manifest(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let manifest_bytes = read_entry(bytes, MANIFEST_ENTRY);
    let mut manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    edit(&mut manifest);
    let new_manifest = serde_json::to_vec(&manifest).unwrap();
    let geometry = read_entry(bytes, GEOMETRY_ENTRY);
    zip_bytes(&[(MANIFEST_ENTRY, &new_manifest), (GEOMETRY_ENTRY, &geometry)])
}

fn rewrite_entities(bytes: &[u8], edit: impl FnOnce(&mut Vec<EntityData>)) -> Vec<u8> {
    let manifest = read_entry(bytes, MANIFEST_ENTRY);
    let geometry = read_entry(bytes, GEOMETRY_ENTRY);
    let mut payload: GeometryPayload = postcard::from_bytes(&geometry).unwrap();
    edit(&mut payload.entities);
    let new_geometry = postcard::to_allocvec(&payload).unwrap();
    let mut manifest_value: Value = serde_json::from_slice(&manifest).unwrap();
    manifest_value["geometry"]["count"] = json!(payload.entities.len());
    let new_manifest = serde_json::to_vec(&manifest_value).unwrap();
    zip_bytes(&[
        (MANIFEST_ENTRY, &new_manifest),
        (GEOMETRY_ENTRY, &new_geometry),
    ])
}

#[test]
fn archive_layout_is_zip_with_manifest_and_binary_geometry() {
    let doc = sample_doc();
    let bytes = save_to_bytes(&doc).unwrap();

    let names = entry_names(&bytes);
    assert_eq!(
        names,
        vec![MANIFEST_ENTRY.to_string(), GEOMETRY_ENTRY.to_string()]
    );

    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(manifest["format_version"], json!(CURRENT_FORMAT_VERSION));
    assert_eq!(manifest["app"]["name"], json!("RustCAD"));
    assert_eq!(manifest["geometry"]["file"], json!(GEOMETRY_ENTRY));
    assert_eq!(manifest["geometry"]["encoding"], json!("postcard"));
    assert_eq!(manifest["geometry"]["count"], json!(4));
    assert_eq!(manifest["document"]["layers"].as_array().unwrap().len(), 3);

    // 几何载荷是 postcard 二进制，不是 JSON 文本
    let payload = read_entry(&bytes, GEOMETRY_ENTRY);
    assert!(!payload.is_empty());
    assert!(serde_json::from_slice::<Value>(&payload).is_err());
    let decoded: GeometryPayload = postcard::from_bytes(&payload).unwrap();
    assert_eq!(decoded.entities.len(), 4);
    assert!(decoded.blocks.is_empty());
}

#[test]
fn save_and_load_roundtrip_bytes() {
    let doc = sample_doc();
    let bytes = save_to_bytes(&doc).unwrap();
    let loaded = load_from_bytes(&bytes).unwrap();

    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.revision(), Revision::INITIAL);
    assert!(!loaded.can_undo());
    assert_eq!(loaded.entity_count(), 4);
    assert_eq!(loaded.layer_count(), 3);
    assert_eq!(loaded.spatial_index().len(), 4);

    // 再存一遍再读：幂等
    let bytes2 = save_to_bytes(&loaded).unwrap();
    let loaded2 = load_from_bytes(&bytes2).unwrap();
    assert_eq!(loaded2.to_project(), doc.to_project());
}

#[test]
fn save_and_load_through_writer_and_file() {
    let doc = sample_doc();

    let mut cursor = Cursor::new(Vec::new());
    save_to_writer(&doc, &mut cursor).unwrap();
    cursor.set_position(0);
    let loaded = load_from_reader(cursor).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());

    let path = std::env::temp_dir().join(format!(
        "rustcad-roundtrip-{}-{}.rcad",
        std::process::id(),
        Uuid::now_v7()
    ));
    save_to_file(&doc, &path).unwrap();
    let loaded = load_from_file(&path).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn saved_file_excludes_deleted_entities_and_undo_history() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let keep = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 1.0, 0.0), default))
        .unwrap();
    let gone = doc
        .transact(|tx| tx.add_entity(line(5.0, 5.0, 6.0, 6.0), default))
        .unwrap();
    doc.transact(|tx| tx.remove_entity(gone)).unwrap();

    let bytes = save_to_bytes(&doc).unwrap();
    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(manifest["geometry"]["count"], json!(1));

    let loaded = load_from_bytes(&bytes).unwrap();
    let keep_uuid = doc.entity(keep).unwrap().persistent_id();
    assert!(loaded.entity_by_uuid(keep_uuid).is_some());
    assert!(!loaded.can_undo());
}

#[test]
fn load_rejects_corrupt_or_incompatible_archives() {
    // 非 zip
    assert!(matches!(
        load_from_bytes(b"definitely not a zip archive"),
        Err(IoError::Zip(_))
    ));

    // 缺少 manifest.json
    let bytes = zip_bytes(&[(GEOMETRY_ENTRY, b"x")]);
    match load_from_bytes(&bytes) {
        Err(IoError::MissingEntry(name)) => assert_eq!(name, MANIFEST_ENTRY),
        other => panic!("unexpected: {other:?}"),
    }

    // manifest JSON 损坏
    let bytes = zip_bytes(&[(MANIFEST_ENTRY, b"{ not json")]);
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::ManifestJson(_))
    ));

    let valid = save_to_bytes(&sample_doc()).unwrap();

    // 缺少几何载荷
    let manifest = read_entry(&valid, MANIFEST_ENTRY);
    let bytes = zip_bytes(&[(MANIFEST_ENTRY, &manifest)]);
    match load_from_bytes(&bytes) {
        Err(IoError::MissingEntry(name)) => assert_eq!(name, GEOMETRY_ENTRY),
        other => panic!("unexpected: {other:?}"),
    }

    // 缺少 format_version
    let bytes = rewrite_manifest(&valid, |m| {
        m.as_object_mut().unwrap().remove("format_version");
    });
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::ManifestMismatch(_))
    ));

    // 不支持的编码
    let bytes = rewrite_manifest(&valid, |m| {
        m["geometry"]["encoding"] = json!("json");
    });
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::ManifestMismatch(_))
    ));

    // 载荷不是合法 postcard 数据
    let bytes = zip_bytes(&[
        (MANIFEST_ENTRY, &manifest),
        (
            GEOMETRY_ENTRY,
            b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff",
        ),
    ]);
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::GeometryCodec(_))
    ));
}

#[test]
fn version_gate_and_migration_dispatch() {
    let valid = save_to_bytes(&sample_doc()).unwrap();

    // 高于当前支持的版本：拒绝
    let bytes = rewrite_manifest(&valid, |m| m["format_version"] = json!(99));
    match load_from_bytes(&bytes) {
        Err(IoError::UnsupportedVersion { found, supported }) => {
            assert_eq!(found, 99);
            assert_eq!(supported, CURRENT_FORMAT_VERSION);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 旧版本且没有登记迁移：报告缺少迁移步骤
    let bytes = rewrite_manifest(&valid, |m| m["format_version"] = json!(0));
    match load_from_bytes(&bytes) {
        Err(IoError::MissingMigration { from, to }) => {
            assert_eq!(from, 0);
            assert_eq!(to, 1);
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn manifest_payload_consistency_is_checked() {
    let valid = save_to_bytes(&sample_doc()).unwrap();

    // count 与实际载荷不符
    let bytes = rewrite_manifest(&valid, |m| {
        let count = m["geometry"]["count"].as_u64().unwrap();
        m["geometry"]["count"] = json!(count + 1);
    });
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::ManifestMismatch(_))
    ));

    // geometry.file 指向不存在的条目
    let bytes = rewrite_manifest(&valid, |m| {
        m["geometry"]["file"] = json!("missing.bin");
    });
    match load_from_bytes(&bytes) {
        Err(IoError::MissingEntry(name)) => assert_eq!(name, "missing.bin"),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn document_validation_errors_propagate_from_load() {
    let valid = save_to_bytes(&sample_doc()).unwrap();

    // 默认图层指向不存在的 UUID
    let ghost = Uuid::now_v7();
    let bytes = rewrite_manifest(&valid, |m| {
        m["document"]["default_layer"] = json!(ghost.to_string());
    });
    match load_from_bytes(&bytes) {
        Err(IoError::Document(DocumentError::MissingDefaultLayer(id))) => assert_eq!(id, ghost),
        other => panic!("unexpected: {other:?}"),
    }

    // 实体引用不存在的图层
    let ghost_layer = Uuid::now_v7();
    let bytes = rewrite_entities(&valid, |entities| {
        entities[0].layer = ghost_layer;
    });
    match load_from_bytes(&bytes) {
        Err(IoError::Document(DocumentError::UnknownLayer(id))) => assert_eq!(id, ghost_layer),
        other => panic!("unexpected: {other:?}"),
    }

    // 没有图层
    let bytes = rewrite_manifest(&valid, |m| {
        m["document"]["layers"] = json!([]);
    });
    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::Document(DocumentError::NoLayers))
    ));
}

#[test]
fn corrupt_geometry_data_cannot_smuggle_invalid_circle() {
    // 手工构造 postcard 载荷：一个 Circle 记录，半径 -1（违反构造不变量）。
    // 直接编码 EntityData 走 serde 会经过校验，因此这里逐字节拼接 postcard 格式：
    // Vec 长度 1；Uuid 16 字节；Uuid 16 字节；Geometry 枚举变体 1(Circle)；
    // Circle 字段 center.x f64、center.y f64、radius f64。
    let layer = Uuid::now_v7();
    let entity = Uuid::now_v7();
    let mut payload = Vec::new();
    payload.push(1u8); // Vec 长度 = 1
    payload.extend_from_slice(entity.as_bytes());
    payload.extend_from_slice(layer.as_bytes());
    payload.push(1u8); // Geometry::Circle 变体索引
    payload.extend_from_slice(&1.0f64.to_le_bytes());
    payload.extend_from_slice(&2.0f64.to_le_bytes());
    payload.extend_from_slice(&(-1.0f64).to_le_bytes());

    let manifest = json!({
        "format_version": 1,
        "app": { "name": "RustCAD", "version": "0.5.0" },
        "document": {
            "default_layer": layer.to_string(),
            "layers": [{ "id": layer.to_string(), "name": "0", "color": {"r":255,"g":255,"b":255}, "visible": true, "locked": false }]
        },
        "geometry": { "file": GEOMETRY_ENTRY, "encoding": "postcard", "count": 1 }
    });
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
    let bytes = zip_bytes(&[
        (MANIFEST_ENTRY, &manifest_bytes),
        (GEOMETRY_ENTRY, &payload),
    ]);

    assert!(matches!(
        load_from_bytes(&bytes),
        Err(IoError::GeometryCodec(_))
    ));
}

#[test]
fn zip_file_not_found_maps_to_missing_entry_not_zip_error() {
    // 直接确认 by_name 的错误分类与我们的转换一致
    let bytes = zip_bytes(&[(MANIFEST_ENTRY, b"{}")]);
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert!(matches!(
        archive.by_name("nope"),
        Err(ZipError::FileNotFound)
    ));
}

#[test]
fn styles_and_entity_overrides_roundtrip() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let (walls, a, b) = doc
        .transact(|tx| {
            let walls = tx.add_layer("Walls", Color::rgb(210, 80, 70))?;
            tx.set_layer_linetype(walls, LineType::DashDot)?;
            tx.set_layer_lineweight(walls, 1.0)?;
            let a = tx.add_entity(line(0.0, 0.0, 10.0, 0.0), walls)?;
            let b = tx.add_entity(line(0.0, 5.0, 10.0, 5.0), default)?;
            tx.set_entity_color(a, Some(Color::rgb(10, 220, 40)))?;
            tx.set_entity_linetype(a, Some(LineType::Dotted))?;
            tx.set_entity_lineweight(a, Some(1.4))?;
            Ok((walls, a, b))
        })
        .unwrap();
    let _ = (walls, b);

    let bytes = save_to_bytes(&doc).unwrap();
    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(manifest["format_version"], json!(CURRENT_FORMAT_VERSION));
    let layers = manifest["document"]["layers"].as_array().unwrap();
    let walls_json = layers.iter().find(|l| l["name"] == "Walls").unwrap();
    assert_eq!(walls_json["linetype"], json!("DashDot"));
    assert_eq!(walls_json["lineweight"], json!(1.0));
    let styles = manifest["document"]["entity_styles"].as_array().unwrap();
    assert_eq!(styles.len(), 1);
    assert_eq!(styles[0]["linetype"], json!("Dotted"));

    let loaded = load_from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    let loaded_a = loaded
        .entity_by_uuid(doc.entity(a).unwrap().persistent_id())
        .unwrap();
    let style = loaded.resolved_style(loaded_a).unwrap();
    assert_eq!(style.color, Color::rgb(10, 220, 40));
    assert_eq!(style.linetype, LineType::Dotted);
    assert_eq!(style.lineweight, 1.4);
}

#[test]
fn legacy_v1_archive_is_migrated_to_current_version() {
    // 构造一份 v1 归档：去掉 v2 新增字段、版本号改回 1
    let doc = sample_doc();
    let bytes = save_to_bytes(&doc).unwrap();
    let manifest_bytes = read_entry(&bytes, MANIFEST_ENTRY);
    let mut manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    manifest["format_version"] = json!(1);
    manifest["app"]["version"] = json!("0.5.0");
    manifest["document"]
        .as_object_mut()
        .unwrap()
        .remove("entity_styles");
    for layer in manifest["document"]["layers"].as_array_mut().unwrap() {
        layer.as_object_mut().unwrap().remove("linetype");
        layer.as_object_mut().unwrap().remove("lineweight");
        layer.as_object_mut().unwrap().remove("transparency");
    }
    let v1_manifest = serde_json::to_vec_pretty(&manifest).unwrap();
    let payload: GeometryPayload =
        postcard::from_bytes(&read_entry(&bytes, GEOMETRY_ENTRY)).unwrap();
    let geometry = postcard::to_allocvec(&payload.entities).unwrap();
    let v1_archive = zip_bytes(&[(MANIFEST_ENTRY, &v1_manifest), (GEOMETRY_ENTRY, &geometry)]);

    let loaded = load_from_bytes(&v1_archive).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    for (_, layer) in loaded.layers() {
        assert_eq!(layer.linetype(), LineType::Continuous);
        assert_eq!(layer.lineweight(), DEFAULT_LINE_WEIGHT);
    }
    // 重新保存后 manifest 已是 v2 规范格式
    let v2_bytes = save_to_bytes(&loaded).unwrap();
    let v2_manifest: Value =
        serde_json::from_slice(&read_entry(&v2_bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(v2_manifest["format_version"], json!(CURRENT_FORMAT_VERSION));
    assert!(v2_manifest["document"]["entity_styles"].is_array());
    assert!(
        v2_manifest["document"]["layers"][0]
            .get("linetype")
            .is_some()
    );
}

#[test]
fn blocks_and_transparency_roundtrip() {
    use cad_core::{BlockComponent, BlockRef, EntityStyle, Transform2};
    let mut doc = Document::new();
    let insert_id = doc
        .transact(|tx| {
            let walls = tx.add_layer("Walls", Color::rgb(200, 100, 50))?;
            tx.set_layer_transparency(walls, 0.4)?;
            let src = tx.add_entity(line(0.0, 0.0, 10.0, 0.0), walls)?;
            tx.set_entity_style(
                src,
                EntityStyle {
                    color: Some(Color::rgb(10, 20, 30)),
                    linetype: Some(LineType::Dashed),
                    lineweight: Some(1.0),
                    transparency: Some(0.2),
                },
            )?;
            let block_uuid = tx.add_block_definition(
                "Unit",
                pt(0.0, 0.0),
                vec![BlockComponent {
                    layer_name: "Walls".to_string(),
                    style: EntityStyle::BY_LAYER,
                    geometry: line(0.0, 0.0, 10.0, 0.0),
                }],
            )?;
            tx.remove_entity(src)?;
            let insert = tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(pt(50.0, 0.0) - pt(0.0, 0.0)),
                    attributes: Vec::new(),
                }),
                walls,
            )?;
            Ok(insert)
        })
        .unwrap();

    let bytes = save_to_bytes(&doc).unwrap();
    let loaded = load_from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.block_count(), 1);
    let walls = loaded.layer_by_name("Walls").unwrap();
    assert!((loaded.layer(walls).unwrap().transparency() - 0.4).abs() < 1e-6);
    let loaded_insert = loaded
        .entity_by_uuid(doc.entity(insert_id).unwrap().persistent_id())
        .unwrap();
    let flattened = loaded.flatten_geometry(loaded.entity(loaded_insert).unwrap().geometry());
    assert_eq!(flattened.len(), 1);
    match &flattened[0] {
        Geometry::Line(seg) => assert!((seg.start.x - 50.0).abs() < 1e-9),
        other => panic!("unexpected geometry: {other:?}"),
    }
}

#[test]
fn point_units_named_views_and_layer_states_roundtrip() {
    use cad_core::{LengthUnit, UnitSettings};
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(Geometry::Point(pt(12.5, -3.5)), default)?;
        tx.set_units(UnitSettings {
            unit: LengthUnit::Meter,
            decimals: 4,
        })?;
        tx.save_named_view("首页", pt(1.0, 2.0), 1.25)?;
        tx.save_layer_state("标准")?;
        Ok(())
    })
    .unwrap();
    let bytes = save_to_bytes(&doc).unwrap();
    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(manifest["format_version"], json!(CURRENT_FORMAT_VERSION));
    assert_eq!(manifest["document"]["units"]["unit"], json!("meter"));
    assert_eq!(manifest["document"]["units"]["decimals"], json!(4));
    assert_eq!(
        manifest["document"]["named_views"][0]["name"],
        json!("首页")
    );
    assert_eq!(
        manifest["document"]["layer_states"][0]["name"],
        json!("标准")
    );

    let loaded = load_from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.units().unit, LengthUnit::Meter);
    assert_eq!(loaded.units().decimals, 4);
    assert_eq!(loaded.named_views().len(), 1);
    assert_eq!(loaded.layer_states().len(), 1);
    assert!(
        loaded
            .entities()
            .any(|(_, entity)| *entity.geometry() == Geometry::Point(pt(12.5, -3.5)))
    );
}

#[test]
fn markups_styles_and_new_geometry_roundtrip() {
    use cad_core::{Ellipse, Leader, LeaderStyle, Spline, TableStyle, TextStyle};
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Ellipse(
                Ellipse::new(pt(0.0, 0.0), 5.0, 2.0, 0.4)
                    .map_err(|_| DocumentError::InvalidAnnotation("invalid ellipse"))?,
            ),
            default,
        )?;
        tx.add_entity(
            Geometry::Spline(Spline::new(
                vec![pt(0.0, 0.0), pt(2.0, 3.0), pt(4.0, 0.0)],
                false,
            )),
            default,
        )?;
        tx.add_entity(
            Geometry::Leader(Leader::new(vec![pt(0.0, 0.0), pt(3.0, 2.0)], "说明", 2.0)),
            default,
        )?;
        tx.add_markup(pt(1.0, 1.0), "批注")?;
        tx.save_text_style(TextStyle {
            name: "T1".to_string(),
            font_family: String::new(),
            height: 5.0,
            width_factor: 1.0,
            oblique_angle: 0.0,
        })?;
        tx.set_current_text_style("T1")?;
        tx.save_leader_style(LeaderStyle {
            name: "L1".to_string(),
            arrow_size: 1.5,
            text_height: 2.0,
        })?;
        tx.save_table_style(TableStyle {
            name: "TB1".to_string(),
            row_height: 9.0,
            col_width: 25.0,
            text_height: 3.0,
        })?;
        Ok(())
    })
    .unwrap();
    let bytes = save_to_bytes(&doc).unwrap();
    let manifest: Value = serde_json::from_slice(&read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    assert_eq!(manifest["format_version"], json!(CURRENT_FORMAT_VERSION));
    assert_eq!(manifest["document"]["markups"][0]["text"], json!("批注"));
    let loaded = load_from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());
    assert_eq!(loaded.markups().len(), 1);
    assert_eq!(loaded.text_styles().len(), 2);
}

#[test]
fn save_and_load_io_errors_are_reported_without_panicking() {
    let doc = sample_doc();
    let dir = std::env::temp_dir().join(format!(
        "rustcad-io-errors-{}-{}",
        std::process::id(),
        Uuid::now_v7()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    // 目标目录不存在：写入失败返回 Io 错误
    let missing_dir = dir.join("no-such-dir").join("drawing.rcad");
    match save_to_file(&doc, &missing_dir) {
        Err(IoError::Io(_)) => {}
        other => panic!("unexpected: {other:?}"),
    }
    // 目标是目录：打开工程失败且不 panic
    // Windows 在 File::open 阶段返回 Io 错误；Linux 打开目录成功后在 zip 解析阶段返回 Zip(Io(IsADirectory))
    match load_from_file(&dir) {
        Err(IoError::Io(_)) | Err(IoError::Zip(ZipError::Io(_))) => {}
        other => panic!("unexpected: {other:?}"),
    }
    // 不存在的文件：返回 Io 错误而不是 panic
    assert!(matches!(
        load_from_file(dir.join("missing.rcad")),
        Err(IoError::Io(_))
    ));
    // 快照后台保存接口同样报告写入错误
    let project = doc.to_project();
    assert!(matches!(
        cad_io::save_project_to_file(&project, &missing_dir),
        Err(IoError::Io(_))
    ));
    assert!(matches!(
        cad_io::save_to_file(&doc, &dir),
        Err(IoError::Io(_))
    ));
    let saved = dir.join("snapshot.rcad");
    cad_io::save_project_to_file(&project, &saved).unwrap();
    let loaded = load_from_file(&saved).unwrap();
    assert_eq!(loaded.to_project(), project);
    let _ = std::fs::remove_dir_all(&dir);
}
