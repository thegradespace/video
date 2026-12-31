//! Explainers (Gradespace Video): a short film made from a question or a topic. The storyboard is
//! written by Claude in the chat ([`crate::panels::assistant`]), changed by the person on the
//! Storyboard page ([`show`]), and kept in the project. [`maker`] then makes its scenes, and the
//! finished film gets a sequence of its own.
//!
//! Automation ids: `storyboard.title`, `storyboard.shape`, `storyboard.captions`, `storyboard.make`,
//! `storyboard.stop`, `storyboard.film`, `storyboard.add`, `storyboard.scene.<n>.<change|done|up|down|
//! remove|animated|website|words|shows|address>`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use filmcraft_assistant::explainer::{Board, Picture, Shape, Story};
use filmcraft_engine::explainer as engine;
use filmcraft_time::FrameRate;
use serde_json::json;

use super::{assistant, generate};
use crate::FilmcraftApp;

pub mod maker;
mod page;
pub mod tour;

use maker::{At, Kept, Maker, Plan, Voice};
pub use page::show;

/// The Storyboard page's workspace.
pub const PAGE: &str = "Storyboard";
/// The page with the film and the chat.
const FILM: &str = "Assistant";

/// Who reads the words. The person chooses it for every film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reader {
    Silent,
    /// A voice on this computer.
    Own {
        id: String,
        name: String,
    },
    ElevenLabs {
        id: String,
        name: String,
    },
}

impl Reader {
    pub fn name(&self) -> &str {
        match self {
            Self::Silent => tl!("No voice, only captions"),
            Self::Own { name, .. } | Self::ElevenLabs { name, .. } => name,
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Silent => "",
            Self::Own { id, .. } | Self::ElevenLabs { id, .. } => id,
        }
    }
}

/// A scene's picture, small, and which picture of the film it is.
type Face = (u64, egui::TextureHandle);

#[derive(Clone, Default)]
pub struct ExplainerUi {
    pub reader: Option<Reader>,
    /// The scene whose words and picture are on show to be changed.
    open: Option<usize>,
    /// The scene being dragged.
    dragged: Option<usize>,
    maker: Option<Rc<RefCell<Maker>>>,
    /// The project it is made for.
    project: Option<Arc<()>>,
    kept: Kept,
    /// How far each scene got the last time, when some failed.
    left: Vec<At>,
    faces: HashMap<usize, Face>,
    /// Each time a box is gone into starts an undo step of its own.
    typing: u64,
    pub message: Option<(bool, String)>,
    /// What was asked so far, while Claude's questions are open.
    pub(super) asked: String,
}

impl std::fmt::Debug for ExplainerUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExplainerUi")
            .field("reader", &self.reader)
            .field("maker", &self.maker)
            .field("left", &self.left)
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

impl ExplainerUi {
    pub fn making(&self) -> bool {
        self.maker.is_some()
    }

    fn say(&mut self, good: bool, text: impl Into<String>) {
        self.message = Some((good, text.into()));
    }

    /// Stop, but keep what is finished.
    fn stop(&mut self) {
        if let Some(maker) = self.maker.take() {
            self.kept = std::mem::take(&mut maker.borrow_mut().kept);
        }
    }

    /// How far each scene is; empty before anything was made.
    fn at(&self) -> Vec<At> {
        self.maker.as_ref().map_or_else(|| self.left.clone(), |m| m.borrow().scenes().cloned().collect())
    }
}

/// Whether the Storyboard page is on show, so what is typed in the chat is about the storyboard.
pub fn on_page(app: &FilmcraftApp) -> bool {
    app.ui.workspace == PAGE
}

/// Whether the person asks for an explainer in so many words.
pub(super) fn wanted(text: &str) -> bool {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "explainer" | "explainers" | "storyboard"))
}

pub(super) fn open_page(app: &mut FilmcraftApp) {
    app.go_to_workspace(PAGE);
}

/// Put `story` in the project. Calls with the same `merge` are one undo step.
pub(super) fn keep(app: &mut FilmcraftApp, story: &Story, merge: Option<String>) {
    let mut params = json!({"storyboard": story});
    if let Some(merge) = merge {
        params["merge"] = json!(merge);
    }
    if let Err(e) = app.session.execute("project.setStoryboard", params) {
        app.ui.explainer.say(false, e.to_string());
    }
}

/// A new storyboard from Claude.
pub(super) fn drafted(app: &mut FilmcraftApp, board: Board, shape: Option<Shape>, asked: &str) {
    let old = engine::story(&app.session).unwrap_or_default();
    // a film about something else starts with nothing allowed that was asked for the last one
    let asked = if old.board.scenes.is_empty() { asked.to_owned() } else { format!("{}\n{asked}", old.asked) };
    keep(app, &Story { board, shape: shape.unwrap_or(old.shape), asked: last(&asked, 20_000), ..old }, None);
    let d = &mut app.ui.explainer;
    d.open = None;
    d.message = None;
    d.left.clear();
    d.faces.clear();
}

/// The end of `text`, at most `most` bytes of it.
fn last(text: &str, most: usize) -> String {
    let from = text.len().saturating_sub(most);
    (from..=text.len()).find_map(|i| text.get(i..)).unwrap_or_default().to_owned()
}

/// A name that can be a folder's.
fn folder_name(title: &str) -> String {
    let plain: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-') { c } else { ' ' }).take(60).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.is_empty() { "Explainer".into() } else { plain }
}

/// Make the film from the storyboard.
pub(super) fn make(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if app.ui.explainer.making() {
        return;
    }
    match plan(app).and_then(|(plan, pages)| Maker::new(plan, pages, std::mem::take(&mut app.ui.explainer.kept), ctx)) {
        Ok(maker) => {
            let d = &mut app.ui.explainer;
            d.message = None;
            d.open = None;
            d.left.clear();
            d.faces.clear();
            d.project = Some(app.session.project_instance.clone());
            d.maker = Some(Rc::new(RefCell::new(maker)));
        }
        Err(e) => app.ui.explainer.say(false, e),
    }
    ctx.request_repaint();
}

fn plan(app: &mut FilmcraftApp) -> Result<(Plan, Rc<dyn maker::Pages>), String> {
    let story = engine::story(&app.session).filter(|s| !s.board.scenes.is_empty()).ok_or_else(|| tl!("Write a storyboard first.").to_owned())?;
    let pages = app.hooks.pages.clone().ok_or_else(|| tl!("Scenes can only be drawn on a Mac for now.").to_owned())?;
    let voice = match app.ui.explainer.reader.clone() {
        None => return Err(tl!("Choose who reads the words first.").into()),
        Some(Reader::Silent) => Voice::None,
        Some(Reader::Own { id, .. }) => Voice::Own(id),
        Some(Reader::ElevenLabs { id, .. }) => {
            Voice::ElevenLabs { id, key: generate::need_key(app, filmcraft_generate::Provider::ElevenLabs)?, net: generate::net(app) }
        }
    };
    let drawn = story.board.scenes.iter().any(|s| s.picture == Picture::Animated);
    let key = match assistant::key(app)? {
        Some(key) => key,
        None if drawn => return Err(tl!("Add your Claude key first, under Keys in the chat.").into()),
        None => filmcraft_assistant::Secret::new(""),
    };
    let (width, height) = story.shape.size();
    let folder = generate::net(app).folder.join("Explainers").join(folder_name(&story.board.title));
    let plan = Plan { width, height, rate: FrameRate { num: 30, den: 1 }, voice, talk: assistant::talk(app), key, folder, board: story.board };
    Ok((plan, pages))
}

pub(super) fn stop(app: &mut FilmcraftApp) {
    let d = &mut app.ui.explainer;
    d.stop();
    d.say(true, tl!("Stopped. Finished scenes are kept: making it again goes on from there. Claude and ElevenLabs may still charge for what was sent."));
}

/// Move the film on; called for every frame of the app, whatever page is on show.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(maker) = app.ui.explainer.maker.clone() else { return };
    if !app.ui.explainer.project.as_ref().is_some_and(|p| Arc::ptr_eq(p, &app.session.project_instance)) {
        // another project was opened: this film is not for it
        app.ui.explainer = ExplainerUi::default();
        return;
    }
    if !maker.borrow_mut().poll() {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        return;
    }
    let film = maker.borrow().film();
    let left: Vec<At> = maker.borrow().scenes().cloned().collect();
    drop(maker);
    app.ui.explainer.stop();
    let Some(mut film) = film else {
        let failed = left.iter().filter(|a| matches!(a, At::Failed(_))).count();
        let d = &mut app.ui.explainer;
        d.left = left;
        d.say(
            false,
            if failed == 1 {
                tl!("1 scene could not be made. Try again only makes that one.").to_owned()
            } else {
                tlf!("{n} scenes could not be made. Try again only makes those.", n = failed)
            },
        );
        return;
    };
    if engine::story(&app.session).is_some_and(|s| s.no_captions) {
        for part in &mut film.parts {
            part.lines.clear();
        }
    }
    match engine::land(&mut app.session, &film) {
        Ok(_) => {
            app.ui.explainer.say(true, tl!("Your explainer is on the timeline, in a sequence of its own. One Undo takes it out again."));
            if on_page(app) {
                app.go_to_workspace(FILM);
            }
        }
        Err(e) => app.ui.explainer.say(false, tlf!("The film is made, but could not be put on the timeline: {why}", why = e)),
    }
}

/// What the chat's card says about the storyboard.
#[derive(Clone, Debug)]
pub(super) struct Summary {
    pub scenes: usize,
    pub animated: usize,
    pub websites: usize,
    pub seconds: f64,
    /// About what Claude costs for the animated scenes, and for finding the way through the websites. What is finished
    /// costs nothing.
    pub dollars: f64,
    pub website_dollars: f64,
    pub making: bool,
    pub again: bool,
}

pub(super) fn summary(app: &FilmcraftApp) -> Option<Summary> {
    let story = engine::story(&app.session)?;
    let board = &story.board;
    let websites = board.scenes.iter().filter(|s| matches!(s.picture, Picture::Website { .. })).count();
    let d = &app.ui.explainer;
    let left = |n: usize| d.reader.as_ref().is_none_or(|r| !d.kept.made(board, n, r.id(), story.shape.size()));
    (!board.scenes.is_empty()).then(|| Summary {
        scenes: board.scenes.len(),
        animated: board.scenes.len() - websites,
        websites,
        seconds: board.seconds(),
        dollars: board.dollars(left),
        website_dollars: board.website_dollars(left),
        making: d.making(),
        again: !d.left.is_empty(),
    })
}
