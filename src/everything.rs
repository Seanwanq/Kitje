//! Search on a dedicated worker thread: apps (local), files you opened before (local), and
//! files through the Everything SDK (voidtools).
//!
//! Results come back in stages so typing feels instant: apps and history right away, then
//! the fast "name starts with" query (~25 ms), then the "name contains" query. As soon as
//! a newer keystroke arrives, the remaining stages of the old search are dropped.
//!
//! The SDK keeps global state and is not thread safe, so every call goes through this thread.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::matching::Needle;

/// The parts of voidtools' Everything SDK (`vendor/everything-sdk`, built by `build.rs`) that kitje
/// uses, declared after `Everything.h`.
mod ffi {
    #![allow(non_snake_case)]
    #[link(name = "everything-sdk", kind = "static")]
    unsafe extern "system" {
        pub fn Everything_SetSearchW(s: *const u16);
        pub fn Everything_SetMax(max: u32);
        pub fn Everything_SetSort(sort: u32);
        pub fn Everything_SetRequestFlags(flags: u32);
        pub fn Everything_SetMatchPath(enable: i32);
        pub fn Everything_QueryW(wait: i32) -> i32;
        pub fn Everything_GetLastError() -> u32;
        pub fn Everything_GetNumResults() -> u32;
        pub fn Everything_IsFolderResult(i: u32) -> i32;
        pub fn Everything_GetResultFileNameW(i: u32) -> *const u16;
        pub fn Everything_GetResultPathW(i: u32) -> *const u16;
        pub fn Everything_GetResultRunCount(i: u32) -> u32;
        pub fn Everything_IncRunCountFromFileNameW(path: *const u16) -> u32;
        pub fn Everything_GetMajorVersion() -> u32;
        pub fn Everything_IsDBLoaded() -> i32;
    }
}

/// Whether Everything answers, and whether its index is loaded. The SDK is not thread safe:
/// call this only where no search worker runs (the troubleshooter process).
pub fn ipc_status() -> (bool, bool) {
    unsafe {
        let connected = ffi::Everything_GetMajorVersion() != 0;
        (connected, connected && ffi::Everything_IsDBLoaded() != 0)
    }
}

const REQUEST_FILE_NAME: u32 = 0x1;
const REQUEST_PATH: u32 = 0x2;
const REQUEST_RUN_COUNT: u32 = 0x400;
const SORT_DATE_MODIFIED_DESCENDING: u32 = 14;
const ERROR_IPC: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    App,
    Folder,
    File,
}

#[derive(Debug, Clone)]
pub struct Hit {
    /// What to show: the file name, or the app's name.
    pub title: String,
    /// The containing folder.
    pub dir: String,
    /// Full path, or `shell:AppsFolder\…` for apps.
    pub path: String,
    pub kind: Kind,
    pub score: i64,
}

pub struct Response {
    pub id: u64,
    /// Ranked, best first.
    pub hits: Vec<Hit>,
    /// Set when Everything could not be reached.
    pub error: Option<String>,
    /// The error is that Everything does not answer at all (rather than a failed search).
    pub unreachable: bool,
    /// No more stages will follow for this search.
    pub done: bool,
}

pub enum Request {
    /// `within`: only in this folder and its subfolders (issue #54).
    Search { id: u64, query: String, excludes: Vec<String>, within: Option<String> },
    /// The user opened this path: rank it higher next time.
    Opened(String),
}

struct SearchJob {
    id: u64,
    query: String,
    excludes: Vec<String>,
    within: Option<String>,
}

/// The worker's mailbox: "opened" notes are handled at once, only the newest search is kept.
struct Inbox {
    rx: Receiver<Request>,
    pending: Option<SearchJob>,
}

impl Inbox {
    fn take(&mut self, req: Request) {
        match req {
            Request::Opened(path) => opened(&path),
            Request::Search { id, query, excludes, within } => self.pending = Some(SearchJob { id, query, excludes, within }),
        }
    }

    /// Is a newer search waiting? Never blocks.
    fn newer_waiting(&mut self) -> bool {
        while let Ok(req) = self.rx.try_recv() {
            self.take(req);
        }
        self.pending.is_some()
    }

    /// The next search to run, waiting for one if needed.
    fn next(&mut self) -> Option<SearchJob> {
        loop {
            self.newer_waiting();
            if let Some(job) = self.pending.take() {
                return Some(job);
            }
            let req = self.rx.recv().ok()?;
            self.take(req);
        }
    }
}

pub fn spawn(on_result: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Response>) {
    let (req_tx, req_rx) = channel::<Request>();
    let (resp_tx, resp_rx) = channel::<Response>();
    std::thread::Builder::new()
        .name("search".into())
        .spawn(move || {
            crate::apps::load_now();
            let mut inbox = Inbox { rx: req_rx, pending: None };
            'jobs: while let Some(job) = inbox.next() {
                let mut search = Search::new(&job.query, &job.excludes, job.within.as_deref());
                let send = |search: &Search, done: bool| {
                    let ok = resp_tx
                        .send(Response { id: job.id, hits: search.ranked(), error: search.error.clone(), unreachable: search.unreachable, done })
                        .is_ok();
                    on_result();
                    ok
                };
                // In fallback mode kitje does not ask Everything at all.
                let stages = if crate::config::get().use_everything { search.file_stages() } else { Vec::new() };
                let last = stages.len();
                // Stage 0: apps and history, no Everything round trip (not inside a folder).
                if search.within.is_none() {
                    search.add_local();
                }
                if !send(&search, last == 0) {
                    break;
                }
                for (i, stage) in stages.into_iter().enumerate() {
                    if inbox.newer_waiting() {
                        continue 'jobs; // the user kept typing
                    }
                    if !search.run(&stage) {
                        send(&search, true);
                        break;
                    }
                    if !send(&search, i + 1 == last) {
                        break 'jobs;
                    }
                }
            }
        })
        .expect("spawn search thread");
    (req_tx, resp_rx)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

fn opened(path: &str) {
    crate::history::record(path);
    if !path.starts_with("shell:") {
        let w = wide(path);
        unsafe { ffi::Everything_IncRunCountFromFileNameW(w.as_ptr()) };
    }
}

struct Raw {
    name: String,
    dir: String,
    folder: bool,
    run_count: u32,
}

fn query(search: &str, sort: u32, max: u32) -> Result<Vec<Raw>, (String, bool)> {
    let started = std::time::Instant::now();
    let result = query_inner(search, sort, max);
    if std::env::var_os("KITJE_TRACE").is_some() {
        println!(
            "  [{:>5} ms] n={:<4} {}",
            started.elapsed().as_millis(),
            result.as_ref().map(|r| r.len()).unwrap_or(0),
            search
        );
    }
    result
}

/// `kitje --raw "<search>" <sort> <max>`: time one Everything query.
pub fn bench(search: &str, sort: u32, max: u32) {
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let n = query_inner(search, sort, max).map(|r| r.len()).unwrap_or(0);
        println!("{:>5} ms  n={n}", t.elapsed().as_millis());
    }
}

/// The error text, and whether Everything did not answer at all.
fn query_inner(search: &str, sort: u32, max: u32) -> Result<Vec<Raw>, (String, bool)> {
    let w = wide(search);
    unsafe {
        ffi::Everything_SetSearchW(w.as_ptr());
        ffi::Everything_SetMatchPath(0);
        ffi::Everything_SetMax(max);
        ffi::Everything_SetSort(sort);
        ffi::Everything_SetRequestFlags(REQUEST_FILE_NAME | REQUEST_PATH | REQUEST_RUN_COUNT);
        if ffi::Everything_QueryW(1) == 0 {
            let err = ffi::Everything_GetLastError();
            return Err(if err == ERROR_IPC {
                (crate::i18n::t("everything.not_running"), true)
            } else {
                (crate::i18n::tf("everything.query_failed", &[("code", &err.to_string())]), false)
            });
        }
        let n = ffi::Everything_GetNumResults();
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            out.push(Raw {
                name: from_wide(ffi::Everything_GetResultFileNameW(i)),
                dir: from_wide(ffi::Everything_GetResultPathW(i)),
                folder: ffi::Everything_IsFolderResult(i) != 0,
                run_count: ffi::Everything_GetResultRunCount(i),
            });
        }
        Ok(out)
    }
}

/// One Everything query and how much its order (newest first) counts.
struct Stage {
    search: String,
    max: u32,
    recency: i64,
}

/// The results of one search string, filled in stage by stage.
struct Search {
    q: String,
    needle: String,
    /// The same, for names that may also match by pinyin (apps and history, not Everything's files).
    matcher: Needle,
    /// Lowercase path fragments to drop. Filtered here, not in the Everything query:
    /// path filters there make Everything build the full path of every match (20× slower).
    excludes: Vec<String>,
    /// Only in this folder and its subfolders, without a trailing backslash (issue #54).
    within: Option<String>,
    hits: Vec<Hit>,
    seen: HashSet<String>,
    error: Option<String>,
    unreachable: bool,
}

impl Search {
    fn new(q: &str, excludes: &[String], within: Option<&str>) -> Self {
        let q = q.trim().to_string();
        let mut excludes: Vec<String> = excludes.iter().map(|e| e.to_lowercase()).collect();
        // Start-menu shortcuts are already listed as apps; inside a folder, show what is there.
        if within.is_none() {
            excludes.extend(start_menu_roots().into_iter().map(|r| r.to_lowercase()));
        }
        let within = within.map(|w| w.trim_end_matches('\\').to_string());
        let matcher = Needle::new(&q, crate::config::get().pinyin);
        Self {
            needle: q.to_lowercase(),
            matcher,
            q,
            excludes,
            within,
            hits: Vec::new(),
            seen: HashSet::new(),
            error: None,
            unreachable: false,
        }
    }

    fn ranked(&self) -> Vec<Hit> {
        let mut hits = self.hits.clone();
        hits.sort_by(|a, b| b.score.cmp(&a.score));
        hits
    }

    /// Apps from the Start menu's list, and files opened from kitje before.
    fn add_local(&mut self) {
        if self.needle.is_empty() {
            return;
        }
        for app in crate::apps::snapshot() {
            let m = self.matcher.score(&app.lower);
            if m > 0 {
                let path = app.launch_path();
                // Apps come first, like in Spotlight.
                let score = m + 1500 + run_bonus(crate::history::count(&path));
                self.seen.insert(path.to_lowercase());
                self.hits.push(Hit { title: app.name, dir: String::new(), path, kind: Kind::App, score });
            }
        }
        for (path, count) in crate::history::files_matching(&self.matcher) {
            let p = std::path::Path::new(&path);
            let (Some(name), Some(dir)) = (p.file_name(), p.parent()) else { continue };
            let Ok(meta) = std::fs::metadata(p) else { continue }; // deleted since
            let raw = Raw {
                name: name.to_string_lossy().into(),
                dir: dir.to_string_lossy().into(),
                folder: meta.is_dir(),
                run_count: count,
            };
            self.add_file(raw, 0, true);
        }
    }

    fn file_stages(&self) -> Vec<Stage> {
        file_stages(&self.q, self.within.as_deref())
    }

    /// Run one Everything query. Returns false when Everything can't be used.
    fn run(&mut self, stage: &Stage) -> bool {
        match query(&stage.search, SORT_DATE_MODIFIED_DESCENDING, stage.max) {
            Ok(raws) => {
                crate::faults::mark_working();
                let n = raws.len().max(1) as i64;
                for (i, r) in raws.into_iter().enumerate() {
                    self.add_file(r, stage.recency * (n - i as i64) / n, false);
                }
                true
            }
            Err((e, unreachable)) => {
                self.error = Some(e);
                self.unreachable = unreachable;
                false
            }
        }
    }

    /// `pinyin`: may match by pinyin (files from the history), not only directly.
    fn add_file(&mut self, r: Raw, recency_bonus: i64, pinyin: bool) {
        let path = join(&r.dir, &r.name);
        let key = path.to_lowercase();
        if self.excludes.iter().any(|e| key.contains(e.as_str())) || !self.seen.insert(key) {
            return;
        }
        let lower = r.name.to_lowercase();
        let stem = lower.rsplit_once('.').map(|(s, _)| s).filter(|s| !s.is_empty()).unwrap_or(&lower);
        let m = if pinyin {
            self.matcher.score(&lower).max(self.matcher.score(stem))
        } else {
            match_score(&lower, &self.needle).max(match_score(stem, &self.needle))
        };
        let runs = r.run_count.max(crate::history::count(&path));
        let depth = r.dir.matches('\\').count() as i64;
        let mut score = m + run_bonus(runs) + recency_bonus - depth * 4 + location_bonus(&r.dir);
        // Inside a folder, what is right in it comes before what is deeper down.
        if self.within.as_deref().is_some_and(|w| r.dir.trim_end_matches('\\').eq_ignore_ascii_case(w)) {
            score += 150;
        }
        let kind = if r.folder { Kind::Folder } else { Kind::File };
        if kind == Kind::Folder {
            score += 20;
        } else if is_noise_ext(&lower) {
            score -= 300;
        }
        self.hits.push(Hit { title: r.name, dir: r.dir, path, kind, score });
    }
}

/// The Everything queries for `q`, in order. Inside a folder, every query is limited to it (a
/// term with a backslash matches the full path), and an empty `q` lists the folder itself,
/// newest first.
fn file_stages(q: &str, within: Option<&str>) -> Vec<Stage> {
    let scope = within.map(|w| format!("\"{w}\\\" ")).unwrap_or_default();
    if q.is_empty() {
        return match within {
            Some(w) => vec![Stage { search: format!("parent:\"{w}\""), max: 200, recency: 200 }],
            None => Vec::new(),
        };
    }
    let plain = !q.contains([' ', ':', '"', '\\', '*', '?', '|', '<', '>']);
    let mut stages = Vec::new();
    if plain {
        stages.push(Stage { search: format!("{scope}startwith:\"{q}\""), max: 400, recency: 40 });
    }
    // One letter: names starting with it are what you want (and "contains" is 10k+ hits).
    // Inside a folder there are few enough files to ask for both at once.
    if !plain || q.chars().count() > 1 || within.is_some() {
        stages.push(Stage { search: format!("{scope}{q}"), max: 500, recency: 60 });
    }
    stages
}

/// All stages at once, for `kitje --query`.
pub fn search_all(q: &str, excludes: &[String]) -> (Vec<Hit>, Option<String>) {
    crate::apps::load_now();
    let mut search = Search::new(q, excludes, None);
    search.add_local();
    for stage in search.file_stages() {
        if !search.run(&stage) {
            break;
        }
    }
    (search.ranked(), search.error.clone())
}

/// The shared and the per-user Start Menu program folders.
fn start_menu_roots() -> Vec<String> {
    [std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into()), std::env::var("APPDATA").unwrap_or_default()]
        .iter()
        .filter(|r| !r.is_empty())
        .map(|r| format!("{}\\Microsoft\\Windows\\Start Menu\\Programs\\", r.trim_end_matches('\\')))
        .collect()
}

/// Things you made live in your user folder; system and program folders rank lower.
fn location_bonus(dir: &str) -> i64 {
    static PROFILE: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| std::env::var("USERPROFILE").unwrap_or_default().to_lowercase());
    let d = dir.to_lowercase();
    if d.contains("\\appdata\\") || d.contains("\\.") {
        -120 // app data and dot-folders (.vscode, .cargo, …)
    } else if !PROFILE.is_empty() && d.starts_with(PROFILE.as_str()) {
        80
    } else if d.starts_with("c:\\windows") || d.starts_with("c:\\programdata") {
        -150
    } else if d.starts_with("c:\\program files") {
        -60
    } else {
        0
    }
}

/// File types nobody opens from a launcher.
fn is_noise_ext(name: &str) -> bool {
    const NOISE: &[&str] = &[
        "dll", "sys", "pf", "mui", "cat", "lock", "pdb", "obj", "o", "pyc", "tmp", "etl", "manifest", "browser",
        "svg", "map", "d", "pak", "bin", "nls", "res", "rlib", "rmeta", "idx", "pack", "dat", "db-wal", "db-shm",
    ];
    name.rsplit_once('.').is_some_and(|(_, ext)| NOISE.contains(&ext))
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

fn run_bonus(run_count: u32) -> i64 {
    (run_count.min(30) as i64) * 25
}

/// Direct matching only: Everything's file names never match by pinyin.
pub use crate::matching::direct_score as match_score;

#[cfg(test)]
mod tests {
    use super::*;

    fn searches(q: &str, within: Option<&str>) -> Vec<String> {
        file_stages(q, within).into_iter().map(|s| s.search).collect()
    }

    #[test]
    fn plain_search_has_no_folder() {
        assert_eq!(searches("chr", None), ["startwith:\"chr\"", "chr"]);
        assert_eq!(searches("c", None), ["startwith:\"c\""]);
        assert!(searches("", None).is_empty());
    }

    #[test]
    fn inside_a_folder_every_query_is_limited_to_it() {
        let w = Some(r"C:\Users\me\project1");
        assert_eq!(searches("chr", w), [r#""C:\Users\me\project1\" startwith:"chr""#, r#""C:\Users\me\project1\" chr"#]);
        // One letter: few files in a folder, so "contains" too.
        assert_eq!(searches("c", w).len(), 2);
    }

    #[test]
    fn an_empty_query_inside_a_folder_lists_the_folder() {
        assert_eq!(searches("", Some(r"D:\work")), [r#"parent:"D:\work""#]);
    }

    #[test]
    fn a_trailing_backslash_on_the_folder_is_dropped() {
        let search = Search::new("x", &[], Some(r"C:\a\"));
        assert_eq!(search.within.as_deref(), Some(r"C:\a"));
    }
}
