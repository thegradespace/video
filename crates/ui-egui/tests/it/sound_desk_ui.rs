//! The Sound Desk, worked with the pointer: every knob, fader and button of a channel, the opened channel, the
//! reverb and Main.
//!
//! `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` also writes `desk-*.png` there.

use crate::support::{Drive, Launch, builder, demo_session, driver, egui_rect, pointer_drag_by, save_snapshot, with_snapshots};
use filmcraft_engine::desk::{self, Control};
use filmcraft_ui_egui::dock::{LayoutExt as _, PanelKind};
use serde_json::json;

driver!(Driver);

fn open_at(size: [f32; 2]) -> Driver {
    let mut d = Driver::open(demo_session(), with_snapshots(builder()).with_step_dt(1.0 / 60.0).with_size(egui::vec2(size[0], size[1])));
    d.app().set_workspace("Studio");
    d.frames(2);
    d.click("side.Audio");
    d.frames(4);
    assert!(d.app().ui.dock.is_visible(PanelKind::SoundDesk));
    d
}

fn open() -> Driver {
    open_at([1600.0, 980.0])
}

fn value(d: &mut Driver, track: usize, c: Control) -> f64 {
    let s = &d.app().session;
    let q = s.active_sequence().unwrap();
    desk::value(s, q, &q.audio_tracks[track], c, s.playhead())
}

/// Double-click at `at`, after a pause: egui counts clicks by time alone, so one right after another click would be
/// a third.
fn double_at(d: &mut Driver, at: egui::Pos2) {
    d.frames(40);
    d.ok("ui.click", json!({"x": at.x, "y": at.y, "count": 2}));
    // the presses and releases go in one a frame
    d.frames(10);
}

fn double(d: &mut Driver, id: &str) {
    let r = egui_rect(d.expect_rect(id));
    double_at(d, r.center());
}

/// Drag the element `id` by `dy` points.
fn drag(d: &mut Driver, id: &str, dx: f32, dy: f32) {
    let r = egui_rect(d.expect_rect(id));
    pointer_drag_by(d, r.center(), dx, dy, 6, 3);
}

fn undo_steps(d: &mut Driver) -> usize {
    d.app().session.history.undo.len()
}

#[test]
fn every_knob_of_a_channel_turns_in_one_undo_step_and_double_click_puts_it_back() {
    let mut d = open();
    for c in [Control::Gain, Control::LowCut, Control::Low, Control::Mid, Control::High, Control::Comp, Control::Reverb] {
        let id = format!("desk.A1.{}", c.id());
        let neutral = c.range().2;
        let steps = undo_steps(&mut d);
        drag(&mut d, &id, 0.0, -50.0);
        let up = value(&mut d, 0, c);
        assert!(up > neutral, "{id} went up: {up}");
        assert_eq!(undo_steps(&mut d), steps + 1, "{id}: one step");
        assert_eq!(value(&mut d, 1, c), neutral, "{id}: the other channels stay");
        double(&mut d, &id);
        d.frames(2);
        assert_eq!(value(&mut d, 0, c), neutral, "{id} is back");
    }
}

#[test]
fn fader_pan_mute_and_solo_work_on_every_strip() {
    let mut d = open();
    drag(&mut d, "desk.A2.fader", 0.0, 40.0);
    drag(&mut d, "desk.A2.pan", 0.0, -40.0);
    d.click("desk.A2.mute");
    d.click("desk.A1.solo");
    drag(&mut d, "desk.main.fader", 0.0, 30.0);
    d.frames(2);
    let q = d.app().session.active_sequence().unwrap();
    let a2 = &q.audio_tracks[1];
    assert!(a2.volume_db < -3.0 && a2.pan > 10.0 && a2.muted, "{} {} {}", a2.volume_db, a2.pan, a2.muted);
    assert!(q.audio_tracks[0].solo && q.master_volume_db < -2.0);
    double(&mut d, "desk.A2.fader");
    double(&mut d, "desk.A2.pan");
    d.click("desk.A2.mute");
    d.click("desk.A1.solo");
    d.frames(2);
    let q = d.app().session.active_sequence().unwrap();
    let a2 = &q.audio_tracks[1];
    assert!(
        a2.volume_db == 0.0 && a2.pan == 0.0 && !a2.muted && !q.audio_tracks[0].solo,
        "{} {} {} {}",
        a2.volume_db,
        a2.pan,
        a2.muted,
        q.audio_tracks[0].solo
    );
}

#[test]
fn a_channel_opens_by_its_name_or_a_double_click_and_every_part_of_it_works() {
    let mut d = open();
    let r = egui_rect(d.expect_rect("desk.A1.sound"));
    // the bare strip beside the sound menu
    double_at(&mut d, egui::pos2(r.min.x - 4.0, r.min.y + 40.0));
    d.frames(3);
    assert!(d.has("desk.channel.curve"), "a double-click opens it");
    d.click("desk.channel.back");
    d.frames(2);
    assert!(!d.has("desk.channel.curve"));
    d.click("desk.A1.name");
    d.frames(3);
    for c in [Control::Gain, Control::LowCut, Control::Low, Control::Mid, Control::High, Control::Noise, Control::DeEss, Control::Comp, Control::Reverb] {
        drag(&mut d, &format!("desk.channel.{}", c.id()), 0.0, -40.0);
        assert!(value(&mut d, 0, c) > c.range().2, "{}", c.id());
        double(&mut d, &format!("desk.channel.{}", c.id()));
        d.frames(2);
        assert_eq!(value(&mut d, 0, c), c.range().2, "{}", c.id());
    }
    // a dot of the curve moves pitch and level together, in one step
    let steps = undo_steps(&mut d);
    drag(&mut d, "desk.channel.node.mid", -60.0, 30.0);
    assert!(value(&mut d, 0, Control::Mid) < -2.0 && value(&mut d, 0, Control::MidFreq) < 700.0);
    assert_eq!(undo_steps(&mut d), steps + 1);
    drag(&mut d, "desk.channel.node.lowCut", 90.0, 0.0);
    assert!(value(&mut d, 0, Control::LowCut) > 40.0);
    // another channel's name goes there
    d.click("desk.A2.name");
    d.frames(2);
    let a2 = d.app().session.active_sequence().unwrap().audio_tracks[1].id.0;
    assert_eq!(d.app().ui.desk_open, Some(a2));
}

#[test]
fn sounds_are_chosen_and_saved_from_the_menus() {
    let mut d = open();
    d.click("desk.A1.sound");
    d.frames(2);
    d.click("desk.A1.sound.Speaker");
    d.frames(3);
    assert_eq!(value(&mut d, 0, Control::LowCut), 90.0);
    d.click("desk.A1.name");
    d.frames(3);
    d.click("desk.channel.save");
    d.frames(3);
    crate::support::step(&mut d.harness, |i| i.events.push(egui::Event::Text("Pastor".into())));
    d.frames(2);
    d.click("desk.channel.save.ok");
    d.frames(3);
    assert_eq!(d.app().session.prefs.audio.desk_sounds.len(), 1, "{}", d.app().ui.status);
    d.click("desk.A2.name");
    d.frames(2);
    d.click("desk.channel.sound");
    d.frames(2);
    d.click("desk.channel.sound.Pastor");
    d.frames(3);
    assert_eq!(value(&mut d, 1, Control::LowCut), 90.0);
    d.click("desk.channel.sound");
    d.frames(2);
    d.click("desk.channel.sound.delete.Pastor");
    d.frames(3);
    assert!(d.app().session.prefs.audio.desk_sounds.is_empty());
}

#[test]
fn the_reverb_and_main_strips_work() {
    let mut d = open();
    drag(&mut d, "desk.A1.reverb", 0.0, -90.0);
    d.frames(3);
    assert!(d.has("desk.reverb.fader"), "the reverb has a fader once something goes to it");
    d.click("desk.reverb.preset");
    d.frames(2);
    d.click("desk.reverb.preset.Stone Church");
    d.frames(2);
    let steps = undo_steps(&mut d);
    drag(&mut d, "desk.reverb.length", 0.0, 40.0);
    let (length, _, preset) = desk::reverb_settings(d.app().session.active_sequence().unwrap()).unwrap();
    assert!(length < 80.0 && preset.is_none(), "{length}");
    assert_eq!(undo_steps(&mut d), steps + 1);
    d.click("desk.main.limiter");
    d.frames(2);
    assert!(desk::limiter_on(d.app().session.active_sequence().unwrap()));
    d.click("desk.main.loudness");
    d.frames(2);
    d.click("desk.main.loudness.-14");
    let start = std::time::Instant::now();
    while undo_steps(&mut d) < steps + 3 && start.elapsed().as_secs() < 60 {
        d.frames(2);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(undo_steps(&mut d), steps + 3, "{}", d.app().ui.status);
    assert!(d.app().session.active_sequence().unwrap().master_volume_db != 0.0);
}

#[test]
fn pictures_with_named_channels_and_nothing_cut_off() {
    for (size, name) in [([1600.0, 980.0], "wide"), ([1440.0, 810.0], "laptop"), ([1180.0, 700.0], "small")] {
        let mut d = open_at(size);
        d.exec("sequence.addTracks", json!({"video": 0, "audio": 3}));
        for (k, (track, sound, db)) in [
            ("Speaker", "Speaker", -2.0),
            ("Choir", "Choir", -5.0),
            ("Music", "Music", -14.0),
            ("Voiceover", "Voiceover", 0.0),
            ("Crowd in the hall", "Crowd", -18.0),
        ]
        .into_iter()
        .enumerate()
        {
            let strip = format!("A{}", k + 1);
            if k < d.app().session.active_sequence().unwrap().audio_tracks.len() {
                d.exec("mixer.setStrip", json!({"strip": strip, "name": track, "volumeDb": db, "pan": if k == 1 { -30.0 } else { 0.0 }}));
                d.exec("desk.sound", json!({"strip": strip, "sound": sound}));
            }
        }
        d.exec("desk.limiter", json!({"on": true}));
        d.frames(3);
        let desk = egui_rect(d.expect_rect("panel.SoundDesk"));
        for id in ["desk.A1.name", "desk.A1.fader", "desk.main.fader", "desk.main.limiter"] {
            assert!(desk.contains_rect(egui_rect(d.expect_rect(id))), "{name}: {id} is inside the panel");
        }
        for mode in ["dark", "light"] {
            d.app().session.prefs.appearance.appearance_mode = mode.into();
            save_snapshot(&mut d, 20, &format!("desk-{name}-{mode}.png"));
        }
        d.click("desk.A1.name");
        d.frames(3);
        for id in ["desk.channel.comp", "desk.channel.pan", "desk.channel.save", "desk.main.fader"] {
            assert!(desk.contains_rect(egui_rect(d.expect_rect(id))), "{name}: {id} is inside the panel");
        }
        for mode in ["light", "dark"] {
            d.app().session.prefs.appearance.appearance_mode = mode.into();
            save_snapshot(&mut d, 20, &format!("desk-{name}-open-{mode}.png"));
        }
        for panel in ["EssentialSound", "TextToSpeech"] {
            d.ok("ui.panel.show", json!({"panel": panel}));
            save_snapshot(&mut d, 20, &format!("desk-{name}-{panel}.png"));
        }
    }
}

/// In a small window the channels scroll beside Main. Every one can be reached, and what is reported of a channel half
/// out of sight is the part that shows.
#[test]
fn every_channel_is_reached_and_works_in_a_small_window() {
    let mut d = open_at([1180.0, 700.0]);
    d.exec("sequence.addTracks", json!({"video": 0, "audio": 5}));
    d.frames(3);
    let n = d.app().session.active_sequence().unwrap().audio_tracks.len();
    let main = egui_rect(d.expect_rect("desk.main.fader")).min.x;
    let mut soloed = 0;
    for _ in 0..40 {
        let next = soloed;
        for k in next..n {
            let id = format!("desk.A{}.solo", k + 1);
            if !d.has(&id) {
                break;
            }
            assert!(egui_rect(d.expect_rect(&id)).max.x <= main, "{id} does not reach under Main");
            d.click(&id);
            d.frames(3);
            assert!(d.app().session.active_sequence().unwrap().audio_tracks[k].solo, "{id} works");
            soloed = k + 1;
        }
        if soloed == n {
            break;
        }
        let bar = egui_rect(d.expect_rect("desk.scroll"));
        pointer_drag_by(&mut d, bar.center(), 40.0, 0.0, 4, 3);
    }
    assert_eq!(soloed, n, "every channel was reached");
}
