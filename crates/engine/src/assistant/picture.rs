//! Changes to how the film looks: its shape, colour, zooms, titles and captions.

use filmcraft_assistant::{Backing, Captions, Keep, Look, Place, Range, Shape};
use filmcraft_geom::Vec2;
use filmcraft_project::caption::CaptionAnchor;
use filmcraft_project::graphic::{SHAPE_LAYER, TEXT_LAYER, is_layer};
use filmcraft_project::keyframe::Interpolation;
use filmcraft_project::{ClipId, EffectInstance, ItemId, ItemKind, Param, ParamValue, Project, Sequence, TrackId, TrackItem};
use filmcraft_time::{Tick, TimeRange};
use serde_json::json;

use super::run::{Hands, ticks};
use super::{Target, other, pieces, sound_of};
use crate::{EngineError, Result};

/// Tracks the assistant keeps its layers on, by name.
pub(super) const LOOK: &str = "Look";
pub(super) const ZOOM: &str = "Zoom";
pub(super) const WORDS: &str = "Moving words";
/// The look the Effects panel puts over a whole film.
const FILM_LOOK: &str = "Film look";

/// Where a title's words stand and how large they are.
pub(super) struct Set {
    pub size: f64,
    pub at: Vec2,
}

impl Set {
    pub(super) fn new((w, h): (f64, f64), text: &str, place: Place) -> Self {
        let lines = text.lines().count().max(1) as f64;
        let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(1).max(1) as f64;
        // a share of the frame, smaller when the longest line would not fit
        let share = match place {
            Place::Middle => 0.11,
            Place::Top => 0.08,
            Place::Lower => 0.065,
        };
        let size = (h.min(w) * share).min(w * 0.86 / (longest * 0.55));
        let line = size * 1.2;
        let first = match place {
            Place::Middle => h / 2.0 - line * (lines - 1.0) / 2.0 + size * 0.35,
            Place::Lower => h * 0.88 - line * (lines - 1.0),
            Place::Top => h * 0.1 + size,
        };
        Self { size, at: Vec2::new(w / 2.0, first) }
    }

    /// Give a text layer this place, centred and readable on a bright picture.
    pub(super) fn onto(&self, layer: &mut EffectInstance) {
        let settings = [
            ("position", ParamValue::Vec2(self.at)),
            ("size", ParamValue::Float(self.size)),
            ("align", ParamValue::Choice(1)),
            ("shadow", ParamValue::Bool(true)),
            ("shadow_distance", ParamValue::Float(self.size * 0.03)),
            ("shadow_blur", ParamValue::Float(self.size * 0.25)),
        ];
        for (key, value) in settings {
            layer.params.insert(key.into(), Param::new(value));
        }
    }
}

/// The words of a title and where they are.
pub(super) fn title_of(i: &TrackItem, height: u32) -> Option<(String, Place)> {
    let layer = i.effects.iter().find(|e| e.effect == TEXT_LAYER)?;
    let text = layer.param("text")?.text_ref_at(Tick::ZERO)?.to_owned();
    let y = layer.param("position").map_or(f64::NAN, |p| p.vec2_at(Tick::ZERO).y) / f64::from(height.max(1));
    Some((
        text,
        if y > 0.7 {
            Place::Lower
        } else if y < 0.25 {
            Place::Top
        } else {
            Place::Middle
        },
    ))
}

fn is_graphic(p: &Project, i: &TrackItem) -> bool {
    p.item(i.item).is_some_and(|x| matches!(x.kind, ItemKind::Graphic { .. }))
}

pub(super) fn is_adjustment(p: &Project, i: &TrackItem) -> bool {
    p.item(i.item).is_some_and(|x| matches!(x.kind, ItemKind::AdjustmentLayer { .. }))
}

/// How a caption track looks, in words.
pub(super) fn captions_note(q: &Sequence) -> Option<String> {
    let t = q.caption_tracks.iter().find(|t| !t.captions.is_empty())?;
    let y = &t.style;
    let [r, g, b, _] = y.color;
    let place = match y.anchor {
        CaptionAnchor::Top => "top",
        CaptionAnchor::Middle => "middle",
        CaptionAnchor::Bottom => "lower",
    };
    let on = if y.background {
        "box"
    } else if y.outline > 0.0 {
        "outline"
    } else {
        "plain"
    };
    Some(format!("{} captions, {place}, style {on}, color #{r:02x}{g:02x}{b:02x}, amount {:.0}", t.captions.len(), f64::from(y.size) / 0.54))
}

fn graded(look: Look) -> EffectInstance {
    let (base, extra): (&str, &[(&str, f64)]) = match look {
        Look::Warm => ("", &[("temperature", 24.0), ("vibrance", 10.0), ("highlights", -5.0)]),
        Look::Cool => ("", &[("temperature", -24.0), ("contrast", 8.0)]),
        Look::Golden => ("Golden Dusk", &[]),
        Look::Bright => ("", &[("exposure", 0.35), ("shadows", 25.0), ("vibrance", 12.0)]),
        Look::Vivid => ("Boost Vibrance", &[("contrast", 14.0), ("saturation", 112.0)]),
        Look::Soft => ("Faded Print", &[]),
        Look::Cinema => ("Teal Shadows, Warm Skin", &[]),
        Look::Contrast => ("Hard Sun", &[]),
        Look::Night => ("Night Exterior", &[]),
        Look::Mono => ("Neutral Mono", &[]),
        Look::Sepia => ("Sepia Tone", &[]),
    };
    let preset = filmcraft_render::lumetri_presets::find(base).unwrap_or(filmcraft_render::lumetri_presets::LumetriPreset {
        folder: "",
        name: "",
        description: "",
        params: Vec::new(),
    });
    let mut e = preset.instance();
    for (key, value) in extra {
        e.params.insert((*key).into(), Param::new(ParamValue::Float(*value)));
    }
    e
}

pub(super) fn look_name(look: Look) -> &'static str {
    match look {
        Look::Warm => "Warm",
        Look::Cool => "Cool",
        Look::Golden => "Golden",
        Look::Bright => "Bright",
        Look::Vivid => "Vivid",
        Look::Soft => "Soft",
        Look::Cinema => "Cinema",
        Look::Contrast => "Contrast",
        Look::Night => "Night",
        Look::Mono => "Black and white",
        Look::Sepia => "Sepia",
    }
}

fn scale_point(p: &mut Param, f: impl Fn(Vec2) -> Vec2) {
    p.map_values(|v| match v {
        ParamValue::Vec2(x) if !x.x.is_nan() && !x.y.is_nan() => ParamValue::Vec2(f(x)),
        v => v,
    });
}

fn scale_number(p: &mut Param, k: f64) {
    p.map_values(|v| match v {
        ParamValue::Float(x) => ParamValue::Float(x * k),
        v => v,
    });
}

/// A title as [`Set`] placed it in the frame `was`, placed anew in the frame `now`.
fn title_anew(i: &TrackItem, was: (f64, f64), now: (f64, f64)) -> Option<Set> {
    let mut layers = i.effects.iter().filter(|e| is_layer(e));
    let layer = layers.next().filter(|_| layers.next().is_none())?;
    let (text, place) = title_of(i, was.1 as u32)?;
    let old = Set::new(was, &text, place);
    let at = layer.param("position")?.vec2_at(Tick::ZERO);
    let same = |a: f64, b: f64| (a - b).abs() <= 1.0 + b.abs() * 0.02;
    let ours = same(layer.f64_at("size", Tick::ZERO), old.size) && same(at.x, old.at.x) && same(at.y, old.at.y);
    ours.then(|| Set::new(now, &text, place))
}

/// Fit the words and shapes of a graphic made for the frame `was` into the frame `now`.
fn refit(i: &mut TrackItem, was: (f64, f64), now: (f64, f64)) {
    if let Some(set) = title_anew(i, was, now) {
        if let Some(layer) = i.effects.iter_mut().find(|e| e.effect == TEXT_LAYER) {
            set.onto(layer);
        }
        return;
    }
    let k = (now.0 / was.0).min(now.1 / was.1);
    // moving words keep together in the middle; a title keeps to its edge of the frame
    let block = i.name == WORDS;
    for e in i.effects.iter_mut().filter(|e| is_layer(e)) {
        let shape = e.effect == SHAPE_LAYER;
        if let Some(p) = e.param_mut("position") {
            scale_point(p, |x| {
                if block {
                    Vec2::new(now.0 / 2.0 + (x.x - was.0 / 2.0) * k, now.1 / 2.0 + (x.y - was.1 / 2.0) * k)
                } else {
                    Vec2::new(x.x * now.0 / was.0, x.y * now.1 / was.1)
                }
            });
        }
        if let Some(p) = e.param_mut("size") {
            if shape {
                scale_point(p, |x| Vec2::new(x.x * now.0 / was.0, x.y * now.1 / was.1));
            } else {
                scale_number(p, k);
            }
        }
        for key in ["shadow_distance", "shadow_blur", "box_width", "box_height"] {
            if let Some(p) = e.param_mut(key) {
                scale_number(p, k);
            }
        }
    }
}

/// A moving picture of its own size in the film, before and after a change of shape.
struct Seen {
    clip: ClipId,
    /// What is kept in the middle, 0 to 1 across the source.
    x: f64,
    size: (f64, f64),
}

impl Hands<'_> {
    fn frame(&self) -> Result<(f64, f64)> {
        self.film().map(|q| (f64::from(q.settings.width), f64::from(q.settings.height)))
    }

    /// Where what the person sees at `x` of the frame is in the clip's own picture.
    fn in_source(i: &TrackItem, x: f64, size: (f64, f64), frame: (f64, f64)) -> f64 {
        let motion = i.effect("motion");
        let scale = motion.and_then(|m| m.param("scale")).map_or(100.0, |p| p.f64_at(i.source_in)) / 100.0;
        let fit = if i.scale_to_frame { (frame.0 / size.0).min(frame.1 / size.1) } else { 1.0 };
        let middle = motion.and_then(|m| m.param("position")).map_or(f64::NAN, |p| p.vec2_at(i.source_in).x);
        let middle = if middle.is_nan() { frame.0 / 2.0 } else { middle };
        (0.5 + (x * frame.0 - middle) / (size.0 * scale * fit).max(1.0)).clamp(0.0, 1.0)
    }

    pub(super) fn shape(&mut self, shape: Shape, keep: &[Keep]) -> Result<()> {
        let was = self.frame()?;
        let short = was.0.min(was.1);
        let (a, b) = shape.sides();
        let k = short / f64::from(a.min(b));
        let even = |v: f64| (v / 2.0).round() as u32 * 2;
        let (w, h) = (even(f64::from(a) * k), even(f64::from(b) * k));
        let now = (f64::from(w), f64::from(h));
        if now == was {
            return Err(other("the film has that shape already"));
        }
        let q = self.film()?;
        let par = q.settings.par;
        let mut seen = Vec::new();
        for t in &q.video_tracks {
            if t.locked && !t.items.is_empty() {
                return Err(other("a track is locked, so its picture cannot be fitted"));
            }
            for i in &t.items {
                if is_graphic(&self.s.project, i) || is_adjustment(&self.s.project, i) {
                    continue;
                }
                let Some(size) = self.s.project.conformed_source_size(i.item, par) else { continue };
                let kept = keep.iter().find(|k| match self.study.targets.get(&k.clip) {
                    Some(Target::Picture(c)) => *c == i.id,
                    // the cut made from a camera shows the same picture
                    Some(Target::Camera(n)) => self.study.cameras.get(*n).is_some_and(|c| c.item == i.item),
                    _ => false,
                });
                seen.push(Seen { clip: i.id, x: Self::in_source(i, kept.map_or(0.5, |k| k.x), size, was), size });
            }
        }
        self.s.execute("sequence.settings", json!({"width": w, "height": h}))?;
        if !seen.is_empty() {
            self.s.execute("clip.fillFrame", json!({"clips": seen.iter().map(|s| s.clip.0).collect::<Vec<_>>()}))?;
        }
        self.layers_fill(w, h)?;
        let project = self.s.project.clone();
        self.s.edit_sequence("Fit to Shape", |q, _, _| {
            for i in q.video_tracks.iter_mut().flat_map(|t| &mut t.items) {
                if let Some(s) = seen.iter().find(|s| s.clip == i.id) {
                    let wide = s.size.0 * (now.0 / s.size.0).max(now.1 / s.size.1);
                    // no further than the picture reaches
                    let x = (now.0 / 2.0 + wide * (0.5 - s.x)).clamp(now.0 - wide / 2.0, (wide / 2.0).max(now.0 - wide / 2.0));
                    if let Some(p) = i.effect_mut("motion").and_then(|m| m.param_mut("position")) {
                        p.value = ParamValue::Vec2(Vec2::new(x, now.1 / 2.0));
                    }
                } else if is_graphic(&project, i) {
                    refit(i, was, now);
                } else if is_adjustment(&project, i) {
                    let moved = |x: Vec2| Vec2::new(x.x * now.0 / was.0, x.y * now.1 / was.1);
                    for (effect, key) in [("motion", "anchor"), ("motion", "position"), ("transform", "anchor"), ("transform", "position")] {
                        if let Some(p) = i.effect_mut(effect).and_then(|e| e.param_mut(key)) {
                            scale_point(p, moved);
                        }
                    }
                }
            }
            Ok(())
        })?;
        self.reshaped = true;
        Ok(())
    }

    /// Looks and zooms act inside a frame of their own: give it the new size, so that they reach
    /// all of the picture. A layer another sequence also uses is left to it and a copy taken.
    fn layers_fill(&mut self, w: u32, h: u32) -> Result<()> {
        let open = self.s.state.active_sequence.ok_or(EngineError::NoSequence)?;
        self.s.edit("Fit to Shape", |p, _| {
            let used = |p: &Project, id: ItemId| -> Vec<ItemId> {
                p.sequence(id).map(|q| q.video_tracks.iter().flat_map(|t| &t.items).map(|i| i.item).collect()).unwrap_or_default()
            };
            let mut mine = used(p, open);
            mine.sort();
            mine.dedup();
            let theirs: Vec<ItemId> = p.items.keys().copied().filter(|k| *k != open).flat_map(|k| used(p, k)).collect();
            for id in mine {
                let Some(old) = p.item(id).cloned() else { continue };
                let ItemKind::AdjustmentLayer { rate, duration, .. } = old.kind else { continue };
                let kind = ItemKind::AdjustmentLayer { width: w, height: h, rate, duration };
                if !theirs.contains(&id) {
                    if let Some(item) = p.items.get_mut(&id) {
                        item.kind = kind;
                    }
                    continue;
                }
                let copy = p.add_item(&old.name, old.label, kind, None);
                if let Some(q) = p.sequence_mut(open) {
                    q.video_tracks.iter_mut().flat_map(|t| &mut t.items).filter(|i| i.item == id).for_each(|i| i.item = copy);
                }
            }
            Ok(())
        })
    }

    /// An empty layer over the picture and under the titles, on the track `name`.
    fn layer(&mut self, name: &str, at: TimeRange) -> Result<ClipId> {
        let p = &self.s.project;
        let q = self.film()?;
        let free = q.video_tracks.iter().find(|t| t.name == name && !t.locked && !t.items.iter().any(|i| i.range().overlaps(&at))).map(|t| t.id);
        let track = match free {
            Some(t) => t,
            None => {
                let titles = q.video_tracks.iter().position(|t| t.items.iter().any(|i| is_graphic(p, i)));
                let top = q.video_tracks.iter().rposition(|t| !t.items.is_empty()).map_or(0, |n| n + 1);
                let after = titles.map_or(top, |n| n.min(top));
                let after = if after == 0 { json!("first") } else { json!(after) };
                let added = self.s.execute("sequence.addTracks", json!({"video": 1, "audio": 0, "videoAfter": after}))?;
                added["video"][0].as_u64().map(TrackId).ok_or_else(|| other("no track could be added"))?
            }
        };
        let item = self.s.execute("file.newAdjustmentLayer", json!({"seconds": at.duration.seconds()}))?["item"].as_u64();
        let item = item.map(ItemId).ok_or_else(|| other("a layer could not be added"))?;
        let placed = self.s.execute("timeline.place", json!({"item": item.0, "track": track.0, "time": at.start.0, "duration": at.duration.0}))?;
        let clip = placed["clips"][0].as_u64().map(ClipId).ok_or_else(|| other("a layer could not be added"))?;
        self.s.edit_sequence("Name Layer", |q, _, _| {
            if let Some(t) = q.track_mut(track) {
                t.name = name.into();
                t.enabled = true;
            }
            Ok(())
        })?;
        Ok(clip)
    }

    /// The stretch a range of the film has become, from its first moment to its last.
    pub(super) fn now(&self, r: Range) -> Result<TimeRange> {
        let parts = self.clock.now(ticks(self.s.sequence_rate(), r));
        let (first, last) = parts.first().zip(parts.last()).ok_or_else(|| other("that part of the film was cut out"))?;
        let rate = self.s.sequence_rate();
        let start = rate.snap_nearest(first.start);
        Ok(TimeRange::from_bounds(start, rate.snap_nearest(last.end()).max(start + rate.frame_duration())))
    }

    pub(super) fn look(&mut self, look: Look, percent: f64, at: Option<Range>) -> Result<()> {
        let film = TimeRange::new(Tick::ZERO, self.film()?.duration());
        let at = at.map_or(Ok(film), |r| self.now(r))?;
        // a second look would colour the first
        self.s.edit_sequence("Clear Look", |q, ctx, _| {
            let mut links = std::collections::HashMap::new();
            for t in &mut q.video_tracks {
                if t.name == LOOK && !t.locked {
                    filmcraft_edit::clear_track_range(t, at, ctx, &mut links);
                } else if at == film {
                    t.items.retain(|i| i.name != FILM_LOOK || t.locked);
                }
            }
            Ok(())
        })?;
        let id = self.layer(LOOK, at)?;
        let effect = graded(look);
        self.s.edit_sequence("Look", |q, _, _| {
            let (_, i) = q.find_item_mut(id).ok_or_else(|| other("a layer could not be added"))?;
            i.name = format!("Look: {} {percent:.0}%", look_name(look));
            i.effects.push(effect);
            if let Some(p) = i.effect_mut("opacity").and_then(|e| e.param_mut("opacity")) {
                p.value = ParamValue::Float(percent);
            }
            Ok(())
        })
    }

    pub(super) fn zoom(&mut self, at: Range, percent: f64, focus: (f64, f64), slow: bool) -> Result<()> {
        let at = self.now(at)?;
        let (w, h) = self.frame()?;
        let q = self.film()?;
        let near = Tick::from_seconds_f64(0.12);
        // at a cut the picture may jump back; inside a shot it has to travel
        let ends_on_cut = at.end() + near >= q.duration()
            || q.video_tracks
                .iter()
                .filter(|t| t.enabled)
                .any(|t| t.items.iter().any(|i| (i.start - at.end()).abs() <= near || (i.end() - at.end()).abs() <= near));
        let id = self.layer(ZOOM, at)?;
        let point = ParamValue::Vec2(Vec2::new(w * focus.0, h * focus.1));
        let mut e = filmcraft_project::find_effect("transform").map(|d| d.instance()).ok_or_else(|| other("the zoom is missing from this app"))?;
        // around the point itself, so the frame is always filled
        e.params.insert("anchor".into(), Param::new(point.clone()));
        e.params.insert("position".into(), Param::new(point));
        let mut scale = Param::new(ParamValue::Float(percent));
        let last = (at.duration - self.s.sequence_rate().frame_duration()).max(Tick::ZERO);
        let back = Tick::from_seconds_f64(0.5).min(Tick(at.duration.0 / 3));
        self.s.edit_sequence("Zoom", |q, _, _| {
            let (_, i) = q.find_item_mut(id).ok_or_else(|| other("a layer could not be added"))?;
            i.name = format!("{} to {percent:.0}%", if slow { "Slow zoom" } else { "Punch in" });
            let mut key = |t: Tick, v: f64| {
                scale.put_keyframe(i.source_in + t, ParamValue::Float(v));
                if let Some(k) = scale.keyframes.iter_mut().find(|k| k.time == i.source_in + t) {
                    k.interp = Interpolation::Bezier;
                }
            };
            if slow {
                key(Tick::ZERO, 100.0);
                key(if ends_on_cut { last } else { (last - back).max(Tick(1)) }, percent);
            } else if !ends_on_cut {
                key((last - back).max(Tick::ZERO), percent);
            }
            if !ends_on_cut {
                key(last.max(Tick(2)), 100.0);
            }
            e.params.insert("scale_height".into(), scale);
            i.effects.push(e);
            Ok(())
        })
    }

    pub(super) fn change_title(&mut self, id: &str, text: Option<&str>, at: Option<Range>, place: Option<Place>) -> Result<()> {
        let gone = || other("the title is no longer in the film");
        let Some(Target::Over(clip)) = self.study.targets.get(id) else { return Err(gone()) };
        let clip = *clip;
        let frame = self.frame()?;
        let rate = self.s.sequence_rate();
        let q = self.film()?;
        let (track, i) = q.find_item(clip).ok_or_else(gone)?;
        let (was, stood) = title_of(i, q.settings.height).ok_or_else(|| other("it has no words to change"))?;
        let range = at.map(|r| ticks(rate, r));
        let busy = |r: TimeRange| q.track(track).is_some_and(|t| t.locked || t.items.iter().any(|o| o.id != clip && o.range().overlaps(&r)));
        if range.is_some_and(busy) {
            return Err(other("something else is on its track at that time"));
        }
        self.s.edit_sequence("Change Title", |q, _, _| {
            let (_, i) = q.find_item_mut(clip).ok_or_else(gone)?;
            if let Some(r) = range {
                (i.start, i.duration) = (r.start, r.duration);
            }
            let words = text.unwrap_or(&was);
            if let Some(t) = text {
                i.name = t.lines().next().unwrap_or_default().into();
            }
            if let Some(layer) = i.effects.iter_mut().find(|e| e.effect == TEXT_LAYER) {
                if text.is_some() {
                    layer.params.insert("text".into(), Param::new(ParamValue::Text(words.into())));
                }
                if text.is_some() || place.is_some() {
                    Set::new(frame, words, place.unwrap_or(stood)).onto(layer);
                }
            }
            Ok(())
        })
    }

    pub(super) fn captions(&mut self, c: &Captions) -> Result<()> {
        let (w, h) = self.frame()?;
        let upright = h > w;
        if self.film()?.caption_tracks.iter().all(|t| t.captions.is_empty()) {
            // as many letters as fit a line of this frame
            let size = 54.0 * c.size.unwrap_or(100.0) / 100.0 * h / 1080.0;
            let letters = (w * 0.86 / (size * 0.54)).floor().clamp(8.0, 42.0) as u64;
            self.s.execute("transcript.createCaptions", json!({"name": "Captions", "maxChars": letters}))?;
        } else if *c == Captions::default() {
            return Err(other("the film already has captions"));
        }
        self.s.edit_sequence("Caption Style", |q, _, _| {
            for t in q.caption_tracks.iter_mut().filter(|t| !t.captions.is_empty()) {
                if t.locked {
                    return Err(other("the captions are locked"));
                }
                let y = &mut t.style;
                if let Some(p) = c.size {
                    y.size = (54.0 * p / 100.0) as f32;
                }
                if let Some([r, g, b]) = c.color {
                    y.color = [r, g, b, 255];
                }
                match c.backing {
                    Some(Backing::Box) => (y.background, y.outline) = (true, 0.0),
                    Some(Backing::Outline) => (y.background, y.outline, y.outline_color) = (false, 6.0, [0, 0, 0, 255]),
                    Some(Backing::Plain) => (y.background, y.outline) = (false, 0.0),
                    None => {}
                }
                if let Some(p) = c.place {
                    y.anchor = match p {
                        Place::Middle => CaptionAnchor::Middle,
                        Place::Lower => CaptionAnchor::Bottom,
                        Place::Top => CaptionAnchor::Top,
                    };
                }
                // the sites cover the foot of an upright film with their buttons
                y.margin = if upright { 0.18 } else { 0.08 };
            }
            Ok(())
        })
    }

    /// Take clips off the film, and the tracks that are empty without them.
    pub(super) fn take_out(&mut self, ids: &[String], captions: bool) -> Result<()> {
        let q = self.film()?;
        let mut clips: Vec<ClipId> = Vec::new();
        for id in ids {
            match self.study.targets.get(id) {
                Some(Target::Over(c)) => clips.push(*c),
                Some(Target::Picture(c)) => {
                    clips.push(*c);
                    clips.extend(q.find_item(*c).map(|(_, v)| sound_of(q, v)).unwrap_or_default());
                }
                Some(Target::Sound(t, item)) => clips.extend(q.track(*t).into_iter().flat_map(|t| pieces(t, *item)).map(|i| i.id)),
                Some(Target::Camera(_)) => return Err(other("a camera cannot be taken out this way")),
                Some(Target::File(_)) | None => return Err(other("it is not in the film")),
            }
        }
        if q.all_tracks().any(|t| t.locked && t.items.iter().any(|i| clips.contains(&i.id))) {
            return Err(other("its track is locked"));
        }
        self.s.edit_sequence("Take Out", |q, _, _| {
            let mut emptied = Vec::new();
            for t in q.all_tracks_mut() {
                let before = t.items.len();
                t.items.retain(|i| !clips.contains(&i.id));
                if t.items.len() < before {
                    t.transitions.retain(|x| !x.from.or(x.to).is_some_and(|c| clips.contains(&c)) && !x.to.is_some_and(|c| clips.contains(&c)));
                    if t.items.is_empty() {
                        emptied.push(t.id);
                    }
                }
            }
            // a film keeps a track of each kind
            if q.video_tracks.iter().any(|t| !emptied.contains(&t.id)) {
                q.video_tracks.retain(|t| !emptied.contains(&t.id));
            }
            if q.audio_tracks.iter().any(|t| !emptied.contains(&t.id)) {
                q.audio_tracks.retain(|t| !emptied.contains(&t.id));
            }
            if captions {
                q.caption_tracks.clear();
            }
            Ok(())
        })?;
        self.film().map(|_| ()).map_err(|_| EngineError::NoSequence)
    }
}
