//! Gradespace Video: one-click camera moves, cinematic looks and film bars.
//!
//! They are ordinary effect presets (see [`crate::presets`]) kept in a file of their own.
//!
//! - **Camera moves** use the Transform effect, not the clip's own Motion: Motion holds the scale
//!   that fits a photo to the frame, and replacing it would lose that fit. Every move keeps the
//!   picture's edges outside the frame.
//! - **Cinematic looks** are a Color Grading instance (with its vignette) and fine single-colour
//!   grain, so each part stays adjustable in Effect Controls.
//! - **Film bars** use Crop, which leaves the cropped bands empty (black).
//!
//! A preset takes the place of an earlier one from the same folder ([`replaced_by`]) instead of
//! adding to it: two zooms on one photo would multiply.

use filmcraft_geom::Vec2;
use filmcraft_project::{EffectInstance, ItemKind, ParamValue, TrackItem, TrackKind};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::commands::{bad, str_p};
use crate::presets::{EffectPreset, KeyframeMode, animate, effect, kf, preset};
use crate::{EngineError, Result, Session};

pub const CAMERA: &str = "Camera moves";
pub const LOOKS: &str = "Cinematic looks";
pub const BARS: &str = "Film bars";
const SEPARATOR: &str = " ▸ ";
/// The adjustment layer that carries a look over the whole sequence.
const LAYER: &str = "Film look";
/// Length of the handheld move, in seconds; a longer clip comes to rest after it.
const HANDHELD_SECS: usize = 60;

const W: f64 = 1920.0;
const H: f64 = 1080.0;

fn at(x: f64, y: f64) -> ParamValue {
    ParamValue::Vec2(Vec2::new(W / 2.0 + x * W, H / 2.0 + y * H))
}

/// A Transform going from one framing to another over the clip: `(scale %, x, y)`, with the shift
/// as a fraction of the picture.
fn travel(from: (f64, f64, f64), to: (f64, f64, f64)) -> EffectInstance {
    let f = ParamValue::Float;
    let mut e = effect("transform", &[("anchor", at(0.0, 0.0)), ("position", at(from.1, from.2)), ("scale_height", f(from.0))]);
    if from.0 != to.0 {
        animate(&mut e, "scale_height", vec![kf(0.0, f(from.0)), kf(10.0, f(to.0))]);
    }
    if (from.1, from.2) != (to.1, to.2) {
        animate(&mut e, "position", vec![kf(0.0, at(from.1, from.2)), kf(10.0, at(to.1, to.2))]);
    }
    e
}

/// A steady stream of small offsets in −1..1, the same on every run.
fn sway(step: usize, channel: usize) -> f64 {
    let t = step as f64 * 0.5;
    let (a, b, c) = [(0.9, 2.1, 0.0), (1.1, 1.7, 1.3), (0.7, 1.9, 2.6)][channel % 3];
    (t * a + c).sin() * 0.65 + (t * b + c * 2.0).sin() * 0.35
}

fn handheld() -> EffectInstance {
    let f = ParamValue::Float;
    let mut e = effect("transform", &[("anchor", at(0.0, 0.0)), ("scale_height", f(106.0))]);
    let steps = || 0..=HANDHELD_SECS * 2;
    let time = |i: usize| i as f64 * 0.5;
    let eased = |mut k: filmcraft_project::Keyframe| {
        k.interp = filmcraft_project::Interpolation::Bezier;
        k
    };
    animate(&mut e, "position", steps().map(|i| eased(kf(time(i), at(sway(i, 0) * 0.008, sway(i, 1) * 0.01)))).collect());
    animate(&mut e, "rotation", steps().map(|i| eased(kf(time(i), f(sway(i, 2) * 0.35)))).collect());
    e
}

fn colour(r: f32, g: f32, b: f32) -> ParamValue {
    ParamValue::Color([r, g, b, 1.0])
}

fn look(name: &str, description: &str, grade: &[(&str, ParamValue)], grain: f64) -> EffectPreset {
    let mut effects = vec![effect("lumetri", grade)];
    if grain > 0.0 {
        effects.push(effect("noise", &[("amount", ParamValue::Float(grain)), ("color", ParamValue::Bool(false))]));
    }
    preset(&format!("{LOOKS}{SEPARATOR}{name}"), description, KeyframeMode::Scale, 10.0, effects)
}

pub(crate) fn builtins() -> Vec<EffectPreset> {
    let f = ParamValue::Float;
    let camera =
        |name: &str, description: &str, e: EffectInstance| preset(&format!("{CAMERA}{SEPARATOR}{name}"), description, KeyframeMode::Scale, 10.0, vec![e]);
    let mut faces = effect("transform", &[("anchor", at(0.0, -0.16)), ("position", at(0.0, -0.16))]);
    animate(&mut faces, "scale_height", vec![kf(0.0, f(100.0)), kf(10.0, f(114.0))]);
    let mut roll = travel((108.0, 0.0, 0.0), (108.0, 0.0, 0.0));
    animate(&mut roll, "rotation", vec![kf(0.0, f(-1.0)), kf(10.0, f(1.0))]);
    let bars = |name: &str, description: &str, edge: f64| {
        preset(&format!("{BARS}{SEPARATOR}{name}"), description, KeyframeMode::Scale, 10.0, vec![effect("crop", &[("top", f(edge)), ("bottom", f(edge))])])
    };
    vec![
        camera("Push in", "The camera moves slowly towards the picture", travel((100.0, 0.0, 0.0), (112.0, 0.0, 0.0))),
        camera("Push in on faces", "Moves slowly towards the upper third, where faces usually are", faces),
        camera("Pull out", "The camera moves slowly away from the picture", travel((112.0, 0.0, 0.0), (100.0, 0.0, 0.0))),
        camera("Pan right", "The camera looks from left to right", travel((115.0, 0.06, 0.0), (115.0, -0.06, 0.0))),
        camera("Pan left", "The camera looks from right to left", travel((115.0, -0.06, 0.0), (115.0, 0.06, 0.0))),
        camera("Tilt up", "The camera looks from the bottom to the top", travel((115.0, 0.0, -0.06), (115.0, 0.0, 0.06))),
        camera("Tilt down", "The camera looks from the top to the bottom", travel((115.0, 0.0, 0.06), (115.0, 0.0, -0.06))),
        camera("Drift", "A slow diagonal move with a small push in", travel((108.0, 0.025, 0.02), (114.0, -0.025, -0.02))),
        camera("Slow roll", "The horizon turns by two degrees", roll),
        preset(
            &format!("{CAMERA}{SEPARATOR}Handheld"),
            "Small, slow movements as if the camera were held",
            KeyframeMode::AnchorToIn,
            HANDHELD_SECS as f64,
            vec![handheld()],
        ),
        look(
            "Warm story",
            "Warm highlights, cool shadows, fine grain and a soft vignette",
            &[
                ("temperature", f(8.0)),
                ("contrast", f(16.0)),
                ("shadow_tint", colour(0.42, 0.51, 0.57)),
                ("highlight_tint", colour(0.57, 0.52, 0.45)),
                ("vignette_amount", f(-1.0)),
                ("vignette_feather", f(80.0)),
            ],
            4.0,
        ),
        look(
            "Golden hour",
            "Low sun: golden light with open shadows",
            &[
                ("temperature", f(24.0)),
                ("shadows", f(12.0)),
                ("contrast", f(8.0)),
                ("creative_sat", f(108.0)),
                ("vignette_amount", f(-0.7)),
                ("vignette_feather", f(85.0)),
            ],
            3.0,
        ),
        look(
            "Soft memory",
            "Faded blacks, gentle contrast and calm colour, as in an old print",
            &[
                ("temperature", f(8.0)),
                ("contrast", f(-12.0)),
                ("faded_film", f(35.0)),
                ("creative_sat", f(82.0)),
                ("vignette_amount", f(-0.6)),
                ("vignette_feather", f(90.0)),
            ],
            6.0,
        ),
        look(
            "Cool evening",
            "Blue shadows and quieter colour",
            &[
                ("temperature", f(-18.0)),
                ("exposure", f(-0.2)),
                ("contrast", f(14.0)),
                ("creative_sat", f(88.0)),
                ("shadow_tint", colour(0.44, 0.48, 0.58)),
                ("vignette_amount", f(-1.2)),
                ("vignette_feather", f(80.0)),
            ],
            4.0,
        ),
        look(
            "Classic mono",
            "Black and white with firm contrast and visible grain",
            &[("saturation", f(0.0)), ("contrast", f(24.0)), ("vignette_amount", f(-1.0)), ("vignette_feather", f(80.0))],
            8.0,
        ),
        bars("Wide", "Black bars above and below: 2.39:1 in a 16:9 film", 12.81),
        bars("Slim", "Narrow black bars above and below: 2:1 in a 16:9 film", 5.56),
    ]
}

/// The folder of one of our presets, e.g. `Camera moves`.
pub fn folder_of(name: &str) -> Option<&str> {
    let (folder, _) = name.split_once(SEPARATOR)?;
    [CAMERA, LOOKS, BARS].into_iter().find(|f| *f == folder)
}

/// Whether two instances hold the same settings. Keyframe times are left out: they follow the
/// clip's length, which may have been trimmed since.
fn same_settings(a: &EffectInstance, b: &EffectInstance) -> bool {
    a.effect == b.effect
        && a.masks.is_empty()
        && a.params.len() == b.params.len()
        && a.params.iter().all(|(id, p)| {
            b.params.get(id).is_some_and(|q| {
                p.keyframes.len() == q.keyframes.len() && p.value == q.value && p.keyframes.iter().zip(&q.keyframes).all(|(x, y)| x.value == y.value)
            })
        })
}

/// Take off `it` the effects an earlier preset of the same folder put there. An effect whose
/// settings were changed by hand is the user's work and stays.
pub(crate) fn replaced_by(preset: &EffectPreset, it: &mut TrackItem, size: (u32, u32)) {
    let Some(folder) = folder_of(&preset.name).filter(|_| preset.builtin) else { return };
    let ours: Vec<EffectInstance> =
        builtins().iter().filter(|p| folder_of(&p.name) == Some(folder)).flat_map(|p| crate::presets::instantiate(p, it, size)).collect();
    it.effects.retain(|e| !ours.iter().any(|o| same_settings(e, o)));
}

/// `presets.applyToSequence`: a look or film bars over the whole sequence, on an adjustment layer
/// above everything else. A second call uses the same layer. One undo step.
pub(crate) fn apply_to_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "presets.applyToSequence";
    let name = str_p(p, "preset").ok_or_else(|| bad(cmd, "need `preset`"))?.to_string();
    let found = s.presets.find(&name).ok_or_else(|| bad(cmd, format!("no preset `{name}`")))?;
    if folder_of(&found.name) == Some(CAMERA) {
        return Err(bad(cmd, "a camera move belongs on one clip: select the clip and apply it there"));
    }
    let seq = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let is_layer = |it: &TrackItem| it.name == LAYER && s.project.item(it.item).is_some_and(|i| matches!(i.kind, ItemKind::AdjustmentLayer { .. }));
    let layer = seq.video_tracks.iter().flat_map(|t| &t.items).find(|i| is_layer(i)).map(|i| i.id);
    // the film's own length: without the layer, which may be longer than a film cut shorter since
    let end = seq.all_tracks().flat_map(|t| &t.items).filter(|i| Some(i.id) != layer).map(TrackItem::end).max().unwrap_or(Tick(0));
    if end <= Tick(0) {
        return Err(bad(cmd, "the sequence is empty: add clips first"));
    }
    let selection = s.state.selection.clone();
    let out = s.edit_group("Apply Look to Whole Film", |s| {
        let clip = match layer {
            Some(id) => {
                s.edit_sequence("Fit Look", |q, _, _| {
                    if let Some((_, it)) = q.find_item_mut(id) {
                        it.start = Tick(0);
                        it.duration = end;
                    }
                    Ok(())
                })?;
                id
            }
            None => {
                let item = s.execute("file.newAdjustmentLayer", json!({"seconds": end.seconds()}))?["item"].clone();
                s.execute("timeline.place", json!({"item": item, "track": "new", "time": 0, "duration": end.0}))?;
                s.edit_sequence("Name Look", |q, _, _| {
                    let item = item.as_u64();
                    let it = q.tracks_mut(TrackKind::Video).iter_mut().flat_map(|t| &mut t.items).find(|i| Some(i.item.0) == item);
                    let it = it.ok_or_else(|| bad(cmd, "the adjustment layer was not placed"))?;
                    it.name = LAYER.into();
                    Ok(it.id)
                })?
            }
        };
        s.execute("presets.apply", json!({"preset": name, "clips": [clip.0]}))?;
        Ok(json!({"clip": clip.0}))
    });
    s.state.selection = selection;
    out
}

#[cfg(test)]
#[path = "presets_cinematic_tests.rs"]
mod tests;
