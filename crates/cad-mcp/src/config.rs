//! `cad-mcp` 配置解析：命令行参数 > 环境变量 > `%APPDATA%/RustCAD/settings.ini` > 默认值。
//!
//! `cad-app` 的「全局设置 → MCP 服务」页会把 `mcp_port` / `mcp_token` 写入同一个
//! `settings.ini`，因此 GUI 中修改后重启 `cad-mcp` 即可生效；也支持命令行临时覆盖。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// 默认端口：高位冷门端口，避开常见开发服务与 Windows 动态端口区间（49152+）。
pub const DEFAULT_MCP_PORT: u16 = 47921;
pub const DEFAULT_MCP_HOST: &str = "127.0.0.1";
pub const DEFAULT_TRANSPORT: &str = "http";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOptions {
    pub port: Option<u16>,
    pub token: Option<String>,
    pub host: Option<String>,
    pub transport: Option<String>,
    /// 父进程 PID（由 RustCAD 图形界面传入，父进程退出后自动关闭服务）。
    pub parent_pid: Option<u32>,
    /// GUI 本地桥接端口（由 RustCAD 传入；设置后工具调用转发到 GUI 当前文档）。
    pub bridge_port: Option<u16>,
    /// GUI 本地桥接一次性令牌。
    pub bridge_token: Option<String>,
    pub help: bool,
    pub version: bool,
}

/// 由 RustCAD 传入的本地桥接目标（工具调用实时作用于 GUI 文档）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConfig {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConfig {
    pub host: String,
    pub port: u16,
    pub token: String,
    /// Token 来源说明（用于启动日志）。
    pub token_source: String,
    /// 本次启动是否自动生成了 Token 并写回 settings.ini。
    pub generated_token: bool,
    /// 父进程 PID；`Some` 时定期检查父进程存活并随之退出。
    pub parent_pid: Option<u32>,
    /// GUI 本地桥接配置；`None` 时操作 cad-mcp 自己的内存文档。
    pub bridge: Option<BridgeConfig>,
}

pub fn usage() -> String {
    format!(
        "\
RustCAD MCP Server {version}

用法:
  cad-mcp [选项]

选项:
  --port <端口>        监听端口（1-65535，默认 {default_port}）
  --token <令牌>       Bearer Token（默认读取 settings.ini 中的 mcp_token，缺失时自动生成）
  --host <地址>        监听地址（默认 {default_host}；对外暴露请自行评估风险）
  --transport <类型>   传输方式，目前仅支持 http（Streamable HTTP，端点 /mcp）
  --parent-pid <PID>   随指定父进程退出而自动关闭（由 RustCAD 图形界面自动传入）
  --bridge-port <端口> 转发工具调用到运行中的 RustCAD 窗口（由 RustCAD 图形界面自动传入）
  --bridge-token <令牌> 本地桥接鉴权令牌（与 --bridge-port 成对使用）
  -h, --help           显示本帮助
  -V, --version        显示版本号

环境变量:
  RUSTCAD_MCP_PORT     覆盖端口
  RUSTCAD_MCP_TOKEN    覆盖 Token
  RUSTCAD_MCP_HOST     覆盖监听地址

配置文件:
  Windows: %APPDATA%\\RustCAD\\settings.ini
  Linux/macOS: ~/.rustcad/settings.ini（与 RustCAD 全局设置共用；GUI 中「设置 → MCP 服务」可修改端口与 Token）

客户端请求必须携带 Header:
  Authorization: Bearer <令牌>
  Accept: application/json, text/event-stream
  端点: http://{default_host}:{default_port}/mcp
",
        version = env!("CARGO_PKG_VERSION"),
        default_port = DEFAULT_MCP_PORT,
        default_host = DEFAULT_MCP_HOST,
    )
}

/// 解析命令行参数（不含程序名）。
pub fn parse_args<I>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = String>,
{
    let mut options = CliOptions::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let (key, inline_value) = match arg.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (arg.clone(), None),
        };
        match key.as_str() {
            "-h" | "--help" => options.help = true,
            "-V" | "--version" => options.version = true,
            "--port" => {
                let value = take_value("--port", inline_value, &mut iter)?;
                let port: u16 = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("非法端口：{value}（应为 1-65535 的整数）"))?;
                if port == 0 {
                    return Err("端口不能为 0".to_string());
                }
                options.port = Some(port);
            }
            "--token" => {
                let value = take_value("--token", inline_value, &mut iter)?;
                let value = value.trim().to_string();
                if value.is_empty() {
                    return Err("--token 不能为空".to_string());
                }
                options.token = Some(value);
            }
            "--host" => {
                let value = take_value("--host", inline_value, &mut iter)?;
                let value = value.trim().to_string();
                if value.is_empty() {
                    return Err("--host 不能为空".to_string());
                }
                options.host = Some(value);
            }
            "--transport" => {
                let value = take_value("--transport", inline_value, &mut iter)?;
                let value = value.trim().to_ascii_lowercase();
                if !matches!(
                    value.as_str(),
                    "http" | "streamable-http" | "streamable_http"
                ) {
                    return Err(format!(
                        "暂不支持的传输方式：{value}（目前仅支持 http / Streamable HTTP）"
                    ));
                }
                options.transport = Some(DEFAULT_TRANSPORT.to_string());
            }
            "--parent-pid" => {
                let value = take_value("--parent-pid", inline_value, &mut iter)?;
                let pid: u32 = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("非法父进程 PID：{value}"))?;
                if pid == 0 {
                    return Err("父进程 PID 不能为 0".to_string());
                }
                options.parent_pid = Some(pid);
            }
            "--bridge-port" => {
                let value = take_value("--bridge-port", inline_value, &mut iter)?;
                let port: u16 = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("非法桥接端口：{value}"))?;
                if port == 0 {
                    return Err("桥接端口不能为 0".to_string());
                }
                options.bridge_port = Some(port);
            }
            "--bridge-token" => {
                let value = take_value("--bridge-token", inline_value, &mut iter)?;
                let value = value.trim().to_string();
                if value.is_empty() {
                    return Err("--bridge-token 不能为空".to_string());
                }
                options.bridge_token = Some(value);
            }
            other => {
                return Err(format!("未知参数：{other}\n使用 --help 查看用法。"));
            }
        }
    }
    Ok(options)
}

fn take_value(
    flag: &str,
    inline: Option<String>,
    iter: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    match inline {
        Some(v) => Ok(v),
        None => iter.next().ok_or_else(|| format!("参数 {flag} 缺少取值")),
    }
}

pub fn generate_token() -> String {
    format!("rcad_{}", Uuid::new_v4().simple())
}

/// 与 `cad-app/src/settings.rs` 保持一致的配置文件路径。
pub fn settings_path() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return Some(PathBuf::from(appdata).join("RustCAD").join("settings.ini"));
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .map(|home| PathBuf::from(home).join(".rustcad").join("settings.ini"))
}

/// 读取 `key=value` 配置；键名去空白，重复键以后者为准。
pub fn read_settings_file(path: &Path) -> HashMap<String, String> {
    let mut values = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return values;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        values.insert(key.trim().to_string(), value.trim().to_string());
    }
    values
}

/// 仅更新（或追加）`settings.ini` 中的单个键，保留其余行不变。
pub fn upsert_setting(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let value = value.replace(['\r', '\n'], "");
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        let matches = trimmed
            .split_once('=')
            .is_some_and(|(k, _)| k.trim() == key);
        if matches {
            if !replaced {
                lines.push(format!("{key}={value}"));
                replaced = true;
            }
        } else {
            lines.push(line.to_string());
        }
    }
    if !replaced {
        lines.push(format!("{key}={value}"));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    std::fs::write(path, text)
}

/// 解析有效配置。`env` 用于读取环境变量，`path` 为 settings.ini 路径。
pub fn resolve_config(
    cli: &CliOptions,
    env: &dyn Fn(&str) -> Option<String>,
    path: Option<&Path>,
) -> Result<McpConfig, String> {
    let values = path.map(read_settings_file).unwrap_or_default();

    let port = if let Some(port) = cli.port {
        port
    } else if let Some(raw) = env("RUSTCAD_MCP_PORT").filter(|v| !v.trim().is_empty()) {
        let port: u16 = raw
            .trim()
            .parse()
            .map_err(|_| format!("环境变量 RUSTCAD_MCP_PORT 非法：{raw}（应为 1-65535）"))?;
        if port == 0 {
            return Err("环境变量 RUSTCAD_MCP_PORT 不能为 0".to_string());
        }
        port
    } else {
        values
            .get("mcp_port")
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|p| *p > 0)
            .unwrap_or(DEFAULT_MCP_PORT)
    };

    let host = if let Some(host) = cli.host.clone() {
        host
    } else if let Some(host) = env("RUSTCAD_MCP_HOST")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        host
    } else {
        DEFAULT_MCP_HOST.to_string()
    };

    let mut generated_token = false;
    let (token, token_source) = if let Some(token) = cli.token.clone() {
        (token, "命令行 --token".to_string())
    } else if let Some(token) = env("RUSTCAD_MCP_TOKEN")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        (token, "环境变量 RUSTCAD_MCP_TOKEN".to_string())
    } else if let Some(token) = values
        .get("mcp_token")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        (token, "settings.ini".to_string())
    } else {
        let token = generate_token();
        generated_token = true;
        if let Some(path) = path {
            if let Err(error) = upsert_setting(path, "mcp_token", &token) {
                tracing::warn!(
                    "无法把自动生成的 Token 写回配置 {}：{error}",
                    path.display()
                );
            }
        }
        (token, "自动生成（已写入 settings.ini）".to_string())
    };

    let bridge = match (&cli.bridge_port, &cli.bridge_token) {
        (Some(port), Some(token)) => Some(BridgeConfig {
            port: *port,
            token: token.clone(),
        }),
        (None, None) => None,
        _ => {
            return Err(
                "--bridge-port 与 --bridge-token 必须同时提供（用于连接运行中的 RustCAD 窗口）"
                    .to_string(),
            );
        }
    };

    Ok(McpConfig {
        host,
        port,
        token,
        token_source,
        generated_token,
        parent_pid: cli.parent_pid,
        bridge,
    })
}

/// 判断监听地址是否仅限本机回环。
pub fn is_loopback_host(host: &str) -> bool {
    let normalized = host.trim().trim_start_matches('[').trim_end_matches(']');
    normalized.eq_ignore_ascii_case("localhost")
        || normalized == "::1"
        || normalized
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// 判断监听地址是否为通配地址（0.0.0.0 / ::）。
pub fn is_unspecified_host(host: &str) -> bool {
    let normalized = host.trim().trim_start_matches('[').trim_end_matches(']');
    normalized
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_cli_options() {
        let parsed = parse_args(args(&[
            "--port",
            "5000",
            "--token=abc123",
            "--host",
            "127.0.0.1",
            "--transport",
            "HTTP",
        ]))
        .unwrap();
        assert_eq!(parsed.port, Some(5000));
        assert_eq!(parsed.token.as_deref(), Some("abc123"));
        assert_eq!(parsed.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(parsed.transport.as_deref(), Some("http"));

        assert!(parse_args(args(&["--help"])).unwrap().help);
        assert!(parse_args(args(&["-V"])).unwrap().version);

        assert!(parse_args(args(&["--port", "0"])).is_err());
        assert!(parse_args(args(&["--port", "abc"])).is_err());
        assert!(parse_args(args(&["--port"])).is_err());
        assert!(parse_args(args(&["--token", " "])).is_err());
        assert!(parse_args(args(&["--transport", "stdio"])).is_err());
        assert!(parse_args(args(&["--nope"])).is_err());

        let parent = parse_args(args(&["--parent-pid", "1234"])).unwrap();
        assert_eq!(parent.parent_pid, Some(1234));
        assert!(parse_args(args(&["--parent-pid=0"])).is_err());
        assert!(parse_args(args(&["--parent-pid", "abc"])).is_err());

        let bridge = parse_args(args(&["--bridge-port", "51000", "--bridge-token=br_x"])).unwrap();
        assert_eq!(bridge.bridge_port, Some(51000));
        assert_eq!(bridge.bridge_token.as_deref(), Some("br_x"));
        assert!(parse_args(args(&["--bridge-port", "0"])).is_err());
        assert!(parse_args(args(&["--bridge-token", ""])).is_err());
        assert!(parse_args(args(&["--bridge-port"])).is_err());
    }

    #[test]
    fn precedence_cli_env_settings_default() {
        let dir = std::env::temp_dir().join(format!("cad-mcp-config-{}", Uuid::new_v4()));
        let path = dir.join("settings.ini");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "theme=dark\nmcp_port=48000\nmcp_token=from_file\n").unwrap();

        let no_env = |_: &str| None;
        let from_file = resolve_config(&CliOptions::default(), &no_env, Some(&path)).unwrap();
        assert_eq!(from_file.port, 48000);
        assert_eq!(from_file.token, "from_file");
        assert!(!from_file.generated_token);
        assert_eq!(from_file.host, "127.0.0.1");

        let env = |key: &str| match key {
            "RUSTCAD_MCP_PORT" => Some("48001".to_string()),
            "RUSTCAD_MCP_TOKEN" => Some("from_env".to_string()),
            "RUSTCAD_MCP_HOST" => Some("127.0.0.2".to_string()),
            _ => None,
        };
        let from_env = resolve_config(&CliOptions::default(), &env, Some(&path)).unwrap();
        assert_eq!(from_env.port, 48001);
        assert_eq!(from_env.token, "from_env");
        assert_eq!(from_env.host, "127.0.0.2");

        let cli = CliOptions {
            port: Some(48002),
            token: Some("from_cli".to_string()),
            host: Some("127.0.0.3".to_string()),
            ..Default::default()
        };
        let from_cli = resolve_config(&cli, &env, Some(&path)).unwrap();
        assert_eq!(from_cli.port, 48002);
        assert_eq!(from_cli.token, "from_cli");
        assert_eq!(from_cli.host, "127.0.0.3");

        let missing = dir.join("missing.ini");
        let generated = resolve_config(&CliOptions::default(), &no_env, Some(&missing)).unwrap();
        assert_eq!(generated.port, DEFAULT_MCP_PORT);
        assert!(generated.generated_token);
        assert!(generated.token.starts_with("rcad_"));
        assert_eq!(generated.token.len(), "rcad_".len() + 32);
        let values = read_settings_file(&missing);
        assert_eq!(values.get("mcp_token"), Some(&generated.token));

        // 再次解析应复用已写入的 Token
        let again = resolve_config(&CliOptions::default(), &no_env, Some(&missing)).unwrap();
        assert!(!again.generated_token);
        assert_eq!(again.token, generated.token);
        assert_eq!(again.port, DEFAULT_MCP_PORT);

        // 写回单个键时不破坏其它配置
        upsert_setting(&path, "mcp_token", "updated").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme=dark"));
        assert!(text.contains("mcp_port=48000"));
        assert!(text.contains("mcp_token=updated"));
        assert_eq!(text.matches("mcp_token=").count(), 1);

        // 桥接参数必须成对出现
        let no_env = |_: &str| None;
        let partial = CliOptions {
            bridge_port: Some(51000),
            ..Default::default()
        };
        assert!(resolve_config(&partial, &no_env, Some(&path)).is_err());
        let full = CliOptions {
            bridge_port: Some(51000),
            bridge_token: Some("br_x".to_string()),
            ..Default::default()
        };
        let resolved = resolve_config(&full, &no_env, Some(&path)).unwrap();
        assert_eq!(
            resolved.bridge,
            Some(BridgeConfig {
                port: 51000,
                token: "br_x".to_string()
            })
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loopback_and_unspecified_hosts() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("192.168.1.10"));
        assert!(is_unspecified_host("0.0.0.0"));
        assert!(is_unspecified_host("::"));
    }
}
