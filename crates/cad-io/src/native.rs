//! 原生工程文件（`.rcad`）读写：zip 容器 + `manifest.json` + postcard 二进制几何。

use crate::error::IoError;
use crate::manifest::{
    APP_NAME, AppInfo, CURRENT_FORMAT_VERSION, DocumentManifest, GEOMETRY_ENCODING, GEOMETRY_ENTRY,
    GeometryInfo, GeometryPayload, MANIFEST_ENTRY, MAX_GEOMETRY_BYTES, MAX_MANIFEST_BYTES,
    Manifest,
};
use crate::migration::{RawProject, default_migrations, migrate};
use cad_core::{Document, ProjectData};
use serde_json::Value;
use std::io::{Cursor, Read, Seek, Write};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn file_options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)
}

/// 把脱敏快照（[`ProjectData`]）保存到任意可写可定位的流。
/// 供后台线程在持有文档快照时执行序列化/压缩，避免阻塞 GUI 主线程。
pub fn save_project_to_writer<W: Write + Seek>(
    project: &cad_core::ProjectData,
    writer: W,
) -> Result<(), IoError> {
    let _span = tracing::debug_span!("project_save").entered();
    let geometry_payload = GeometryPayload {
        entities: project.entities.clone(),
        blocks: project.blocks.clone(),
    };
    let payload = postcard::to_allocvec(&geometry_payload)
        .map_err(|error| IoError::GeometryCodec(error.to_string()))?;

    let manifest = Manifest {
        format_version: CURRENT_FORMAT_VERSION,
        app: AppInfo {
            name: APP_NAME.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        document: DocumentManifest {
            default_layer: project.default_layer,
            layers: project.layers.clone(),
            entity_styles: project.entity_styles.clone(),
            units: project.units,
            named_views: project.named_views.clone(),
            layer_states: project.layer_states.clone(),
            markups: project.markups.clone(),
            text_styles: project.text_styles.clone(),
            current_text_style: project.current_text_style.clone(),
            leader_styles: project.leader_styles.clone(),
            current_leader_style: project.current_leader_style.clone(),
            table_styles: project.table_styles.clone(),
            current_table_style: project.current_table_style.clone(),
            layouts: project.layouts.clone(),
            current_layout: project.current_layout.clone(),
            sheets: project.sheets.clone(),
            sheet_set_title: project.sheet_set_title.clone(),
            xrefs: project.xrefs.clone(),
            constraints: project.constraints.clone(),
            parameters: project.parameters.clone(),
            block_definition_attributes: project.block_definition_attributes.clone(),
            block_ref_attributes: project.block_ref_attributes.clone(),
            dimension_associations: project.dimension_associations.clone(),
            dimension_styles: project.dimension_styles.clone(),
            current_dimension_style: project.current_dimension_style.clone(),
            pdf_underlay_pages: project.pdf_underlay_pages.clone(),
            hatch_patterns: project.hatch_patterns.clone(),
        },
        geometry: GeometryInfo {
            file: GEOMETRY_ENTRY.to_string(),
            encoding: GEOMETRY_ENCODING.to_string(),
            count: project.entities.len(),
        },
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;

    let mut zip = ZipWriter::new(writer);
    zip.start_file(MANIFEST_ENTRY, file_options())?;
    zip.write_all(&manifest_json)?;
    zip.start_file(GEOMETRY_ENTRY, file_options())?;
    zip.write_all(&payload)?;
    zip.finish()?;

    tracing::debug!(
        entities = project.entities.len(),
        layers = manifest.document.layers.len(),
        manifest_bytes = manifest_json.len(),
        payload_bytes = payload.len(),
        "project saved"
    );
    Ok(())
}

/// 把文档保存到任意可写可定位的流（如 `File`、`Cursor<Vec<u8>>`）。
pub fn save_to_writer<W: Write + Seek>(doc: &Document, writer: W) -> Result<(), IoError> {
    let project = doc.to_project();
    save_project_to_writer(&project, writer)
}

/// 把工程快照保存到文件（后台保存/自动保存使用）。
pub fn save_project_to_file(
    project: &cad_core::ProjectData,
    path: impl AsRef<std::path::Path>,
) -> Result<(), IoError> {
    let file = std::fs::File::create(path)?;
    save_project_to_writer(project, file)
}

/// 保存到内存，返回完整 `.rcad` 字节。
pub fn save_to_bytes(doc: &Document) -> Result<Vec<u8>, IoError> {
    let mut cursor = Cursor::new(Vec::new());
    save_to_writer(doc, &mut cursor)?;
    Ok(cursor.into_inner())
}

/// 保存到文件路径。
pub fn save_to_file(doc: &Document, path: impl AsRef<std::path::Path>) -> Result<(), IoError> {
    let file = std::fs::File::create(path)?;
    save_to_writer(doc, file)
}

/// 从任意可读可定位的流加载文档。
pub fn load_from_reader<R: Read + Seek>(reader: R) -> Result<Document, IoError> {
    let _span = tracing::debug_span!("project_load").entered();
    let mut archive = ZipArchive::new(reader)?;

    let manifest_bytes = read_entry_required(&mut archive, MANIFEST_ENTRY, MAX_MANIFEST_BYTES)?;
    let manifest_value: Value = serde_json::from_slice(&manifest_bytes)?;
    let format_version = manifest_value
        .get("format_version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| IoError::ManifestMismatch("missing or invalid format_version".into()))?;

    let geometry_entry = manifest_value
        .pointer("/geometry/file")
        .and_then(Value::as_str)
        .unwrap_or(GEOMETRY_ENTRY)
        .to_string();
    let geometry_bytes = read_entry_required(&mut archive, &geometry_entry, MAX_GEOMETRY_BYTES)?;

    let raw = RawProject {
        format_version,
        manifest: manifest_value,
        geometry: geometry_bytes,
    };
    let raw = migrate(raw, CURRENT_FORMAT_VERSION, &default_migrations())?;

    let manifest: Manifest = serde_json::from_value(raw.manifest)?;
    if manifest.format_version != CURRENT_FORMAT_VERSION {
        return Err(IoError::ManifestMismatch(format!(
            "manifest format_version {} does not match expected {}",
            manifest.format_version, CURRENT_FORMAT_VERSION
        )));
    }
    if manifest.geometry.encoding != GEOMETRY_ENCODING {
        return Err(IoError::ManifestMismatch(format!(
            "unsupported geometry encoding '{}'",
            manifest.geometry.encoding
        )));
    }
    if manifest.geometry.file != geometry_entry {
        return Err(IoError::ManifestMismatch(format!(
            "geometry entry '{}' does not match manifest '{}'",
            geometry_entry, manifest.geometry.file
        )));
    }

    let payload: GeometryPayload = postcard::from_bytes(&raw.geometry)
        .map_err(|error| IoError::GeometryCodec(error.to_string()))?;
    if payload.entities.len() != manifest.geometry.count {
        return Err(IoError::ManifestMismatch(format!(
            "geometry count mismatch: manifest says {}, payload has {}",
            manifest.geometry.count,
            payload.entities.len()
        )));
    }

    let project = ProjectData {
        default_layer: manifest.document.default_layer,
        layers: manifest.document.layers,
        entities: payload.entities,
        entity_styles: manifest.document.entity_styles,
        blocks: payload.blocks,
        units: manifest.document.units,
        named_views: manifest.document.named_views,
        layer_states: manifest.document.layer_states,
        markups: manifest.document.markups,
        text_styles: manifest.document.text_styles,
        current_text_style: manifest.document.current_text_style,
        leader_styles: manifest.document.leader_styles,
        current_leader_style: manifest.document.current_leader_style,
        table_styles: manifest.document.table_styles,
        current_table_style: manifest.document.current_table_style,
        layouts: manifest.document.layouts,
        current_layout: manifest.document.current_layout,
        sheets: manifest.document.sheets,
        sheet_set_title: manifest.document.sheet_set_title,
        xrefs: manifest.document.xrefs,
        constraints: manifest.document.constraints,
        parameters: manifest.document.parameters,
        block_definition_attributes: manifest.document.block_definition_attributes,
        block_ref_attributes: manifest.document.block_ref_attributes,
        dimension_associations: manifest.document.dimension_associations,
        dimension_styles: manifest.document.dimension_styles,
        current_dimension_style: manifest.document.current_dimension_style,
        pdf_underlay_pages: manifest.document.pdf_underlay_pages,
        hatch_patterns: manifest.document.hatch_patterns,
    };
    let doc = Document::from_project(project)?;

    tracing::debug!(
        format_version,
        entities = doc.entity_count(),
        layers = doc.layer_count(),
        "project loaded"
    );
    Ok(doc)
}

/// 从内存字节加载文档。
pub fn load_from_bytes(bytes: &[u8]) -> Result<Document, IoError> {
    load_from_reader(Cursor::new(bytes))
}

/// 从文件路径加载文档。
pub fn load_from_file(path: impl AsRef<std::path::Path>) -> Result<Document, IoError> {
    let file = std::fs::File::open(path)?;
    load_from_reader(file)
}

fn read_entry_required<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, IoError> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Err(IoError::MissingEntry(name.to_string())),
        Err(error) => return Err(error.into()),
    };
    if entry.size() > limit {
        return Err(IoError::LimitExceeded {
            entry: name.to_string(),
            limit,
        });
    }
    let mut buffer = Vec::with_capacity(entry.size().min(16 * 1024 * 1024) as usize);
    // 压缩头中的 size 可能不可信，读取时再按上限截断校验
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut buffer)?;
    if buffer.len() as u64 > limit {
        return Err(IoError::LimitExceeded {
            entry: name.to_string(),
            limit,
        });
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_size_limit_is_enforced() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            writer
                .start_file(MANIFEST_ENTRY, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"0123456789abcdef").unwrap();
            writer.finish().unwrap();
        }
        let bytes = cursor.into_inner();
        let mut archive = ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let err = read_entry_required(&mut archive, MANIFEST_ENTRY, 8).unwrap_err();
        assert!(matches!(
            err,
            IoError::LimitExceeded { ref entry, limit: 8 } if entry == MANIFEST_ENTRY
        ));
        let mut archive = ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let data = read_entry_required(&mut archive, MANIFEST_ENTRY, 64).unwrap();
        assert_eq!(data, b"0123456789abcdef");
    }
}
