use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::AppError;
use crate::server::AppContext;

pub async fn require_auth(
    State(ctx): State<Arc<AppContext>>,
    req: Request,
    next: Next,
) -> Result<Response, AppError> {
    let expected = ctx.config.lock().unwrap().auth_token.clone();

    if let Some(auth_header) = req.headers().get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(token) = auth_header.strip_prefix("Bearer ") {
            if token.trim() == expected {
                return Ok(next.run(req).await);
            }
        }
    }

    if let Some(cookie_hdr) = req.headers().get(COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            if let Some(val) = part.trim().strip_prefix("lapserv_session=") {
                if val.trim() == expected {
                    return Ok(next.run(req).await);
                }
            }
        }
    }

    if let Some(query) = req.uri().query() {
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("token=") {
                if val == expected {
                    return Ok(next.run(req).await);
                }
            }
        }
    }

    Err(AppError::Unauthorized("Valid Bearer token or session required".into()))
}
