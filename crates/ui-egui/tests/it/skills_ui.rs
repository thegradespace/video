//! Gradespace Video: the Skills page, skills in the chat, and saving the film from the chat.
//! Nothing here goes on the internet; `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` also writes pictures.

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use filmcraft_assistant::{Error, shelf};
use filmcraft_ui_egui::native_dialogs::FileDialog;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::assistant_ui::{Driver, reply, two_changes, wave};
use crate::support::{Drive, demo_session};

/// A driver whose skills are in a folder of their own. Requests may go without asking.
fn start(answers: Vec<Result<String, Error>>) -> (Driver, std::sync::Arc<crate::assistant_ui::Fake>, TempDir) {
    let (mut d, fake) = Driver::with(demo_session(), answers);
    let shelf = tempfile::tempdir().unwrap();
    d.app().ui.skills.shelf = Some(shelf.path().join("Skills"));
    d.app().session.prefs.general.assistant_agreed = true;
    (d, fake, shelf)
}

impl Driver {
    /// The next file dialogs answer with `path`.
    fn picks(&mut self, path: &Path) {
        let path = path.to_string_lossy().into_owned();
        self.app().hooks.run_dialog = Some(Box::new(move |_: FileDialog| {
            let (tx, rx) = channel();
            tx.send(vec![path.clone()]).unwrap();
            rx
        }));
    }
    fn page(&mut self) {
        self.click("assistant.skills");
        self.frames(4);
        assert_eq!(self.app().ui.workspace, "Skills");
    }
    /// Give a text box its text.
    fn put(&mut self, id: &str, text: &str) {
        self.click(id);
        self.frames(2);
        self.ok("ui.type", json!({"text": text}));
        self.frames(2);
    }
    /// Press something that may be further down the page.
    fn reach(&mut self, id: &str) {
        for _ in 0..30 {
            if self.has(id) {
                self.click(id);
                self.frames(3);
                return;
            }
            self.ok("ui.scroll", json!({"x": 500.0, "y": 600.0, "dy": -120.0}));
            self.frames(3);
        }
        panic!("no {id}");
    }
}

#[test]
fn a_skill_is_written_kept_used_and_deleted() {
    let (mut d, fake, dir) = start(vec![two_changes(), two_changes()]);
    let kept = dir.path().join("Skills");
    d.page();
    assert!(d.has("skills.ready.0.use") && d.has("skills.explainer") && !d.has("skills.yours.0.use"));
    d.click("skills.new");
    d.frames(3);
    // it has to have a name and say how
    d.reach("skills.save");
    assert!(shelf::list(&kept).is_empty());
    d.put("skills.name", "Sunday talk");
    d.put("skills.how", "Cut the pauses. Warm colours at 40%. Start with opening.wav.");
    let song = dir.path().join("opening.wav");
    std::fs::write(&song, wave(2)).unwrap();
    d.picks(&song);
    d.reach("skills.addFiles");
    d.reach("skills.save");
    let all = shelf::list(&kept);
    assert_eq!((all.len(), all[0].skill.name.as_str(), all[0].skill.files.as_slice()), (1, "Sunday talk", &["opening.wav".to_owned()][..]));

    // it goes with the request, with its file, and nothing has to be typed
    d.click("skills.yours.0.use");
    d.frames(4);
    assert_eq!(d.app().ui.workspace, "Assistant");
    assert!(d.has("assistant.skill.drop"));
    let before = d.project();
    d.click("assistant.ask");
    d.until("assistant.apply");
    let sent = fake.sent.lock().unwrap()[0].0.clone();
    assert!(sent.contains("Warm colours at 40%") && sent.contains("opening.wav") && sent.contains("Sunday talk"), "{sent}");
    assert!(std::sync::Arc::ptr_eq(&before, &d.project()), "the skill's file is not in the project");
    d.picture("skill-followed");

    // without it, the next request does not have it
    d.click("assistant.skill.drop");
    d.frames(3);
    assert!(!d.has("assistant.skill.drop"));
    d.ask("Now something else");
    d.until("assistant.apply");
    assert!(!fake.sent.lock().unwrap()[1].0.contains("<skill"));

    d.page();
    d.click("skills.yours.0.change");
    d.frames(3);
    d.reach("skills.delete");
    assert_eq!(shelf::list(&kept).len(), 1, "it asks first");
    d.reach("skills.delete.yes");
    assert!(shelf::list(&kept).is_empty());
}

#[test]
fn a_skill_file_is_read_before_it_is_kept_and_a_ready_one_is_copied() {
    let (mut d, _, dir) = start(Vec::new());
    let kept = dir.path().join("Skills");
    let file = dir.path().join("SKILL.md");
    std::fs::write(&file, "---\nname: Wedding\ndescription: Short films of a wedding\n---\nBegin with the rings.\n").unwrap();
    d.page();
    d.picks(&file);
    d.click("skills.open");
    d.frames(4);
    assert!(d.has("skills.name") && shelf::list(&kept).is_empty(), "it is only on show");
    d.picture("skill-read");
    d.reach("skills.cancel");
    assert!(shelf::list(&kept).is_empty() && d.has("skills.new"));

    d.click("skills.ready.0.copy");
    d.frames(3);
    d.reach("skills.save");
    let all = shelf::list(&kept);
    assert_eq!(all.len(), 1);
    assert!(all[0].skill.name.starts_with("My ") && !all[0].skill.how.is_empty());
    d.picture("skills");
}

#[test]
fn a_kept_edit_becomes_a_skill_to_read_first() {
    let draft = json!({"name": "Garden film", "when": "Films of a garden", "how": "1. A title in the middle.\n2. Fade out over 1.5 seconds."}).to_string();
    let (mut d, fake, dir) = start(vec![two_changes(), Ok(draft)]);
    d.ask("Tidy it up");
    d.until("assistant.apply");
    assert!(!d.has("assistant.skill.write"), "only what was kept is worth keeping");
    d.click("assistant.apply");
    d.until("assistant.skill.write");
    d.click("assistant.skill.write");
    d.until("skills.name");
    let sent = fake.sent.lock().unwrap()[1].clone();
    assert_eq!(sent.1, 0, "no pictures go with it");
    let kept = dir.path().join("Skills");
    assert!(shelf::list(&kept).is_empty());
    d.reach("skills.save");
    assert_eq!(shelf::list(&kept)[0].skill.name, "Garden film");
}

fn wants(changes: Value, format: &str, lines: Value) -> Result<String, Error> {
    let mut v: Value = serde_json::from_str(&reply(changes)?).unwrap();
    v["export"] = json!({"format": format, "lines": lines});
    Ok(v.to_string())
}

impl Driver {
    fn saved(&mut self, path: &Path) -> Vec<u8> {
        self.picks(path);
        self.click("assistant.export");
        let started = Instant::now();
        while !self.has("assistant.export.show") {
            assert!(started.elapsed() < Duration::from_secs(240), "{:?}", self.app().ui.assistant);
            std::thread::sleep(Duration::from_millis(30));
            self.frames(2);
        }
        std::fs::read(path).unwrap()
    }
}

#[test]
fn the_film_is_saved_from_the_chat_once_the_changes_are_in() {
    let title = json!([{"kind": "title", "title": "Add a title", "why": "", "text": "The garden", "place": "middle", "from": 0.2, "to": 1.0}]);
    let (mut d, _, dir) = start(vec![wants(title, "mp4", json!(180)), wants(json!([]), "gif", Value::Null)]);
    d.ask("Add a title and give me a small mp4");
    d.until("assistant.apply");
    let path = dir.path().join("garden.mp4");
    d.picks(&path);
    d.click("assistant.export");
    d.frames(4);
    assert!(!path.exists() && !d.has("assistant.export.stop"), "the changes have to go in first");
    d.picture("export-waits");
    d.click("assistant.apply");
    d.until("assistant.skill.write");
    let mp4 = d.saved(&path);
    assert_eq!(&mp4[4..8], b"ftyp");
    d.picture("export-done");

    d.ask("And a gif");
    d.until("assistant.export");
    let gif = d.saved(&dir.path().join("garden.gif"));
    assert_eq!(&gif[..4], b"GIF8");
    let q = d.app().session.active_sequence().unwrap().settings.clone();
    let side = |at: usize| u32::from(u16::from_le_bytes([gif[at], gif[at + 1]]));
    let (w, h) = (side(6), side(8));
    assert_eq!(h, q.height.min(480) / 2 * 2, "{w}x{h}");
}
