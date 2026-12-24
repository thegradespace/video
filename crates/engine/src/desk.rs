//! The Sound Desk: a mixing desk's channel strip on top of the Audio Track Mixer.
//!
//! The desk keeps nothing of its own in the project. Each knob is a setting of an ordinary track effect
//! or send, so the Track Mixer, playback, export and older versions all see the same sound:
//!
//! | control | stored in |
//! |---|---|
//! | `gain` | Amplify `gain` |
//! | `noise` | DeNoise `amount` |
//! | `deess` | DeEsser `reduction` and `threshold` |
//! | `lowCut` | Parametric Equalizer high pass |
//! | `low`, `mid`, `high` (dB) and `lowFreq`, `midFreq`, `highFreq` (Hz) | Parametric Equalizer shelves and band 3 |
//! | `comp` | Single-band Compressor threshold, ratio and output gain |
//! | `reverb` | the level of the send to the reverb submix |
//!
//! A control uses the strip's first pre-fader effect of its kind, whoever added it, and adds one the first
//! time it is turned. Adding keeps the order of [`CHAIN`], so gain comes before noise reduction and the
//! compressor last. The reverb is a submix whose Studio Reverb gives out no dry sound; the first channel sent
//! to it makes it.
//!
//! A drag is one undo step (`merge`). While automation is being recorded or played back on a control, it goes
//! through the mixer's own `touch` / `release`, so it records and returns like a fader.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use filmcraft_project::essential::REVERB_PRESETS;
use filmcraft_project::mixer::{FADER_MAX_DB, FADER_MIN_DB, LANE_VOLUME, MASTER_STRIP, MAX_INSERTS, MAX_SENDS, fx_lane, send_lane};
use filmcraft_project::{EffectInstance, ItemId, Param, ParamValue, Sequence, Track, TrackId, TrackKind, TrackSend, find_effect};
use filmcraft_time::Tick;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commands::{CommandSpec, NamedKeys, always, bad, bool_p, f64_p, has_seq, str_p, time_p};
use crate::mixer::{strip_label, strip_ref};
use crate::{EngineError, Result, Session};

// ------------------------------------------------------------------------------------- controls

/// A knob of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Gain,
    LowCut,
    Low,
    LowFreq,
    Mid,
    MidFreq,
    High,
    HighFreq,
    Comp,
    DeEss,
    Noise,
    Reverb,
}

/// The effects behind the desk's controls, in the order the sound goes through them.
pub const CHAIN: [&str; 5] = ["amplify", "denoise", "deesser", "parametric_eq", "single_band_compressor"];

/// A low cut at this frequency is off.
pub const LOW_CUT_OFF: f64 = 20.0;

impl Control {
    pub const ALL: [Control; 12] = [
        Control::Gain,
        Control::LowCut,
        Control::Low,
        Control::LowFreq,
        Control::Mid,
        Control::MidFreq,
        Control::High,
        Control::HighFreq,
        Control::Comp,
        Control::DeEss,
        Control::Noise,
        Control::Reverb,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Control::Gain => "gain",
            Control::LowCut => "lowCut",
            Control::Low => "low",
            Control::LowFreq => "lowFreq",
            Control::Mid => "mid",
            Control::MidFreq => "midFreq",
            Control::High => "high",
            Control::HighFreq => "highFreq",
            Control::Comp => "comp",
            Control::DeEss => "deess",
            Control::Noise => "noise",
            Control::Reverb => "reverb",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
    /// Lowest value, highest value, and the one that leaves the sound as it is.
    pub fn range(self) -> (f64, f64, f64) {
        match self {
            Control::Gain => (-24.0, 24.0, 0.0),
            Control::LowCut => (LOW_CUT_OFF, 400.0, LOW_CUT_OFF),
            Control::Low | Control::Mid | Control::High => (-15.0, 15.0, 0.0),
            Control::LowFreq => (40.0, 600.0, 100.0),
            Control::MidFreq => (150.0, 6000.0, 1000.0),
            Control::HighFreq => (1500.0, 16000.0, 8000.0),
            Control::Comp | Control::DeEss | Control::Noise => (0.0, 100.0, 0.0),
            Control::Reverb => (FADER_MIN_DB, 6.0, FADER_MIN_DB),
        }
    }
    /// The effect it is a setting of (`None`: the reverb send).
    fn effect(self) -> Option<&'static str> {
        Some(match self {
            Control::Gain => "amplify",
            Control::Noise => "denoise",
            Control::DeEss => "deesser",
            Control::Comp => "single_band_compressor",
            Control::Reverb => return None,
            _ => "parametric_eq",
        })
    }
    /// The effect parameters `v` stands for. The first one is read back by [`Self::read`].
    fn params(self, v: f64) -> Vec<(&'static str, f64)> {
        match self {
            Control::Gain => vec![("gain", v)],
            Control::LowCut => vec![("hp_freq", v)],
            Control::Low => vec![("low_gain", v)],
            Control::LowFreq => vec![("low_freq", v)],
            Control::Mid => vec![("mid_gain", v)],
            Control::MidFreq => vec![("mid_freq", v)],
            Control::High => vec![("high_gain", v)],
            Control::HighFreq => vec![("high_freq", v)],
            // More of it squeezes sooner and harder, and gives half of what loud parts lose back to everything.
            Control::Comp => {
                let (threshold, ratio) = (-6.0 - 0.3 * v, 1.0 + 0.05 * v);
                let lost = (-6.0 - threshold) * (1.0 - 1.0 / ratio);
                vec![("threshold", threshold), ("ratio", ratio), ("output", lost * 0.5)]
            }
            Control::DeEss => vec![("reduction", 0.16 * v), ("threshold", -12.0 - 0.2 * v)],
            Control::Noise => vec![("amount", v)],
            Control::Reverb => vec![],
        }
    }
    /// The control's value from its first parameter.
    fn read(self, p: f64) -> f64 {
        let v = match self {
            Control::Comp => (-6.0 - p) / 0.3,
            Control::DeEss => p / 0.16,
            _ => p,
        };
        let (lo, hi, _) = self.range();
        v.clamp(lo, hi)
    }
    /// Whether an effect set to neutral does nothing and can be switched off: the ones with one control.
    fn alone(self) -> bool {
        matches!(self, Control::Gain | Control::Noise | Control::DeEss | Control::Comp)
    }
}

/// The strip's effect `id` that the desk works on: the first before the fader.
pub fn slot_of(tr: &Track, id: &str) -> Option<usize> {
    tr.effects.iter().position(|e| e.effect == id && !e.post_fader)
}

/// The desk's reverb: the first submix with a Studio Reverb that lets no dry sound through.
pub fn reverb_bus(seq: &Sequence) -> Option<&Track> {
    seq.submix_tracks.iter().find(|t| reverb_slot(t).is_some())
}

fn reverb_slot(tr: &Track) -> Option<usize> {
    tr.effects.iter().position(|e| e.effect == "studio_reverb" && e.param("dry").and_then(|p| p.value.as_f64()) == Some(0.0))
}

fn send_of(seq: &Sequence, tr: &Track) -> Option<usize> {
    let bus = reverb_bus(seq)?.id;
    tr.mixer.sends.iter().position(|x| x.target == bus)
}

/// The mixer lanes a control's value is held on, with the values `v` gives them.
fn lanes(seq: &Sequence, tr: &Track, c: Control, v: f64) -> Vec<(String, f64)> {
    match c.effect() {
        Some(id) => slot_of(tr, id).map(|slot| c.params(v).into_iter().map(|(p, x)| (fx_lane(slot, p), x)).collect()).unwrap_or_default(),
        None => send_of(seq, tr).map(|i| vec![(send_lane(i), v)]).unwrap_or_default(),
    }
}

/// What a control of `tr` stands at: held live, else as its automation plays it at `t`.
pub fn value(s: &Session, seq: &Sequence, tr: &Track, c: Control, t: Tick) -> f64 {
    let neutral = c.range().2;
    let shown = |lane: &str| s.previews.live.get(tr.id, lane).map_or_else(|| tr.lane_value(lane, t), |o| o.value);
    let Some(id) = c.effect() else {
        return match send_of(seq, tr) {
            Some(i) if !tr.mixer.sends[i].muted => shown(&send_lane(i)).clamp(FADER_MIN_DB, c.range().1),
            _ => neutral,
        };
    };
    let Some(slot) = slot_of(tr, id).filter(|&i| tr.effects[i].enabled) else { return neutral };
    if c == Control::LowCut && tr.effects[slot].param("hp_on").and_then(|p| p.value.as_bool()) != Some(true) {
        return neutral;
    }
    let Some((p, _)) = c.params(neutral).first().copied() else { return neutral };
    c.read(shown(&fx_lane(slot, p)))
}

/// Whether the control's effect or send is there (its automation can be recorded).
fn present(seq: &Sequence, tr: &Track, c: Control) -> bool {
    match c.effect() {
        Some(id) => slot_of(tr, id).is_some_and(|i| tr.effects[i].enabled),
        None => send_of(seq, tr).is_some(),
    }
}

// ------------------------------------------------------------------------------------- editing

/// Put `v` in a parameter: a keyframe at `t` when it is automated and the strip plays that, else its value.
fn put(p: &mut Param, v: f64, t: Tick, reads: bool) {
    if p.is_animated() && reads {
        p.put_keyframe(t, ParamValue::Float(v));
    } else {
        p.value = ParamValue::Float(v);
    }
}

fn param<'a>(e: &'a mut EffectInstance, id: &str) -> Option<&'a mut Param> {
    if e.param(id).is_none() {
        let d = e.def()?.param(id)?.default.clone();
        e.params.insert(id.to_owned(), Param::new(d));
    }
    e.param_mut(id)
}

/// The slot of the desk's effect `id` on `tr`, adding it in the order of [`CHAIN`]. `at_end`: other effects
/// must keep their slots.
fn ensure(tr: &mut Track, id: &'static str, at_end: bool) -> Result<usize> {
    if let Some(i) = slot_of(tr, id) {
        return Ok(i);
    }
    if tr.effects.len() >= MAX_INSERTS {
        return Err(EngineError::Other(format!("“{}” has {MAX_INSERTS} effects, the most a channel can hold. Remove one in the Track Mixer first.", tr.name)));
    }
    let def = find_effect(id).ok_or_else(|| EngineError::Other(format!("no effect `{id}`")))?;
    let mut e = def.instance();
    if id == "single_band_compressor" {
        for (p, v) in [("attack", 10.0), ("release", 150.0)] {
            if let Some(p) = param(&mut e, p) {
                p.value = ParamValue::Float(v);
            }
        }
    }
    let rank = |x: &str| CHAIN.iter().position(|c| *c == x);
    let later = tr.effects.iter().position(|x| !x.post_fader && rank(&x.effect) > rank(id));
    let at = later.filter(|_| !at_end).unwrap_or(tr.effects.len());
    tr.effects.insert(at, e);
    Ok(at)
}

/// The reverb submix, made if it is not there.
fn ensure_reverb(q: &mut Sequence, next_id: &mut u64) -> Result<TrackId> {
    if let Some(t) = reverb_bus(q) {
        return Ok(t.id);
    }
    let def = find_effect("studio_reverb").ok_or_else(|| EngineError::Other("no Studio Reverb".into()))?;
    let mut e = def.instance();
    let hall = REVERB_PRESETS.iter().find(|p| p.name == "Large Hall").unwrap_or(&REVERB_PRESETS[0]);
    for (id, v) in [("dry", 0.0), ("wet", 100.0), ("room", hall.room), ("decay", hall.decay), ("damping", hall.damping)] {
        if let Some(p) = param(&mut e, id) {
            p.value = ParamValue::Float(v);
        }
    }
    let id = TrackId(*next_id);
    *next_id += 1;
    let mut t = Track::new(id, TrackKind::Audio, "Reverb".into());
    t.channels = filmcraft_project::AudioChannels::Stereo;
    t.effects.push(e);
    q.submix_tracks.push(t);
    Ok(id)
}

/// Set control `c` of `strip`. Turning a control that is not there to neutral adds nothing.
fn apply(q: &mut Sequence, next_id: &mut u64, strip: TrackId, c: Control, v: f64, t: Tick, at_end: bool) -> Result<()> {
    let none = || EngineError::Other("no such channel".into());
    let (lo, hi, neutral) = c.range();
    let v = v.clamp(lo, hi);
    let tr = q.mix_track(strip).ok_or_else(none)?;
    let Some(id) = c.effect() else {
        if send_of(q, tr).is_none() && v <= neutral {
            return Ok(());
        }
        let bus = ensure_reverb(q, next_id)?;
        if bus == strip || q.submix_tracks.iter().any(|x| x.id == strip) {
            return Err(EngineError::Other("only tracks can be sent to the reverb".into()));
        }
        let tr = q.mix_track_mut(strip).ok_or_else(none)?;
        let i = match tr.mixer.sends.iter().position(|x| x.target == bus) {
            Some(i) => i,
            None if tr.mixer.sends.len() >= MAX_SENDS => {
                return Err(EngineError::Other(format!(
                    "“{}” has {MAX_SENDS} sends, the most a channel can hold. Remove one in the Track Mixer first.",
                    tr.name
                )));
            }
            None => {
                tr.mixer.sends.push(TrackSend::new(bus));
                tr.mixer.sends.len() - 1
            }
        };
        tr.mixer.sends[i].muted = false;
        let lane = send_lane(i);
        let animated = tr.lane(&lane).is_some_and(Param::is_animated) && tr.mixer.mode.reads();
        match tr.lane_mut(&lane).filter(|_| animated) {
            Some(p) => p.put_keyframe(t, ParamValue::Float(v)),
            None => {
                tr.set_lane_static(&lane, v);
            }
        }
        return Ok(());
    };
    let absent = slot_of(tr, id).is_none();
    if absent && (v - neutral).abs() < 1e-9 {
        return Ok(());
    }
    let tr = q.mix_track_mut(strip).ok_or_else(none)?;
    let slot = ensure(tr, id, at_end)?;
    let reads = tr.mixer.mode.reads();
    let e = &mut tr.effects[slot];
    let animated = c.params(v).iter().any(|(p, _)| e.param(p).is_some_and(Param::is_animated));
    // an effect that would do nothing costs nothing
    e.enabled = !c.alone() || animated || (v - neutral).abs() > 1e-9;
    if c == Control::LowCut
        && let Some(p) = param(e, "hp_on")
    {
        p.value = ParamValue::Bool(animated || v > LOW_CUT_OFF);
    }
    for (id, x) in c.params(v) {
        if let Some(p) = param(e, id) {
            put(p, x, t, reads);
        }
    }
    Ok(())
}

fn seq_of(s: &Session) -> Result<&Sequence> {
    s.active_sequence().ok_or(EngineError::NoSequence)
}

fn channel_p(s: &Session, p: &Value, cmd: &str) -> Result<TrackId> {
    let seq = seq_of(s)?;
    let v = p.get("strip").ok_or_else(|| bad(cmd, "need `strip` (\"A1\", \"S1\" or an id)"))?;
    strip_ref(seq, v).filter(|id| *id != MASTER_STRIP).ok_or_else(|| bad(cmd, format!("no channel {v}")))
}

/// The key a drag shares its undo step under; `begin` starts a new one.
fn merge_p(s: &mut Session, p: &Value, key: String) -> Option<String> {
    if bool_p(p, "begin").unwrap_or(false) {
        s.history.merge_key = None;
    }
    bool_p(p, "merge").unwrap_or(false).then_some(key)
}

/// Whether other effects must keep their slots: a pass is recording their lanes by slot number.
fn slots_in_use(s: &Session) -> bool {
    s.mixrec.active() && s.mixrec.gestures.iter().any(|g| g.lane.starts_with("fx."))
}

/// The controls named by `control` and `value`, or by a `controls` object.
fn controls_p(p: &Value, cmd: &str) -> Result<Vec<(Control, f64)>> {
    let one = |id: &str, v: &Value| -> Result<(Control, f64)> {
        let c = Control::from_id(id).ok_or_else(|| bad(cmd, format!("no control `{id}`")))?;
        let v = v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| bad(cmd, format!("`{id}` needs a number")))?;
        let (lo, hi, _) = c.range();
        Ok((c, v.clamp(lo, hi)))
    };
    if let Some(m) = p.get("controls").and_then(Value::as_object).filter(|m| !m.is_empty()) {
        return m.iter().map(|(id, v)| one(id, v)).collect();
    }
    let id = str_p(p, "control").ok_or_else(|| bad(cmd, "need `control` and `value`, or `controls`"))?;
    Ok(vec![one(id, p.get("value").unwrap_or(&Value::Null))?])
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "desk.set";
    let strip = channel_p(s, p, CMD)?;
    let given = controls_p(p, CMD)?;
    let t = time_p(s, p, "").unwrap_or(s.playhead());
    let key = format!("desk:{}:{}", strip.0, given.iter().map(|(c, _)| c.id()).collect::<Vec<_>>().join("+"));
    let mut rest = Vec::new();
    for (c, v) in given {
        // Recording, or playing automation of this control: a gesture, exactly as on a fader.
        let held = gesture_lanes(s, strip, c, v)?;
        if held.is_empty() {
            rest.push((c, v));
        }
        for (lane, x) in held {
            crate::mixer::touch(s, strip, &lane, x, t)?;
        }
    }
    if rest.is_empty() {
        return Ok(json!({"live": true}));
    }
    let at_end = slots_in_use(s);
    let key = merge_p(s, p, key);
    s.edit_sequence_as("Sound Desk", key.as_deref(), |q, cx, _| {
        for (c, v) in rest {
            apply(q, cx.next_id, strip, c, v, t, at_end)?;
        }
        Ok(())
    })?;
    Ok(Value::Null)
}

/// The lanes to touch for `c` at `v` when moving it now is a gesture of an automation pass; empty otherwise.
fn gesture_lanes(s: &Session, strip: TrackId, c: Control, v: f64) -> Result<Vec<(String, f64)>> {
    if !s.mixrec.active() {
        return Ok(Vec::new());
    }
    let seq = seq_of(s)?;
    let Some(tr) = seq.mix_track(strip).filter(|tr| present(seq, tr, c)) else { return Ok(Vec::new()) };
    let held = lanes(seq, tr, c, v);
    let played = tr.mixer.mode.reads() && held.iter().any(|(l, _)| tr.lane(l).is_some_and(Param::is_animated));
    Ok(if tr.mixer.mode.writes() || played { held } else { Vec::new() })
}

/// Let go of the channel's controls: ends the gestures [`set`] made of them, and the drag's undo step.
fn release(s: &mut Session, p: &Value) -> Result<Value> {
    let strip = channel_p(s, p, "desk.release")?;
    let t = time_p(s, p, "").unwrap_or(s.playhead());
    let held: Vec<String> = {
        let seq = seq_of(s)?;
        let Some(tr) = seq.mix_track(strip) else { return Ok(Value::Null) };
        let all = Control::ALL.into_iter().flat_map(|c| lanes(seq, tr, c, 0.0));
        all.map(|(l, _)| l).filter(|l| s.previews.live.get(strip, l).is_some()).collect()
    };
    for lane in held {
        crate::mixer::release(s, strip, &lane, t)?;
    }
    s.history.merge_key = None;
    Ok(Value::Null)
}

// ------------------------------------------------------------------------------------- sounds

/// A ready-made sound: where the knobs go. What it leaves out goes to neutral; gain and the fader stay.
pub struct Sound {
    pub name: &'static str,
    pub set: &'static [(Control, f64)],
}

use Control::{Comp, DeEss, High, HighFreq, Low, LowCut, LowFreq, Mid, MidFreq, Reverb};

/// Our own starting points, to be finished by ear.
pub const SOUNDS: &[Sound] = &[
    Sound {
        name: "Speaker",
        set: &[(LowCut, 90.0), (Low, -2.0), (LowFreq, 180.0), (Mid, -2.5), (MidFreq, 400.0), (High, 2.5), (HighFreq, 5000.0), (Comp, 45.0), (DeEss, 25.0)],
    },
    Sound {
        name: "Voiceover",
        set: &[(LowCut, 80.0), (Low, 1.0), (LowFreq, 140.0), (Mid, -2.0), (MidFreq, 450.0), (High, 3.0), (HighFreq, 6000.0), (Comp, 55.0), (DeEss, 35.0)],
    },
    Sound {
        name: "Choir",
        set: &[(LowCut, 110.0), (Low, -1.5), (LowFreq, 220.0), (Mid, -1.5), (MidFreq, 600.0), (High, 2.0), (HighFreq, 9000.0), (Comp, 20.0), (Reverb, -16.0)],
    },
    // a dip where speech is clearest, so a voice over it is understood
    Sound {
        name: "Music",
        set: &[(LowCut, 30.0), (Low, 1.0), (LowFreq, 90.0), (Mid, -2.0), (MidFreq, 2500.0), (High, 1.0), (HighFreq, 10000.0), (Comp, 10.0)],
    },
    Sound { name: "Crowd", set: &[(LowCut, 120.0), (Low, -3.0), (LowFreq, 200.0), (High, -1.5), (HighFreq, 8000.0), (Comp, 30.0), (Reverb, -22.0)] },
    Sound { name: "Effects", set: &[(LowCut, 40.0), (Comp, 15.0)] },
    Sound { name: "Flat", set: &[] },
];

/// A sound the user saved from a channel (kept in the preferences, so every project has it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedSound {
    pub name: String,
    /// Control id → value.
    pub controls: BTreeMap<String, f64>,
}

/// The controls a sound sets: all but the gain, which belongs to the recording.
fn sound_controls() -> impl Iterator<Item = Control> {
    Control::ALL.into_iter().filter(|c| *c != Control::Gain)
}

/// Where a sound puts each control.
fn sound_values(s: &Session, name: &str) -> Option<Vec<(Control, f64)>> {
    let given: Vec<(Control, f64)> = match s.prefs.audio.desk_sounds.iter().find(|x| x.name == name) {
        Some(x) => x.controls.iter().filter_map(|(id, v)| Some((Control::from_id(id)?, *v))).filter(|(_, v)| v.is_finite()).collect(),
        None => SOUNDS.iter().find(|x| x.name.eq_ignore_ascii_case(name))?.set.to_vec(),
    };
    Some(sound_controls().map(|c| (c, given.iter().find(|(g, _)| *g == c).map_or(c.range().2, |g| g.1))).collect())
}

/// The sound a channel is set to now, if its knobs still stand where one puts them.
pub fn sound_of(s: &Session, seq: &Sequence, tr: &Track, t: Tick) -> Option<String> {
    let now: Vec<(Control, f64)> = sound_controls().map(|c| (c, value(s, seq, tr, c, t))).collect();
    let same = |name: &str| sound_values(s, name).is_some_and(|w| w.iter().zip(&now).all(|(a, b)| (a.1 - b.1).abs() < 0.05));
    s.prefs.audio.desk_sounds.iter().map(|x| x.name.as_str()).chain(SOUNDS.iter().map(|x| x.name)).find(|n| same(n)).map(str::to_owned)
}

fn sound(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "desk.sound";
    let strip = channel_p(s, p, CMD)?;
    let name = str_p(p, "sound").ok_or_else(|| bad(CMD, "need `sound` (a name)"))?;
    let set = sound_values(s, name).ok_or_else(|| bad(CMD, format!("no sound called “{name}”")))?;
    let t = s.playhead();
    let at_end = slots_in_use(s);
    s.edit_sequence(&format!("Sound: {name}"), |q, cx, _| {
        for (c, v) in set {
            // a submix cannot be sent to the reverb: it takes the rest of the sound
            if c == Control::Reverb && q.submix_tracks.iter().any(|x| x.id == strip) {
                continue;
            }
            apply(q, cx.next_id, strip, c, v, t, at_end)?;
        }
        Ok(())
    })?;
    Ok(Value::Null)
}

fn set_sounds(s: &mut Session, sounds: Vec<SavedSound>) -> Result<()> {
    let mut prefs = s.prefs.clone();
    prefs.audio.desk_sounds = sounds;
    s.set_prefs(prefs).map_err(|e| EngineError::Other(format!("saving preferences: {e}")))
}

fn save_sound(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "desk.saveSound";
    let strip = channel_p(s, p, CMD)?;
    let name: String = str_p(p, "name").unwrap_or("").trim().chars().take(40).collect();
    if name.is_empty() {
        return Err(bad(CMD, "the sound needs a name"));
    }
    if SOUNDS.iter().any(|x| x.name.eq_ignore_ascii_case(&name)) {
        return Err(EngineError::Other(format!("“{name}” is a ready-made sound. Choose another name.")));
    }
    let controls = {
        let seq = seq_of(s)?;
        let tr = seq.mix_track(strip).ok_or_else(|| bad(CMD, "no such channel"))?;
        sound_controls().map(|c| (c.id().to_owned(), value(s, seq, tr, c, s.playhead()))).collect()
    };
    let mut all = s.prefs.audio.desk_sounds.clone();
    all.retain(|x| !x.name.eq_ignore_ascii_case(&name));
    all.push(SavedSound { name: name.clone(), controls });
    all.sort_by_key(|x| x.name.to_lowercase());
    set_sounds(s, all)?;
    Ok(json!({"name": name}))
}

fn delete_sound(s: &mut Session, p: &Value) -> Result<Value> {
    let name = str_p(p, "name").unwrap_or("");
    let mut all = s.prefs.audio.desk_sounds.clone();
    let n = all.len();
    all.retain(|x| x.name != name);
    if all.len() == n {
        return Err(bad("desk.deleteSound", format!("no saved sound called “{name}”")));
    }
    set_sounds(s, all)?;
    Ok(Value::Null)
}

// ------------------------------------------------------------------------------------- reverb

/// The reverb's length and warmth (0 … 100) and the preset they match.
pub fn reverb_settings(seq: &Sequence) -> Option<(f64, f64, Option<&'static str>)> {
    let tr = reverb_bus(seq)?;
    let e = &tr.effects[reverb_slot(tr)?];
    let v = |id: &str| e.param(id).and_then(|p| p.value.as_f64()).unwrap_or(50.0);
    let (room, decay, damping) = (v("room"), v("decay"), v("damping"));
    let near = |a: f64, b: f64| (a - b).abs() < 0.05;
    let preset = REVERB_PRESETS.iter().find(|p| near(p.room, room) && near(p.decay, decay) && near(p.damping, damping)).map(|p| p.name);
    Some((decay, damping, preset))
}

fn set_reverb(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "desk.reverb";
    let preset = match str_p(p, "preset") {
        Some(n) => Some(filmcraft_project::essential::reverb_preset(n).ok_or_else(|| bad(CMD, format!("no reverb called “{n}”")))?),
        None => None,
    };
    let mut set: Vec<(&str, f64)> = preset.map(|r| vec![("room", r.room), ("decay", r.decay), ("damping", r.damping)]).unwrap_or_default();
    set.extend(f64_p(p, "length").map(|v| ("decay", v)));
    set.extend(f64_p(p, "warmth").map(|v| ("damping", v)));
    if set.is_empty() || set.iter().any(|x| !x.1.is_finite()) {
        return Err(bad(CMD, "need `preset`, `length` or `warmth`"));
    }
    let key = merge_p(s, p, format!("desk:reverb:{}", set[0].0));
    s.edit_sequence_as("Reverb", key.as_deref(), |q, cx, _| {
        let id = ensure_reverb(q, cx.next_id)?;
        let tr = q.mix_track_mut(id).ok_or(EngineError::NoSequence)?;
        let Some(slot) = reverb_slot(tr) else { return Ok(()) };
        tr.effects[slot].enabled = true;
        for (id, v) in set {
            if let Some(p) = param(&mut tr.effects[slot], id) {
                p.value = ParamValue::Float(v.clamp(0.0, 100.0));
            }
        }
        Ok(())
    })?;
    Ok(Value::Null)
}

// ------------------------------------------------------------------------------------- main

/// The highest level the desk's limiter lets out (dB): room for what MP3 and AAC add.
const CEILING: f64 = -1.0;

fn limiter_slot(effects: &[EffectInstance]) -> Option<usize> {
    effects.iter().position(|e| e.effect == "hard_limiter" && e.post_fader)
}

/// Whether the limiter after the Main fader is on.
pub fn limiter_on(seq: &Sequence) -> bool {
    limiter_slot(&seq.master_effects).is_some_and(|i| seq.master_effects[i].enabled)
}

fn put_limiter(q: &mut Sequence, on: bool) -> Result<()> {
    if let Some(i) = limiter_slot(&q.master_effects) {
        q.master_effects[i].enabled = on;
        return Ok(());
    }
    if !on {
        return Ok(());
    }
    if q.master_effects.len() >= MAX_INSERTS {
        return Err(EngineError::Other(format!("Main has {MAX_INSERTS} effects, the most it can hold. Remove one in the Track Mixer first.")));
    }
    let mut e = find_effect("hard_limiter").ok_or_else(|| EngineError::Other("no Hard Limiter".into()))?.instance();
    e.post_fader = true;
    if let Some(p) = param(&mut e, "max") {
        p.value = ParamValue::Float(CEILING);
    }
    q.master_effects.push(e);
    Ok(())
}

fn limiter(s: &mut Session, p: &Value) -> Result<Value> {
    let on = match bool_p(p, "on") {
        Some(on) => on,
        None => !limiter_on(seq_of(s)?),
    };
    s.edit_sequence("Limiter", |q, _, _| put_limiter(q, on))?;
    Ok(json!({"on": on}))
}

/// A running [`loudness`] measurement.
pub struct PendingLoudness {
    job: u64,
    seq: ItemId,
    target: f64,
    epoch: u64,
    /// The fader level that gives the target, and the loudness it gives.
    found: Arc<Mutex<Option<(f64, f64)>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the loudness is being measured.
pub fn measuring(s: &Session) -> bool {
    !s.loudness_jobs.is_empty()
}

/// Measure the whole film as it is heard and set the Main fader so that its integrated loudness is `target`
/// LUFS, with the limiter on. It runs in the background; one undo step when it is done.
fn loudness(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "desk.loudness";
    let target = f64_p(p, "target").unwrap_or(-14.0);
    if !(-40.0..=-5.0).contains(&target) {
        return Err(bad(CMD, "`target` is from -40 to -5 LUFS"));
    }
    let seq_id = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
    if measuring(s) {
        return Err(EngineError::Other("the loudness is already being measured".into()));
    }
    let seq = seq_of(s)?;
    if seq.strip(MASTER_STRIP).is_some_and(|m| m.lane(LANE_VOLUME).is_some_and(Param::is_animated)) {
        return Err(EngineError::Other("the Main fader is automated: clear its keyframes in the Track Mixer first".into()));
    }
    let sr = seq.settings.sample_rate.max(1);
    let total = seq.duration().to_units_floor(sr as i64).max(0);
    if total == 0 {
        return Err(EngineError::Other("there is no sound to measure yet".into()));
    }
    // measured on a copy with the limiter on
    let mut project = (*s.project).clone();
    let mut fader = {
        let q = project.sequence_mut(seq_id).ok_or(EngineError::NoSequence)?;
        put_limiter(q, true)?;
        q.master_volume_db
    };
    let id = s.jobs.iter().map(|j| j.id).max().unwrap_or(0) + 1;
    let job = crate::Job { id, label: "Measuring loudness".into(), progress: Default::default(), result: Default::default() };
    job.progress.total.store(total as u64, Ordering::Relaxed);
    let found: Arc<Mutex<Option<(f64, f64)>>> = Arc::default();
    let (prog, res, out) = (job.progress.clone(), job.result.clone(), found.clone());
    let provider = s.media.full_res_provider(s.project.clone(), s.services.clone());
    let run = move || {
        let mut done = Err("the film is silent: there is nothing to measure".to_owned());
        // The limiter makes the loudness rise by less than the fader does, so look again after moving it.
        'pass: for pass in 0..4 {
            let Some(q) = project.sequence(seq_id) else { break };
            let mut meter: Option<filmcraft_audio_dsp::LoudnessMeter> = None;
            let mut pos = 0i64;
            prog.done.store(0, Ordering::Relaxed);
            while pos < total {
                if prog.cancel.load(Ordering::Relaxed) {
                    done = Err("stopped".into());
                    break 'pass;
                }
                let n = (total - pos).min(sr as i64) as usize;
                let b = filmcraft_render::audio::mix_sequence(&project, q, pos, n, &provider);
                let chans: Vec<&[f32]> = b.channels.iter().map(Vec::as_slice).collect();
                meter.get_or_insert_with(|| filmcraft_audio_dsp::LoudnessMeter::new(sr as f64, chans.len().max(1))).process(&chans);
                pos += n as i64;
                prog.done.store(pos as u64, Ordering::Relaxed);
            }
            let now = meter.map_or(f64::NEG_INFINITY, |m| m.integrated());
            if !now.is_finite() || now < -69.0 {
                break;
            }
            done = Ok((fader, now));
            let next = (fader + target - now).clamp(FADER_MIN_DB, FADER_MAX_DB);
            if (target - now).abs() < 0.2 || (next - fader).abs() < 0.05 || pass == 3 {
                break;
            }
            fader = next;
            if let Some(q) = project.sequence_mut(seq_id) {
                q.master_volume_db = next;
            }
        }
        let r = match done {
            Ok(f) => {
                *lock(&out) = Some(f);
                Ok(filmcraft_export::Report::default())
            }
            Err(e) => Err(e),
        };
        *lock(&prog.status) = r.as_ref().err().cloned().unwrap_or_default();
        *lock(&res) = Some(r);
        prog.finished.store(true, Ordering::Relaxed);
    };
    let run = crate::export_tools::guard_job(job.progress.clone(), job.result.clone(), run);
    s.jobs.push(job);
    s.loudness_jobs.push(PendingLoudness { job: id, seq: seq_id, target, epoch: s.document_epoch, found: found.clone() });
    if bool_p(p, "wait").unwrap_or(false) || cfg!(target_arch = "wasm32") {
        run();
        poll(s);
        if let Some(Err(e)) = s.jobs.iter().find(|j| j.id == id).and_then(|j| lock(&j.result).clone()) {
            return Err(EngineError::Other(e));
        }
        return Ok(json!({"job": id, "limiter": true, "faderDb": seq_of(s)?.master_volume_db}));
    }
    std::thread::Builder::new().name("gradespace-loudness".into()).spawn(run).map_err(|e| EngineError::Other(e.to_string()))?;
    Ok(json!({"job": id}))
}

/// Set the fader once a measurement is done. Called every frame with the other jobs.
pub fn poll(s: &mut Session) {
    let finished = |s: &Session, id: u64| s.jobs.iter().find(|j| j.id == id).is_none_or(|j| j.progress.finished.load(Ordering::Relaxed));
    while let Some(i) = s.loudness_jobs.iter().position(|j| finished(s, j.job)) {
        let job = s.loudness_jobs.remove(i);
        let cancelled = s.jobs.iter().find(|j| j.id == job.job).is_some_and(|j| j.progress.cancel.load(Ordering::Relaxed));
        if cancelled {
            s.toast("Loudness: stopped, nothing was changed");
            continue;
        }
        let Some((fader, got)) = lock(&job.found).take() else {
            let why = s.jobs.iter().find(|j| j.id == job.job).and_then(|j| lock(&j.result).clone()).and_then(std::result::Result::err);
            s.error_toast("desk.loudness", format!("Loudness: {}", why.unwrap_or_else(|| "it could not be measured".into())));
            continue;
        };
        if job.epoch != s.document_epoch {
            continue;
        }
        let set = s.edit("Set Loudness", |p, _| {
            let q = p.sequence_mut(job.seq).ok_or(EngineError::NoSequence)?;
            put_limiter(q, true)?;
            q.master_volume_db = fader;
            Ok(())
        });
        match set {
            Err(e) => s.error_toast("desk.loudness", format!("Loudness: {e}")),
            Ok(()) if (got - job.target).abs() > 1.0 => {
                s.toast(format!("The film is now {got:.1} LUFS. {:.0} was not reached: raise the quiet channels, then try again.", job.target));
            }
            Ok(()) => s.toast(format!("The film is now {got:.1} LUFS, with the limiter on")),
        }
    }
}

// ------------------------------------------------------------------------------------- commands

fn inspect(s: &mut Session, _: &Value) -> Result<Value> {
    let seq = seq_of(s)?;
    let t = s.playhead();
    let channels: Vec<Value> = seq
        .audio_tracks
        .iter()
        .chain(&seq.submix_tracks)
        .map(|tr| {
            let v: serde_json::Map<String, Value> = Control::ALL.into_iter().map(|c| (c.id().to_owned(), json!(value(s, seq, tr, c, t)))).collect();
            json!({"ref": strip_label(seq, tr.id), "id": tr.id.0, "name": tr.name, "controls": v, "sound": sound_of(s, seq, tr, t)})
        })
        .collect();
    let reverb = reverb_bus(seq)
        .zip(reverb_settings(seq))
        .map(|(b, (length, warmth, preset))| json!({"ref": strip_label(seq, b.id), "length": length, "warmth": warmth, "preset": preset}));
    Ok(json!({
        "channels": channels,
        "reverb": reverb,
        "limiter": limiter_on(seq),
        "sounds": SOUNDS.iter().map(|x| x.name).collect::<Vec<_>>(),
        "saved": s.prefs.audio.desk_sounds.iter().map(|x| x.name.clone()).collect::<Vec<_>>(),
    }))
}

pub fn commands() -> Vec<CommandSpec> {
    type Run = fn(&mut Session, &Value) -> Result<Value>;
    let spec = |id, label, params, run: Run| CommandSpec {
        id,
        label,
        menu: &[],
        shortcut: None,
        params,
        enabled: has_seq,
        run,
        journal: true,
        named: NamedKeys::NONE,
    };
    let anywhere = |c: CommandSpec| CommandSpec { enabled: always, ..c };
    vec![
        CommandSpec { journal: false, ..spec("desk.inspect", "Inspect Sound Desk", "{}", inspect) },
        spec(
            "desk.set",
            "Set Sound Desk Control",
            r#"{"strip":"A1"|"S1"|id,"control":"gain|lowCut|low|lowFreq|mid|midFreq|high|highFreq|comp|deess|noise|reverb","value":f64,"controls":{control:f64}? (several at once),"time":ticks?,"merge":bool?,"begin":bool?}"#,
            set,
        ),
        spec("desk.release", "Release Sound Desk Control", r#"{"strip":"A1"|"S1"|id,"time":ticks?}"#, release),
        spec("desk.sound", "Use a Ready-Made Sound", r#"{"strip":"A1"|"S1"|id,"sound":str}"#, sound),
        spec("desk.saveSound", "Save Channel Sound", r#"{"strip":"A1"|"S1"|id,"name":str}"#, save_sound),
        anywhere(spec("desk.deleteSound", "Delete Saved Sound", r#"{"name":str}"#, delete_sound)),
        spec("desk.reverb", "Set Reverb", r#"{"preset":str?,"length":0..100?,"warmth":0..100?,"merge":bool?,"begin":bool?}"#, set_reverb),
        spec("desk.limiter", "Limiter on Main", r#"{"on":bool?}"#, limiter),
        spec("desk.loudness", "Set Loudness", r#"{"target":lufs?,"wait":bool?}"#, loudness),
    ]
}
