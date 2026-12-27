//! File › Help and privacy: where to get help, what stays on this computer and what goes online,
//! the licences of the open source work inside, and what changed in this version. The same page,
//! in the same place, in every Gradespace app.

use craft::ui::buttons::Button;
use craft::ui::contract::{Gap, Props as _, Show as _, ShowContainer as _, clicked};
use craft::ui::display::Text;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::runtime::env::Env;
use craft::ui::style::rgba_color;
use egui::Ui;
use serde_json::json;

use super::{heading, label, subheading};
use crate::WordApp;
use crate::brand;

/// The widest a card grows, so its lines stay easy to read.
const WIDEST: f32 = 760.0;

/// What a card's buttons ask for, done once the page is drawn.
enum Ask {
    Open(String),
    Dialog(&'static str),
}

pub(super) fn show(ui: &mut Ui, app: &mut WordApp) {
    heading(ui, "Help and privacy");
    let made_by = crate::i18n::fmt(
        tl!("{product} {version}. Early access. Made by {company}."),
        &[("product", brand::PRODUCT), ("version", env!("CARGO_PKG_VERSION")), ("company", brand::COMPANY)],
    );
    let _ = Text::new(made_by).show(ui);
    let mut ask = None;
    card(ui, "Get help", |ui| {
        line(ui, &crate::i18n::fmt(tl!("Write to {address}. Say what you were doing and what you saw."), &[("address", brand::SUPPORT_EMAIL)]));
        let _ = Row::new().gap(Gap::Tight).show(ui, |ui, _| {
            if clicked(&Button::new(label("Email support")).id_salt("help-email").show(ui)) {
                ask = Some(Ask::Open(format!("mailto:{}", brand::SUPPORT_EMAIL)));
            }
            if clicked(&Button::new(label("All commands and shortcuts")).id_salt("help-commands").show(ui)) {
                ask = Some(Ask::Dialog("commands"));
            }
        });
    });
    card(ui, "Privacy", |ui| {
        line(ui, tl!("Your documents stay on this computer. There is no account and no tracking."));
        line(ui, tl!("These are the only things that go online, and only when you use them:"));
        for text in [
            tl!(
                "The Assistant sends your request, and the text it is about, to Claude or OpenAI through your own account. Your key is kept in this computer's keychain."
            ),
            tl!("Adding a language downloads its files from GitHub."),
            tl!("Links you press open in your browser."),
        ] {
            line(ui, &format!("•  {text}"));
        }
        line(ui, tl!("Writing on an iPad uses your own Wi-Fi: the pages come straight to this computer."));
        line(ui, tl!("Dictate is your computer's own dictation, so its own settings decide where speech is turned into text."));
    });
    card(ui, "Licences", |ui| {
        line(ui, tl!(brand::ORIGIN));
        line(ui, tl!("It is built on open source work by many people. Their licences are inside this app in full."));
        let _ = Row::new().gap(Gap::Tight).show(ui, |ui, _| {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(folder) = licences_folder()
                && clicked(&Button::new(label("Show the licences")).id_salt("help-licences").show(ui))
            {
                ask = Some(Ask::Open(folder_url(&folder)));
            }
            if clicked(&Button::new(label("About and credits")).id_salt("help-about").show(ui)) {
                ask = Some(Ask::Dialog("about"));
            }
        });
    });
    card(ui, "What's new", |ui| {
        line(ui, tl!("The changes in each version are listed on our releases page."));
        if clicked(&Button::new(label("See what changed")).id_salt("help-changes").show(ui)) {
            ask = Some(Ask::Open(brand::RELEASES_URL.to_string()));
        }
    });
    match ask {
        #[cfg(not(target_arch = "wasm32"))]
        Some(Ask::Open(url)) if !url.starts_with("https:") && open_outside(&url) => {}
        Some(Ask::Open(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
        Some(Ask::Dialog(name)) => {
            let _ = crate::dialogs::open(app, name, &json!({}));
        }
        None => {}
    }
}

fn line(ui: &mut Ui, text: &str) {
    let _ = Text::new(text.to_string()).show(ui);
}

/// A titled card in the page's column.
fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let env = Env::of(ui);
    let (color, space) = (&env.tokens.color, &env.tokens.space);
    let width = ui.available_width().min(WIDEST);
    let mut body = Some(body);
    egui::Frame::new()
        .fill(rgba_color(color.surface.panel))
        .stroke(egui::Stroke::new(env.tokens.stroke.thin, rgba_color(color.line.border)))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(space.pad.roomy)
        .show(ui, |ui| {
            ui.set_width((width - 2.0 * space.pad.roomy).max(0.0));
            let _ = Stack::new().fill_width().gap(Gap::Tight).show(ui, |ui, _| {
                subheading(ui, title);
                if let Some(body) = body.take() {
                    body(ui);
                }
            });
        });
}

/// The `Licences` folder packed inside the app (`scripts/gs-licences.py`), when this is a packed
/// copy: `Contents/Resources/Licences` in a Mac app, `Licences` beside the program elsewhere.
#[cfg(not(target_arch = "wasm32"))]
fn licences_folder() -> Option<std::path::PathBuf> {
    static FOLDER: std::sync::LazyLock<Option<std::path::PathBuf>> = std::sync::LazyLock::new(|| {
        let program = std::env::current_exe().ok()?;
        let beside = program.parent()?;
        [beside.parent().map(|contents| contents.join("Resources/Licences")), Some(beside.join("Licences"))]
            .into_iter()
            .flatten()
            .find(|p| p.is_dir())
    });
    FOLDER.clone()
}

/// Opens an email address in the mail program, or a folder in the file manager: the browser is the
/// wrong place for either, and everything `ctx.open_url` opens goes there. `false` when it can't.
#[cfg(not(target_arch = "wasm32"))]
fn open_outside(target: &str) -> bool {
    use std::process::{Command, Stdio};
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    match Command::new(program).arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            let _ = std::thread::spawn(move || child.wait());
            true
        }
        Err(e) => {
            log::warn!("can't open {target}: {e}");
            false
        }
    }
}

/// `folder` as a `file:` address, for the system to open.
#[cfg(not(target_arch = "wasm32"))]
fn folder_url(folder: &std::path::Path) -> String {
    let mut url = String::from("file://");
    let text = folder.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        url.push('/');
    }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_with_spaces_makes_a_proper_address() {
        assert_eq!(super::folder_url(std::path::Path::new("/Apps/Gradespace Write.app/é")), "file:///Apps/Gradespace%20Write.app/%C3%A9");
    }
}
