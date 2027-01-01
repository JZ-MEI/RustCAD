//! 管理随 RustCAD 自动启动/停止的 `cad-mcp` 子进程。
//!
//! 架构约束（`ARCHITECTURE.md`）：GUI 进程不内嵌 tokio / MCP Server；
//! 因此 MCP 服务仍运行在独立可执行程序 `cad-mcp` 中，由 RustCAD 作为子进程
//! 拉起并在退出时结束，用户只需打开 RustCAD 一个程序。
//!
//! 子进程通过 `--parent-pid` 感知父进程退出（GUI 崩溃时也会自动关闭）。

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// 由 RustCAD 托管的一个 `cad-mcp` 子进程。
pub(crate) struct ManagedMcp {
    child: Child,
    pub port: u16,
    pub token: String,
    pub log_path: PathBuf,
}

impl ManagedMcp {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 子进程已退出时返回退出状态描述；仍在运行时返回 `None`。
    pub fn exited(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(match status.code() {
                Some(code) => format!("退出码 {code}"),
                None => status.to_string(),
            }),
            Err(error) => Some(format!("无法查询子进程状态：{error}")),
        }
    }

    /// 结束子进程并等待回收。
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ManagedMcp {
    fn drop(&mut self) {
        self.stop();
    }
}

fn data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("RustCAD");
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .map(|home| PathBuf::from(home).join(".rustcad"))
        .unwrap_or_else(std::env::temp_dir)
}

/// 子进程日志路径（每次启动覆盖写入）。
pub(crate) fn log_path() -> PathBuf {
    data_dir().join("cad-mcp.log")
}

pub(crate) fn mcp_exe_name() -> &'static str {
    if cfg!(windows) {
        "cad-mcp.exe"
    } else {
        "cad-mcp"
    }
}

/// 查找 `cad-mcp` 可执行文件：优先环境变量 `RUSTCAD_MCP_EXE`，其次当前程序同目录。
pub(crate) fn find_mcp_exe() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("RUSTCAD_MCP_EXE") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
    }
    let current = std::env::current_exe().ok()?;
    let dir = current.parent()?;
    let beside = dir.join(mcp_exe_name());
    if beside.is_file() {
        return Some(beside);
    }
    // 开发环境：若从 target/debug/deps 之类目录启动，尝试上一级目录
    if let Some(parent) = dir.parent() {
        let candidate = parent.join(mcp_exe_name());
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 启动一个受管的 `cad-mcp` 子进程（隐藏控制台窗口，stderr 写入日志文件）。
///
/// `bridge` 为 GUI 本地桥接的 `(端口, 一次性令牌)`；传入后 cad-mcp 会把工具调用
/// 实时转发到当前 RustCAD 窗口，而不是操作自己的内存文档。
pub(crate) fn start(
    port: u16,
    token: &str,
    bridge: Option<(u16, &str)>,
) -> Result<ManagedMcp, String> {
    let exe = find_mcp_exe().ok_or_else(|| {
        format!(
            "未找到 cad-mcp 可执行文件（应位于 RustCAD 同目录：{}）；开发环境请先运行 cargo build -p cad-mcp",
            mcp_exe_name()
        )
    })?;
    let log_path = log_path();
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
        .map_err(|error| format!("无法创建 MCP 日志文件 {}：{error}", log_path.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|error| format!("无法重定向 MCP 日志：{error}"))?;

    let mut command = Command::new(&exe);
    // 凭据通过继承的标准输入管道传递，避免出现在进程命令行参数中。
    command
        .arg("--port")
        .arg(port.to_string())
        .arg("--secrets-stdin")
        .arg("--parent-pid")
        .arg(std::process::id().to_string());
    if let Some((bridge_port, _)) = bridge {
        command.arg("--bridge-port").arg(bridge_port.to_string());
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log_err));
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("启动 cad-mcp 失败（{}）：{error}", exe.display()))?;
    let mut secrets = serde_json::Map::new();
    secrets.insert(
        "token".to_string(),
        serde_json::Value::String(token.to_string()),
    );
    if let Some((_, bridge_token)) = bridge {
        secrets.insert(
            "bridge_token".to_string(),
            serde_json::Value::String(bridge_token.to_string()),
        );
    }
    let payload = serde_json::Value::Object(secrets).to_string();
    let write_result = if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{payload}")
            .and_then(|_| stdin.flush())
            .map_err(|error| format!("无法向 cad-mcp 传递凭据：{error}"))
    } else {
        Err("cad-mcp 标准输入管道不可用".to_string())
    };
    if let Err(error) = write_result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    tracing::info!(
        "已启动 cad-mcp 子进程：PID {}，端口 {}，日志 {}",
        child.id(),
        port,
        log_path.display()
    );
    Ok(ManagedMcp {
        child,
        port,
        token: token.to_string(),
        log_path,
    })
}

/// 读取日志尾部并去除 ANSI 控制序列，用于展示启动失败原因。
pub(crate) fn read_log_tail(path: &Path, max_bytes: u64) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buffer = Vec::new();
    if file.read_to_end(&mut buffer).is_err() {
        return String::new();
    }
    let raw = String::from_utf8_lossy(&buffer);
    let clean = strip_ansi(&raw);
    let lines: Vec<&str> = clean
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = if lines.len() > 4 {
        lines[lines.len() - 4..].join(" | ")
    } else {
        lines.join(" | ")
    };
    truncate_chars(&tail, 360)
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut result: String = text.chars().take(max_chars).collect();
    result.push('…');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_sequences() {
        let input = "\u{1b}[2m2026-12-26T09:07:23Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m 已启动\n";
        assert_eq!(strip_ansi(input), "2026-12-26T09:07:23Z  INFO 已启动\n");
    }

    #[test]
    fn reads_only_tail_of_log() {
        let dir = std::env::temp_dir().join(format!("cad-mcp-service-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("test.log");
        let mut text = String::new();
        for index in 0..50 {
            text.push_str(&format!("line-{index}\n"));
        }
        text.push_str("\u{1b}[31mERROR\u{1b}[0m 无法监听 127.0.0.1:47921\n");
        std::fs::write(&path, text).unwrap();
        let tail = read_log_tail(&path, 256);
        assert!(tail.contains("无法监听 127.0.0.1:47921"), "{tail}");
        assert!(!tail.contains('\u{1b}'));
        assert!(!tail.contains("line-0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_log_returns_empty() {
        assert!(read_log_tail(Path::new("Z:/nonexistent/cad-mcp.log"), 1024).is_empty());
    }
}
