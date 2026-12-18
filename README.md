# LapServ

A self-contained Rust Windows 11 **Server / User Mode** controller, native **WebView2** desktop app, fullscreen-capable web admin dashboard, and external **MCP + OpenAPI** control plane.

## Features

- **Server Mode vs. User Mode:** Snapshots your active Windows power scheme, sleep/display timeouts, lid-close action, and CPU cap before entering Server Mode (`never_sleep_ac`, `lid_close_do_nothing_ac`), trims/suspends configured user apps, starts configured services/containers, and cleanly restores everything on User Mode. Survives reboots in its last active mode.
- **Native WebView2 Desktop App (`lapserv-app.exe`):** Clean graphical Windows app that runs the server + system tray in the background (closing the window minimizes to tray) while also serving the dashboard over HTTP/WebSocket for phone or LAN/Tailscale access.
- **Full Server Admin Dashboard:** Live CPU/core/RAM/network/disk/battery telemetry, process manager & bloat trimmer, Windows Services & Scheduled Tasks, Docker & WSL2, storage & sandboxed file browser, network adapters/ports/firewall, interactive ConPTY PowerShell/CMD terminal (`xterm.js` bundled offline), Event Viewer + audit logs.
- **External AI Control (Zero internal AI):** Built-in MCP server (`lapserv mcp` stdio + Streamable HTTP `POST /mcp`) and `/openapi.json` with separate `mcp_token` and `ai_policy` (`read_only`, `safe_actions`, `full_admin`).

## Quick Start

Build:
```powershell
cargo build --release
```

Launch the native Windows WebView2 app:
```powershell
.\target\release\lapserv-app.exe
```

Create Desktop & Start Menu shortcuts:
```powershell
.\target\release\lapserv.exe install-shortcuts
```

CLI commands:
- `lapserv serve` — Run headless daemon + tray + HTTP/MCP server
- `lapserv app` — Launch native WebView2 desktop app
- `lapserv kiosk` — Open dashboard in Edge/Chrome fullscreen kiosk
- `lapserv mode server` / `lapserv mode user` — Switch modes
- `lapserv status` — Query running daemon status
- `lapserv token` — Print `admin_token` and `mcp_token`
- `lapserv mcp` — Run MCP JSON-RPC bridge over stdio
- `lapserv install-task` — Install elevated logon Scheduled Task (`LapServDaemon`)

## Remote AI Connection (MCP over LAN / Tailscale)

1. Edit `%APPDATA%\lapserv\config.toml`:
   ```toml
   bind_addr = "0.0.0.0:8420"
   # Optional: "read_only" | "safe_actions" (default) | "full_admin"
   ai_policy = "safe_actions"
   ```
2. Open port `8420` in Windows Firewall (Admin PowerShell):
   ```powershell
   New-NetFirewallRule -DisplayName "LapServ" -Direction Inbound -Protocol TCP -LocalPort 8420 -Action Allow
   ```
3. Restart `lapserv-app.exe` (or `lapserv.exe serve`), then point any remote MCP client (Gemini CLI, Antigravity, etc.) at `http://<YOUR-LAPTOP-IP-OR-TAILSCALE-IP>:8420/mcp` with `Authorization: Bearer <mcp_token>` (get your token with `lapserv token` or in the **External AI / MCP** tab).
