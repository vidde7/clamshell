# Contributing to Clamshell

Contributions, bug reports, and ideas are welcome.

## Local Setup

You need Windows 11 (x64) and a current Rust toolchain (`rustup`).

```powershell
cargo test
cargo build --release
```

Run the desktop app locally:

```powershell
.\target\release\clamshell-app.exe
```

## Guidelines

- Keep PRs focused on one bug fix or feature at a time.
- Add or update unit tests for any change to mode switching, config handling, auth, or MCP policy.
- Make sure `cargo test` passes before opening a PR.
