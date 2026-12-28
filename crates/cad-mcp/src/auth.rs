//! Bearer Token 鉴权中间件：`Authorization: Bearer <token>`。

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{Request, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
pub struct AuthState {
    token: Arc<str>,
}

impl AuthState {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: Arc::from(token.into()),
        }
    }
}

/// 常量时间比较，避免通过响应耗时逐字节猜测 Token。
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 校验单个 `Authorization` Header 值是否为与 `expected` 匹配的 Bearer Token。
pub fn bearer_matches(header_value: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let header_value = header_value.trim();
    let Some((scheme, rest)) = header_value.split_once(char::is_whitespace) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    let token = rest.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return false;
    }
    constant_time_eq(token.as_bytes(), expected.as_bytes())
}

fn unauthorized(message: &str) -> Response {
    let body = Json(json!({
        "error": "unauthorized",
        "message": message,
    }));
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        body,
    )
        .into_response()
}

/// 所有受保护路由（`/mcp`）的鉴权中间件。
pub async fn require_bearer(
    State(state): State<AuthState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| bearer_matches(value, &state.token));
    if !authorized {
        tracing::warn!(
            "拒绝未授权请求：{} {}",
            request.method(),
            request.uri().path()
        );
        let message = if request.headers().contains_key(header::AUTHORIZATION) {
            "Bearer Token 无效"
        } else {
            "缺少 Authorization: Bearer <token> 请求头"
        };
        return unauthorized(message);
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, middleware, routing::post};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn bearer_header_validation() {
        let token = "rcad_0123456789abcdef0123456789abcdef";
        assert!(bearer_matches(&format!("Bearer {token}"), token));
        assert!(bearer_matches(&format!("bearer   {token}  "), token));
        assert!(bearer_matches(&format!("BEARER {token}"), token));
        assert!(!bearer_matches(token, token));
        assert!(!bearer_matches(&format!("Basic {token}"), token));
        assert!(!bearer_matches(&format!("Bearer {token}x"), token));
        assert!(!bearer_matches("Bearer ", token));
        assert!(!bearer_matches("Bearer", token));
        assert!(!bearer_matches(&format!("Bearer {token} extra"), token));
        assert!(!bearer_matches(&format!("Bearer {token}"), ""));
        assert!(!bearer_matches("", token));
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    async fn send_raw(port: u16, request: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        let mut buffer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut buffer)).await;
        String::from_utf8_lossy(&buffer).to_string()
    }

    #[tokio::test]
    async fn middleware_rejects_missing_or_wrong_token_and_allows_valid() {
        let token = "rcad_test_token";
        let auth = AuthState::new(token);
        let app = Router::new()
            .route("/mcp", post(|| async { "ok" }))
            .layer(middleware::from_fn_with_state(auth, require_bearer));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n"
        );
        let missing = send_raw(port, &format!("{base}\r\n")).await;
        assert!(missing.starts_with("HTTP/1.1 401"), "{missing}");
        assert!(
            missing
                .to_ascii_lowercase()
                .contains("www-authenticate: bearer")
        );

        let wrong = send_raw(port, &format!("{base}Authorization: Bearer nope\r\n\r\n")).await;
        assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");

        let basic = send_raw(port, &format!("{base}Authorization: Basic {token}\r\n\r\n")).await;
        assert!(basic.starts_with("HTTP/1.1 401"), "{basic}");

        let ok = send_raw(
            port,
            &format!("{base}Authorization: Bearer {token}\r\n\r\n"),
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.ends_with("ok"));
    }
}
