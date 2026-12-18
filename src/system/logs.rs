use serde::Serialize;

use crate::error::AppError;
use crate::system::bg_command;

#[derive(Debug, Clone, Serialize)]
pub struct EventLogEntry {
    pub time: String,
    pub level: String,
    pub provider: String,
    pub message: String,
}

pub fn query_event_logs(channel: &str, limit: usize) -> Result<Vec<EventLogEntry>, AppError> {
    let safe_channel = match channel {
        "System" | "Application" | "Security" => channel,
        _ => "System",
    };
    let count = limit.clamp(1, 200);
    let script = format!(
        "Get-WinEvent -LogName '{safe_channel}' -MaxEvents {count} -ErrorAction SilentlyContinue | Select-Object TimeCreated,LevelDisplayName,ProviderName,Message | ConvertTo-Json -Compress"
    );
    let out = bg_command("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| AppError::Internal(format!("Get-WinEvent failed: {e}")))?;
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if raw.is_empty() {
        return Ok(vec![]);
    }
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    let arr = match val {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(_) => vec![val],
        _ => vec![],
    };
    Ok(arr
        .into_iter()
        .map(|v| EventLogEntry {
            time: v["TimeCreated"].as_str().unwrap_or("").to_string(),
            level: v["LevelDisplayName"].as_str().unwrap_or("Info").to_string(),
            provider: v["ProviderName"].as_str().unwrap_or("").to_string(),
            message: v["Message"].as_str().unwrap_or("").to_string(),
        })
        .collect())
}
