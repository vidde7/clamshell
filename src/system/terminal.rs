use std::io::{Read, Write};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde::Deserialize;

use crate::error::AppError;

#[derive(Deserialize)]
struct ResizeMsg {
    #[serde(rename = "type")]
    kind: String,
    cols: u16,
    rows: u16,
}

pub fn spawn_pty_command(program: &str, args: &[&str]) -> Result<String, AppError> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| AppError::Internal(format!("openpty failed: {e}")))?;

    let mut cmd = CommandBuilder::new(program);
    for a in args {
        cmd.arg(*a);
    }
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| AppError::Internal(format!("spawn_command failed: {e}")))?;
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| AppError::Internal(format!("try_clone_reader failed: {e}")))?;

    let handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).to_string()
    });

    let _ = child.wait();
    drop(pair.master);
    let out = handle.join().unwrap_or_default();
    Ok(out)
}

pub async fn handle_terminal_ws(socket: WebSocket, shell: Option<String>) {
    let pty_system = native_pty_system();
    let pair = match pty_system.openpty(PtySize {
        rows: 30,
        cols: 120,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(p) => p,
        Err(_) => return,
    };

    let exe = match shell.as_deref() {
        Some("cmd") => "cmd.exe",
        _ => "powershell.exe",
    };
    let mut cmd = CommandBuilder::new(exe);
    if exe == "powershell.exe" {
        cmd.arg("-NoLogo");
    }

    let mut child = match pair.slave.spawn_command(cmd) {
        Ok(c) => c,
        Err(_) => return,
    };
    drop(pair.slave);

    let mut reader = match pair.master.try_clone_reader() {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut writer = match pair.master.take_writer() {
        Ok(w) => w,
        Err(_) => return,
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            if tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let (mut ws_tx, mut ws_rx) = socket.split();
    let send_task = tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            let text = String::from_utf8_lossy(&chunk).to_string();
            if ws_tx.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            Message::Text(text) => {
                if let Ok(resize) = serde_json::from_str::<ResizeMsg>(&text) {
                    if resize.kind == "resize" {
                        let _ = pair.master.resize(PtySize {
                            rows: resize.rows.max(4),
                            cols: resize.cols.max(20),
                            pixel_width: 0,
                            pixel_height: 0,
                        });
                        continue;
                    }
                }
                if writer.write_all(text.as_bytes()).is_err() {
                    break;
                }
                let _ = writer.flush();
            }
            Message::Binary(bin) => {
                if writer.write_all(&bin).is_err() {
                    break;
                }
                let _ = writer.flush();
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    let _ = child.kill();
    send_task.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pty_spawn_echo_and_exit() {
        let out = spawn_pty_command("cmd.exe", &["/c", "echo clamshell_pty_ok"]).unwrap();
        assert!(out.contains("clamshell_pty_ok"), "got: {out}");
    }
}
