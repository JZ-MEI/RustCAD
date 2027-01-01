//! cad-mcp：独立 MCP Server 二进制（rmcp + tokio，Streamable HTTP 传输）。
//! 约束见根目录 `ARCHITECTURE.md`。

mod auth;
mod bridge;
mod config;
mod server;
mod tools;

fn init_tracing() {
    use std::io::IsTerminal;
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,cad_mcp=info"));
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .with_target(false)
        // 输出被重定向到日志文件时不写 ANSI 颜色码，方便 GUI 展示失败原因
        .with_ansi(std::io::stderr().is_terminal())
        .try_init();
}

fn main() -> anyhow::Result<()> {
    let mut options = match config::parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("错误：{error}");
            std::process::exit(2);
        }
    };
    if options.help {
        print!("{}", config::usage());
        return Ok(());
    }
    if options.version {
        println!("cad-mcp {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if options.secrets_stdin {
        use std::io::Read;
        let mut input = String::new();
        if let Err(error) = std::io::stdin().take(64 * 1024).read_to_string(&mut input) {
            eprintln!("错误：读取标准输入凭据失败：{error}");
            std::process::exit(2);
        }
        if let Err(error) = config::apply_stdin_secrets(&mut options, &input) {
            eprintln!("错误：{error}");
            std::process::exit(2);
        }
    }

    init_tracing();
    let settings_path = config::settings_path();
    let resolved = match config::resolve_config(
        &options,
        &|key| std::env::var(key).ok(),
        settings_path.as_deref(),
    ) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("配置错误：{error}");
            std::process::exit(2);
        }
    };

    if resolved.generated_token {
        // 仅本次运行有效；不写入设置文件，避免明文持久化。
        eprintln!(
            "未提供 MCP Token，已生成本次运行临时令牌：{}",
            resolved.token
        );
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(server::run_http(resolved))
}
