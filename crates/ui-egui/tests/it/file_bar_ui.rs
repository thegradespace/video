//! The bar that says what has happened to the project's file, the question Save asks, and Help
//! and Privacy.

use std::time::Duration;

use crate::support::{Drive, Launch, driver};
use filmcraft_engine::Session;
use serde_json::json;

driver! {
    Driver;
    const CLICK_SETTLE: usize = 3;
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The demo project saved in a folder of its own, its file watched, with an unsaved change.
fn open(test: &str) -> (Driver, Dir, String) {
    let dir = std::env::temp_dir().join(format!("gs-video-bar-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Film.fcproj").to_string_lossy().into_owned();
    let mut d = Driver::demo();
    d.app().session.enable_file_watch();
    d.exec("file.saveAs", json!({"path": path}));
    d.exec("sequence.addEdit", json!({"seconds": 1.0}));
    (d, Dir(dir), path)
}

/// Pictures in dark and light, when they are asked for.
fn shots(d: &mut Driver, name: &str) {
    for theme in ["dark", "light"] {
        d.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
        d.frames(3);
        d.snapshot(&format!("{name}-{theme}"), None);
    }
}

fn write_theirs(path: &str) {
    let mut t = Session::default();
    t.execute("file.newProject", json!({"name": "Theirs"})).unwrap();
    t.execute("file.saveCopy", json!({"path": path})).unwrap();
}

#[allow(clippy::disallowed_methods)] // a native-only test: the clock is there
fn until(d: &mut Driver, id: &str) {
    let end = std::time::Instant::now() + Duration::from_secs(8);
    while !d.has(id) {
        assert!(std::time::Instant::now() < end, "never shown: {id}");
        std::thread::sleep(Duration::from_millis(100));
        d.frames(1);
    }
}

#[test]
fn a_changed_file_shows_a_bar_and_keep_both_saves_beside_it() {
    let (mut d, _dir, path) = open("both");
    assert!(!d.has("fileBar"));
    write_theirs(&path);
    until(&mut d, "fileBar");
    shots(&mut d, "file-bar-changed");
    d.click("fileBar.1");
    assert!(d.app().session.path.as_deref().unwrap().ends_with("Film (my version).fcproj"));
    assert!(!d.app().session.is_dirty() && !d.has("fileBar"));
}

#[test]
fn save_asks_before_it_writes_over_somebody_elses_version() {
    let (mut d, _dir, path) = open("ask");
    write_theirs(&path);
    let theirs = std::fs::read(&path).unwrap();
    d.menu("file.save");
    d.frames(3);
    assert!(d.has("fileChanged.both"));
    assert!(!d.app().ui.status.contains("saved to"), "nothing was saved: {}", d.app().ui.status);
    shots(&mut d, "file-changed-question");
    d.click("fileChanged.close");
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(d.app().session.is_dirty());
    d.menu("file.save");
    d.frames(3);
    d.click("fileChanged.mine");
    assert_ne!(std::fs::read(&path).unwrap(), theirs);
    assert!(!d.app().session.is_dirty());
}

#[test]
fn closing_with_save_asks_too_and_the_project_stays_open() {
    let (mut d, _dir, path) = open("close");
    write_theirs(&path);
    d.menu("file.closeProject");
    d.frames(3);
    d.click("closeProject.save");
    d.frames(2);
    assert!(d.has("fileChanged.both"));
    assert_eq!(d.app().session.path.as_deref(), Some(path.as_str()), "still open");
    assert!(d.app().session.is_dirty());
}

#[test]
fn a_deleted_file_shows_a_bar_and_save_puts_it_back() {
    let (mut d, _dir, path) = open("gone");
    std::fs::remove_file(&path).unwrap();
    until(&mut d, "fileBar");
    d.click("fileBar.1");
    assert!(std::path::Path::new(&path).exists());
    assert!(!d.has("fileBar"));
}

#[test]
fn help_and_privacy_opens_from_the_help_menu() {
    let mut d = Driver::demo();
    d.menu("help.privacy");
    d.frames(3);
    shots(&mut d, "help-and-privacy");
    for id in ["help.email", "help.shortcuts", "help.credits", "help.close"] {
        assert!(d.has(id), "{id}");
    }
    d.click("help.close");
    assert!(!d.has("help.close"));
}
