//! Gradespace Video's names, links and mark, and the one place upstream's names become ours on screen.
//!
//! This program is a fork of FilmCraft. Upstream's brand terms (`docs/brand/LICENSE-brand.txt`)
//! ask forks to take the ArtCraft and FilmCraft names and logos off what people see, and allow the
//! plain statement of origin kept in [`ORIGIN`]. Upstream's logo files are gone from `docs/brand/`.
//!
//! Most interface text is a translation key: the English sentence upstream wrote, looked up in the
//! language catalogs (`i18n/*.tsv`). Rewriting the `tl!` literals would lose every translation and
//! conflict with each upstream release, so they stay as upstream wrote them and are renamed as
//! they are shown ([`shown`], called from `i18n`). Strings outside `tl!` are renamed in the source
//! by `scripts/gs-rebrand.py`; when one of those is a catalog key after all (a menu label, a
//! settings note), `i18n` looks it up under upstream's spelling ([`upstream_key`]).
//! `scripts/gs-brand-check.sh` checks both.

use std::collections::HashMap;
use std::sync::Mutex;

/// The product's name.
pub const PRODUCT: &str = "Gradespace Video";
/// The suite it belongs to.
pub const SUITE: &str = "Gradespace Suite";
/// The company that publishes it.
pub const COMPANY: &str = "Gradespace Ltd";
/// What it is for, in a few words.
pub const TAGLINE: &str = "Video editing, effects, colour and sound";
/// Where this program comes from. Shown in the About box, and never renamed.
pub const ORIGIN: &str = "Gradespace Video is based on FilmCraft by the ArtCraft team.";
/// Upstream's copyright line, kept as the licence requires, with ours after it.
pub const COPYRIGHT: &str =
    "MIT OR Apache-2.0. Copyright (c) 2026 ArtCraft Team and the FilmCraft contributors. Gradespace changes copyright (c) 2026 Gradespace Ltd.";
/// The fork's source.
pub const SOURCE_URL: &str = "https://github.com/thegradespace/video";
/// Where problems with this fork are reported.
pub const ISSUES_URL: &str = "https://github.com/thegradespace/video/issues";
/// Where each version and what changed in it is listed.
pub const RELEASES_URL: &str = "https://github.com/thegradespace/video/releases";
/// Where people write for help.
pub const SUPPORT_EMAIL: &str = "support@thegradespace.com";
/// Upstream's source.
pub const UPSTREAM_URL: &str = "https://github.com/storytold/filmcraft";
/// The bundle, desktop-entry and window id.
pub const APP_ID: &str = "com.gradespace.video";

/// The app's own colour, teal: its icon, and the interface's highlight on light panels and fills.
pub const ACCENT: [u8; 3] = [0x0B, 0x72, 0x85];

/// Whether the interface offers a community chat. Upstream's buttons open upstream's Discord, where
/// nobody can help with this fork, so they are gone until Gradespace has a place of its own.
pub const COMMUNITY_CHAT: bool = false;

/// The Gradespace look for the shared framework's own dialogs (message and update dialogs, the
/// dock's menus): surfaces, lines, text and the teal accent in light and dark, and the corner
/// shapes. One file, so the brand is changed in one place; `craft-theme check` validates it. The
/// editor's own panels keep their neutral greys (`theme::Tokens`), which colour work needs.
/// `None` only if the file built into the app does not parse, which a test rules out; the
/// framework then keeps its own look.
pub fn theme() -> Option<std::sync::Arc<craft_theme::ThemeDef>> {
    static THEME: std::sync::LazyLock<Option<std::sync::Arc<craft_theme::ThemeDef>>> =
        std::sync::LazyLock::new(|| craft_theme::format::parse(include_bytes!("gradespace-theme.json")).ok().map(|file| std::sync::Arc::new(file.theme)));
    THEME.clone()
}

/// Upstream's names and ours, longest first so "FilmCraft Nightly" is not half-renamed.
const RENAMES: &[(&str, &str)] =
    &[("FilmCraft Nightly", "Gradespace Video Nightly"), ("ArtCraft Launcher", SUITE), ("FilmCraft", PRODUCT), ("ArtCraft", "Gradespace")];

/// Text that states where the program comes from or who holds its copyright stays as written.
fn kept_as_written(text: &str) -> bool {
    text.contains("based on FilmCraft by the ArtCraft team") || text.contains("Copyright (c)")
}

/// Whether `text` names upstream's product or team.
pub fn names_upstream(text: &str) -> bool {
    text.contains("FilmCraft") || text.contains("ArtCraft")
}

/// `text` with upstream's names replaced by ours.
pub fn renamed(text: &str) -> String {
    if !names_upstream(text) || kept_as_written(text) {
        return text.to_string();
    }
    RENAMES.iter().fold(text.to_string(), |text, (theirs, ours)| text.replace(theirs, ours))
}

/// The translation key upstream wrote for `text`, a string `scripts/gs-rebrand.py` renamed in the
/// source (`None` when it names none of ours). The catalogs know upstream's spelling only.
pub fn upstream_key(text: &str) -> Option<String> {
    if !text.contains("Gradespace") {
        return None;
    }
    let back = [("Gradespace Video Nightly", "FilmCraft Nightly"), (SUITE, "ArtCraft Launcher"), (PRODUCT, "FilmCraft"), ("Gradespace", "ArtCraft")];
    Some(back.iter().fold(text.to_string(), |text, (ours, theirs)| text.replace(ours, theirs)))
}

/// `text` as the interface shows it: upstream's names replaced by ours. Text that names neither
/// comes back as it is. A renamed string is kept for the life of the program, once per distinct
/// string (a few dozen, the interface strings that name the product), so callers can go on
/// holding a plain `&str`.
pub fn shown(text: &str) -> &str {
    if !names_upstream(text) || kept_as_written(text) {
        return text;
    }
    kept(text)
}

/// [`renamed`] `text`, kept for the life of the program (once per distinct string).
pub fn kept(text: &str) -> &'static str {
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

/// Draw the app's mark, the icon's teal tile with a play triangle, `size` points square with its
/// left edge at `left_center` (vertically centred). Returns the drawn rect.
pub fn paint_mark(ui: &egui::Ui, left_center: egui::Pos2, size: f32) -> egui::Rect {
    let r = egui::Rect::from_min_size(egui::pos2(left_center.x, left_center.y - size / 2.0), egui::vec2(size, size));
    let [red, green, blue] = ACCENT;
    ui.painter().rect_filled(r, size * 0.22, egui::Color32::from_rgb(red, green, blue));
    let c = r.center();
    let h = size * 0.21;
    // An upright triangle looks left of centre; the icon nudges it right by a sixth of its width.
    let points = vec![egui::pos2(c.x - h * 0.72, c.y - h), egui::pos2(c.x + h * 1.08, c.y), egui::pos2(c.x - h * 0.72, c.y + h)];
    ui.painter().add(egui::Shape::convex_polygon(points, egui::Color32::WHITE, egui::Stroke::NONE));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gradespace_theme_file_is_valid() {
        assert!(theme().is_some());
    }

    /// Text on the accent fills, accent text on the panels and text on a selected row hold 4.5:1 in
    /// both modes, so a change of brand colour cannot leave a primary button or a link unreadable.
    #[test]
    fn accent_text_and_fills_hold_the_text_minimum_in_both_modes() {
        use craft_theme::{Appearance, Contrast, Mode, Size, TextSize, contrast_ratio};
        let theme = theme().expect("the Gradespace theme parses");
        for mode in [Mode::Light, Mode::Dark] {
            let appearance = Appearance { mode, contrast: Contrast::Standard, size: Size::Comfortable, text_size: TextSize::default(), reduced_motion: false };
            let c = craft_theme::resolve(&theme, appearance, None).tokens.color;
            for (what, fg, bg) in [
                ("text on the accent", c.text.on_accent, c.accent.solid),
                ("accent text on the page", c.accent.text, c.surface.background),
                ("accent text on a panel", c.accent.text, c.surface.panel),
                ("text on a selected row", c.text.normal, c.state.selected),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(ratio >= 4.5, "{mode:?}: {what} is {ratio:.2}:1");
            }
        }
    }

    /// The editor's own highlight: white text on its fills and its coloured text on the panels
    /// hold 4.5:1 in every theme, and the focus outline 3:1.
    #[test]
    fn the_editors_highlight_is_readable_in_every_theme() {
        use crate::theme::{ThemeKind, Tokens};
        let ratio = |a: egui::Color32, b: egui::Color32| {
            let lum = |c: egui::Color32| {
                let ch = |v: u8| {
                    let v = f32::from(v) / 255.0;
                    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
                };
                0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
            };
            let (hi, lo) = if lum(a) > lum(b) { (lum(a), lum(b)) } else { (lum(b), lum(a)) };
            (hi + 0.05) / (lo + 0.05)
        };
        for kind in [ThemeKind::Dark, ThemeKind::Medium, ThemeKind::Light] {
            let t = Tokens::for_kind(kind);
            for (what, fg, bg, least) in [
                ("white on the accent", egui::Color32::WHITE, t.accent, 4.5),
                ("white on the hovered accent", egui::Color32::WHITE, t.accent_hover, 4.5),
                ("timecode on a panel", t.timecode, t.panel_bg, 4.5),
                ("drag values on a panel", t.hot_text, t.panel_bg, 4.5),
                ("the focus outline", t.focus, t.panel_bg, 3.0),
            ] {
                let got = ratio(fg, bg);
                assert!(got >= least, "{kind:?}: {what} is {got:.2}:1, under {least}:1");
            }
        }
    }

    #[test]
    fn upstream_names_become_ours() {
        assert_eq!(shown("About FilmCraft"), "About Gradespace Video");
        assert_eq!(shown("FilmCraft Nightly is managed by ArtCraft Launcher."), "Gradespace Video Nightly is managed by Gradespace Suite.");
        assert_eq!(shown("Save"), "Save");
        assert_eq!(renamed("Quit FilmCraft"), "Quit Gradespace Video");
        assert_eq!(upstream_key("Quit Gradespace Video").as_deref(), Some("Quit FilmCraft"));
        assert_eq!(upstream_key("Save"), None);
    }

    #[test]
    fn a_renamed_string_is_kept_once() {
        let (a, b) = (shown("Hide FilmCraft"), shown("Hide FilmCraft"));
        assert!(std::ptr::eq(a, b));
    }

    #[test]
    fn origin_and_copyright_are_never_renamed() {
        assert_eq!(shown(ORIGIN), ORIGIN);
        assert_eq!(shown(COPYRIGHT), COPYRIGHT);
        assert!(ORIGIN.contains("based on FilmCraft by the ArtCraft team"));
        assert!(COPYRIGHT.contains("ArtCraft Team and the FilmCraft contributors"));
        assert!(COPYRIGHT.contains("Gradespace Ltd"));
    }

    /// Every catalog row that names upstream is shown with our name, whether its key is still
    /// upstream's (`tl!`) or was renamed in the source (menu labels, settings notes).
    #[test]
    fn translated_text_is_renamed_as_it_is_shown() {
        use crate::i18n::Language;
        for lang in Language::ALL {
            for key in ["About FilmCraft", "About Gradespace Video", "Quit FilmCraft", "Quit Gradespace Video", "FilmCraft Project"] {
                let text = lang.tr(key);
                assert!(!names_upstream(text), "{} shows {text:?} for {key:?}", lang.code());
                assert!(text.contains("Gradespace Video"), "{} shows {text:?} for {key:?}", lang.code());
            }
            if lang != Language::En && lang.has("About FilmCraft") {
                assert!(lang.has("About Gradespace Video"), "{}: a renamed key finds upstream's row", lang.code());
                assert_eq!(lang.tr("About Gradespace Video"), lang.tr("About FilmCraft"), "{}", lang.code());
            }
        }
    }

    /// What people see first: the window's name, the menus, the Help links and the app id.
    #[test]
    fn the_interface_names_us() {
        assert_eq!(crate::os_window::name_for(crate::os_window::LaunchIdentity::Stable), PRODUCT);
        assert_eq!(crate::os_window::APP_ID, APP_ID);
        const { assert!(!COMMUNITY_CHAT) };
        for (id, label, url) in crate::links::ALL {
            assert!(!names_upstream(label), "{id}: {label}");
            assert!(url.starts_with(SOURCE_URL), "{id}: {url}");
        }
        let app = crate::FilmcraftApp::new(filmcraft_engine::Session::default());
        let items = crate::menus::menu_items(&app);
        assert!(items.len() > 100, "the menus were walked: {}", items.len());
        for item in &items {
            assert!(!names_upstream(&item.label), "{}: {}", item.id, item.label);
            assert!(!item.id.contains("discord"), "{}", item.id);
        }
        assert!(items.iter().any(|item| item.label == "About Gradespace Video"));
    }

    /// Every command the menus, the palette, the CLI and agents list is labelled without upstream's names.
    #[test]
    fn no_command_label_names_upstream() {
        let commands = filmcraft_engine::command_specs();
        assert!(commands.len() > 300, "the commands were walked: {}", commands.len());
        for command in commands {
            assert!(!names_upstream(command.label) && !names_upstream(command.params), "{}: {}", command.id, command.label);
        }
        for command in crate::menus::UI_COMMANDS {
            assert!(!names_upstream(command.label), "{}: {}", command.id, command.label);
        }
    }
}
