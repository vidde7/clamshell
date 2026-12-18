use std::time::Instant;

use serde::Serialize;
use sysinfo::{Disks, Networks, System};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Debug, Clone, Serialize)]
pub struct DiskSnapshot {
    pub name: String,
    pub mount_point: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatterySnapshot {
    pub ac_online: bool,
    pub charge_pct: Option<u8>,
    pub charging: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetrySnapshot {
    pub hostname: String,
    pub os_version: String,
    pub uptime_secs: u64,
    pub cpu_total_pct: f32,
    pub cpu_cores_pct: Vec<f32>,
    pub total_memory_bytes: u64,
    pub used_memory_bytes: u64,
    pub total_swap_bytes: u64,
    pub used_swap_bytes: u64,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    pub disks: Vec<DiskSnapshot>,
    pub battery: Option<BatterySnapshot>,
    pub gpu_summary: Option<String>,
    pub temp_celsius: Option<f32>,
}

pub struct TelemetryCollector {
    sys: System,
    networks: Networks,
    disks: Disks,
    last_net_sample: Instant,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();
        let networks = Networks::new_with_refreshed_list();
        let disks = Disks::new_with_refreshed_list();
        Self {
            sys,
            networks,
            disks,
            last_net_sample: Instant::now(),
        }
    }

    pub fn snapshot(&mut self) -> TelemetrySnapshot {
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.networks.refresh(true);
        self.disks.refresh(true);

        let elapsed = self.last_net_sample.elapsed().as_secs_f64().max(0.1);
        self.last_net_sample = Instant::now();

        let (rx_total, tx_total): (u64, u64) = self
            .networks
            .iter()
            .fold((0, 0), |(rx, tx), (_, data)| (rx + data.received(), tx + data.transmitted()));

        let disks = self
            .disks
            .iter()
            .map(|d| DiskSnapshot {
                name: d.name().to_string_lossy().to_string(),
                mount_point: d.mount_point().to_string_lossy().to_string(),
                total_bytes: d.total_space(),
                available_bytes: d.available_space(),
            })
            .collect();

        TelemetrySnapshot {
            hostname: System::host_name().unwrap_or_else(|| "windows-host".into()),
            os_version: System::long_os_version().unwrap_or_else(|| "Windows".into()),
            uptime_secs: System::uptime(),
            cpu_total_pct: self.sys.global_cpu_usage(),
            cpu_cores_pct: self.sys.cpus().iter().map(|c| c.cpu_usage()).collect(),
            total_memory_bytes: self.sys.total_memory(),
            used_memory_bytes: self.sys.used_memory(),
            total_swap_bytes: self.sys.total_swap(),
            used_swap_bytes: self.sys.used_swap(),
            net_rx_bytes_per_sec: (rx_total as f64 / elapsed) as u64,
            net_tx_bytes_per_sec: (tx_total as f64 / elapsed) as u64,
            disks,
            battery: read_battery_status(),
            gpu_summary: None,
            temp_celsius: None,
        }
    }
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

fn read_battery_status() -> Option<BatterySnapshot> {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_err() {
            return None;
        }
        // 128 = no system battery (desktop)
        if sps.BatteryFlag == 128 {
            return Some(BatterySnapshot {
                ac_online: sps.ACLineStatus == 1,
                charge_pct: None,
                charging: false,
            });
        }
        Some(BatterySnapshot {
            ac_online: sps.ACLineStatus == 1,
            charge_pct: if sps.BatteryLifePercent <= 100 {
                Some(sps.BatteryLifePercent)
            } else {
                None
            },
            charging: (sps.BatteryFlag & 8) != 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_telemetry_snapshot_populates_cpu_and_mem() {
        let mut c = TelemetryCollector::new();
        let snap = c.snapshot();
        assert!(snap.total_memory_bytes > 0);
        assert!(!snap.cpu_cores_pct.is_empty());
    }
}
