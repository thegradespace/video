//! Recording a website for one scene. Claude finds the way step by step while the person watches,
//! then the steps are filmed from the start, as long as the scene's voice. At any time the person can
//! do it with their own hands instead: then nothing of what they do goes to Claude.
//!
//! The website is in a window of its own ([`Visit`], handed in by the desktop app), and what the
//! person can do is on the strip above it.

use std::collections::VecDeque;
use std::path::PathBuf;

use filmcraft_assistant::explainer::{Board, Said};
use filmcraft_assistant::visit::{self as script, MOST_LOOKS, MOST_STEPS, Next, Sight, Step};
use filmcraft_assistant::{Prompt, Still};
use filmcraft_time::FrameRate;

use super::maker::Seen;

/// Where a film goes and how long it is.
#[derive(Clone, Debug)]
pub struct Reel {
    pub path: PathBuf,
    pub frames: u64,
    pub rate: FrameRate,
}

/// What came of something a [`Visit`] was told to do.
#[derive(Clone, Debug)]
pub enum Shown {
    /// What is on the page, as JSON of a [`Sight`], and how it looks.
    Page(String, Seen),
    /// Whether the step could be done.
    Acted(bool),
    /// The film, and how many steps could not be done in it.
    Film(PathBuf, usize),
}

/// A website in a window. A new one opens its address and answers with [`Shown::Page`]. Dropping it
/// closes the window.
pub trait Visit {
    fn poll(&mut self) -> Option<Result<Shown, String>>;
    /// Open the address afresh; answers with the page.
    fn open(&mut self);
    /// Answers with the page as it is now.
    fn look(&mut self);
    fn act(&mut self, step: &Step);
    /// Give the page to the person, or take it back.
    fn hands(&mut self, theirs: bool);
    /// Open the address afresh and film the steps, each at its time.
    fn film(&mut self, steps: Vec<(Step, f64)>, reel: Reel);
    /// Count down and film what the person does.
    fn film_hands(&mut self, reel: Reel);
    /// Seconds until the person's film starts.
    fn counting(&self) -> u32;
    /// How much is filmed, 0 to 1.
    fn part(&self) -> f32;
    fn seen(&self) -> Option<Seen>;
    /// What the strip above the website says, and its buttons.
    fn strip(&mut self, text: &str, buttons: &[&str]);
    /// Which button was pressed, once.
    fn pressed(&mut self) -> Option<usize>;
}

/// How far a website scene is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Site {
    /// Another website is being recorded.
    Waiting,
    Finding,
    /// It is the person's turn, in the website's window.
    Yours,
    Filming(f32),
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// The page is being opened or looked at.
    Look,
    /// Claude is asked.
    Ask,
    /// Steps are being done.
    Act,
    SignIn,
    /// The person has the page; with what to say about how it came to that.
    Yours(Option<String>),
    /// Filming; whether the person does it.
    Film(bool),
    /// The person decides about this film; how many steps are missing in it.
    Check(PathBuf, usize),
}

/// What [`Tour::poll`] wants from its maker.
pub enum Wish {
    /// Ask Claude, and give the answer and this number to [`Tour::answered`].
    Ask(Prompt, Vec<Still>, u64),
    /// The film, and how many pictures it has: a website may need longer than its words.
    Done(PathBuf, u64),
    Failed(String),
}

/// What the tour is for.
pub struct Scene {
    pub board: Board,
    pub n: usize,
    pub seconds: f64,
    pub said: Vec<Said>,
    pub reel: Reel,
    /// Whether Claude can be asked: there is a key.
    pub claude: bool,
}

pub struct Tour {
    pub scene: Scene,
    visit: Box<dyn Visit>,
    stage: Stage,
    sight: Sight,
    /// Done while finding the way.
    steps: Vec<Step>,
    notes: Vec<String>,
    queue: VecDeque<Step>,
    /// After the steps in the queue the way is found.
    last: bool,
    looks: usize,
    /// Counts what was asked, so that a late answer is told from the one waited for.
    asked: u64,
    /// It was filmed again because steps were missing.
    again: bool,
}

fn still(seen: &Seen) -> Option<Still> {
    let rgb: Vec<u8> = seen.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let image = image::RgbImage::from_raw(u32::try_from(seen.width).ok()?, u32::try_from(seen.height).ok()?, rgb)?;
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&image).ok()?;
    Some(Still { clip: "The page".into(), at: 0, jpeg })
}

impl Tour {
    pub fn new(scene: Scene, visit: Box<dyn Visit>) -> Self {
        Self {
            scene,
            visit,
            stage: Stage::Look,
            sight: Sight::default(),
            steps: Vec::new(),
            notes: Vec::new(),
            queue: VecDeque::new(),
            last: false,
            looks: 0,
            asked: 0,
            again: false,
        }
    }

    pub fn at(&self) -> Site {
        match &self.stage {
            Stage::Look | Stage::Ask | Stage::Act => Site::Finding,
            Stage::SignIn | Stage::Yours(_) | Stage::Check(..) => Site::Yours,
            Stage::Film(_) => Site::Filming(self.visit.part()),
        }
    }

    pub fn seen(&self) -> Option<Seen> {
        self.visit.seen()
    }

    fn reel(&self) -> Reel {
        self.scene.reel.clone()
    }

    /// From the first page again, with nothing found yet.
    fn afresh(&mut self) {
        self.steps.clear();
        self.notes.clear();
        self.queue.clear();
        self.looks = 0;
        self.last = false;
        self.again = false;
        self.visit.hands(false);
        self.visit.open();
        self.stage = Stage::Look;
    }

    fn yours(&mut self, why: Option<String>) {
        self.queue.clear();
        self.visit.hands(true);
        self.stage = Stage::Yours(why);
    }

    fn film(&mut self) {
        let rate = self.scene.reel.rate;
        let seconds = self.scene.seconds.max(script::needs(&self.steps));
        self.scene.reel.frames = self.scene.reel.frames.max((seconds * rate.num as f64 / rate.den.max(1) as f64).ceil() as u64);
        let times = script::times(&self.steps, &self.scene.said, seconds);
        self.visit.film(self.steps.iter().cloned().zip(times).collect(), self.reel());
        self.stage = Stage::Film(false);
    }

    /// The way is found, or Claude was asked often enough.
    fn found(&mut self) {
        if self.steps.is_empty() && self.looks >= MOST_LOOKS {
            self.yours(Some(tl!("Claude did not find the way.").into()));
        } else {
            self.film();
        }
    }

    fn ask(&mut self, seen: &Seen) -> Option<Wish> {
        if self.looks >= MOST_LOOKS || self.steps.len() >= MOST_STEPS {
            self.found();
            return None;
        }
        self.looks += 1;
        self.asked += 1;
        let s = &self.scene;
        let prompt = script::look_prompt(&s.board, s.n, s.seconds, &self.sight, &self.steps, &self.notes)?;
        self.stage = Stage::Ask;
        Some(Wish::Ask(prompt, still(seen).into_iter().collect(), self.asked))
    }

    /// Claude's answer to the last [`Wish::Ask`].
    pub fn answered(&mut self, asked: u64, answer: Result<String, String>) -> Option<Wish> {
        // the person took over meanwhile
        if self.stage != Stage::Ask || asked != self.asked {
            return None;
        }
        let read = answer.and_then(|text| script::read_next(&text, &self.sight).map_err(|e| e.message().to_owned()));
        let (next, notes) = match read {
            Ok(read) => read,
            Err(e) => return Some(Wish::Failed(e)),
        };
        self.go(next, notes);
        None
    }

    fn go(&mut self, next: Next, notes: Vec<String>) {
        let refused = !notes.is_empty();
        self.notes.extend(notes);
        if next.sign_in {
            self.visit.hands(true);
            self.stage = Stage::SignIn;
            return;
        }
        if !next.stuck.is_empty() && !next.done {
            return self.yours(Some(next.stuck));
        }
        self.last = next.done && !refused;
        self.queue = next.steps.into();
        self.act();
    }

    /// Do the next step, or go on when there is none.
    fn act(&mut self) {
        match self.queue.front() {
            Some(step) => {
                self.visit.act(step);
                self.stage = Stage::Act;
            }
            None if self.last => self.found(),
            None => {
                self.visit.look();
                self.stage = Stage::Look;
            }
        }
    }

    /// Move on.
    pub fn poll(&mut self) -> Option<Wish> {
        self.say();
        if let Some(button) = self.visit.pressed() {
            return self.press(button);
        }
        match self.visit.poll()? {
            Err(e) => Some(Wish::Failed(e)),
            Ok(Shown::Page(text, seen)) if self.stage == Stage::Look => {
                match serde_json::from_str(&text) {
                    Ok(sight) => self.sight = sight,
                    Err(e) => return Some(Wish::Failed(format!("The website could not be read: {e}"))),
                }
                if self.scene.claude {
                    return self.ask(&seen);
                }
                self.yours(None);
                None
            }
            Ok(Shown::Acted(done)) if self.stage == Stage::Act => {
                if let Some(step) = self.queue.pop_front() {
                    if done {
                        self.steps.push(step);
                    } else {
                        self.notes.push(format!("{} could not be used", step.thing.label));
                        self.queue.clear();
                        self.last = false;
                    }
                }
                self.act();
                None
            }
            Ok(Shown::Film(path, missed)) => match self.stage {
                Stage::Film(false) if missed == 0 => Some(self.done(path)),
                Stage::Film(false) if !self.again => {
                    // a website is not always as quick: once more, before anyone is asked
                    self.again = true;
                    let _ = std::fs::remove_file(path);
                    self.film();
                    None
                }
                Stage::Film(_) => {
                    self.visit.hands(true);
                    self.stage = Stage::Check(path, missed);
                    None
                }
                _ => None,
            },
            Ok(_) => None,
        }
    }

    fn done(&self, path: PathBuf) -> Wish {
        Wish::Done(path, self.scene.reel.frames)
    }

    pub fn press(&mut self, button: usize) -> Option<Wish> {
        match (self.stage.clone(), button) {
            (Stage::Look | Stage::Ask | Stage::Act | Stage::Film(false), _) | (Stage::SignIn, 1) => self.yours(None),
            (Stage::SignIn, _) => self.afresh(),
            (Stage::Yours(_), 0) => {
                self.visit.film_hands(self.reel());
                self.stage = Stage::Film(true);
            }
            (Stage::Yours(_), _) => self.afresh(),
            (Stage::Film(true), _) => self.yours(None),
            (Stage::Check(path, _), 0) => return Some(self.done(path)),
            (Stage::Check(path, _), _) => {
                let _ = std::fs::remove_file(path);
                self.yours(None);
            }
        }
        None
    }

    /// The words said at `t` seconds, for whoever moves along with them.
    fn words(&self, t: f64) -> String {
        let said = &self.scene.said;
        let now = said.iter().rposition(|s| s.t <= t).unwrap_or(0);
        said.iter().skip(now).take(7).map(|s| s.w.as_str()).collect::<Vec<_>>().join(" ")
    }

    fn say(&mut self) {
        let (text, buttons) = self.choices();
        self.visit.strip(&text, &buttons);
    }

    /// What is going on, and what the person can choose; [`Tour::press`] takes the number of a choice.
    pub fn choices(&self) -> (String, Vec<&'static str>) {
        let n = self.scene.n + 1;
        let seconds = self.scene.seconds;
        let by_hand = tl!("Do it myself");
        match &self.stage {
            Stage::Look | Stage::Ask | Stage::Act => {
                (tlf!("Claude is finding the way for scene {n}. It sees the pages it opens. Nothing is recorded yet.", n = n), vec![by_hand])
            }
            Stage::SignIn => (
                tl!("Sign in here, then press Carry on. What you type is not sent. After that, Claude sees the pages it opens.").into(),
                vec![tl!("Carry on"), by_hand],
            ),
            Stage::Yours(why) => {
                let how = tlf!(
                    "Go to where scene {n} should start, then press Record. You have {seconds} seconds. Nothing goes to Claude.",
                    n = n,
                    seconds = seconds.round()
                );
                let text = why.as_ref().map_or(how.clone(), |why| format!("{why} {how}"));
                let mut buttons = vec![tl!("Record")];
                if self.scene.claude {
                    buttons.push(tl!("Let Claude do it"));
                }
                (text, buttons)
            }
            Stage::Film(false) => (tlf!("Recording scene {n}.", n = n), vec![by_hand]),
            Stage::Film(true) => {
                let t = f64::from(self.visit.part()) * seconds;
                let text = match self.visit.counting() {
                    0 => tlf!("Recording, {left} seconds left: “{words}”", left = (seconds - t).ceil(), words = self.words(t)),
                    left => tlf!("Recording starts in {left}. The first words are “{words}”", left = left, words = self.words(0.0)),
                };
                (text, vec![tl!("Stop")])
            }
            Stage::Check(_, 0) => (tl!("Recorded. Use it, or do it again?").into(), vec![tl!("Use it"), tl!("Record again")]),
            Stage::Check(..) => {
                (tl!("The website did not do everything while it was recorded. Use it, or do it yourself?").into(), vec![tl!("Use it"), by_hand])
            }
        }
    }
}
