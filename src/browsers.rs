//! Web browsers: the programs Windows lists as able to open http links (issue #54).

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IEnumAssocHandlers, SHAssocEnumHandlersForProtocolByApplication};
use windows::core::w;

/// A program Windows offers for http links.
#[derive(Clone, Debug, PartialEq)]
pub struct Browser {
    /// As shown in "Open with" (and, as a rule, as the app is called in the Start menu).
    pub name: String,
    /// What the handler calls itself: an exe path for desktop programs.
    pub handler: String,
}

/// All programs registered for http links.
pub fn list() -> Vec<Browser> {
    let mut out = Vec::new();
    unsafe {
        // Usually done already on this thread; harmless when it is.
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let Ok(handlers) = SHAssocEnumHandlersForProtocolByApplication::<_, IEnumAssocHandlers>(w!("http")) else {
            return out;
        };
        loop {
            let mut item = [None];
            let mut fetched = 0;
            if handlers.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(h) = item[0].take() else { break };
            let take = |p: windows::core::PWSTR| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            };
            let name = h.GetUIName().map(take).unwrap_or_default();
            let handler = h.GetName().map(take).unwrap_or_default();
            out.push(Browser { name, handler });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn print_browsers() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        for b in list() {
            println!("{b:?}");
        }
    }
}
