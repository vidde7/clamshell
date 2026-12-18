use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ContainerInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DockerOverview {
    pub available: bool,
    pub containers: Vec<ContainerInfo>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WslDistro {
    pub name: String,
    pub state: String,
    pub version: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WslOverview {
    pub available: bool,
    pub distros: Vec<WslDistro>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WslAction {
    Start,
    Terminate,
    ShutdownAll,
}

pub fn parse_docker_ps_json(output: &str) -> Vec<ContainerInfo> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).ok()?;
            Some(ContainerInfo {
                id: v["ID"].as_str().unwrap_or("").to_string(),
                name: v["Names"].as_str().unwrap_or("").to_string(),
                image: v["Image"].as_str().unwrap_or("").to_string(),
                state: v["State"].as_str().unwrap_or("").to_string(),
                status: v["Status"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect()
}

pub fn parse_wsl_list_utf16(bytes: &[u8]) -> Vec<WslDistro> {
    let text = if bytes.len() >= 2 && bytes.len() % 2 == 0 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).to_string()
    };

    let cleaned = text.trim_start_matches('\u{feff}');
    let mut out = Vec::new();
    for line in cleaned.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_default = trimmed.starts_with('*');
        let rest = trimmed.trim_start_matches('*').trim();
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.len() >= 3 {
            out.push(WslDistro {
                name: parts[0].to_string(),
                state: parts[1].to_string(),
                version: parts[2].to_string(),
                is_default,
            });
        }
    }
    out
}

pub fn docker_status() -> DockerOverview {
    match Command::new("docker")
        .args(["ps", "-a", "--format", "{{json .}}"])
        .output()
    {
        Ok(out) if out.status.success() => DockerOverview {
            available: true,
            containers: parse_docker_ps_json(&String::from_utf8_lossy(&out.stdout)),
        },
        _ => DockerOverview {
            available: false,
            containers: vec![],
        },
    }
}

pub fn docker_control(id: &str, action: ContainerAction) -> Result<(), AppError> {
    let verb = match action {
        ContainerAction::Start => "start",
        ContainerAction::Stop => "stop",
        ContainerAction::Restart => "restart",
    };
    let out = Command::new("docker")
        .args([verb, id])
        .output()
        .map_err(|e| AppError::Internal(format!("docker {verb} failed: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Internal(
            String::from_utf8_lossy(&out.stderr).to_string(),
        ));
    }
    Ok(())
}

pub fn docker_logs(id: &str, tail: usize) -> Result<String, AppError> {
    let tail_str = tail.min(2000).to_string();
    let out = Command::new("docker")
        .args(["logs", "--tail", &tail_str, id])
        .output()
        .map_err(|e| AppError::Internal(format!("docker logs failed: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Internal(
            String::from_utf8_lossy(&out.stderr).to_string(),
        ));
    }
    let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(combined)
}

pub fn wsl_status() -> WslOverview {
    match Command::new("wsl.exe").args(["--list", "--verbose"]).output() {
        Ok(out) if out.status.success() => WslOverview {
            available: true,
            distros: parse_wsl_list_utf16(&out.stdout),
        },
        _ => WslOverview {
            available: false,
            distros: vec![],
        },
    }
}

pub fn wsl_control(name: &str, action: WslAction) -> Result<(), AppError> {
    let mut cmd = Command::new("wsl.exe");
    match action {
        WslAction::Start => {
            cmd.args(["-d", name, "--", "true"]);
        }
        WslAction::Terminate => {
            cmd.args(["--terminate", name]);
        }
        WslAction::ShutdownAll => {
            cmd.arg("--shutdown");
        }
    }
    let out = cmd
        .output()
        .map_err(|e| AppError::Internal(format!("wsl.exe failed: {e}")))?;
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
    fn test_parse_docker_ps_json() {
        let sample = "{\"ID\":\"abc123\",\"Names\":\"caddy\",\"Image\":\"caddy:2\",\"State\":\"running\",\"Status\":\"Up 2 hours\"}\n";
        let list = parse_docker_ps_json(sample);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "caddy");
        assert_eq!(list[0].state, "running");
    }

    #[test]
    fn test_parse_wsl_list_utf16() {
        let text = "  NAME            STATE           VERSION\r\n* Ubuntu          Running         2\r\n  Alpine          Stopped         2\r\n";
        let mut bytes = Vec::new();
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let distros = parse_wsl_list_utf16(&bytes);
        assert_eq!(distros.len(), 2);
        assert_eq!(distros[0].name, "Ubuntu");
        assert!(distros[0].is_default);
        assert_eq!(distros[0].state, "Running");
        assert_eq!(distros[1].name, "Alpine");
        assert!(!distros[1].is_default);
    }
}
