use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::AppError;
use crate::server::AppContext;

fn extract_bearer_or_cookie_or_query(req: &Request) -> Option<String> {
    if let Some(auth_header) = req.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(token) = auth_header.strip_prefix("Bearer ") {
            return Some(token.trim().to_string());
        }
    }
    if let Some(cookie_hdr) = req.headers().get(COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            if let Some(val) = part.trim().strip_prefix("clamshell_session=") {
                return Some(val.trim().to_string());
            }
        }
    }
    if let Some(query) = req.uri().query() {
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("token=") {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub async fn require_auth(
    State(ctx): State<Arc<AppContext>>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    if req.uri().path().starts_with("/ws/") {
        check_ws_origin(req.headers())?;
    }
    let expected = ctx.config.lock().unwrap().auth_token.clone();
    if let Some(tok) = extract_bearer_or_cookie_or_query(&req) {
        if tok == expected {
            return Ok(next.run(req).await);
        }
    }
    Err(AppError::Unauthorized("Valid admin Bearer token or session required".into()))
}

pub async fn require_mcp_auth(
    State(ctx): State<Arc<AppContext>>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let (auth_tok, mcp_tok) = {
        let cfg = ctx.config.lock().unwrap();
        (cfg.auth_token.clone(), cfg.mcp_token.clone())
    };
    if let Some(auth_header) = req.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(token) = auth_header.strip_prefix("Bearer ") {
            let t = token.trim();
            if t == mcp_tok || t == auth_tok {
                return Ok(next.run(req).await);
            }
        }
    }
    Err(AppError::Unauthorized("Valid MCP or admin Bearer token required".into()))
}

pub fn check_ws_origin(headers: &axum::http::HeaderMap) -> Result<(), AppError> {
    let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
        return Ok(());
    };
    let host = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or(origin)
        .split('/')
        .next()
        .unwrap_or("");
    if origin_host.eq_ignore_ascii_case(host) {
        Ok(())
    } else {
        Err(AppError::Forbidden("Cross-origin WebSocket upgrade rejected".into()))
    }
}
