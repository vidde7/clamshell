pub mod policy;
pub mod tools;

use std::io::Write;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::mcp::policy::is_tool_allowed;
use crate::mcp::tools::{dispatch_tool, tool_definitions};
use crate::server::AppContext;

pub struct McpHandler {
    ctx: Arc<AppContext>,
}

impl McpHandler {
    pub fn new(ctx: Arc<AppContext>) -> Self {
        Self { ctx }
    }

    pub fn handle_jsonrpc(&self, req: Value) -> Value {
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req["method"].as_str().unwrap_or("");

        match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "clamshell", "version": "0.1.0" }
                }
            }),
            "notifications/initialized" => Value::Null,
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let name = req["params"]["name"].as_str().unwrap_or("");
                let args = &req["params"]["arguments"];
                let policy = self.ctx.config.lock().unwrap().ai_policy;

                if !is_tool_allowed(policy, name) {
                    let _ = self.ctx.audit.append("mcp", name, "forbidden_by_ai_policy", false);
                    return json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": -32003,
                            "message": format!("Tool '{name}' is forbidden by ai_policy ({policy:?})")
                        }
                    });
                }

                if policy == crate::config::AiPolicy::SafeActions {
                    let prof = self.ctx.config.lock().unwrap().server_profile.clone();
                    let scoped_ok = match name {
                        "service_control" => {
                            let target = args["name"].as_str().unwrap_or("");
                            prof.services_to_start.iter().any(|s| s.eq_ignore_ascii_case(target))
                        }
                        "docker_control" => {
                            let target = args["id"].as_str().unwrap_or("");
                            prof.containers_to_start.iter().any(|c| c == target)
                        }
                        "wsl_control" => args["action"].as_str() != Some("shutdown_all"),
                        _ => true,
                    };
                    if !scoped_ok {
                        let _ = self.ctx.audit.append("mcp", name, "forbidden_unconfigured_target", false);
                        return json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {
                                "code": -32003,
                                "message": format!("Target for '{name}' is not in configured server_profile; requires full_admin")
                            }
                        });
                    }
                }

                match dispatch_tool(&self.ctx, name, args) {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": val.to_string() }]
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": e.to_string() }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        }
    }
}

pub async fn mcp_http_post(State(ctx): State<Arc<AppContext>>, Json(req): Json<Value>) -> Response {
    let handler = McpHandler::new(ctx);
    let resp = handler.handle_jsonrpc(req);
    if resp.is_null() {
        StatusCode::ACCEPTED.into_response()
    } else {
        Json(resp).into_response()
    }
}

pub async fn mcp_http_get() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, "Use POST /mcp for JSON-RPC requests").into_response()
}

pub async fn mcp_http_delete() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

pub async fn run_stdio_mcp(base_url: String, token: String) -> Result<(), AppError> {
    use tokio::io::AsyncBufReadExt;
    let client = reqwest::Client::new();
    let url = format!("{}/mcp", base_url.trim_end_matches('/'));
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = std::io::stdout();

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| AppError::Internal(format!("stdin read: {e}")))?
    {
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}});
                writeln!(stdout, "{err_resp}").ok();
                stdout.flush().ok();
                continue;
            }
        };
        let resp = client
            .post(&url)
            .bearer_auth(&token)
            .json(&req)
            .send()
            .await
            .map_err(|e| AppError::Internal(format!("clamshell serve unreachable at {url}: {e}")))?;
        if resp.status() == reqwest::StatusCode::ACCEPTED {
            continue;
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let msg = resp.text().await.unwrap_or_default();
            let err_resp = json!({"jsonrpc":"2.0","id":req.get("id").cloned().unwrap_or(Value::Null),"error":{"code":-32000,"message":format!("HTTP {status}: {msg}")}});
            writeln!(stdout, "{err_resp}").ok();
            stdout.flush().ok();
            continue;
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::Internal(format!("invalid MCP response: {e}")))?;
        writeln!(stdout, "{body}")
            .map_err(|e| AppError::Internal(format!("stdout write: {e}")))?;
        stdout.flush().ok();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::AuditLog;
    use crate::config::{AiPolicy, ConfigStore, PowerSnapshot, ServerProfileConfig};
    use crate::mode::ModeEngine;
    use crate::system::power::PowerOps;
    use crate::system::telemetry::TelemetryCollector;
    use serde_json::json;
    use std::sync::Mutex;
    use tempfile::TempDir;

    struct OkPower;
    impl PowerOps for OkPower {
        fn is_elevated(&self) -> bool {
            true
        }
        fn snapshot_power(&self) -> Result<PowerSnapshot, AppError> {
            Ok(PowerSnapshot {
                active_scheme_guid: "g".into(),
                standby_timeout_ac_secs: Some(600),
                monitor_timeout_ac_secs: Some(300),
                lid_action_ac: Some(1),
                max_cpu_pct_ac: Some(100),
            })
        }
        fn apply_server_power(&self, _: &ServerProfileConfig) -> Result<(), AppError> {
            Ok(())
        }
        fn restore_power(&self, _: &PowerSnapshot) -> Result<(), AppError> {
            Ok(())
        }
        fn screen_off(&self) -> Result<(), AppError> {
            Ok(())
        }
    }

    fn make_ctx(dir: &TempDir, policy: AiPolicy) -> Arc<AppContext> {
        let store = ConfigStore::new(dir.path());
        let (mut cfg, state) = store.load_or_init().unwrap();
        cfg.ai_policy = policy;
        let audit = AuditLog::new(store.audit_path());
        let cfg_arc = Arc::new(Mutex::new(cfg));
        let st_arc = Arc::new(Mutex::new(state));
        let power: Arc<dyn PowerOps> = Arc::new(OkPower);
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

    #[test]
    fn test_mcp_initialize_and_tools_list() {
        let dir = TempDir::new().unwrap();
        let h = McpHandler::new(make_ctx(&dir, AiPolicy::SafeActions));
        let init = h.handle_jsonrpc(json!({"jsonrpc":"2.0","id":1,"method":"initialize"}));
        assert_eq!(init["result"]["serverInfo"]["name"], "clamshell");
        let list = h.handle_jsonrpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        assert!(!list["result"]["tools"].as_array().unwrap().is_empty());
    }

    #[test]
    fn test_mcp_safe_actions_policy_allows_safe_and_blocks_destructive() {
        let dir = TempDir::new().unwrap();
        let h = McpHandler::new(make_ctx(&dir, AiPolicy::SafeActions));
        let ok_call = h.handle_jsonrpc(json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"switch_mode","arguments":{"mode":"server"}}
        }));
        assert!(ok_call.get("error").is_none());

        for blocked in ["kill_process", "file_write", "run_command", "power_reboot", "power_shutdown"] {
            let resp = h.handle_jsonrpc(json!({
                "jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":blocked,"arguments":{}}
            }));
            assert_eq!(resp["error"]["code"], -32003, "expected -32003 for {blocked}");
        }

        // Unconfigured service must be blocked under SafeActions
        let svc_resp = h.handle_jsonrpc(json!({
            "jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"service_control","arguments":{"name":"Dnscache","action":"stop"}}
        }));
        assert_eq!(svc_resp["error"]["code"], -32003);
    }

    #[test]
    fn test_mcp_read_only_blocks_switch_mode() {
        let dir = TempDir::new().unwrap();
        let h = McpHandler::new(make_ctx(&dir, AiPolicy::ReadOnly));
        let resp = h.handle_jsonrpc(json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"switch_mode","arguments":{"mode":"server"}}
        }));
        assert_eq!(resp["error"]["code"], -32003);
    }
}
