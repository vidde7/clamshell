use std::path::PathBuf;
use std::process::Command;

use crate::error::AppError;

pub fn launch_kiosk(base_url: &str, token: &str) -> Result<(), AppError> {
    let url = format!("{}/?token={}", base_url.trim_end_matches('/'), token);
    let edge_paths = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    let chrome_paths = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];

    if let Some(edge) = edge_paths.iter().find(|p| PathBuf::from(p).exists()) {
        Command::new(edge)
            .args([
                &format!("--kiosk={url}"),
                "--edge-kiosk-type=fullscreen",
                "--no-first-run",
            ])
            .spawn()
            .map_err(|e| AppError::Internal(format!("launch Edge kiosk: {e}")))?;
        return Ok(());
    }

    if let Some(chrome) = chrome_paths.iter().find(|p| PathBuf::from(p).exists()) {
        Command::new(chrome)
            .args(["--kiosk", &url, "--no-first-run"])
            .spawn()
            .map_err(|e| AppError::Internal(format!("launch Chrome kiosk: {e}")))?;
        return Ok(());
    }

    Command::new("cmd.exe")
        .args(["/c", "start", "", &url])
        .spawn()
        .map_err(|e| AppError::Internal(format!("open default browser: {e}")))?;
    Ok(())
}
