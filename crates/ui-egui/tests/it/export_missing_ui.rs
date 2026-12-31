//! The question before an export with missing clips: it stops Export, Send to Queue and Quick
//! Export, names each clip and where it is used, finds them one by one or by folder, and goes on
//! only when told to.
//!
//! Set `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` to also write `missing-*.png` there.

use std::path::PathBuf;

use crate::media_ui::{moved_project, tmp_dir};
use crate::support::{Drive, builder, driver, save_snapshot, with_snapshots};
use filmcraft_engine::Session;
use filmcraft_engine::project::TrackKind;
use filmcraft_time::{FrameRate, Tick, TimeRange};
use serde_json::json;

driver! {
    Driver {
        root: PathBuf,
    };
    const CLICK_SETTLE: usize = 3;
}

impl Driver {
    /// The Export page of a project whose two clips were moved to `<root>/Moved/Media`.
    fn new(name: &str) -> Self {
        let root = tmp_dir(name);
        let path = moved_project(&root);
        let mut s = Session::default();
        s.execute("file.open", json!({"path": path})).unwrap();
        s.offline.prompt = false; // Link Media was cancelled
        let (harness, tx) = crate::support::launch(s, with_snapshots(builder()));
        let mut d = crate::support::start(Driver { harness, tx, root });
        let location = d.root.to_string_lossy().into_owned();
        d.ok("ui.set", json!({"mode": "export", "export": {"location": location, "fileName": "film", "range": "entire"}}));
        d.frames(4);
        d
    }

    fn jobs(&mut self) -> usize {
        self.app().session.jobs.len()
    }

    fn asks(&mut self) -> bool {
        self.has("missingClips")
    }

    fn says(&mut self) -> String {
        self.find_element("missingClips").map(|e| e["label"].as_str().unwrap_or_default().to_string()).unwrap_or_default()
    }

    fn moved(&self, file: &str) -> String {
        self.root.join("Moved/Media").join(file).to_string_lossy().into_owned()
    }

    fn pictures(&mut self, name: &str) {
        for theme in ["dark", "light"] {
            self.exec(&format!("view.theme.{theme}"), json!({}));
            self.frames(3);
            save_snapshot(self, 3, &format!("missing-{name}-{theme}.png"));
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn export_asks_about_missing_clips_and_cancel_exports_nothing() {
    let mut d = Driver::new("missing-ask");
    d.click("export.button");
    assert_eq!(d.says(), "2 clips are missing. They would show as red cards in your film.");
    assert_eq!(d.elements("missingClips.find.").len(), 2);
    d.pictures("two");
    d.click("missingClips.cancel");
    assert!(!d.asks());
    assert_eq!(d.jobs(), 0, "nothing was exported");
    // a sound-only file has no red card to show, only the silence of the one clip on a sound track
    let mut p = (*d.app().session.project).clone();
    let seq = d.app().session.state.active_sequence.unwrap();
    let first = p.sequence(seq).unwrap().video_tracks[0].items[0].clone();
    let sound = p.make_track_item(first.item, TrackKind::Audio, first.start, TimeRange::new(Tick::ZERO, first.duration), FrameRate::FPS_24).unwrap();
    p.sequence_mut(seq).unwrap().audio_tracks[0].items.push(sound);
    d.app().session.project = std::sync::Arc::new(p);
    d.app().ui.export.settings.format = filmcraft_engine::export::Format::Wav;
    d.frames(2);
    d.click("export.button");
    assert_eq!(d.says(), "1 clip is missing. There would be silence where it should play.");
}

#[test]
fn export_anyway_exports_and_every_way_out_asks() {
    let mut d = Driver::new("missing-anyway");
    d.click("export.sendToQueue");
    assert!(d.asks());
    assert!(d.app().session.export_queue.items.is_empty());
    d.click("missingClips.export");
    assert_eq!(d.app().session.export_queue.items.len(), 1);
    d.click("header.quickExport");
    d.click("quickExport.go");
    assert!(d.asks());
    d.click("missingClips.cancel");
    assert_eq!(d.jobs(), 0);
    d.click("export.button");
    d.click("missingClips.export");
    assert!(!d.asks());
    // the queued item has this name already, so the replace question comes next, as it always did
    d.click("overwrite.keepBoth");
    assert_eq!(d.jobs(), 1);
}

#[test]
fn finding_clips_in_a_folder_clears_the_list_and_then_exports() {
    let mut d = Driver::new("missing-folder");
    let empty = d.root.join("Empty");
    std::fs::create_dir_all(&empty).unwrap();
    let empty = empty.to_string_lossy().into_owned();
    d.app().hooks.pick_folder = Some(Box::new(move || Some(empty.clone())));
    d.click("export.button");
    d.click("missingClips.findAll");
    d.frames(4);
    assert_eq!(d.elements("missingClips.find.").len(), 2, "an empty folder finds nothing");
    d.pictures("not-there");
    let folder = d.moved("");
    d.app().hooks.pick_folder = Some(Box::new(move || Some(folder.clone())));
    d.click("missingClips.findAll");
    d.frames(4);
    assert!(d.says().starts_with("All the clips are here."), "{}", d.says());
    assert_eq!(d.jobs(), 0, "it waits to be told");
    d.pictures("found");
    d.click("missingClips.export");
    assert_eq!(d.jobs(), 1);
    // with nothing missing, Send to Queue never asks
    d.app().ui.export.file_name = "second".into();
    d.frames(2);
    d.click("export.sendToQueue");
    assert!(!d.asks());
}

#[test]
fn finding_one_clip_refuses_a_different_one() {
    let mut d = Driver::new("missing-one");
    let night = d.moved("Night.mov");
    // Only the first clip is left missing: the other goes back where it was.
    std::fs::create_dir_all(d.root.join("Media")).unwrap();
    std::fs::copy(&night, d.root.join("Media/Night.mov")).unwrap();
    d.app().hooks.pick_file_for_relink = Some(Box::new(move |_, _| Some(night.clone())));
    d.click("export.button");
    assert!(d.says().starts_with("1 clip is missing."), "{}", d.says());
    assert!(!d.has("missingClips.findAll"));
    d.click("missingClips.find.0");
    d.frames(4);
    assert!(d.says().starts_with("1 clip is missing."), "a different clip is not used");
    d.pictures("one");
    let harbour = d.moved("Harbour.mov");
    d.app().hooks.pick_file_for_relink = Some(Box::new(move |_, _| Some(harbour.clone())));
    d.click("missingClips.find.0");
    d.frames(4);
    assert!(d.says().starts_with("All the clips are here."), "{}", d.says());
}
