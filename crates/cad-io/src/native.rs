//! 原生工程文件（`.rcad`）读写：zip 容器 + `manifest.json` + postcard 二进制几何。

use crate::error::IoError;
use crate::manifest::{
    APP_NAME, AppInfo, CURRENT_FORMAT_VERSION, DocumentManifest, GEOMETRY_ENCODING, GEOMETRY_ENTRY,
    GeometryInfo, GeometryPayload, MANIFEST_ENTRY, Manifest,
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

/// 把文档保存到任意可写可定位的流（如 `File`、`Cursor<Vec<u8>>`）。
pub fn save_to_writer<W: Write + Seek>(doc: &Document, writer: W) -> Result<(), IoError> {
    let _span = tracing::debug_span!("project_save").entered();
    let project = doc.to_project();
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
            layers: project.layers,
            entity_styles: project.entity_styles,
            units: project.units,
            named_views: project.named_views,
            layer_states: project.layer_states,
            markups: project.markups,
            text_styles: project.text_styles,
            current_text_style: project.current_text_style,
            leader_styles: project.leader_styles,
            current_leader_style: project.current_leader_style,
            table_styles: project.table_styles,
            current_table_style: project.current_table_style,
            layouts: project.layouts,
            current_layout: project.current_layout,
            sheets: project.sheets,
            sheet_set_title: project.sheet_set_title,
            xrefs: project.xrefs,
            constraints: project.constraints,
            parameters: project.parameters,
            block_definition_attributes: project.block_definition_attributes,
            block_ref_attributes: project.block_ref_attributes,
            dimension_associations: project.dimension_associations,
            dimension_styles: project.dimension_styles,
            current_dimension_style: project.current_dimension_style,
            pdf_underlay_pages: project.pdf_underlay_pages,
            hatch_patterns: project.hatch_patterns,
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
        revision = doc.revision().value(),
        entities = project.entities.len(),
        layers = manifest.document.layers.len(),
        manifest_bytes = manifest_json.len(),
        payload_bytes = payload.len(),
        "project saved"
    );
    Ok(())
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

    let manifest_bytes = read_entry_required(&mut archive, MANIFEST_ENTRY)?;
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
    let geometry_bytes = read_entry_required(&mut archive, &geometry_entry)?;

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
) -> Result<Vec<u8>, IoError> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Err(IoError::MissingEntry(name.to_string())),
        Err(error) => return Err(error.into()),
    };
    let mut buffer = Vec::new();
    entry.read_to_end(&mut buffer)?;
    Ok(buffer)
}
