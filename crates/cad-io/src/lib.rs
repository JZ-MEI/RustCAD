//! cad-io：原生工程格式（zip 容器 + `manifest.json` + postcard 二进制几何）与格式迁移框架。
//!
//! 约束见根目录 `ARCHITECTURE.md`：`serde_json` 仅用于 manifest / 元数据，
//! 几何数据以二进制存放在 `geometry.bin`；格式带版本号并支持逐级迁移。
//!
//! DXF 导入导出将在 0.7.0 加入本 crate。

mod dxf_io;
mod dxf_raw;
mod error;
mod manifest;
mod migration;
mod native;

pub use dxf_io::{
    DXF_IMPORT_MAX_BYTES, DxfExport, DxfExportOptions, DxfHandleMap, DxfImport, XrefPathMode,
    aci_to_rgb, export_dxf_file, export_dxf_file_with_options, export_dxf_string,
    export_dxf_string_with_options, import_dxf_bytes, import_dxf_file, import_dxf_str, rgb_to_aci,
};
pub use error::IoError;
pub use manifest::{
    APP_NAME, AppInfo, CURRENT_FORMAT_VERSION, DocumentManifest, GEOMETRY_ENCODING, GEOMETRY_ENTRY,
    GeometryInfo, GeometryPayload, MANIFEST_ENTRY, MAX_GEOMETRY_BYTES, MAX_MANIFEST_BYTES,
    MIN_SUPPORTED_FORMAT_VERSION, Manifest,
};
pub use migration::{MigrationFn, RawProject, default_migrations, migrate};
pub use native::{
    load_from_bytes, load_from_file, load_from_reader, save_project_to_file,
    save_project_to_writer, save_to_bytes, save_to_file, save_to_writer,
};
