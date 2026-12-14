//! Everything faults while kitje runs, sent as notifications: at most one per kind of fault
//! each time kitje starts, and never when the user chose to go without Everything
//! (**fallback mode**, GLOSSARY.md). A click opens the Everything troubleshooter.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::i18n::t;
use crate::notify::{self, OnClick};
use crate::troubleshoot::{self, Facts};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fault {
    /// Not running, and starting it failed.
    StartFailed,
    /// Running, but kitje cannot reach it.
    Unreachable,
    /// A search came back with an error.
    QueryFailed,
    /// Everything 1.5 alpha, which kitje cannot talk to.
    Alpha,
    /// It worked before and is now gone.
    Uninstalled,
}

impl Fault {
    fn key(self) -> &'static str {
        match self {
            Fault::StartFailed => "faults.start_failed",
            Fault::Unreachable => "faults.unreachable",
            Fault::QueryFailed => "faults.query_failed",
            Fault::Alpha => "faults.alpha",
            Fault::Uninstalled => "faults.uninstalled",
        }
    }
}

/// What is wrong, looking at Everything after kitje tried to start it. `worked_before`: kitje
/// has searched with Everything on this PC before. Only 1.5 alpha is a fault from the start;
/// the rest are faults only when it used to work. What never worked (not installed, Lite,
/// never started) is for the welcome wizard, the hint row and the troubleshooter.
pub fn classify(f: &Facts, worked_before: bool) -> Option<Fault> {
    let alpha = f.alpha_window || f.exe.as_ref().is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains("1.5a"));
    let installed = f.exe.is_some() || f.process || f.client_window || f.alpha_window;
    if alpha {
        Some(Fault::Alpha)
    } else if !worked_before || f.client_window {
        None
    } else if !installed {
        Some(Fault::Uninstalled)
    } else if !f.process {
        Some(Fault::StartFailed)
    } else {
        Some(Fault::Unreachable)
    }
}

/// Remembers which faults were sent in this run.
#[derive(Default)]
pub struct Notifier {
    sent: HashSet<Fault>,
}

impl Notifier {
    /// Should this fault be sent now? Each kind once; never in fallback mode.
    pub fn should_send(&mut self, fault: Fault, use_everything: bool) -> bool {
        use_everything && self.sent.insert(fault)
    }
}

static NOTIFIER: Mutex<Option<Notifier>> = Mutex::new(None);

pub fn report(fault: Fault) {
    let send = NOTIFIER.lock().unwrap().get_or_insert_with(Notifier::default).should_send(fault, crate::config::get().use_everything);
    if send {
        crate::trace(&format!("Everything fault: {fault:?}"));
        notify::show(&t(fault.key()), &t("faults.click"), OnClick::Troubleshoot);
    }
}

fn seen_file() -> std::path::PathBuf {
    crate::config::dir().join("everything-worked")
}

pub fn worked_before() -> bool {
    seen_file().exists()
}

/// A search through Everything succeeded: remember it, so losing Everything later is a fault.
pub fn mark_working() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !DONE.swap(true, Ordering::Relaxed) && !worked_before() {
        let _ = std::fs::write(seen_file(), b"");
    }
}

/// Make sure Everything runs, and report what is wrong if it does not. On a thread of its
/// own; only one check runs at a time.
pub fn check_in_background() {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if !crate::config::get().use_everything || RUNNING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        let mut facts = troubleshoot::look();
        if !facts.client_window && !facts.alpha_window && (facts.exe.is_some() || facts.process) {
            troubleshoot::start();
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(250));
                facts = troubleshoot::look();
                if facts.client_window {
                    break;
                }
            }
        }
        if let Some(fault) = classify(&facts, worked_before()) {
            report(fault);
        }
        RUNNING.store(false, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Facts {
        Facts { exe: Some(r"C:\Program Files\Everything\Everything.exe".into()), ..Default::default() }
    }

    #[test]
    fn classifies_what_went_wrong() {
        assert_eq!(classify(&Facts { process: true, client_window: true, ..installed() }, true), None);
        assert_eq!(classify(&installed(), true), Some(Fault::StartFailed));
        assert_eq!(classify(&Facts { process: true, ..installed() }, true), Some(Fault::Unreachable));
        assert_eq!(classify(&Facts { process: true, alpha_window: true, ..Default::default() }, false), Some(Fault::Alpha));
        assert_eq!(classify(&Facts::default(), true), Some(Fault::Uninstalled));
        // Never had it: not a fault.
        assert_eq!(classify(&Facts::default(), false), None);
    }

    #[test]
    fn what_never_worked_is_not_a_fault() {
        // "原来能用，现在用不了": installed but never searched with, e.g. Lite, which has no
        // interface for other programs. The troubleshooter and the welcome wizard deal with it.
        assert_eq!(classify(&installed(), false), None);
        assert_eq!(classify(&Facts { process: true, lite: true, ..installed() }, false), None);
    }

    #[test]
    fn each_fault_is_sent_once_per_run() {
        let mut n = Notifier::default();
        assert!(n.should_send(Fault::StartFailed, true));
        assert!(!n.should_send(Fault::StartFailed, true));
        assert!(n.should_send(Fault::QueryFailed, true));
        assert!(!n.should_send(Fault::QueryFailed, true));
        assert!(n.should_send(Fault::Alpha, true));
    }

    #[test]
    fn nothing_is_sent_in_fallback_mode() {
        let mut n = Notifier::default();
        for fault in [Fault::StartFailed, Fault::Unreachable, Fault::QueryFailed, Fault::Alpha, Fault::Uninstalled] {
            assert!(!n.should_send(fault, false));
        }
        // Choosing Everything again later still sends.
        assert!(n.should_send(Fault::StartFailed, true));
    }
}
