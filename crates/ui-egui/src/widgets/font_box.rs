//! The font box: Word's plain font picker over the app's catalog and its one recent-fonts list.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft::font_manager::Catalog;
use craft::font_manager::picker::{FontPicker, FontPickerKind, FontPickerOutput, FontPickerSettings, HostFontGroup, HostFontRow, MissingAdvice};
use craft::ui::contract::{Bind, Show as _};
use craft::ui::runtime::env::Label;
use egui::Ui;
use serde_json::json;

use crate::WordApp;

/// A catalog a dialog form holds; forms compare equal when they hold the same catalog.
#[derive(Clone, Default)]
pub(crate) struct CatalogRef(pub Option<Arc<Catalog>>);

impl std::fmt::Debug for CatalogRef {
    /// The catalog itself is large and has no `Debug`: forms only need to say whether they hold one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("CatalogRef").field(&self.0.is_some()).finish()
    }
}

impl PartialEq for CatalogRef {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl CatalogRef {
    /// The catalog, when one is held.
    pub(crate) fn get(&self) -> Option<&Arc<Catalog>> {
        self.0.as_ref()
    }
}

/// The action rows after the font families, in the order `FontPickerOutput::action` indexes them:
/// Add Font…, and in the browser Load System Installed Fonts….
fn actions() -> Arc<Vec<Label>> {
    static CACHE: OnceLock<Mutex<Option<(&'static str, Arc<Vec<Label>>)>>> = OnceLock::new();
    let lang = crate::i18n::current().code();
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((cached_lang, rows)) = guard.as_ref()
        && *cached_lang == lang
    {
        return Arc::clone(rows);
    }
    let add = Label::from(tl!("Add Font…").to_string());
    let load = cfg!(target_arch = "wasm32").then(|| Label::from(tl!("Load System Installed Fonts…").to_string()));
    let rows = Arc::new(std::iter::once(add).chain(load).collect());
    *guard = Some((lang, Arc::clone(&rows)));
    rows
}

/// The command an action row runs.
fn action_command(index: usize) -> Option<&'static str> {
    match index {
        0 => Some("font.add"),
        #[cfg(target_arch = "wasm32")]
        1 => Some("font.loadSystem"),
        _ => None,
    }
}

/// One font box configuration: Word's plain list of recent fonts, the `actions` rows and all fonts,
/// with the note for a shown font that is not installed (`shown_as` names the face drawn instead).
pub fn font_picker<'a>(
    label: impl Into<Label>,
    family: Bind<'a, String>,
    catalog: &'a Arc<Catalog>,
    settings: Bind<'a, FontPickerSettings>,
    actions: &'a [Label],
    shown_as: Option<&'a str>,
) -> FontPicker<'a> {
    let picker = FontPicker::new(label, family, catalog).kind(FontPickerKind::Plain).settings(settings).actions(actions);
    let picker = if actions.is_empty() { picker } else { picker.advice(MissingAdvice::AddFont) };
    match shown_as {
        Some(face) => picker.shown_as(face),
        None => picker,
    }
}

/// The ribbon's and mini toolbar's font box over `family`. Add Font… and Load System Installed
/// Fonts… run their commands here; the output carries the pick and its hover preview.
///
/// Gradespace Write: the person's handwriting fonts head the list under My handwriting, so a
/// saved handwriting is found by the name it was saved with without scrolling the whole list.
pub fn font_box(ui: &mut Ui, app: &mut WordApp, label: impl Into<Label>, family: &mut String) -> FontPickerOutput {
    let warning = app.font_box_warning(family);
    let rows = actions();
    let catalog = app.font_catalog();
    let hand = handwriting_families(app);
    let hand_rows: Vec<HostFontRow> = hand.iter().map(|f| HostFontRow::face(format!("{HAND_KEY}{f}"), Label::from(f.clone()), None)).collect();
    let groups =
        if hand_rows.is_empty() { vec![] } else { vec![HostFontGroup::new(Some(Label::from(tl!("My handwriting").to_string())), &hand_rows)] };
    // PLAN: assumed `UiState::font_picker: FontPickerSettings`, replacing `recent_fonts` (app-hub).
    let mut out =
        font_picker(label, Bind::bound(family), &catalog, Bind::bound(&mut app.ui.font_picker), &rows, warning.as_deref()).host(&groups).show(ui);
    if let Some(command) = out.action.and_then(action_command) {
        let _ = app.run(command, json!({}));
    }
    // A handwriting row is a host row: the picker reports it and leaves the family alone, so the
    // pick is made here, as a family pick is, and remembered as recent.
    if let Some(picked) = out.host_picked.as_deref().and_then(|k| k.strip_prefix(HAND_KEY)).map(str::to_owned) {
        app.ui.font_picker.note_recent(&picked);
        family.clone_from(&picked);
        out.picked = Some(picked);
    }
    out
}

/// The key prefix of a My handwriting row.
const HAND_KEY: &str = "handwriting:";

/// The font families of the person's handwritings that are installed, in the order the
/// handwritings are listed (Regular, then Thin and Marker). Read again only when user fonts change.
pub(crate) fn handwriting_families(app: &mut WordApp) -> Arc<Vec<String>> {
    #[cfg(test)]
    if !app.handwriting_in_font_box {
        return Arc::default();
    }
    static CACHE: Mutex<Option<(u64, Arc<Vec<String>>)>> = Mutex::new(None);
    let generation = wordcraft_fonts::FontDb::global().generation();
    if let Some((g, list)) = CACHE.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
        && *g == generation
    {
        return Arc::clone(list);
    }
    let listed = app.session.run("handwriting.list", &json!({})).ok();
    let families: Vec<String> = listed
        .as_ref()
        .and_then(|v| v.get("handwritings"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|h| h.get("families").and_then(serde_json::Value::as_array).cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(str::to_owned))
        .collect();
    let list = Arc::new(families);
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = Some((generation, Arc::clone(&list)));
    list
}

/// Gradespace Write: the catalog every font box lists scans the system's font folders only.
/// Write keeps the fonts a person adds (Add Font…, handwriting) in its own font folder, so that
/// folder is given to the catalog as an app folder, and the catalog looks again whenever Write's
/// user fonts change. Called each frame; it does work only when the fonts changed.
pub(crate) fn sync_catalog_with_user_fonts(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static SEEN: AtomicU64 = AtomicU64::new(u64::MAX);
    static PENDING: AtomicBool = AtomicBool::new(false);
    let db = wordcraft_fonts::FontDb::global();
    let generation = db.generation();
    let catalog = Catalog::global();
    if SEEN.swap(generation, Ordering::AcqRel) != generation {
        catalog.set_app_dirs(db.user_font_dir().into_iter().collect());
        PENDING.store(true, Ordering::Release);
    }
    // Before the first scan there is nothing to do: that scan reads the app folder too.
    if PENDING.load(Ordering::Acquire) && catalog.is_ready() {
        PENDING.store(false, Ordering::Release);
        let catalog = Arc::clone(catalog);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if catalog.rescan_if_changed() {
                ctx.request_repaint();
            }
        });
    }
}

impl WordApp {
    /// The font catalog every font box lists: the process's one catalog (or an isolated test
    /// catalog when set).
    pub(crate) fn font_catalog(&self) -> Arc<Catalog> {
        #[cfg(test)]
        if let Some(catalog) = &self.font_catalog {
            return Arc::clone(catalog);
        }
        Arc::clone(Catalog::global())
    }

    /// The font pickers' remembered state: stars and the one recent-fonts list.
    pub(crate) fn font_picker_settings(&self) -> FontPickerSettings {
        self.ui.font_picker.clone()
    }

    /// Stores the font pickers' remembered state a dialog's picker changed.
    pub(crate) fn set_font_picker_settings(&mut self, settings: FontPickerSettings) {
        self.ui.font_picker = settings;
    }
}
