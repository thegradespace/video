//! The Sound Desk: its knobs are ordinary track effects and sends, heard in the mix.

use super::*;
use crate::desk::{CHAIN, Control, SOUNDS};
use serde_json::json;

fn demo() -> Session {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    s
}

fn set(s: &mut Session, control: &str, value: f64) {
    s.execute("desk.set", json!({"strip": "A1", "control": control, "value": value})).unwrap();
}

fn get(s: &Session, c: Control) -> f64 {
    let q = s.active_sequence().unwrap();
    desk::value(s, q, &q.audio_tracks[0], c, s.playhead())
}

fn effects(s: &Session) -> Vec<String> {
    s.active_sequence().unwrap().audio_tracks[0].effects.iter().map(|e| e.effect.clone()).collect()
}

/// Loudness of the first seconds of the film.
fn rms(s: &Session) -> f64 {
    let q = s.active_sequence().unwrap();
    let provider = s.media.provider(s.project.clone(), s.services.clone());
    let b = filmcraft_render::audio::mix_sequence(&s.project, q, 0, 96_000, &provider);
    let sum: f64 = b.channels.iter().flatten().map(|x| f64::from(*x) * f64::from(*x)).sum();
    10.0 * (sum / (b.channels.len() * b.frames()) as f64).log10()
}

#[test]
fn every_control_reads_back_what_was_set_in_one_step() {
    let mut s = demo();
    for c in Control::ALL {
        let (lo, hi, neutral) = c.range();
        assert!((get(&s, c) - neutral).abs() < 1e-9, "{} starts neutral", c.id());
        let v = lo + (hi - lo) * 0.7;
        let steps = s.history.undo.len();
        set(&mut s, c.id(), v);
        assert_eq!(s.history.undo.len(), steps + 1, "{} is one step", c.id());
        assert!((get(&s, c) - v).abs() < 1e-6, "{}: {} is not {v}", c.id(), get(&s, c));
        s.execute("edit.undo", json!({})).unwrap();
        assert!((get(&s, c) - neutral).abs() < 1e-9, "{} is undone", c.id());
        assert!(effects(&s).is_empty() && s.active_sequence().unwrap().submix_tracks.is_empty());
    }
}

#[test]
fn neutral_adds_nothing_and_the_effects_keep_their_order() {
    let mut s = demo();
    for c in Control::ALL {
        set(&mut s, c.id(), c.range().2);
    }
    assert!(effects(&s).is_empty());
    for c in ["comp", "low", "gain", "deess", "noise"] {
        set(&mut s, c, 10.0);
    }
    assert_eq!(effects(&s), CHAIN);
    // the ones that do nothing are switched off, and come back with the knob
    set(&mut s, "comp", 0.0);
    assert!(!s.active_sequence().unwrap().audio_tracks[0].effects[4].enabled);
    set(&mut s, "comp", 40.0);
    assert!(s.active_sequence().unwrap().audio_tracks[0].effects[4].enabled);
}

#[test]
fn a_full_channel_says_so_and_changes_nothing() {
    let mut s = demo();
    for _ in 0..5 {
        s.execute("mixer.addInsert", json!({"strip": "A1", "effect": "delay"})).unwrap();
    }
    let e = s.execute("desk.set", json!({"strip": "A1", "control": "comp", "value": 50.0})).unwrap_err().to_string();
    assert!(e.contains("Track Mixer"), "{e}");
    assert_eq!(effects(&s).len(), 5);
    // the reverb is a send, not an effect
    set(&mut s, "reverb", -12.0);
}

#[test]
fn a_drag_is_one_undo_step_and_the_next_drag_another() {
    let mut s = demo();
    let steps = s.history.undo.len();
    for drag in 0..2 {
        for k in 0..10 {
            s.execute("desk.set", json!({"strip": "A1", "control": "high", "value": f64::from(k), "merge": true, "begin": k == 0})).unwrap();
        }
        s.execute("desk.release", json!({"strip": "A1", "control": "high"})).unwrap();
        assert_eq!(s.history.undo.len(), steps + drag + 1);
    }
}

#[test]
fn the_knobs_are_heard() {
    let mut s = demo();
    let flat = rms(&s);
    set(&mut s, "gain", 6.0);
    assert!((rms(&s) - flat - 6.0).abs() < 1.5, "gain: {} from {flat}", rms(&s));
    s.execute("edit.undo", json!({})).unwrap();
    for (c, v) in [("lowCut", 400.0), ("low", -15.0), ("mid", 15.0), ("high", 15.0), ("comp", 100.0), ("reverb", 0.0)] {
        let provider = |s: &Session| s.media.provider(s.project.clone(), s.services.clone());
        let mix = |s: &Session| filmcraft_render::audio::mix_sequence(&s.project, s.active_sequence().unwrap(), 48_000, 48_000, &provider(s));
        let before = mix(&s);
        set(&mut s, c, v);
        let after = mix(&s);
        let diff = before.channels.iter().flatten().zip(after.channels.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(diff > 1e-4, "{c} changes the sound ({diff})");
        assert!(after.channels.iter().flatten().all(|x| x.is_finite()));
        s.execute("edit.undo", json!({})).unwrap();
    }
}

#[test]
fn channels_share_one_reverb_and_soloing_one_leaves_the_others_out() {
    let mut s = demo();
    set(&mut s, "reverb", -10.0);
    s.execute("desk.set", json!({"strip": "A2", "control": "reverb", "value": -20.0})).unwrap();
    assert_eq!(s.active_sequence().unwrap().submix_tracks.len(), 1);
    s.execute("desk.reverb", json!({"preset": "Stone Church"})).unwrap();
    assert_eq!(desk::reverb_settings(s.active_sequence().unwrap()).unwrap().2, Some("Stone Church"));
    s.execute("desk.reverb", json!({"length": 33.0})).unwrap();
    assert_eq!(desk::reverb_settings(s.active_sequence().unwrap()).map(|r| (r.0, r.2)), Some((33.0, None)));
    assert!(s.execute("desk.set", json!({"strip": "S1", "control": "reverb", "value": -3.0})).is_err(), "not into itself");
    // solo A1: the same as with A2 muted
    let provider = |s: &Session| s.media.provider(s.project.clone(), s.services.clone());
    let mix = |s: &Session| filmcraft_render::audio::mix_sequence(&s.project, s.active_sequence().unwrap(), 48_000, 24_000, &provider(s));
    s.execute("mixer.setStrip", json!({"strip": "A1", "solo": true})).unwrap();
    let solo = mix(&s);
    s.execute("mixer.setStrip", json!({"strip": "A1", "solo": false})).unwrap();
    for i in 2..=s.active_sequence().unwrap().audio_tracks.len() {
        s.execute("mixer.setStrip", json!({"strip": format!("A{i}"), "muted": true})).unwrap();
    }
    let muted = mix(&s);
    let diff = solo.channels.iter().flatten().zip(muted.channels.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    assert!(diff < 1e-5, "{diff}");
}

#[test]
fn ready_made_and_saved_sounds() {
    let mut s = demo();
    set(&mut s, "gain", 4.0);
    set(&mut s, "noise", 30.0);
    for x in SOUNDS {
        s.execute("desk.sound", json!({"strip": "A1", "sound": x.name})).unwrap();
        for (c, v) in x.set {
            assert!((get(&s, *c) - v).abs() < 1e-6, "{}: {}", x.name, c.id());
        }
        assert_eq!(get(&s, Control::Noise), 0.0, "{}: what it leaves out is neutral", x.name);
        assert_eq!(get(&s, Control::Gain), 4.0, "the gain stays");
        let q = s.active_sequence().unwrap();
        assert_eq!(desk::sound_of(&s, q, &q.audio_tracks[0], s.playhead()).as_deref(), Some(x.name));
    }
    s.execute("desk.sound", json!({"strip": "A1", "sound": "Choir"})).unwrap();
    set(&mut s, "mid", 5.0);
    assert!(s.execute("desk.saveSound", json!({"strip": "A1", "name": "speaker"})).is_err());
    s.execute("desk.saveSound", json!({"strip": "A1", "name": " Our choir "})).unwrap();
    s.execute("desk.sound", json!({"strip": "A2", "sound": "Our choir"})).unwrap();
    let q = s.active_sequence().unwrap();
    assert_eq!(desk::value(&s, q, &q.audio_tracks[1], Control::Mid, s.playhead()), 5.0);
    assert_eq!(desk::sound_of(&s, q, &q.audio_tracks[1], s.playhead()).as_deref(), Some("Our choir"));
    s.execute("desk.deleteSound", json!({"name": "Our choir"})).unwrap();
    assert!(s.execute("desk.sound", json!({"strip": "A2", "sound": "Our choir"})).is_err());
}

#[test]
fn a_knob_records_automation_like_a_fader() {
    let mut s = demo();
    set(&mut s, "high", 1.0);
    s.execute("mixer.setStrip", json!({"strip": "A1", "mode": "Latch"})).unwrap();
    s.execute("mixer.recordStart", json!({})).unwrap();
    let sec = filmcraft_time::TICKS_PER_SECOND;
    for (t, v) in [(sec, 2.0), (2 * sec, 8.0)] {
        s.execute("desk.set", json!({"strip": "A1", "control": "high", "value": v, "time": t, "merge": true})).unwrap();
    }
    s.execute("desk.release", json!({"strip": "A1", "control": "high", "time": 2 * sec})).unwrap();
    s.execute("mixer.recordStop", json!({"time": 3 * sec})).unwrap();
    let q = s.active_sequence().unwrap();
    let at = |t: i64| desk::value(&s, q, &q.audio_tracks[0], Control::High, Tick(t));
    assert!((at(sec) - 2.0).abs() < 0.1 && (at(2 * sec) - 8.0).abs() < 0.1, "{} {}", at(sec), at(2 * sec));
}

#[test]
fn loudness_sets_the_main_fader_and_turns_the_limiter_on() {
    let mut s = demo();
    let steps = s.history.undo.len();
    s.execute("desk.loudness", json!({"target": -20.0, "wait": true})).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    let q = s.active_sequence().unwrap();
    assert!(desk::limiter_on(q) && !desk::measuring(&s));
    let sr = q.settings.sample_rate;
    let provider = s.media.provider(s.project.clone(), s.services.clone());
    let b = filmcraft_render::audio::mix_sequence(&s.project, q, 0, q.duration().to_units_floor(i64::from(sr)) as usize, &provider);
    let chans: Vec<&[f32]> = b.channels.iter().map(Vec::as_slice).collect();
    let got = filmcraft_audio_dsp::loudness::measure(&chans, f64::from(sr)).integrated_lufs;
    assert!((got + 20.0).abs() < 0.5, "{got}");
    s.execute("edit.undo", json!({})).unwrap();
    assert!(!desk::limiter_on(s.active_sequence().unwrap()));
    s.execute("desk.limiter", json!({})).unwrap();
    assert!(desk::limiter_on(s.active_sequence().unwrap()));
}
