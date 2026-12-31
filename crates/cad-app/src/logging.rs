//! 应用日志与崩溃诊断：滚动日志文件 + panic hook。
//!
//! 日志默认写入 `%APPDATA%/RustCAD/logs/rustcad.log`（Linux/macOS：`~/.rustcad/logs/rustcad.log`），
//! 启动时若超过 4 MiB 会轮转为 `rustcad.log.1`；终端运行时同时输出到 stderr。
//! Windows Release 使用 `windows_subsystem = "windows"` 没有控制台，文件日志是主要诊断来源。

use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;

const LOG_FILE_NAME: &str = "rustcad.log";
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// 日志目录：设置目录下的 `logs/`。
pub(crate) fn log_dir() -> PathBuf {
    crate::settings::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("logs")
}

pub(crate) fn log_file_path() -> PathBuf {
    log_dir().join(LOG_FILE_NAME)
}

/// 若日志文件超过 `max_bytes`，轮转到 `.1`（覆盖旧备份）。
pub(crate) fn rotate_if_needed(path: &Path, max_bytes: u64) -> io::Result<bool> {
    let Ok(metadata) = fs::metadata(path) else {
        return Ok(false);
    };
    if metadata.len() <= max_bytes {
        return Ok(false);
    }
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".1");
    let backup = PathBuf::from(backup);
    if backup.exists() {
        let _ = fs::remove_file(&backup);
    }
    fs::rename(path, &backup)?;
    Ok(true)
}

#[derive(Clone)]
struct LogMakeWriter {
    file: Arc<Mutex<File>>,
    stderr: bool,
}

struct LogStream {
    file: Arc<Mutex<File>>,
    stderr: bool,
}

impl Write for LogStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(buf);
            let _ = file.flush();
        }
        if self.stderr {
            let _ = io::stderr().write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
        if self.stderr {
            let _ = io::stderr().flush();
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogMakeWriter {
    type Writer = LogStream;

    fn make_writer(&'a self) -> Self::Writer {
        LogStream {
            file: self.file.clone(),
            stderr: self.stderr,
        }
    }
}

fn env_filter() -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        // 默认屏蔽 wgpu Vulkan 驱动 / fontdb 扫描系统字体时的第三方噪声日志；
        // 如需排查图形或字体问题，可用 RUST_LOG=wgpu_hal=warn,fontdb=warn 覆盖。
        EnvFilter::new(
            "warn,cad_app=info,cad_io=info,cad_render=info,cad_core=info,\
wgpu_hal=error,wgpu_core=error,fontdb=error",
        )
    })
}

/// 初始化 tracing：优先写日志文件（并视情况写 stderr）；失败时退回仅 stderr。
/// 返回实际使用的日志文件路径。
pub(crate) fn init() -> Option<PathBuf> {
    let stderr = io::stderr().is_terminal() || std::env::var_os("RUST_LOG").is_some();
    let dir = log_dir();
    let path = dir.join(LOG_FILE_NAME);
    let file = (|| -> io::Result<File> {
        fs::create_dir_all(&dir)?;
        let _ = rotate_if_needed(&path, MAX_LOG_BYTES);
        OpenOptions::new().create(true).append(true).open(&path)
    })();
    match file {
        Ok(file) => {
            let writer = LogMakeWriter {
                file: Arc::new(Mutex::new(file)),
                stderr,
            };
            let result = tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_ansi(false)
                .with_writer(writer)
                .try_init();
            if result.is_err() {
                return None;
            }
            Some(path)
        }
        Err(error) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(env_filter())
                .with_writer(io::stderr)
                .try_init();
            eprintln!("警告：无法创建日志目录（{}）：{error}", dir.display());
            None
        }
    }
}

fn format_panic_report(info: &std::panic::PanicHookInfo<'_>) -> String {
    let location = info
        .location()
        .map(|location| {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        })
        .unwrap_or_else(|| "<unknown>".to_string());
    let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_string()
    };
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("<unnamed>");
    format!(
        "\n==== RustCAD panic ====\nversion: {}\nos: {} / {}\nthread: {thread_name}\nlocation: {location}\npayload: {payload}\nbacktrace:\n{}\n========================\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::backtrace::Backtrace::force_capture()
    )
}

/// 安装 panic hook：把崩溃位置、线程、payload 与 backtrace 追加写入日志文件。
pub(crate) fn install_panic_hook(log_path: Option<PathBuf>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = format_panic_report(info);
        let path = log_path.clone().unwrap_or_else(log_file_path);
        let wrote = (|| -> io::Result<()> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
            file.write_all(report.as_bytes())?;
            file.flush()
        })()
        .is_ok();
        if !wrote {
            let _ = io::stderr().write_all(report.as_bytes());
        }
        if io::stderr().is_terminal() {
            previous(info);
        }
    }));
}

/// 在系统文件管理器中打开日志目录（用于设置界面的诊断入口）。
pub(crate) fn open_log_dir() -> Result<(), String> {
    let dir = log_dir();
    fs::create_dir_all(&dir).map_err(|error| format!("无法创建日志目录：{error}"))?;
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("explorer");
        command.arg(&dir);
        command
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(&dir);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(&dir);
        command
    };
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        return Err(format!(
            "当前平台无法自动打开目录，请手动前往：{}",
            dir.display()
        ));
    }
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开日志目录（{}）：{error}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_renames_oversized_log() {
        let dir = std::env::temp_dir().join(format!(
            "rustcad-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("rustcad.log");
        fs::write(&log, b"0123456789").unwrap();
        assert!(!rotate_if_needed(&log, 100).unwrap());
        assert!(log.exists());
        assert!(rotate_if_needed(&log, 4).unwrap());
        assert!(!log.exists());
        assert_eq!(fs::read(dir.join("rustcad.log.1")).unwrap(), b"0123456789");
        fs::write(&log, b"new").unwrap();
        assert!(rotate_if_needed(&log, 1).unwrap());
        assert_eq!(fs::read(dir.join("rustcad.log.1")).unwrap(), b"new");
        let _ = fs::remove_dir_all(&dir);
    }
}
