use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::system::power::WinPowerOps;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub state: String,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScheduledTaskInfo {
    pub name: String,
    pub state: String,
    pub next_run: String,
}

pub fn parse_sc_query_output(output: &str) -> Vec<ServiceInfo> {
    let mut services = Vec::new();
    let mut current: Option<ServiceInfo> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("SERVICE_NAME:") {
            if let Some(svc) = current.take() {
                services.push(svc);
            }
            current = Some(ServiceInfo {
                name: rest.trim().to_string(),
                display_name: String::new(),
                state: String::new(),
                pid: None,
            });
        } else if let Some(svc) = current.as_mut() {
            if let Some(rest) = trimmed.strip_prefix("DISPLAY_NAME:") {
                svc.display_name = rest.trim().to_string();
            } else if trimmed.starts_with("STATE") {
                if let Some(after_colon) = trimmed.split(':').nth(1) {
                    svc.state = after_colon
                        .split_whitespace()
                        .last()
                        .unwrap_or("")
                        .to_string();
                }
            } else if trimmed.starts_with("PID") {
                if let Some(after_colon) = trimmed.split(':').nth(1) {
                    if let Ok(pid) = after_colon.trim().parse::<u32>() {
                        if pid > 0 {
                            svc.pid = Some(pid);
                        }
                    }
                }
            }
        }
    }
    if let Some(svc) = current {
        services.push(svc);
    }
    services
}

pub fn list_services() -> Result<Vec<ServiceInfo>, AppError> {
    let out = Command::new("sc.exe")
        .args(["queryex", "type=", "service", "state=", "all"])
        .output()
        .map_err(|e| AppError::Internal(format!("sc.exe failed: {e}")))?;
    Ok(parse_sc_query_output(&String::from_utf8_lossy(&out.stdout)))
}

pub fn control_service(name: &str, action: ServiceAction) -> Result<(), AppError> {
    if !WinPowerOps::is_elevated() {
        return Err(AppError::ElevationRequired(format!(
            "Controlling Windows service '{name}' requires Administrator privileges"
        )));
    }
    if name.trim().is_empty() || name.contains(['&', '|', ';', '"']) {
        return Err(AppError::BadRequest("Invalid service name".into()));
    }
    match action {
        ServiceAction::Start => run_sc(&["start", name]),
        ServiceAction::Stop => run_sc(&["stop", name]),
        ServiceAction::Restart => {
            let _ = run_sc(&["stop", name]);
            std::thread::sleep(std::time::Duration::from_millis(600));
            run_sc(&["start", name])
        }
    }
}

fn run_sc(args: &[&str]) -> Result<(), AppError> {
    let out = Command::new("sc.exe")
        .args(args)
        .output()
        .map_err(|e| AppError::Internal(format!("sc.exe {:?}: {e}", args)))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout);
        return Err(AppError::Internal(format!("sc.exe {:?} failed: {msg}", args)));
    }
    Ok(())
}

pub fn list_scheduled_tasks() -> Result<Vec<ScheduledTaskInfo>, AppError> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-ScheduledTask | Where-Object {$_.TaskPath -eq '\\' -or $_.TaskPath -like '\\LapServ*'} | Select-Object TaskName,State | ConvertTo-Json -Compress",
        ])
        .output()
        .map_err(|e| AppError::Internal(format!("Get-ScheduledTask failed: {e}")))?;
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
        .map(|v| ScheduledTaskInfo {
            name: v["TaskName"].as_str().unwrap_or("").to_string(),
            state: format!("{}", v["State"]),
            next_run: String::new(),
        })
        .collect())
}

pub fn run_scheduled_task(name: &str) -> Result<(), AppError> {
    if !WinPowerOps::is_elevated() {
        return Err(AppError::ElevationRequired(
            "Running scheduled tasks requires Administrator privileges".into(),
        ));
    }
    let out = Command::new("schtasks.exe")
        .args(["/Run", "/TN", name])
        .output()
        .map_err(|e| AppError::Internal(format!("schtasks failed: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Internal(
            String::from_utf8_lossy(&out.stderr).to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sc_query_output() {
        let sample = "\
SERVICE_NAME: wuauserv\r\n\
DISPLAY_NAME: Windows Update\r\n\
        TYPE               : 20  WIN32_SHARE_PROCESS\r\n\
        STATE              : 4  RUNNING\r\n\
        PID                : 1234\r\n\r\n\
SERVICE_NAME: Spooler\r\n\
DISPLAY_NAME: Print Spooler\r\n\
        STATE              : 1  STOPPED\r\n\
        PID                : 0\r\n";
        let list = parse_sc_query_output(sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "wuauserv");
        assert_eq!(list[0].state, "RUNNING");
        assert_eq!(list[0].pid, Some(1234));
        assert_eq!(list[1].name, "Spooler");
        assert_eq!(list[1].state, "STOPPED");
        assert_eq!(list[1].pid, None);
    }
}
