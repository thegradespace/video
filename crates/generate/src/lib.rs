//! Generated video, music, sound effects and voice, with the user's own accounts.
//!
//! Every request costs the user money, so these rules hold throughout:
//!
//! - **Nothing is sent without a [`Request`] the user confirmed**; [`Request::price`] says what is
//!   known about its cost beforehand.
//! - **A request is sent once.** A failed submit is reported, never repeated: the service may have
//!   accepted (and charged) it before the connection broke.
//! - **An accepted job is written down** ([`Ticket`]) before waiting for it, so quitting the app
//!   does not lose something already paid for; [`resume`] fetches it later.
//! - **Keys** live in the operating system's keychain ([`keys`]), go only to the service they
//!   belong to, and are left out of `Debug` output, tickets and messages.
//! - **Pictures** travel inside the request, not through a service's public file store.

mod job;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
mod live;
#[cfg(test)]
mod tests;

pub use job::{Control, Ticket, Transport, pending, resume, run, voices};
#[cfg(not(target_arch = "wasm32"))]
pub use live::Https;

/// A secret that does not show itself in logs.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().trim().to_owned())
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Provider {
    Fal,
    Kie,
    ElevenLabs,
}

impl Provider {
    pub const ALL: [Provider; 3] = [Provider::Fal, Provider::Kie, Provider::ElevenLabs];

    pub fn id(self) -> &'static str {
        match self {
            Provider::Fal => "fal",
            Provider::Kie => "kie",
            Provider::ElevenLabs => "elevenlabs",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Provider::Fal => "fal",
            Provider::Kie => "kie.ai",
            Provider::ElevenLabs => "ElevenLabs",
        }
    }
    /// What the key is for, shown beside its field.
    pub fn makes(self) -> &'static str {
        match self {
            Provider::Fal => "Video, and photos into moving shots",
            Provider::Kie => "Music",
            Provider::ElevenLabs => "Voice and sound effects",
        }
    }
    /// Where the user makes a key.
    pub fn keys_page(self) -> &'static str {
        match self {
            Provider::Fal => "https://fal.ai/dashboard/keys",
            Provider::Kie => "https://kie.ai/api-key",
            Provider::ElevenLabs => "https://elevenlabs.io/app/settings/api-keys",
        }
    }
}

/// A picture to bring to life: encoded bytes, already made small enough to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.mime, self.bytes.len())
    }
}

/// The largest picture that is put in a request.
pub const MAX_PICTURE: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Wide,
    Upright,
    Square,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Wide, Shape::Upright, Shape::Square];

    pub fn ratio(self) -> &'static str {
        match self {
            Shape::Wide => "16:9",
            Shape::Upright => "9:16",
            Shape::Square => "1:1",
        }
    }
    /// The shape nearest to a frame of this size.
    pub fn of(width: u32, height: u32) -> Self {
        match f64::from(width) / f64::from(height.max(1)) {
            r if r > 1.2 => Shape::Wide,
            r if r < 0.83 => Shape::Upright,
            _ => Shape::Square,
        }
    }
}

/// One thing to make.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// A 5 or 10 second shot from words, or from a picture and words.
    Video {
        prompt: String,
        picture: Option<Picture>,
        long: bool,
        shape: Shape,
    },
    /// A backing track without singing.
    Music {
        style: String,
        title: String,
        seconds: u32,
    },
    Sound {
        text: String,
        seconds: Option<f32>,
    },
    Voice {
        text: String,
        voice: String,
    },
}

/// What is known about a request's cost before sending it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Price {
    /// US dollars, from the service's published price on [`PRICES_READ`].
    About(f64),
    /// Paid in the service's own credits, by plan: the number of characters it is counted by.
    CreditsByLength(usize),
    /// Paid in the service's own credits.
    Credits,
}

/// When the prices here were last read on the services' own pages.
pub const PRICES_READ: &str = "2026-12-23";

impl Request {
    pub fn provider(&self) -> Provider {
        match self {
            Request::Video { .. } => Provider::Fal,
            Request::Music { .. } => Provider::Kie,
            Request::Sound { .. } | Request::Voice { .. } => Provider::ElevenLabs,
        }
    }

    pub fn price(&self) -> Price {
        match self {
            // 0.35 for five seconds and 0.07 for each one after
            Request::Video { long, .. } => Price::About(if *long { 0.70 } else { 0.35 }),
            Request::Music { .. } | Request::Sound { .. } => Price::Credits,
            Request::Voice { text, .. } => Price::CreditsByLength(text.trim().chars().count()),
        }
    }

    /// Why the request cannot be sent, in words for the user.
    pub fn problem(&self) -> Option<String> {
        let long = |text: &str, most: usize| {
            let n = text.trim().chars().count();
            (n > most).then(|| format!("The text is {n} characters long; the most is {most}."))
        };
        match self {
            Request::Video { prompt, picture, .. } => {
                if prompt.trim().is_empty() {
                    return Some("Describe the shot first.".into());
                }
                if picture.as_ref().is_some_and(|p| p.bytes.len() > MAX_PICTURE) {
                    return Some("The picture is too large to send.".into());
                }
                long(prompt, 2500)
            }
            Request::Music { style, title, seconds } => {
                if style.trim().is_empty() {
                    return Some("Describe the music first.".into());
                }
                if !(10..=360).contains(seconds) {
                    return Some("Music can be 10 to 360 seconds long.".into());
                }
                long(style, 1000).or_else(|| long(title, 80))
            }
            Request::Sound { text, seconds } => {
                if text.trim().is_empty() {
                    return Some("Describe the sound first.".into());
                }
                if seconds.is_some_and(|s| !(0.5..=30.0).contains(&s)) {
                    return Some("A sound effect can be half a second to 30 seconds long.".into());
                }
                long(text, 1000)
            }
            Request::Voice { text, voice } => {
                if text.trim().is_empty() {
                    return Some("Write what the voice should say first.".into());
                }
                if voice.is_empty() || !voice.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Some("Choose a voice first.".into());
                }
                long(text, 5000)
            }
        }
    }

    /// A short name for the file, from the words of the request.
    pub fn file_stem(&self) -> String {
        let (kind, words) = match self {
            Request::Video { prompt, .. } => ("Shot", prompt),
            Request::Music { style, title, .. } => ("Music", if title.trim().is_empty() { style } else { title }),
            Request::Sound { text, .. } => ("Sound", text),
            Request::Voice { text, .. } => ("Voice", text),
        };
        let clean: String = words.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        let mut stem = kind.to_owned();
        for word in clean.split_whitespace().take(6) {
            if stem.chars().count() + word.chars().count() > 48 {
                break;
            }
            stem.push(' ');
            stem.push_str(word);
        }
        stem
    }
}

/// A voice of the user's ElevenLabs account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    pub id: String,
    pub name: String,
}
