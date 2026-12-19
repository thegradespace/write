//! File › Home and File › Open: the greeting with templates and recent documents, and the Open
//! page's Browse buttons over the same recent list.

use std::cell::Cell;

use craft::i18n::AgeStyle;
use craft::theme::Variant;
use craft::theme::variant::Tone;
use craft::ui::buttons::Button;
use craft::ui::buttons::link::Link;
use craft::ui::contract::{Gap, LeastWidth, Pad, Props as _, Show as _, ShowContainer as _, clicked};
use craft::ui::display::{Icon, Shade, Text};
use craft::ui::layout::RowAlign;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::shell::{RecentFile, RecentList, RecentRows, StartAction, Template};
use craft::ui::style::{SurfaceKind, TypeRole, rgba_color};
use egui::Ui;
use serde_json::json;

use super::{HOME_TEMPLATES, TEMPLATES, TemplateThumbs, error_line, heading, label, open_recent, subheading, thumbs};
use crate::WordApp;

/// The recent documents as the framework lists them: the app's paths, each named by its file name.
fn recent_files(app: &WordApp) -> Vec<RecentFile> {
    app.ui
        .recent
        .iter()
        .map(|path| {
            let name = std::path::Path::new(path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            RecentFile::new(path.as_str(), name)
        })
        .collect()
}

/// A template card for each of `list` (display label, `file.new` id), named in the interface language.
pub(super) fn template_cards(list: &[(&str, &str)]) -> Vec<Template> {
    list.iter().map(|(name, id)| Template::new(*id, crate::i18n::tc("template", name).to_string(), "")).collect()
}

/// Runs what the user did on a start screen or recent list. A failed open stays on the page as its
/// error (`BackstageState::open_error`); a later success clears it.
fn run_actions(app: &mut WordApp, actions: Vec<StartAction>) {
    for action in actions {
        match action {
            StartAction::New | StartAction::MoreTemplates => app.ui.backstage_page = "new".into(),
            StartAction::Open => {
                let _ = app.run("ui.openFileDialog", json!({}));
            }
            StartAction::OpenRecent(path) => {
                let failed = open_recent(app, &path.to_string_lossy()).err();
                if failed.is_none() {
                    app.canvas.focus_page_after_pass();
                }
                app.backstage_state.open_error = failed;
            }
            StartAction::RemoveRecent(path) => {
                let _ = app.run("ui.recentRemove", json!({"path": path.to_string_lossy()}));
            }
            StartAction::ClearRecent => {
                let _ = app.run("ui.recentClear", json!({}));
            }
            StartAction::UseTemplate(id) => {
                let _ = app.run("file.new", json!({"template": id}));
                app.ui.backstage = false;
                app.canvas.focus_page_after_pass();
            }
            // Pins, folders and reveal are not part of File.
            _ => {}
        }
    }
}

/// What Home shows beside its lists, read once per visit (not every pass): the handwriting font a new page can be
/// written in, and when each recent file was last changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct HomeFacts {
    /// The family of the user's first handwriting that has fonts; `None` read and found none, unset not read yet.
    pub(crate) handwriting: Option<Option<String>>,
    /// The recent paths the times were read for, and each one's last change in seconds since the Unix epoch.
    pub(crate) modified: Option<(Vec<String>, Vec<Option<i64>>)>,
}

/// The family of the first handwriting that has fonts, from `handwriting.list`.
fn handwriting_family(app: &mut WordApp) -> Option<String> {
    let listed = app.session.run("handwriting.list", &json!({})).ok()?;
    listed["handwritings"].as_array()?.iter().find_map(|hw| {
        let has_fonts = hw["families"].as_array().is_some_and(|families| !families.is_empty());
        let name = hw["name"].as_str().filter(|name| !name.trim().is_empty())?;
        has_fonts.then(|| name.to_owned())
    })
}

/// When the file at `path` was last changed, in seconds since the Unix epoch; `None` when it can't be read (gone, or
/// the web, which has no file system).
fn modified_at(path: &str) -> Option<i64> {
    let at = std::fs::metadata(path).and_then(|meta| meta.modified()).ok()?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// Reads what Home shows beside its lists when it is not known yet: once per visit, and again when the recent list
/// changes.
fn read_facts(app: &mut WordApp) {
    if app.backstage_state.home.handwriting.is_none() {
        app.backstage_state.home.handwriting = Some(handwriting_family(app));
    }
    let stale = app.backstage_state.home.modified.as_ref().is_none_or(|(paths, _)| *paths != app.ui.recent);
    if stale {
        let times = app.ui.recent.iter().map(|path| modified_at(path)).collect();
        app.backstage_state.home.modified = Some((app.ui.recent.clone(), times));
    }
}

/// The folder a file is in, as Home shows it: its last two folders, the nearer last ("Documents › School").
fn short_folder(path: &str) -> String {
    let parent = std::path::Path::new(path).parent();
    let names: Vec<String> =
        parent.into_iter().flat_map(|p| p.components().rev().take(2)).filter_map(|c| c.as_os_str().to_str().map(str::to_owned)).collect();
    names.into_iter().rev().filter(|n| n != "/" && !n.is_empty()).collect::<Vec<_>>().join(" › ")
}

/// The stack of a card: the panel surface, padded; `least` gives it a width, else it fills the row.
fn card_stack<'a>(salt: &str, least: Option<LeastWidth>) -> Stack<'a> {
    let stack = Stack::new().id_salt(salt).surface(SurfaceKind::Panel).pad(Pad::Regular).gap(Gap::Stack);
    match least {
        Some(least) => stack.width(least),
        None => stack.fill_width(),
    }
}

/// The theme's border round a card shown at `rect`.
fn outline(ui: &Ui, rect: egui::Rect) {
    let env = craft::ui::runtime::env::Env::of(ui);
    let t = &env.tokens;
    let corners = egui::CornerRadius::same(t.shape.radius.panel.round().clamp(0.0, 255.0) as u8);
    let edge = egui::Stroke::new(t.stroke.thin, rgba_color(t.color.line.border));
    ui.painter().rect_stroke(rect, corners, edge, egui::StrokeKind::Inside);
}

/// A card: the panel surface with the theme's border round it, `body` inside.
fn card<R>(ui: &mut Ui, salt: &str, least: Option<LeastWidth>, body: impl FnMut(&mut Ui, &mut craft::ui::contract::BodyCx<'_>) -> R) {
    let shown = card_stack(salt, least).show(ui, body);
    outline(ui, shown.output.rect);
}

/// "Carry on where you left off": the most recent file's page icon, its name, when it was changed and its folder, and
/// Open at the card's end. The button is named with the file, so it is told apart from the rail's Open.
fn carry_on(ui: &mut Ui, file: &RecentFile, edited: Option<String>, opened: &Cell<bool>) {
    let name = tl!("Open {name}").replace("{name}", &file.name);
    let stack = card_stack("home-carry-on", None).footer(|ui, _| {
        if clicked(&Button::new(name.clone()).painted(label("Open")).id_salt("home-carry-on-open").variant(Variant::PRIMARY).show(ui)) {
            opened.set(true);
        }
    });
    let shown = stack.footer_beside().show(ui, |ui, _| {
        let _ = Row::new().gap(Gap::Section).align(RowAlign::Center).show(ui, |ui, _| {
            let _ = Icon::new(crate::icons::spec("blankPage")).show(ui);
            let _ = Stack::new().gap(Gap::Tight).show(ui, |ui, _| {
                let _ = Text::new(label("Carry on where you left off")).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                let _ = Text::new(file.name.clone()).role(TypeRole::Heading).show(ui);
                let folder = short_folder(&file.path.to_string_lossy());
                let line = match &edited {
                    Some(age) => tl!("Edited {age} · {folder}").replace("{age}", age).replace("{folder}", &folder),
                    None => folder,
                };
                let _ = Text::new(line).shade(Shade::Muted).show(ui);
            });
        });
    });
    outline(ui, shown.output.rect);
}

/// "Write in your own hand": shown when the user has a handwriting font; its link starts a blank page in it.
fn handwriting_card(ui: &mut Ui, least: Option<LeastWidth>, start: &Cell<bool>) {
    card(ui, "home-handwriting", least, |ui, _| {
        let _ = Icon::new(crate::icons::spec("pen")).tone(Tone::Info).show(ui);
        let _ = Text::new(label("Write in your own hand")).role(TypeRole::Heading).show(ui);
        let _ = Text::new(label("Your handwriting font is ready. Start a page in it.")).shade(Shade::Muted).show(ui);
        if clicked(&Link::new(label("Start a handwritten page →")).id_salt("home-handwriting-start").show(ui)) {
            start.set(true);
        }
    });
}

/// A new blank document whose body font is `family`: File › New's blank document, then the document's default font
/// (Set As Default for this document only, which sets the Normal style's font too).
fn start_handwritten_page(app: &mut WordApp, family: &str) {
    if app.run("file.new", json!({"template": "blank"})).is_err() {
        return;
    }
    let _ = app.run("format.setDefault", json!({"props": {"font": family}, "scope": "document"}));
    app.ui.backstage = false;
    app.canvas.focus_page_after_pass();
}

/// Home: a greeting, the carry-on card for the last file and the handwriting card, a short row of templates with a
/// link to New, then the recent files in a bordered list.
pub(super) fn home(ui: &mut Ui, app: &mut WordApp) {
    let ctx = ui.ctx().clone();
    let hour = wordcraft_engine::cmd::local_now().3.0;
    let greeting = if hour < 12 {
        "Good morning"
    } else if hour < 18 {
        "Good afternoon"
    } else {
        "Good evening"
    };
    read_facts(app);
    let mut recent = recent_files(app);
    if let Some((_, times)) = &app.backstage_state.home.modified {
        for (file, at) in recent.iter_mut().zip(times) {
            if let Some(at) = at {
                file.opened = Some(*at);
            }
        }
    }
    let now: Option<i64> = wordcraft_engine::cmd::now_unix().try_into().ok();
    let family = app.backstage_state.home.handwriting.clone().flatten();
    let env = craft::ui::runtime::env::Env::of(ui);
    let edited = recent.first().and_then(|file| Some(env.relative_age(now?.saturating_sub(file.opened?).max(0).unsigned_abs(), AgeStyle::Long)));
    let (open_last, write_by_hand) = (Cell::new(false), Cell::new(false));
    let _ = Stack::new().fill_width().gap(Gap::PageSection).show(ui, |ui, _| {
        let _ = Text::new(label(greeting)).role(TypeRole::Display).show(ui);
        if let Some(error) = app.backstage_state.open_error.clone() {
            error_line(ui, &error);
        }
        // The carry-on card with the handwriting card beside it, as one row; either alone fills its place.
        match (recent.first(), family.is_some()) {
            (Some(last), true) => {
                let _ = Row::new().fill_width().gap(Gap::Section).show(ui, |ui, _| {
                    carry_on(ui, last, edited.clone(), &open_last);
                    handwriting_card(ui, Some(LeastWidth::Dialog), &write_by_hand);
                });
            }
            (Some(last), false) => carry_on(ui, last, edited.clone(), &open_last),
            (None, true) => handwriting_card(ui, None, &write_by_hand),
            (None, false) => {}
        }
        // Start something new: the first templates as page pictures, the rest one link away on New.
        let more = Cell::new(false);
        let _ = Row::new().gap(Gap::Section).align(RowAlign::Center).show(ui, |ui, _| {
            subheading(ui, "Start something new");
            if clicked(&Link::new(label("More templates →")).id_salt("home-more-templates").show(ui)) {
                more.set(true);
            }
        });
        let cards = template_cards(&TEMPLATES[..HOME_TEMPLATES.min(TEMPLATES.len())]);
        let store = thumbs::store(&ctx);
        let aspect = thumbs::page_aspect(&app.session.region());
        let source = TemplateThumbs::of(app, &ctx);
        let chosen = super::new_page::template_grid(ui, &label("Start something new"), &cards, (&store, &source), aspect);
        let mut start = Vec::new();
        if more.get() {
            start.push(StartAction::MoreTemplates);
        }
        start.extend(chosen.into_iter().map(StartAction::UseTemplate));
        run_actions(app, start);
        let mut actions = Vec::new();
        card(ui, "home-recent", None, |ui, _| {
            let list = RecentList::new(&recent)
                .heading(label("Recent"))
                .heading_sections()
                .rows(RecentRows::Inline)
                .now(now)
                .max_recent(app.ui.recent_shown())
                .empty(label("Files you open show here."))
                .show(ui);
            actions = list.actions;
        });
        run_actions(app, actions);
    });
    if open_last.get()
        && let Some(last) = recent.first()
    {
        run_actions(app, vec![StartAction::OpenRecent(last.path.clone())]);
    }
    if write_by_hand.get()
        && let Some(family) = family
    {
        start_handwritten_page(app, &family);
    }
}

/// Open: Browse for a file, then the recent documents.
pub(super) fn open(ui: &mut Ui, app: &mut WordApp) {
    heading(ui, "Open");
    if clicked(&Button::new(label("Browse…")).id_salt("open-browse").show(ui)) {
        let _ = app.run("ui.openFileDialog", json!({}));
    }
    // Linux and the BSDs (#576): the system dialog needs a file chooser portal or zenity; when it
    // doesn't show up, WordCraft's own browser is always one click away.
    #[cfg(all(unix, not(target_os = "macos"), not(target_arch = "wasm32")))]
    if clicked(
        &Button::new(label("Browse in Gradespace Write…"))
            .id_salt("open-browse-own")
            .tooltip(tl!("Open a file with WordCraft's own browser when the system file dialog doesn't appear.").to_owned())
            .show(ui),
    ) {
        let _ = app.run("ui.fileBrowser", json!({"purpose": "open"}));
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_arch = "wasm32")))]
    if app.object_pick_pending() && clicked(&Button::new(label("Continue Insert Object…")).id_salt("open-recover-object").show(ui)) {
        let _ = app.run("ui.fileBrowser", json!({"purpose": "object"}));
    }
    if let Some(error) = app.backstage_state.open_error.clone() {
        error_line(ui, &error);
    }
    let recent = recent_files(app);
    let out = RecentList::new(&recent).max_recent(app.ui.recent_shown()).empty(label("Documents you open will show up here.")).show(ui);
    run_actions(app, out.actions);
}
