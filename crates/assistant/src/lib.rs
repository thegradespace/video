//! The Gradespace Video assistant.
//!
//! The app looks through the clips on the user's own computer (speech, matching sound, still
//! pictures) and hands this crate a [`Material`]. [`ask`] sends its words and stills to Claude with
//! the user's request and returns a [`Reply`]: questions, or [`Change`]s from a fixed list. Nothing
//! here touches a film: the engine tries the changes on a copy, the user ticks the ones they want.
//!
//! Video and sound never reach this crate, so they cannot be sent.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

pub mod explainer;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
mod project;
mod prompt;
mod reply;
#[cfg(not(target_arch = "wasm32"))]
pub mod shelf;
pub mod skill;
pub mod sounds;
pub mod visit;

pub use project::{ProjectAsk, plainly};
pub use prompt::{Form, Prompt, prompt};
pub use reply::{
    Backing, Captions, Change, Edge, Edit, Export, Format, Ground, Keep, Lane, Look, Making, Place, Question, Range, Reply, Shape, Shot, Wish, read, schema,
};
pub use skill::Skill;

/// Most still pictures in one request. Anthropic takes 100; the rest is room.
pub const MAX_STILLS: usize = 90;
/// Pixels on a still's longer side: enough to see who speaks and how a shot is framed.
pub const STILL_SIDE: u32 = 512;
/// Most earlier turns of the conversation that are sent again.
pub const MAX_TURNS: usize = 8;

/// A clip of the film, or a file of the project that is not in it. Times are seconds in the film.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// The short name used on both sides: `C1` for a clip in the film, `F1` for a file outside it.
    pub id: String,
    pub name: String,
    pub what: What,
    /// The track it is on, empty for a file outside the film.
    pub track: String,
    pub start: f64,
    pub end: f64,
    /// From when to when its sound is heard now, if it is.
    pub heard: Option<(f64, f64)>,
    /// What there is to know about it besides: a title's words, its speed.
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// One of several cameras that filmed the same moment, lined up with the others.
    Camera,
    Picture,
    Sound,
    /// Words on the picture.
    Title,
    /// A layer that changes everything below it: a look, a zoom.
    Layer,
    /// A file in the project that is not in the film; `picture` tells a video or photo from a sound.
    File {
        picture: bool,
    },
}

/// Something said in the film.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<String>,
    pub text: String,
}

/// What one clip shows at one moment.
#[derive(Clone, PartialEq, Eq)]
pub struct Still {
    pub clip: String,
    /// Tenths of a second in the film.
    pub at: u32,
    pub jpeg: Vec<u8>,
}

impl std::fmt::Debug for Still {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Still({} at {} tenths, {} bytes)", self.clip, self.at, self.jpeg.len())
    }
}

/// Everything about the film that is sent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Material {
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub clips: Vec<Clip>,
    pub lines: Vec<Line>,
    /// Why there are no lines, when that is not because nobody speaks.
    pub no_words: Option<String>,
    pub stills: Vec<Still>,
    /// How the film's captions look, if it has any.
    pub captions: Option<String>,
}

impl Material {
    pub fn words(&self) -> usize {
        self.lines.iter().map(|l| l.text.split_whitespace().count()).sum()
    }

    /// Roughly what sending this costs in US dollars, with a reply of ordinary length: a guide for
    /// the person, not a bill. Prices: [`PRICES_READ`].
    pub fn dollars(&self, prompt: &Prompt) -> f64 {
        let patches = |side: u32| f64::from(side.div_ceil(28));
        let long = self.width.max(self.height).max(1);
        let short = STILL_SIDE * self.width.min(self.height).max(1) / long;
        let pictures = self.stills.len() as f64 * patches(STILL_SIDE) * patches(short.max(1));
        pictures * DOLLARS_IN / 1_000_000.0 + prompt.dollars(5_000.0)
    }
}

/// Claude Opus 5.6, US dollars for a million tokens.
const DOLLARS_IN: f64 = 4.0;
const DOLLARS_OUT: f64 = 20.0;
/// When the prices were read.
pub const PRICES_READ: &str = "29 December 2026";

impl Prompt {
    /// About what the words cost, with a reply of `reply` tokens.
    fn dollars(&self, reply: f64) -> f64 {
        let text = (self.system.len() + self.film.len() + self.request.len()) as f64 / 3.0;
        (text * DOLLARS_IN + reply * DOLLARS_OUT) / 1_000_000.0
    }
}

/// An earlier request in the same conversation and what came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turn {
    pub asked: String,
    pub answered: String,
}

/// Why a request gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NoKey,
    Unauthorised,
    /// Too many requests, or the account is out of credit.
    RateLimited,
    Refused,
    Network,
    /// The answer ran out of room.
    CutOff,
    TooLarge,
    /// The answer could not be used. The detail is for tests and logs of ours, never the panel.
    BadReply(String),
}

impl Error {
    /// A sentence for the panel.
    pub fn message(&self) -> &'static str {
        match self {
            Self::NoKey => "Add your Claude key first.",
            Self::Unauthorised => "Claude did not accept the key. Check it under Claude key.",
            Self::RateLimited => "Claude is busy, or the account has reached its limit. Try again in a minute.",
            Self::Refused => "Claude declined to answer this request.",
            Self::Network => "Claude could not be reached. Check the internet connection and try again.",
            Self::CutOff => "The answer was too long and was cut off. Ask for one thing at a time.",
            Self::TooLarge => "This film is too long to send in one go. Mark a shorter part, or use fewer clips.",
            Self::BadReply(_) => "The answer could not be read. Try again.",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Error {}

/// An API key. It is never printed: `Debug` shows a placeholder, and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().trim().to_owned())
    }

    /// The key itself, for the request header and the keychain only.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Sends one prompt with its stills and returns the reply's text.
pub trait Transport: Send + Sync {
    fn send(&self, key: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<String, Error>;
}

/// Ask for changes to the film `material` describes.
pub fn ask(transport: &dyn Transport, key: Option<&Secret>, material: &Material, prompt: &Prompt) -> Result<Reply, Error> {
    let key = key.filter(|k| !k.is_empty()).ok_or(Error::NoKey)?;
    let text = transport.send(key, prompt, &material.stills)?;
    read(&text, material)
}

#[cfg(test)]
mod tests;
