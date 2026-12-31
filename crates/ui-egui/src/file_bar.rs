//! The bar under the header that says what has happened to the open project's file
//! (`filmcraft_engine::file_watch`): it changed, it has gone, or this is work brought back after
//! a crash. With it, the question Save asks before it writes over somebody else's version. The
//! same words and choices as in Gradespace Write, Sheets and Slides.
//!
//! Automation ids: `fileBar` (the bar), `fileBar.<n>` (its buttons, in order); `fileChanged.both`,
//! `fileChanged.theirs`, `fileChanged.mine`, `fileChanged.close`.

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::icons::{self, Icon};
use crate::theme::{ThemeKind, Tokens};
use crate::{Dialog, FilmcraftApp};

/// The bar's height.
pub(crate) const HEIGHT: f32 = 44.0;

/// What is worth saying of the project's file, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    Missing,
    Recovered,
    Changed,
}

pub(crate) fn state(app: &FilmcraftApp) -> Option<FileState> {
    let s = &app.session;
    if s.file_missing() {
        Some(FileState::Missing)
    } else if s.recovered_at().is_some() {
        Some(FileState::Recovered)
    } else if s.file_changed() {
        Some(FileState::Changed)
    } else {
        None
    }
}

/// A unix time as the host's clock shows it: `14:32`, with its date when that isn't today.
fn clock(app: &FilmcraftApp, unix: i64) -> String {
    let Some(p) = &app.session.persistence else { return String::new() };
    let at = |unix: i64| chrono::DateTime::from_timestamp(unix.saturating_add(i64::from((p.local_offset)(unix))), 0).unwrap_or_default();
    let (then, now) = (at(unix), at(filmcraft_engine::autosave::unix_now()));
    then.format(if then.date_naive() == now.date_naive() { "%H:%M" } else { "%d/%m/%Y, %H:%M" }).to_string()
}

fn words(app: &FilmcraftApp, state: FileState) -> (String, String) {
    let s = &app.session;
    match state {
        FileState::Missing => ("This project's file was deleted or moved.".into(), "Your work is still here. Save it again?".into()),
        FileState::Changed => {
            let at = s.file_modified().map(|at| clock(app, at)).filter(|at| !at.is_empty());
            let title = at.map_or("This file changed.".into(), |at| format!("This file changed at {at}."));
            let kept = if s.is_dirty() { "Another person or app saved it. Your changes are still here." } else { "Another person or app saved it." };
            (title, kept.into())
        }
        FileState::Recovered => {
            let at = clock(app, s.recovered_at().unwrap_or_default());
            let text = if s.path.is_none() {
                format!("Video closed before you saved this. It is open again as it was at {at}.")
            } else if s.file_changed() {
                format!("Video closed before you saved. Your changes from {at} are open now. Someone has since changed the saved file.")
            } else {
                format!("Video closed before you saved. Your changes from {at} are open now, and your saved file hasn't changed.")
            };
            ("We kept your work.".into(), text)
        }
    }
}

/// The warning's fill and line.
pub(crate) fn warning(t: &Tokens) -> (Color32, Color32) {
    if t.kind == ThemeKind::Light {
        (Color32::from_rgb(0xFF, 0xF1, 0xCC), Color32::from_rgb(0xB4, 0x7B, 0x00))
    } else {
        (Color32::from_rgb(0x44, 0x37, 0x17), Color32::from_rgb(0xA8, 0x83, 0x2F))
    }
}

/// Draws the bar in `rect`, the safe answer last and filled.
pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut Ui, rect: Rect, state: FileState) {
    let t = app.tokens;
    let (title, text) = words(app, state);
    let has_file = app.session.path.is_some();
    let actions: &[&str] = match state {
        FileState::Missing => &["Save As…", "Save"],
        FileState::Recovered if has_file => &["Go back to the saved file", "Save these changes"],
        FileState::Recovered => &["Save As…"],
        FileState::Changed if app.session.is_dirty() => &["Open their version", "Keep both"],
        FileState::Changed => &["Open their version"],
    };
    let (fill, line, icon) = if state == FileState::Recovered {
        (t.panel_bg, t.accent, Icon::Clock)
    } else {
        let (fill, line) = warning(&t);
        (fill, line, Icon::Info)
    };
    let inner = rect.shrink2(vec2(6.0, 4.0));
    ui.painter().rect(inner, CornerRadius::same(9), fill, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let said = format!("{title} {text}");
    app.auto.add("fileBar", inner, &said);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(inner.left() + 20.0, inner.center().y), vec2(18.0, 18.0)), icon, t.text);
    let mut pressed = None;
    let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(inner.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    for (n, label) in actions.iter().enumerate().rev() {
        let main = n + 1 == actions.len();
        let ink = if main { Color32::WHITE } else { t.text };
        let button = egui::Button::new(RichText::new(*label).size(13.0).color(ink))
            .min_size(vec2(0.0, 26.0))
            .corner_radius(CornerRadius::same(13))
            .fill(if main { t.accent } else { t.panel_bg })
            .stroke(if main { Stroke::NONE } else { Stroke::new(1.0, t.text_dim) });
        let r = buttons.add(button);
        app.auto.add_response(&format!("fileBar.{n}"), &r, label);
        if r.clicked() {
            pressed = Some(*label);
        }
    }
    let room = (buttons.min_rect().left() - 12.0 - (inner.left() + 36.0)).max(40.0);
    let mut job = egui::text::LayoutJob::default();
    job.append(&title, 0.0, egui::TextFormat::simple(Tokens::semibold(13.0), t.text));
    job.append(&format!(" {text}"), 0.0, egui::TextFormat::simple(Tokens::ui(13.0), t.text));
    job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 2, ..Default::default() };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let cut = galley.elided;
    let at = pos2(inner.left() + 36.0, inner.center().y - galley.size().y / 2.0);
    let area = Rect::from_min_size(at, galley.size());
    ui.painter().galley(at, galley, t.text);
    let words = ui.interact(area, ui.scope_id().with("file-bar-words"), egui::Sense::hover());
    words.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    if cut {
        words.on_hover_text(&said);
    }
    let ctx = ui.ctx().clone();
    match pressed {
        Some("Save As…") => run(app, &ctx, "file.saveAs", json!({})),
        Some("Save" | "Save these changes") => run(app, &ctx, "file.save", json!({})),
        Some("Go back to the saved file") => app.dialog = Some(Dialog::RevertConfirm),
        Some("Open their version") => settle(app, "theirs"),
        Some("Keep both") => settle(app, "both"),
        _ => {}
    }
}

fn run(app: &mut FilmcraftApp, ctx: &egui::Context, id: &str, params: Value) {
    if let Err(e) = crate::menus::invoke(app, ctx, id, params) {
        app.ui.status = e;
    }
}

/// Whether a save's answer is a question instead: nothing was written. Shows it.
pub(crate) fn asked(app: &mut FilmcraftApp, saved: &Value) -> bool {
    let asked = saved.get("ask").is_some();
    if asked {
        app.dialog = Some(Dialog::FileChanged);
        app.ui.status = "Not saved yet: this file changed while you had it open".into();
    }
    asked
}

fn name_of(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

fn settle(app: &mut FilmcraftApp, keep: &str) {
    app.ui.status = match app.session.execute("file.settleChange", json!({"keep": keep})) {
        Ok(r) => {
            let mine = if keep == "both" { app.session.path.clone() } else { r["mine"].as_str().map(str::to_string) };
            match (keep, mine) {
                (_, Some(mine)) if keep != "mine" => format!("Your version is saved as {}", name_of(&mine)),
                ("mine", _) => format!("Project saved to {}", app.session.path.clone().unwrap_or_default()),
                _ => "This is the file as it is now".into(),
            }
        }
        Err(e) => e.to_string(),
    };
}

/// "This file changed while you had it open": returns whether it stays open.
pub(crate) fn show_changed(app: &mut FilmcraftApp, ctx: &egui::Context) -> bool {
    use crate::panels::file_dialogs::{button, modal_frame};
    let t = app.tokens;
    let Some(path) = app.session.path.clone() else { return false };
    let at = app.session.file_modified().map(|at| clock(app, at)).filter(|at| !at.is_empty()).map(|at| format!(" at {at}")).unwrap_or_default();
    let mut answer = None;
    let r = egui::Modal::new(egui::Id::unique("file-changed-modal")).frame(modal_frame(&t)).show(ctx, |ui| {
        ui.set_width(500.0);
        egui::Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 20 }).show(ui, |ui| {
            ui.label(RichText::new("This file changed while you had it open").size(18.0).strong().color(t.text));
            ui.add_space(10.0);
            let text = format!("Another person or app saved “{}”{at}. Saving now would replace what they did.", name_of(&path));
            ui.label(RichText::new(text).size(13.5).color(t.text));
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                if button(app, ui, "fileChanged.mine", "Replace it", false) {
                    answer = Some("mine");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(app, ui, "fileChanged.both", "Keep both", true) {
                        answer = Some("both");
                    }
                    if button(app, ui, "fileChanged.theirs", "Open their version", false) {
                        answer = Some("theirs");
                    }
                    if button(app, ui, "fileChanged.close", tl!("Cancel"), false) {
                        answer = Some("");
                    }
                });
            });
        });
    });
    if let Some(keep) = answer {
        if !keep.is_empty() {
            settle(app, keep);
        }
        return false;
    }
    !(r.should_close() || crate::framework::escape_pressed(ctx)) || ctx.input(|i| i.pointer.any_down())
}
