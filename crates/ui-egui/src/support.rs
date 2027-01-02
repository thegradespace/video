//! The card that asks for a star on GitHub or a tip.
//!
//! It shows once for the whole Gradespace suite: after a save or an export, when a Gradespace app
//! has been used on [`DAYS`] different days. The apps share one small record on this computer
//! ([`shared_record`]); nothing is sent anywhere. Help ▸ Help and Privacy has the same two links.
//!
//! Automation ids: `support` (the card), `support.star`, `support.tip`, `support.close`.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::panels::file_dialogs::button;
use crate::theme::Tokens;
use crate::{FilmcraftApp, brand, links};

/// How many different days of use come before the card.
const DAYS: usize = 5;
/// Where a tip is left (a tip, never a donation: Stripe keeps donations for charities).
/// Gradespace's own page, which leads to the payment service, so that service can change without
/// a new version of each app.
pub const TIP_URL: &str = "https://thegradespace.com/suite/support";
/// What the card and the Help page say.
pub(crate) const WORDS: &str = "It is free, and made by a small team. A star on GitHub or a tip helps us keep improving it.";

/// What the card keeps while the app runs.
#[derive(Default)]
pub(crate) struct State {
    record: Option<PathBuf>,
    open: bool,
    /// The export being made, until it finishes.
    exporting: Option<filmcraft_engine::Job>,
}

/// The record every Gradespace app shares: in `Gradespace` beside the app's own settings folder.
/// A settings folder chosen for an isolated run keeps a record of its own.
pub fn shared_record(settings: &Path, own_names: &[&str]) -> PathBuf {
    let own = settings.file_name().and_then(|n| n.to_str()).is_some_and(|n| own_names.contains(&n));
    let folder = if own { settings.with_file_name("Gradespace") } else { settings.to_path_buf() };
    folder.join("support.txt")
}

/// Notes a day of use, and says whether to ask now. It answers yes once: the answer is written
/// first, and a record that cannot be written means no card, so nobody is asked again and again.
fn ask_on(record: &Path, day: u64) -> bool {
    let text = match std::fs::read_to_string(record) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return false,
    };
    let mut lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.contains(&"asked") {
        return false;
    }
    let today = day.to_string();
    if !lines.contains(&today.as_str()) {
        lines.push(&today);
    }
    let ask = lines.len() >= DAYS;
    if ask {
        lines.push("asked");
    }
    let text = lines.join("\n") + "\n";
    if let Some(folder) = record.parent()
        && std::fs::create_dir_all(folder).is_err()
    {
        return false;
    }
    std::fs::write(record, text).is_ok() && ask
}

/// The project was saved or a film was made: that may bring the card up.
pub(crate) fn used(app: &mut FilmcraftApp) {
    let Some(record) = &app.support.record else { return };
    let day = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |t| t.as_secs() / 86_400);
    if ask_on(record, day) {
        app.support.open = true;
    }
}

/// Notices an export that finished without an error and wasn't cancelled.
fn watch_export(app: &mut FilmcraftApp) {
    if app.support.record.is_none() {
        return;
    }
    if let Some(job) = app.support.exporting.take_if(|j| j.progress.finished.load(Ordering::Relaxed)) {
        let failed = job.progress.error.lock().map_or(true, |e| e.is_some());
        if !failed && !job.progress.cancel.load(Ordering::Relaxed) {
            used(app);
        }
    }
    if app.support.exporting.is_none() {
        app.support.exporting = crate::panels::export_mode::active_export_job(app);
    }
}

impl FilmcraftApp {
    /// Lets the card ask for support, with its record at `path` (the desktop app, at its start).
    pub fn set_support_record(&mut self, path: PathBuf) {
        self.recent_share.beside(&path);
        self.support.record = Some(path);
    }
}

/// Opens the card (Help ▸ Support Gradespace).
pub(crate) fn open(app: &mut FilmcraftApp) {
    app.support.open = true;
}

/// The card, bottom right above the status bar. It waits while a dialog is open.
pub(crate) fn show(app: &mut FilmcraftApp, ctx: &egui::Context) {
    watch_export(app);
    if !app.support.open || app.dialog.is_some() {
        return;
    }
    let t = app.tokens;
    let frame = egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(egui::Stroke::new(1.0, t.separator))
        .corner_radius(10)
        .inner_margin(16)
        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: egui::Color32::from_black_alpha(96) });
    let mut link = None;
    let mut close = false;
    let shown = egui::Window::new("support-card")
        .id(egui::Id::unique("support-card"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -32.0])
        .show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(egui::RichText::new("Enjoying Gradespace Video?").font(Tokens::semibold(15.0)).color(t.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(WORDS).size(13.0).color(t.text));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if button(app, ui, "support.star", "Star on GitHub", true) {
                    link = Some(brand::SOURCE_URL);
                }
                if button(app, ui, "support.tip", "Leave a tip", false) {
                    link = Some(TIP_URL);
                }
                close = button(app, ui, "support.close", "No thanks", false);
            });
        });
    if let Some(shown) = shown {
        app.auto.add("support", shown.response.rect, "Support Gradespace");
    }
    if let Some(url) = link {
        links::open(app, ctx, url);
    }
    if close || link.is_some() {
        app.support.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gs-support-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn asks_on_the_fifth_day_and_never_again() {
        let dir = folder("days");
        let record = dir.join("Gradespace/support.txt");
        // The same day many times is one day.
        let asked: Vec<bool> = [1, 1, 1, 1, 1, 2, 3, 4, 4, 9, 9, 10, 11].iter().map(|d| ask_on(&record, *d)).collect();
        assert_eq!(asked.iter().position(|a| *a), Some(9), "{asked:?}");
        assert_eq!(asked.iter().filter(|a| **a).count(), 1, "{asked:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_record_that_cannot_be_written_never_asks() {
        let dir = folder("blocked");
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("file"), "x").expect("file");
        let record = dir.join("file/support.txt");
        assert!((0..20).all(|d| !ask_on(&record, d)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_apps_share_one_record_and_an_isolated_run_keeps_its_own() {
        let names = ["Gradespace Video"];
        assert_eq!(shared_record(Path::new("/s/Gradespace Video"), &names), Path::new("/s/Gradespace/support.txt"));
        assert_eq!(shared_record(Path::new("/tmp/run"), &names), Path::new("/tmp/run/support.txt"));
    }

    /// The whole way in the app: the fifth day's save brings the card up, later ones don't.
    #[test]
    fn a_save_on_the_fifth_day_opens_the_card_once() {
        let dir = folder("app");
        let record = dir.join("support.txt");
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(&record, "1\n2\n3\n4\n").expect("record");
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default());
        crate::menus::saved_status(&mut app, "file.save", "/a.fcproj");
        assert!(!app.support.open, "without a record the card never asks");
        app.set_support_record(record);
        crate::menus::saved_status(&mut app, "file.save", "/a.fcproj");
        assert!(app.support.open);
        app.support.open = false;
        crate::menus::saved_status(&mut app, "file.save", "/a.fcproj");
        assert!(!app.support.open);
        let _ = std::fs::remove_dir_all(dir);
    }
}
