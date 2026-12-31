//! Headless UI screenshots: renders the whole WordCraft window offscreen (wgpu), so it works
//! with a locked screen or a hidden window.
//!
//! `cargo run -p wordcraft-ui-egui --example ui_shot -- script.jsonl`
//!
//! The script is JSON lines: control-channel requests (`{"method": …, "params": …}`, see
//! `docs/control-protocol.md`), `{"shot": "/abs/out.png"}` to save the window as PNG, or
//! `{"steps": n}` to run extra frames, or `{"wait": ms}` to keep running frames for a while (for
//! background work such as a Zotero session). The window is 1440×900 pt at 2× and opens the sample
//! document unless the first line is `{"empty": true}`; `{"empty": true, "startScreen": true}`
//! starts the way the desktop app does with nothing to open (File › Home, #766). A line
//! `{"width": w}`, `{"height": h}` or `{"ppp": s}` sets the window size in points or its pixels
//! per point (e.g. 1.45 for a 145 % desktop, to see text as it is drawn there).
//! `{"demoPacks": true}` lists a few sample Language packs (installs only record themselves), and
//! (with `{"network": true}` on a line, downloading is already on) `{"demoPacks": "store"}` uses a real font store, as the desktop app does, in a new temporary
//! folder rather than the person's, or in `"storeDir"` given on the same line (with
//! `CRAFT_LANGUAGE_PACK_INDEX` for a local pack index).
//! `{"protectFiles": "/abs/dir"}` holds open documents' files as the desktop app does (record in
//! that folder), and `{"removeFile": "/abs/file"}` deletes one from outside, to show the bar that
//! says a document's file went.
//! `{"writeFile": "/abs/file", "text": "…"}` writes one from outside, and `{"recovery": "/abs/dir"}`
//! brings back the unsaved work kept in that folder. `{"click": "label"}` presses the button with that
//! label, and `{"saveAs": "/abs/file"}` answers Save As with that file.

use craft::automation::control::{ControlChannel, ControlRequest};
use egui_kittest::kittest::Queryable as _;
use wordcraft_engine::Session;
use wordcraft_ui_egui::{Services, WordApp};

static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() {
    // As the desktop app starts.
    wordcraft_ui_egui::brand::use_british_spelling();
    let path = std::env::args().nth(1).expect("usage: ui_shot script.jsonl");
    let script = std::fs::read_to_string(&path).expect("read script");
    let (tx, rx) = std::sync::mpsc::channel::<ControlRequest>();
    let lines: Vec<serde_json::Value> =
        script.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).expect("json line")).collect();
    let doc = if lines.first().is_some_and(|l| l.get("empty").is_some()) {
        wordcraft_doc::Document::new()
    } else {
        wordcraft_engine::sample::sample_document()
    };
    match lines.iter().find_map(|l| l.get("demoPacks")) {
        Some(serde_json::Value::String(s)) if s == "store" => {
            // `"storeDir"` on the same line names the folder (to show packs put there beforehand).
            let dir = lines
                .iter()
                .find_map(|l| l.get("storeDir").and_then(|v| v.as_str()))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join(format!("ui_shot-font-store-{}", std::process::id())));
            wordcraft_engine::packs::use_font_store_in(dir, true);
        }
        Some(_) => {
            // `"network": true` on a line has downloading already on (to show what follows a click on Add a language…).
            let backend = wordcraft_engine::packs::FixedBackend::sample();
            if lines.iter().any(|l| l.get("network") == Some(&serde_json::Value::Bool(true))) {
                backend.network.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            wordcraft_engine::packs::set_backend(Some(std::sync::Arc::new(backend)));
        }
        None => {}
    }
    let mut app = WordApp::new(Session::new(doc), Services::default()).with_control(ControlChannel::new(rx));
    if lines.first().is_some_and(|l| l.get("startScreen").is_some()) {
        app.start_screen();
    }
    let w = lines.iter().find_map(|l| l.get("width").and_then(|v| v.as_f64())).unwrap_or(1440.0) as f32;
    let h = lines.iter().find_map(|l| l.get("height").and_then(|v| v.as_f64())).unwrap_or(900.0) as f32;
    let ppp = lines.iter().find_map(|l| l.get("ppp").and_then(|v| v.as_f64())).map(|p| p.clamp(0.5, 4.0)).unwrap_or(2.0) as f32;
    let mut harness =
        egui_kittest::Harness::builder().with_size(egui::vec2(w, h)).with_pixels_per_point(ppp).with_max_steps(1_000_000).wgpu().build_ui_state(
            |ui, app: &mut WordApp| {
                if !READY.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let ctx = ui.ctx().clone();
                app.logic(&ctx);
                app.ui(ui);
            },
            app,
        );
    harness.input_mut().max_texture_side = Some(8192);
    // PLAN(app-hub): craft-ui `testing` feature and craft-automation in dev-dependencies
    // PLAN(shell-w11): assumed `wordcraft_ui_egui::ui_fonts` and `i18n::Lang::EN`
    if let Err(error) = craft::ui::shell::embed::install(
        &harness.ctx,
        craft::ui::testing::install_spec(),
        &wordcraft_ui_egui::ui_fonts(wordcraft_ui_egui::i18n::Lang::EN),
    ) {
        eprintln!("installing the UI runtime failed: {error:?}");
        std::process::exit(1);
    }
    READY.store(true, std::sync::atomic::Ordering::Relaxed);
    step_n(&mut harness, 6);
    for l in lines {
        if let Some(p) = l.get("shot").and_then(|v| v.as_str()) {
            step_n(&mut harness, 4);
            match harness.render() {
                Ok(img) => {
                    img.save(p).expect("save png");
                    println!("{p}");
                }
                Err(e) => eprintln!("render failed: {e}"),
            }
        } else if file_step(&mut harness, &l) {
            // Done there.
        } else if l.get("assistantSamples").is_some() {
            // Sample answers in the Assistant pane; nothing is sent and no keychain is read.
            wordcraft_ui_egui::assistant::show_samples(harness.state_mut());
        } else if l.get("assistantPack").is_some() {
            // A saved lesson pack in the Assistant pane; nothing is sent or written.
            wordcraft_ui_egui::assistant::show_pack_sample(harness.state_mut());
        } else if let Some(n) = l.get("steps").and_then(|v| v.as_u64()) {
            step_n(&mut harness, n as usize);
        } else if let Some(ms) = l.get("wait").and_then(|v| v.as_u64()) {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end {
                step(&mut harness);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        } else if let Some(m) = l.get("method").and_then(|v| v.as_str()) {
            let (req, reply) = ControlRequest::new(m, l.get("params").cloned().unwrap_or_default());
            tx.send(req).expect("send");
            for _ in 0..60 {
                step(&mut harness);
                if let Ok(r) = reply.try_recv() {
                    let s = r.to_string();
                    // `UI_SHOT_FULL=1` prints whole replies (e.g. `document.inspect` for scripted checks).
                    let cut = if std::env::var_os("UI_SHOT_FULL").is_some() { s.len() } else { s.len().min(300) };
                    println!("{m}: {}", s.get(..cut).unwrap_or(&s));
                    break;
                }
            }
            step_n(&mut harness, 2);
        }
    }
}

/// The steps that stand in for the desktop app's files, or press a button: whether `l` was one.
fn file_step(harness: &mut egui_kittest::Harness<'_, WordApp>, l: &serde_json::Value) -> bool {
    if let Some(dir) = l.get("protectFiles").and_then(|v| v.as_str()) {
        // Holds open documents' files as the desktop app does, with the record in `dir`.
        if let Err(e) = harness.state_mut().session.enable_file_protection(std::path::Path::new(dir)) {
            eprintln!("protectFiles: {e}");
        }
    } else if let Some(dir) = l.get("recovery").and_then(|v| v.as_str()) {
        // Keeps and brings back unsaved work in `dir`, as the desktop app does at start.
        if let Err(e) = harness.state_mut().session.enable_recovery(std::path::PathBuf::from(dir), std::sync::Arc::new(|| {})) {
            eprintln!("recovery: {e}");
        }
        for _ in 0..60 {
            step(harness);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    } else if let Some(p) = l.get("writeFile").and_then(|v| v.as_str()) {
        // Another program saves the file while it is open here.
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(p).status();
        if let Err(e) = std::fs::write(p, l.get("text").and_then(|v| v.as_str()).unwrap_or_default()) {
            eprintln!("writeFile {p}: {e}");
        }
        let end = std::time::Instant::now() + std::time::Duration::from_millis(2500);
        while std::time::Instant::now() < end {
            step(harness);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    } else if let Some(p) = l.get("removeFile").and_then(|v| v.as_str()) {
        // Deletes a file from outside the app (clearing a lock first), as a drive with no
        // flags would let happen, then gives the app a few seconds to notice.
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(p).status();
        if let Err(e) = std::fs::remove_file(p) {
            eprintln!("removeFile {p}: {e}");
        }
        let end = std::time::Instant::now() + std::time::Duration::from_millis(2500);
        while std::time::Instant::now() < end {
            step(harness);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    } else if let Some(label) = l.get("click").and_then(|v| v.as_str()) {
        match harness.query_by_label(label) {
            Some(node) => node.click(),
            None => eprintln!("click: nothing is labelled {label}"),
        }
        step_n(harness, 6);
    } else if let Some(p) = l.get("saveAs").and_then(|v| v.as_str()) {
        if let Err(e) = harness.state_mut().save_as_picked(p.to_string()) {
            eprintln!("saveAs {p}: {e}");
        }
        step_n(harness, 6);
    } else {
        return false;
    }
    true
}

/// Hands the app's frame input to the runtime and advances one UI frame.
fn step(harness: &mut egui_kittest::Harness<'_, WordApp>) {
    let ctx = harness.ctx.clone();
    craft::ui::shell::embed::before_input(&ctx, |out| harness.state_mut().frame_input(out));
    harness.step();
}

fn step_n(harness: &mut egui_kittest::Harness<'_, WordApp>, n: usize) {
    for _ in 0..n {
        step(harness);
    }
}
