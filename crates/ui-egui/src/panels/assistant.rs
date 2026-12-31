//! Assistant panel (Gradespace Video): a chat about the open film. The user says what to change;
//! the app goes through the clips on this computer, and Claude, with the user's own key, answers
//! with a list of changes to tick.
//!
//! What was said and small still pictures are sent, and only after the user saw how much and
//! what it costs. The film and its sound are not sent. The changes are tried on a copy first; the film itself
//! changes on Apply or Preview, in one undo step.
//! Things the film does not have yet, such as a shot or music, come as a list of their own: they
//! cost money, and are made by [`super::generate`] when the user presses Make. Until then they show dashed on the Timeline
//! ([`marks`]).
//!
//! Automation ids: `assistant.text`, `assistant.ask`, `assistant.suggest.<n>`, `assistant.stop`,
//! `assistant.send`, `assistant.back`, `assistant.download`, `assistant.deaf`, `assistant.row.<n>`,
//! `assistant.time.<n>`, `assistant.apply`, `assistant.preview`, `assistant.keep`,
//! `assistant.putBack`, `assistant.option.<question>.<n>`, `assistant.own.<question>`,
//! `assistant.answer`, `assistant.wish.<n>`, `assistant.change.<n>`, `assistant.words.<n>`,
//! `assistant.length.<n>`, `assistant.makeAll`, `assistant.make`, `assistant.new`, `assistant.keys`, `assistant.key`, `assistant.key.save`,
//! `assistant.key.remove`, `assistant.key.get`, `assistant.skills`, `assistant.skill.drop`,
//! `assistant.skill.write`, `assistant.export`, `assistant.export.<stop|show|again>`,
//! `assistant.project`.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use filmcraft_assistant::{Edit, Reply, Secret, Skill, Transport, Turn, keys, live::Live};
use filmcraft_engine::UndoMark;
use filmcraft_engine::assistant::{self as engine, Done, Ears, Mark, Step, Study, Transcripts, When};
use filmcraft_project::{ItemId, Project};
use filmcraft_time::Tick;

use super::generate;
use super::skills::Chosen;
use crate::FilmcraftApp;

mod board;
mod export;
pub mod marks;
pub(crate) mod project;
mod skills;
mod view;

pub use view::show;

const KEYS_PAGE: &str = "https://platform.claude.com/settings/keys";

/// What the background thread is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    Look(Step),
    Download,
    Send,
    /// Trying the changes on a copy.
    Try,
    Make,
    /// Writing a skill from the conversation.
    Write,
}

enum Outcome {
    Looked(Box<Study>),
    /// The speech model is not on this computer yet; its size in bytes.
    NoEars(u64),
    Downloaded,
    Answered(Reply, Vec<Option<String>>),
    /// A storyboard, or questions about one.
    Drafted(filmcraft_assistant::explainer::Drafted),
    Made(Done),
    Skill(Skill),
}

/// The one job under way.
struct Running {
    stop: AtomicBool,
    at: Mutex<(Doing, f64)>,
    done: Mutex<Option<Result<Outcome, String>>>,
    /// Whether what is made is only a preview.
    preview: bool,
}

impl Running {
    fn at(&self) -> (Doing, f64) {
        *self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Tell how far it is; answers whether to go on.
    fn step(&self, doing: Doing, part: f64) -> bool {
        *self.at.lock().unwrap_or_else(PoisonError::into_inner) = (doing, part);
        !self.stop.load(Ordering::Relaxed)
    }
}

/// One line of the answer: a change and whether the user wants it.
#[derive(Clone, Debug)]
struct Row {
    ticked: bool,
    /// Why it cannot be made.
    failed: Option<String>,
    marks: Vec<Mark>,
}

/// Something new the answer offers to make; `reply.make` has what it is.
#[derive(Clone, Copy, Debug, Default)]
struct Offer {
    ticked: bool,
    /// Its words and length are on show to be changed.
    open: bool,
    /// On its way: it has a card of its own now.
    sent: bool,
}

#[derive(Clone, Debug)]
enum Shown {
    Suggested,
    /// In the film to be watched, and easy to take out again.
    Preview {
        before: UndoMark,
        landed: Arc<Project>,
    },
    Applied,
}

#[derive(Clone, Debug)]
struct Answer {
    reply: Reply,
    rows: Vec<Row>,
    offers: Vec<Offer>,
    /// The user's answers to the questions.
    picks: Vec<String>,
    shown: Shown,
    /// How many changes went in.
    count: usize,
    /// About what asking cost.
    dollars: f64,
    /// Where the film's moments went, once the changes were made.
    when: Option<When>,
    /// The file being written.
    export: Option<export::Sent>,
    /// The project was saved from here, under this name.
    saved: Option<String>,
}

#[derive(Clone, Debug)]
enum Stage {
    /// Waiting for a Claude key.
    Key,
    Look,
    /// Asking to download the speech model, of this many bytes.
    Model(u64),
    Confirm {
        words: usize,
        stills: usize,
        dollars: f64,
    },
    Answer(Box<Answer>),
    Board(board::Sketch),
}

/// The request being worked on or answered.
#[derive(Clone, Debug)]
struct Now {
    /// Things made before it was asked show above it.
    id: u64,
    asked: String,
    /// The notes it is to be done by.
    skill: Option<Chosen>,
    /// It is about a storyboard, not the open film.
    board: bool,
    stage: Stage,
}

/// An earlier request, folded up.
#[derive(Clone, Debug)]
struct Past {
    asked: String,
    said: String,
    outcome: String,
    /// What Claude is told about it in later requests.
    turn: Turn,
    /// The changes that went in, with their numbers.
    kept: String,
}

/// The conversation. It lasts as long as the project is open and is never saved.
#[derive(Clone, Default)]
pub struct AssistantUi {
    pub draft: String,
    /// The skill the next requests go with.
    pub skill: Option<Chosen>,
    /// The skill's files `study` was made with.
    lent: Option<Vec<std::path::PathBuf>>,
    past: Vec<Past>,
    now: Option<Now>,
    work: Option<Arc<Running>>,
    study: Option<Rc<Study>>,
    /// Whether `study` still fits the film, for the project it was last checked with.
    fits: Option<(Arc<Project>, Option<ItemId>, bool)>,
    /// What was written down of files whose changes were not kept.
    known: Transcripts,
    /// The user chose to go on without the words.
    deaf: bool,
    /// The open project: another one starts a new conversation.
    project: Option<Arc<()>>,
    faces: Vec<(String, egui::TextureHandle)>,
    typed_key: String,
    /// Whether there is a Claude key; not known until the keys were opened.
    saved: Option<bool>,
    message: Option<(bool, String)>,
    /// Bring the newest card into view.
    scroll: bool,
    /// Bring the opened keys into view once more, now that it is known which are saved.
    show_keys: bool,
    /// Stands in for Claude in tests; no key is read then.
    pub talk: Option<Arc<dyn Transport>>,
}

impl std::fmt::Debug for AssistantUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssistantUi").field("past", &self.past.len()).field("now", &self.now).field("message", &self.message).finish_non_exhaustive()
    }
}

impl AssistantUi {
    fn answer(&mut self) -> Option<&mut Answer> {
        match &mut self.now {
            Some(Now { stage: Stage::Answer(a), .. }) => Some(a),
            _ => None,
        }
    }

    /// Put the current request away, with what came of it.
    fn fold(&mut self) {
        let (asked, a) = match self.now.take() {
            Some(Now { asked, stage: Stage::Answer(a), .. }) => (asked, a),
            Some(Now { asked, stage: Stage::Board(b), .. }) => {
                let turn = Turn { asked: asked.clone(), answered: format!("(About a separate explainer film.) {}", b.say) };
                self.past.push(Past { turn, asked, said: b.say, outcome: String::new(), kept: String::new() });
                return;
            }
            _ => return,
        };
        let taken: Vec<&str> = a.reply.changes.iter().zip(&a.rows).filter(|(_, r)| r.ticked).map(|(c, _)| c.title.as_str()).collect();
        let all: Vec<&str> = a.reply.changes.iter().map(|c| c.title.as_str()).collect();
        let mut answered = a.reply.say.clone();
        for q in &a.reply.questions {
            answered += &format!("\nAsked: {} ({})", q.question, q.options.join("; "));
        }
        if !all.is_empty() {
            answered += &format!("\nSuggested: {}.", all.join("; "));
            answered += &match a.shown {
                Shown::Suggested => "\nNothing was applied.".to_owned(),
                _ => format!("\nApplied: {}.", if taken.is_empty() { "the lined-up film only".into() } else { taken.join("; ") }),
            };
        }
        if !a.reply.make.is_empty() {
            let made: Vec<String> =
                a.reply.make.iter().zip(&a.offers).map(|(w, o)| format!("{} ({})", w.title, if o.sent { "taken up" } else { "not taken up" })).collect();
            answered += &format!("\nOffered to make: {}.", made.join("; "));
        }
        if let Some(e) = a.reply.export {
            answered += &format!("\nOffered to save the film as {}: {}.", e.format.id(), if a.export.is_some() { "saved" } else { "not saved" });
        }
        if let Some(p) = &a.reply.project {
            let what = if p.start { "start a new project" } else { "save the project" };
            answered += &format!("\nOffered to {what}: {}.", if a.saved.is_some() { "done" } else { "not done here" });
        }
        let kept = skills::kept(&a);
        let outcome = match a.shown {
            Shown::Suggested if all.is_empty() => String::new(),
            Shown::Suggested => tl!("Not applied").to_owned(),
            _ => applied(a.count),
        };
        self.past.push(Past { turn: Turn { asked: asked.clone(), answered }, asked, said: a.reply.say, outcome, kept });
    }

    /// The files of the skill the request goes with.
    fn wanted(&self) -> Vec<std::path::PathBuf> {
        self.now.as_ref().and_then(|n| n.skill.as_ref()).map(Chosen::paths).unwrap_or_default()
    }

    fn say(&mut self, good: bool, text: impl Into<String>) {
        self.message = Some((good, text.into()));
    }

    /// A skill's files may have changed: go through the film again before the next request.
    pub(super) fn look_again(&mut self) {
        self.lent = None;
    }

    pub(super) fn quiet(&mut self) {
        self.message = None;
    }

    /// Forget the conversation; the words written down stay known when it is about the same project.
    fn clear(&mut self, same_project: bool) {
        if let Some(w) = self.work.take() {
            w.stop.store(true, Ordering::Relaxed);
        }
        let known = if same_project { std::mem::take(&mut self.known) } else { Transcripts::new() };
        *self = Self { known, project: self.project.take(), talk: self.talk.take(), saved: self.saved, ..Self::default() };
    }
}

fn applied(n: usize) -> String {
    if n == 1 { tl!("Applied 1 change").to_owned() } else { tlf!("Applied {n} changes", n = n) }
}

/// A clip's name without the ending of its file.
fn plain(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && (2..=4).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()) => stem,
        _ => name,
    }
}

/// Start a new conversation when another project was opened.
fn follow_project(app: &mut FilmcraftApp) {
    let open = &app.session.project_instance;
    if !app.ui.assistant.project.as_ref().is_some_and(|p| Arc::ptr_eq(p, open)) {
        let open = open.clone();
        let d = &mut app.ui.assistant;
        if d.project.is_some() {
            d.clear(false);
            app.ui.generate.put_away();
        }
        app.ui.assistant.project = Some(open);
    }
}

/// Whether the suggestions are still about the film as it is.
fn fits(app: &mut FilmcraftApp) -> bool {
    let Some(study) = app.ui.assistant.study.clone() else { return false };
    let open = app.session.state.active_sequence;
    if let Some((p, o, fits)) = &app.ui.assistant.fits
        && Arc::ptr_eq(p, &app.session.project)
        && *o == open
    {
        return *fits;
    }
    let fits = study.fits(&app.session);
    app.ui.assistant.fits = Some((app.session.project.clone(), open, fits));
    fits
}

/// Run `work` on a background thread.
fn begin(app: &mut FilmcraftApp, ctx: &egui::Context, doing: Doing, preview: bool, work: impl FnOnce(&Running) -> Result<Outcome, String> + Send + 'static) {
    let running = Arc::new(Running { stop: AtomicBool::new(false), at: Mutex::new((doing, 0.0)), done: Mutex::new(None), preview });
    let (theirs, ctx) = (running.clone(), ctx.clone());
    let spawned = std::thread::Builder::new().name("gradespace-assistant".into()).spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&theirs)))
            .unwrap_or_else(|_| Err("Something went wrong. Your film was not changed.".into()));
        *theirs.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        ctx.request_repaint();
    });
    let d = &mut app.ui.assistant;
    match spawned {
        Ok(_) => {
            d.message = None;
            d.work = Some(running);
        }
        Err(e) => d.say(false, format!("It could not be started: {e}")),
    }
}

/// Take up a request.
fn ask(app: &mut FilmcraftApp, ctx: &egui::Context, text: &str) {
    let text = text.trim().to_owned();
    if app.ui.assistant.work.is_some() {
        return;
    }
    if let Some(p) = project::plainly(app, &text) {
        let d = &mut app.ui.assistant;
        d.message = None;
        d.draft.clear();
        return project::act(app, ctx, p);
    }
    // a skill says enough on its own, but not about a storyboard
    let skill = app.ui.assistant.skill.clone().filter(|_| !super::explainer::on_page(app));
    let text = match &skill {
        Some(s) if text.is_empty() => tlf!("Edit this film with my skill {name}.", name = s.skill.name),
        _ => text,
    };
    if text.is_empty() {
        app.ui.assistant.say(false, tl!("Say what to change first."));
        return;
    }
    let board = board::takes(app, &text);
    let skill = skill.filter(|_| !board);
    if app.ui.workspace == super::skills::PAGE {
        // the suggestions show on the timeline
        app.go_to_workspace("Assistant");
    }
    let id = app.ui.generate.next();
    let d = &mut app.ui.assistant;
    d.fold();
    d.message = None;
    d.scroll = true;
    d.draft.clear();
    d.now = Some(Now { id, asked: text, skill, board, stage: Stage::Look });
    match key(app) {
        Ok(Some(_)) => go_on(app, ctx),
        Ok(None) => stage(app, Stage::Key),
        Err(e) => {
            stage(app, Stage::Key);
            app.ui.assistant.say(false, format!("The keychain could not be read: {e}"));
        }
    }
}

/// Edit the film with the chosen skill and nothing else said.
pub(super) fn run_skill(app: &mut FilmcraftApp, ctx: &egui::Context) {
    ask(app, ctx, "");
}

/// Take the request further once there is a key.
fn go_on(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if board::now(app) { board::go_on(app, ctx) } else { look(app, ctx) }
}

/// The key, read only when the user asked for something.
pub(super) fn key(app: &FilmcraftApp) -> Result<Option<Secret>, String> {
    if app.ui.assistant.talk.is_some() { Ok(Some(Secret::new("test"))) } else { keys::read() }
}

/// Who the requests go to.
pub(super) fn talk(app: &FilmcraftApp) -> Arc<dyn Transport> {
    app.ui.assistant.talk.clone().unwrap_or_else(|| Arc::new(Live))
}

fn stage(app: &mut FilmcraftApp, stage: Stage) {
    if let Some(now) = &mut app.ui.assistant.now {
        now.stage = stage;
        app.ui.assistant.scroll = true;
    }
}

/// Give the request back to the text box.
fn give_back(app: &mut FilmcraftApp) {
    if let Some(now) = app.ui.assistant.now.take()
        && app.ui.assistant.draft.is_empty()
    {
        app.ui.assistant.draft = now.asked;
    }
}

/// Go through the film, unless that was done since it last changed.
fn look(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let files = app.ui.assistant.wanted();
    if fits(app) && app.ui.assistant.lent.as_ref() == Some(&files) {
        confirm(app, ctx);
        return;
    }
    stage(app, Stage::Look);
    let study = Study::new(&app.session, &app.ui.assistant.known).and_then(|mut study| study.lend(&files).map(|()| study));
    let mut study = match study {
        Ok(study) => study,
        Err(e) => {
            give_back(app);
            app.ui.assistant.say(false, e.to_string());
            return;
        }
    };
    let installed = app.session.transcriber.clone();
    let deaf = app.ui.assistant.deaf;
    begin(app, ctx, Doing::Look(Step::Match), false, move |r| {
        let ears = if deaf {
            Err("the person chose not to have the speech written down".to_owned())
        } else if !study.needs_ears() {
            // only used for what is not written down yet
            Err(String::new())
        } else if let Some(ears) = installed {
            Ok(ears)
        } else {
            match engine::ears() {
                Ears::Ready(ears) => Ok(ears),
                Ears::Download(model) => return Ok(Outcome::NoEars(model.size())),
                Ears::None(why) => Err(why),
            }
        };
        let ears = ears.as_ref().map(|e| e.as_ref()).map_err(Clone::clone);
        study.look(ears, &Default::default(), &mut |step, part| r.step(Doing::Look(step), part)).map_err(|e| e.to_string())?;
        Ok(Outcome::Looked(Box::new(study)))
    });
}

/// Remember whether requests may go to Claude without asking.
fn agree(app: &mut FilmcraftApp, yes: bool) {
    let mut prefs = app.session.prefs.clone();
    if prefs.general.assistant_agreed == yes {
        return;
    }
    prefs.general.assistant_agreed = yes;
    if let Err(e) = app.session.set_prefs(prefs) {
        log::warn!("the Assistant's answer could not be saved: {e}");
    }
}

/// The first time, show what would be sent and what it costs. After that, send it.
fn confirm(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(study) = app.ui.assistant.study.clone() else { return };
    let material = study.material();
    let dollars = material.dollars(&prompt(&app.ui.assistant, &study));
    stage(app, Stage::Confirm { words: material.words(), stills: material.stills.len(), dollars });
    if app.session.prefs.general.assistant_agreed {
        send(app, ctx);
    }
}

fn prompt(d: &AssistantUi, study: &Study) -> filmcraft_assistant::Prompt {
    let turns: Vec<Turn> = d.past.iter().map(|p| p.turn.clone()).collect();
    filmcraft_assistant::prompt(
        study.material(),
        &turns,
        d.now.as_ref().map_or("", |n| &n.asked),
        d.now.as_ref().and_then(|n| n.skill.as_ref()).map(|s| &s.skill),
    )
}

/// Send the request, then try the answer's changes on a copy.
fn send(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if board::now(app) {
        return board::send(app, ctx);
    }
    if !fits(app) {
        // edited while the question was open: what was read is no longer the film
        look(app, ctx);
        return;
    }
    let Some(study) = app.ui.assistant.study.clone() else { return };
    let key = match key(app) {
        Ok(Some(key)) => key,
        Ok(None) => return stage(app, Stage::Key),
        Err(e) => return app.ui.assistant.say(false, format!("The keychain could not be read: {e}")),
    };
    let prompt = prompt(&app.ui.assistant, &study);
    let talk = talk(app);
    let study = study.fork();
    begin(app, ctx, Doing::Send, false, move |r| {
        let reply = filmcraft_assistant::ask(talk.as_ref(), Some(&key), study.material(), &prompt).map_err(|e| e.message().to_owned())?;
        r.step(Doing::Try, 0.0);
        let folder = tempfile::tempdir().map_err(|e| format!("The changes could not be tried: {e}"))?;
        let edits: Vec<&Edit> = reply.changes.iter().map(|c| &c.edit).collect();
        let failed = study.run(&edits, folder.path()).map_err(|e| format!("The changes could not be tried: {e}"))?.failed;
        Ok(Outcome::Answered(reply, failed))
    });
}

/// Make the ticked changes and bring them into the film.
fn make(app: &mut FilmcraftApp, ctx: &egui::Context, preview: bool) {
    let Some(study) = app.ui.assistant.study.clone() else { return };
    let Some(a) = app.ui.assistant.answer() else { return };
    let edits: Vec<Edit> = a.reply.changes.iter().zip(&a.rows).filter(|(_, r)| r.ticked).map(|(c, _)| c.edit.clone()).collect();
    let study = study.fork();
    begin(app, ctx, Doing::Make, preview, move |_| {
        let edits: Vec<&Edit> = edits.iter().collect();
        study.run(&edits, &generate::folder()).map(Outcome::Made).map_err(|e| e.to_string())
    });
}

fn land(app: &mut FilmcraftApp, done: &Done, preview: bool) {
    let Some(study) = app.ui.assistant.study.clone() else { return };
    let before = app.session.undo_mark();
    if let Err(e) = engine::land(&mut app.session, &study, done, "Assistant") {
        app.ui.assistant.say(false, e.to_string());
        return;
    }
    app.session.set_playhead(Tick::ZERO);
    let landed = app.session.project.clone();
    let Some(a) = app.ui.assistant.answer() else { return };
    // in the order they were given to the thread; one may fail here that worked beside others
    let mut results = done.failed.iter();
    let mut lost = Vec::new();
    for (c, row) in a.reply.changes.iter().zip(&mut a.rows).filter(|(_, r)| r.ticked) {
        if let Some(Some(why)) = results.next() {
            row.failed = Some(why.clone());
            row.ticked = false;
            lost.push(c.title.clone());
        }
    }
    let lined = usize::from(study.lined_up().is_some());
    a.count = a.rows.iter().filter(|r| r.ticked).count() + lined;
    a.when = Some(done.when.clone());
    a.shown = if preview { Shown::Preview { before, landed } } else { Shown::Applied };
    if !preview {
        settled(app);
    }
    app.ui.assistant.scroll = true;
    if !lost.is_empty() {
        app.ui.assistant.say(false, tlf!("Left out, because it could not be made: {changes}.", changes = lost.join(", ")));
    }
}

/// The changes are in the film to stay: what was offered with them moves along.
fn settled(app: &mut FilmcraftApp) {
    let Some(id) = app.ui.assistant.now.as_ref().map(|n| n.id) else { return };
    let Some(a) = app.ui.assistant.answer() else { return };
    let Some(when) = a.when.clone() else { return };
    for wish in &mut a.reply.make {
        wish.at = when.at(wish.at);
    }
    generate::making::moved(&mut app.ui.generate, id, &when);
}

/// Whether finished shots and sounds wait: putting them in now would leave the open suggestions
/// about a film that is no longer there.
pub(super) fn holds(app: &mut FilmcraftApp) -> bool {
    let fits = fits(app);
    let d = &app.ui.assistant;
    d.work.is_some()
        || match &d.now {
            Some(Now { stage: Stage::Look | Stage::Confirm { .. }, .. }) => true,
            Some(Now { stage: Stage::Answer(a), .. }) => match a.shown {
                Shown::Suggested => fits && a.rows.iter().any(|r| r.ticked),
                Shown::Preview { .. } => true,
                Shown::Applied => false,
            },
            _ => false,
        }
}

/// Send the ticked offers, each to its own service. Nothing goes unless all of them can.
fn make_offers(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let film = generate::Film::of(app);
    let Some(id) = app.ui.assistant.now.as_ref().map(|n| n.id) else { return };
    let Some(a) = app.ui.assistant.answer() else { return };
    let taken = a.reply.make.iter().zip(&a.offers).enumerate().filter(|(_, (_, o))| o.ticked && !o.sent);
    let wishes: Vec<(usize, filmcraft_assistant::Wish)> = taken.map(|(n, (w, _))| (n, w.clone())).collect();
    let mut keyed = Vec::new();
    for (n, wish) in wishes {
        let request = generate::making::wished(&app.ui.generate, &wish, &film);
        if let Some(problem) = request.problem() {
            if let Some(o) = app.ui.assistant.answer().and_then(|a| a.offers.get_mut(n)) {
                o.open = true;
            }
            app.ui.assistant.say(false, format!("{}: {problem}", wish.title));
            return;
        }
        match generate::need_key(app, request.provider()) {
            Ok(key) => keyed.push((n, wish, key)),
            Err(e) => return app.ui.assistant.say(false, e),
        }
    }
    app.ui.assistant.message = None;
    for (n, wish, key) in keyed {
        match generate::making::from_wish(app, ctx, &wish, id, key) {
            Ok(()) => {
                if let Some(o) = app.ui.assistant.answer().and_then(|a| a.offers.get_mut(n)) {
                    *o = Offer { sent: true, ..Offer::default() };
                }
            }
            Err(e) => return app.ui.assistant.say(false, e),
        }
    }
}

/// Take a preview out of the film again.
fn put_back(app: &mut FilmcraftApp) {
    let project = app.session.project.clone();
    let Some(a) = app.ui.assistant.answer() else { return };
    let Shown::Preview { before, landed } = a.shown.clone() else { return };
    if !Arc::ptr_eq(&landed, &project) {
        app.ui.assistant.say(false, tl!("You changed the film after the preview, so it was left as it is. Undo goes back step by step."));
        return;
    }
    a.shown = Shown::Suggested;
    app.session.revert_to(before);
}

/// Take in what the background thread finished.
fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(work) = app.ui.assistant.work.clone() else { return };
    let Some(outcome) = work.done.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
    app.ui.assistant.work = None;
    match outcome {
        Ok(Outcome::Looked(study)) => {
            let d = &mut app.ui.assistant;
            d.known = study.transcripts();
            d.lent = Some(d.wanted());
            d.study = Some(Rc::new(*study));
            d.fits = None;
            d.faces.clear();
            if fits(app) {
                confirm(app, ctx);
            } else {
                give_back(app);
                app.ui.assistant.say(false, tl!("The film was changed meanwhile. Ask again to go through it as it is now."));
            }
        }
        Ok(Outcome::NoEars(bytes)) => stage(app, Stage::Model(bytes)),
        Ok(Outcome::Downloaded) => look(app, ctx),
        Ok(Outcome::Answered(reply, failed)) => {
            let Some(study) = app.ui.assistant.study.clone() else { return };
            let rows = reply
                .changes
                .iter()
                .zip(failed)
                .map(|(c, failed)| Row { ticked: failed.is_none(), marks: if failed.is_none() { study.marks(&c.edit) } else { Vec::new() }, failed })
                .collect();
            let dollars = match &app.ui.assistant.now {
                Some(Now { stage: Stage::Confirm { dollars, .. }, .. }) => *dollars,
                _ => 0.0,
            };
            let picks = vec![String::new(); reply.questions.len()];
            let offers = vec![Offer { ticked: true, ..Offer::default() }; reply.make.len()];
            stage(
                app,
                Stage::Answer(Box::new(Answer {
                    reply,
                    rows,
                    offers,
                    picks,
                    shown: Shown::Suggested,
                    count: 0,
                    dollars,
                    when: None,
                    export: None,
                    saved: None,
                })),
            );
        }
        Ok(Outcome::Drafted(d)) => board::drafted(app, d),
        Ok(Outcome::Skill(skill)) => skills::written(app, skill),
        Ok(Outcome::Made(done)) => land(app, &done, work.preview),
        Err(e) => {
            // the request goes back to the box when there is nothing on show it belongs to
            if matches!(app.ui.assistant.now, Some(Now { stage: Stage::Look, .. })) {
                give_back(app);
            }
            app.ui.assistant.say(false, e);
        }
    }
}

fn stop(app: &mut FilmcraftApp) {
    let Some(work) = app.ui.assistant.work.take() else { return };
    work.stop.store(true, Ordering::Relaxed);
    match work.at().0 {
        Doing::Look(_) => give_back(app),
        Doing::Send | Doing::Try | Doing::Write => {
            if board::now(app) {
                give_back(app);
            }
            app.ui.assistant.say(false, tl!("Stopped. Claude may still charge for what was sent."));
        }
        Doing::Download | Doing::Make => {}
    }
}

/// The user's answers to the questions, as the next request.
fn answers(now: &Now) -> Option<String> {
    let (questions, picks) = match &now.stage {
        Stage::Answer(a) => (&a.reply.questions, &a.picks),
        Stage::Board(b) => (&b.questions, &b.picks),
        _ => return None,
    };
    let lines = questions.iter().zip(picks);
    Some(lines.map(|(q, p)| format!("{} {}", q.question, if p.trim().is_empty() { tl!("You decide.") } else { p.trim() })).collect::<Vec<_>>().join("\n"))
}
