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
fn a_flight_needs_a_place_and_no_key() {
    let mut d = Driver::demo();
    d.app().show_panel(filmcraft_ui_egui::dock::PanelKind::Generate);
    d.frames(3);
    d.click("generate.tab.map");
    d.frames(3);
    d.click("generate.map.make");
    d.frames(3);
    assert!(d.app().ui.generate.running.is_none(), "no place, no flight");
    let place = |name: &str, detail: &str, lat: f64| filmcraft_map::place::Place { name: name.into(), detail: detail.into(), lat, lon: -0.128 };
    d.app().ui.generate.map.search = "Example Church".into();
    d.app().ui.generate.map.found =
        vec![place("Example Church", "Example Church, High Street, Town", 51.5), place("Example Church Hall", "Example Church Hall, Low Road, Other Town", 52.5)];
    d.frames(3);
    d.click("generate.map.found.0");
    d.frames(3);
    assert_eq!(d.app().ui.generate.map.title, "Example Church");
    d.click("generate.map.found.1");
    d.frames(3);
    assert_eq!(d.app().ui.generate.map.title, "Example Church Hall", "the name follows the place");
    d.app().ui.generate.map.title = "Our church".into();
    d.click("generate.map.found.0");
    d.frames(3);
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
