//! The chat while a storyboard is on show: what is typed is about the explainer, not the open film,
//! and only words are sent. The card below it says what making the film takes and starts it.

use egui::RichText;
use filmcraft_assistant::Question;
use filmcraft_assistant::explainer::{self as script, Drafted};
use filmcraft_engine::explainer as engine;

use super::{Doing, Now, Outcome, Stage};
use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::panels::explainer::{self, Reader, Summary};
use crate::panels::generate::{self, button, clock, main_button, message, note};
use crate::panels::tts;
use crate::theme::Tokens;

/// What came back for a storyboard.
#[derive(Clone, Debug)]
pub(super) struct Sketch {
    pub say: String,
    pub questions: Vec<Question>,
    pub picks: Vec<String>,
}

/// Everything asked for so far about this storyboard, with `text` last.
fn request(app: &FilmcraftApp, text: &str) -> String {
    let before = &app.ui.explainer.asked;
    if before.is_empty() { text.to_owned() } else { format!("{before}\n{text}") }
}

fn prompt(app: &FilmcraftApp, text: &str) -> filmcraft_assistant::Prompt {
    let story = engine::story(&app.session);
    let shape = story.as_ref().map(|s| s.shape).unwrap_or_default();
    let board = story.as_ref().map(|s| &s.board).filter(|b| !b.scenes.is_empty());
    script::board_prompt(board, &request(app, text), shape)
}

/// The first time, say what is sent and what it costs. After that, send it.
pub(super) fn go_on(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(text) = app.ui.assistant.now.as_ref().map(|n| n.asked.clone()) else { return };
    let words = text.split_whitespace().count();
    let dollars = script::board_dollars(&prompt(app, &text));
    super::stage(app, Stage::Confirm { words, stills: 0, dollars });
    if app.session.prefs.general.assistant_agreed {
        send(app, ctx);
    }
}

pub(super) fn send(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(text) = app.ui.assistant.now.as_ref().map(|n| n.asked.clone()) else { return };
    let key = match super::key(app) {
        Ok(Some(key)) => key,
        Ok(None) => return super::stage(app, Stage::Key),
        Err(e) => return app.ui.assistant.say(false, format!("The keychain could not be read: {e}")),
    };
    let prompt = prompt(app, &text);
    // a website is opened when the person named it, now or when it was asked for earlier
    let mut named = request(app, &text);
    if let Some(story) = engine::story(&app.session) {
        named = format!("{}\n{named}", story.asked);
        for scene in &story.board.scenes {
            if let script::Picture::Website { address } = &scene.picture {
                named = format!("{address}\n{named}");
            }
        }
    }
    let talk = super::talk(app);
    // until it answers, stopping gives the words back
    super::stage(app, Stage::Look);
    super::begin(app, ctx, Doing::Send, false, move |_| {
        let text = talk.send(&key, &prompt, &[]).map_err(|e| e.message().to_owned())?;
        script::read_board(&text, &named).map(Outcome::Drafted).map_err(|e| e.message().to_owned())
    });
}

pub(super) fn drafted(app: &mut FilmcraftApp, drafted: Drafted) {
    let Some(text) = app.ui.assistant.now.as_ref().map(|n| n.asked.clone()) else { return };
    let asked = request(app, &text);
    let Drafted { say, questions, board, shape } = drafted;
    match board {
        Some(board) => {
            app.ui.explainer.asked.clear();
            explainer::drafted(app, board, shape, &asked);
        }
        None => {
            let open: String = questions.iter().map(|q| format!("\n(You asked: {})", q.question)).collect();
            app.ui.explainer.asked = format!("{asked}{open}");
        }
    }
    let picks = vec![String::new(); questions.len()];
    super::stage(app, Stage::Board(Sketch { say, questions, picks }));
}

pub(super) enum Action {
    Make,
    Stop,
    Open,
    Voices,
    Hear(String),
}

/// What can read the words, looked up before the panel is drawn.
#[derive(Default)]
pub(super) struct Voices {
    /// The natural voices on this computer: id and name.
    own: Vec<(String, String)>,
    /// They can be had, but are not downloaded yet; how far the download is.
    missing: Option<Option<f32>>,
}

pub(super) fn voices(app: &FilmcraftApp) -> Voices {
    let natural = filmcraft_engine::narration::natural_voices_available();
    let dir = filmcraft_engine::transcript::models_dir();
    let all = if natural { filmcraft_tts::voices_in(dir.as_deref()) } else { Vec::new() };
    let own: Vec<_> = all.iter().filter(|v| v.engine == "neural" && v.installed).map(|v| (v.id.to_owned(), v.name.to_owned())).collect();
    Voices { missing: (natural && own.is_empty()).then(|| tts::downloading(app)), own }
}

/// One line of the card: what, a word about it, and what it costs.
fn line(ui: &mut egui::Ui, t: &Tokens, icon: Icon, what: &str, about: &str, cost: &str) {
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, egui::Stroke::new(1.0, t.field_border));
    ui.add_space(7.0);
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, icon, t.timecode);
        let w = (ui.available_width() - 70.0).max(80.0);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.label(RichText::new(what).font(Tokens::semibold(13.0)).color(t.text));
            note(ui, t, about);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| ui.label(RichText::new(cost).size(12.5).color(t.text)));
    });
    ui.add_space(5.0);
}

fn about(dollars: f64) -> String {
    tlf!("About ${cost}", cost = format!("{:.2}", dollars.max(0.01)))
}

/// The card with what making the film takes.
pub(super) fn card(
    s: &Summary,
    voices: &Voices,
    e: &mut explainer::ExplainerUi,
    g: &mut generate::GenerateUi,
    ui: &mut egui::Ui,
    cx: &mut super::view::Cx<'_>,
) {
    let t = &cx.t.clone();
    let page = cx.page;
    ui.add_space(8.0);
    generate::card(ui, t, |ui| {
        let length = clock(s.seconds);
        let title = match s.scenes {
            _ if s.making => tl!("Making your explainer").to_owned(),
            1 => tlf!("Storyboard: 1 scene, about {length}", length = length),
            n => tlf!("Storyboard: {n} scenes, about {length}", n = n, length = length),
        };
        ui.label(RichText::new(title).font(Tokens::semibold(13.5)).color(t.text));
        if s.making {
            note(ui, t, tl!("You can go on editing. It gets a sequence of its own when it is finished."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let r = button(ui, t, tl!("Stop"), true);
                cx.seen(ui, "board.stop", &r, "Stop");
                if r.clicked() {
                    cx.board = Some(Action::Stop);
                }
                open(page, ui, cx);
            });
            return;
        }
        note(ui, t, if page { tl!("Read it on the left and change what you like.") } else { tl!("It is kept with this project.") });
        ui.add_space(6.0);
        if !page {
            open(page, ui, cx);
            if let Some(m) = &e.message {
                message(ui, t, m);
            }
            return;
        }
        if s.animated > 0 {
            let what = if s.animated == 1 { tl!("1 animated scene").to_owned() } else { tlf!("{n} animated scenes", n = s.animated) };
            line(ui, t, Icon::Film, &what, tl!("Drawn on your Mac"), tl!("Free"));
            if s.dollars > 0.0 {
                line(ui, t, Icon::Chat, tl!("Claude writes the scenes"), tl!("The storyboard is sent. Your Claude account pays."), &about(s.dollars));
            } else {
                line(ui, t, Icon::Chat, tl!("The scenes are written"), tl!("Nothing is sent to Claude for them again."), tl!("Free"));
            }
        }
        if s.websites > 0 {
            let what = if s.websites == 1 { tl!("1 website scene").to_owned() } else { tlf!("{n} website scenes", n = s.websites) };
            if s.website_dollars > 0.0 {
                let how = tl!(
                    "Recorded on your Mac, in a window you can watch. Claude finds the way and is sent pictures of the pages. Or do it yourself, for free."
                );
                line(ui, t, Icon::Globe, &what, how, &about(s.website_dollars));
            } else {
                line(ui, t, Icon::Globe, &what, tl!("Recorded already"), tl!("Free"));
            }
        }
        let (about, cost) = match &e.reader {
            None => (tl!("Choose who reads the words"), String::new()),
            Some(Reader::ElevenLabs { .. }) => (tl!("The words go to ElevenLabs. Your account's credits pay."), String::new()),
            Some(Reader::Own { .. }) => (tl!("On your Mac, in English"), tl!("Free").to_owned()),
            Some(Reader::Silent) => (tl!("The words show as captions"), tl!("Free").to_owned()),
        };
        line(ui, t, Icon::Mic, tl!("Voice"), about, &cost);
        reader(voices, e, g, ui, cx);
        ui.add_space(10.0);
        let label = if s.again { tl!("Try again") } else { tl!("Make the video") };
        let r = main_button(ui, t, label, e.reader.is_some());
        cx.seen(ui, "board.make", &r, label);
        if r.clicked() {
            cx.board = Some(Action::Make);
        }
        if let Some(m) = &e.message {
            message(ui, t, m);
        }
    });
}

fn open(page: bool, ui: &mut egui::Ui, cx: &mut super::view::Cx<'_>) {
    if page {
        return;
    }
    let t = &cx.t.clone();
    let r = button(ui, t, tl!("Open the storyboard"), true);
    cx.seen(ui, "board.open", &r, "Open the storyboard");
    if r.clicked() {
        cx.board = Some(Action::Open);
    }
}

fn reader(voices: &Voices, e: &mut explainer::ExplainerUi, g: &mut generate::GenerateUi, ui: &mut egui::Ui, cx: &mut super::view::Cx<'_>) {
    let t = &cx.t.clone();
    let shown = e.reader.as_ref().map_or(tl!("Choose a voice"), Reader::name).to_owned();
    let w = ui.available_width().min(300.0);
    let cb = crate::legacy_dropdown::Dropdown::from_id_salt("storyboard-voice").selected_text(shown).width(w).show_ui(ui, |ui| {
        let theirs = g.voices().iter().map(|v| Reader::ElevenLabs { id: v.id.clone(), name: v.name.clone() });
        let own = voices.own.iter().map(|(id, name)| Reader::Own { id: id.clone(), name: name.clone() });
        for r in own.chain(theirs).chain([Reader::Silent]) {
            let name = if matches!(r, Reader::ElevenLabs { .. }) { format!("{} (ElevenLabs)", r.name()) } else { r.name().to_owned() };
            if ui.selectable_label(e.reader.as_ref() == Some(&r), name).clicked() {
                e.reader = Some(r);
            }
        }
    });
    let r = crate::widgets::accessible_name(cb.response, tl!("Voice"));
    cx.seen(ui, "board.voice", &r, "Voice");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if let Some(Reader::Own { id, .. }) = &e.reader {
            let r = button(ui, t, tl!("Hear it"), true);
            cx.seen(ui, "board.hear", &r, "Hear it");
            if r.clicked() {
                cx.board = Some(Action::Hear(id.clone()));
            }
        }
        match voices.missing {
            Some(Some(part)) => note(ui, t, &tlf!("Downloading the natural voices, {part}%", part = (part * 100.0).round())),
            Some(None) => {
                let label = tlf!("Download natural voices ({size} MB)", size = filmcraft_tts::catalog::size() / 1_000_000);
                let r = button(ui, t, &label, true).on_hover_text(tl!("Free. They speak American English and stay on this computer."));
                cx.seen(ui, "board.download", &r, &label);
                if r.clicked() {
                    cx.board = Some(Action::Voices);
                }
            }
            None => {}
        }
        if g.voices().is_empty() {
            generate::list_voices(g, ui, &mut cx.make);
        }
    });
}

pub(super) fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Make => explainer::make(app, ctx),
        Action::Stop => explainer::stop(app),
        Action::Open => explainer::open_page(app),
        Action::Voices => tts::download(app),
        Action::Hear(id) => tts::hear(app, &id),
    }
    ctx.request_repaint();
}

/// The request is about a storyboard: take it up without looking at the film.
pub(super) fn takes(app: &mut FilmcraftApp, text: &str) -> bool {
    if explainer::on_page(app) {
        return true;
    }
    let wanted = explainer::wanted(text);
    if wanted {
        explainer::open_page(app);
    }
    wanted
}

/// Whether the request being worked on is about a storyboard.
pub(super) fn now(app: &FilmcraftApp) -> bool {
    matches!(app.ui.assistant.now, Some(Now { board: true, .. }))
}
