//! Gradespace Write's names, and the one place upstream's names become ours on screen.
//!
//! This program is a fork of WordCraft. Upstream's brand terms (`docs/brand/LICENSE-brand.txt`)
//! ask forks to take the ArtCraft and WordCraft names off what people see, and allow the plain
//! statement of origin kept in [`ORIGIN`].
//!
//! Most interface text is a translation key: the English sentence upstream wrote, looked up in the
//! language catalogs. Rewriting those sentences in the source would lose every translation and
//! conflict with each upstream release, so they stay as upstream wrote them and are renamed as
//! they are shown ([`shown`], called from `i18n`). Strings that never pass through `i18n` are
//! renamed in the source by `scripts/gs-rebrand.py`; `scripts/gs-brand-check.sh` checks both.

use std::collections::HashMap;
use std::sync::Mutex;

/// The product's name.
pub const PRODUCT: &str = "Gradespace Write";
/// The suite it belongs to.
pub const SUITE: &str = "Gradespace Suite";
/// The company that publishes it.
pub const COMPANY: &str = "Gradespace Ltd";
/// What the About box says about the product.
pub const BLURB: &str = "A word processor with handwriting fonts.";
/// Where this program comes from. Shown in the About box, and never renamed.
pub const ORIGIN: &str = "Gradespace Write is based on WordCraft by the ArtCraft team.";
/// Upstream's copyright line, kept as the licence requires, with ours after it.
pub const COPYRIGHT: &str =
    "MIT OR Apache-2.0. Copyright (c) 2026 ArtCraft Team and the WordCraft contributors. Gradespace changes copyright (c) 2026 Gradespace Ltd.";
/// The fork's source.
pub const SOURCE_URL: &str = "https://github.com/thegradespace/write";
/// Where each version's changes are listed.
pub const RELEASES_URL: &str = "https://github.com/thegradespace/write/releases";
/// Where people write for help.
pub const SUPPORT_EMAIL: &str = "support@thegradespace.com";
/// Upstream's source.
pub const ISSUES_URL: &str = "https://github.com/thegradespace/write/issues";
pub const UPSTREAM_URL: &str = "https://github.com/storytold/wordcraft";

/// Gradespace blue, the accent on light panels.
pub const ACCENT_LIGHT: [u8; 3] = [0x24, 0x1A, 0xD0];
/// Gradespace clear blue, the accent on dark panels.
pub const ACCENT_DARK: [u8; 3] = [0x4F, 0x8C, 0xFF];

/// The Gradespace look: every surface, line, text and accent colour in light and dark, and the
/// corner shapes. One file, so the brand is changed in one place; `craft-theme check` validates it.
/// `None` only if the file built into the app does not parse, which a test rules out; the app then
/// keeps the library's own look.
pub fn theme() -> Option<std::sync::Arc<craft::theme::ThemeDef>> {
    static THEME: std::sync::LazyLock<Option<std::sync::Arc<craft::theme::ThemeDef>>> = std::sync::LazyLock::new(|| {
        craft::theme::format::parse(include_bytes!("gradespace-theme.json")).ok().map(|file| std::sync::Arc::new(file.theme))
    });
    THEME.clone()
}

/// Whether the interface offers a community chat. Upstream's buttons open upstream's Discord, where
/// nobody can help with this fork, so they are hidden until Gradespace has a place of its own.
pub const COMMUNITY_CHAT: bool = false;

/// Upstream's names and ours, longest first so "WordCraft Nightly" is not half-renamed.
const RENAMES: &[(&str, &str)] =
    &[("WordCraft Nightly", "Gradespace Write Nightly"), ("ArtCraft Launcher", SUITE), ("WordCraft", PRODUCT), ("ArtCraft", "Gradespace")];

/// Text that states where the program comes from or who holds its copyright stays as written.
fn kept_as_written(text: &str) -> bool {
    text.contains("based on WordCraft by the ArtCraft team") || text.contains("Copyright (c)")
}

fn names_upstream(text: &str) -> bool {
    text.contains("WordCraft") || text.contains("ArtCraft")
}

/// `text` with upstream's names replaced by ours.
pub fn renamed(text: &str) -> String {
    if !names_upstream(text) || kept_as_written(text) {
        return text.to_string();
    }
    RENAMES.iter().fold(text.to_string(), |text, (theirs, ours)| text.replace(theirs, ours))
}

/// `text` as the interface shows it: upstream's names replaced by ours. Text that names neither
/// comes back as it is. A renamed string is kept for the life of the program, once per distinct
/// string (a few dozen, the interface strings that name the product), so callers can go on
/// holding a plain `&str`.
pub fn shown(text: &str) -> &str {
    if !names_upstream(text) || kept_as_written(text) {
        return text;
    }
    static SHOWN: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let mut shown = SHOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let shown = shown.get_or_insert_with(HashMap::new);
    if let Some(ours) = shown.get(text) {
        return ours;
    }
    let ours: &'static str = Box::leak(renamed(text).into_boxed_str());
    shown.insert(text.to_string(), ours);
    ours
}

/// Whether English text is shown in British spelling. The app turns it on as it starts; tests read
/// the sentences as upstream wrote them.
static BRITISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Shows the English interface in British spelling from here on.
pub fn use_british_spelling() {
    BRITISH.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// American spellings in the interface and ours. The start of a word is enough: "color" covers
/// "Colors" and "colorful".
const SPELLINGS: &[(&str, &str)] = &[
    ("recolor", "recolour"),
    ("color", "colour"),
    ("customiz", "customis"),
    ("personaliz", "personalis"),
    ("organiz", "organis"),
    ("capitaliz", "capitalis"),
    ("recogniz", "recognis"),
    ("minimiz", "minimis"),
    ("maximiz", "maximis"),
    ("synchroniz", "synchronis"),
    ("optimiz", "optimis"),
    ("summariz", "summaris"),
    ("favorite", "favourite"),
    ("behavior", "behaviour"),
    ("grayscale", "greyscale"),
    ("gray", "grey"),
    ("centimeter", "centimetre"),
    ("millimeter", "millimetre"),
    ("centered", "centred"),
    ("center", "centre"),
    ("canceled", "cancelled"),
    ("labeled", "labelled"),
];

/// One word in British spelling, its capitals kept; `None` when it is spelled the same.
fn respelled(word: &str) -> Option<String> {
    let lower = word.to_ascii_lowercase();
    let (theirs, ours) = SPELLINGS.iter().find(|(theirs, _)| lower.starts_with(theirs))?;
    let start = word.get(..theirs.len())?;
    let start = if start.chars().all(|c| c.is_ascii_uppercase()) {
        ours.to_ascii_uppercase()
    } else if start.starts_with(|c: char| c.is_ascii_uppercase()) {
        format!("{}{}", ours.get(..1)?.to_ascii_uppercase(), ours.get(1..)?)
    } else {
        (*ours).to_string()
    };
    Some(format!("{start}{}", word.get(theirs.len()..)?))
}

/// `text` in British spelling. A `{name}` stands for a value filled in later and stays as it is,
/// and so does anything that is not plain words (an address, a command's id).
pub fn british(text: &str) -> String {
    if text == "Résumé" {
        return "CV".to_string();
    }
    let mut out = String::with_capacity(text.len() + 4);
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let end = if c == '{' {
            rest.find('}').map_or(rest.len(), |i| i + 1)
        } else if c.is_ascii_alphabetic() {
            rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let (word, after) = rest.split_at(end);
        // "text.color" and "color_name" name something; "Colors." ends a sentence.
        let joined = |c: Option<char>| matches!(c, Some('_' | '/' | '@' | '\\'));
        let dotted = after.strip_prefix('.').is_some_and(|a| a.starts_with(|c: char| c.is_ascii_alphanumeric()))
            || (out.ends_with('.') && !out.ends_with(". ") && out.len() > 1);
        let plain = c.is_ascii_alphabetic() && !joined(out.chars().last()) && !joined(after.chars().next()) && !dotted;
        match plain.then(|| respelled(word)).flatten() {
            Some(ours) => out.push_str(&ours),
            None => out.push_str(word),
        }
        rest = after;
    }
    out
}

/// English interface text as shown: our names, in British spelling once the app asks for it.
pub fn shown_in_english(text: &str) -> &str {
    let text = shown(text);
    if !BRITISH.load(std::sync::atomic::Ordering::Relaxed) || kept_as_written(text) {
        return text;
    }
    static SPELLED: Mutex<Option<HashMap<String, Option<&'static str>>>> = Mutex::new(None);
    let mut spelled = SPELLED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let spelled = spelled.get_or_insert_with(HashMap::new);
    if let Some(ours) = spelled.get(text) {
        return ours.unwrap_or(text);
    }
    let ours = british(text);
    let ours: Option<&'static str> = (ours != text).then(|| &*Box::leak(ours.into_boxed_str()));
    spelled.insert(text.to_string(), ours);
    ours.unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn american_spellings_become_british_and_names_of_things_stay() {
        assert_eq!(british("Résumé"), "CV");
        assert_eq!(british("Text Highlight Color"), "Text Highlight Colour");
        assert_eq!(british("Customize the Ribbon\u{2026}"), "Customise the Ribbon\u{2026}");
        assert_eq!(british("Change\nColors"), "Change\nColours");
        assert_eq!(british("Recolor a one-color picture. Colors."), "Recolour a one-colour picture. Colours.");
        assert_eq!(british("Color: {color}"), "Colour: {color}");
        assert_eq!(british("Center, Centered, CENTER"), "Centre, Centred, CENTRE");
        assert_eq!(british("Grayscale and Light Gray"), "Greyscale and Light Grey");
        for same in ["Size", "Resize", "Prize", "format.color", "a/color/b", "color_name", "Text", "État"] {
            assert_eq!(british(same), same);
        }
        assert_eq!(shown_in_english("Font Color"), "Font Color", "only once the app asks for it");
    }

    #[test]
    fn the_gradespace_theme_file_is_valid() {
        assert!(theme().is_some());
    }

    /// Text on the accent fills, accent text on the panels and text on a selected row hold 4.5:1 in
    /// both themes, so a change of brand colour cannot leave a primary button or a link unreadable.
    #[test]
    fn accent_text_and_fills_hold_the_text_minimum_in_both_themes() {
        use craft::theme::{Appearance, Contrast, Mode, Size, TextSize, contrast_ratio};
        let theme = theme().expect("the Gradespace theme parses");
        for mode in [Mode::Light, Mode::Dark] {
            let appearance =
                Appearance { mode, contrast: Contrast::Standard, size: Size::Comfortable, text_size: TextSize::default(), reduced_motion: false };
            let c = craft::theme::resolve(&theme, appearance, None).tokens.color;
            for (what, fg, bg) in [
                ("text on the accent", c.text.on_accent, c.accent.solid),
                ("text on the strong accent", c.text.on_strong, c.accent.strong),
                ("text on the soft accent", c.accent.on_soft, c.accent.soft),
                ("accent text on the page", c.accent.text, c.surface.background),
                ("accent text on a panel", c.accent.text, c.surface.panel),
                ("text on a selected row", c.text.normal, c.state.selected),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= 4.5, "{mode:?}: {what} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn upstream_names_become_ours() {
        assert_eq!(shown("About WordCraft"), "About Gradespace Write");
        assert_eq!(shown("WordCraft Nightly is managed by ArtCraft Launcher."), "Gradespace Write Nightly is managed by Gradespace Suite.");
        assert_eq!(shown("Part of the Crafting Apps from the ArtCraft team."), "Part of the Crafting Apps from the Gradespace team.");
        assert_eq!(shown("Save"), "Save");
        assert_eq!(renamed("Start WordCraft"), "Start Gradespace Write");
    }

    #[test]
    fn a_renamed_string_is_kept_once() {
        let (a, b) = (shown("Quit WordCraft"), shown("Quit WordCraft"));
        assert!(std::ptr::eq(a, b));
    }

    #[test]
    fn origin_and_copyright_are_never_renamed() {
        assert_eq!(shown(ORIGIN), ORIGIN);
        assert_eq!(shown(COPYRIGHT), COPYRIGHT);
        assert!(ORIGIN.contains("based on WordCraft by the ArtCraft team"));
        assert!(COPYRIGHT.contains("ArtCraft Team and the WordCraft contributors"));
    }

    #[test]
    fn translated_text_is_renamed_as_it_is_shown() {
        use crate::i18n::{LANGUAGES, Lang, tr};
        let keys = [
            "WordCraft",
            "Updates are off in this window: WordCraft was started with another program's AppImage settings. Start WordCraft from its own menu entry to update it.",
        ];
        for info in &LANGUAGES {
            let lang = Lang::from_pref(info.code);
            for key in keys {
                let text = tr(lang, key);
                assert!(!names_upstream(text), "{} shows {text:?} for {key:?}", info.code);
            }
        }
    }

    #[test]
    fn the_about_box_names_us_and_states_the_origin() {
        let (name, blurb, _) = crate::credits::about_text(crate::os_window::LaunchIdentity::Stable, None);
        assert_eq!(name, PRODUCT);
        assert!(blurb.contains(ORIGIN), "{blurb}");
        assert!(!names_upstream(&blurb.replace(ORIGIN, "")), "{blurb}");
    }

    #[test]
    fn no_command_label_names_upstream() {
        let registry = wordcraft_engine::cmd::registry();
        for spec in registry.all() {
            let label = crate::i18n::t(spec.label);
            assert!(!names_upstream(label), "{}: {label:?}", spec.id);
            assert!(!names_upstream(&renamed(spec.params)) && !names_upstream(spec.location), "{}", spec.id);
        }
        assert!(registry.all().len() > 500, "the registry was walked: {}", registry.all().len());
    }
}
