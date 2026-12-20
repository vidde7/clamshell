<p align="left">
  <img src="./assets/logo.svg" alt="Clamshell logo" width="44" align="absmiddle" />
  &nbsp;<strong>Clamshell</strong>
</p>

[![CI](https://github.com/vidde7/clamshell/actions/workflows/ci.yml/badge.svg)](https://github.com/vidde7/clamshell/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vidde7/clamshell?color=58a6ff)](https://github.com/vidde7/clamshell/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

I built Clamshell for my own Windows 11 home laptop server.

I had a laptop I wanted to leave running as a home server, but I still wanted to use it as a normal laptop whenever I needed to. Changing Windows power settings, stopping it from going to sleep when I closed the lid, closing extra background apps, and starting everything up by hand got old really fast.

So I made **Clamshell** in Rust to handle all of that with one switch. Turn on **Server Mode** when you want to close the lid and let it run in the corner, and switch back to **User Mode** when you want your normal laptop back.

<p align="center">
  <img src="./assets/screenshot.png" alt="Clamshell dashboard overview" width="100%" />
</p>

## Install (Windows 11 x64)

Quick PowerShell install (downloads the latest release zip, adds it to PATH, and creates shortcuts):

```powershell
irm https://raw.githubusercontent.com/vidde7/clamshell/main/install.ps1 | iex
```

Or download the prebuilt zip manually from the **[Releases](https://github.com/vidde7/clamshell/releases/latest)** page, unzip it, and run `clamshell-app.exe`. No Rust toolchain needed.

## What It Does

- **Server Mode & User Mode**
  Before switching to Server Mode, Clamshell saves your current Windows power plan, sleep timers, lid-close setting, and CPU limit. It then sets the laptop to stay awake with the lid closed, closes or pauses apps you don't need running, and starts your server services/containers. When you switch back to User Mode, it puts everything back to normal. It also remembers your last mode after a reboot.
- **Desktop App + Tray + Web Dashboard**
  `clamshell-app.exe` gives you a clean Windows desktop app (built with WebView2) that minimizes to the system tray when you close the window. While it runs, you can also open the same dashboard from your phone or another PC over your home Wi-Fi or Tailscale.
- **All Your Server Controls in One Place**
  Check live CPU, RAM, disk, battery, and network stats, manage running processes, Windows Services, Scheduled Tasks, Docker, and WSL2, browse files, inspect network ports and firewall rules, view logs, or open a built-in PowerShell/CMD terminal right in the dashboard.
- **Optional Remote AI Control (MCP & OpenAPI)**
  If you want to check on or manage your laptop server from an AI tool (like Gemini CLI or Antigravity), Clamshell includes a built-in MCP server (`clamshell mcp` over stdio or `POST /mcp`) and `/openapi.json`. It uses its own `mcp_token` and lets you pick a safety level (`read_only`, `safe_actions`, or `full_admin`).

## Build From Source

1. **Build the release binaries:**
   ```powershell
   cargo build --release
   ```

2. **Start the desktop app:**
   ```powershell
   .\target\release\clamshell-app.exe
   ```

3. **Add Desktop & Start Menu shortcuts (optional):**
   ```powershell
   .\target\release\clamshell.exe install-shortcuts
   ```

### Useful CLI Commands

- `clamshell serve` - Run in the background with the tray icon and web/MCP server
- `clamshell app` - Open the native Windows desktop app
- `clamshell kiosk` - Open the dashboard fullscreen in Edge/Chrome
- `clamshell mode server` / `clamshell mode user` - Switch between Server Mode and User Mode
- `clamshell status` - Check if Clamshell is running and which mode it's in
- `clamshell token` - Show your `admin_token` and `mcp_token`
- `clamshell config-path` - Print the path to `config.toml`
- `clamshell mcp` - Run the local MCP bridge over stdio
- `clamshell install-task` / `clamshell uninstall-task` - Install or remove the Windows Scheduled Task (`ClamshellDaemon`) that starts Clamshell on login

## Accessing Over Your Home Network / Tailscale (and MCP)

If you want to open the dashboard or connect an MCP client from another device:

1. Open `%APPDATA%\clamshell\config.toml` and allow network connections:
   ```toml
   bind_addr = "0.0.0.0:8420"
   # Choose how much an AI client is allowed to do:
   # "read_only" | "safe_actions" (default) | "full_admin"
   ai_policy = "safe_actions"
   ```

2. Allow port `8420` through Windows Firewall (run in Admin PowerShell):
   ```powershell
   New-NetFirewallRule -DisplayName "Clamshell" -Direction Inbound -Protocol TCP -LocalPort 8420 -Action Allow
   ```

3. Restart `clamshell-app.exe` (or `clamshell.exe serve`).
   - Open `http://<YOUR-LAPTOP-IP>:8420` in a browser for the dashboard.
   - For MCP clients, point them at `http://<YOUR-LAPTOP-IP>:8420/mcp` with the header `Authorization: Bearer <mcp_token>` (run `clamshell token` or check the **External AI / MCP** tab to copy your token).
