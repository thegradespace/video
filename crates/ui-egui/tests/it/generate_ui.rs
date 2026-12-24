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

#[test]
fn nothing_is_sent_before_the_cost_was_shown() {
    let mut d = Driver::demo();
    d.app().show_panel(filmcraft_ui_egui::dock::PanelKind::Generate);
    d.frames(3);
    // without words there is nothing to ask for
    d.click("generate.make");
    d.frames(3);
    assert!(d.app().ui.generate.asked.is_none());
    assert_eq!(d.app().ui.generate.message.clone(), Some((false, "Describe the shot first.".into())));
    d.app().ui.generate.video = "Slow push in, soft morning light".into();
    for theme in ["dark", "light"] {
        d.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
        d.click("generate.make");
        d.frames(3);
        assert!(d.app().ui.generate.asked.is_some());
        assert!(d.has("generate.send") && !d.has("generate.make"));
        d.picture(theme);
        d.click("generate.back");
        d.frames(3);
        assert!(d.app().ui.generate.asked.is_none());
    }
    for tab in ["music", "sound", "voice"] {
        d.click(&format!("generate.tab.{tab}"));
        d.frames(3);
        d.picture(tab);
    }
    d.click("generate.tab.music");
    d.frames(2);
    d.click("generate.filmLength");
    d.frames(2);
    assert!((10..=360).contains(&d.app().ui.generate.music_seconds) && d.app().ui.generate.music_seconds != 120);
    assert!(d.app().ui.generate.running.is_none(), "nothing was started");
}

#[test]
fn the_clip_tab_works_on_the_selected_clip() {
    use filmcraft_generate::{Price, Request};
    use filmcraft_ui_egui::panels::generate::{Job, Kind};
    let mut d = Driver::demo();
    d.app().show_panel(filmcraft_ui_egui::dock::PanelKind::Generate);
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": []}}));
    d.frames(3);
    d.click("generate.tab.clip");
    d.frames(3);
    d.click("generate.make");
    d.frames(3);
    assert!(d.app().ui.generate.asked.is_none(), "no clip, no request");
    let (clip, seconds) = {
        let q = d.app().session.active_sequence().unwrap();
        let it = q.video_tracks[0].items.iter().find(|i| (3.0..=10.0).contains(&i.duration.seconds())).expect("a clip of 3 to 10 seconds");
        (it.id, it.duration.seconds())
    };
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": [clip.0]}}));
    d.frames(3);
    for job in Job::ALL {
        d.click(&format!("generate.job.{}", job.id()));
        d.frames(3);
        let place = job as usize;
        if matches!(job, Job::Extend | Job::Change) {
            d.app().ui.generate.clip[place].clear();
            d.click("generate.make");
            d.frames(3);
            assert!(d.app().ui.generate.asked.is_none(), "{job:?} needs words");
            d.app().ui.generate.clip[place] = "Gently falling snow".into();
        }
        for theme in ["dark", "light"] {
            d.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
            d.frames(2);
            d.picture(&format!("clip-{}-{theme}", job.id()));
        }
        d.click("generate.make");
        d.frames(3);
        assert_eq!(d.app().ui.generate.message, None);
        let request = d.app().ui.generate.asked.as_ref().expect("asked").request().clone();
        let cost = match (job, &request) {
            (Job::Extend, Request::Video { picture: Some(p), .. }) => {
                assert_eq!(p.bytes[..2], [0xff, 0xd8]);
                0.35
            }
            (Job::Effect, Request::Overlay { .. }) => 0.35,
            (Job::Sound, Request::ClipSound { .. }) => 0.02 * seconds,
            (Job::Change, Request::ClipChange { .. }) => 0.282 * seconds,
            other => panic!("{other:?}"),
        };
        assert!(matches!(request.price(), Price::About(x) if (x - cost).abs() < 1e-6), "{job:?}: {:?}", request.price());
        d.picture(&format!("clip-{}-asked", job.id()));
        d.click("generate.back");
        d.frames(3);
    }
    // a clip that was trimmed after the price was shown is not sent
    d.click("generate.make");
    d.frames(3);
    d.app()
        .session
        .edit_sequence("Trim", |q, _, _| {
            q.find_item_mut(clip).unwrap().1.duration.0 /= 2;
            Ok(())
        })
        .unwrap();
    d.click("generate.send");
    d.frames(3);
    assert!(d.app().ui.generate.running.is_none());
    assert!(d.app().ui.generate.message.clone().is_some_and(|(good, text)| !good && text.contains("Nothing was sent")));
    assert_eq!(d.app().ui.generate.kind, Kind::Clip);
}

#[test]
fn a_flight_needs_a_place_and_no_key() {
    let mut d = Driver::demo();
    d.app().show_panel(filmcraft_ui_egui::dock::PanelKind::Generate);
    d.frames(3);
    d.click("generate.tab.map");
    d.frames(3);
    d.click("generate.map.make");
    d.frames(3);
    assert!(d.app().ui.generate.running.is_none(), "no place, no flight");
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
    assert!(d.app().ui.generate.map.chosen.is_none() && d.app().ui.generate.running.is_none(), "words are not looked up");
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
    assert!(d.app().ui.generate.running.is_none() && d.app().ui.generate.asked.is_none());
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
    assert!(ui.asked.is_none() && ui.running.is_none());
    assert_eq!(filmcraft_engine::clip_generate::selected(&d.app().session).map(|i| i.id), Some(clip));
    assert!(d.has("generate.make"), "the panel came forward");
}
