#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Fullscreen, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use wry::{PageLoadEvent, WebViewBuilder};

use clamshell::audit::AuditLog;
use clamshell::config::ConfigStore;
use clamshell::mode::ModeEngine;
use clamshell::server::{run_server, AppContext};
use clamshell::system::power::{PowerOps, WinPowerOps};
use clamshell::system::telemetry::TelemetryCollector;

enum UserEvent {
    ShowWindow,
    ToggleFullscreen,
    Elevate,
    ServerMode,
    UserMode,
    Quit,
}

fn make_icon_rgba() -> Vec<u8> {
    let mut out = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let border = x == 0 || y == 0 || x == 15 || y == 15;
            let inner = (4..12).contains(&x) && (4..12).contains(&y);
            if border {
                out.extend_from_slice(&[56, 189, 248, 255]);
            } else if inner {
                out.extend_from_slice(&[34, 197, 94, 255]);
            } else {
                out.extend_from_slice(&[9, 11, 16, 255]);
            }
        }
    }
    out
}

fn wait_for_listen(addr: &str, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if TcpStream::connect(addr).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "clamshell=info".into()),
        )
        .init();

    let store = ConfigStore::new(ConfigStore::default_dir());
    let (cfg, state) = store.load_or_init().expect("failed to load clamshell config");
    let local_host_port = cfg.bind_addr.replace("0.0.0.0", "127.0.0.1");
    let url = format!("http://{local_host_port}/?token={}", cfg.auth_token);

    let audit = AuditLog::new(store.audit_path());
    let cfg_arc = Arc::new(Mutex::new(cfg));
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

    let server_ctx = ctx.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async move {
            if let Err(e) = run_server(server_ctx).await {
                tracing::error!("Server stopped: {e}");
            }
        });
    });

    // Wait until Axum is actually accepting TCP connections before opening WebView2.
    wait_for_listen(&local_host_port, Duration::from_secs(5));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let show_proxy = proxy.clone();
    let ipc_proxy = proxy.clone();

    let show_proxy_fallback = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(900));
        let _ = show_proxy_fallback.send_event(UserEvent::ShowWindow);
    });

    let window = WindowBuilder::new()
        .with_title("Clamshell")
        .with_inner_size(LogicalSize::new(1360.0, 840.0))
        .with_visible(false)
        .build(&event_loop)
        .expect("create native window");

    let _webview = WebViewBuilder::new()
        .with_background_color((10, 10, 11, 255))
        .with_url(&url)
        .with_devtools(cfg!(debug_assertions))
        .with_ipc_handler(move |req| {
            let msg = req.body().as_str();
            if msg == "fullscreen" {
                let _ = ipc_proxy.send_event(UserEvent::ToggleFullscreen);
            } else if msg == "elevate" {
                let _ = ipc_proxy.send_event(UserEvent::Elevate);
            }
        })
        .with_on_page_load_handler(move |ev, _| {
            if matches!(ev, PageLoadEvent::Finished) {
                let _ = show_proxy.send_event(UserEvent::ShowWindow);
            }
        })
        .build(&window)
        .expect("create WebView2");

    let menu = Menu::new();
    let item_show = MenuItem::new("Show / Focus Window", true, None);
    let item_fs = MenuItem::new("Toggle Fullscreen", true, None);
    let item_server = MenuItem::new("Switch to Server Mode", true, None);
    let item_user = MenuItem::new("Switch to User Mode", true, None);
    let item_quit = MenuItem::new("Quit Clamshell", true, None);
    let _ = menu.append_items(&[&item_show, &item_fs, &item_server, &item_user, &item_quit]);

    let icon = Icon::from_rgba(make_icon_rgba(), 16, 16).expect("tray icon");
    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Clamshell - Server / User Controller")
        .with_icon(icon)
        .build()
        .expect("build tray");

    let show_id = item_show.id().clone();
    let fs_id = item_fs.id().clone();
    let server_id = item_server.id().clone();
    let user_id = item_user.id().clone();
    let quit_id = item_quit.id().clone();

    std::thread::spawn(move || {
        let rx = MenuEvent::receiver();
        while let Ok(ev) = rx.recv() {
            if ev.id == show_id {
                let _ = proxy.send_event(UserEvent::ShowWindow);
            } else if ev.id == fs_id {
                let _ = proxy.send_event(UserEvent::ToggleFullscreen);
            } else if ev.id == server_id {
                let _ = proxy.send_event(UserEvent::ServerMode);
            } else if ev.id == user_id {
                let _ = proxy.send_event(UserEvent::UserMode);
            } else if ev.id == quit_id {
                let _ = proxy.send_event(UserEvent::Quit);
            }
        }
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
            }
            Event::UserEvent(ue) => match ue {
                UserEvent::ShowWindow => {
                    window.set_visible(true);
                    window.set_focus();
                }
                UserEvent::ToggleFullscreen => {
                    window.set_visible(true);
                    if window.fullscreen().is_some() {
                        window.set_fullscreen(None);
                    } else {
                        window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                }
                UserEvent::Elevate => {
                    if let Ok(exe) = std::env::current_exe() {
                        let ok = clamshell::system::bg_command("powershell")
                            .env("CLAMSHELL_EXE", exe.to_string_lossy().as_ref())
                            .args(["-NoProfile", "-Command", "Start-Process -FilePath $env:CLAMSHELL_EXE -Verb RunAs"])
                            .spawn()
                            .is_ok();
                        if ok {
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
                UserEvent::ServerMode => {
                    let _ = ctx.mode_engine.switch_to_server("tray");
                }
                UserEvent::UserMode => {
                    let _ = ctx.mode_engine.switch_to_user("tray");
                }
                UserEvent::Quit => {
                    *control_flow = ControlFlow::Exit;
                }
            },
            _ => {}
        }
    });
}
