#![windows_subsystem = "windows"]
//! kitje — a small Spotlight-style launcher for Windows, searching with Everything.

mod app;
mod apps;
mod autostart;
mod browsers;
mod calc;
mod catalog;
mod chrome;
mod completion;
mod config;
mod currency;
mod everything;
mod faults;
mod glass;
mod shadow;
mod history;
mod i18n;
mod icons;
mod install;
mod ime;
mod d3d;
mod ipc;
mod item;
mod matching;
mod motion;
mod net;
mod notify;
mod online;
mod plugins;
mod scope;
mod settings_ui;
mod style;
mod tray;
mod troubleshoot;
mod troubleshoot_ui;
mod welcome;
mod welcome_pages;
mod welcome_ui;
mod welcome_watch;
mod win;
mod window_loop;
mod winlist;

use eframe::egui;

/// With `KITJE_TRACE` set, append timing notes to `%TEMP%\kitje-trace.log`.
pub fn trace(msg: &str) {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("KITJE_TRACE").is_some());
    if *ON {
        use std::io::Write;
        let path = std::env::temp_dir().join("kitje-trace.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let _ = writeln!(f, "{} {msg}", now.as_millis());
        }
    }
}

/// Set by `--show [text]`: open the window right away, with this search filled in.
pub static SHOW_ON_START: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--raw") {
        // --raw "<everything search>" <sort> <max>: time one Everything query.
        let sort = args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(14);
        let max = args.get(i + 3).and_then(|s| s.parse().ok()).unwrap_or(150);
        everything::bench(args.get(i + 1).map(String::as_str).unwrap_or(""), sort, max);
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--bench-typing") {
        bench_typing(
            args.get(i + 1).map(String::as_str).unwrap_or("chrome"),
            args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(120),
        );
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--query") {
        cli_query(args.get(i + 1).map(String::as_str).unwrap_or(""));
        return;
    }

    if let Some(i) = args.iter().position(|a| a == "--dict") {
        let (tx, rx) = online::spawn(|| {});
        let _ = tx.send(online::Request::Dict { id: 1, word: args.get(i + 1).cloned().unwrap_or_default() });
        if let Ok(online::Response::Dict { entries, .. }) = rx.recv() {
            println!("{entries:#?}");
        }
        return;
    }
    if args.iter().any(|a| a == "--reload") {
        // After editing config.toml by hand: tell the running kitje to pick it up.
        if !ipc::send(ipc::Msg::Reload) {
            eprintln!("kitje is not running");
        }
        return;
    }
    if args.iter().any(|a| a == "--quit") {
        // Used by the installer before it replaces kitje.exe. Exit code: 0 = kitje was running
        // and has quit, 1 = it was not running, 2 = it is still running.
        if !ipc::send(ipc::Msg::Quit) {
            std::process::exit(1);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while win::instance_running("launcher") {
            if std::time::Instant::now() > deadline {
                std::process::exit(2);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--autostart") {
        // Used by the installer: `--autostart on` starts this kitje.exe with Windows.
        match args.get(i + 1).map(String::as_str) {
            Some("on") => win::set_autostart(true),
            Some("off") => win::set_autostart(false),
            _ => std::process::exit(1),
        }
        return;
    }
    if args.iter().any(|a| a == "--welcome") {
        welcome_ui::run_window(args.iter().any(|a| a == "--first-run"));
        return;
    }
    if args.iter().any(|a| a == "--everything") {
        troubleshoot_ui::run_window();
        return;
    }
    if args.iter().any(|a| a == "--settings") {
        let row = args.iter().position(|a| a == "--row").and_then(|i| args.get(i + 1)).cloned();
        settings_ui::run(row);
        return;
    }

    if let Some(i) = args.iter().position(|a| a == "--show") {
        let _ = SHOW_ON_START.set(args.get(i + 1).cloned().unwrap_or_default());
    }

    if !win::acquire_single_instance() {
        // Already running: starting kitje again opens the launcher of that one.
        ipc::send(ipc::Msg::Show);
        return;
    }
    win::close_windows_with_launcher();

    // First run: write the settings for the system language before anything reads them, so
    // they are complete even if the welcome wizard is closed half-way.
    let first_run = welcome::is_first_run(&config::dir());
    if first_run {
        let lang = i18n::resolve("auto", &i18n::system_language());
        let _ = config::save(&welcome::defaults_for(lang.code()));
    }
    autostart::fix_path();
    // Starts Everything if needed, and notifies if something is wrong with it.
    faults::check_in_background();
    let cfg = config::get();
    if first_run {
        welcome_watch::expect();
    }
    tray::register_hotkey();
    let _tray = tray::create();
    ipc::listen(tray::reload);
    if first_run {
        welcome_ui::open(true);
    }

    let viewport = egui::ViewportBuilder::default()
        .with_title("kitje")
        .with_app_id("kitje")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_inner_size([cfg.width, 60.0])
        .with_position([-32000.0, -32000.0]);
    // Direct3D 11 into a composition swap chain; eframe's OpenGL renderer when that cannot
    // start, or with KITJE_RENDERER=glow (to compare, or to work around a driver).
    if window_loop::wanted() {
        match window_loop::run("launcher window", viewport.clone(), window_loop::Show::ByApp, |ctx, hwnd| app::Kitje::new(ctx, Some(hwnd))) {
            Ok(()) => return,
            Err(window_loop::Error::Fatal(e)) => {
                win::message_box(&format!("kitje could not start: {e}"));
                return;
            }
            Err(window_loop::Error::Unavailable(e)) => trace(&format!("Direct3D composition unavailable ({e}); using OpenGL")),
        }
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, ..Default::default() };
    if let Err(e) = eframe::run_native("kitje", options, Box::new(|cc| Ok(Box::new(app::Kitje::from_eframe(cc))))) {
        win::message_box(&format!("kitje could not start: {e}"));
    }
}

/// `kitje --bench-typing chrome 120`: type `text` one letter every `gap_ms` into the real
/// search worker and print when each stage of results comes back.
fn bench_typing(text: &str, gap_ms: u64) {
    use std::io::Write;
    use std::time::{Duration, Instant};
    let cfg = config::get();
    apps::load_now();
    let (tx, rx) = everything::spawn(|| {});
    let start = Instant::now();
    let mut out = std::io::stdout().lock();
    let mut sent = Vec::new();
    let mut typed = String::new();
    for (id, ch) in text.chars().enumerate() {
        typed.push(ch);
        let id = id as u64 + 1;
        sent.push(start.elapsed());
        let _ = writeln!(out, "{:>5} ms  type {:?}", start.elapsed().as_millis(), typed);
        let _ = tx.send(everything::Request::Search { id, query: typed.clone(), excludes: cfg.exclude.clone(), within: None });
        let until = Instant::now() + Duration::from_millis(gap_ms);
        while let Ok(r) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            let t = start.elapsed();
            let _ = writeln!(
                out,
                "{:>5} ms    results for #{} ({} hits) {} ms after its keystroke",
                t.as_millis(),
                r.id,
                r.hits.len(),
                (t - sent[r.id as usize - 1]).as_millis()
            );
        }
    }
    while let Ok(r) = rx.recv_timeout(Duration::from_millis(1000)) {
        let t = start.elapsed();
        let _ = writeln!(
            out,
            "{:>5} ms    results for #{} ({} hits) {} ms after its keystroke",
            t.as_millis(),
            r.id,
            r.hits.len(),
            (t - sent[r.id as usize - 1]).as_millis()
        );
    }
}

/// `kitje --query text` prints what the launcher would find. Handy for checking ranking.
fn cli_query(q: &str) {
    use std::io::Write;
    let cfg = config::get();
    let mut out = std::io::stdout().lock();
    let (hits, error) = everything::search_all(q, &cfg.exclude);
    for h in hits.iter().take(30) {
        let _ = writeln!(out, "{:>6}  {:<6?}  {}  ({})", h.score, h.kind, h.title, h.path);
    }
    if let Some(e) = error {
        let _ = writeln!(out, "error: {e}");
    }
}
