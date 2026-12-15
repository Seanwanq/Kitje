//! Tray icon with a small menu, and the global shortcut.

use std::cell::RefCell;
use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::i18n::{t, tf};
use crate::notify::{self, OnClick};
use crate::{config, win};

thread_local! {
    static HOTKEYS: RefCell<Option<(GlobalHotKeyManager, Option<HotKey>)>> = const { RefCell::new(None) };
    /// The shortcut a notification was last sent about, so reloading the settings (every save,
    /// every choice in the welcome wizard) does not send it again while it is still taken.
    static NOTIFIED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Accepts "Alt+Space", "ctrl + shift + k", "Win+S" …
pub fn parse_hotkey(text: &str) -> Option<HotKey> {
    let normalized: String = text
        .split('+')
        .map(|p| match p.trim().to_ascii_lowercase().as_str() {
            "win" | "windows" | "meta" | "cmd" => "super".to_string(),
            "ctrl" | "control" => "control".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+");
    HotKey::from_str(&normalized).ok()
}

/// Register (or re-register) the shortcut from the config. Must run on the UI thread.
pub fn register_hotkey() {
    let wanted = config::get().hotkey;
    HOTKEYS.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            match GlobalHotKeyManager::new() {
                Ok(m) => *slot = Some((m, None)),
                Err(e) => {
                    notify::show(&t("notify.hotkey_setup_failed"), &e.to_string(), OnClick::Settings { row: Some("hotkey".into()) });
                    return;
                }
            }
        }
        let (manager, current) = slot.as_mut().unwrap();
        if let Some(old) = current.take() {
            let _ = manager.unregister(old);
        }
        // While the welcome wizard is open its shortcut page shows the problem instead; it
        // reminds the user when the wizard closes early (`welcome_watch`).
        let quiet = crate::welcome_watch::is_open();
        let first_time = !quiet && NOTIFIED.with(|n| n.borrow().as_deref() != Some(wanted.as_str()));
        let Some(hotkey) = parse_hotkey(&wanted) else {
            if first_time {
                NOTIFIED.with(|n| *n.borrow_mut() = Some(wanted.clone()));
                notify::show(&tf("notify.hotkey_invalid", &[("hotkey", &wanted)]), &t("notify.hotkey_invalid_body"), OnClick::Settings { row: Some("hotkey".into()) });
            }
            return;
        };
        match manager.register(hotkey) {
            Ok(()) => {
                *current = Some(hotkey);
                NOTIFIED.with(|n| *n.borrow_mut() = None);
            }
            Err(_) => {
                if first_time {
                    NOTIFIED.with(|n| *n.borrow_mut() = Some(wanted.clone()));
                    notify::show(&tf("notify.hotkey_taken", &[("hotkey", &wanted)]), &t("notify.hotkey_taken_body"), OnClick::Settings { row: Some("hotkey".into()) });
                }
            }
        }
    });

    GlobalHotKeyEvent::set_event_handler(Some(|e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            if crate::welcome_watch::demonstrating() {
                crate::welcome_watch::demonstrate();
            } else {
                win::toggle();
            }
        }
    }));
}

/// The shortcut from the settings is registered.
pub fn hotkey_registered() -> bool {
    HOTKEYS.with(|cell| cell.borrow().as_ref().is_some_and(|(_, current)| current.is_some()))
}

/// The welcome wizard closed early: if the shortcut does not work, say so.
pub fn notify_if_hotkey_broken() {
    if hotkey_registered() {
        return;
    }
    let hotkey = config::get().hotkey;
    NOTIFIED.with(|n| *n.borrow_mut() = Some(hotkey));
    notify::show(&t("welcome.hotkey.not_working"), &t("welcome.hotkey.not_working_body"), OnClick::Settings { row: Some("hotkey".into()) });
}

/// The menu items whose text or check mark changes after the settings change.
struct MenuItems {
    open: MenuItem,
    autostart: CheckMenuItem,
    settings: MenuItem,
    everything: MenuItem,
    welcome: MenuItem,
    edit: MenuItem,
    reload: MenuItem,
    quit: MenuItem,
}

impl MenuItems {
    /// Texts in the current interface language.
    fn refresh(&self) {
        self.open.set_text(tf("tray.open", &[("hotkey", &config::get().hotkey)]));
        self.autostart.set_text(t("tray.autostart"));
        self.autostart.set_checked(win::autostart_enabled());
        self.settings.set_text(t("tray.settings"));
        self.everything.set_text(t("tray.everything"));
        self.welcome.set_text(t("welcome.tray"));
        self.edit.set_text(t("tray.edit_config"));
        self.reload.set_text(t("tray.reload"));
        self.quit.set_text(t("tray.quit"));
    }
}

thread_local! {
    static MENU_ITEMS: RefCell<Option<MenuItems>> = const { RefCell::new(None) };
}

/// Settings changed on disk (settings window, or the tray's reload): apply them.
pub fn reload() {
    let cfg = config::reload();
    crate::trace(&format!("reload: hotkey {} theme {} language {}", cfg.hotkey, cfg.theme, cfg.language));
    register_hotkey();
    MENU_ITEMS.with(|m| {
        if let Some(items) = m.borrow().as_ref() {
            items.refresh();
        }
    });
}

pub fn create() -> Option<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new(tf("tray.open", &[("hotkey", &config::get().hotkey)]), true, None);
    let autostart = CheckMenuItem::new(t("tray.autostart"), true, win::autostart_enabled(), None);
    let settings = MenuItem::new(t("tray.settings"), true, None);
    let everything = MenuItem::new(t("tray.everything"), true, None);
    let welcome = MenuItem::new(t("welcome.tray"), true, None);
    let edit = MenuItem::new(t("tray.edit_config"), true, None);
    let reload_item = MenuItem::new(t("tray.reload"), true, None);
    let quit = MenuItem::new(t("tray.quit"), true, None);
    let _ = menu.append_items(&[
        &open,
        &PredefinedMenuItem::separator(),
        &settings,
        &autostart,
        &PredefinedMenuItem::separator(),
        &everything,
        &welcome,
        &edit,
        &reload_item,
        &PredefinedMenuItem::separator(),
        &quit,
    ]);

    let welcome_id = welcome.id().clone();
    let (open_id, auto_id, settings_id, everything_id, edit_id, reload_id, quit_id) = (
        open.id().clone(),
        autostart.id().clone(),
        settings.id().clone(),
        everything.id().clone(),
        edit.id().clone(),
        reload_item.id().clone(),
        quit.id().clone(),
    );
    MENU_ITEMS.with(|m| *m.borrow_mut() = Some(MenuItems { open, autostart, settings, everything, welcome, edit, reload: reload_item, quit }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == open_id {
            win::show();
        } else if e.id == auto_id {
            win::set_autostart(!win::autostart_enabled());
        } else if e.id == settings_id {
            win::open_settings();
        } else if e.id == everything_id {
            win::open_troubleshooter();
        } else if e.id == welcome_id {
            crate::welcome_ui::open(false);
        } else if e.id == edit_id {
            let path = config::ensure_file();
            if !win::open(&path.to_string_lossy()) {
                let _ = std::process::Command::new("notepad.exe").arg(path).spawn();
            }
        } else if e.id == reload_id {
            reload();
        } else if e.id == quit_id {
            std::process::exit(0);
        }
    })));

    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            win::show();
        }
    }));

    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("kitje")
        .with_icon(magnifier_icon())
        .build()
        .ok()
}

/// A white magnifying glass, drawn in code so there is no asset to ship.
fn magnifier_icon() -> Icon {
    const N: usize = 32;
    let mut rgba = vec![0u8; N * N * 4];
    let (cx, cy, r) = (13.0f32, 13.0f32, 8.5f32);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let ring = ((fx - cx).hypot(fy - cy) - r).abs() - 1.8;
            // Handle: segment from the ring towards the bottom-right corner.
            let (ax, ay, bx, by) = (19.5f32, 19.5f32, 28.0f32, 28.0f32);
            let t = (((fx - ax) * (bx - ax) + (fy - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2)))
                .clamp(0.0, 1.0);
            let handle = (fx - (ax + t * (bx - ax))).hypot(fy - (ay + t * (by - ay))) - 2.6;
            let dist = ring.min(handle);
            let alpha = (0.5 - dist).clamp(0.0, 1.0);
            let i = (y * N + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    Icon::from_rgba(rgba, N as u32, N as u32).expect("valid icon")
}
