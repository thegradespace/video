//! Makes a storyboard into scenes that can go in the project: the voice first, because its length
//! is the scene's length, then the page of each animated scene, then its film.
//!
//! The voice has one thread, so that it reads the scenes in order, and Claude is asked for a few
//! scenes at a time. Pages are drawn one after another by [`Pages`], which the desktop app hands in,
//! on the main thread. [`Maker::poll`] is called from the app's frames and holds it all together.
//!
//! What was finished stays in [`Kept`]: making the film again only pays for what changed or failed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use base64::Engine as _;
use filmcraft_assistant::explainer::{self as script, Board, LEAD, Picture, Size};
use filmcraft_assistant::{Secret, Transport};
use filmcraft_engine::explainer::{Explainer, Line, Part};
use filmcraft_time::FrameRate;
use filmcraft_tts::Spoken;

use super::tour::{self, Reel, Site, Tour, Visit, Wish};
use crate::panels::generate::Net;

/// Scenes Claude is asked for at the same time.
const WRITERS: usize = 3;
/// Most letters in one caption.
const CAPTION: usize = 42;

/// A page to be drawn as a film.
#[derive(Clone, Debug)]
pub struct Order {
    pub html: String,
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub rate: FrameRate,
    /// Where the film goes; there is no file yet.
    pub path: PathBuf,
    /// Draw it although faults were seen.
    pub anyway: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    Film(PathBuf),
    /// Not drawn, because of these.
    Faults(Vec<String>),
}

/// A small picture of a film being drawn.
#[derive(Clone, Debug)]
pub struct Seen {
    /// Which picture of the film it is.
    pub at: u64,
    pub width: usize,
    pub height: usize,
    pub rgba: Arc<Vec<u8>>,
}

/// Draws pages. The desktop app has one where the system can do it.
pub trait Pages {
    fn draw(&self, order: Order) -> Result<Box<dyn Drawing>, String>;
    /// Open a website in a window, for pictures of this size.
    fn visit(&self, address: &str, width: u32, height: u32) -> Result<Box<dyn Visit>, String>;
}

/// A page being drawn. Dropping it stops the drawing.
pub trait Drawing {
    /// Move on; answers once, when it is over.
    fn poll(&mut self) -> Option<Result<Drawn, String>>;
    /// How much is drawn, 0 to 1.
    fn part(&self) -> f32;
    /// A small picture of how it looks now.
    fn seen(&self) -> Option<Seen> {
        None
    }
}

/// Who reads the words.
#[derive(Clone)]
pub enum Voice {
    None,
    /// A voice on this computer.
    Own(String),
    /// A voice of the user's ElevenLabs account.
    ElevenLabs {
        id: String,
        key: filmcraft_generate::Secret,
        net: Net,
    },
}

impl Voice {
    fn id(&self) -> &str {
        match self {
            Self::None => "",
            Self::Own(id) | Self::ElevenLabs { id, .. } => id,
        }
    }
}

/// What to make.
pub struct Plan {
    pub board: Board,
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub voice: Voice,
    pub talk: Arc<dyn Transport>,
    pub key: Secret,
    /// The folder the scenes and voices are kept in.
    pub folder: PathBuf,
}

/// The words of a scene, read out.
#[derive(Clone, Debug)]
struct Take {
    /// None when the film has no voice.
    file: Option<PathBuf>,
    seconds: f64,
    words: Vec<Spoken>,
}

/// What is finished, each under what it was made from.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    takes: HashMap<String, Take>,
    pages: HashMap<String, String>,
    /// Each film and how many pictures it has.
    films: HashMap<String, (PathBuf, u64)>,
    /// A picture from the later part of each film, to know it by.
    faces: HashMap<String, Seen>,
}

/// How far a scene is.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    /// Its words are being read, or wait for that.
    Voice,
    /// Claude is writing it; `false` while it waits its turn.
    Write(bool),
    /// Being drawn, 0 to 1; none while it waits its turn.
    Draw(Option<f32>),
    /// A website is being recorded.
    Site(Site),
    Done,
    Failed(String),
}

struct Scene {
    at: At,
    take: Option<Take>,
    /// The page and what was the matter with it, when it is asked for again.
    wrong: Option<(String, Vec<String>)>,
    film: Option<(PathBuf, u64)>,
    seen: Option<Seen>,
}

enum Event {
    Voice(usize, Result<Take, String>),
    Page(usize, Result<String, String>),
    /// The next steps on a website, for this visit and this time of asking.
    Steps(u64, u64, Result<String, String>),
}

pub struct Maker {
    plan: Plan,
    pages: Rc<dyn Pages>,
    scenes: Vec<Scene>,
    drawing: Option<(usize, Box<dyn Drawing>)>,
    /// The website being recorded, and which visit this is.
    tour: Option<(u64, Tour)>,
    tours: u64,
    writing: usize,
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
    tell: Sender<Event>,
    ctx: egui::Context,
    pub kept: Kept,
}

impl std::fmt::Debug for Maker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.scenes.iter().map(|s| &s.at)).finish()
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The app's letters, as CSS a page can carry inside itself.
fn fonts() -> &'static str {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let faces: [(&str, u32, &[u8]); 3] = [
            ("Figtree", 400, include_bytes!("../../../../../assets/fonts/brand/Figtree-Regular.ttf")),
            ("Figtree", 600, include_bytes!("../../../../../assets/fonts/brand/Figtree-SemiBold.ttf")),
            ("Jost", 600, include_bytes!("../../../../../assets/fonts/brand/Jost-SemiBold.ttf")),
        ];
        let face = |(name, weight, data): &(&str, u32, &[u8])| {
            let data = base64::engine::general_purpose::STANDARD.encode(data);
            format!("@font-face{{font-family:{name};font-weight:{weight};src:url(data:font/ttf;base64,{data})}}")
        };
        faces.iter().map(face).collect()
    })
}

/// A path in `folder` nothing is at yet.
fn free(folder: &Path, name: &str, ending: &str) -> PathBuf {
    let first = folder.join(format!("{name}.{ending}"));
    let next = |n: u32| folder.join(format!("{name} {n}.{ending}"));
    if first.exists() { (2..).map(next).find(|p| !p.exists()).unwrap_or(first) } else { first }
}

fn read_out(voice: &Voice, board: &Board, n: usize, folder: &Path) -> Result<Take, String> {
    let words = |n: Option<usize>| n.and_then(|n| board.scenes.get(n)).map_or("", |s| s.words.trim());
    let text = words(Some(n));
    if text.is_empty() || matches!(voice, Voice::None) {
        let seconds = board.scenes.get(n).map_or(2.0, script::Scene::seconds);
        return Ok(Take { file: None, seconds, words: filmcraft_tts::by_length(text, seconds) });
    }
    let name = format!("Scene {} voice", n + 1);
    let save = |path: PathBuf, bytes: &[u8]| match std::fs::write(&path, bytes) {
        Ok(()) => Ok(path),
        Err(e) => Err(format!("The voice could not be saved: {e}")),
    };
    match voice {
        Voice::None => Err(String::new()),
        Voice::Own(id) => {
            let voice = filmcraft_tts::voice_in(id, filmcraft_engine::transcript::models_dir().as_deref()).map_err(|e| e.to_string())?;
            let (audio, words) = voice.synthesize_timed(text, &filmcraft_tts::Params::default()).map_err(|e| e.to_string())?;
            let wav = filmcraft_export::write_wav(&audio.samples, 1, audio.sample_rate, filmcraft_export::SampleFormat::Float32)?;
            Ok(Take { file: Some(save(free(folder, &name, "wav"), &wav)?), seconds: audio.seconds(), words })
        }
        Voice::ElevenLabs { id, key, net } => {
            let speech = filmcraft_generate::speak(&*net.to, key, id, text, words(n.checked_sub(1)), words(Some(n + 1)))?;
            // 128 kilobits a second, as asked for
            let seconds = speech.sound.len() as f64 / 16_000.0;
            let mut words: Vec<Spoken> = speech.words.into_iter().map(|w| Spoken { word: w.word, start: w.start, end: w.end }).collect();
            if words.is_empty() {
                words = filmcraft_tts::by_length(text, seconds);
            }
            Ok(Take { file: Some(save(free(folder, &name, "mp3"), &speech.sound)?), seconds, words })
        }
    }
}

/// The captions of a scene `seconds` long whose voice starts at `lead`: a sentence stays together,
/// and a long one is cut into lines of about the same length.
fn captions(words: &[Spoken], lead: f64, seconds: f64) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let ends = |w: &Spoken| w.word.trim_end_matches(['"', '\'', '”', '’', ')']).ends_with(['.', '?', '!', '…']);
    for sentence in words.split_inclusive(ends) {
        let letters: usize = sentence.iter().map(|w| w.word.chars().count() + 1).sum();
        let aim = letters.div_ceil(letters.div_ceil(CAPTION).max(1));
        let mut line: Option<Line> = None;
        for w in sentence {
            let (from, to) = (lead + w.start, lead + w.end);
            match &mut line {
                Some(l) if l.text.chars().count() < aim && l.text.chars().count() + 1 + w.word.chars().count() <= CAPTION => {
                    l.text.push(' ');
                    l.text.push_str(&w.word);
                    l.to = to;
                }
                _ => lines.extend(line.replace(Line { from, to, text: w.word.clone() })),
            }
        }
        lines.extend(line);
    }
    // a line stays until the next one, but not through a long pause
    let next: Vec<f64> = lines.iter().skip(1).map(|l| l.from).chain([seconds]).collect();
    for (l, next) in lines.iter_mut().zip(next) {
        l.to = (l.to + 0.5).min(next).max(l.from + 0.1);
    }
    lines
}

impl Kept {
    /// Whether scene `n` read by `voice` can be made again without asking Claude.
    pub fn made(&self, board: &Board, n: usize, voice: &str, (width, height): (u32, u32)) -> bool {
        let Some(take) = self.takes.get(&voice_key(board, n, voice)) else { return false };
        let key = page_key(board, n, length(take, width, height).0);
        self.pages.contains_key(&key) || self.films.get(&key).is_some_and(|(film, _)| film.exists())
    }

    /// Whether the website scene showing `address` with these words has a film.
    pub fn has(&self, scene: &script::Scene) -> bool {
        self.films.keys().any(|k| of(k, scene))
    }

    /// Record it again the next time.
    pub fn forget(&mut self, scene: &script::Scene) {
        self.films.retain(|k, _| !of(k, scene));
        self.faces.retain(|k, _| !of(k, scene));
    }
}

/// Whether `key` (see [`page_key`]) is of this website scene.
fn of(key: &str, scene: &script::Scene) -> bool {
    let Picture::Website { address } = &scene.picture else { return false };
    key.starts_with(&format!("{address}\u{1f}{}\u{1f}{}\u{1f}", scene.words.trim(), scene.shows.trim()))
}

/// What the reading of scene `n` by `voice` is kept under.
fn voice_key(board: &Board, n: usize, voice: &str) -> String {
    format!("{voice}\u{1f}{}", board.scenes.get(n).map_or("", |s| s.words.trim()))
}

/// What the page of scene `n` is made from. Other scenes are left out: changing one does not make the rest again.
fn page_key(board: &Board, n: usize, size: Size) -> String {
    let (words, shows) = board.scenes.get(n).map_or(("", ""), |s| (s.words.trim(), s.shows.trim()));
    // a website looks the way it does
    let look = site(board, n).unwrap_or(&board.look);
    format!("{look}\u{1f}{words}\u{1f}{shows}\u{1f}{}\u{1f}{}\u{1f}{:.2}", size.width, size.height, size.seconds)
}

/// The address of scene `n`, when it shows a website.
fn site(board: &Board, n: usize) -> Option<&str> {
    match board.scenes.get(n).map(|s| &s.picture) {
        Some(Picture::Website { address }) => Some(address),
        _ => None,
    }
}

/// The size and length of a scene with this reading, and when its words are said.
fn length(take: &Take, width: u32, height: u32) -> (Size, Vec<script::Said>) {
    let starts: Vec<(String, f64)> = take.words.iter().map(|w| (w.word.clone(), w.start)).collect();
    let (seconds, said) = script::timing(&starts, take.seconds);
    (Size { width, height, seconds }, said)
}

impl Maker {
    pub fn new(plan: Plan, pages: Rc<dyn Pages>, kept: Kept, ctx: &egui::Context) -> Result<Self, String> {
        std::fs::create_dir_all(&plan.folder).map_err(|e| format!("The folder for the scenes could not be made: {e}"))?;
        let (tell, events) = channel();
        let blank = |_: &script::Scene| Scene { at: At::Voice, take: None, wrong: None, film: None, seen: None };
        let scenes = plan.board.scenes.iter().map(blank).collect();
        let mut maker =
            Self { plan, pages, scenes, drawing: None, tour: None, tours: 0, writing: 0, stop: Arc::default(), events, tell, ctx: ctx.clone(), kept };
        maker.kept.takes.retain(|_, t| t.file.as_ref().is_none_or(|f| f.exists()));
        maker.kept.films.retain(|_, (f, _)| f.exists());
        maker.read()?;
        Ok(maker)
    }

    /// Read the scenes that have no voice yet, in order.
    fn read(&mut self) -> Result<(), String> {
        let mut missing = Vec::new();
        for n in 0..self.scenes.len() {
            match self.kept.takes.get(&self.voice_key(n)).cloned() {
                Some(take) => self.said(n, take),
                None => missing.push(n),
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        let (voice, board, folder) = (self.plan.voice.clone(), self.plan.board.clone(), self.plan.folder.clone());
        self.spawn("gradespace-voice", move |tell, stop| {
            for n in missing {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                tell(Event::Voice(n, read_out(&voice, &board, n, &folder)));
            }
        })
    }

    fn spawn(&self, name: &str, work: impl FnOnce(&dyn Fn(Event), &AtomicBool) + Send + 'static) -> Result<(), String> {
        let (to, stop, ctx) = (self.tell.clone(), self.stop.clone(), self.ctx.clone());
        let tell = move |event| {
            let _ = to.send(event);
            ctx.request_repaint();
        };
        let started = std::thread::Builder::new().name(name.into()).spawn(move || work(&tell, &stop));
        started.map(|_| ()).map_err(|e| format!("It could not be started: {e}"))
    }

    fn voice_key(&self, n: usize) -> String {
        voice_key(&self.plan.board, n, self.plan.voice.id())
    }

    fn page_key(&self, n: usize, size: Size) -> String {
        page_key(&self.plan.board, n, size)
    }

    /// The address of scene `n`, when it shows a website.
    fn site(&self, n: usize) -> Option<&str> {
        site(&self.plan.board, n)
    }

    fn fail(&mut self, n: usize, why: String) {
        if let Some(s) = self.scenes.get_mut(n) {
            s.at = At::Failed(why);
        }
    }

    /// The scene's size and length, and when its words are said, once it has its voice.
    fn timed(&self, n: usize) -> Option<(Size, Vec<script::Said>)> {
        Some(length(self.scenes.get(n)?.take.as_ref()?, self.plan.width, self.plan.height))
    }

    fn said(&mut self, n: usize, take: Take) {
        self.kept.takes.insert(self.voice_key(n), take.clone());
        let Some(scene) = self.scenes.get_mut(n) else { return };
        scene.take = Some(take);
        scene.at = At::Write(false);
        let Some((size, _)) = self.timed(n) else { return };
        let key = self.page_key(n, size);
        let film = self.kept.films.get(&key).cloned();
        let written = self.kept.pages.contains_key(&key);
        let seen = self.kept.faces.get(&key).cloned();
        let site = self.site(n).is_some();
        if let Some(scene) = self.scenes.get_mut(n) {
            scene.at = if film.is_some() {
                At::Done
            } else if site {
                At::Site(Site::Waiting)
            } else if written {
                At::Draw(None)
            } else {
                At::Write(false)
            };
            scene.film = film;
            scene.seen = seen;
        }
    }

    /// Ask Claude for scene `n`.
    fn write(&mut self, n: usize) {
        let Some((size, _)) = self.timed(n) else { return };
        let wrong = self.scenes.get(n).and_then(|s| s.wrong.as_ref()).map(|(page, faults)| (page.as_str(), faults.as_slice()));
        let Some(prompt) = script::scene_prompt(&self.plan.board, n, size, wrong) else { return };
        let (talk, key) = (self.plan.talk.clone(), self.plan.key.clone());
        let started = self.spawn("gradespace-scene-writer", move |tell, _| {
            let page = talk.send(&key, &prompt, &[]).and_then(|text| script::read_scene(&text));
            tell(Event::Page(n, page.map_err(|e| e.message().to_owned())));
        });
        match started {
            Ok(()) => {
                self.writing += 1;
                if let Some(s) = self.scenes.get_mut(n) {
                    s.at = At::Write(true);
                }
            }
            Err(e) => self.fail(n, e),
        }
    }

    /// Open the website of scene `n` to record it.
    fn visit(&mut self, n: usize) {
        let Some((size, said)) = self.timed(n) else { return };
        let Some((_, address)) = self.site(n).and_then(script::website) else {
            return self.fail(n, tl!("Give the address of the website, such as example.com.").into());
        };
        match self.pages.visit(&address, size.width, size.height) {
            Ok(visit) => {
                let reel = Reel { path: free(&self.plan.folder, &format!("Scene {}", n + 1), "mp4"), frames: self.frames(size), rate: self.plan.rate };
                let scene = tour::Scene { board: self.plan.board.clone(), n, seconds: size.seconds, said, reel, claude: !self.plan.key.is_empty() };
                self.tours += 1;
                self.tour = Some((self.tours, Tour::new(scene, visit)));
            }
            Err(e) => self.fail(n, e),
        }
    }

    /// Move the visit to a website on, or start the next.
    fn tour(&mut self) {
        let Some((id, mut tour)) = self.tour.take() else {
            if let Some(n) = self.scenes.iter().position(|s| s.at == At::Site(Site::Waiting)) {
                self.visit(n);
            }
            return;
        };
        let wish = tour.poll();
        let n = tour.scene.n;
        if let Some(s) = self.scenes.get_mut(n) {
            s.at = At::Site(tour.at());
            s.seen = tour.seen().or(s.seen.take());
        }
        self.wished(id, tour, wish);
    }

    fn wished(&mut self, id: u64, tour: Tour, wish: Option<Wish>) {
        let n = tour.scene.n;
        match wish {
            None => self.tour = Some((id, tour)),
            Some(Wish::Ask(prompt, stills, asked)) => {
                let (talk, key) = (self.plan.talk.clone(), self.plan.key.clone());
                let started = self.spawn("gradespace-website", move |tell, _| {
                    tell(Event::Steps(id, asked, talk.send(&key, &prompt, &stills).map_err(|e| e.message().to_owned())));
                });
                match started {
                    Ok(()) => self.tour = Some((id, tour)),
                    Err(e) => self.fail(n, e),
                }
            }
            Some(Wish::Done(path, frames)) => {
                if let (Some((size, _)), Some(seen)) = (self.timed(n), tour.seen()) {
                    self.kept.faces.insert(self.page_key(n, size), seen);
                }
                self.finished(n, path, frames);
            }
            Some(Wish::Failed(e)) => self.fail(n, e),
        }
    }

    fn frames(&self, size: Size) -> u64 {
        let rate = self.plan.rate.num as f64 / self.plan.rate.den.max(1) as f64;
        (size.seconds * rate - 1e-6).ceil().max(1.0) as u64
    }

    fn draw(&mut self, n: usize) {
        let Some((size, said)) = self.timed(n) else { return };
        let Some(page) = self.kept.pages.get(&self.page_key(n, size)) else { return };
        let order = Order {
            html: script::page(page, size, &said, fonts()),
            width: size.width,
            height: size.height,
            frames: self.frames(size),
            rate: self.plan.rate,
            path: free(&self.plan.folder, &format!("Scene {}", n + 1), "mp4"),
            anyway: self.scenes.get(n).is_some_and(|s| s.wrong.is_some()),
        };
        match self.pages.draw(order) {
            Ok(drawing) => self.drawing = Some((n, drawing)),
            Err(e) => self.fail(n, e),
        }
    }

    /// Take in how far the drawing of scene `n` is and how it looks.
    fn look(&mut self, n: usize, drawing: &dyn Drawing) {
        let key = self.timed(n).map(|(size, _)| self.page_key(n, size));
        let (part, seen) = (drawing.part(), drawing.seen());
        if let (Some(key), Some(seen)) = (key, &seen)
            && part < 0.75
        {
            self.kept.faces.insert(key, seen.clone());
        }
        if let Some(s) = self.scenes.get_mut(n) {
            s.at = At::Draw(Some(part));
            s.seen = seen.or(s.seen.take());
        }
    }

    fn finished(&mut self, n: usize, path: PathBuf, frames: u64) {
        let Some((size, _)) = self.timed(n) else { return };
        let key = self.page_key(n, size);
        let seen = self.kept.faces.get(&key).cloned();
        self.kept.films.insert(key, (path.clone(), frames));
        if let Some(s) = self.scenes.get_mut(n) {
            s.seen = seen.or(s.seen.take());
            s.film = Some((path, frames));
            s.at = At::Done;
        }
    }

    /// The scene whose website is open, and what the person can choose there.
    pub fn choices(&self) -> Option<(usize, Vec<&'static str>)> {
        self.tour.as_ref().map(|(_, t)| (t.scene.n, t.choices().1))
    }

    /// The person's choice, made in the app instead of the website's window.
    pub fn choose(&mut self, choice: usize) {
        if let Some((id, mut tour)) = self.tour.take() {
            let wish = tour.press(choice);
            self.wished(id, tour, wish);
        }
    }

    fn drawn(&mut self, n: usize, outcome: Result<Drawn, String>) {
        let Some((size, _)) = self.timed(n) else { return };
        let key = self.page_key(n, size);
        match outcome {
            Ok(Drawn::Film(path)) => self.finished(n, path, self.frames(size)),
            Ok(Drawn::Faults(faults)) => {
                log::info!("explainer: scene {} is written again: {faults:?}", n + 1);
                let page = self.kept.pages.remove(&key).unwrap_or_default();
                if let Some(s) = self.scenes.get_mut(n) {
                    s.wrong = Some((page, faults));
                    s.at = At::Write(false);
                }
            }
            Err(e) => {
                // the page itself may be what stopped it, so it is not kept
                self.kept.pages.remove(&key);
                self.fail(n, e);
            }
        }
    }

    /// Move on. Answers whether it is over: every scene is done or has failed.
    pub fn poll(&mut self) -> bool {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Voice(n, Ok(take)) => self.said(n, take),
                Event::Page(n, Ok(page)) => {
                    self.writing = self.writing.saturating_sub(1);
                    if let Some((size, _)) = self.timed(n) {
                        self.kept.pages.insert(self.page_key(n, size), page);
                    }
                    if let Some(s) = self.scenes.get_mut(n) {
                        s.at = At::Draw(None);
                    }
                }
                Event::Steps(id, asked, answer) => {
                    if let Some((now, mut tour)) = self.tour.take() {
                        let wish = if now == id { tour.answered(asked, answer) } else { None };
                        self.wished(now, tour, wish);
                    }
                }
                Event::Voice(n, Err(e)) => self.fail(n, e),
                Event::Page(n, Err(e)) => {
                    self.writing = self.writing.saturating_sub(1);
                    self.fail(n, e);
                }
            }
        }
        while self.writing < WRITERS
            && let Some(n) = self.scenes.iter().position(|s| s.at == At::Write(false))
        {
            self.write(n);
        }
        if let Some((n, mut drawing)) = self.drawing.take() {
            match drawing.poll() {
                Some(outcome) => self.drawn(n, outcome),
                None => {
                    self.look(n, drawing.as_ref());
                    self.drawing = Some((n, drawing));
                }
            }
        }
        if self.drawing.is_none()
            && let Some(n) = self.scenes.iter().position(|s| s.at == At::Draw(None))
        {
            self.draw(n);
        }
        self.tour();
        self.scenes.iter().all(|s| matches!(s.at, At::Done | At::Failed(_)))
    }

    /// How far each scene is.
    pub fn scenes(&self) -> impl Iterator<Item = &At> {
        self.scenes.iter().map(|s| &s.at)
    }

    /// The newest small picture of each scene that has one.
    pub fn seen(&self) -> impl Iterator<Item = (usize, &Seen)> {
        self.scenes.iter().enumerate().filter_map(|(n, s)| s.seen.as_ref().map(|seen| (n, seen)))
    }

    /// The finished film, for [`filmcraft_engine::explainer::land`]; none while a scene is missing.
    pub fn film(&self) -> Option<Explainer> {
        let part = |(n, s): (usize, &Scene)| {
            let (size, _) = self.timed(n)?;
            let take = s.take.as_ref()?;
            let (film, frames) = s.film.clone()?;
            Some(Part { film, frames: frames as i64, voice: take.file.clone().map(|f| (f, LEAD)), lines: captions(&take.words, LEAD, size.seconds) })
        };
        let parts = self.scenes.iter().enumerate().map(part).collect::<Option<Vec<_>>>()?;
        let Plan { board, width, height, rate, .. } = &self.plan;
        Some(Explainer { title: board.title.clone(), width: *width, height: *height, rate: *rate, parts, music: None })
    }
}

#[cfg(test)]
#[path = "maker_tests.rs"]
mod tests;
