pub mod docker_wsl;
pub mod logs;
pub mod network;
pub mod power;
pub mod processes;
pub mod services;
pub mod storage;
pub mod telemetry;
pub mod terminal;

/// Creates a `Command` with `CREATE_NO_WINDOW` (0x08000000) so GUI `clamshell-app.exe`
/// never flashes console windows when running background system queries.
pub fn bg_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}
