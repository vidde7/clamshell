use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::error::AppError;
use crate::server::AppContext;
use crate::system::docker_wsl::{
    docker_control, docker_logs, docker_status, wsl_control, wsl_status, ContainerAction, WslAction,
};
use crate::system::logs::query_event_logs;
use crate::system::network::{list_firewall_rules, network_overview, toggle_firewall_rule};
use crate::system::power::WinPowerOps;
use crate::system::processes::{kill_process, list_processes, trim_user_apps};
use crate::system::services::{control_service, list_services, ServiceAction};
use crate::system::storage::{delete_path, list_dir, read_file_text, storage_overview, write_file_text};

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_status",
            "description": "Get current mode (server/user), elevation status, and AI policy.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "get_telemetry",
            "description": "Get live CPU, memory, disk, network, and battery telemetry.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "switch_mode",
            "description": "Switch the laptop between 'server' mode and 'user' mode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["server", "user"] }
                },
                "required": ["mode"]
            }
        },
        {
            "name": "trim_user_apps",
            "description": "Close or suspend configured non-essential user apps.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_processes",
            "description": "List running processes sorted by memory usage.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "kill_process",
            "description": "Terminate a process by PID (requires full_admin policy).",
            "inputSchema": {
                "type": "object",
                "properties": { "pid": { "type": "integer" } },
                "required": ["pid"]
            }
        },
        {
            "name": "list_services",
            "description": "List Windows services and their states.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "service_control",
            "description": "Start, stop, or restart a Windows service.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "action": { "type": "string", "enum": ["start", "stop", "restart"] }
                },
                "required": ["name", "action"]
            }
        },
        {
            "name": "list_docker",
            "description": "List Docker containers if Docker is installed.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "docker_control",
            "description": "Start, stop, or restart a Docker container.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "action": { "type": "string", "enum": ["start", "stop", "restart"] }
                },
                "required": ["id", "action"]
            }
        },
        {
            "name": "get_docker_logs",
            "description": "Tail logs of a Docker container.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "tail": { "type": "integer" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "list_wsl",
            "description": "List WSL2 distributions.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "wsl_control",
            "description": "Start, terminate, or shutdown WSL2 distributions.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "action": { "type": "string", "enum": ["start", "terminate", "shutdown_all"] }
                },
                "required": ["name", "action"]
            }
        },
        {
            "name": "get_storage",
            "description": "List disk volumes and free space.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "file_list",
            "description": "List files inside configured allowed_roots.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } }
            }
        },
        {
            "name": "file_read",
            "description": "Read a UTF-8 text file inside allowed_roots.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        },
        {
            "name": "file_write",
            "description": "Write a text file inside allowed_roots (requires full_admin policy).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }
        },
        {
            "name": "file_delete",
            "description": "Delete a file/dir inside allowed_roots (requires full_admin policy).",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        },
        {
            "name": "get_network",
            "description": "List network adapters and listening TCP/UDP ports.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_firewall",
            "description": "List Windows Firewall rules.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "firewall_toggle",
            "description": "Enable or disable a Windows Firewall rule (requires full_admin policy).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "enabled": { "type": "boolean" }
                },
                "required": ["name", "enabled"]
            }
        },
        {
            "name": "get_event_logs",
            "description": "Query Windows Event Logs (System/Application/Security).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "channel": { "type": "string" },
                    "limit": { "type": "integer" }
                }
            }
        },
        {
            "name": "get_audit_logs",
            "description": "Tail LapServ's internal audit log.",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer" } }
            }
        },
        {
            "name": "screen_off",
            "description": "Turn off the laptop display while keeping the server awake.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "lock_workstation",
            "description": "Lock the Windows workstation.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "power_reboot",
            "description": "Reboot the laptop (requires full_admin policy).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "power_shutdown",
            "description": "Shut down the laptop (requires full_admin policy).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "run_command",
            "description": "Run a PowerShell command (requires full_admin policy).",
            "inputSchema": {
                "type": "object",
                "properties": { "command": { "type": "string" } },
                "required": ["command"]
            }
        }
    ])
}

pub fn dispatch_tool(ctx: &Arc<AppContext>, name: &str, args: &Value) -> Result<Value, AppError> {
    let res = match name {
        "get_status" => json!({
            "mode": ctx.mode_engine.status(),
            "ai_policy": ctx.config.lock().unwrap().ai_policy,
        }),
        "get_telemetry" => json!(ctx.telemetry.lock().unwrap().snapshot()),
        "switch_mode" => {
            let mode = args["mode"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("mode required".into()))?;
            let st = match mode {
                "server" => ctx.mode_engine.switch_to_server("mcp")?,
                "user" => ctx.mode_engine.switch_to_user("mcp")?,
                _ => return Err(AppError::BadRequest("mode must be server or user".into())),
            };
            json!(st)
        }
        "trim_user_apps" => {
            let prof = ctx.config.lock().unwrap().server_profile.clone();
            json!(trim_user_apps(
                &prof.apps_to_trim,
                &prof.apps_allowlist,
                prof.suspend_instead_of_kill
            ))
        }
        "list_processes" => json!(list_processes()),
        "kill_process" => {
            let pid = args["pid"]
                .as_u64()
                .ok_or_else(|| AppError::BadRequest("pid required".into()))? as u32;
            kill_process(pid)?;
            json!({ "ok": true })
        }
        "list_services" => json!(list_services()?),
        "service_control" => {
            let svc = args["name"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("name required".into()))?;
            let act: ServiceAction = serde_json::from_value(args["action"].clone())
                .map_err(|_| AppError::BadRequest("invalid action".into()))?;
            control_service(svc, act)?;
            json!({ "ok": true })
        }
        "list_docker" => json!(docker_status()),
        "docker_control" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("id required".into()))?;
            let act: ContainerAction = serde_json::from_value(args["action"].clone())
                .map_err(|_| AppError::BadRequest("invalid action".into()))?;
            docker_control(id, act)?;
            json!({ "ok": true })
        }
        "get_docker_logs" => {
            let id = args["id"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("id required".into()))?;
            let tail = args["tail"].as_u64().unwrap_or(100) as usize;
            json!({ "logs": docker_logs(id, tail)? })
        }
        "list_wsl" => json!(wsl_status()),
        "wsl_control" => {
            let distro = args["name"].as_str().unwrap_or("");
            let act: WslAction = serde_json::from_value(args["action"].clone())
                .map_err(|_| AppError::BadRequest("invalid action".into()))?;
            wsl_control(distro, act)?;
            json!({ "ok": true })
        }
        "get_storage" => json!(storage_overview()?),
        "file_list" => {
            let roots = ctx.config.lock().unwrap().allowed_roots.clone();
            let p = args["path"]
                .as_str()
                .map(PathBuf::from)
                .unwrap_or_else(|| roots.first().cloned().unwrap_or_default());
            json!(list_dir(&roots, &p)?)
        }
        "file_read" => {
            let roots = ctx.config.lock().unwrap().allowed_roots.clone();
            let p = PathBuf::from(
                args["path"]
                    .as_str()
                    .ok_or_else(|| AppError::BadRequest("path required".into()))?,
            );
            json!({ "content": read_file_text(&roots, &p)? })
        }
        "file_write" => {
            let roots = ctx.config.lock().unwrap().allowed_roots.clone();
            let p = PathBuf::from(
                args["path"]
                    .as_str()
                    .ok_or_else(|| AppError::BadRequest("path required".into()))?,
            );
            let content = args["content"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("content required".into()))?;
            write_file_text(&roots, &p, content)?;
            json!({ "ok": true })
        }
        "file_delete" => {
            let roots = ctx.config.lock().unwrap().allowed_roots.clone();
            let p = PathBuf::from(
                args["path"]
                    .as_str()
                    .ok_or_else(|| AppError::BadRequest("path required".into()))?,
            );
            delete_path(&roots, &p)?;
            json!({ "ok": true })
        }
        "get_network" => json!(network_overview()?),
        "list_firewall" => json!(list_firewall_rules()?),
        "firewall_toggle" => {
            let rule = args["name"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("name required".into()))?;
            let en = args["enabled"]
                .as_bool()
                .ok_or_else(|| AppError::BadRequest("enabled required".into()))?;
            toggle_firewall_rule(rule, en)?;
            json!({ "ok": true })
        }
        "get_event_logs" => {
            let ch = args["channel"].as_str().unwrap_or("System");
            let lim = args["limit"].as_u64().unwrap_or(50) as usize;
            json!(query_event_logs(ch, lim)?)
        }
        "get_audit_logs" => {
            let lim = args["limit"].as_u64().unwrap_or(50) as usize;
            json!(ctx.audit.tail(lim)?)
        }
        "screen_off" => {
            ctx.power.screen_off()?;
            json!({ "ok": true })
        }
        "lock_workstation" => {
            WinPowerOps::lock()?;
            json!({ "ok": true })
        }
        "power_reboot" => {
            WinPowerOps::reboot()?;
            json!({ "ok": true })
        }
        "power_shutdown" => {
            WinPowerOps::shutdown()?;
            json!({ "ok": true })
        }
        "run_command" => {
            let cmd = args["command"]
                .as_str()
                .ok_or_else(|| AppError::BadRequest("command required".into()))?;
            let out = Command::new("powershell")
                .args(["-NoProfile", "-Command", cmd])
                .output()
                .map_err(|e| AppError::Internal(format!("powershell failed: {e}")))?;
            json!({
                "exit_code": out.status.code(),
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
            })
        }
        _ => return Err(AppError::NotFound(format!("Unknown MCP tool: {name}"))),
    };
    let _ = ctx.audit.append("mcp", name, "ok", true);
    Ok(res)
}
