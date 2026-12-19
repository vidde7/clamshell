pub mod auth;
pub mod openapi;
pub mod routes;

use std::sync::{Arc, Mutex};

use axum::Router;
use rust_embed::RustEmbed;

use crate::audit::AuditLog;
use crate::config::{AppStateFile, Config, ConfigStore};
use crate::error::AppError;
use crate::mode::ModeEngine;
use crate::system::power::PowerOps;
use crate::system::telemetry::TelemetryCollector;

#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct Assets;

pub struct AppContext {
    pub store: ConfigStore,
    pub audit: AuditLog,
    pub config: Arc<Mutex<Config>>,
    pub state: Arc<Mutex<AppStateFile>>,
    pub mode_engine: Arc<ModeEngine>,
    pub telemetry: Arc<Mutex<TelemetryCollector>>,
    pub power: Arc<dyn PowerOps>,
}

pub fn build_router(ctx: Arc<AppContext>) -> Router {
    routes::build_app_router(ctx)
}

pub async fn run_server(ctx: Arc<AppContext>) -> Result<(), AppError> {
    let bind_addr = ctx.config.lock().unwrap().bind_addr.clone();
    let listener = tokio::net::TcpListener::bind(&bind_addr)
        .await
        .map_err(|e| AppError::Internal(format!("Bind {bind_addr} failed: {e}")))?;
    tracing::info!("Clamshell listening on http://{bind_addr}");
    axum::serve(listener, build_router(ctx))
        .await
        .map_err(|e| AppError::Internal(format!("Server error: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PowerSnapshot, ServerProfileConfig};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tempfile::TempDir;
    use tower::ServiceExt;

    struct DummyPower;
    impl PowerOps for DummyPower {
        fn is_elevated(&self) -> bool {
            false
        }
        fn snapshot_power(&self) -> Result<PowerSnapshot, AppError> {
            unreachable!()
        }
        fn apply_server_power(&self, _: &ServerProfileConfig) -> Result<(), AppError> {
            Err(AppError::ElevationRequired("test".into()))
        }
        fn restore_power(&self, _: &PowerSnapshot) -> Result<(), AppError> {
            Err(AppError::ElevationRequired("test".into()))
        }
        fn screen_off(&self) -> Result<(), AppError> {
            Ok(())
        }
    }

    fn test_ctx(dir: &TempDir) -> Arc<AppContext> {
        let store = ConfigStore::new(dir.path());
        let (cfg, state) = store.load_or_init().unwrap();
        let audit = AuditLog::new(store.audit_path());
        let cfg_arc = Arc::new(Mutex::new(cfg));
        let st_arc = Arc::new(Mutex::new(state));
        let power: Arc<dyn PowerOps> = Arc::new(DummyPower);
        let mode_engine = Arc::new(ModeEngine::new(
            ConfigStore::new(dir.path()),
            audit.clone(),
            cfg_arc.clone(),
            st_arc.clone(),
            power.clone(),
        ));
        Arc::new(AppContext {
            store,
            audit,
            config: cfg_arc,
            state: st_arc,
            mode_engine,
            telemetry: Arc::new(Mutex::new(TelemetryCollector::new())),
            power,
        })
    }

    #[tokio::test]
    async fn test_api_requires_auth() {
        let dir = TempDir::new().unwrap();
        let app = build_router(test_ctx(&dir));
        let resp = app
            .oneshot(Request::builder().uri("/api/status").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_api_with_bearer_returns_status() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let token = ctx.config.lock().unwrap().auth_token.clone();
        let app = build_router(ctx);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_openapi_json_is_valid() {
        let dir = TempDir::new().unwrap();
        let app = build_router(test_ctx(&dir));
        let resp = app
            .oneshot(Request::builder().uri("/openapi.json").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["openapi"], "3.0.3");
    }

    #[tokio::test]
    async fn test_file_api_blocks_traversal() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let token = ctx.config.lock().unwrap().auth_token.clone();
        let app = build_router(ctx);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/files/read?path=C:/Windows/win.ini")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn test_embedded_assets_present() {
        assert!(Assets::get("index.html").is_some());
        assert!(Assets::get("styles.css").is_some());
        assert!(Assets::get("app.js").is_some());
        assert!(Assets::get("vendor/xterm.js").is_some());
        assert!(Assets::get("vendor/xterm.css").is_some());
    }

    #[tokio::test]
    async fn test_mcp_token_cannot_access_admin_api() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let mcp_tok = ctx.config.lock().unwrap().mcp_token.clone();
        let app = build_router(ctx);

        let api_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/status")
                    .header("Authorization", format!("Bearer {mcp_tok}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(api_resp.status(), StatusCode::UNAUTHORIZED);

        let mcp_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("Authorization", format!("Bearer {mcp_tok}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(mcp_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_ws_rejects_cross_origin() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let token = ctx.config.lock().unwrap().auth_token.clone();
        let app = build_router(ctx);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/ws/terminal")
                    .header("Host", "127.0.0.1:8420")
                    .header("Origin", "http://evil.local:3000")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }
}
