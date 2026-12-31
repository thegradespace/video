//! The question before an export that would show missing clips: Export, Send to Queue and Quick
//! Export all come through [`FilmcraftApp::with_all_clips`]. It names each missing clip and where
//! it is used, and offers to find it, find them all in one folder, or export anyway.
//!
//! Automation ids: `missingClips`, `missingClips.find.<n>`, `missingClips.findAll`,
//! `missingClips.export`, `missingClips.cancel`.

use std::sync::Arc;

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, vec2};
use filmcraft_engine::project::Project;
use serde_json::{Value, json};

use super::file_dialogs::{button, modal_frame};
use crate::native_dialogs::FileDialog;
use crate::theme::Tokens;
use crate::{FilmcraftApp, RelinkHint, icons};

/// One missing clip.
struct Clip {
    item: u64,
    file: String,
    uses: u64,
    first: f64,
}

/// An export waiting for the answer.
pub(crate) struct PendingExport {
    /// The export's settings, as `export.missingClips` takes them.
    params: Value,
    clips: Vec<Clip>,
    /// Whether the export has a picture; without one a missing clip is silent.
    picture: bool,
    /// The project the list was made from: any change to it (a clip found, an undo) makes a new list.
    seen: Arc<Project>,
    /// What the last search came to, when it left something missing.
    message: String,
    /// What the button that goes on is called ("Export", "Send to Queue").
    go: &'static str,
    then: Box<dyn FnOnce(&mut FilmcraftApp)>,
}

/// Times as people read them: `00:42`, or `1:02:03` past the hour.
fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn used(clip: &Clip) -> String {
    let time = clock(clip.first);
    match clip.uses {
        1 => tlf!("Used once, at {time}", time),
        2 => tlf!("Used twice, first at {time}", time),
        n => tlf!("Used {n} times, first at {time}", n, time),
    }
}

impl FilmcraftApp {
    /// The clips the export `params` describes would show as missing. An export that can't be
    /// described has nothing to list: running it says what is wrong.
    fn missing_clips(&mut self, params: &Value) -> (Vec<Clip>, bool) {
        let found = self.session.execute("export.missingClips", params.clone()).unwrap_or_default();
        let clip = |c: &Value| {
            Some(Clip { item: c["item"].as_u64()?, file: c["fileName"].as_str()?.to_string(), uses: c["uses"].as_u64()?, first: c["firstSeconds"].as_f64()? })
        };
        (found["clips"].as_array().map(|a| a.iter().filter_map(clip).collect()).unwrap_or_default(), found["picture"] != json!(false))
    }

    /// Run `then` now when every clip the export uses is there; otherwise ask first.
    pub(crate) fn with_all_clips(&mut self, params: Value, go: &'static str, then: impl FnOnce(&mut Self) + 'static) {
        let (clips, picture) = self.missing_clips(&params);
        if clips.is_empty() {
            return then(self);
        }
        let seen = self.session.project.clone();
        self.missing_prompt = Some(PendingExport { params, clips, picture, seen, message: String::new(), go, then: Box::new(then) });
    }

    /// Say what a search left missing.
    fn say_missing(&mut self, message: String) {
        if let Some(p) = &mut self.missing_prompt {
            p.message = message;
        }
    }
}

enum Answer {
    Find(usize),
    FindAll,
    Go,
    Cancel,
}

/// Draws the question while an export waits for it.
pub(crate) fn show(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(mut ask) = app.missing_prompt.take() else { return };
    if !Arc::ptr_eq(&ask.seen, &app.session.project) {
        ask.clips = app.missing_clips(&ask.params).0;
        ask.seen = app.session.project.clone();
        if ask.clips.is_empty() {
            ask.message.clear();
        }
    }
    let t = app.tokens;
    let mut answer = None;
    let r = egui::Modal::new(egui::Id::unique("missing-clips-modal")).frame(modal_frame(&t)).show(ctx, |ui| {
        ui.set_width(560.0_f32.min(ctx.content_rect().width() - 40.0));
        Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 20 }).show(ui, |ui| {
            ui.label(RichText::new(crate::i18n::t(ask.go)).size(18.0).strong().color(t.text));
            ui.add_space(12.0);
            notice(app, ui, &ask);
            ui.add_space(10.0);
            let room = (ctx.content_rect().height() - 300.0).clamp(70.0, 330.0);
            egui::ScrollArea::vertical().id_salt("missing-clips-rows").max_height(room).show(ui, |ui| {
                for (n, clip) in ask.clips.iter().enumerate() {
                    if row(app, ui, n, clip, ask.clips.len() == 1) {
                        answer = Some(Answer::Find(n));
                    }
                    ui.add_space(8.0);
                }
            });
            if !ask.message.is_empty() {
                ui.label(RichText::new(&ask.message).size(12.5).color(t.text));
            }
            ui.add_space(10.0);
            if let Some(a) = answers(app, ui, &ask) {
                answer = Some(a);
            }
        });
    });
    // (the modal's own close also fires on Escape: not while a drag is being cancelled, #580)
    let closing = (r.should_close() || crate::framework::escape_pressed(ctx)) && !ctx.input(|i| i.pointer.any_down()) && !app.native_dialog_open();
    if answer.is_none() && closing {
        answer = Some(Answer::Cancel);
    }
    match answer {
        Some(Answer::Go) => return (ask.then)(app),
        Some(Answer::Cancel) => return,
        Some(Answer::Find(n)) => {
            if let Some(clip) = ask.clips.get(n) {
                find_one(app, clip);
            }
        }
        Some(Answer::FindAll) => find_all(app, &ask),
        None => {}
    }
    app.missing_prompt = Some(ask);
}

/// How many are missing and what that would look like, in the warning colours; or that all are back.
fn notice(app: &mut FilmcraftApp, ui: &mut egui::Ui, ask: &PendingExport) {
    let t = app.tokens;
    let (title, text) = match (ask.clips.len(), ask.picture) {
        (0, _) => (tl!("All the clips are here.").to_string(), ""),
        (1, true) => (tl!("1 clip is missing.").to_string(), tl!("It would show as a red card in your film.")),
        (1, false) => (tl!("1 clip is missing.").to_string(), tl!("There would be silence where it should play.")),
        (n, true) => (tlf!("{n} clips are missing.", n), tl!("They would show as red cards in your film.")),
        (n, false) => (tlf!("{n} clips are missing.", n), tl!("There would be silence where they should play.")),
    };
    let (fill, line, icon) = if ask.clips.is_empty() {
        (t.field_bg, t.accent, icons::Icon::Film)
    } else {
        let (fill, line) = crate::file_bar::warning(&t);
        (fill, line, icons::Icon::Info)
    };
    let said = format!("{title} {text}");
    let r =
        Frame::new().fill(fill).stroke(Stroke::new(1.0, line)).corner_radius(CornerRadius::same(9)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (at, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                icons::paint(ui.painter(), at, icon, t.text);
                let mut job = egui::text::LayoutJob::default();
                job.append(&title, 0.0, egui::TextFormat::simple(Tokens::semibold(13.5), t.text));
                job.append(&format!(" {text}"), 0.0, egui::TextFormat::simple(Tokens::ui(13.5), t.text));
                ui.add(egui::Label::new(job).wrap());
            });
        });
    app.auto.add("missingClips", r.response.rect, &said);
}

/// One clip: its file, where it is used and Find it. Returns whether that was pressed.
fn row(app: &mut FilmcraftApp, ui: &mut egui::Ui, n: usize, clip: &Clip, only: bool) -> bool {
    let t = app.tokens;
    let mut find = false;
    Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, t.separator)).corner_radius(CornerRadius::same(9)).inner_margin(Margin::symmetric(12, 9)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (at, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                icons::paint(ui.painter(), at, icons::Icon::Film, t.text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    find = button(app, ui, &format!("missingClips.find.{n}"), tl!("Find it"), only);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(egui::Label::new(RichText::new(&clip.file).font(Tokens::semibold(13.5)).color(t.text)).truncate().halign(egui::Align::Min));
                        ui.add(egui::Label::new(RichText::new(used(clip)).size(12.0).color(t.text_dim)).truncate().halign(egui::Align::Min));
                    });
                });
            });
        },
    );
    find
}

/// The buttons: going on without the clips stands apart on the left, finding them leads.
fn answers(app: &mut FilmcraftApp, ui: &mut egui::Ui, ask: &PendingExport) -> Option<Answer> {
    let mut answer = None;
    ui.horizontal(|ui| {
        if !ask.clips.is_empty() && button(app, ui, "missingClips.export", if ask.go == "Export" { tl!("Export anyway") } else { tl!("Send anyway") }, false) {
            answer = Some(Answer::Go);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let all = match ask.clips.len() {
                0 | 1 => None,
                2 => Some(tl!("Find both clips").to_string()),
                n => Some(tlf!("Find all {n} clips", n)),
            };
            if let Some(label) = all
                && button(app, ui, "missingClips.findAll", &label, true)
            {
                answer = Some(Answer::FindAll);
            }
            if ask.clips.is_empty() && button(app, ui, "missingClips.export", crate::i18n::t(ask.go), true) {
                answer = Some(Answer::Go);
            }
            if button(app, ui, "missingClips.cancel", tl!("Cancel"), false) {
                answer = Some(Answer::Cancel);
            }
        });
    });
    answer
}

/// Choose the file for one clip. Others that moved with it are found too.
fn find_one(app: &mut FilmcraftApp, clip: &Clip) {
    let exts = filmcraft_media::VIDEO_EXTENSIONS.iter().chain(filmcraft_media::AUDIO_EXTENSIONS).chain(filmcraft_media::STILL_EXTENSIONS);
    let params = json!({"item": clip.item, "relinkOthers": true});
    let hint = RelinkHint { command: "media.relink".into(), params: params.clone() };
    let wanted = clip.file.clone();
    app.pick_ui(FileDialog::Relink { exts: exts.map(ToString::to_string).collect(), hint }, move |app, paths| {
        let Some(path) = paths.into_iter().next() else { return };
        let mut params = params;
        params["path"] = json!(path);
        let message = match app.session.execute("media.relink", params) {
            Ok(_) => String::new(),
            Err(_) => {
                let file = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                tlf!(
                    "“{file}” isn't the same clip as “{wanted}”, so it wasn't used. To use a different version, choose Cancel, then File > Link Media.",
                    file,
                    wanted
                )
            }
        };
        app.say_missing(message);
    });
}

/// Choose a folder and find every clip that is in it.
fn find_all(app: &mut FilmcraftApp, ask: &PendingExport) {
    let items: Vec<u64> = ask.clips.iter().map(|c| c.item).collect();
    app.pick_ui(FileDialog::Folder { at: None }, move |app, paths| {
        let Some(folder) = paths.into_iter().next() else { return };
        let message = match app.session.execute("media.autoRelink", json!({"folder": folder, "items": items})) {
            Ok(v) => match items.len().saturating_sub(v["relinked"].as_array().map_or(0, Vec::len)) {
                0 => String::new(),
                1 => tl!("1 clip isn't in that folder.").to_string(),
                n => tlf!("{n} clips aren't in that folder.", n),
            },
            Err(e) => e.to_string(),
        };
        app.say_missing(message);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_clip_reads_like_a_clock() {
        assert_eq!([0.0, 42.9, 75.0, 3723.0].map(clock), ["00:00", "00:42", "01:15", "1:02:03"]);
    }
}
