//! Tracks whether the input method is composing (pinyin typed but not yet turned into 四).
//!
//! Works around emilk/egui#9308: on Windows, eframe 0.38 runs a logic-only pass after 250 ms
//! of continuous resize repaints, which detaches the IME context and drops the composition,
//! so the letter typed before vanishes. Under eframe (the OpenGL fallback) kitje keeps the
//! window height still while composing and grows it once the text is committed. kitje's own
//! loop (`launcher_loop`) has no logic-only pass, so it lets the window grow while composing.

use eframe::egui::{Event, ImeEvent};

#[derive(Default)]
pub struct Composition {
    composing: bool,
}

impl Composition {
    /// Feed this frame's input events.
    pub fn observe(&mut self, events: &[Event]) {
        for e in events {
            match e {
                Event::Ime(ImeEvent::Preedit { text, .. }) => self.composing = !text.is_empty(),
                Event::Ime(ImeEvent::Commit(_)) => self.composing = false,
                _ => {}
            }
        }
    }

    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// Forget a composition, e.g. when the window is shown again.
    pub fn reset(&mut self) {
        self.composing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None })
    }

    #[test]
    fn composing_from_preedit_until_commit() {
        let mut c = Composition::default();
        assert!(!c.is_composing());
        c.observe(&[preedit("s")]);
        assert!(c.is_composing());
        c.observe(&[preedit("si")]);
        assert!(c.is_composing());
        c.observe(&[Event::Ime(ImeEvent::Commit("四".into()))]);
        assert!(!c.is_composing());
    }

    #[test]
    fn empty_preedit_ends_composition() {
        let mut c = Composition::default();
        c.observe(&[preedit("s"), preedit("")]);
        assert!(!c.is_composing());
    }

    #[test]
    fn reset_forgets_composition() {
        let mut c = Composition::default();
        c.observe(&[preedit("s")]);
        c.reset();
        assert!(!c.is_composing());
    }

    #[test]
    fn plain_typing_is_not_composing() {
        let mut c = Composition::default();
        c.observe(&[Event::Text("s".into())]);
        assert!(!c.is_composing());
    }
}
