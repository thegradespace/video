//! What Claude may answer, and the checks an answer passes before anyone sees it.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Clip, Error, Material, What, sounds};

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
    Title { text: String, at: Range, place: Place },
    Captions,
    AddSound { clip: String, at: Range, db: f64 },
    AddPicture { clip: String, at: Range },
    EffectSound { kind: sounds::Kind, at: Range },
    MusicUnder { clip: String, db: f64, fade: f64 },
    Volume { clip: String, db: f64 },
    Fade { edge: Edge, lane: Lane, seconds: f64 },
    Dissolve { at: f64, seconds: f64 },
}

impl Edit {
    /// The first moment it changes, to show it there.
    pub fn first(&self, film: f64) -> f64 {
        match self {
            Edit::Angles(_) | Edit::SpeechFrom(_) | Edit::Captions | Edit::MusicUnder { .. } | Edit::Volume { .. } => 0.0,
            Edit::Remove(r) => r.first().map_or(0.0, |r| r.from),
            Edit::Title { at, .. } | Edit::AddSound { at, .. } | Edit::AddPicture { at, .. } | Edit::EffectSound { at, .. } => at.from,
            Edit::Fade { edge: Edge::Start, .. } => 0.0,
            Edit::Fade { edge: Edge::End, seconds, .. } => (film - seconds).max(0.0),
            Edit::Dissolve { at, seconds } => (at - seconds / 2.0).max(0.0),
        }
    }
}

const KINDS: [&str; 12] =
    ["angles", "speech_from", "remove", "title", "captions", "add_sound", "add_picture", "effect_sound", "music_under", "volume", "fade", "dissolve"];

/// The JSON schema of an answer, which the service enforces. [`read`] checks again.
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
        }),
        &["kind", "title", "why"],
    );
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
        }),
        &["say", "questions", "changes", "make"],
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
    if reply.say.is_empty() && reply.changes.is_empty() && reply.make.is_empty() {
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

fn edit(c: RawChange, film: &Material) -> Option<Edit> {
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
            let mut ranges: Vec<Range> = c.ranges.iter().take(MOST_PIECES).filter_map(|r| range(Some(r.from), Some(r.to), film.seconds)).collect();
            ranges.sort_by(|a, b| a.from.total_cmp(&b.from));
            let mut joined: Vec<Range> = Vec::new();
            for r in ranges {
                match joined.last_mut() {
                    Some(l) if r.from <= l.to => l.to = l.to.max(r.to),
                    _ => joined.push(r),
                }
            }
            let gone: f64 = joined.iter().map(|r| r.to - r.from).sum();
            // never the whole film
            if joined.is_empty() || gone > film.seconds - 0.5 {
                return None;
            }
            Edit::Remove(joined)
        }
        "title" => {
            let text = cut(c.text.as_deref()?, 160);
            if text.is_empty() {
                return None;
            }
            Edit::Title { text, at: at()?, place: c.place.unwrap_or_default() }
        }
        "captions" if !film.lines.is_empty() => Edit::Captions,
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
