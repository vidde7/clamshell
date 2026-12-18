use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SC_MONITORPOWER, SMTO_ABORTIFHUNG, WM_SYSCOMMAND,
};

use crate::config::{PowerSnapshot, ServerProfileConfig};
use crate::error::AppError;

pub trait PowerOps: Send + Sync {
    fn is_elevated(&self) -> bool;
    fn snapshot_power(&self) -> Result<PowerSnapshot, AppError>;
    fn apply_server_power(&self, profile: &ServerProfileConfig) -> Result<(), AppError>;
    fn restore_power(&self, snapshot: &PowerSnapshot) -> Result<(), AppError>;
    fn screen_off(&self) -> Result<(), AppError>;
}

pub struct WinPowerOps;

impl WinPowerOps {
    pub fn is_elevated() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION::default();
            let mut ret_len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut elevation as *mut _ as *mut _),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && elevation.TokenIsElevated != 0
        }
    }

    pub fn parse_active_scheme(output: &str) -> Result<String, AppError> {
        for token in output.split_whitespace() {
            let t = token.trim();
            if t.len() == 36 && t.chars().filter(|c| *c == '-').count() == 4 {
                return Ok(t.to_string());
            }
        }
        Err(AppError::Internal("Could not parse active power scheme GUID".into()))
    }

    fn run_powercfg(args: &[&str]) -> Result<String, AppError> {
        let out = Command::new("powercfg")
            .args(args)
            .output()
            .map_err(|e| AppError::Internal(format!("powercfg failed: {e}")))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(AppError::Internal(format!("powercfg {:?} error: {err}", args)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    fn query_ac_index(scheme: &str, subgroup: &str, setting: &str) -> Option<u32> {
        let out = Self::run_powercfg(&["/query", scheme, subgroup, setting]).ok()?;
        for line in out.lines() {
            let lower = line.to_ascii_lowercase();
            if lower.contains("current ac power setting index:") {
                if let Some(hex) = line.split(':').nth(1) {
                    let trimmed = hex.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(val) = u32::from_str_radix(trimmed, 16) {
                        return Some(val);
                    }
                }
            }
        }
        None
    }

    pub fn lock() -> Result<(), AppError> {
        let st = Command::new("rundll32.exe")
            .args(["user32.dll,LockWorkStation"])
            .status()
            .map_err(|e| AppError::Internal(format!("lock workstation: {e}")))?;
        if !st.success() {
            return Err(AppError::Internal("LockWorkStation failed".into()));
        }
        Ok(())
    }

    pub fn sleep() -> Result<(), AppError> {
        let st = Command::new("rundll32.exe")
            .args(["powrprof.dll,SetSuspendState", "0,1,0"])
            .status()
            .map_err(|e| AppError::Internal(format!("sleep: {e}")))?;
        if !st.success() {
            return Err(AppError::Internal("Sleep command failed".into()));
        }
        Ok(())
    }

    pub fn reboot() -> Result<(), AppError> {
        let st = Command::new("shutdown.exe")
            .args(["/r", "/t", "2"])
            .status()
            .map_err(|e| AppError::Internal(format!("reboot: {e}")))?;
        if !st.success() {
            return Err(AppError::ElevationRequired("Reboot failed or requires elevation".into()));
        }
        Ok(())
    }

    pub fn shutdown() -> Result<(), AppError> {
        let st = Command::new("shutdown.exe")
            .args(["/s", "/t", "2"])
            .status()
            .map_err(|e| AppError::Internal(format!("shutdown: {e}")))?;
        if !st.success() {
            return Err(AppError::ElevationRequired("Shutdown failed or requires elevation".into()));
        }
        Ok(())
    }
}

impl PowerOps for WinPowerOps {
    fn is_elevated(&self) -> bool {
        Self::is_elevated()
    }

    fn snapshot_power(&self) -> Result<PowerSnapshot, AppError> {
        let out = Self::run_powercfg(&["/getactivescheme"])?;
        let guid = Self::parse_active_scheme(&out)?;
        Ok(PowerSnapshot {
            standby_timeout_ac_secs: Self::query_ac_index(&guid, "SUB_SLEEP", "STANDBYIDLE"),
            monitor_timeout_ac_secs: Self::query_ac_index(&guid, "SUB_VIDEO", "VIDEOIDLE"),
            lid_action_ac: Self::query_ac_index(&guid, "SUB_BUTTONS", "LIDACTION"),
            max_cpu_pct_ac: Self::query_ac_index(&guid, "SUB_PROCESSOR", "PROCTHROTTLEMAX"),
            active_scheme_guid: guid,
        })
    }

    fn apply_server_power(&self, profile: &ServerProfileConfig) -> Result<(), AppError> {
        if !self.is_elevated() {
            return Err(AppError::ElevationRequired(
                "Changing Windows power/lid settings requires Administrator privileges".into(),
            ));
        }
        let out = Self::run_powercfg(&["/getactivescheme"])?;
        let guid = Self::parse_active_scheme(&out)?;
        if profile.never_sleep_ac {
            Self::run_powercfg(&["/change", "standby-timeout-ac", "0"])?;
        }
        if profile.lid_close_do_nothing_ac {
            Self::run_powercfg(&["/setacvalueindex", &guid, "SUB_BUTTONS", "LIDACTION", "0"])?;
        }
        if let Some(pct) = profile.max_cpu_pct_ac {
            let val = pct.clamp(10, 100).to_string();
            Self::run_powercfg(&["/setacvalueindex", &guid, "SUB_PROCESSOR", "PROCTHROTTLEMAX", &val])?;
        }
        Self::run_powercfg(&["/setactive", &guid])?;
        Ok(())
    }

    fn restore_power(&self, snapshot: &PowerSnapshot) -> Result<(), AppError> {
        if !self.is_elevated() {
            return Err(AppError::ElevationRequired(
                "Restoring Windows power/lid settings requires Administrator privileges".into(),
            ));
        }
        let guid = &snapshot.active_scheme_guid;
        if let Some(v) = snapshot.standby_timeout_ac_secs {
            let secs = v.to_string();
            Self::run_powercfg(&["/setacvalueindex", guid, "SUB_SLEEP", "STANDBYIDLE", &secs])?;
        }
        if let Some(v) = snapshot.monitor_timeout_ac_secs {
            let secs = v.to_string();
            Self::run_powercfg(&["/setacvalueindex", guid, "SUB_VIDEO", "VIDEOIDLE", &secs])?;
        }
        if let Some(v) = snapshot.lid_action_ac {
            let s = v.to_string();
            Self::run_powercfg(&["/setacvalueindex", guid, "SUB_BUTTONS", "LIDACTION", &s])?;
        }
        if let Some(v) = snapshot.max_cpu_pct_ac {
            let s = v.to_string();
            Self::run_powercfg(&["/setacvalueindex", guid, "SUB_PROCESSOR", "PROCTHROTTLEMAX", &s])?;
        }
        Self::run_powercfg(&["/setactive", guid])?;
        Ok(())
    }

    fn screen_off(&self) -> Result<(), AppError> {
        unsafe {
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SYSCOMMAND,
                WPARAM(SC_MONITORPOWER as usize),
                LPARAM(2),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_powercfg_active_scheme() {
        let sample = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\r\n";
        let guid = WinPowerOps::parse_active_scheme(sample).unwrap();
        assert_eq!(guid, "381b4222-f694-41f0-9685-ff5bb260df2e");
    }
}
