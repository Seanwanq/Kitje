//! Web browsers: the programs registered to open http links (issue #54).
//!
//! Each registers a ProgId for http under `RegisteredApplications`; opening an address with
//! that ProgId is what Windows does when the browser is the default one. That passes the
//! address as text, and it also starts packaged browsers (Dia, installed as MSIX), which do
//! not get the address when their exe is started directly.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{SEE_MASK_CLASSNAME, SHELLEXECUTEINFOW, SHLoadIndirectString, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

/// A program registered for http links.
#[derive(Clone, Debug, PartialEq)]
pub struct Browser {
    /// Its name, as in "Open with" and (as a rule) in the Start menu.
    pub name: String,
    /// The ProgId it registered for http, such as `ChromeHTML`.
    pub progid: String,
}

/// All programs registered for http links, machine-wide and for this user.
pub fn list() -> Vec<Browser> {
    let mut out: Vec<Browser> = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for (value_name, capabilities) in registered_applications(root) {
            let Some(progid) = reg_string(root, &format!(r"{capabilities}\URLAssociations"), "http") else { continue };
            let name = reg_string(root, &capabilities, "ApplicationName")
                .map(|n| indirect(&n))
                .filter(|n| !n.is_empty())
                .unwrap_or(value_name);
            if !out.iter().any(|b| b.progid.eq_ignore_ascii_case(&progid)) {
                out.push(Browser { name, progid });
            }
        }
    }
    out
}

/// Open `url` with the browser that registered `progid`, as if it were the default browser.
pub fn open(progid: &str, url: &str) -> bool {
    let (verb, file, class) = (w!("open"), HSTRING::from(url), HSTRING::from(progid));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpClass: PCWSTR(class.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// The values of `RegisteredApplications`: an app's name for itself and its capabilities key.
fn registered_applications(root: HKEY) -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, w!(r"SOFTWARE\RegisteredApplications"), None, KEY_READ, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut name_len = name.len() as u32;
            let mut data = [0u16; 1024];
            let mut data_len = (data.len() * 2) as u32;
            let r = RegEnumValueW(
                key,
                i,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr() as *mut u8),
                Some(&mut data_len),
            );
            if r.is_err() {
                break;
            }
            let name = String::from_utf16_lossy(&name[..name_len as usize]);
            let data = String::from_utf16_lossy(&data[..(data_len as usize / 2)]).trim_end_matches('\0').to_string();
            if !data.is_empty() {
                out.push((name, data));
            }
        }
        let _ = RegCloseKey(key);
    }
    out
}

fn reg_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    unsafe {
        let mut size = 0u32;
        RegGetValueW(root, &path, &name, RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().ok()?;
        let mut buf = vec![0u16; size as usize / 2 + 1];
        RegGetValueW(root, &path, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).ok().ok()?;
        let s = String::from_utf16_lossy(&buf[..size as usize / 2]);
        Some(s.trim_end_matches('\0').to_string())
    }
}

/// Resolve `@{package?ms-resource://…}` and `@file,-id` names; others come back as they are.
fn indirect(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_string();
    }
    let mut buf = [0u16; 512];
    match unsafe { SHLoadIndirectString(&HSTRING::from(s), &mut buf, None) } {
        Ok(()) => String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn print_browsers() {
        for b in list() {
            println!("{b:?}");
        }
    }

    /// Opens a real tab: `KITJE_TEST_BROWSER=Dia cargo test opens_an_address -- --ignored`.
    #[test]
    #[ignore]
    fn opens_an_address() {
        let name = std::env::var("KITJE_TEST_BROWSER").unwrap_or("Dia".into());
        let b = list().into_iter().find(|b| b.name == name).expect("no such browser");
        let url = std::env::var("KITJE_TEST_URL").unwrap_or("https://example.com/?from=kitje-test".into());
        assert!(open(&b.progid, &url));
    }
}
