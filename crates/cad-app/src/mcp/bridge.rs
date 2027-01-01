//! GUI ↔ cad-mcp 本地桥接服务。
//!
//! `cad-mcp` 作为独立进程运行 MCP 协议层，但工具调用通过本模块转发给
//! 正在运行的 RustCAD 主线程执行：这样 AI 通过 MCP 创建/修改的内容会
//! 立即出现在画布上，并进入同一个撤销/重做历史。
//!
//! 约束（`ARCHITECTURE.md`）：GUI 进程不引入 tokio；这里只使用
//! `std::net::TcpListener` + 普通线程，监听 `127.0.0.1` 随机端口，
//! 所有请求必须携带本次启动随机生成的 Bearer 令牌。

use eframe::egui;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use uuid::Uuid;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);

/// 来自 cad-mcp 的一次工具调用请求（在 UI 主线程执行）。
pub(crate) struct BridgeRequest {
    pub tool: String,
    pub args: Value,
    pub reply: SyncSender<Result<Value, String>>,
}

/// 已启动的桥接监听服务；持有停止标志与监听线程句柄。
pub(crate) struct BridgeServer {
    pub port: u16,
    pub token: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// 启动本地桥接服务，返回服务信息与 UI 侧请求接收端。
pub(crate) fn start(
    egui_ctx: egui::Context,
) -> Result<(BridgeServer, Receiver<BridgeRequest>), String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("绑定本地端口失败：{error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("读取本地端口失败：{error}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("设置非阻塞监听失败：{error}"))?;
    let token = format!("br_{}", Uuid::new_v4().simple());
    let token: Arc<str> = Arc::from(token.as_str());
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel::<BridgeRequest>();

    let thread_stop = stop.clone();
    let thread_token = token.clone();
    let handle = std::thread::Builder::new()
        .name("mcp-bridge".to_string())
        .spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let tx = tx.clone();
                        let token = thread_token.clone();
                        let ctx = egui_ctx.clone();
                        let _ = std::thread::Builder::new()
                            .name("mcp-bridge-conn".to_string())
                            .spawn(move || handle_connection(stream, tx, token, ctx));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        })
        .map_err(|error| format!("创建桥接监听线程失败：{error}"))?;

    Ok((
        BridgeServer {
            port,
            token: token.to_string(),
            stop,
            handle: Some(handle),
        },
        rx,
    ))
}

fn handle_connection(
    mut stream: TcpStream,
    tx: Sender<BridgeRequest>,
    token: Arc<str>,
    egui_ctx: egui::Context,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_subslice(&buffer, b"\r\n\r\n") {
                    break pos;
                }
                if buffer.len() > MAX_HEADER_BYTES {
                    let _ = write_json_response(
                        &mut stream,
                        431,
                        &json!({"error": "headers too large"}),
                    );
                    return;
                }
            }
            Err(_) => return,
        }
    };

    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();

    let mut content_length: Option<usize> = None;
    let mut authorization: Option<String> = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        match name.as_str() {
            "content-length" => content_length = value.parse::<usize>().ok(),
            "authorization" => authorization = Some(value.to_string()),
            "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => {
                chunked = true;
            }
            _ => {}
        }
    }

    if !authorization
        .as_deref()
        .is_some_and(|value| bearer_matches(value, &token))
    {
        let _ = write_json_response(
            &mut stream,
            401,
            &json!({"ok": false, "error": "unauthorized"}),
        );
        return;
    }
    if method != "POST" || path != "/rpc" {
        let _ = write_json_response(
            &mut stream,
            404,
            &json!({"ok": false, "error": "仅支持 POST /rpc"}),
        );
        return;
    }
    if chunked {
        let _ = write_json_response(
            &mut stream,
            400,
            &json!({"ok": false, "error": "不支持 chunked 请求体"}),
        );
        return;
    }
    let Some(length) = content_length else {
        let _ = write_json_response(
            &mut stream,
            411,
            &json!({"ok": false, "error": "缺少 Content-Length"}),
        );
        return;
    };
    if length > MAX_BODY_BYTES {
        let _ = write_json_response(
            &mut stream,
            413,
            &json!({"ok": false, "error": "请求体过大"}),
        );
        return;
    }

    let body_start = header_end + 4;
    while buffer.len() < body_start + length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    if buffer.len() < body_start + length {
        let _ = write_json_response(
            &mut stream,
            400,
            &json!({"ok": false, "error": "请求体不完整"}),
        );
        return;
    }
    let body = &buffer[body_start..body_start + length];
    let Ok(payload) = serde_json::from_slice::<Value>(body) else {
        let _ = write_json_response(
            &mut stream,
            400,
            &json!({"ok": false, "error": "请求体不是合法 JSON"}),
        );
        return;
    };
    let Some(tool) = payload
        .get("tool")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
    else {
        let _ = write_json_response(
            &mut stream,
            400,
            &json!({"ok": false, "error": "缺少 tool 字段"}),
        );
        return;
    };
    let args = payload.get("args").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() {
        let _ = write_json_response(
            &mut stream,
            400,
            &json!({"ok": false, "error": "args 必须是 JSON 对象"}),
        );
        return;
    }

    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel::<Result<Value, String>>(1);
    if tx
        .send(BridgeRequest {
            tool,
            args,
            reply: reply_tx,
        })
        .is_err()
    {
        let _ = write_json_response(
            &mut stream,
            503,
            &json!({"ok": false, "error": "RustCAD 界面已关闭"}),
        );
        return;
    }
    // 唤醒可能处于空闲状态的 egui 事件循环，让主线程尽快处理请求
    egui_ctx.request_repaint();

    match reply_rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(Ok(result)) => {
            let _ = write_json_response(&mut stream, 200, &json!({"ok": true, "result": result}));
        }
        Ok(Err(error)) => {
            let _ = write_json_response(&mut stream, 200, &json!({"ok": false, "error": error}));
        }
        Err(_) => {
            let _ = write_json_response(
                &mut stream,
                504,
                &json!({"ok": false, "error": "等待 RustCAD 主线程响应超时"}),
            );
        }
    }
}

fn write_json_response(stream: &mut TcpStream, status: u16, value: &Value) -> std::io::Result<()> {
    let body = value.to_string();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let mut response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if status == 401 {
        response.push_str("WWW-Authenticate: Bearer\r\n");
    }
    response.push_str("\r\n");
    response.push_str(&body);
    stream.write_all(response.as_bytes())?;
    stream.flush()?;
    // 半关闭写方向并排空对端尚未读取的请求数据，避免带未读数据关闭套接字时
    // 在 macOS/BSD 上触发 RST 导致客户端丢弃已写出的响应。
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let mut sink = [0u8; 2048];
    for _ in 0..32 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn bearer_matches(header_value: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let Some((scheme, rest)) = header_value.trim().split_once(char::is_whitespace) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    let token = rest.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return false;
    }
    let a = token.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_post(port: u16, authorization: Option<&str>, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect bridge");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let auth = authorization
            .map(|value| format!("Authorization: {value}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[test]
    fn bearer_validation() {
        assert!(bearer_matches("Bearer br_abc", "br_abc"));
        assert!(bearer_matches("bearer   br_abc ", "br_abc"));
        assert!(!bearer_matches("Bearer br_abd", "br_abc"));
        assert!(!bearer_matches("Basic br_abc", "br_abc"));
        assert!(!bearer_matches("Bearer", "br_abc"));
        assert!(!bearer_matches("Bearer br_abc", ""));
    }

    #[test]
    fn bridge_authenticates_and_forwards_to_ui() {
        let (server, rx) = start(egui::Context::default()).expect("start bridge");
        let port = server.port;
        let token = server.token.clone();

        // 无令牌 → 401
        let unauthorized = raw_post(port, None, r#"{"tool":"create_line","args":{}}"#);
        assert!(unauthorized.starts_with("HTTP/1.1 401"), "{unauthorized}");
        assert!(
            unauthorized
                .to_ascii_lowercase()
                .contains("www-authenticate: bearer")
        );

        // 错误令牌 → 401
        let wrong = raw_post(
            port,
            Some("Bearer wrong"),
            r#"{"tool":"create_line","args":{}}"#,
        );
        assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");

        // 合法令牌但 JSON 非法 → 400，且不会转发到 UI
        let bad_json = raw_post(port, Some(&format!("Bearer {token}")), "{oops");
        assert!(bad_json.starts_with("HTTP/1.1 400"), "{bad_json}");

        // 合法请求：模拟 UI 线程接收并回复
        let rx_slot = Arc::new(std::sync::Mutex::new(rx));
        let responder_rx = rx_slot.clone();
        let responder = std::thread::spawn(move || {
            let request = responder_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .expect("ui request");
            assert_eq!(request.tool, "create_line");
            assert_eq!(request.args["x1"], 0);
            request
                .reply
                .send(Ok(json!({"ok": true, "uuid": "abc"})))
                .unwrap();
        });
        let ok = raw_post(
            port,
            Some(&format!("Bearer {token}")),
            r#"{"tool":"create_line","args":{"x1":0,"y1":0,"x2":10,"y2":0}}"#,
        );
        responder.join().unwrap();
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("\"ok\":true"), "{ok}");
        assert!(ok.contains("\"uuid\":\"abc\""), "{ok}");

        // 工具执行失败也以 200 + ok=false 返回
        let responder_rx = rx_slot.clone();
        let responder = std::thread::spawn(move || {
            let request = responder_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .expect("ui request");
            request.reply.send(Err("找不到实体".to_string())).unwrap();
        });
        let failed = raw_post(
            port,
            Some(&format!("Bearer {token}")),
            r#"{"tool":"get_entity","args":{"uuid":"missing"}}"#,
        );
        responder.join().unwrap();
        assert!(failed.starts_with("HTTP/1.1 200"), "{failed}");
        assert!(failed.contains("\"ok\":false"), "{failed}");
        assert!(failed.contains("找不到实体"), "{failed}");

        drop(server);
    }
}
