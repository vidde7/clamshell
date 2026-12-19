use serde::Serialize;
use sysinfo::Networks;

use crate::error::AppError;
use crate::system::bg_command;
use crate::system::power::WinPowerOps;

#[derive(Debug, Clone, Serialize)]
pub struct AdapterInfo {
    pub name: String,
    pub mac: String,
    pub ips: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PortEntry {
    pub protocol: String,
    pub local_addr: String,
    pub state: String,
    pub pid: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirewallRule {
    pub name: String,
    pub enabled: bool,
    pub direction: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkOverview {
    pub adapters: Vec<AdapterInfo>,
    pub listening_ports: Vec<PortEntry>,
}

pub fn parse_netstat_ano(output: &str) -> Vec<PortEntry> {
    let mut out = Vec::new();
    for line in output.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && (parts[0] == "TCP" || parts[0] == "UDP") {
            let pid_str = parts.last().copied().unwrap_or("0");
            let pid = pid_str.parse::<u32>().unwrap_or(0);
            let state = if parts[0] == "TCP" && parts.len() >= 5 {
                parts[3].to_string()
            } else {
                "OPEN".to_string()
            };
            if parts[0] == "UDP" || state == "LISTENING" {
                out.push(PortEntry {
                    protocol: parts[0].to_string(),
                    local_addr: parts[1].to_string(),
                    state,
                    pid,
                });
            }
        }
    }
    out
}

pub fn network_overview() -> Result<NetworkOverview, AppError> {
    let networks = Networks::new_with_refreshed_list();
    let adapters = networks
        .iter()
        .map(|(name, data)| AdapterInfo {
            name: name.to_string(),
            mac: data.mac_address().to_string(),
            ips: data.ip_networks().iter().map(|ip| ip.to_string()).collect(),
        })
        .collect();

    let out = bg_command("netstat.exe")
        .args(["-ano"])
        .output()
        .map_err(|e| AppError::Internal(format!("netstat failed: {e}")))?;
    let listening_ports = parse_netstat_ano(&String::from_utf8_lossy(&out.stdout));

    Ok(NetworkOverview {
        adapters,
        listening_ports,
    })
}

pub fn list_firewall_rules() -> Result<Vec<FirewallRule>, AppError> {
    let out = bg_command("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-NetFirewallRule | Select-Object -First 150 DisplayName,Enabled,Direction,Action | ConvertTo-Json -Compress",
        ])
        .output()
        .map_err(|e| AppError::Internal(format!("Get-NetFirewallRule failed: {e}")))?;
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
        .map(|v| FirewallRule {
            name: v["DisplayName"].as_str().unwrap_or("").to_string(),
            enabled: v["Enabled"].as_i64().unwrap_or(0) == 1
                || v["Enabled"].as_bool().unwrap_or(false),
            direction: format!("{}", v["Direction"]),
            action: format!("{}", v["Action"]),
        })
        .collect())
}

pub fn toggle_firewall_rule(name: &str, enabled: bool) -> Result<(), AppError> {
    if !WinPowerOps::is_elevated() {
        return Err(AppError::ElevationRequired(
            "Modifying Windows Firewall rules requires Administrator privileges".into(),
        ));
    }
    let cmdlet = if enabled {
        "Enable-NetFirewallRule"
    } else {
        "Disable-NetFirewallRule"
    };
    let script = format!("{cmdlet} -DisplayName $env:CLAMSHELL_FW_NAME");
    let out = bg_command("powershell")
        .env("CLAMSHELL_FW_NAME", name)
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| AppError::Internal(format!("firewall toggle failed: {e}")))?;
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
    fn test_parse_netstat_ano() {
        let sample = "\
  Proto  Local Address          Foreign Address        State           PID\r\n\
  TCP    0.0.0.0:8420           0.0.0.0:0              LISTENING       4321\r\n\
  UDP    0.0.0.0:5353           *:*                                    1111\r\n";
        let ports = parse_netstat_ano(sample);
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].protocol, "TCP");
        assert_eq!(ports[0].local_addr, "0.0.0.0:8420");
        assert_eq!(ports[0].pid, 4321);
        assert_eq!(ports[1].protocol, "UDP");
        assert_eq!(ports[1].pid, 1111);
    }
}
