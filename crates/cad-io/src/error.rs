use cad_core::DocumentError;
use thiserror::Error;

/// cad-io 错误：原生工程文件读写、格式迁移、DXF（0.7.0 起）。
#[derive(Debug, Error)]
pub enum IoError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("invalid manifest json: {0}")]
    ManifestJson(#[from] serde_json::Error),
    #[error("archive entry missing: {0}")]
    MissingEntry(String),
    #[error("invalid geometry payload: {0}")]
    GeometryCodec(String),
    #[error("manifest and payload mismatch: {0}")]
    ManifestMismatch(String),
    #[error("unsupported project format version {found} (supported up to {supported})")]
    UnsupportedVersion { found: u32, supported: u32 },
    #[error("no migration available from format version {from} to {to}")]
    MissingMigration { from: u32, to: u32 },
    #[error("migration from version {from} produced version {produced}, expected {expected}")]
    MigrationVersionMismatch {
        from: u32,
        produced: u32,
        expected: u32,
    },
    #[error("invalid document: {0}")]
    Document(#[from] DocumentError),
    #[error("dxf error: {0}")]
    Dxf(String),
}
