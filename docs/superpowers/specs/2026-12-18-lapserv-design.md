# LapServ Design Document

**Date:** 2026-12-18  
**Project Location:** `C:\Users\tacov\.gemini\antigravity\scratch\lapserv`  
**Target Platform:** Windows 11 (x86_64)  
**Language:** Rust (`rustc 1.96.1`)

---

## 1. Intent & Why

Turn a Windows 11 laptop into a clean, dual-purpose machine:

- **Server Mode:** Strips the laptop down to minimal background tasks and user apps, configures Windows power/sleep/lid-close/display behavior so it runs reliably headless or lid-closed, launches configured server workloads (services, Docker/WSL, custom commands), and presents a fullscreen-capable server admin dashboard (also reachable over LAN/Tailscale).
- **User Mode:** Cleanly restores the laptop's original desktop power/lid/sleep settings, optionally stops/pauses heavy server workloads, and returns the machine to normal daily and mobile use.
- **External AI Control:** Exposes a full-featured MCP server and OpenAPI/REST API so external AI tools (Gemini CLI, Antigravity, scripts) can monitor and control the server—with **no** AI SDKs, chat UIs, or Gemini API keys inside the application itself.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **One-click / one-command / API mode switching** between `Server` and `User` mode, with automatic state snapshotting so User Mode restores exact pre-server power settings.
- **Minimal-footprint Server Mode:** Configurable list of non-essential user apps/tasks to close or suspend, background services to pause/start, and power/thermal/display profiles (including turning off the laptop screen while keeping the system awake).
- **Fullscreen Server Admin Dashboard ("everything you would ever need"):**
  - **System Overview & Telemetry:** Real-time CPU (total + per-core), RAM/pagefile, GPU (when available), Disks & I/O, Network throughput, Battery/AC & Power Plan, Uptime, and Thermal sensors (graceful fallback if hardware sensors aren't exposed).
  - **Mode Switcher & Automation Profiles:** Server/User toggle, editable rules for apps to trim, services/containers to start/stop, power/lid-close/screen-off behavior, and CPU max-state cap.
  - **Process & Bloat Manager:** Live process list with search/sort, CPU/RAM/disk usage, kill/suspend/resume/priority controls, and one-click "Trim User Apps".
  - **Windows Services & Scheduled Tasks:** List, filter, start/stop/restart, change startup type, and view/trigger Scheduled Tasks.
  - **Docker & WSL2** *(auto-detected when installed)*: Container list, start/stop/restart, log tailing, and WSL distro status/start/shutdown.
  - **Storage & File Manager:** Volume usage, physical disk health summary, and a configurable-root file browser (navigate, upload, download, view/edit text files, delete).
  - **Network, Ports & Firewall:** Active TCP/UDP listening ports mapped to PID/process name, network interfaces & IPs (including VPN/Tailscale), and Windows Firewall rule viewer/toggler.
  - **Interactive Terminal:** Full PowerShell / CMD web terminal over WebSocket (ConPTY + vendored `xterm.js` working 100% offline).
  - **Logs & Event Viewer:** Tail Windows Event Logs (System/Application) and LapServ's own audit/mode-switch logs.
  - **Power & Kiosk Controls:** Screen Off, Lock, Sleep, Reboot, Shutdown, and Launch Fullscreen Kiosk.
- **External AI Control (Zero internal AI):**
  - Built-in **MCP Server** supporting both `stdio` (`lapserv mcp`, for local Gemini CLI / Antigravity) and HTTP/SSE (`/mcp`, for remote AI clients).
  - Clean **REST + WebSocket API** with an auto-generated `/openapi.json` schema.
  - **CLI** (`lapserv serve`, `lapserv kiosk`, `lapserv mode server|user`, `lapserv status`, `lapserv mcp`).

### Non-Goals
- No built-in Gemini chat interface, LLM client, or AI API key management inside `lapserv`.
- No custom kernel drivers (all control uses documented Windows APIs, ConPTY, WMI/CIM, `powercfg`, `sc`, `netsh`, and standard CLI integrations).
- No multi-node cluster management (scoped to this Windows laptop).

### Anti-Goals
- Never leave the laptop stuck in "never sleep / lid closed" mode when returning to User Mode.
- Never expose unauthenticated shell, file, or power control to the local network (`0.0.0.0`).
- Never require Node.js, Python, or external web servers at runtime—`lapserv.exe` must be a single self-contained binary.

---

## 3. Constraints

- **Platform:** Windows 11 x86_64, built with Rust (`rustc 1.96.1` / `cargo 1.96.1`).
- **Elevation:** Actions like modifying `powercfg` lid-close settings, starting/stopping Windows Services, killing elevated processes, and toggling firewall rules require Administrator privileges. `lapserv` must detect whether it is running elevated, surface that status in the UI/API/MCP, and support running elevated (e.g., via Windows Scheduled Task at logon or UAC) while still serving read-only telemetry if run unelevated.
- **Offline Capability:** All frontend assets (HTML, CSS, JS, `xterm.js`, charts) must be embedded inside `lapserv.exe` via `rust-embed` with no CDN dependencies.

---

## 4. Approaches Considered

1. **Approach 1: Single Rust Binary (Axum Web/API + Embedded Fullscreen Web Dashboard + Kiosk + MCP Server) — *Picked***
   - *How:* One `lapserv.exe` runs the daemon, tray icon, REST/WebSocket API, MCP server (stdio + SSE), and serves embedded web assets. Local fullscreen uses Edge/Chrome `--kiosk` / `--app`; remote access works from any browser on LAN/Tailscale.
   - *Trade-offs:* Fastest to build, single `.exe` with zero runtime dependencies, full interactive terminal (`xterm.js`) and rich UI, works both locally fullscreen and remotely. Relies on Edge/Chrome for local kiosk rendering rather than a pure-Rust GPU window.
2. **Approach 2: Pure-Rust Native GUI (`egui` / `eframe`) + Daemon + MCP/API**
   - *Trade-offs:* Zero browser involvement and minimal idle RAM, but much harder to build rich server admin tables, charts, file browser, and a full interactive PowerShell terminal, and provides no remote browser dashboard.
3. **Approach 3: Tauri v2 Desktop App + Headless HTTP/MCP Server**
   - *Trade-offs:* Native WebView2 windowing, but adds Tauri + frontend build-pipeline complexity while still needing an HTTP server for remote/AI access.

---

## 5. Architecture & Design Decisions

*(Items marked `[Call]` are architectural decisions proposed by the designer and open to correction.)*

### 5.1 Project Structure (`lapserv`)
- `[Call]` **Session & Daemon Topology:** `lapserv serve` runs in the logged-in user's interactive desktop session (elevated via `lapserv install-task` logon Scheduled Task or UAC), rather than a Session 0 `SYSTEM` service, so tray icon, Edge `--kiosk`, `SC_MONITORPOWER`, and per-user WSL2 work natively. CLI commands (`lapserv mode`, `lapserv status`, `lapserv mcp`) act as thin clients proxying to the running `serve` instance over localhost so there are no `state.json` write races or elevation mismatches.
- Single Rust crate at `C:\Users\tacov\.gemini\antigravity\scratch\lapserv`:
  - `src/main.rs` — CLI entrypoint (`clap`): `serve`, `kiosk`, `mode <server|user>`, `status`, `mcp`, `token`, `install-task`.
  - `src/config.rs` — TOML config & state snapshot persistence (`%APPDATA%\lapserv\config.toml` and `state.json`).
  - `src/mode.rs` — Server/User mode engine:
    - Snapshots current power scheme + AC/DC sleep/lid/display timeouts in `state.json` before entering Server Mode.
    - Applies Server profile (never sleep on AC, lid-close = do nothing on AC, screen-off timeout, optional CPU cap), closes/suspends configured user apps, and starts configured Windows services/Docker/commands.
    - **Reboot Persistence (User Decision):** `state.json` persists `current_mode` and the original pre-server snapshot. On startup (`lapserv serve`), if `current_mode == Server`, `lapserv` re-applies Server Mode (keeping the original pre-server snapshot intact until User Mode is explicitly requested).
    - **User Mode Restoration:** Restores the snapshotted power/lid/display settings, stops server workloads that were started for Server Mode, and resumes any suspended processes (without attempting to relaunch closed GUI apps).
  - `src/system/` — Modular Windows collectors & controllers:
    - `telemetry.rs` — CPU, RAM, disk, network, battery, uptime (`sysinfo` + Windows power/battery APIs + optional thermal/GPU).
    - `processes.rs` — List, kill, suspend/resume (`NtSuspendProcess`/`NtResumeProcess` or Win32), priority.
    - `services.rs` — Windows Services & Scheduled Tasks.
    - `docker_wsl.rs` — Auto-detected Docker CLI & `wsl.exe` integration.
    - `storage.rs` — Drive stats, physical disk health, and root-configured file browser. `[Call]` Default allowed root is `["%USERPROFILE%"]`, and allowed roots can **only** be modified locally in `config.toml` (never via remote HTTP/MCP APIs) to prevent sandbox expansion.
    - `network.rs` — Listening ports + PID mapping (`GetExtendedTcpTable` / `netstat`), adapters, Windows Firewall rules.
    - `terminal.rs` — ConPTY interactive PowerShell/CMD session over WebSocket (`portable-pty`).
    - `logs.rs` — Windows Event Viewer queries + LapServ audit log.
    - `power.rs` — Screen off (`SendMessageW(HWND_BROADCAST, WM_SYSCOMMAND, SC_MONITORPOWER, 2)`), lock, sleep, reboot, shutdown.
  - `src/server/` — `axum` HTTP/WebSocket server, Bearer token + session auth, `/openapi.json`, embedded `assets/` via `rust-embed`.
  - `src/mcp/` — MCP protocol handler (JSON-RPC 2.0 over `stdio` and `[Call]` **Streamable HTTP** `POST`/`GET`/`DELETE /mcp`), exposing typed tools for telemetry and admin actions:
    - **Permission Policy (User Decision):** Defaults to `safe_actions` (read all telemetry/logs/status, switch `Server`/`User` mode, start/stop/restart configured services & Docker containers, screen-off, lock). Destructive or arbitrary-execution tools (kill process, file write/delete, shell/command execution, firewall edits, reboot/shutdown) require explicitly setting `ai_policy = "full_admin"` in local `config.toml`.
  - `src/tray.rs` — `[Call]` Lightweight Windows system tray icon (`tray-icon`) to flip Server/User mode, open Fullscreen Dashboard, or quit.
  - `assets/` — Self-contained dark "mission control" web dashboard (HTML/CSS/ES modules + vendored `xterm.js`).

### 5.2 Security, Auth & Privileges `[Call]`
- First run generates a cryptographically random admin token in `config.toml`.
- Binding defaults to `127.0.0.1:8420` (plain HTTP; can be set to `0.0.0.0:8420` for Tailscale/LAN, with optional user-supplied TLS cert/key paths in `config.toml`).
- All API, WebSocket, and `/mcp` HTTP requests require the Bearer token (or authenticated browser session cookie). Local `lapserv mcp` (stdio) runs under the local user's process trust.
- **Unelevated Fallback:** Per-capability privilege checks—if launched unelevated, user-scope actions (telemetry, screen-off, lock, user-owned processes, file browser, user ConPTY) still work while admin-only actions (`powercfg`, services, firewall) return a clear `403 ElevationRequired` with an elevation badge in the UI.
- Every mode switch and admin/AI action is recorded in an append-only audit log visible in the dashboard.

### 5.3 Kiosk / Fullscreen Launch `[Call]`
- `lapserv kiosk` (or the "Fullscreen" button in the tray/UI) launches Microsoft Edge (or Chrome fallback) in `--kiosk http://127.0.0.1:8420/?kiosk=1 --edge-kiosk-type=fullscreen` (or `--app=...` + `F11` toggle), and the web UI also supports the browser Fullscreen API (`document.documentElement.requestFullscreen()`) for one-click fullscreen from any browser.

---

## 6. Left to the Builder

- Exact crate versions in `Cargo.toml` compatible with `rustc 1.96.1` and Windows 11.
- Exact UI layout, component styling, and responsive breakpoints for the embedded dashboard.
- Graceful fallback implementation for optional hardware metrics (GPU usage, CPU/ACPI temperatures) when vendor tools or WMI thermal zones are absent.
- Unit tests for config/mode state snapshotting, path traversal protection in the file browser, MCP JSON-RPC tool dispatch, and API auth middleware.
