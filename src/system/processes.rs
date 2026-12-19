use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
};

use crate::error::AppError;

const CRITICAL_PROCS: &[&str] = &[
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "memory compression",
    "clamshell.exe",
];

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub memory_bytes: u64,
    pub status: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Low,
    Normal,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrimReport {
    pub targeted_pids: Vec<u32>,
    pub targeted_names: Vec<String>,
    pub errors: Vec<String>,
}

pub fn list_processes() -> Vec<ProcessInfo> {
    let mut sys = System::new_with_specifics(
        RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
    );
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut out: Vec<ProcessInfo> = sys
        .processes()
        .iter()
        .map(|(pid, proc_)| ProcessInfo {
            pid: pid.as_u32(),
            name: proc_.name().to_string_lossy().to_string(),
            cpu_pct: proc_.cpu_usage(),
            memory_bytes: proc_.memory(),
            status: format!("{:?}", proc_.status()),
        })
        .collect();
    out.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
    out
}

fn ensure_safe_target(pid: u32, name: Option<&str>) -> Result<(), AppError> {
    if pid <= 4 || pid == std::process::id() {
        return Err(AppError::Forbidden(format!("Refusing to modify protected PID {pid}")));
    }
    if let Some(n) = name {
        let lower = n.to_ascii_lowercase();
        if CRITICAL_PROCS.contains(&lower.as_str()) {
            return Err(AppError::Forbidden(format!("Refusing to modify critical process {n}")));
        }
    }
    Ok(())
}

fn resolve_safe_process_name(pid: u32) -> Result<String, AppError> {
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    let proc_ = sys
        .process(Pid::from_u32(pid))
        .ok_or_else(|| AppError::NotFound(format!("Process {pid} not found")))?;
    let name = proc_.name().to_string_lossy().to_string();
    ensure_safe_target(pid, Some(&name))?;
    Ok(name)
}

pub fn kill_process(pid: u32) -> Result<(), AppError> {
    let name = resolve_safe_process_name(pid)?;
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    let proc_ = sys
        .process(Pid::from_u32(pid))
        .ok_or_else(|| AppError::NotFound(format!("Process {pid} not found")))?;
    if proc_.kill() {
        Ok(())
    } else {
        Err(AppError::ElevationRequired(format!(
            "Could not terminate PID {pid} ({name}); may require elevation"
        )))
    }
}

pub fn suspend_process(pid: u32) -> Result<(), AppError> {
    let _ = resolve_safe_process_name(pid)?;
    nt_suspend_resume(pid, true)
}

pub fn resume_process(pid: u32) -> Result<(), AppError> {
    let _ = resolve_safe_process_name(pid)?;
    nt_suspend_resume(pid, false)
}

fn nt_suspend_resume(pid: u32, suspend: bool) -> Result<(), AppError> {
    // SAFETY: Dynamically calls ntdll!NtSuspendProcess / NtResumeProcess on a valid process handle.
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid).map_err(|e| {
            AppError::ElevationRequired(format!("OpenProcess({pid}) failed: {e}"))
        })?;
        let proc_name = if suspend {
            "NtSuspendProcess\0"
        } else {
            "NtResumeProcess\0"
        };
        let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleA(
            windows::core::s!("ntdll.dll"),
        )
        .map_err(|e| AppError::Internal(format!("GetModuleHandleA(ntdll): {e}")))?;
        let addr = windows::Win32::System::LibraryLoader::GetProcAddress(
            ntdll,
            windows::core::PCSTR(proc_name.as_ptr()),
        );
        let res = match addr {
            Some(f) => {
                let func: extern "system" fn(HANDLE) -> i32 = std::mem::transmute(f);
                let status = func(handle);
                if status == 0 {
                    Ok(())
                } else {
                    Err(AppError::Internal(format!("NTSTATUS {status:#x}")))
                }
            }
            None => Err(AppError::Internal("NtSuspendProcess not found".into())),
        };
        let _ = CloseHandle(handle);
        res
    }
}

pub fn set_priority(pid: u32, priority: ProcessPriority) -> Result<(), AppError> {
    let _ = resolve_safe_process_name(pid)?;
    let class = match priority {
        ProcessPriority::Low => BELOW_NORMAL_PRIORITY_CLASS,
        ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
        ProcessPriority::High => HIGH_PRIORITY_CLASS,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| {
            AppError::ElevationRequired(format!("OpenProcess({pid}) failed: {e}"))
        })?;
        let res = SetPriorityClass(handle, class)
            .map_err(|e| AppError::Internal(format!("SetPriorityClass failed: {e}")));
        let _ = CloseHandle(handle);
        res
    }
}

pub fn select_trim_targets(
    procs: &[ProcessInfo],
    self_pid: u32,
    denylist: &[String],
    allowlist: &[String],
) -> Vec<ProcessInfo> {
    let deny_lower: Vec<String> = denylist.iter().map(|s| s.to_ascii_lowercase()).collect();
    let allow_lower: Vec<String> = allowlist.iter().map(|s| s.to_ascii_lowercase()).collect();

    procs
        .iter()
        .filter(|p| {
            if p.pid <= 4 || p.pid == self_pid {
                return false;
            }
            let lower = p.name.to_ascii_lowercase();
            if CRITICAL_PROCS.contains(&lower.as_str()) {
                return false;
            }
            if allow_lower.iter().any(|a| a == &lower) {
                return false;
            }
            deny_lower.iter().any(|d| d == &lower)
        })
        .cloned()
        .collect()
}

pub fn trim_user_apps(
    denylist: &[String],
    allowlist: &[String],
    suspend_instead_of_kill: bool,
) -> TrimReport {
    let procs = list_processes();
    let targets = select_trim_targets(&procs, std::process::id(), denylist, allowlist);
    let mut report = TrimReport {
        targeted_pids: vec![],
        targeted_names: vec![],
        errors: vec![],
    };
    for t in targets {
        let res = if suspend_instead_of_kill {
            suspend_process(t.pid)
        } else {
            kill_process(t.pid)
        };
        match res {
            Ok(()) => {
                report.targeted_pids.push(t.pid);
                report.targeted_names.push(t.name);
            }
            Err(e) => report.errors.push(format!("{} ({}): {e}", t.name, t.pid)),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trim_never_touches_self_or_critical_windows_procs() {
        let procs = vec![
            ProcessInfo { pid: 100, name: "clamshell.exe".into(), cpu_pct: 0.5, memory_bytes: 10, status: "Run".into() },
            ProcessInfo { pid: 200, name: "csrss.exe".into(), cpu_pct: 0.1, memory_bytes: 10, status: "Run".into() },
            ProcessInfo { pid: 300, name: "lsass.exe".into(), cpu_pct: 0.1, memory_bytes: 10, status: "Run".into() },
            ProcessInfo { pid: 400, name: "dwm.exe".into(), cpu_pct: 1.0, memory_bytes: 10, status: "Run".into() },
            ProcessInfo { pid: 500, name: "chrome.exe".into(), cpu_pct: 5.0, memory_bytes: 10, status: "Run".into() },
        ];
        let denylist = vec![
            "clamshell.exe".into(),
            "csrss.exe".into(),
            "lsass.exe".into(),
            "dwm.exe".into(),
            "chrome.exe".into(),
        ];
        let targets = select_trim_targets(&procs, 100, &denylist, &[]);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].pid, 500);
    }
}
