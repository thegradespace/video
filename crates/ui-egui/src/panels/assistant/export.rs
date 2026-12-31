//! The file the person asked for in the chat: what it will be, a button that asks where to put it,
//! and how far it is.

use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::RichText;
use filmcraft_assistant::{Export, Format};
use serde_json::{Value, json};

use super::view::Cx;
use super::{Shown, Stage};
use crate::FilmcraftApp;
use crate::native_dialogs::FileDialog;
use crate::panels::generate::{button, card, main_button, note};
use crate::theme::Tokens;

/// A GIF of the film's own size would be enormous.
const GIF_LINES: u32 = 480;

/// A file being written, or written.
#[derive(Clone, Debug)]
pub(super) struct Sent {
    job: u64,
    path: String,
}

impl Sent {
    fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or_default()
    }
}

pub(super) enum Action {
    Save,
    Stop,
    Show,
    Again,
}

enum At {
    /// It can be made, or why not yet.
    Ready(Option<&'static str>),
    Running(f32, Option<Duration>),
    Done(String),
    Failed(String),
}

/// What the card says.
pub(super) struct Offer {
    what: String,
    captions: bool,
    at: At,
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Mp4 => tl!("MP4 video"),
        Format::Hevc => tl!("MP4 video, HEVC"),
        Format::ProRes => tl!("ProRes video"),
        Format::Gif => tl!("Animated GIF"),
        Format::Wav => tl!("WAV sound"),
        Format::Mp3 => tl!("MP3 sound"),
    }
}

fn ending(f: Format) -> &'static str {
    match f {
        Format::Mp4 | Format::Hevc => "mp4",
        Format::ProRes => "mov",
        Format::Gif => "gif",
        Format::Wav => "wav",
        Format::Mp3 => "mp3",
    }
}

/// Width and height of the file, both even, for a film of `w` by `h`.
fn size(e: Export, w: u32, h: u32) -> (u32, u32) {
    let short = w.min(h).max(1);
    let lines = e.lines.unwrap_or(if e.format == Format::Gif { GIF_LINES.min(short) } else { short });
    let side = |x: u32| ((f64::from(x) * f64::from(lines) / f64::from(short) / 2.0).round() as u32).max(1) * 2;
    (side(w), side(h))
}

fn has_captions(app: &FilmcraftApp) -> bool {
    app.session.active_sequence().is_some_and(|q| q.caption_tracks.iter().any(|t| !t.captions.is_empty()))
}

fn asked(app: &FilmcraftApp) -> Option<(Export, Option<&Sent>)> {
    let Stage::Answer(a) = &app.ui.assistant.now.as_ref()?.stage else { return None };
    Some((a.reply.export?, a.export.as_ref()))
}

/// What to show under the answer, if a file was asked for.
pub(super) fn offer(app: &FilmcraftApp, fits: bool) -> Option<Offer> {
    let (e, sent) = asked(app)?;
    let Stage::Answer(a) = &app.ui.assistant.now.as_ref()?.stage else { return None };
    let mut what = format_name(e.format).to_owned();
    let film = app.session.active_sequence();
    if let Some(q) = film.filter(|_| e.format.picture()) {
        let (w, h) = size(e, q.settings.width, q.settings.height);
        what = tlf!("{format}, {w} × {h}", format = what, w = w, h = h);
    }
    let at = match sent {
        Some(sent) => match app.session.jobs.iter().find(|j| j.id == sent.job) {
            Some(j) => match j.result.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                None => At::Running(j.progress.fraction(), j.progress.eta()),
                Some(Ok(_)) => At::Done(sent.name().to_owned()),
                Some(Err(e)) => At::Failed(e.clone()),
            },
            None => At::Failed(tl!("The export is no longer running.").to_owned()),
        },
        None => At::Ready(match a.shown {
            _ if film.is_none_or(|q| q.duration() == filmcraft_time::Tick::ZERO) => Some(tl!("There is no film to save yet.")),
            Shown::Preview { .. } => Some(tl!("Keep the preview or put it back first.")),
            Shown::Suggested if fits && a.rows.iter().any(|r| r.ticked) => Some(tl!("Apply the changes first, so that they are in the file.")),
            _ if crate::panels::export_mode::is_export_busy(app) => Some(tl!("Another export is running.")),
            _ => None,
        }),
    };
    Some(Offer { what, captions: e.format.picture() && has_captions(app), at })
}

pub(super) fn show(o: &Offer, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t: &Tokens = &cx.t.clone();
    let mut press = |ui: &mut egui::Ui, main: bool, id: &str, label: &str, can: bool, action: Action| {
        let r = if main { main_button(ui, t, label, can) } else { button(ui, t, label, can) };
        cx.seen(ui, id, &r, label);
        if r.clicked() {
            cx.export = Some(action);
        }
    };
    ui.add_space(8.0);
    card(ui, t, |ui| {
        let title = match &o.at {
            At::Ready(_) => tl!("Save the film"),
            At::Running(..) => tl!("Saving the film"),
            At::Done(_) => tl!("The film is saved"),
            At::Failed(_) => tl!("The film could not be saved"),
        };
        ui.label(RichText::new(title).font(Tokens::semibold(13.5)).color(t.text));
        ui.label(RichText::new(&o.what).size(13.0).color(t.text));
        if o.captions {
            note(ui, t, tl!("With the captions on the picture"));
        }
        ui.add_space(6.0);
        match &o.at {
            At::Ready(why) => {
                if let Some(why) = why {
                    note(ui, t, why);
                    ui.add_space(4.0);
                }
                press(ui, true, "export", tl!("Choose where to save"), why.is_none(), Action::Save);
            }
            At::Running(part, left) => {
                let r = ui.add(egui::ProgressBar::new(part.clamp(0.0, 1.0)).desired_height(6.0).fill(t.accent));
                crate::widgets::accessible_name(r, title);
                if let Some(left) = left {
                    note(ui, t, &tlf!("About {time} left", time = crate::panels::generate::clock(left.as_secs_f64())));
                }
                ui.add_space(4.0);
                press(ui, false, "export.stop", tl!("Stop"), true, Action::Stop);
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            At::Done(name) => {
                note(ui, t, name);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let label = if cfg!(target_os = "macos") { tl!("Show in Finder") } else { tl!("Show the file") };
                    press(ui, true, "export.show", label, true, Action::Show);
                    press(ui, false, "export.again", tl!("Save another"), true, Action::Again);
                });
            }
            At::Failed(why) => {
                note(ui, t, why);
                ui.add_space(4.0);
                press(ui, true, "export.again", tl!("Try again"), true, Action::Again);
            }
        }
    });
}

/// The command's parameters for writing `e` to `path`.
fn params(e: Export, (w, h): (u32, u32), captions: bool, path: &str) -> Value {
    let mut p = json!({"path": path});
    let codec = match e.format {
        Format::Mp4 => "h264",
        Format::Hevc => "hevc",
        Format::ProRes => "prores",
        Format::Gif => "gif",
        Format::Wav => "wav",
        Format::Mp3 => "mp3",
    };
    p["format"] = json!(codec);
    if matches!(e.format, Format::Mp4 | Format::Hevc) {
        // its bitrate goes by the size of the picture
        p["preset"] = json!(filmcraft_export::presets::DEFAULT_PRESET);
    }
    if e.format.picture() {
        p["width"] = json!(w);
        p["height"] = json!(h);
        p["burnCaptions"] = json!(captions);
    }
    p
}

fn save(app: &mut FilmcraftApp) {
    let Some((e, _)) = asked(app) else { return };
    let Some(id) = app.ui.assistant.now.as_ref().map(|n| n.id) else { return };
    let film = app.session.state.active_sequence.and_then(|s| app.session.project.item(s)).map(|i| i.name.clone()).unwrap_or_default();
    let film: String = film.chars().map(|c| if matches!(c, '/' | '\\' | ':') || c.is_control() { '-' } else { c }).collect();
    let film = if film.trim().is_empty() { tl!("Film").to_owned() } else { film };
    let end = ending(e.format);
    app.pick_ui(FileDialog::save_as(format_name(e.format), &[end], &format!("{film}.{end}")), move |app, paths| {
        let Some(path) = paths.into_iter().next() else { return };
        let Some(q) = app.session.active_sequence() else { return };
        let p = params(e, size(e, q.settings.width, q.settings.height), has_captions(app), &path);
        let started = app.session.execute("file.exportMedia", p);
        match started.map(|v| v.get("job").and_then(Value::as_u64)) {
            Ok(Some(job)) => {
                // the conversation may have moved on while the dialog was open
                if app.ui.assistant.now.as_ref().is_some_and(|n| n.id == id)
                    && let Some(a) = app.ui.assistant.answer()
                {
                    a.export = Some(Sent { job, path });
                    app.ui.assistant.message = None;
                }
            }
            Ok(None) => app.ui.assistant.say(false, tl!("The film could not be saved.")),
            Err(e) => app.ui.assistant.say(false, e.to_string()),
        }
    });
}

pub(super) fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    let sent = asked(app).and_then(|(_, s)| s.cloned());
    match action {
        Action::Save => save(app),
        Action::Stop => {
            if let Some(job) = sent.and_then(|s| app.session.jobs.iter().find(|j| j.id == s.job)) {
                job.progress.cancel.store(true, Ordering::Relaxed);
            }
            clear(app);
        }
        Action::Again => clear(app),
        Action::Show => {
            if let Some(s) = sent
                && let Err(e) = crate::panels::menu_dialogs::open_path(app, ctx, &s.path, true)
            {
                app.ui.assistant.say(false, e);
            }
        }
    }
    ctx.request_repaint();
}

fn clear(app: &mut FilmcraftApp) {
    if let Some(a) = app.ui.assistant.answer() {
        a.export = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_has_the_shape_of_the_film() {
        let of = |format, lines| Export { format, lines };
        assert_eq!(size(of(Format::Mp4, None), 1920, 1080), (1920, 1080));
        assert_eq!(size(of(Format::Mp4, Some(720)), 1920, 1080), (1280, 720));
        assert_eq!(size(of(Format::Mp4, Some(720)), 1080, 1920), (720, 1280));
        assert_eq!(size(of(Format::Mp4, Some(2160)), 1920, 1080), (3840, 2160));
        assert_eq!(size(of(Format::Gif, None), 1920, 1080), (854, 480));
        assert_eq!(size(of(Format::Gif, None), 320, 240), (320, 240));
    }
}
