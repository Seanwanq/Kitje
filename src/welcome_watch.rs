//! The launcher's side of the welcome wizard, which runs as a process of its own: which page
//! it is on (it says so through `ipc`), and what to remind the user of when it closes before
//! the end. The launcher started it, so it notices the wizard close even when the process is
//! ended.
//!
//! While the wizard is open the launcher sends no shortcut notification: the wizard's shortcut
//! page shows the problem itself. On its shortcut page, pressing the shortcut shows the
//! launcher as a short demonstration instead of opening it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use crate::i18n::t;
use crate::notify::{self, OnClick};
use crate::{troubleshoot, welcome};

/// The wizard's pages, as the launcher refers to them.
pub const HOTKEY_PAGE: usize = 1;
pub const EVERYTHING_PAGE: usize = 2;

static OPEN: AtomicBool = AtomicBool::new(false);
/// A thread waits for the wizard process the launcher started.
static WATCHED: AtomicBool = AtomicBool::new(false);
static PAGE: AtomicUsize = AtomicUsize::new(0);
static FURTHEST: AtomicUsize = AtomicUsize::new(0);
static FINISHED: AtomicBool = AtomicBool::new(false);

/// The wizard is about to open (first run): hold back the shortcut notification from the start.
pub fn expect() {
    OPEN.store(true, Ordering::Relaxed);
    PAGE.store(0, Ordering::Relaxed);
    FURTHEST.store(0, Ordering::Relaxed);
    FINISHED.store(false, Ordering::Relaxed);
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// Start the wizard process and, when nothing watches one yet, wait for it to close.
pub fn start(args: &[&str]) {
    if WATCHED.swap(true, Ordering::Relaxed) {
        // A wizard is open already: this one only brings it to the front.
        let _ = crate::win::spawn_window(args);
        return;
    }
    match crate::win::spawn_window(args) {
        Some(mut child) => {
            expect();
            std::thread::spawn(move || {
                let _ = child.wait();
                // Handled on the UI thread, like every other message to the launcher.
                crate::ipc::send(crate::ipc::Msg::WelcomeClosed);
            });
        }
        None => WATCHED.store(false, Ordering::Relaxed),
    }
}

/// The wizard shows `page`; `welcome::PAGES` means the user finished it.
pub fn page(page: usize) {
    if page >= welcome::PAGES {
        FINISHED.store(true, Ordering::Relaxed);
    } else {
        PAGE.store(page, Ordering::Relaxed);
        FURTHEST.fetch_max(page, Ordering::Relaxed);
    }
}

/// The shortcut was pressed while the wizard shows its shortcut page.
pub fn demonstrating() -> bool {
    is_open() && PAGE.load(Ordering::Relaxed) == HOTKEY_PAGE
}

/// The launcher shows itself a moment after the key caps react, then hides again.
pub fn demonstrate() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(450));
        crate::ipc::send(crate::ipc::Msg::Demo);
    });
}

/// The wizard process ended. If it ended before the last page, remind the user of what it
/// could not settle: a shortcut that does not work, and Everything when the wizard never got
/// to its page.
pub fn closed() {
    let finished = FINISHED.load(Ordering::Relaxed);
    let furthest = FURTHEST.load(Ordering::Relaxed);
    OPEN.store(false, Ordering::Relaxed);
    WATCHED.store(false, Ordering::Relaxed);
    crate::trace(&format!("welcome wizard closed: finished {finished}, furthest page {furthest}"));
    if finished {
        return;
    }
    crate::tray::notify_if_hotkey_broken();
    if furthest < EVERYTHING_PAGE && crate::config::get().use_everything {
        std::thread::spawn(|| {
            let lines = troubleshoot::diagnose(&troubleshoot::gather());
            if lines.iter().any(|l| l.status == troubleshoot::Status::Failed) {
                notify::show(&t("welcome.everything.problem"), &t("faults.click"), OnClick::Troubleshoot);
            }
        });
    }
}
