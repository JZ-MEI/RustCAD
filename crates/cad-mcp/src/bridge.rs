//! 转发工具调用到正在运行的 RustCAD 图形界面（本地 HTTP 桥接）。
//!
//! 由 RustCAD 通过 `--bridge-port` / `--bridge-token` 传入桥接端口与一次性令牌；
//! 未传入时（例如手工命令行运行）`cad-mcp` 使用自己的内存文档。

use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(125);

#[derive(Debug, Clone)]
pub struct BridgeClient {
    port: u16,
    token: String,
}

impl BridgeClient {
    pub fn new(port: u16, token: impl Into<String>) -> Self {
        Self {
            port,
            token: token.into(),
        }
    }

    /// 把一次工具调用转发给 RustCAD 主线程执行，返回工具结果 JSON。
    pub async fn call(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let payload = json!({ "tool": tool, "args": args }).to_string();
        let mut stream = tokio::time::timeout(
            CONNECT_TIMEOUT,
            TcpStream::connect(("127.0.0.1", self.port)),
        )
        .await
        .map_err(|_| self.unreachable_error())?
        .map_err(|_| self.unreachable_error())?;
        let _ = stream.set_nodelay(true);

        let request = format!(
            "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.port,
            self.token,
            payload.len(),
            payload
        );
        tokio::time::timeout(IO_TIMEOUT, async {
            stream
                .write_all(request.as_bytes())
                .await
                .map_err(|error| format!("发送请求到 RustCAD 界面失败：{error}"))?;
            stream
                .flush()
                .await
                .map_err(|error| format!("发送请求到 RustCAD 界面失败：{error}"))?;
            let mut response = Vec::new();
            stream
                .read_to_end(&mut response)
                .await
                .map_err(|error| format!("读取 RustCAD 界面响应失败：{error}"))?;
            Ok::<Vec<u8>, String>(response)
        })
        .await
        .map_err(|_| "等待 RustCAD 界面响应超时".to_string())?
        .and_then(|response| parse_bridge_response(&response))
    }

    fn unreachable_error(&self) -> String {
        format!(
            "无法连接 RustCAD 图形界面（桥接端口 {}）。请确认 RustCAD 正在运行，且已在「设置 → MCP 服务」中启用 MCP 服务",
            self.port
        )
    }
}

fn parse_bridge_response(response: &[u8]) -> Result<Value, String> {
    let Some(header_end) = response.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err("RustCAD 界面返回了无效的 HTTP 响应".to_string());
    };
    let header_text = String::from_utf8_lossy(&response[..header_end]);
    let status = header_text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let body = &response[header_end + 4..];
    let value: Value = serde_json::from_slice(body).map_err(|_| {
        format!(
            "解析 RustCAD 界面响应失败：{}",
            String::from_utf8_lossy(body)
        )
    })?;
    if status != 200 {
        let detail = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!("RustCAD 界面返回 HTTP {status}：{detail}"));
    }
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("RustCAD 界面工具调用失败")
            .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn mock_bridge(
        expected_token: &'static str,
        status: u16,
        body: Value,
    ) -> (u16, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let header_end = loop {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    break pos;
                }
            };
            let header = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let length = header
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            let body_start = header_end + 4;
            while buffer.len() < body_start + length {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                buffer.extend_from_slice(&chunk[..n]);
            }
            let request_body = String::from_utf8_lossy(&buffer[body_start..body_start + length]);
            let authorized = header
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("authorization")
                        .then(|| value.trim().to_string())
                })
                .is_some_and(|value| value == format!("Bearer {expected_token}"));
            assert!(
                authorized,
                "missing/invalid Authorization header:\n{header}"
            );
            let payload = body.to_string();
            let reason = if status == 200 { "OK" } else { "Error" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                payload.len(),
                payload
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            request_body.to_string()
        });
        (port, handle)
    }

    #[tokio::test]
    async fn forwards_tool_call_and_parses_result() {
        let (port, handle) = mock_bridge(
            "br_test",
            200,
            json!({"ok": true, "result": {"ok": true, "uuid": "u-1"}}),
        )
        .await;
        let client = BridgeClient::new(port, "br_test");
        let result = client
            .call("create_line", &json!({"x1": 0, "y1": 0, "x2": 5, "y2": 0}))
            .await
            .unwrap();
        assert_eq!(result["uuid"], "u-1");
        let request = handle.await.unwrap();
        assert!(request.contains("\"tool\":\"create_line\""), "{request}");
        assert!(request.contains("\"x2\":5"), "{request}");
    }

    #[tokio::test]
    async fn maps_tool_error_and_http_error() {
        let (port, handle) = mock_bridge(
            "br_test",
            200,
            json!({"ok": false, "error": "找不到实体：abc"}),
        )
        .await;
        let client = BridgeClient::new(port, "br_test");
        let error = client
            .call("get_entity", &json!({"uuid": "abc"}))
            .await
            .unwrap_err();
        assert!(error.contains("找不到实体"), "{error}");
        handle.await.unwrap();

        let (port, handle) = mock_bridge(
            "br_test",
            401,
            json!({"ok": false, "error": "unauthorized"}),
        )
        .await;
        let client = BridgeClient::new(port, "br_test");
        let error = client.call("list_layers", &json!({})).await.unwrap_err();
        assert!(error.contains("HTTP 401"), "{error}");
        assert!(error.contains("unauthorized"), "{error}");
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn reports_unreachable_gui() {
        // 绑定后立即释放，保证该端口没有监听者
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let client = BridgeClient::new(port, "br_test");
        let error = client.call("list_layers", &json!({})).await.unwrap_err();
        assert!(error.contains("无法连接 RustCAD 图形界面"), "{error}");
    }
}
