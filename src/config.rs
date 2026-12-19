use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    User,
    Server,
}

impl Default for Mode {
    fn default() -> Self {
        Self::User
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiPolicy {
    ReadOnly,
    SafeActions,
    FullAdmin,
}

impl Default for AiPolicy {
    fn default() -> Self {
        Self::SafeActions
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TlsConfig {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerProfileConfig {
    pub apps_to_trim: Vec<String>,
    pub apps_allowlist: Vec<String>,
    pub suspend_instead_of_kill: bool,
    pub services_to_start: Vec<String>,
    pub containers_to_start: Vec<String>,
    pub screen_off_on_enter: bool,
    pub never_sleep_ac: bool,
    pub lid_close_do_nothing_ac: bool,
    pub max_cpu_pct_ac: Option<u8>,
}

impl Default for ServerProfileConfig {
    fn default() -> Self {
        Self {
            apps_to_trim: vec![
                "OneDrive.exe".into(),
                "Teams.exe".into(),
                "ms-teams.exe".into(),
                "Slack.exe".into(),
                "Discord.exe".into(),
                "Spotify.exe".into(),
                "Steam.exe".into(),
                "epicgameslauncher.exe".into(),
                "Widgets.exe".into(),
                "YourPhone.exe".into(),
                "PhoneExperienceHost.exe".into(),
            ],
            apps_allowlist: vec![
                "clamshell.exe".into(),
                "explorer.exe".into(),
                "msedge.exe".into(),
                "chrome.exe".into(),
                "docker.exe".into(),
                "com.docker.backend.exe".into(),
                "vmmem.exe".into(),
                "vmmemWSL.exe".into(),
                "tailscaled.exe".into(),
                "tailscale-ipn.exe".into(),
            ],
            suspend_instead_of_kill: false,
            services_to_start: vec![],
            containers_to_start: vec![],
            screen_off_on_enter: false,
            never_sleep_ac: true,
            lid_close_do_nothing_ac: true,
            max_cpu_pct_ac: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub bind_addr: String,
    pub auth_token: String,
    #[serde(default = "generate_token")]
    pub mcp_token: String,
    pub ai_policy: AiPolicy,
    pub allowed_roots: Vec<PathBuf>,
    pub server_profile: ServerProfileConfig,
    pub tls: Option<TlsConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PowerSnapshot {
    pub active_scheme_guid: String,
    pub standby_timeout_ac_secs: Option<u32>,
    pub monitor_timeout_ac_secs: Option<u32>,
    pub lid_action_ac: Option<u32>,
    pub max_cpu_pct_ac: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AppStateFile {
    pub current_mode: Mode,
    pub pre_server_snapshot: Option<PowerSnapshot>,
    pub suspended_pids: Vec<u32>,
    pub started_services: Vec<String>,
    pub started_containers: Vec<String>,
}

pub struct ConfigStore {
    pub base_dir: PathBuf,
}

impl ConfigStore {
    pub fn new(base_dir: impl AsRef<Path>) -> Self {
        Self {
            base_dir: base_dir.as_ref().to_path_buf(),
        }
    }

    pub fn default_dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join("clamshell"))
            .unwrap_or_else(|| PathBuf::from("clamshell_data"))
    }

    pub fn config_path(&self) -> PathBuf {
        self.base_dir.join("config.toml")
    }

    pub fn state_path(&self) -> PathBuf {
        self.base_dir.join("state.json")
    }

    pub fn audit_path(&self) -> PathBuf {
        self.base_dir.join("audit.jsonl")
    }

    pub fn load_or_init(&self) -> Result<(Config, AppStateFile), AppError> {
        std::fs::create_dir_all(&self.base_dir)
            .map_err(|e| AppError::Internal(format!("create config dir: {e}")))?;

        let cfg_path = self.config_path();
        let cfg = if cfg_path.exists() {
            let raw = std::fs::read_to_string(&cfg_path)
                .map_err(|e| AppError::Internal(format!("read config: {e}")))?;
            toml::from_str::<Config>(&raw)
                .map_err(|e| AppError::Internal(format!("parse config.toml: {e}")))?
        } else {
            let cfg = Config::default();
            self.save_config(&cfg)?;
            cfg
        };

        let st_path = self.state_path();
        let state = if st_path.exists() {
            let raw = std::fs::read_to_string(&st_path)
                .map_err(|e| AppError::Internal(format!("read state.json: {e}")))?;
            serde_json::from_str::<AppStateFile>(&raw)
                .map_err(|e| AppError::Internal(format!("parse state.json: {e}")))?
        } else {
            let state = AppStateFile::default();
            self.save_state(&state)?;
            state
        };

        Ok((cfg, state))
    }

    pub fn save_config(&self, cfg: &Config) -> Result<(), AppError> {
        std::fs::create_dir_all(&self.base_dir)
            .map_err(|e| AppError::Internal(format!("create config dir: {e}")))?;
        let raw = toml::to_string_pretty(cfg)
            .map_err(|e| AppError::Internal(format!("serialize config: {e}")))?;
        atomic_write(&self.config_path(), raw.as_bytes())
    }

    pub fn save_state(&self, state: &AppStateFile) -> Result<(), AppError> {
        std::fs::create_dir_all(&self.base_dir)
            .map_err(|e| AppError::Internal(format!("create config dir: {e}")))?;
        let raw = serde_json::to_string_pretty(state)
            .map_err(|e| AppError::Internal(format!("serialize state: {e}")))?;
        atomic_write(&self.state_path(), raw.as_bytes())
    }
}

impl Default for Config {
    fn default() -> Self {
        let user_profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Users"));
        Self {
            bind_addr: "127.0.0.1:8420".to_string(),
            auth_token: generate_token(),
            mcp_token: generate_token(),
            ai_policy: AiPolicy::SafeActions,
            allowed_roots: vec![user_profile],
            server_profile: ServerProfileConfig::default(),
            tls: None,
        }
    }
}

fn generate_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4()));
    {
        let mut f = std::fs::File::create(&tmp)
            .map_err(|e| AppError::Internal(format!("create {}: {e}", tmp.display())))?;
        f.write_all(bytes)
            .map_err(|e| AppError::Internal(format!("write {}: {e}", tmp.display())))?;
        let _ = f.sync_all();
    }
    std::fs::rename(&tmp, path)
        .map_err(|e| AppError::Internal(format!("rename {}: {e}", path.display())))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_config_generates_token_and_defaults() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path());
        let (cfg, state) = store.load_or_init().unwrap();
        assert_eq!(cfg.bind_addr, "127.0.0.1:8420");
        assert_eq!(cfg.ai_policy, AiPolicy::SafeActions);
        assert!(cfg.auth_token.len() >= 32);
        assert!(!cfg.allowed_roots.is_empty());
        assert_eq!(state.current_mode, Mode::User);
        assert!(store.config_path().exists());
    }

    #[test]
    fn test_state_atomic_roundtrip() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path());
        let _ = store.load_or_init().unwrap();
        let state = AppStateFile {
            current_mode: Mode::Server,
            pre_server_snapshot: Some(PowerSnapshot {
                active_scheme_guid: "381b4222-f694-41f0-9685-ff5bb260df2e".into(),
                standby_timeout_ac_secs: Some(900),
                monitor_timeout_ac_secs: Some(600),
                lid_action_ac: Some(1),
                max_cpu_pct_ac: Some(100),
            }),
            suspended_pids: vec![1234],
            started_services: vec!["wuauserv".into()],
            started_containers: vec!["nginx".into()],
        };
        store.save_state(&state).unwrap();
        let (_, loaded) = store.load_or_init().unwrap();
        assert_eq!(loaded, state);
    }
}
