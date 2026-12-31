//! What Claude may answer, and the checks an answer passes before anyone sees it.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Clip, Error, Material, ProjectAsk, What, sounds};

/// A checked answer. With questions there are no changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    pub say: String,
    pub questions: Vec<Question>,
    pub changes: Vec<Change>,
    /// New things to make. They cost the person money, so they are only ever offered.
    pub make: Vec<Wish>,
    /// Changes left out because they did not fit the film, by title.
    pub dropped: Vec<String>,
    /// The file the person asked for. The app saves it only when they press the button.
    pub export: Option<Export>,
    /// A project to start or save, also only when they press the button.
    pub project: Option<ProjectAsk>,
}

/// A finished film as a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Export {
    pub format: Format,
    /// Lines of the shorter side; `None` is the film's own size.
    pub lines: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Mp4,
    Hevc,
    ProRes,
    Gif,
    Wav,
    Mp3,
}

impl Format {
    pub const ALL: [Self; 6] = [Self::Mp4, Self::Hevc, Self::ProRes, Self::Gif, Self::Wav, Self::Mp3];

    pub fn id(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Hevc => "hevc",
            Self::ProRes => "prores",
            Self::Gif => "gif",
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
        }
    }

    /// Whether the file has a picture.
    pub fn picture(self) -> bool {
        !matches!(self, Self::Wav | Self::Mp3)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Question {
    pub question: String,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub title: String,
    pub why: String,
    pub edit: Edit,
}

/// What a service can make from words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Making {
    Shot,
    Music,
    Sound,
    Voice,
}

/// Something new to make, and where it goes in the film.
#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    pub kind: Making,
    pub title: String,
    pub why: String,
    /// What it shows or sounds like; for a voice, the words it says.
    pub words: String,
    /// Seconds in the film before any change.
    pub at: f64,
    /// How long it is to be; 0 for a voice, which takes as long as its words.
    pub seconds: f64,
    pub db: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Range {
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Shot {
    pub at: f64,
    pub clip: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[default]
    Middle,
    Lower,
    Top,
}

/// A named set of colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Warm,
    Cool,
    Golden,
    Bright,
    Vivid,
    Soft,
    Cinema,
    Contrast,
    Night,
    Mono,
    Sepia,
}

impl Look {
    pub const ALL: [Self; 11] =
        [Self::Warm, Self::Cool, Self::Golden, Self::Bright, Self::Vivid, Self::Soft, Self::Cinema, Self::Contrast, Self::Night, Self::Mono, Self::Sepia];

    pub fn id(self) -> &'static str {
        match self {
            Self::Warm => "warm",
            Self::Cool => "cool",
            Self::Golden => "golden",
            Self::Bright => "bright",
            Self::Vivid => "vivid",
            Self::Soft => "soft",
            Self::Cinema => "cinema",
            Self::Contrast => "contrast",
            Self::Night => "night",
            Self::Mono => "mono",
            Self::Sepia => "sepia",
        }
    }
}

/// The film's outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Wide,
    Upright,
    Square,
    /// 4:5, the tallest a feed shows.
    Portrait,
}

impl Shape {
    pub const ALL: [Self; 4] = [Self::Wide, Self::Upright, Self::Square, Self::Portrait];

    pub fn id(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Upright => "upright",
            Self::Square => "square",
            Self::Portrait => "portrait",
        }
    }

    /// Width to height.
    pub fn sides(self) -> (u32, u32) {
        match self {
            Self::Wide => (16, 9),
            Self::Upright => (9, 16),
            Self::Square => (1, 1),
            Self::Portrait => (4, 5),
        }
    }
}

/// What moving words stand on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Paper,
    Dark,
    /// The accent colour.
    Accent,
    /// The film itself, darkened.
    Film,
}

impl Ground {
    pub const ALL: [Self; 4] = [Self::Paper, Self::Dark, Self::Accent, Self::Film];

    pub fn id(self) -> &'static str {
        match self {
            Self::Paper => "paper",
            Self::Dark => "dark",
            Self::Accent => "accent",
            Self::Film => "film",
        }
    }
}

/// What captions stand on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backing {
    Box,
    Outline,
    Plain,
}

impl Backing {
    pub const ALL: [Self; 3] = [Self::Box, Self::Outline, Self::Plain];

    pub fn id(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Outline => "outline",
            Self::Plain => "plain",
        }
    }
}

/// How captions look. What is `None` stays as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Captions {
    pub place: Option<Place>,
    /// Per cent of the usual size.
    pub size: Option<f64>,
    pub color: Option<[u8; 3]>,
    pub backing: Option<Backing>,
}

/// Where the one to keep in view is: `x` is 0 at the left edge of the clip's own picture, 1 at the right.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Keep {
    pub clip: String,
    pub x: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Picture,
    Sound,
    #[default]
    Both,
}

/// One thing done to the film. Times are seconds in the film before any change; clips are ids of
/// the [`Material`].
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Angles(Vec<Shot>),
    SpeechFrom(String),
    Remove(Vec<Range>),
    Title {
        text: String,
        at: Range,
        place: Place,
    },
    Captions(Captions),
    /// New words, time or place for a title that is in the film.
    ChangeTitle {
        clip: String,
        text: Option<String>,
        at: Option<Range>,
        place: Option<Place>,
    },
    /// Words that appear as they are spoken, in place of the picture.
    MovingWords {
        at: Vec<Range>,
        ground: Ground,
        accent: [u8; 3],
        big: Vec<String>,
    },
    /// `x` and `y` are where to zoom to, 0 to 1 of the frame.
    Zoom {
        at: Range,
        percent: f64,
        x: f64,
        y: f64,
        slow: bool,
    },
    Speed {
        at: Range,
        percent: f64,
    },
    /// With no range, the whole film.
    Look {
        look: Look,
        percent: f64,
        at: Option<Range>,
    },
    Shape {
        shape: Shape,
        keep: Vec<Keep>,
    },
    /// Take a stretch of the film to where `to` is.
    Move {
        from: Range,
        to: f64,
    },
    /// Clips taken off the film without closing a gap.
    TakeOut {
        clips: Vec<String>,
        captions: bool,
    },
    AddSound {
        clip: String,
        at: Range,
        db: f64,
    },
    AddPicture {
        clip: String,
        at: Range,
    },
    EffectSound {
        kind: sounds::Kind,
        at: Range,
    },
    MusicUnder {
        clip: String,
        db: f64,
        fade: f64,
    },
    Volume {
        clip: String,
        db: f64,
    },
    Fade {
        edge: Edge,
        lane: Lane,
        seconds: f64,
    },
    Dissolve {
        at: f64,
        seconds: f64,
    },
}

impl Edit {
    /// The first moment it changes, to show it there.
    pub fn first(&self, film: f64) -> f64 {
        match self {
            Edit::Angles(_)
            | Edit::SpeechFrom(_)
            | Edit::Captions(_)
            | Edit::MusicUnder { .. }
            | Edit::Volume { .. }
            | Edit::Shape { .. }
            | Edit::ChangeTitle { .. }
            | Edit::TakeOut { .. } => 0.0,
            Edit::Zoom { at, .. } | Edit::Speed { at, .. } | Edit::Move { from: at, .. } => at.from,
            Edit::Look { at, .. } => at.map_or(0.0, |r| r.from),
            Edit::MovingWords { at: r, .. } | Edit::Remove(r) => r.first().map_or(0.0, |r| r.from),
            Edit::Title { at, .. } | Edit::AddSound { at, .. } | Edit::AddPicture { at, .. } | Edit::EffectSound { at, .. } => at.from,
            Edit::Fade { edge: Edge::Start, .. } => 0.0,
            Edit::Fade { edge: Edge::End, seconds, .. } => (film - seconds).max(0.0),
            Edit::Dissolve { at, seconds } => (at - seconds / 2.0).max(0.0),
        }
    }
}

const KINDS: [&str; 19] = [
    "angles",
    "speech_from",
    "remove",
    "move",
    "speed",
    "title",
    "captions",
    "moving_words",
    "zoom",
    "look",
    "shape",
    "add_sound",
    "add_picture",
    "effect_sound",
    "music_under",
    "volume",
    "fade",
    "dissolve",
    "take_out",
];

/// Every word `style` may be; which ones fit depends on the kind of change.
fn styles() -> Vec<&'static str> {
    let mut all: Vec<&str> = Look::ALL.iter().map(|x| x.id()).collect();
    all.extend(Shape::ALL.iter().map(|x| x.id()));
    all.extend(Ground::ALL.iter().map(|x| x.id()));
    all.extend(Backing::ALL.iter().map(|x| x.id()));
    all.extend(["slow", "punch"]);
    all
}

/// The JSON schema of an answer, which the service enforces. [`read`] checks again. The service
/// takes at most 24 properties that may be left out, so fields are shared between kinds.
pub fn schema() -> Value {
    let number = || json!({"type": "number"});
    let text = || json!({"type": "string"});
    let object =
        |properties: Value, required: &[&str]| json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    let list = |items: Value| json!({"type": "array", "items": items});
    let ids: Vec<&str> = sounds::Kind::ALL.iter().map(|k| k.id()).collect();
    let change = object(
        json!({
            "kind": {"type": "string", "enum": KINDS},
            "title": text(),
            "why": text(),
            "shots": list(object(json!({"at": number(), "clip": text()}), &["at", "clip"])),
            "ranges": list(object(json!({"from": number(), "to": number()}), &["from", "to"])),
            "clip": text(),
            "text": text(),
            "place": {"type": "string", "enum": ["middle", "lower", "top"]},
            "sound": {"type": "string", "enum": ids},
            "edge": {"type": "string", "enum": ["start", "end"]},
            "lane": {"type": "string", "enum": ["picture", "sound", "both"]},
            "from": number(),
            "to": number(),
            "at": number(),
            "amount": number(),
            "seconds": number(),
            "style": {"type": "string", "enum": styles()},
            "names": list(text()),
            "color": text(),
            "x": number(),
            "y": number(),
            "keep": list(object(json!({"clip": text(), "x": number()}), &["clip", "x"])),
        }),
        &["kind", "title", "why"],
    );
    let formats: Vec<&str> = std::iter::once("none").chain(Format::ALL.iter().map(|f| f.id())).collect();
    let wish = object(
        json!({
            "kind": {"type": "string", "enum": ["shot", "music", "sound", "voice"]},
            "title": text(),
            "why": text(),
            "words": text(),
            "from": number(),
            "seconds": number(),
            "amount": number(),
        }),
        &["kind", "title", "words", "from"],
    );
    object(
        json!({
            "say": text(),
            "questions": list(object(json!({"question": text(), "options": list(text())}), &["question", "options"])),
            "changes": list(change),
            "make": list(wish),
            "export": object(json!({"format": {"type": "string", "enum": formats}, "lines": number()}), &["format", "lines"]),
            "project": object(json!({"do": {"type": "string", "enum": ["none", "new", "save", "new_and_save"]}, "name": text()}), &["do", "name"]),
        }),
        &["say", "questions", "changes", "make", "export", "project"],
    )
}

#[derive(Deserialize)]
struct RawReply {
    #[serde(default)]
    say: String,
    #[serde(default)]
    questions: Vec<Question>,
    #[serde(default)]
    changes: Vec<RawChange>,
    #[serde(default)]
    make: Vec<RawWish>,
    export: Option<RawExport>,
    project: Option<RawProject>,
}

#[derive(Deserialize)]
struct RawProject {
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct RawExport {
    format: String,
    lines: Option<f64>,
}

#[derive(Deserialize)]
struct RawWish {
    kind: Making,
    #[serde(default)]
    title: String,
    #[serde(default)]
    why: String,
    #[serde(default)]
    words: String,
    from: Option<f64>,
    seconds: Option<f64>,
    amount: Option<f64>,
}

#[derive(Deserialize)]
struct RawChange {
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    why: String,
    #[serde(default)]
    shots: Vec<Shot>,
    #[serde(default)]
    ranges: Vec<Range>,
    clip: Option<String>,
    text: Option<String>,
    place: Option<Place>,
    sound: Option<String>,
    edge: Option<Edge>,
    lane: Option<Lane>,
    from: Option<f64>,
    to: Option<f64>,
    at: Option<f64>,
    amount: Option<f64>,
    seconds: Option<f64>,
    style: Option<String>,
    #[serde(default)]
    names: Vec<String>,
    color: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    #[serde(default)]
    keep: Vec<Keep>,
}

/// Longest lists and texts taken from an answer.
const MOST_CHANGES: usize = 40;
const MOST_PIECES: usize = 2000;
const MOST_WISHES: usize = 6;

fn cut(s: &str, most: usize) -> String {
    s.trim().chars().take(most).collect()
}

/// Read an answer, keeping only what fits `film`.
pub fn read(text: &str, film: &Material) -> Result<Reply, Error> {
    let bad = |what: &str| Error::BadReply(what.to_owned());
    // the service returns bare JSON; anything around it is ignored
    let (a, b) = (text.find('{').ok_or_else(|| bad("no JSON"))?, text.rfind('}').ok_or_else(|| bad("no JSON"))?);
    let raw: RawReply = serde_json::from_str(text.get(a..=b).ok_or_else(|| bad("no JSON"))?).map_err(|e| Error::BadReply(e.to_string()))?;
    let mut reply = Reply { say: cut(&raw.say, 1200), ..Reply::default() };
    for q in raw.questions.into_iter().take(3) {
        let options: Vec<String> = q.options.iter().map(|o| cut(o, 120)).filter(|o| !o.is_empty()).take(4).collect();
        if !q.question.trim().is_empty() {
            reply.questions.push(Question { question: cut(&q.question, 300), options });
        }
    }
    if !reply.questions.is_empty() {
        return Ok(reply);
    }
    for c in raw.changes.into_iter().take(MOST_CHANGES) {
        let title = if c.title.trim().is_empty() { c.kind.replace('_', " ") } else { cut(&c.title, 90) };
        let why = cut(&c.why, 300);
        match edit(c, film) {
            Some(edit) => reply.changes.push(Change { title, why, edit }),
            None => reply.dropped.push(title),
        }
    }
    for w in raw.make.into_iter().take(MOST_WISHES) {
        let title = if w.title.trim().is_empty() { cut(&w.words, 60) } else { cut(&w.title, 90) };
        match wish(w, title.clone(), film.seconds) {
            Some(wish) => reply.make.push(wish),
            None => reply.dropped.push(title),
        }
    }
    reply.export = raw.export.and_then(|e| {
        let format = Format::ALL.into_iter().find(|f| f.id() == e.format)?;
        // encoders want even sides
        let lines = e.lines.filter(|l| format.picture() && l.is_finite() && *l >= 1.0).map(|l| (l.clamp(144.0, 2160.0) / 2.0).round() as u32 * 2);
        Some(Export { format, lines })
    });
    reply.project = raw.project.and_then(|p| ProjectAsk::of(&p.what, &p.name));
    if reply.say.is_empty() && reply.changes.is_empty() && reply.make.is_empty() && reply.export.is_none() && reply.project.is_none() {
        return Err(bad("nothing in it"));
    }
    Ok(reply)
}

fn number(v: Option<f64>, usual: f64, low: f64, high: f64) -> f64 {
    v.filter(|v| v.is_finite()).unwrap_or(usual).clamp(low, high)
}

fn wish(w: RawWish, title: String, film: f64) -> Option<Wish> {
    let words = cut(&w.words, 2400);
    if words.is_empty() {
        return None;
    }
    let at = number(w.from, 0.0, 0.0, film.max(0.0));
    let seconds = match w.kind {
        // the service makes 5 or 10 seconds, nothing between
        Making::Shot => {
            if number(w.seconds, 5.0, 0.0, 60.0) > 7.0 {
                10.0
            } else {
                5.0
            }
        }
        Making::Music => number(w.seconds, film - at, 10.0, 360.0).ceil(),
        Making::Sound => number(w.seconds, 5.0, 0.5, 30.0),
        Making::Voice => 0.0,
    };
    Some(Wish { kind: w.kind, title, why: cut(&w.why, 300), words, at, seconds, db: number(w.amount, 0.0, -40.0, 6.0) })
}

fn range(from: Option<f64>, to: Option<f64>, film: f64) -> Option<Range> {
    let (from, to) = (from?.max(0.0), to?.min(film));
    (from.is_finite() && to.is_finite() && to - from >= 0.04).then_some(Range { from, to })
}

/// `#rrggbb`, with or without the `#`.
fn color(s: Option<&str>) -> Option<[u8; 3]> {
    let s = s?.trim().trim_start_matches('#');
    let n = u32::from_str_radix(s, 16).ok().filter(|_| s.len() == 6)?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}

/// The colour of moving words' big words when none is named.
const ACCENT: [u8; 3] = [0xd6, 0x45, 0x2b];

/// Ranges that fit the film, in order, with those that touch joined.
fn ranges(raw: &[Range], film: f64) -> Vec<Range> {
    let mut all: Vec<Range> = raw.iter().take(MOST_PIECES).filter_map(|r| range(Some(r.from), Some(r.to), film)).collect();
    all.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut joined: Vec<Range> = Vec::new();
    for r in all {
        match joined.last_mut() {
            Some(l) if r.from <= l.to => l.to = l.to.max(r.to),
            _ => joined.push(r),
        }
    }
    joined
}

fn edit(c: RawChange, film: &Material) -> Option<Edit> {
    if matches!(c.kind.as_str(), "title" | "captions" | "moving_words" | "zoom" | "look" | "shape" | "speed" | "move" | "take_out") {
        return picture_edit(c, film);
    }
    let find = |id: &Option<String>| -> Option<&Clip> { film.clips.iter().find(|x| Some(x.id.as_str()) == id.as_deref().map(str::trim)) };
    let at = || range(c.from, c.to, film.seconds);
    Some(match c.kind.as_str() {
        "angles" => {
            let mut shots: Vec<Shot> = c.shots.into_iter().take(MOST_PIECES).collect();
            // one unknown camera makes the whole switch wrong, so it is not mended here
            if shots.iter().any(|s| !s.at.is_finite() || !film.clips.iter().any(|x| x.id == s.clip && x.what == What::Camera)) {
                return None;
            }
            shots.retain(|s| s.at < film.seconds);
            shots.sort_by(|a, b| a.at.total_cmp(&b.at));
            shots.first_mut()?.at = 0.0;
            shots.dedup_by(|b, a| a.clip == b.clip);
            Edit::Angles(shots)
        }
        "speech_from" => Edit::SpeechFrom(find(&c.clip).filter(|x| x.what == What::Camera)?.id.clone()),
        "remove" => {
            let joined = ranges(&c.ranges, film.seconds);
            let gone: f64 = joined.iter().map(|r| r.to - r.from).sum();
            // never the whole film
            if joined.is_empty() || gone > film.seconds - 0.5 {
                return None;
            }
            Edit::Remove(joined)
        }
        "add_sound" => {
            let clip = find(&c.clip).filter(|x| x.what == What::File { picture: false })?.id.clone();
            Edit::AddSound { clip, at: at()?, db: number(c.amount, 0.0, -40.0, 12.0) }
        }
        "add_picture" => Edit::AddPicture { clip: find(&c.clip).filter(|x| x.what == What::File { picture: true })?.id.clone(), at: at()? },
        "effect_sound" => Edit::EffectSound { kind: sounds::Kind::from_id(c.sound.as_deref()?)?, at: at()? },
        "music_under" => {
            let clip = find(&c.clip).filter(|x| matches!(x.what, What::Sound | What::File { picture: false }))?.id.clone();
            // "12 dB lower" is sometimes written without the minus
            Edit::MusicUnder { clip, db: -number(c.amount.map(f64::abs), 12.0, 1.0, 40.0), fade: number(c.seconds, 0.5, 0.05, 3.0) }
        }
        "volume" => {
            Edit::Volume { clip: find(&c.clip).filter(|x| !matches!(x.what, What::File { .. }))?.id.clone(), db: number(Some(c.amount?), 0.0, -40.0, 12.0) }
        }
        "fade" => Edit::Fade { edge: c.edge?, lane: c.lane.unwrap_or_default(), seconds: number(c.seconds, 1.0, 0.1, 10.0) },
        "dissolve" => Edit::Dissolve { at: c.at.filter(|t| t.is_finite() && *t > 0.0 && *t < film.seconds)?, seconds: number(c.seconds, 0.5, 0.1, 5.0) },
        _ => return None,
    })
}

/// The kinds that change what is seen, or when.
fn picture_edit(c: RawChange, film: &Material) -> Option<Edit> {
    let at = range(c.from, c.to, film.seconds);
    let style = c.style.as_deref().unwrap_or_default();
    let percent = |usual: f64, low: f64, high: f64| number(c.amount, usual, low, high);
    let share = |v: Option<f64>| number(v, 50.0, 0.0, 100.0) / 100.0;
    Some(match c.kind.as_str() {
        "title" => {
            let text = c.text.as_deref().map(|t| cut(t, 160)).filter(|t| !t.is_empty());
            let id = c.clip.as_deref().map(str::trim).filter(|id| !id.is_empty());
            match id {
                Some(id) => {
                    let clip = film.clips.iter().find(|x| x.id == id && x.what == What::Title)?.id.clone();
                    if text.is_none() && at.is_none() && c.place.is_none() {
                        return None;
                    }
                    Edit::ChangeTitle { clip, text, at, place: c.place }
                }
                None => Edit::Title { text: text?, at: at?, place: c.place.unwrap_or_default() },
            }
        }
        "captions" if !film.lines.is_empty() || film.captions.is_some() => Edit::Captions(Captions {
            place: c.place,
            size: c.amount.filter(|a| a.is_finite()).map(|a| a.clamp(50.0, 250.0)),
            color: color(c.color.as_deref()),
            backing: Backing::ALL.into_iter().find(|b| b.id() == style),
        }),
        "moving_words" => {
            let mut at: Vec<Range> = ranges(&c.ranges, film.seconds);
            if at.is_empty() {
                at.extend(range(c.from, c.to, film.seconds));
            }
            // words nobody says cannot be shown as they are spoken
            at.retain(|r| film.lines.iter().any(|l| l.start < r.to && l.end > r.from));
            if at.is_empty() {
                return None;
            }
            let ground = Ground::ALL.into_iter().find(|g| g.id() == style).unwrap_or(Ground::Paper);
            let big = c.names.iter().map(|w| cut(w, 40)).filter(|w| !w.is_empty()).take(200).collect();
            Edit::MovingWords { at, ground, accent: color(c.color.as_deref()).unwrap_or(ACCENT), big }
        }
        "zoom" => Edit::Zoom { at: at?, percent: percent(115.0, 102.0, 400.0), x: share(c.x), y: share(c.y), slow: style != "punch" },
        "speed" => {
            let percent = number(Some(c.amount?), 100.0, 10.0, 1000.0);
            if (percent - 100.0).abs() < 0.5 {
                return None;
            }
            Edit::Speed { at: at?, percent }
        }
        "look" => Edit::Look {
            look: Look::ALL.into_iter().find(|l| l.id() == style)?,
            percent: percent(100.0, 5.0, 100.0),
            // times that do not fit are a mistake; no times is the whole film
            at: if c.from.is_some() || c.to.is_some() { Some(at?) } else { None },
        },
        "shape" => {
            let known = |k: &Keep| k.x.is_finite() && film.clips.iter().any(|x| x.id == k.clip && matches!(x.what, What::Camera | What::Picture));
            let keep = c.keep.into_iter().filter(known).map(|k| Keep { x: k.x.clamp(0.0, 100.0) / 100.0, ..k }).collect();
            Edit::Shape { shape: Shape::ALL.into_iter().find(|s| s.id() == style)?, keep }
        }
        "move" => {
            let (from, to) = (at?, c.at.filter(|t| t.is_finite())?.clamp(0.0, film.seconds));
            // inside itself is nowhere
            if to >= from.from && to <= from.to {
                return None;
            }
            Edit::Move { from, to }
        }
        "take_out" => {
            let captions = film.captions.is_some() && c.names.iter().any(|n| n.trim() == "captions");
            let mut clips: Vec<String> = c.names.iter().map(|n| n.trim().to_owned()).filter(|n| n != "captions").collect();
            clips.extend(c.clip.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()));
            let known = |id: &String| film.clips.iter().any(|x| x.id == *id && !matches!(x.what, What::File { .. }));
            if !clips.iter().all(known) || (clips.is_empty() && !captions) {
                return None;
            }
            Edit::TakeOut { clips, captions }
        }
        _ => return None,
    })
}
