//! Windows notifications ("toasts"). Any part of kitje can [`show`] one and say what a click
//! on it does. The click action travels in the toast as kitje command-line arguments, and a
//! click starts kitje with them, so the same arguments work from a script too.
//!
//! kitje has no installer and may have no Start menu shortcut, so it registers its own
//! AppUserModelID under HKEY_CURRENT_USER; Windows shows toasts for any ID registered there.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// What clicking a notification does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnClick {
    Nothing,
    /// Open the settings window, at a row ("hotkey") when given.
    Settings { row: Option<String> },
    /// Open the Everything troubleshooter.
    Troubleshoot,
    /// Open the welcome wizard.
    Welcome,
}

impl OnClick {
    /// The kitje arguments that perform this action, as one string.
    pub fn encode(&self) -> String {
        match self {
            OnClick::Nothing => String::new(),
            OnClick::Settings { row: None } => "--settings".into(),
            OnClick::Settings { row: Some(row) } => format!("--settings --row {row}"),
            OnClick::Troubleshoot => "--everything".into(),
            OnClick::Welcome => "--welcome".into(),
        }
    }

    /// Reads back what [`encode`](Self::encode) wrote; anything else does nothing.
    pub fn decode(args: &str) -> OnClick {
        let words: Vec<&str> = args.split_whitespace().collect();
        match words.as_slice() {
            ["--settings"] => OnClick::Settings { row: None },
            ["--settings", "--row", row] if row.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                OnClick::Settings { row: Some(row.to_string()) }
            }
            ["--everything"] => OnClick::Troubleshoot,
            ["--welcome"] => OnClick::Welcome,
            _ => OnClick::Nothing,
        }
    }

    /// Start kitje with this action's arguments.
    pub fn run(&self) {
        if *self == OnClick::Nothing {
            return;
        }
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).args(self.encode().split_whitespace()).spawn();
        }
    }
}

const AUMID: &str = "kitje";

struct Toast {
    title: String,
    body: String,
    on_click: OnClick,
}

/// Show a notification. Returns at once; the toast is shown on kitje's notification thread.
pub fn show(title: &str, body: &str, on_click: OnClick) {
    static TX: OnceLock<Sender<Toast>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<Toast>();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            register_app_id();
            // Shown toasts stay here: a click only reaches a toast object that is still alive.
            let mut shown = Vec::new();
            for toast in rx {
                match show_now(&toast) {
                    Ok(n) => shown.push(n),
                    Err(e) => crate::trace(&format!("notification failed: {e}")),
                }
            }
        });
        tx
    });
    let _ = tx.send(Toast { title: title.into(), body: body.into(), on_click });
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn show_now(toast: &Toast) -> windows::core::Result<windows::UI::Notifications::ToastNotification> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, IInspectable, Interface};

    let xml = format!(
        r#"<toast launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape(&toast.on_click.encode()),
        escape(&toast.title),
        escape(&toast.body)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let notification = ToastNotification::CreateToastNotification(&doc)?;
    notification.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(|_, args| {
        let args = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok());
        if let Some(args) = args {
            OnClick::decode(&args.Arguments()?.to_string()).run();
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&notification)?;
    Ok(notification)
}

/// HKCU\Software\Classes\AppUserModelId\kitje with a display name.
fn register_app_id() {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW, REG_OPTION_NON_VOLATILE};
    use windows::core::{HSTRING, w};
    let path = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, &path, None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None).is_err() {
            return;
        }
        let wide: Vec<u16> = "kitje".encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let _ = RegSetValueExW(key, w!("DisplayName"), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_actions_survive_the_round_trip() {
        for action in [
            OnClick::Nothing,
            OnClick::Settings { row: None },
            OnClick::Settings { row: Some("hotkey".into()) },
            OnClick::Troubleshoot,
            OnClick::Welcome,
        ] {
            assert_eq!(OnClick::decode(&action.encode()), action);
        }
    }

    #[test]
    fn click_actions_are_kitje_arguments() {
        assert_eq!(OnClick::Settings { row: Some("hotkey".into()) }.encode(), "--settings --row hotkey");
        assert_eq!(OnClick::Troubleshoot.encode(), "--everything");
    }

    #[test]
    fn anything_else_does_nothing() {
        assert_eq!(OnClick::decode("--settings --row a&b"), OnClick::Nothing);
        assert_eq!(OnClick::decode("--uninstall"), OnClick::Nothing);
        assert_eq!(OnClick::decode(""), OnClick::Nothing);
    }

    #[test]
    #[ignore = "shows a real notification"]
    fn shows_a_notification() {
        show("kitje", "Test notification", OnClick::Settings { row: Some("hotkey".into()) });
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}
