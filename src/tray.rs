use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG,
};

use crate::kiosk::launch_kiosk;
use crate::server::AppContext;

pub fn spawn_tray(ctx: Arc<AppContext>) {
    std::thread::spawn(move || {
        let menu = Menu::new();
        let item_kiosk = MenuItem::new("Open Fullscreen Dashboard", true, None);
        let item_server = MenuItem::new("Switch to Server Mode", true, None);
        let item_user = MenuItem::new("Switch to User Mode", true, None);
        let item_quit = MenuItem::new("Quit Clamshell", true, None);
        let _ = menu.append_items(&[&item_kiosk, &item_server, &item_user, &item_quit]);

        let rgba = include_bytes!("../assets/icon-32.rgba").to_vec();
        let icon = match Icon::from_rgba(rgba, 32, 32) {
            Ok(i) => i,
            Err(_) => return,
        };

        let _tray = match TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Clamshell - Server / User Controller")
            .with_icon(icon)
            .build()
        {
            Ok(t) => t,
            Err(_) => return,
        };

        let kiosk_id = item_kiosk.id().clone();
        let server_id = item_server.id().clone();
        let user_id = item_user.id().clone();
        let quit_id = item_quit.id().clone();

        let ctx_menu = ctx.clone();
        std::thread::spawn(move || {
            let rx = MenuEvent::receiver();
            while let Ok(ev) = rx.recv() {
                if ev.id == kiosk_id {
                    let (bind, tok) = {
                        let c = ctx_menu.config.lock().unwrap();
                        (c.bind_addr.clone(), c.auth_token.clone())
                    };
                    let url = format!("http://{}", bind.replace("0.0.0.0", "127.0.0.1"));
                    let _ = launch_kiosk(&url, &tok);
                } else if ev.id == server_id {
                    let _ = ctx_menu.mode_engine.switch_to_server("tray");
                } else if ev.id == user_id {
                    let _ = ctx_menu.mode_engine.switch_to_user("tray");
                } else if ev.id == quit_id {
                    std::process::exit(0);
                }
            }
        });

        unsafe {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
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
                out.extend_from_slice(&[11, 15, 23, 255]);
            }
        }
    }
    out
}
