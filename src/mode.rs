use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::audit::AuditLog;
use crate::config::{AppStateFile, Config, ConfigStore, Mode};
use crate::error::AppError;
use crate::system::power::PowerOps;

#[derive(Debug, Clone, Serialize)]
pub struct ModeStatus {
    pub mode: Mode,
    pub elevated: bool,
    pub has_pre_server_snapshot: bool,
}

pub struct ModeEngine {
    store: ConfigStore,
    audit: AuditLog,
    config: Arc<Mutex<Config>>,
    state: Arc<Mutex<AppStateFile>>,
    power: Arc<dyn PowerOps>,
}

impl ModeEngine {
    pub fn new(
        store: ConfigStore,
        audit: AuditLog,
        config: Arc<Mutex<Config>>,
        state: Arc<Mutex<AppStateFile>>,
        power: Arc<dyn PowerOps>,
    ) -> Self {
        Self {
            store,
            audit,
            config,
            state,
            power,
        }
    }

    pub fn status(&self) -> ModeStatus {
        let st = self.state.lock().unwrap();
        ModeStatus {
            mode: st.current_mode,
            elevated: self.power.is_elevated(),
            has_pre_server_snapshot: st.pre_server_snapshot.is_some(),
        }
    }

    pub fn switch_to_server(&self, actor: &str) -> Result<ModeStatus, AppError> {
        let profile = self.config.lock().unwrap().server_profile.clone();
        let mut st = self.state.lock().unwrap();

        if st.pre_server_snapshot.is_none() {
            if !self.power.is_elevated() {
                return Err(AppError::ElevationRequired(
                    "Switching to Server Mode requires Administrator privileges".into(),
                ));
            }
            let snap = self.power.snapshot_power()?;
            st.pre_server_snapshot = Some(snap);
        }

        self.power.apply_server_power(&profile)?;

        if !profile.apps_to_trim.is_empty() {
            let report = crate::system::processes::trim_user_apps(
                &profile.apps_to_trim,
                &profile.apps_allowlist,
                profile.suspend_instead_of_kill,
            );
            if profile.suspend_instead_of_kill {
                st.suspended_pids.extend(report.targeted_pids);
            }
        }
        for svc in &profile.services_to_start {
            if crate::system::services::control_service(
                svc,
                crate::system::services::ServiceAction::Start,
            )
            .is_ok()
                && !st.started_services.contains(svc)
            {
                st.started_services.push(svc.clone());
            }
        }
        for cid in &profile.containers_to_start {
            if crate::system::docker_wsl::docker_control(
                cid,
                crate::system::docker_wsl::ContainerAction::Start,
            )
            .is_ok()
                && !st.started_containers.contains(cid)
            {
                st.started_containers.push(cid.clone());
            }
        }

        st.current_mode = Mode::Server;
        self.store.save_state(&st)?;
        let has_snap = st.pre_server_snapshot.is_some();
        drop(st);

        if profile.screen_off_on_enter {
            let _ = self.power.screen_off();
        }
        let _ = self.audit.append(actor, "switch_mode", "server", true);

        Ok(ModeStatus {
            mode: Mode::Server,
            elevated: self.power.is_elevated(),
            has_pre_server_snapshot: has_snap,
        })
    }

    pub fn switch_to_user(&self, actor: &str) -> Result<ModeStatus, AppError> {
        let mut st = self.state.lock().unwrap();
        if let Some(snap) = st.pre_server_snapshot.take() {
            if let Err(e) = self.power.restore_power(&snap) {
                st.pre_server_snapshot = Some(snap);
                return Err(e);
            }
        }
        for pid in st.suspended_pids.drain(..) {
            let _ = crate::system::processes::resume_process(pid);
        }
        for svc in st.started_services.drain(..) {
            let _ = crate::system::services::control_service(
                &svc,
                crate::system::services::ServiceAction::Stop,
            );
        }
        for cid in st.started_containers.drain(..) {
            let _ = crate::system::docker_wsl::docker_control(
                &cid,
                crate::system::docker_wsl::ContainerAction::Stop,
            );
        }
        st.current_mode = Mode::User;
        self.store.save_state(&st)?;
        let _ = self.audit.append(actor, "switch_mode", "user", true);

        Ok(ModeStatus {
            mode: st.current_mode,
            elevated: self.power.is_elevated(),
            has_pre_server_snapshot: false,
        })
    }

    pub fn reconcile_on_startup(&self) -> Result<ModeStatus, AppError> {
        let mode = self.state.lock().unwrap().current_mode;
        match mode {
            Mode::Server => {
                let profile = self.config.lock().unwrap().server_profile.clone();
                if self.power.is_elevated() {
                    self.power.apply_server_power(&profile)?;
                    let _ = self.audit.append("startup", "reconcile_mode", "server", true);
                } else {
                    let _ = self.audit.append(
                        "startup",
                        "reconcile_mode",
                        "server_skipped_unelevated",
                        false,
                    );
                }
                Ok(self.status())
            }
            Mode::User => Ok(self.status()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PowerSnapshot, ServerProfileConfig};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::TempDir;

    struct MockPower {
        elevated: bool,
        applied: AtomicUsize,
        restored: AtomicUsize,
    }

    impl PowerOps for MockPower {
        fn is_elevated(&self) -> bool {
            self.elevated
        }
        fn snapshot_power(&self) -> Result<PowerSnapshot, AppError> {
            Ok(PowerSnapshot {
                active_scheme_guid: "new-snapshot".into(),
                standby_timeout_ac_secs: Some(300),
                monitor_timeout_ac_secs: Some(300),
                lid_action_ac: Some(1),
                max_cpu_pct_ac: Some(100),
            })
        }
        fn apply_server_power(&self, _profile: &ServerProfileConfig) -> Result<(), AppError> {
            if !self.elevated {
                return Err(AppError::ElevationRequired("powercfg".into()));
            }
            self.applied.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn restore_power(&self, _snapshot: &PowerSnapshot) -> Result<(), AppError> {
            if !self.elevated {
                return Err(AppError::ElevationRequired("powercfg".into()));
            }
            self.restored.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn screen_off(&self) -> Result<(), AppError> {
            Ok(())
        }
    }

    #[test]
    fn test_reconcile_on_startup_preserves_pre_server_snapshot() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path());
        let (cfg, _) = store.load_or_init().unwrap();
        let orig = PowerSnapshot {
            active_scheme_guid: "original-guid".into(),
            standby_timeout_ac_secs: Some(900),
            monitor_timeout_ac_secs: Some(600),
            lid_action_ac: Some(1),
            max_cpu_pct_ac: Some(100),
        };
        let state = AppStateFile {
            current_mode: Mode::Server,
            pre_server_snapshot: Some(orig.clone()),
            ..Default::default()
        };
        store.save_state(&state).unwrap();

        let mock = Arc::new(MockPower {
            elevated: true,
            applied: AtomicUsize::new(0),
            restored: AtomicUsize::new(0),
        });
        let engine = ModeEngine::new(
            ConfigStore::new(dir.path()),
            AuditLog::new(store.audit_path()),
            Arc::new(Mutex::new(cfg)),
            Arc::new(Mutex::new(state.clone())),
            mock.clone(),
        );
        let st = engine.reconcile_on_startup().unwrap();
        assert_eq!(st.mode, Mode::Server);
        assert_eq!(mock.applied.load(Ordering::SeqCst), 1);
        let (_, reloaded) = store.load_or_init().unwrap();
        assert_eq!(reloaded.pre_server_snapshot, Some(orig));
    }

    #[test]
    fn test_unelevated_power_change_returns_elevation_required() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path());
        let (cfg, state) = store.load_or_init().unwrap();
        let mock = Arc::new(MockPower {
            elevated: false,
            applied: AtomicUsize::new(0),
            restored: AtomicUsize::new(0),
        });
        let engine = ModeEngine::new(
            ConfigStore::new(dir.path()),
            AuditLog::new(store.audit_path()),
            Arc::new(Mutex::new(cfg)),
            Arc::new(Mutex::new(state)),
            mock,
        );
        let err = engine.switch_to_server("test").unwrap_err();
        assert!(matches!(err, AppError::ElevationRequired(_)));
    }
}
