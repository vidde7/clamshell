use std::process::Command;
use std::sync::{Arc, Mutex};

use clap::{Parser, Subcommand};

use clamshell::audit::AuditLog;
use clamshell::config::{ConfigStore, Mode};
use clamshell::error::AppError;
use clamshell::kiosk::launch_kiosk;
use clamshell::mcp::run_stdio_mcp;
use clamshell::mode::ModeEngine;
use clamshell::server::{run_server, AppContext};
use clamshell::system::power::{PowerOps, WinPowerOps};
use clamshell::system::telemetry::TelemetryCollector;
use clamshell::tray::spawn_tray;

#[derive(Debug, Parser)]
#[command(name = "clamshell", version, about = "Windows laptop Server/User mode controller and admin dashboard")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Commands {
    /// Start the Clamshell daemon, tray icon, web dashboard, and HTTP/MCP server
    Serve,
    /// Open the dashboard in fullscreen kiosk mode
    Kiosk,
    /// Switch operating mode: server or user
    Mode { target: String },
    /// Print current mode and server status
    Status,
    /// Run MCP JSON-RPC bridge over stdio (for Gemini CLI / Antigravity)
    Mcp,
    /// Print the local admin Bearer token
    Token,
    /// Print the path to config.toml
    ConfigPath,
    /// Install an elevated logon Scheduled Task (ClamshellDaemon)
    InstallTask,
    /// Remove the ClamshellDaemon Scheduled Task
    UninstallTask,
    /// Create Desktop and Start Menu shortcuts for the native WebView2 app
    InstallShortcuts,
    /// Launch the native WebView2 desktop app
    App,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "clamshell=info".into()),
        )
        .init();

    let cli = Cli::parse();
    if let Err(e) = run_cli(cli.command).await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run_cli(cmd: Commands) -> Result<(), AppError> {
    let store = ConfigStore::new(ConfigStore::default_dir());
    let (cfg, state) = store.load_or_init()?;
    let local_base = format!("http://{}", cfg.bind_addr.replace("0.0.0.0", "127.0.0.1"));

    match cmd {
        Commands::Token => {
            println!("admin_token: {}", cfg.auth_token);
            println!("mcp_token:   {}", cfg.mcp_token);
            Ok(())
        }
        Commands::Kiosk => launch_kiosk(&local_base, &cfg.auth_token),
        Commands::Mcp => run_stdio_mcp(local_base, cfg.mcp_token).await,
        Commands::Mode { target } => {
            let mode = match target.to_ascii_lowercase().as_str() {
                "server" => Mode::Server,
                "user" => Mode::User,
                _ => return Err(AppError::BadRequest("mode must be 'server' or 'user'".into())),
            };
            let client = reqwest::Client::new();
            let resp = client
                .post(format!("{local_base}/api/mode"))
                .bearer_auth(&cfg.auth_token)
                .json(&serde_json::json!({ "mode": mode }))
                .send()
                .await
                .map_err(|e| AppError::Internal(format!("clamshell serve not reachable: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(AppError::Internal(format!("HTTP {status}: {text}")));
            }
            println!("{text}");
            Ok(())
        }
        Commands::Status => {
            let client = reqwest::Client::new();
            let resp = client
                .get(format!("{local_base}/api/status"))
                .bearer_auth(&cfg.auth_token)
                .send()
                .await
                .map_err(|e| AppError::Internal(format!("clamshell serve not reachable: {e}")))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(AppError::Internal(format!("HTTP {status}: {text}")));
            }
            println!("{text}");
            Ok(())
        }
        Commands::ConfigPath => {
            println!("{}", store.config_path().display());
            Ok(())
        }
        Commands::InstallTask => {
            let exe = std::env::current_exe()
                .map_err(|e| AppError::Internal(format!("current_exe: {e}")))?;
            let ps = format!(
                "$a = New-ScheduledTaskAction -Execute $env:CLAMSHELL_EXE -Argument 'serve'; \
                 $t = New-ScheduledTaskTrigger -AtLogOn; \
                 $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds 0); \
                 Register-ScheduledTask -TaskName 'ClamshellDaemon' -Action $a -Trigger $t -Settings $s -RunLevel Highest -Force | Out-Null"
            );
            let out = Command::new("powershell")
                .env("CLAMSHELL_EXE", exe.to_string_lossy().as_ref())
                .args(["-NoProfile", "-Command", &ps])
                .output()
                .map_err(|e| AppError::Internal(format!("Register-ScheduledTask failed: {e}")))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).to_string();
                if err.to_ascii_lowercase().contains("access") {
                    return Err(AppError::ElevationRequired(err));
                }
                return Err(AppError::Internal(err));
            }
            println!("Scheduled task 'ClamshellDaemon' installed.");
            Ok(())
        }
        Commands::UninstallTask => {
            let ps = "Unregister-ScheduledTask -TaskName 'ClamshellDaemon' -Confirm:$false";
            let out = Command::new("powershell")
                .args(["-NoProfile", "-Command", ps])
                .output()
                .map_err(|e| AppError::Internal(format!("Unregister-ScheduledTask failed: {e}")))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).to_string();
                if err.to_ascii_lowercase().contains("access") {
                    return Err(AppError::ElevationRequired(err));
                }
                return Err(AppError::Internal(err));
            }
            println!("Scheduled task 'ClamshellDaemon' removed.");
            Ok(())
        }
        Commands::InstallShortcuts => {
            let exe = std::env::current_exe()
                .map_err(|e| AppError::Internal(format!("current_exe: {e}")))?;
            let app_exe = exe.with_file_name("clamshell-app.exe");
            let ps = "$ws = New-Object -ComObject WScript.Shell; \
                 $desktop = [Environment]::GetFolderPath('Desktop'); \
                 $startMenu = [Environment]::GetFolderPath('Programs'); \
                 foreach ($dir in @($desktop, $startMenu)) { \
                   $sc = $ws.CreateShortcut((Join-Path $dir 'Clamshell.lnk')); \
                   $sc.TargetPath = $env:CLAMSHELL_APP_EXE; \
                   $sc.WorkingDirectory = $env:CLAMSHELL_DIR; \
                   $sc.Description = 'Clamshell Windows Server Control Plane'; \
                   $sc.Save(); \
                 }";
            let out = Command::new("powershell")
                .env("CLAMSHELL_APP_EXE", app_exe.to_string_lossy().as_ref())
                .env(
                    "CLAMSHELL_DIR",
                    app_exe
                        .parent()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default(),
                )
                .args(["-NoProfile", "-Command", ps])
                .output()
                .map_err(|e| AppError::Internal(format!("create shortcuts failed: {e}")))?;
            if !out.status.success() {
                return Err(AppError::Internal(
                    String::from_utf8_lossy(&out.stderr).to_string(),
                ));
            }
            println!("Desktop and Start Menu shortcuts created for Clamshell.");
            Ok(())
        }
        Commands::App => {
            let exe = std::env::current_exe()
                .map_err(|e| AppError::Internal(format!("current_exe: {e}")))?;
            let app_exe = exe.with_file_name("clamshell-app.exe");
            Command::new(&app_exe)
                .spawn()
                .map_err(|e| AppError::Internal(format!("launch {}: {e}", app_exe.display())))?;
            Ok(())
        }
        Commands::Serve => {
            let audit = AuditLog::new(store.audit_path());
            let cfg_arc = Arc::new(Mutex::new(cfg.clone()));
            let st_arc = Arc::new(Mutex::new(state));
            let power: Arc<dyn PowerOps> = Arc::new(WinPowerOps);
            let mode_engine = Arc::new(ModeEngine::new(
                ConfigStore::new(store.base_dir.clone()),
                audit.clone(),
                cfg_arc.clone(),
                st_arc.clone(),
                power.clone(),
            ));
            if let Err(e) = mode_engine.reconcile_on_startup() {
                tracing::warn!("Startup mode reconcile warning: {e}");
            }
            let ctx = Arc::new(AppContext {
                store,
                audit,
                config: cfg_arc,
                state: st_arc,
                mode_engine,
                telemetry: Arc::new(Mutex::new(TelemetryCollector::new())),
                power,
            });
            spawn_tray(ctx.clone());
            println!("Clamshell dashboard: {local_base}/?token={}", cfg.auth_token);
            println!("MCP Streamable HTTP: {local_base}/mcp");
            run_server(ctx).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_parses_all_subcommands() {
        assert_eq!(Cli::parse_from(["clamshell", "serve"]).command, Commands::Serve);
        assert_eq!(Cli::parse_from(["clamshell", "kiosk"]).command, Commands::Kiosk);
        assert_eq!(
            Cli::parse_from(["clamshell", "mode", "server"]).command,
            Commands::Mode {
                target: "server".into()
            }
        );
        assert_eq!(Cli::parse_from(["clamshell", "status"]).command, Commands::Status);
        assert_eq!(Cli::parse_from(["clamshell", "mcp"]).command, Commands::Mcp);
        assert_eq!(Cli::parse_from(["clamshell", "token"]).command, Commands::Token);
        assert_eq!(
            Cli::parse_from(["clamshell", "config-path"]).command,
            Commands::ConfigPath
        );
        assert_eq!(
            Cli::parse_from(["clamshell", "install-task"]).command,
            Commands::InstallTask
        );
        assert_eq!(
            Cli::parse_from(["clamshell", "uninstall-task"]).command,
            Commands::UninstallTask
        );
        assert_eq!(
            Cli::parse_from(["clamshell", "install-shortcuts"]).command,
            Commands::InstallShortcuts
        );
        assert_eq!(Cli::parse_from(["clamshell", "app"]).command, Commands::App);
    }
}
