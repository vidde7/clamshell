use axum::Json;
use serde_json::{json, Value};

pub async fn openapi_json() -> Json<Value> {
    Json(json!({
        "openapi": "3.0.3",
        "info": {
            "title": "Clamshell Control Plane API",
            "version": "0.1.0",
            "description": "Windows laptop Server/User mode switcher, full server admin panel, and external AI MCP control plane."
        },
        "components": {
            "securitySchemes": {
                "BearerAuth": {
                    "type": "http",
                    "scheme": "bearer"
                }
            }
        },
        "security": [{ "BearerAuth": [] }],
        "paths": {
            "/api/status": { "get": { "summary": "Get mode, elevation, and config summary" } },
            "/api/mode": { "post": { "summary": "Switch between server and user mode" } },
            "/api/telemetry": { "get": { "summary": "Get live system telemetry snapshot" } },
            "/api/processes": { "get": { "summary": "List running processes" } },
            "/api/processes/trim": { "post": { "summary": "Trim configured user apps" } },
            "/api/processes/{pid}/kill": { "post": { "summary": "Terminate a process" } },
            "/api/processes/{pid}/suspend": { "post": { "summary": "Suspend a process" } },
            "/api/processes/{pid}/resume": { "post": { "summary": "Resume a process" } },
            "/api/services": { "get": { "summary": "List Windows services" } },
            "/api/services/{name}/control": { "post": { "summary": "Start, stop, or restart a Windows service" } },
            "/api/tasks": { "get": { "summary": "List scheduled tasks" } },
            "/api/tasks/{name}/run": { "post": { "summary": "Run a scheduled task" } },
            "/api/docker": { "get": { "summary": "List Docker containers" } },
            "/api/docker/{id}/control": { "post": { "summary": "Control a Docker container" } },
            "/api/docker/{id}/logs": { "get": { "summary": "Get Docker container logs" } },
            "/api/wsl": { "get": { "summary": "List WSL2 distros" } },
            "/api/wsl/control": { "post": { "summary": "Control WSL2 distros" } },
            "/api/storage": { "get": { "summary": "List storage volumes" } },
            "/api/files/list": { "get": { "summary": "List files in sandboxed directory" } },
            "/api/files/read": { "get": { "summary": "Read text file in sandboxed directory" } },
            "/api/files/write": { "post": { "summary": "Write text file in sandboxed directory" } },
            "/api/files/delete": { "post": { "summary": "Delete file/dir in sandboxed directory" } },
            "/api/network": { "get": { "summary": "List network adapters and listening ports" } },
            "/api/firewall": { "get": { "summary": "List Windows firewall rules" } },
            "/api/firewall/toggle": { "post": { "summary": "Enable or disable a Windows firewall rule" } },
            "/api/logs/events": { "get": { "summary": "Query Windows Event Logs" } },
            "/api/logs/audit": { "get": { "summary": "Tail Clamshell audit log" } },
            "/api/power/{action}": { "post": { "summary": "Trigger screen_off, lock, sleep, reboot, or shutdown" } },
            "/mcp": { "post": { "summary": "MCP Streamable HTTP JSON-RPC endpoint" } }
        }
    }))
}
