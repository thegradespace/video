//! Gradespace Video: the Generate panel, and camera moves and looks in the Effects panel. Nothing
//! here sends a request or opens the keychain.
//!
//! Set `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` to also write `generate-*.png`.

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};
use serde_json::json;

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        Self::open(demo_session(), with_snapshots(builder()))
    }
    fn picture(&mut self, name: &str) {
        // the monitor's picture is drawn on another thread
        for _ in 0..6 {
            self.frames(3);
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
        save_snapshot(self, 2, &format!("generate-{name}.png"));
    }
}

/// Opens the chat's form for `kind`, from its menu.
fn open_form(d: &mut Driver, kind: &str) {
    if d.has("generate.cancel") {
        d.click("generate.cancel");
        d.frames(3);
    }
    d.click("assistant.make");
    d.frames(5);
    d.click(&format!("generate.kind.{kind}"));
    d.frames(5);
}

#[test]
fn every_kind_opens_from_the_chat_and_nothing_goes_without_words() {
    let mut d = Driver::demo();
    d.click("side.Assistant");
    d.frames(4);
    d.click("assistant.make");
    d.frames(5);
    d.picture("menu");
    d.click("assistant.make");
    d.frames(4);
    assert!(!d.has("generate.kind.video"), "the same button closes the menu");
    open_form(&mut d, "video");
    d.click("generate.make");
    d.frames(3);
    assert_eq!(d.app().ui.generate.message.clone(), Some((false, "Describe the shot first.".into())));
    for kind in ["music", "sound", "voice"] {
        open_form(&mut d, kind);
        assert!(d.has("generate.make"), "{kind}");
        d.click("generate.make");
        d.frames(3);
        assert!(d.app().ui.generate.form && d.app().ui.generate.message.is_some(), "{kind} needs words");
        d.picture(kind);
    }
    open_form(&mut d, "music");
    d.click("generate.filmLength");
    d.frames(2);
    assert!((10..=360).contains(&d.app().ui.generate.music_seconds) && d.app().ui.generate.music_seconds != 120);
    assert!(d.app().ui.generate.makings.is_empty(), "nothing was started");
}

#[test]
fn the_clip_form_works_on_the_selected_clip() {
    use filmcraft_ui_egui::panels::generate::Job;
    let mut d = Driver::demo();
    d.click("side.Assistant");
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": []}}));
    d.frames(3);
    open_form(&mut d, "clip");
    d.click("generate.make");
    d.frames(3);
    assert!(d.app().ui.generate.form && d.app().ui.generate.makings.is_empty(), "no clip, no request");
    let clip = {
        let q = d.app().session.active_sequence().unwrap();
        q.video_tracks[0].items.iter().find(|i| (3.0..=10.0).contains(&i.duration.seconds())).expect("a clip of 3 to 10 seconds").id
    };
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": [clip.0]}}));
    d.frames(3);
    for job in Job::ALL {
        d.click(&format!("generate.job.{}", job.id()));
        d.frames(3);
        if matches!(job, Job::Extend | Job::Change) {
            d.app().ui.generate.clip[job as usize].clear();
            d.click("generate.make");
            d.frames(3);
            assert!(d.app().ui.generate.message.is_some(), "{job:?} needs words");
            d.app().ui.generate.clip[job as usize] = "Gently falling snow".into();
        }
        d.picture(&format!("clip-{}", job.id()));
    }
    assert!(d.app().ui.generate.makings.is_empty());
}

#[test]
fn a_flight_needs_a_place_and_no_key() {
    let mut d = Driver::demo();
    d.click("side.Maps");
    d.frames(4);
    d.click("generate.map.make");
    d.frames(3);
    assert!(d.app().ui.generate.makings.is_empty(), "no place, no flight");
    let paste = |d: &mut Driver, text: &str| {
        d.click("generate.map.search");
        d.frames(2);
        d.ok("ui.key", json!({"key": "Cmd+A"}));
        d.ok("ui.type", json!({"text": text}));
        d.frames(6);
    };
    paste(&mut d, "https://www.google.com/maps/place/Example+Church/@51.5,-0.128,17z");
    assert_eq!(d.app().ui.generate.map.chosen.as_ref().map(|p| p.lat), Some(51.5));
    assert_eq!(d.app().ui.generate.map.title, "Example Church");
    paste(&mut d, "https://maps.apple.com/?ll=52.5,-0.128&q=Example%20Hall");
    assert_eq!(d.app().ui.generate.map.title, "Example Hall", "the name follows the place");
    paste(&mut d, "Example Church, High Street");
    assert!(d.app().ui.generate.map.chosen.is_none() && d.app().ui.generate.makings.is_empty(), "words are not looked up");
    d.picture("map-words");
    paste(&mut d, "https://www.google.com/maps/place/Example+Church/@51.5,-0.128,17z");
    d.app().ui.generate.map.title = "Our church".into();
    paste(&mut d, "https://maps.apple.com/?ll=52.5,-0.128&q=Example%20Hall");
    assert_eq!(d.app().ui.generate.map.title, "Our church", "the user's own name stays");
    d.click("generate.map.look.paper");
    d.click("generate.map.from.world");
    for theme in ["dark", "light"] {
        d.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
        d.frames(3);
        d.picture(&format!("map-{theme}"));
    }
    assert!(d.app().ui.generate.makings.is_empty());
}

#[test]
fn looks_are_listed_by_folder() {
    let mut d = Driver::demo();
    d.app().show_panel(filmcraft_ui_egui::dock::PanelKind::Effects);
    for folder in ["Presets", "Presets/Camera moves", "Presets/Cinematic looks", "Presets/Film bars"] {
        d.app().ui.expanded_fx.push(folder.into());
    }
    d.frames(3);
    assert!(d.has("effects.preset.Camera moves ▸ Push in"));
    d.picture("effects");
    for preset in ["Cinematic looks ▸ Warm story", "Cinematic looks ▸ Soft memory", "Cinematic looks ▸ Classic mono"] {
        d.ok("engine.execute", json!({"command": "presets.applyToSequence", "params": {"preset": preset}}));
        d.frames(2);
        d.picture(&format!("look-{}", preset.rsplit(' ').next().unwrap()));
    }
    d.ok("engine.execute", json!({"command": "presets.applyToSequence", "params": {"preset": "Film bars ▸ Wide"}}));
    d.frames(2);
    d.picture("bars");
}

#[test]
fn the_clip_menu_opens_the_panel_on_a_job() {
    use filmcraft_ui_egui::panels::generate::{Job, Kind};
    let mut d = Driver::demo();
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[1].id;
    d.ok("ui.click", json!({"id": format!("timeline.clip.{}", clip.0), "button": "right"}));
    d.frames(3);
    d.click("timeline.clipMenu.generate");
    d.frames(3);
    d.click("timeline.clipMenu.generate.change");
    d.frames(3);
    let ui = &d.app().ui.generate;
    assert_eq!((ui.kind, ui.job), (Kind::Clip, Job::Change));
    assert!(ui.form && ui.makings.is_empty());
    assert_eq!(filmcraft_engine::clip_generate::selected(&d.app().session).map(|i| i.id), Some(clip));
    assert!(d.has("generate.make"), "the panel came forward");
}
