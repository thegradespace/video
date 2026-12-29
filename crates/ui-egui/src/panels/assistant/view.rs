//! Drawing the chat.

use std::collections::BTreeMap;
use std::time::Duration;

use egui::{Align, Color32, Frame, Rect, RichText, Stroke, pos2, vec2};
use filmcraft_assistant::{Edit, Secret, What, keys};
use filmcraft_engine::assistant::{Step, Study};
use filmcraft_time::Tick;

use super::{Answer, AssistantUi, Doing, Now, Shown, Stage};
use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::panels::generate::{heading, note};
use crate::theme::Tokens;

const PAD: f32 = 14.0;
/// The words the speech is kept in: what the computer is called.
const HERE: &str = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };

enum Action {
    Ask,
    Stop,
    Send,
    Back,
    Download,
    Deaf,
    Go(f64),
    Make { preview: bool },
    Keep,
    PutBack,
    Answer,
    New,
    SaveKey,
    RemoveKey,
    GetKey,
}

/// What the parts of the panel share: colours, the control register, and what was clicked.
struct Cx<'a> {
    t: Tokens,
    auto: &'a mut crate::automation::Registry,
    action: Option<Action>,
    /// The suggestions are about the film as it is.
    fits: bool,
    busy: bool,
}

impl Cx<'_> {
    /// Registers a control for automation, cut to the part in view.
    fn seen(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str) {
        self.auto.add(&format!("assistant.{id}"), r.rect.intersect(ui.clip_rect()), label);
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn icon_of(edit: &Edit) -> Icon {
    match edit {
        Edit::Angles(_) => Icon::Camera,
        Edit::SpeechFrom(_) => Icon::Mic,
        Edit::Remove(_) => Icon::Razor,
        Edit::Title { .. } => Icon::Type,
        Edit::Captions => Icon::Captions,
        Edit::AddSound { .. } => Icon::Music,
        Edit::AddPicture { .. } => Icon::Image,
        Edit::EffectSound { .. } => Icon::Audio,
        Edit::MusicUnder { .. } | Edit::Volume { .. } => Icon::Speaker,
        Edit::Fade { .. } => Icon::Adjust,
        Edit::Dissolve { .. } => Icon::Nest,
    }
}

fn button(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let ink = if enabled { t.text } else { t.text_dim };
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).size(13.0).color(ink)).stroke(Stroke::new(1.0, t.text_dim)).min_size(vec2(0.0, 30.0)))
}

fn main(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let ink = if enabled { Color32::WHITE } else { t.text_dim };
    let fill = if enabled { t.accent } else { t.field_bg };
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).font(Tokens::semibold(13.0)).color(ink)).fill(fill).min_size(vec2(0.0, 30.0)))
}

fn card(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, t.field_border)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(w - 26.0);
        add(ui);
    });
}

/// Boxes to tick and type in stand out from what is behind them.
fn clear_outlines(ui: &mut egui::Ui, t: &Tokens) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.bg_stroke = Stroke::new(1.0, t.text_dim);
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.text_dim);
}

/// What the user said, on the right.
fn bubble(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    let w = ui.available_width();
    ui.with_layout(egui::Layout::top_down(Align::Max), |ui| {
        Frame::new().fill(t.accent).corner_radius(10.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_max_width(w * 0.86);
            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new(text).size(13.0).color(Color32::WHITE));
            });
        });
    });
    ui.add_space(8.0);
}

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    super::follow_project(app);
    super::poll(app, ui.ctx());
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    let fits = super::fits(app);
    faces(app, ui.ctx());
    let cameras = app.session.active_sequence().is_some_and(|q| q.video_tracks.iter().filter(|t| !t.items.is_empty()).count() > 1);
    let d = &mut app.ui.assistant;
    let mut cx = Cx { t, auto: &mut app.auto, action: None, fits, busy: d.work.is_some() };
    let body = Rect::from_min_max(pos2(rect.min.x + PAD, rect.min.y + 10.0), pos2(rect.max.x - PAD, rect.max.y - 8.0));
    // the box to type in stays in view: as high as it was last drawn, but never most of the panel
    let foot_id = egui::Id::unique("assistant-foot-height");
    let foot = ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(110.0).min(body.height() * 0.6).max(0.0);
    let line = body.max.y - foot;

    let talk = Rect::from_min_max(body.min, pos2(body.max.x, (line - 14.0).max(body.min.y)));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(talk).id_salt("assistant-body"));
    egui::ScrollArea::vertical().id_salt("assistant-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        clear_outlines(ui, &t);
        conversation(d, ui, &mut cx);
        key_section(d, ui, &mut cx);
        ui.add_space(6.0);
    });

    ui.painter().hline(rect.x_range(), line - 7.0, Stroke::new(1.0, t.field_border));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(body.min.x, line), body.max)).id_salt("assistant-foot"));
    let drawn = egui::ScrollArea::vertical().id_salt("assistant-foot-scroll").auto_shrink([false, true]).max_height(foot).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        clear_outlines(ui, &t);
        composer(d, ui, cameras, &mut cx);
    });
    let wanted = drawn.content_size.y.ceil() + 2.0;
    if (wanted - ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(0.0)).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(foot_id, wanted));
        ui.ctx().request_repaint();
    }
    if let Some(action) = cx.action {
        act(app, ui.ctx(), action);
    }
}

fn conversation(d: &mut AssistantUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    if !d.faces.is_empty() {
        cameras_row(&d.faces, ui, t);
    }
    if d.past.is_empty() && d.now.is_none() {
        ui.label(RichText::new(tl!("What should change in this film?")).font(Tokens::semibold(15.0)).color(t.text));
        ui.add_space(4.0);
        note(
            ui,
            t,
            tl!(
                "It can line up cameras that filmed the same thing, cut to whoever is speaking, cut pauses, add titles, captions, music, risers and fades. You choose what goes in."
            ),
        );
        ui.add_space(10.0);
    }
    for p in &d.past {
        bubble(ui, t, &p.asked);
        if !p.said.is_empty() {
            ui.label(RichText::new(&p.said).size(13.0).color(t.text));
        }
        if !p.outcome.is_empty() {
            note(ui, t, &p.outcome);
        }
        ui.add_space(12.0);
    }
    let study = d.study.clone();
    let work = d.work.as_ref().map(|w| w.at());
    if let Some(now) = &mut d.now {
        let top = ui.cursor().min;
        bubble(ui, t, &now.asked);
        if std::mem::take(&mut d.scroll) {
            ui.scroll_to_rect(Rect::from_min_size(top, vec2(1.0, ui.clip_rect().height())), Some(Align::Min));
        }
        stage(now, &mut d.typed_key, study.as_deref(), work, ui, cx);
    }
    if let Some((good, text)) = &d.message {
        ui.add_space(8.0);
        let w = ui.available_width();
        let line = if *good { t.accent } else { t.text_dim };
        Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, line)).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(w - 22.0);
            ui.label(RichText::new(text).color(t.text).size(12.5));
        });
    }
}

fn stage(now: &mut Now, typed: &mut String, study: Option<&Study>, work: Option<(Doing, f64)>, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    if let Some(work) = work {
        if let Stage::Answer(a) = &mut now.stage {
            answer(a, study, ui, cx);
            ui.add_space(8.0);
        }
        working(work, ui, cx);
        return;
    }
    match &mut now.stage {
        Stage::Look => {}
        Stage::Key => card(ui, t, |ui| {
            ui.label(RichText::new(tl!("Add your Claude key to start")).font(Tokens::semibold(13.5)).color(t.text));
            note(ui, t, tl!("The Assistant uses Claude under your own account. The key stays in this computer's keychain."));
            ui.add_space(6.0);
            key_field(typed, ui, cx);
        }),
        Stage::Model(bytes) => card(ui, t, |ui| {
            ui.label(RichText::new(tl!("Download the speech model?")).font(Tokens::semibold(13.5)).color(t.text));
            note(
                ui,
                t,
                &tlf!(
                    "It writes down what is said, on {here}, so the film can be cut by its words. {size} MB, once, from huggingface.co: Whisper base by OpenAI, free to use (MIT licence).",
                    here = HERE,
                    size = *bytes / 1_000_000
                ),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let r = main(ui, t, tl!("Download"), true);
                cx.seen(ui, "download", &r, "Download");
                if r.clicked() {
                    cx.action = Some(Action::Download);
                }
                let r = button(ui, t, tl!("Go on without the words"), true);
                cx.seen(ui, "deaf", &r, "Go on without the words");
                if r.clicked() {
                    cx.action = Some(Action::Deaf);
                }
                back(ui, cx);
            });
        }),
        Stage::Confirm { words, stills, dollars } => card(ui, t, |ui| {
            ui.label(RichText::new(tl!("Send this to Claude?")).font(Tokens::semibold(13.5)).color(t.text));
            ui.add_space(2.0);
            let what = tlf!("{words} spoken words and {stills} still pictures, with the names of your clips.", words = *words, stills = *stills);
            ui.label(RichText::new(what).size(13.0).color(t.text));
            ui.label(RichText::new(tlf!("About ${cost} on your Claude account.", cost = format!("{:.2}", dollars.max(0.01)))).size(13.0).color(t.text));
            if let Some(why) = study.and_then(|s| s.material().no_words.as_ref()) {
                note(ui, t, &tlf!("The words are missing: {why}.", why = why));
            }
            ui.add_space(4.0);
            note(ui, t, &tlf!("Your video and sound stay on {here}. Claude keeps what is sent for up to 30 days.", here = HERE));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = main(ui, t, tl!("Send"), true);
                cx.seen(ui, "send", &r, "Send");
                if r.clicked() {
                    cx.action = Some(Action::Send);
                }
                back(ui, cx);
            });
        }),
        Stage::Answer(a) => answer(a, study, ui, cx),
    }
}

fn back(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let r = button(ui, t, tl!("Back"), true);
    cx.seen(ui, "back", &r, "Back");
    if r.clicked() {
        cx.action = Some(Action::Back);
    }
}

fn working((doing, part): (Doing, f64), ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let (text, bar) = match doing {
        Doing::Look(Step::Match) => (tl!("Comparing the cameras' sound"), true),
        Doing::Look(Step::Listen) => (tl!("Writing down what is said"), true),
        Doing::Look(Step::Pictures) => (tl!("Taking still pictures"), true),
        Doing::Download => (tl!("Downloading the speech model"), true),
        Doing::Send => (tl!("Claude is working on it"), false),
        Doing::Try => (tl!("Trying the changes on a copy"), false),
        Doing::Make => (tl!("Making the changes"), false),
    };
    card(ui, t, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(text).size(13.0).color(t.text));
        });
        if bar {
            ui.add_space(4.0);
            let r = ui.add(egui::ProgressBar::new(part.clamp(0.0, 1.0) as f32).desired_height(6.0).fill(t.accent));
            crate::widgets::accessible_name(r, text);
        }
        if matches!(doing, Doing::Look(_)) {
            note(ui, t, &tlf!("This happens on {here}. Nothing has been sent.", here = HERE));
        }
        ui.add_space(6.0);
        let r = button(ui, t, tl!("Stop"), true);
        cx.seen(ui, "stop", &r, "Stop");
        if r.clicked() {
            cx.action = Some(Action::Stop);
        }
    });
    ui.ctx().request_repaint_after(Duration::from_millis(200));
}

fn answer(a: &mut Answer, study: Option<&Study>, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    if !a.reply.say.is_empty() {
        ui.label(RichText::new(&a.reply.say).size(13.0).color(t.text));
        ui.add_space(8.0);
    }
    if !a.reply.questions.is_empty() {
        questions(a, ui, cx);
        return;
    }
    let lined = study.and_then(|s| s.lined_up());
    if !a.reply.changes.is_empty() {
        suggestions(a, study, lined.is_some(), ui, cx);
    }
    if !a.reply.dropped.is_empty() {
        ui.add_space(6.0);
        note(ui, t, &tlf!("Left out, because it did not fit this film: {changes}.", changes = a.reply.dropped.join(", ")));
    }
    if let Some(study) = study {
        ui.add_space(6.0);
        let m = study.material();
        let sent = tlf!(
            "Sent: {words} spoken words and {stills} still pictures. Your video and sound stay on {here}.",
            words = m.words(),
            stills = m.stills.len(),
            here = HERE
        );
        note(ui, t, &sent);
    }
}

fn questions(a: &mut Answer, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    card(ui, t, |ui| {
        ui.label(RichText::new(tl!("A few questions first")).font(Tokens::semibold(13.5)).color(t.text));
        for (n, (q, pick)) in a.reply.questions.iter().zip(&mut a.picks).enumerate() {
            heading(ui, t, &q.question);
            ui.add_enabled_ui(!cx.busy, |ui| {
                for (i, option) in q.options.iter().enumerate() {
                    let r = ui.radio(pick == option, option);
                    cx.seen(ui, &format!("option.{n}.{i}"), &r, option);
                    if r.clicked() {
                        pick.clone_from(option);
                    }
                }
                let r = ui.add(egui::TextEdit::singleline(pick).hint_text(tl!("Or type your own answer")).desired_width(f32::INFINITY).char_limit(500));
                let r = crate::widgets::accessible_name(r, &q.question);
                cx.seen(ui, &format!("own.{n}"), &r, &q.question);
            });
        }
        ui.add_space(4.0);
        note(ui, t, tl!("Leave one empty to let it decide."));
        ui.add_space(6.0);
        let r = main(ui, t, tl!("Go on"), !cx.busy);
        cx.seen(ui, "answer", &r, "Go on");
        if r.clicked() {
            cx.action = Some(Action::Answer);
        }
    });
}

/// The title and detail of what was done before anything was proposed.
fn lined_text(study: Option<&Study>) -> Option<(String, String)> {
    let l = study?.lined_up()?;
    let n = l.cameras.len();
    let why = match &l.sound_of {
        Some(name) => tlf!("Matched by their sound. The speech is taken from {name}.", name = super::plain(name)),
        None => tl!("Matched by their sound").to_owned(),
    };
    Some(match (l.built, n) {
        (true, 0) => (tl!("Put your videos on the timeline").to_owned(), tl!("One after another").to_owned()),
        (true, _) => (tlf!("Put {n} cameras on the timeline, lined up", n = n), why),
        (false, _) => (tlf!("Line up {n} cameras", n = n), why),
    })
}

fn suggestions(a: &mut Answer, study: Option<&Study>, lined: bool, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let film = study.map_or(0.0, |s| s.material().seconds);
    let open = matches!(a.shown, Shown::Suggested) && !cx.busy;
    card(ui, t, |ui| {
        let title = match a.shown {
            Shown::Suggested => tl!("Here is what I would change").to_owned(),
            Shown::Preview { .. } => tl!("This is a preview").to_owned(),
            Shown::Applied => super::applied(a.count),
        };
        ui.label(RichText::new(title).font(Tokens::semibold(13.5)).color(t.text));
        note(
            ui,
            t,
            match a.shown {
                Shown::Suggested => tl!("Untick anything you don't want. Click a time to watch it."),
                Shown::Preview { .. } => tl!("The changes are in the film for you to watch. Keep them, or put the film back as it was."),
                Shown::Applied => tl!("One Undo takes them all out again."),
            },
        );
        ui.add_space(6.0);
        if let Some((title, why)) = lined_text(study) {
            let mut on = true;
            row(ui, &Line { id: "row.lined".into(), icon: Icon::Camera, title: &title, why: &why, at: None, can: false }, &mut on, cx);
        }
        for (n, (c, r)) in a.reply.changes.iter().zip(&mut a.rows).enumerate() {
            let why = match (&r.failed, &c.edit) {
                (Some(e), _) => tlf!("This one cannot be made: {why}.", why = e.trim_end_matches('.')),
                (None, Edit::Angles(shots)) => tlf!("{why} ({n} shots)", why = c.why.trim_end_matches('.'), n = shots.len()),
                _ => c.why.clone(),
            };
            let can = open && r.failed.is_none();
            let at = c.edit.first(film);
            // once the film was cut, the times are no longer those of the film on show
            let time = matches!(a.shown, Shown::Suggested).then_some((at, n));
            let line = Line { id: format!("row.{n}"), icon: icon_of(&c.edit), title: &c.title, why: &why, at: time, can };
            if row(ui, &line, &mut r.ticked, cx) {
                cx.action = Some(Action::Go(at));
            }
        }
        ui.add_space(8.0);
        let count = a.rows.iter().filter(|r| r.ticked).count() + usize::from(lined);
        match a.shown {
            Shown::Suggested => {
                ui.horizontal(|ui| {
                    let label = if count == 1 { tl!("Apply 1 change").to_owned() } else { tlf!("Apply {n} changes", n = count) };
                    let can = open && cx.fits && count > 0;
                    let r = main(ui, t, &label, can);
                    cx.seen(ui, "apply", &r, &label);
                    if r.clicked() {
                        cx.action = Some(Action::Make { preview: false });
                    }
                    let r = button(ui, t, tl!("Preview"), can);
                    cx.seen(ui, "preview", &r, "Preview");
                    if r.clicked() {
                        cx.action = Some(Action::Make { preview: true });
                    }
                });
                ui.add_space(4.0);
                if cx.fits {
                    ui.label(RichText::new(tl!("Dashed on the timeline = suggested, not applied yet")).size(11.5).strong().color(t.suggested));
                } else if !cx.busy {
                    note(ui, t, tl!("You changed the film since. Ask again to get suggestions for the film as it is now."));
                }
            }
            Shown::Preview { .. } => {
                ui.horizontal(|ui| {
                    let r = main(ui, t, tl!("Keep it"), true);
                    cx.seen(ui, "keep", &r, "Keep it");
                    if r.clicked() {
                        cx.action = Some(Action::Keep);
                    }
                    let r = button(ui, t, tl!("Put it back"), true);
                    cx.seen(ui, "putBack", &r, "Put it back");
                    if r.clicked() {
                        cx.action = Some(Action::PutBack);
                    }
                });
            }
            Shown::Applied => {}
        }
    });
}

/// One line of the list.
struct Line<'a> {
    id: String,
    icon: Icon,
    title: &'a str,
    why: &'a str,
    /// The moment it changes, and its place in the list.
    at: Option<(f64, usize)>,
    can: bool,
}

/// One change. Answers whether its time was clicked.
fn row(ui: &mut egui::Ui, line: &Line<'_>, on: &mut bool, cx: &mut Cx<'_>) -> bool {
    let t = &cx.t.clone();
    let Line { id, icon, title, why, at, can } = line;
    let mut go = false;
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, t.field_border));
    ui.add_space(7.0);
    ui.horizontal_top(|ui| {
        let r = ui.add_enabled(*can, egui::Checkbox::without_text(on));
        let r = crate::widgets::accessible_name(r, *title);
        cx.seen(ui, id, &r, title);
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
        icons::paint(ui.painter(), rect, *icon, t.timecode);
        let w = (ui.available_width() - 52.0).max(60.0);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.label(RichText::new(*title).font(Tokens::semibold(13.0)).color(t.text));
            if !why.is_empty() {
                note(ui, t, why);
            }
        });
        if let Some((seconds, n)) = *at {
            let time = clock(seconds);
            let r = ui.link(RichText::new(&time).size(12.5).color(t.timecode)).on_hover_text(tl!("Go to this moment"));
            let name = tlf!("Go to {time}: {title}", time = time, title = title);
            cx.seen(ui, &format!("time.{n}"), &r, &name);
            go = r.clicked();
        }
    });
    ui.add_space(5.0);
    go
}

/// Each camera, with its name.
fn cameras_row(faces: &[(String, egui::TextureHandle)], ui: &mut egui::Ui, t: &Tokens) {
    let gap = 6.0;
    let n = faces.len().clamp(1, 4) as f32;
    let w = ((ui.available_width() - gap * (n - 1.0)) / n - 0.5).floor().min(130.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for (name, face) in faces {
            let size = face.size_vec2();
            let (r, resp) = ui.allocate_exact_size(vec2(w, (w * size.y / size.x.max(1.0)).min(w)), egui::Sense::hover());
            egui::Image::new((face.id(), r.size())).corner_radius(5.0).paint_at(ui, r);
            let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), Tokens::semibold(11.0), Color32::WHITE);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w - 16.0);
            let galley = ui.painter().layout_job(job);
            let at = r.min + vec2(7.0, 5.0);
            ui.painter().rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 2.0)), 3.0, Color32::from_black_alpha(200));
            ui.painter().galley(at, galley, Color32::WHITE);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
            resp.on_hover_text(name);
        }
    });
    let _ = t;
    ui.add_space(10.0);
}

/// Read a small picture of each camera once, from the stills taken of it.
fn faces(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let d = &mut app.ui.assistant;
    let Some(study) = d.study.clone() else { return };
    let m = study.material();
    if !d.faces.is_empty() || m.clips.iter().filter(|c| c.what == What::Camera).count() < 2 {
        return;
    }
    let mut stills: BTreeMap<&str, Vec<&[u8]>> = BTreeMap::new();
    for s in &m.stills {
        stills.entry(&s.clip).or_default().push(&s.jpeg);
    }
    for c in m.clips.iter().filter(|c| c.what == What::Camera) {
        let Some(jpeg) = stills.get(c.id.as_str()).and_then(|s| s.get(s.len() / 2)) else { continue };
        let Ok(image) = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg) else { continue };
        let image = image.to_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw());
        d.faces.push((super::plain(&c.name).to_owned(), ctx.load_texture(format!("assistant-{}", c.id), pixels, egui::TextureOptions::LINEAR)));
    }
}

fn composer(d: &mut AssistantUi, ui: &mut egui::Ui, cameras: bool, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    // a preview is kept or put back before anything else is asked
    let preview = matches!(&d.now, Some(Now { stage: Stage::Answer(a), .. }) if matches!(a.shown, Shown::Preview { .. }));
    let waiting = matches!(&d.now, Some(Now { stage: Stage::Confirm { .. } | Stage::Model(_), .. }));
    ui.add_enabled_ui(d.work.is_none() && !preview && !waiting, |ui| {
        if d.draft.is_empty() {
            let ideas = [tl!("Cut the pauses"), tl!("Make a 30-second clip"), tl!("Add captions"), tl!("Cut to whoever is speaking")];
            ui.horizontal_wrapped(|ui| {
                for (n, idea) in ideas.into_iter().enumerate().filter(|(n, _)| *n < 3 || cameras) {
                    let r = ui.add(egui::Button::new(RichText::new(idea).size(12.0).color(t.text)).corner_radius(12.0).stroke(Stroke::new(1.0, t.text_dim)));
                    cx.seen(ui, &format!("suggest.{n}"), &r, idea);
                    if r.clicked() {
                        d.draft = idea.to_owned();
                    }
                }
            });
            ui.add_space(6.0);
        }
        let hint = tl!("Say what to change…");
        // Return sends, Shift+Return starts a new line
        let line = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter);
        let edit = egui::TextEdit::multiline(&mut d.draft).hint_text(hint).desired_width(f32::INFINITY).desired_rows(2).char_limit(4000).return_key(line);
        let r = ui.add(edit);
        let r = crate::widgets::accessible_name(r, hint);
        cx.seen(ui, "text", &r, hint);
        if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none()) {
            cx.action = Some(Action::Ask);
        }
        ui.add_space(6.0);
        let r = main(ui, t, tl!("Ask"), true);
        cx.seen(ui, "ask", &r, "Ask");
        if r.clicked() {
            cx.action = Some(Action::Ask);
        }
    });
    let text = if preview { tl!("Keep the preview or put it back first.") } else { tl!("You see what is sent, and what it costs, before it goes.") };
    note(ui, t, text);
}

fn key_field(typed: &mut String, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 130.0).max(90.0);
        let edit = egui::TextEdit::singleline(typed).password(true).hint_text(tl!("Paste the key")).desired_width(w);
        let r = crate::widgets::accessible_name(ui.add(edit), tl!("Claude key"));
        cx.seen(ui, "key", &r, "Claude key");
        let r = ui.add_enabled(!typed.trim().is_empty(), egui::Button::new(tl!("Save")));
        cx.seen(ui, "key.save", &r, "Save");
        if r.clicked() {
            cx.action = Some(Action::SaveKey);
        }
        let r = ui.link(tl!("Get a key"));
        cx.seen(ui, "key.get", &r, "Get a key");
        if r.clicked() {
            cx.action = Some(Action::GetKey);
        }
    });
}

fn key_section(d: &mut AssistantUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    ui.add_space(12.0);
    if d.work.is_none() && !(d.past.is_empty() && d.now.is_none()) {
        let r = button(ui, t, tl!("Start a new conversation"), true);
        cx.seen(ui, "new", &r, "Start a new conversation");
        if r.clicked() {
            cx.action = Some(Action::New);
        }
        ui.add_space(6.0);
    }
    // already on show in the card
    if matches!(&d.now, Some(Now { stage: Stage::Key, .. })) {
        return;
    }
    let (r, open) = crate::widgets::section_header(ui, egui::Id::unique("assistant-keys"), tl!("Claude key"), d.keys_open, t, true);
    cx.seen(ui, "keys", &r, "Claude key");
    d.keys_open = open;
    if open {
        note(ui, t, tl!("Your own Claude account. The key is kept in this computer's keychain. Saving a new one replaces it."));
        ui.add_space(4.0);
        key_field(&mut d.typed_key, ui, cx);
        let r = ui.button(tl!("Remove the saved key"));
        cx.seen(ui, "key.remove", &r, "Remove the saved key");
        if r.clicked() {
            cx.action = Some(Action::RemoveKey);
        }
    }
}

fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Ask => {
            let text = app.ui.assistant.draft.clone();
            super::ask(app, ctx, &text);
        }
        Action::Answer => {
            let Some(text) = app.ui.assistant.answer().map(|a| super::answers(a)) else { return };
            super::ask(app, ctx, &text);
        }
        Action::Stop => super::stop(app),
        Action::Send => super::send(app, ctx),
        Action::Back => {
            app.ui.assistant.message = None;
            super::give_back(app);
        }
        Action::Download => super::begin(app, ctx, Doing::Download, false, |r| {
            filmcraft_engine::assistant::download_ears(&mut |part| r.step(Doing::Download, part)).map_err(|e| e.to_string())?;
            Ok(super::Outcome::Downloaded)
        }),
        Action::Deaf => {
            app.ui.assistant.deaf = true;
            super::look(app, ctx);
        }
        Action::Go(seconds) => app.session.set_playhead(Tick::from_seconds_f64(seconds)),
        Action::Make { preview } => super::make(app, ctx, preview),
        Action::Keep => {
            if let Some(a) = app.ui.assistant.answer() {
                a.shown = Shown::Applied;
            }
        }
        Action::PutBack => super::put_back(app),
        Action::New => app.ui.assistant.clear(true),
        Action::SaveKey => {
            let key = Secret::new(std::mem::take(&mut app.ui.assistant.typed_key));
            match keys::store(&key) {
                Ok(()) => {
                    app.ui.assistant.say(true, tl!("Claude key saved in the keychain."));
                    if matches!(app.ui.assistant.now, Some(Now { stage: Stage::Key, .. })) {
                        super::look(app, ctx);
                    }
                }
                Err(e) => app.ui.assistant.say(false, format!("The key could not be saved: {e}")),
            }
        }
        Action::RemoveKey => match keys::remove() {
            Ok(()) => app.ui.assistant.say(true, tl!("Claude key removed.")),
            Err(e) => app.ui.assistant.say(false, format!("The key could not be removed: {e}")),
        },
        Action::GetKey => crate::links::open(app, ctx, super::KEYS_PAGE),
    }
    ctx.request_repaint();
}
