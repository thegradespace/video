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
//! - **Pictures and clips** travel inside the request, not through a service's public file store,
//!   and fal is asked to delete what it made after [`KEPT_DAYS`] days: by default its files stay
//!   readable for anyone with their address.

mod job;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
mod live;
#[cfg(test)]
mod tests;

pub use job::{Control, Speech, Spoken, Ticket, Transport, pending, resume, run, speak, voices};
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

/// The largest film of a clip that is put in a request, before it is encoded as text. The sound
/// service takes 8 MB of text.
pub const MAX_SOUND_CLIP: usize = 5_800_000;
pub const MAX_CLIP: usize = 16 * 1024 * 1024;
/// How long fal keeps a finished file: long enough to fetch it later from Waiting.
pub const KEPT_DAYS: u32 = 7;

/// A silent film of one clip, H.264 in MP4. Its bytes are filled in when the request is sent.
#[derive(Clone, Default, PartialEq)]
pub struct Clip {
    pub bytes: Vec<u8>,
    pub seconds: f64,
}

impl std::fmt::Debug for Clip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Clip({:.2} s, {} bytes)", self.seconds, self.bytes.len())
    }
}

/// Something light filmed on black, to lay over a clip with the Screen blend mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Overlay {
    #[default]
    Smoke,
    Dust,
    LightLeak,
    Sparks,
    Rain,
    Snow,
    Own,
}

impl Overlay {
    pub const ALL: [Overlay; 7] = [Overlay::Smoke, Overlay::Dust, Overlay::LightLeak, Overlay::Sparks, Overlay::Rain, Overlay::Snow, Overlay::Own];

    pub fn id(self) -> &'static str {
        match self {
            Overlay::Smoke => "smoke",
            Overlay::Dust => "dust",
            Overlay::LightLeak => "lightLeak",
            Overlay::Sparks => "sparks",
            Overlay::Rain => "rain",
            Overlay::Snow => "snow",
            Overlay::Own => "own",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Overlay::Smoke => "Smoke",
            Overlay::Dust => "Floating dust",
            Overlay::LightLeak => "Light leak",
            Overlay::Sparks => "Sparks",
            Overlay::Rain => "Rain",
            Overlay::Snow => "Snow",
            Overlay::Own => "Something else",
        }
    }
    fn picture(self) -> &'static str {
        match self {
            Overlay::Smoke => "Thin white smoke drifting slowly upwards",
            Overlay::Dust => "Tiny out-of-focus dust particles floating slowly, softly lit from the side",
            Overlay::LightLeak => "Soft warm orange and red film light leaks glowing and drifting in from the edges",
            Overlay::Sparks => "Small glowing orange sparks and embers rising slowly",
            Overlay::Rain => "Fine rain falling, backlit streaks",
            Overlay::Snow => "Soft white snowflakes falling slowly at different depths",
            Overlay::Own => "",
        }
    }
    /// The whole description. Black and a still camera are what make it fit over a clip.
    pub(crate) fn prompt(self, words: &str) -> String {
        let what = [self.picture(), words.trim().trim_end_matches('.')].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        format!(
            "{what}. Isolated on a pure solid black background, nothing else in the picture, no ground, no people, no text. Locked-off camera, visual effects overlay footage."
        )
    }
}

/// How sharp a changed clip comes back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sharpness {
    Hd,
    #[default]
    FullHd,
}

impl Sharpness {
    pub fn id(self) -> &'static str {
        match self {
            Sharpness::Hd => "720p",
            Sharpness::FullHd => "1080p",
        }
    }
    /// US dollars for a second of the result; the clip that is sent is charged as well, which
    /// makes it twice this.
    fn rate(self) -> f64 {
        match self {
            Sharpness::Hd => 0.094,
            Sharpness::FullHd => 0.141,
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
    /// Smoke, rain and the like on black, to lay over a clip.
    Overlay {
        overlay: Overlay,
        /// What to add to the ready-made description; all of it for [`Overlay::Own`].
        words: String,
        long: bool,
        shape: Shape,
    },
    /// Sound effects that follow what happens in a clip.
    ClipSound {
        clip: Clip,
        words: String,
    },
    /// A clip in a new version.
    ClipChange {
        clip: Clip,
        words: String,
        sharpness: Sharpness,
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
pub const PRICES_READ: &str = "2026-12-24";

impl Request {
    pub fn provider(&self) -> Provider {
        match self {
            Request::Video { .. } | Request::Overlay { .. } | Request::ClipSound { .. } | Request::ClipChange { .. } => Provider::Fal,
            Request::Music { .. } => Provider::Kie,
            Request::Sound { .. } | Request::Voice { .. } => Provider::ElevenLabs,
        }
    }

    pub fn price(&self) -> Price {
        match self {
            // 0.35 for five seconds and 0.07 for each one after
            Request::Video { long, .. } | Request::Overlay { long, .. } => Price::About(if *long { 0.70 } else { 0.35 }),
            Request::ClipSound { clip, .. } => Price::About(0.02 * clip.seconds),
            Request::ClipChange { clip, sharpness, .. } => Price::About(2.0 * sharpness.rate() * clip.seconds),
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
            Request::Overlay { overlay, words, .. } => {
                if *overlay == Overlay::Own && words.trim().is_empty() {
                    return Some("Describe the effect first.".into());
                }
                long(words, 1000)
            }
            Request::ClipSound { clip, words } => {
                if !(1.0..=30.5).contains(&clip.seconds) {
                    return Some("Sound can be matched to a clip of 1 to 30 seconds. Trim or cut the clip first.".into());
                }
                if clip.bytes.len() > MAX_SOUND_CLIP {
                    return Some("The clip is too large to send. Cut it into shorter pieces.".into());
                }
                long(words, 1000)
            }
            Request::ClipChange { clip, words, .. } => {
                if words.trim().is_empty() {
                    return Some("Describe the change first.".into());
                }
                if !(3.0..=10.5).contains(&clip.seconds) {
                    return Some("A clip of 3 to 10 seconds can be changed. Trim or cut the clip first.".into());
                }
                if clip.bytes.len() > MAX_CLIP {
                    return Some("The clip is too large to send. Cut it into shorter pieces.".into());
                }
                long(words, 2500)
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
            Request::Video { prompt, .. } => ("Shot", prompt.as_str()),
            Request::Overlay { overlay: Overlay::Own, words, .. } => ("Effect", words.as_str()),
            Request::Overlay { overlay, .. } => ("Effect", overlay.label()),
            Request::ClipSound { words, .. } => ("Matched sound", words.as_str()),
            Request::ClipChange { words, .. } => ("Changed", words.as_str()),
            Request::Music { style, title, .. } => ("Music", if title.trim().is_empty() { style.as_str() } else { title.as_str() }),
            Request::Sound { text, .. } => ("Sound", text.as_str()),
            Request::Voice { text, .. } => ("Voice", text.as_str()),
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
