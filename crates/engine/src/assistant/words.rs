//! Moving words: what is said fills the frame, each word as it is spoken.

use filmcraft_assistant::{Ground, Range};
use filmcraft_edit::transcript::SeqWord;
use filmcraft_geom::Vec2;
use filmcraft_project::graphic::{ensure_layer_uids, new_shape_layer, new_text_layer};
use filmcraft_project::keyframe::Interpolation;
use filmcraft_project::{ClipId, EffectInstance, Param, ParamValue, TrackId};
use filmcraft_text::layout::{TextStyle, measure};
use filmcraft_time::{FrameRate, Tick, TimeRange};
use serde_json::json;

use super::other;
use super::picture::WORDS;
use super::run::Hands;
use crate::Result;

/// Most words shown at once, and in an upright frame.
const PAGE: usize = 12;
const PAGE_UPRIGHT: usize = 9;
/// A pause this long (seconds) begins a new page.
const BREATH: f64 = 0.6;
/// How long a word takes to land, and how much before it is spoken it starts.
const LAND: f64 = 0.16;
const EARLY: f64 = 0.06;
/// Big words against the others.
const BIG: f64 = 1.75;

type Rgb = [u8; 3];

const INK: Rgb = [0x1d, 0x1a, 0x17];
const LIGHT: Rgb = [0xf6, 0xf2, 0xea];
const WHITE: Rgb = [0xff; 3];

/// The colours of a page: what it stands on, its words and its big words.
fn colours(ground: Ground, accent: Rgb) -> (Rgb, Rgb, Rgb) {
    let (on, ink) = match ground {
        Ground::Paper => (LIGHT, INK),
        Ground::Dark | Ground::Film => ([0x12, 0x12, 0x14], LIGHT),
        Ground::Accent => (accent, if contrast(accent, WHITE) >= contrast(accent, INK) { WHITE } else { INK }),
    };
    // a big word has to be readable too
    let big = if contrast(accent, on) >= 3.0 { accent } else { ink };
    (on, ink, big)
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let light = |c: Rgb| {
        let [r, g, b] = c.map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn paint(c: Rgb) -> ParamValue {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    ParamValue::Color([r, g, b, 1.0])
}

fn bare(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Break words into pages: at the end of a sentence, at a pause, and when a page is full.
fn pages(words: &[SeqWord], most: usize) -> Vec<&[SeqWord]> {
    let mut out = Vec::new();
    let mut from = 0;
    for (n, pair) in words.windows(2).enumerate() {
        let [a, b] = pair else { continue };
        let count = n + 1 - from;
        let ends = |marks: &[char]| a.text.trim_end().ends_with(marks);
        let pause = (b.start - a.end).seconds() >= BREATH;
        let sentence = count >= 3 && ends(&['.', '?', '!', '…']);
        let clause = count * 3 >= most * 2 && ends(&[',', ';', ':']);
        if count >= most || pause || sentence || clause {
            out.extend(words.get(from..=n));
            from = n + 1;
        }
    }
    out.extend(words.get(from..).filter(|w| !w.is_empty()));
    out
}

/// A word on its page.
#[derive(Debug, Clone, PartialEq)]
struct Placed {
    text: String,
    big: bool,
    size: f64,
    /// Left end of its line on the page.
    x: f64,
    y: f64,
}

fn face(big: bool, ground: Ground) -> (&'static str, &'static str) {
    match (big, ground) {
        (false, Ground::Paper) => ("Noto Serif", "Regular"),
        (false, _) => ("Inter", "Medium"),
        (true, _) => ("Inter", "Bold"),
    }
}

/// Lay words out as lines in the middle of the frame, as large as fits.
fn set(words: &[(String, bool)], (w, h): (f64, f64), ground: Ground) -> Vec<Placed> {
    let (room, tall) = (w * 0.8, h * 0.7);
    let mut size = w.min(h) * 0.1;
    loop {
        let width = |t: &str, big: bool| {
            let (family, style) = face(big, ground);
            let style = TextStyle { family: family.into(), style: style.into(), size: 100.0, ..TextStyle::default() };
            f64::from(measure(t, &style)) / 100.0 * if big { size * BIG } else { size }
        };
        let mut lines: Vec<Vec<Placed>> = vec![Vec::new()];
        let mut x = 0.0;
        let mut widest: f64 = 0.0;
        for (text, big) in words {
            let long = width(text, *big);
            if x > 0.0 && x + long > room {
                lines.push(Vec::new());
                x = 0.0;
            }
            if let Some(l) = lines.last_mut() {
                l.push(Placed { text: text.clone(), big: *big, size: if *big { size * BIG } else { size }, x, y: 0.0 });
            }
            widest = widest.max(x + long);
            x += long + size * 0.3;
        }
        let heights: Vec<f64> = lines.iter().map(|l| l.iter().map(|p| p.size).fold(0.0, f64::max) * 1.12).collect();
        let all: f64 = heights.iter().sum();
        if (all <= tall && widest <= room) || size < 8.0 {
            let left = (w - room) / 2.0;
            let mut top = (h - all) / 2.0;
            for (l, high) in lines.iter_mut().zip(heights) {
                for p in l.iter_mut() {
                    p.x += left;
                    p.y = top + high * 0.8;
                }
                top += high;
            }
            return lines.into_iter().flatten().collect();
        }
        size *= 0.93;
    }
}

/// One word as a text layer that lands at `at`, a time of the clip.
fn layer(p: &Placed, at: Tick, ground: Ground, ink: Rgb) -> EffectInstance {
    let mut e = new_text_layer(&p.text, Vec2::new(p.x, p.y), p.size);
    let (family, style) = face(p.big, ground);
    let mut put = |key: &str, v: ParamValue| e.params.insert(key.into(), Param::new(v));
    put("font", ParamValue::Text(family.into()));
    put("font_style", ParamValue::Text(style.into()));
    put("fill_color", paint(ink));
    if ground == Ground::Film {
        put("shadow", ParamValue::Bool(true));
        put("shadow_distance", ParamValue::Float(0.0));
        put("shadow_blur", ParamValue::Float(p.size * 0.3));
    }
    let start = at - Tick::from_seconds_f64(EARLY);
    if start > Tick::ZERO {
        let end = start + Tick::from_seconds_f64(LAND);
        let keys = |from: ParamValue, to: ParamValue| {
            let mut k = Param::new(to.clone());
            k.put_keyframe(start, from);
            k.put_keyframe(end, to);
            for f in &mut k.keyframes {
                f.interp = Interpolation::EaseOut;
            }
            k
        };
        e.params.insert("opacity".into(), keys(ParamValue::Float(0.0), ParamValue::Float(100.0)));
        let low = Vec2::new(p.x, p.y + p.size * 0.22);
        e.params.insert("position".into(), keys(ParamValue::Vec2(low), ParamValue::Vec2(Vec2::new(p.x, p.y))));
    }
    e
}

/// When each page shows: from its first word to the next page's, inside `whole`.
fn times(pages: &[&[SeqWord]], whole: TimeRange, rate: FrameRate) -> Vec<TimeRange> {
    let begins = |n: usize| -> Tick {
        let first = pages.get(n).and_then(|p| p.first()).map_or(whole.end(), |w| w.start - Tick::from_seconds_f64(EARLY));
        if n == 0 { whole.start } else { rate.snap(first).clamp(whole.start, whole.end()) }
    };
    (0..pages.len()).map(|n| TimeRange::from_bounds(begins(n), begins(n + 1).max(begins(n)))).collect()
}

impl Hands<'_> {
    pub(super) fn moving_words(&mut self, at: &[Range], ground: Ground, accent: Rgb, big: &[String]) -> Result<()> {
        let rate = self.s.sequence_rate();
        let words = crate::transcript::sequence_words(&self.s);
        let q = self.film()?;
        let frame = (f64::from(q.settings.width), f64::from(q.settings.height));
        let most = if frame.1 > frame.0 { PAGE_UPRIGHT } else { PAGE };
        let big: Vec<String> = big.iter().flat_map(|w| w.split_whitespace()).map(bare).filter(|w| !w.is_empty()).collect();
        let mut work: Vec<(TimeRange, Vec<SeqWord>)> = Vec::new();
        // a stretch that was cut out leaves nothing to show
        for whole in at.iter().filter_map(|r| self.now(*r).ok()) {
            let middle = |w: &SeqWord| Tick((w.start.0 + w.end.0) / 2);
            let mut said: Vec<SeqWord> = words.iter().filter(|w| whole.contains(middle(w)) && !w.text.trim().is_empty()).cloned().collect();
            said.sort_by_key(|w| w.start);
            let pages = pages(&said, most);
            let shown = times(&pages, whole, rate);
            work.extend(shown.into_iter().zip(pages.iter().map(|p| p.to_vec())).filter(|(r, _)| r.duration > Tick::ZERO));
        }
        if work.is_empty() {
            return Err(other("nobody speaks there"));
        }
        let free = q.video_tracks.last().filter(|t| t.name == WORDS && !t.locked && !t.items.iter().any(|i| work.iter().any(|w| w.0.overlaps(&i.range()))));
        let track = match free.map(|t| t.id) {
            Some(t) => t,
            None => {
                let added = self.s.execute("sequence.addTracks", json!({"video": 1, "audio": 0, "videoAfter": q.video_tracks.len()}))?;
                added["video"][0].as_u64().map(TrackId).ok_or_else(|| other("no track could be added"))?
            }
        };
        let (on, ink, loud) = colours(ground, accent);
        for (range, said) in work {
            let made =
                self.s.execute("graphics.newText", json!({"text": WORDS, "newClip": true, "time": range.start.0, "seconds": range.duration.seconds()}))?;
            let id = made["clip"].as_u64().map(ClipId).ok_or_else(|| other("the words could not be added"))?;
            let texts: Vec<(String, bool)> = said.iter().map(|w| (w.text.trim().to_owned(), big.contains(&bare(&w.text)))).collect();
            let placed = set(&texts, frame, ground);
            self.s.edit_sequence("Moving Words", |q, _, _| {
                let mut clip = None;
                for t in &mut q.video_tracks {
                    if let Some(n) = t.items.iter().position(|i| i.id == id) {
                        clip = Some(t.items.remove(n));
                    }
                }
                let mut clip = clip.ok_or_else(|| other("the words could not be added"))?;
                (clip.start, clip.duration) = (range.start, range.duration);
                clip.name = WORDS.into();
                let first = clip.effects.iter().position(filmcraft_project::graphic::is_layer).unwrap_or(0);
                clip.effects.retain(|e| !filmcraft_project::graphic::is_layer(e));
                let mut back = new_shape_layer(0, Vec2::new(frame.0 / 2.0, frame.1 / 2.0), Vec2::new(frame.0, frame.1), Vec::new());
                back.params.insert("name".into(), Param::new(ParamValue::Text("Background".into())));
                back.params.insert("fill_color".into(), Param::new(paint(on)));
                if ground == Ground::Film {
                    back.params.insert("opacity".into(), Param::new(ParamValue::Float(55.0)));
                }
                let mut layers = vec![back];
                layers.extend(
                    placed
                        .iter()
                        .zip(&said)
                        .map(|(p, w)| layer(p, clip.source_in + (w.start - range.start).max(Tick::ZERO), ground, if p.big { loud } else { ink })),
                );
                clip.effects.splice(first..first, layers);
                ensure_layer_uids(&mut clip.effects);
                let t = q.track_mut(track).ok_or_else(|| other("no track could be added"))?;
                t.name = WORDS.into();
                t.enabled = true;
                t.items.push(clip);
                t.sort();
                Ok(())
            })?;
        }
        // tracks made on the way to this one
        self.s.edit_sequence("Tidy Tracks", |q, _, _| {
            q.video_tracks.retain(|t| t.id == track || !t.items.is_empty() || self.study.knows(t.id));
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_fit_the_frame_and_stay_readable() {
        let words: Vec<(String, bool)> =
            "Nothing worth having comes without extraordinary, unreasonable patience".split(' ').map(|w| (w.to_owned(), w == "patience")).collect();
        for frame in [(1920.0, 1080.0), (1080.0, 1920.0), (640.0, 640.0)] {
            let placed = set(&words, frame, Ground::Paper);
            assert_eq!(placed.len(), words.len());
            assert!(placed.iter().all(|p| p.x >= frame.0 * 0.09 && p.y > frame.1 * 0.1 && p.y < frame.1 * 0.9), "{placed:?}");
            let big = placed.iter().find(|p| p.big).unwrap();
            assert!(big.size > placed[0].size);
        }
        for accent in [[0xff, 0xee, 0x00], [0xd6, 0x45, 0x2b], [0x10, 0x10, 0x20]] {
            for g in Ground::ALL {
                let (on, ink, big) = colours(g, accent);
                assert!(contrast(on, ink) >= 4.0 && contrast(on, big) >= 3.0, "{g:?} {accent:?}");
            }
        }
    }
}
