//! Drawing the chat.

use std::collections::BTreeMap;
use std::time::Duration;

use egui::{Align, Color32, Frame, Rect, RichText, Stroke, pos2, vec2};
use filmcraft_assistant::{Edit, Ground, Making, Question, Secret, What, Wish, keys};
use filmcraft_engine::assistant::{Step, Study};
use filmcraft_time::Tick;

use super::{Answer, AssistantUi, Doing, Now, Offer, Shown, Stage, board, export, project, skills};
use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::panels::explainer;
use crate::panels::generate::{self, GenerateUi, button, card, clock, heading, main_button, message, note};
use crate::theme::Tokens;

const PAD: f32 = 14.0;
/// The words the speech is kept in: what the computer is called.
const HERE: &str = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };

enum Action {
    Ask,
    Stop,
    Send,
    Back,
    Explain,
    Download,
    Deaf,
    Go(f64),
    Make { preview: bool },
    Keep,
    PutBack,
    Answer,
    MakeOffers,
    New,
    LookForKeys,
    SaveKey,
    RemoveKey,
    GetKey,
}

/// What the parts of the panel share: colours, the control register, and what was clicked.
pub(super) struct Cx<'a> {
    pub(super) t: Tokens,
    action: Option<Action>,
    pub(super) board: Option<board::Action>,
    pub(super) skill: Option<skills::Action>,
    pub(super) export: Option<export::Action>,
    pub(super) project: Option<filmcraft_assistant::ProjectAsk>,
    /// The suggestions are about the film as it is.
    fits: bool,
    pub(super) busy: bool,
    /// The same for what makes new things.
    pub(super) make: generate::Cx<'a>,
    /// The Storyboard page is on show.
    pub(super) page: bool,
    /// The project has a storyboard.
    story: bool,
}

impl Cx<'_> {
    /// Registers a control for automation, cut to the part in view.
    pub(super) fn seen(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str) {
        self.make.auto.add(&format!("assistant.{id}"), r.rect.intersect(ui.clip_rect()), label);
    }
}

fn icon_of(edit: &Edit) -> Icon {
    match edit {
        Edit::Angles(_) => Icon::Camera,
        Edit::SpeechFrom(_) => Icon::Mic,
        Edit::Remove(_) => Icon::Razor,
        Edit::Title { .. } | Edit::ChangeTitle { .. } => Icon::Type,
        Edit::MovingWords { ground: Ground::Film, .. } => Icon::Captions,
        Edit::MovingWords { .. } => Icon::Type,
        Edit::Captions(_) => Icon::Captions,
        Edit::Zoom { .. } => Icon::ZoomIn,
        Edit::Speed { .. } => Icon::Stopwatch,
        Edit::Look { .. } => Icon::Palette,
        Edit::Shape { .. } => Icon::Rectangle,
        Edit::Move { .. } => Icon::Slide,
        Edit::TakeOut { .. } => Icon::Trash,
        Edit::AddSound { .. } => Icon::Music,
        Edit::AddPicture { .. } => Icon::Image,
        Edit::EffectSound { .. } => Icon::Audio,
        Edit::MusicUnder { .. } | Edit::Volume { .. } => Icon::Speaker,
        Edit::Fade { .. } => Icon::Adjust,
        Edit::Dissolve { .. } => Icon::Nest,
    }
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
    let held = super::holds(app);
    let shots = generate::making::faces(app, ui.ctx());
    let film = generate::Film::of(app);
    let cameras = app.session.active_sequence().is_some_and(|q| q.video_tracks.iter().filter(|t| !t.items.is_empty()).count() > 1);
    let page = explainer::on_page(app);
    let summary = explainer::summary(app);
    let voices = summary.as_ref().filter(|s| page && !s.making).map(|_| board::voices(app)).unwrap_or_default();
    let file = export::offer(app, fits);
    let own = project::offer(app, fits);
    let d = &mut app.ui.assistant;
    let g = &mut app.ui.generate;
    let e = &mut app.ui.explainer;
    let mut cx = Cx {
        t,
        action: None,
        board: None,
        skill: None,
        export: None,
        project: None,
        page,
        story: summary.is_some(),
        fits,
        busy: d.work.is_some(),
        make: generate::Cx { t, auto: &mut app.auto, film, action: None },
    };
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
        conversation(d, g, &shots, held, (file.as_ref(), own.as_ref()), ui, &mut cx);
        // Claude's questions come first
        let asking = matches!(&d.now, Some(Now { stage: Stage::Board(b), .. }) if !b.questions.is_empty());
        if let Some(s) = summary.as_ref().filter(|_| !asking) {
            board::card(s, &voices, e, g, ui, &mut cx);
        }
        generate::making_part(g, ui, &mut cx.make);
        generate::unfetched(g, ui, &mut cx.make);
        if let Some(m) = g.message.as_ref().filter(|_| !g.form) {
            message(ui, &t, m);
        }
        key_section(d, g, ui, &mut cx);
        ui.add_space(6.0);
    });

    ui.painter().hline(rect.x_range(), line - 7.0, Stroke::new(1.0, t.field_border));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(body.min.x, line), body.max)).id_salt("assistant-foot"));
    let drawn = egui::ScrollArea::vertical().id_salt("assistant-foot-scroll").auto_shrink([false, true]).max_height(foot).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        clear_outlines(ui, &t);
        composer(d, g, ui, cameras, &mut cx);
    });
    let wanted = drawn.content_size.y.ceil() + 2.0;
    if (wanted - ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(0.0)).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(foot_id, wanted));
        ui.ctx().request_repaint();
    }
    let (action, make, board, skill, export, own) = (cx.action, cx.make.action, cx.board, cx.skill, cx.export, cx.project);
    if let Some(skill) = skill {
        skills::act(app, ui.ctx(), skill);
    }
    if let Some(export) = export {
        export::act(app, ui.ctx(), export);
    }
    if let Some(own) = own {
        project::act(app, ui.ctx(), own);
    }
    if let Some(board) = board {
        board::act(app, ui.ctx(), board);
    }
    if let Some(action) = make {
        generate::act(app, ui.ctx(), action);
    }
    if let Some(action) = action {
        act(app, ui.ctx(), action);
    }
}

fn conversation(
    d: &mut AssistantUi,
    g: &mut GenerateUi,
    shots: &generate::making::Faces,
    held: bool,
    (file, own): (Option<&export::Offer>, Option<&project::Offer>),
    ui: &mut egui::Ui,
    cx: &mut Cx<'_>,
) {
    let t = &cx.t.clone();
    if !d.faces.is_empty() {
        cameras_row(&d.faces, ui, t);
    }
    if d.past.is_empty() && d.now.is_none() {
        let title = if cx.page { tl!("What should it explain?") } else { tl!("What should change in this film?") };
        ui.label(RichText::new(title).font(Tokens::semibold(15.0)).color(t.text));
        ui.add_space(4.0);
        let about = if cx.page {
            tl!("A question, a topic or a website. Say how long it should be and who it is for, if that matters.")
        } else {
            tl!(
                "It can cut, line up cameras, follow whoever is speaking, colour, zoom, change the speed and the shape, add titles, captions, moving words, music and fades, and make new shots and voices. Then it saves the film in the format you want. It can also start a new project and save the one you are in. You choose what goes in."
            )
        };
        note(ui, t, about);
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
    let since = d.now.as_ref().map_or(u64::MAX, |n| n.id);
    generate::making::cards(g, shots, held, |m| m.id < since, ui, &mut cx.make);
    let study = d.study.clone();
    let work = d.work.as_ref().map(|w| w.at());
    if let Some(now) = &mut d.now {
        let top = ui.cursor().min;
        bubble(ui, t, &now.asked);
        if std::mem::take(&mut d.scroll) {
            ui.scroll_to_rect(Rect::from_min_size(top, vec2(1.0, ui.clip_rect().height())), Some(Align::Min));
        }
        let board = now.board;
        stage(now, board, &mut d.typed_key, study.as_deref(), work, ui, cx);
        if let (Stage::Answer(a), None) = (&mut now.stage, work)
            && !a.reply.make.is_empty()
        {
            offers(a, g, ui, cx);
        }
        if let Some(file) = file {
            export::show(file, ui, cx);
        }
        if let Some(own) = own {
            project::show(own, ui, cx);
        }
        generate::making::cards(g, shots, held, |m| m.id > since, ui, &mut cx.make);
    }
    if let Some(m) = &d.message {
        message(ui, t, m);
    }
}

fn stage(now: &mut Now, board: bool, typed: &mut String, study: Option<&Study>, work: Option<(Doing, f64)>, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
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
                let r = main_button(ui, t, tl!("Download"), true);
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
            let what = if board {
                tlf!("Your {words} words, and the storyboard if there is one. Nothing from your film.", words = *words)
            } else {
                tlf!("{words} spoken words and {stills} still pictures, with the names of your clips.", words = *words, stills = *stills)
            };
            ui.label(RichText::new(what).size(13.0).color(t.text));
            if let Some(s) = &now.skill {
                ui.label(RichText::new(tlf!("The words of the skill {name}.", name = s.skill.name)).size(13.0).color(t.text));
            }
            ui.label(RichText::new(tlf!("About ${cost} on your Claude account.", cost = format!("{:.2}", dollars.max(0.01)))).size(13.0).color(t.text));
            if let Some(why) = study.filter(|_| !board).and_then(|s| s.material().no_words.as_ref()) {
                note(ui, t, &tlf!("The words are missing: {why}.", why = why));
            }
            ui.add_space(4.0);
            note(ui, t, &tlf!("Your video and sound stay on {here}. Claude keeps what is sent for up to 30 days.", here = HERE));
            note(ui, t, tl!("You are asked this once. After that, requests go to Claude straight away."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let r = main_button(ui, t, tl!("Send"), true);
                cx.seen(ui, "send", &r, "Send");
                if r.clicked() {
                    cx.action = Some(Action::Send);
                }
                back(ui, cx);
            });
        }),
        Stage::Answer(a) => {
            if let Some(s) = &now.skill {
                note(ui, t, &tlf!("Followed the skill {name}", name = s.skill.name));
                ui.add_space(4.0);
            }
            answer(a, study, ui, cx);
        }
        Stage::Board(b) => {
            if !b.say.is_empty() {
                ui.label(RichText::new(&b.say).size(13.0).color(t.text));
                ui.add_space(8.0);
            }
            if !b.questions.is_empty() {
                questions(&b.questions, &mut b.picks, ui, cx);
            }
        }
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
        Doing::Write => (tl!("Writing down how this film was edited"), false),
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
        questions(&a.reply.questions, &mut a.picks, ui, cx);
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
            "Sent: {words} spoken words and {stills} still pictures, about ${cost}. Your video and sound stay on {here}.",
            cost = format!("{:.2}", a.dollars.max(0.01)),
            words = m.words(),
            stills = m.stills.len(),
            here = HERE
        );
        note(ui, t, &sent);
        if let Some(why) = m.no_words.as_ref() {
            note(ui, t, &tlf!("The words are missing: {why}.", why = why));
        }
    }
}

fn questions(asked: &[Question], picks: &mut [String], ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    card(ui, t, |ui| {
        ui.label(RichText::new(tl!("A few questions first")).font(Tokens::semibold(13.5)).color(t.text));
        for (n, (q, pick)) in asked.iter().zip(picks).enumerate() {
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
        let r = main_button(ui, t, tl!("Go on"), !cx.busy);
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
        if !matches!(a.shown, Shown::Applied) {
            ui.add_space(8.0);
        }
        let count = a.rows.iter().filter(|r| r.ticked).count() + usize::from(lined);
        match a.shown {
            Shown::Suggested => {
                ui.horizontal(|ui| {
                    let label = if count == 1 { tl!("Apply 1 change").to_owned() } else { tlf!("Apply {n} changes", n = count) };
                    let can = open && cx.fits && count > 0;
                    let r = main_button(ui, t, &label, can);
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
                    let r = main_button(ui, t, tl!("Keep it"), true);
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
            Shown::Applied => {
                ui.add_space(8.0);
                let r =
                    button(ui, t, tl!("Save as a skill"), !cx.busy).on_hover_text(tl!("Claude writes down how you edited this film, to use on the next one."));
                cx.seen(ui, "skill.write", &r, "Save as a skill");
                if r.clicked() {
                    cx.skill = Some(skills::Action::Write);
                }
            }
        }
    });
}

/// What the answer offers to make. Each costs money, so it is a list of its own with its own button.
fn offers(a: &mut Answer, g: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let left = a.offers.iter().filter(|o| !o.sent).count();
    if left == 0 {
        return;
    }
    ui.add_space(8.0);
    card(ui, t, |ui| {
        ui.label(RichText::new(tl!("New things to make")).font(Tokens::semibold(13.5)).color(t.text));
        note(ui, t, tl!("These use your own accounts. Untick what you don't want."));
        ui.add_space(6.0);
        let mut total = generate::Total::default();
        for (n, (w, o)) in a.reply.make.iter_mut().zip(&mut a.offers).enumerate().filter(|(_, (_, o))| !o.sent) {
            let request = generate::making::wished(g, w, &cx.make.film);
            if o.ticked {
                total.add(&request);
            }
            offer(n, w, o, &request, ui, cx);
            // a voice has to be chosen before it can be made
            let voiceless = w.kind == Making::Voice && g.voice_id.is_empty() && o.ticked;
            if o.open || voiceless {
                ui.indent(("offer", n), |ui| {
                    if o.open {
                        offer_fields(n, w, ui, cx);
                    }
                    if w.kind == Making::Voice {
                        generate::voice_field(g, ui, &mut cx.make);
                    }
                    ui.add_space(6.0);
                });
            }
        }
        ui.add_space(8.0);
        let count = a.offers.iter().filter(|o| o.ticked && !o.sent).count();
        let label = if count == 1 { tl!("Make 1 thing").to_owned() } else { tlf!("Make {n} things", n = count) };
        let r = main_button(ui, t, &label, count > 0);
        cx.seen(ui, "makeAll", &r, &label);
        if r.clicked() {
            cx.action = Some(Action::MakeOffers);
        }
        ui.add_space(4.0);
        if count > 0 {
            note(ui, t, &total.text());
        }
        note(ui, t, tl!("Only the words you see under Change are sent. Each one goes on a track of its own."));
    });
}

/// One thing to make: what it is, where it goes, who makes it and what it costs.
fn offer(n: usize, w: &Wish, o: &mut Offer, request: &filmcraft_generate::Request, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let (at, service) = (clock(w.at), request.provider().label());
    let what = if w.kind == Making::Voice {
        tlf!("At {at}, sent to {service}", at = at, service = service)
    } else {
        tlf!("{seconds} seconds at {at}, sent to {service}", seconds = (w.seconds * 10.0).round() / 10.0, at = at, service = service)
    };
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, t.field_border));
    ui.add_space(7.0);
    ui.horizontal_top(|ui| {
        let r = crate::widgets::accessible_name(ui.add(egui::Checkbox::without_text(&mut o.ticked)), &w.title);
        cx.seen(ui, &format!("wish.{n}"), &r, &w.title);
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
        icons::paint(ui.painter(), rect, generate::making::kind_of(w.kind).icon(), t.timecode);
        let width = (ui.available_width() - 84.0).max(60.0);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.label(RichText::new(&w.title).font(Tokens::semibold(13.0)).color(t.text));
            note(ui, t, &what);
            let label = if o.open { tl!("Done") } else { tl!("Change") };
            let r = ui.link(RichText::new(label).size(12.5).color(t.timecode));
            cx.seen(ui, &format!("change.{n}"), &r, &format!("{label}: {}", w.title));
            if r.clicked() {
                o.open = !o.open;
            }
        });
        ui.label(RichText::new(generate::short_price(request.price())).size(12.5).color(t.text));
    });
    ui.add_space(5.0);
}

fn offer_fields(n: usize, w: &mut Wish, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let title = match w.kind {
        Making::Shot => tl!("Describe the shot"),
        Making::Music => tl!("Describe the music"),
        Making::Sound => tl!("Describe the sound"),
        Making::Voice => tl!("What the voice says"),
    };
    heading(ui, t, title);
    let edit = egui::TextEdit::multiline(&mut w.words).desired_width(f32::INFINITY).desired_rows(3).char_limit(2400);
    let r = crate::widgets::accessible_name(ui.add(edit), title);
    cx.seen(ui, &format!("words.{n}"), &r, title);
    if w.kind == Making::Voice {
        return;
    }
    heading(ui, t, tl!("Length"));
    let r = if w.kind == Making::Shot {
        ui.horizontal(|ui| {
            ui.radio_value(&mut w.seconds, 5.0, tl!("5 seconds"));
            ui.radio_value(&mut w.seconds, 10.0, tl!("10 seconds"))
        })
        .inner
    } else {
        let (range, step) = if w.kind == Making::Music { (10.0..=360.0, 1.0) } else { (0.5..=30.0, 0.1) };
        ui.add(crate::widgets::number_drag(&mut w.seconds).range(range).speed(step).max_decimals(1).suffix(" s"))
    };
    cx.seen(ui, &format!("length.{n}"), &r, "Length");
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

fn composer(d: &mut AssistantUi, g: &mut GenerateUi, ui: &mut egui::Ui, cameras: bool, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    // a preview is kept or put back before anything else is asked
    let preview = matches!(&d.now, Some(Now { stage: Stage::Answer(a), .. }) if matches!(a.shown, Shown::Preview { .. }));
    let waiting = matches!(&d.now, Some(Now { stage: Stage::Confirm { .. } | Stage::Model(_), .. }));
    let free = d.work.is_none() && !preview && !waiting;
    let skill = d.skill.as_ref().filter(|_| !cx.page);
    ui.add_enabled_ui(free, |ui| {
        if let Some(skill) = skill {
            skills::chosen(skill, ui, cx);
        }
        if d.draft.is_empty() && skill.is_none() {
            let ideas = if cx.page {
                if cx.story {
                    [tl!("Make it shorter"), tl!("Use simpler words"), tl!("Start with a stronger question"), "", ""]
                } else {
                    [tl!("Why is the sky blue?"), tl!("How does a loan work?"), tl!("Show how to use a website"), "", ""]
                }
            } else {
                [tl!("Cut the pauses"), tl!("Add captions"), tl!("Add soft music"), tl!("Warm up the colours"), tl!("Cut to whoever is speaking")]
            };
            ui.horizontal_wrapped(|ui| {
                if !cx.page {
                    let r = skills::chip(ui, t, tl!("Skills")).on_hover_text(tl!("Notes on how you like a kind of film edited"));
                    cx.seen(ui, "skills", &r, "Skills");
                    if r.clicked() {
                        cx.skill = Some(skills::Action::Page);
                    }
                    let idea = tl!("Explain something");
                    let r = skills::chip(ui, t, idea);
                    cx.seen(ui, "explain", &r, idea);
                    if r.clicked() {
                        cx.action = Some(Action::Explain);
                    }
                }
                for (n, idea) in ideas.into_iter().enumerate().filter(|(n, idea)| !idea.is_empty() && (*n < 4 || cameras)) {
                    let r = skills::chip(ui, t, idea);
                    cx.seen(ui, &format!("suggest.{n}"), &r, idea);
                    if r.clicked() {
                        d.draft = idea.to_owned();
                    }
                }
            });
            ui.add_space(6.0);
        }
        let hint = match (cx.page, skill) {
            (true, _) => tl!("Say what to explain, or what to change…"),
            (false, Some(_)) => tl!("Press Ask, or add what else you want…"),
            (false, None) => tl!("Say what to change or make…"),
        };
        // Return sends, Shift+Return starts a new line. The box has an id of its own, so that it keeps
        // the cursor when the ideas above it go at the first letter
        let line = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter);
        let edit = egui::TextEdit::multiline(&mut d.draft)
            .id(egui::Id::unique("assistant-draft"))
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .desired_rows(2)
            .char_limit(4000)
            .return_key(line);
        let r = ui.add(edit);
        let r = crate::widgets::accessible_name(r, hint);
        cx.seen(ui, "text", &r, hint);
        if r.has_focus()
            && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift)))
        {
            cx.action = Some(Action::Ask);
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let r = main_button(ui, t, tl!("Ask"), free);
        cx.seen(ui, "ask", &r, "Ask");
        if r.clicked() {
            cx.action = Some(Action::Ask);
        }
        let r = button(ui, t, tl!("Make…"), true).on_hover_text(tl!("Make a shot, music, a sound or a voice yourself. No Claude key needed."));
        cx.seen(ui, "make", &r, "Make…");
        if r.clicked() {
            g.toggle_menu();
        }
    });
    let text = if preview { tl!("Keep the preview or put it back first.") } else { tl!("Enter sends it. Shift+Enter starts a new line.") };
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

fn key_section(d: &mut AssistantUi, g: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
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
    let top = ui.cursor().min;
    let (r, open) = crate::widgets::section_header(ui, egui::Id::unique("assistant-keys"), tl!("Keys"), g.keys_open, t, true);
    cx.seen(ui, "keys", &r, "Keys");
    if open && (!g.keys_open || d.saved.is_none()) {
        cx.action = Some(Action::LookForKeys);
    }
    let opened = open && !g.keys_open;
    g.keys_open = open;
    if open {
        note(ui, t, tl!("Your own accounts. Keys are kept in this computer's keychain and go only to the service they belong to."));
        heading(ui, t, "Claude");
        note(ui, t, tl!("Understands what you ask"));
        if d.saved == Some(true) {
            ui.horizontal(|ui| {
                ui.label(tl!("Key saved"));
                let r = ui.button(tl!("Remove"));
                cx.seen(ui, "key.remove", &r, "Remove");
                if r.clicked() {
                    cx.action = Some(Action::RemoveKey);
                }
            });
        } else if !matches!(&d.now, Some(Now { stage: Stage::Key, .. })) {
            // otherwise it is on show in the card
            key_field(&mut d.typed_key, ui, cx);
        }
        generate::key_rows(g, ui, &mut cx.make);
        // the section is at the end of the page: bring what was opened into view, and again once
        // it says which keys are saved
        if opened || std::mem::take(&mut d.show_keys) {
            ui.scroll_to_rect(Rect::from_min_max(top, egui::pos2(top.x + 1.0, ui.cursor().min.y)), Some(Align::Min));
            ui.ctx().request_repaint();
        }
        d.show_keys = opened;
    }
}

/// Look which services have a key. Only a click leads here.
fn look_for_keys(app: &mut FilmcraftApp) {
    generate::open_keys(app);
    app.ui.assistant.saved = Some(app.ui.assistant.talk.is_none() && matches!(keys::read(), Ok(Some(_))));
}

fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Ask => {
            let text = app.ui.assistant.draft.clone();
            super::ask(app, ctx, &text);
        }
        Action::Answer => {
            let Some(text) = app.ui.assistant.now.as_ref().and_then(super::answers) else { return };
            super::ask(app, ctx, &text);
        }
        Action::Stop => super::stop(app),
        Action::Send => {
            super::agree(app, true);
            super::send(app, ctx);
        }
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
        Action::Explain => explainer::open_page(app),
        Action::Go(seconds) => app.session.set_playhead(Tick::from_seconds_f64(seconds)),
        Action::Make { preview } => super::make(app, ctx, preview),
        Action::Keep => {
            if let Some(a) = app.ui.assistant.answer() {
                a.shown = Shown::Applied;
            }
            super::settled(app);
        }
        Action::PutBack => super::put_back(app),
        Action::MakeOffers => super::make_offers(app, ctx),
        Action::LookForKeys => look_for_keys(app),
        Action::New => {
            app.ui.assistant.clear(true);
            app.ui.generate.put_away();
        }
        Action::SaveKey => {
            let key = Secret::new(std::mem::take(&mut app.ui.assistant.typed_key));
            match keys::store(&key) {
                Ok(()) => {
                    app.ui.assistant.saved = Some(true);
                    app.ui.assistant.say(true, tl!("Claude key saved in the keychain."));
                    if matches!(app.ui.assistant.now, Some(Now { stage: Stage::Key, .. })) {
                        super::go_on(app, ctx);
                    }
                }
                Err(e) => app.ui.assistant.say(false, format!("The key could not be saved: {e}")),
            }
        }
        Action::RemoveKey => match keys::remove() {
            Ok(()) => {
                app.ui.assistant.saved = Some(false);
                super::agree(app, false);
                app.ui.assistant.say(true, tl!("Claude key removed."));
            }
            Err(e) => app.ui.assistant.say(false, format!("The key could not be removed: {e}")),
        },
        Action::GetKey => crate::links::open(app, ctx, super::KEYS_PAGE),
    }
    ctx.request_repaint();
}
