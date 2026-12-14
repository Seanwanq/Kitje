//! What was opened from kitje and how often, so favourites rise to the top.
//! Kept in `%APPDATA%\kitje\history.txt` as `count<TAB>path` lines.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

static HISTORY: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(|| Mutex::new(load()));

fn file() -> std::path::PathBuf {
    crate::config::path().with_file_name("history.txt")
}

fn load() -> HashMap<String, u32> {
    std::fs::read_to_string(file())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (n, key) = l.split_once('\t')?;
            Some((key.to_string(), n.parse().ok()?))
        })
        .collect()
}

pub fn count(path: &str) -> u32 {
    HISTORY.lock().unwrap().get(path).copied().unwrap_or(0)
}

pub fn record(path: &str) {
    let mut map = HISTORY.lock().unwrap();
    *map.entry(path.to_string()).or_insert(0) += 1;
    let text: String = map.iter().map(|(k, n)| format!("{n}\t{k}\n")).collect();
    let _ = std::fs::write(file(), text);
}

/// Files and folders (not apps) opened before whose name matches the lowercase `needle`.
pub fn files_matching(needle: &str) -> Vec<(String, u32)> {
    HISTORY
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _)| !path.starts_with("shell:"))
        .filter(|(path, _)| {
            let name = path.rsplit('\\').next().unwrap_or(path).to_lowercase();
            crate::everything::match_score(&name, needle) > 0
        })
        .map(|(p, n)| (p.clone(), *n))
        .collect()
}
