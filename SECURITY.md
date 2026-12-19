# Security Policy

Clamshell runs local Windows power, process, service, and terminal controls, and can optionally expose an HTTP dashboard and MCP endpoint over your LAN or Tailscale.

## Safe Defaults

- By default Clamshell binds to `127.0.0.1` only.
- The web dashboard requires `admin_token`, and the MCP endpoint uses a separate `mcp_token` with configurable `ai_policy` (`read_only`, `safe_actions`, `full_admin`).
- Never expose port `8420` directly to the public internet. Use Tailscale or a local trusted LAN if you need remote access.

## Reporting a Vulnerability

If you find a security issue (auth bypass, path traversal in the file browser, command injection, token leak, etc.), please open a private security advisory on GitHub rather than posting exploit details in a public issue.
