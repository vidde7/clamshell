use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::ws::Message;
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::header::{CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::{AiPolicy, Mode, ServerProfileConfig};
use crate::error::AppError;
use crate::mode::ModeStatus;
use crate::server::auth::{check_ws_origin, require_auth, require_mcp_auth};
use crate::server::openapi::openapi_json;
use crate::server::{AppContext, Assets};
use crate::system::docker_wsl::{
    docker_control, docker_logs, docker_status, wsl_control, wsl_status, ContainerAction, WslAction,
};
use crate::system::logs::query_event_logs;
use crate::system::network::{list_firewall_rules, network_overview, toggle_firewall_rule};
use crate::system::power::WinPowerOps;
use crate::system::processes::{
    kill_process, list_processes, resume_process, set_priority, suspend_process, trim_user_apps,
    ProcessPriority,
};
use crate::system::services::{
    control_service, list_scheduled_tasks, list_services, run_scheduled_task, ServiceAction,
};
use crate::system::storage::{
    delete_path, list_dir, read_file_text, storage_overview, write_file_text,
};
use crate::system::terminal::handle_terminal_ws;

pub fn build_app_router(ctx: Arc<AppContext>) -> Router {
    let protected = Router::new()
        .route("/api/status", get(get_status))
        .route("/api/mode", post(post_mode))
        .route("/api/telemetry", get(get_telemetry))
        .route("/api/processes", get(get_processes))
        .route("/api/processes/trim", post(post_trim))
        .route("/api/processes/{pid}/kill", post(post_kill))
        .route("/api/processes/{pid}/suspend", post(post_suspend))
        .route("/api/processes/{pid}/resume", post(post_resume))
        .route("/api/processes/{pid}/priority", post(post_priority))
        .route("/api/services", get(get_services))
        .route("/api/services/{name}/control", post(post_service_control))
        .route("/api/tasks", get(get_tasks))
        .route("/api/tasks/{name}/run", post(post_task_run))
        .route("/api/docker", get(get_docker))
        .route("/api/docker/{id}/control", post(post_docker_control))
        .route("/api/docker/{id}/logs", get(get_docker_logs))
        .route("/api/wsl", get(get_wsl))
        .route("/api/wsl/control", post(post_wsl_control))
        .route("/api/storage", get(get_storage))
        .route("/api/files/list", get(get_files_list))
        .route("/api/files/read", get(get_files_read))
        .route("/api/files/write", post(post_files_write))
        .route("/api/files/delete", post(post_files_delete))
        .route("/api/network", get(get_network))
        .route("/api/firewall", get(get_firewall))
        .route("/api/firewall/toggle", post(post_firewall_toggle))
        .route("/api/logs/events", get(get_event_logs))
        .route("/api/logs/audit", get(get_audit_logs))
        .route("/api/power/{action}", post(post_power))
        .route("/api/config/profile", get(get_profile).post(post_profile))
        .route("/ws/telemetry", get(ws_telemetry))
        .route("/ws/terminal", get(ws_terminal))
        .layer(middleware::from_fn_with_state(ctx.clone(), require_auth));

    let mcp_routes = Router::new()
        .route(
            "/mcp",
            post(crate::mcp::mcp_http_post)
                .get(crate::mcp::mcp_http_get)
                .delete(crate::mcp::mcp_http_delete),
        )
        .layer(middleware::from_fn_with_state(ctx.clone(), require_mcp_auth));

    Router::new()
        .route("/api/auth/login", post(post_login))
        .route("/openapi.json", get(openapi_json))
        .merge(protected)
        .merge(mcp_routes)
        .fallback(static_handler)
        .with_state(ctx)
}

async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            ([(CONTENT_TYPE, mime.as_ref())], content.data).into_response()
        }
        None => match Assets::get("index.html") {
            Some(index) => ([(CONTENT_TYPE, "text/html; charset=utf-8")], index.data).into_response(),
            None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
        },
    }
}

#[derive(Deserialize)]
struct LoginReq {
    token: String,
}

async fn post_login(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<LoginReq>,
) -> Result<Response, AppError> {
    let expected = ctx.config.lock().unwrap().auth_token.clone();
    if body.token.trim() != expected {
        return Err(AppError::Unauthorized("Invalid token".into()));
    }
    let cookie = format!("clamshell_session={expected}; HttpOnly; SameSite=Lax; Path=/");
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|e| AppError::Internal(e.to_string()))?,
    );
    Ok(resp)
}

#[derive(Serialize)]
struct StatusResp {
    mode: ModeStatus,
    ai_policy: AiPolicy,
    bind_addr: String,
    mcp_token: String,
    local_ips: Vec<String>,
    allowed_roots: Vec<PathBuf>,
}

async fn get_status(State(ctx): State<Arc<AppContext>>) -> Json<StatusResp> {
    let cfg = ctx.config.lock().unwrap().clone();
    let local_ips = sysinfo::Networks::new_with_refreshed_list()
        .iter()
        .flat_map(|(_, data)| data.ip_networks().iter().map(|ip| ip.addr.to_string()))
        .filter(|ip| !ip.starts_with("127.") && !ip.starts_with("::1") && !ip.starts_with("fe80:"))
        .collect();
    Json(StatusResp {
        mode: ctx.mode_engine.status(),
        ai_policy: cfg.ai_policy,
        bind_addr: cfg.bind_addr,
        mcp_token: cfg.mcp_token,
        local_ips,
        allowed_roots: cfg.allowed_roots,
    })
}

#[derive(Deserialize)]
struct ModeReq {
    mode: Mode,
}

async fn post_mode(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<ModeReq>,
) -> Result<Json<ModeStatus>, AppError> {
    let st = match body.mode {
        Mode::Server => ctx.mode_engine.switch_to_server("web_api")?,
        Mode::User => ctx.mode_engine.switch_to_user("web_api")?,
    };
    Ok(Json(st))
}

async fn get_telemetry(State(ctx): State<Arc<AppContext>>) -> Json<Value> {
    let snap = ctx.telemetry.lock().unwrap().snapshot();
    Json(json!(snap))
}

async fn get_processes() -> Json<Value> {
    Json(json!(list_processes()))
}

async fn post_trim(State(ctx): State<Arc<AppContext>>) -> Json<Value> {
    let prof = ctx.config.lock().unwrap().server_profile.clone();
    let report = trim_user_apps(
        &prof.apps_to_trim,
        &prof.apps_allowlist,
        prof.suspend_instead_of_kill,
    );
    let _ = ctx.audit.append(
        "web_api",
        "trim_user_apps",
        &format!("targeted={}", report.targeted_pids.len()),
        true,
    );
    Json(json!(report))
}

async fn post_kill(State(ctx): State<Arc<AppContext>>, Path(pid): Path<u32>) -> Result<Json<Value>, AppError> {
    kill_process(pid)?;
    let _ = ctx.audit.append("web_api", "kill_process", &pid.to_string(), true);
    Ok(Json(json!({ "ok": true })))
}

async fn post_suspend(State(ctx): State<Arc<AppContext>>, Path(pid): Path<u32>) -> Result<Json<Value>, AppError> {
    suspend_process(pid)?;
    let _ = ctx.audit.append("web_api", "suspend_process", &pid.to_string(), true);
    Ok(Json(json!({ "ok": true })))
}

async fn post_resume(State(ctx): State<Arc<AppContext>>, Path(pid): Path<u32>) -> Result<Json<Value>, AppError> {
    resume_process(pid)?;
    let _ = ctx.audit.append("web_api", "resume_process", &pid.to_string(), true);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PriorityReq {
    priority: ProcessPriority,
}

async fn post_priority(
    Path(pid): Path<u32>,
    Json(body): Json<PriorityReq>,
) -> Result<Json<Value>, AppError> {
    set_priority(pid, body.priority)?;
    Ok(Json(json!({ "ok": true })))
}

async fn get_services() -> Result<Json<Value>, AppError> {
    Ok(Json(json!(list_services()?)))
}

#[derive(Deserialize)]
struct ServiceControlReq {
    action: ServiceAction,
}

async fn post_service_control(
    State(ctx): State<Arc<AppContext>>,
    Path(name): Path<String>,
    Json(body): Json<ServiceControlReq>,
) -> Result<Json<Value>, AppError> {
    control_service(&name, body.action)?;
    let _ = ctx.audit.append("web_api", "service_control", &name, true);
    Ok(Json(json!({ "ok": true })))
}

async fn get_tasks() -> Result<Json<Value>, AppError> {
    Ok(Json(json!(list_scheduled_tasks()?)))
}

async fn post_task_run(
    State(ctx): State<Arc<AppContext>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, AppError> {
    run_scheduled_task(&name)?;
    let _ = ctx.audit.append("web_api", "run_task", &name, true);
    Ok(Json(json!({ "ok": true })))
}

async fn get_docker() -> Json<Value> {
    Json(json!(docker_status()))
}

#[derive(Deserialize)]
struct DockerControlReq {
    action: ContainerAction,
}

async fn post_docker_control(
    State(ctx): State<Arc<AppContext>>,
    Path(id): Path<String>,
    Json(body): Json<DockerControlReq>,
) -> Result<Json<Value>, AppError> {
    docker_control(&id, body.action)?;
    let _ = ctx.audit.append("web_api", "docker_control", &id, true);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct TailQuery {
    tail: Option<usize>,
}

async fn get_docker_logs(
    Path(id): Path<String>,
    Query(q): Query<TailQuery>,
) -> Result<Json<Value>, AppError> {
    let logs = docker_logs(&id, q.tail.unwrap_or(100))?;
    Ok(Json(json!({ "logs": logs })))
}

async fn get_wsl() -> Json<Value> {
    Json(json!(wsl_status()))
}

#[derive(Deserialize)]
struct WslControlReq {
    name: String,
    action: WslAction,
}

async fn post_wsl_control(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<WslControlReq>,
) -> Result<Json<Value>, AppError> {
    wsl_control(&body.name, body.action)?;
    let _ = ctx.audit.append("web_api", "wsl_control", &body.name, true);
    Ok(Json(json!({ "ok": true })))
}

async fn get_storage() -> Result<Json<Value>, AppError> {
    Ok(Json(json!(storage_overview()?)))
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
}

async fn get_files_list(
    State(ctx): State<Arc<AppContext>>,
    Query(q): Query<PathQuery>,
) -> Result<Json<Value>, AppError> {
    let roots = ctx.config.lock().unwrap().allowed_roots.clone();
    let target = q
        .path
        .map(PathBuf::from)
        .unwrap_or_else(|| roots.first().cloned().unwrap_or_default());
    Ok(Json(json!({
        "path": target,
        "entries": list_dir(&roots, &target)?
    })))
}

async fn get_files_read(
    State(ctx): State<Arc<AppContext>>,
    Query(q): Query<PathQuery>,
) -> Result<Json<Value>, AppError> {
    let roots = ctx.config.lock().unwrap().allowed_roots.clone();
    let target = PathBuf::from(q.path.ok_or_else(|| AppError::BadRequest("path required".into()))?);
    let content = read_file_text(&roots, &target)?;
    Ok(Json(json!({ "content": content })))
}

#[derive(Deserialize)]
struct WriteFileReq {
    path: String,
    content: String,
}

async fn post_files_write(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<WriteFileReq>,
) -> Result<Json<Value>, AppError> {
    let roots = ctx.config.lock().unwrap().allowed_roots.clone();
    write_file_text(&roots, &PathBuf::from(&body.path), &body.content)?;
    let _ = ctx.audit.append("web_api", "file_write", &body.path, true);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct DeleteFileReq {
    path: String,
}

async fn post_files_delete(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<DeleteFileReq>,
) -> Result<Json<Value>, AppError> {
    let roots = ctx.config.lock().unwrap().allowed_roots.clone();
    delete_path(&roots, &PathBuf::from(&body.path))?;
    let _ = ctx.audit.append("web_api", "file_delete", &body.path, true);
    Ok(Json(json!({ "ok": true })))
}

async fn get_network() -> Result<Json<Value>, AppError> {
    Ok(Json(json!(network_overview()?)))
}

async fn get_firewall() -> Result<Json<Value>, AppError> {
    Ok(Json(json!(list_firewall_rules()?)))
}

#[derive(Deserialize)]
struct FirewallToggleReq {
    name: String,
    enabled: bool,
}

async fn post_firewall_toggle(
    State(ctx): State<Arc<AppContext>>,
    Json(body): Json<FirewallToggleReq>,
) -> Result<Json<Value>, AppError> {
    toggle_firewall_rule(&body.name, body.enabled)?;
    let _ = ctx.audit.append("web_api", "firewall_toggle", &body.name, true);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct EventLogQuery {
    channel: Option<String>,
    limit: Option<usize>,
}

async fn get_event_logs(Query(q): Query<EventLogQuery>) -> Result<Json<Value>, AppError> {
    let entries = query_event_logs(
        q.channel.as_deref().unwrap_or("System"),
        q.limit.unwrap_or(50),
    )?;
    Ok(Json(json!(entries)))
}

#[derive(Deserialize)]
struct AuditQuery {
    limit: Option<usize>,
}

async fn get_audit_logs(
    State(ctx): State<Arc<AppContext>>,
    Query(q): Query<AuditQuery>,
) -> Result<Json<Value>, AppError> {
    Ok(Json(json!(ctx.audit.tail(q.limit.unwrap_or(100))?)))
}

async fn post_power(
    State(ctx): State<Arc<AppContext>>,
    Path(action): Path<String>,
) -> Result<Json<Value>, AppError> {
    match action.as_str() {
        "screen_off" => ctx.power.screen_off()?,
        "lock" => WinPowerOps::lock()?,
        "sleep" => WinPowerOps::sleep()?,
        "reboot" => WinPowerOps::reboot()?,
        "shutdown" => WinPowerOps::shutdown()?,
        _ => return Err(AppError::BadRequest(format!("Unknown power action: {action}"))),
    }
    let _ = ctx.audit.append("web_api", "power", &action, true);
    Ok(Json(json!({ "ok": true })))
}

async fn get_profile(State(ctx): State<Arc<AppContext>>) -> Json<ServerProfileConfig> {
    Json(ctx.config.lock().unwrap().server_profile.clone())
}

async fn post_profile(
    State(ctx): State<Arc<AppContext>>,
    Json(profile): Json<ServerProfileConfig>,
) -> Result<Json<ServerProfileConfig>, AppError> {
    let mut cfg = ctx.config.lock().unwrap();
    cfg.server_profile = profile.clone();
    ctx.store.save_config(&cfg)?;
    let _ = ctx.audit.append("web_api", "update_profile", "server_profile", true);
    Ok(Json(profile))
}

async fn ws_telemetry(
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
    State(ctx): State<Arc<AppContext>>,
) -> Result<Response, AppError> {
    check_ws_origin(&headers)?;
    Ok(ws.on_upgrade(move |mut socket| async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            interval.tick().await;
            let payload = {
                let snap = ctx.telemetry.lock().unwrap().snapshot();
                let mode = ctx.mode_engine.status();
                json!({ "telemetry": snap, "mode": mode }).to_string()
            };
            if socket.send(Message::Text(payload.into())).await.is_err() {
                break;
            }
        }
    }))
}

#[derive(Deserialize)]
struct TermQuery {
    shell: Option<String>,
}

async fn ws_terminal(
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
    State(ctx): State<Arc<AppContext>>,
    Query(q): Query<TermQuery>,
) -> Result<Response, AppError> {
    check_ws_origin(&headers)?;
    let _ = ctx.audit.append(
        "web_api",
        "ws_terminal",
        q.shell.as_deref().unwrap_or("powershell"),
        true,
    );
    Ok(ws.on_upgrade(move |socket| handle_terminal_ws(socket, q.shell)))
}
