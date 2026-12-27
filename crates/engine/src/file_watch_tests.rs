//! Another program changing, deleting or moving the open project's file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;
use serde_json::json;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("gs-video-watch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A saved demo project whose file is watched.
fn open(d: &Dir) -> (Session, String) {
    let mut s = Session::default();
    s.enable_file_watch();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let path = d.path("Film.fcproj");
    s.execute("file.saveAs", json!({"path": path})).unwrap();
    (s, path)
}

/// A new cut each time: cutting twice in one place changes nothing.
fn edit(s: &mut Session) {
    let revision = s.revision;
    let at = 1.0 + (revision % 40) as f64 / 10.0;
    s.execute("sequence.addEdit", json!({"seconds": at})).unwrap();
    assert_ne!(s.revision, revision, "the edit at {at} s changed nothing");
}

/// Another program's save: a different project, so a different length.
fn write_theirs(path: &str) {
    let mut t = Session::default();
    t.execute("file.newProject", json!({"name": "Theirs"})).unwrap();
    t.execute("file.saveCopy", json!({"path": path})).unwrap();
}

/// Lets two looks at the file pass.
fn wait(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    let end = web_time::Instant::now() + Duration::from_secs(8);
    while !done(s) {
        assert!(web_time::Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(50));
        s.poll_persistence();
    }
}

#[test]
fn another_programs_save_shows_and_save_asks_first() {
    let d = Dir::new("changed");
    let (mut s, path) = open(&d);
    edit(&mut s);
    write_theirs(&path);
    let theirs = std::fs::read(&path).unwrap();
    let r = s.execute("file.save", json!({})).unwrap();
    assert_eq!(r["ask"], "fileChanged", "asked even before the next look at the file");
    assert_eq!(std::fs::read(&path).unwrap(), theirs, "nothing was written");
    assert!(s.is_dirty());
    wait(&mut s, "the change shows", Session::file_changed);
    s.execute("file.settleChange", json!({"keep": "mine"})).unwrap();
    assert!(!s.file_changed() && !s.is_dirty());
    assert_ne!(std::fs::read(&path).unwrap(), theirs);
    assert!(s.execute("file.save", json!({})).unwrap().get("ask").is_none());
}

#[test]
fn keep_both_saves_mine_beside_theirs() {
    let d = Dir::new("both");
    let (mut s, path) = open(&d);
    edit(&mut s);
    write_theirs(&path);
    let theirs = std::fs::read(&path).unwrap();
    s.execute("file.settleChange", json!({"keep": "both"})).unwrap();
    assert_eq!(s.path.as_deref(), Some(d.path("Film (my version).fcproj").as_str()));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(!s.is_dirty() && !s.file_changed());
}

#[test]
fn opening_theirs_keeps_my_unsaved_changes_in_a_file() {
    let d = Dir::new("theirs");
    let (mut s, path) = open(&d);
    edit(&mut s);
    let mine = s.project.clone();
    write_theirs(&path);
    let r = s.execute("file.settleChange", json!({"keep": "theirs"})).unwrap();
    assert_eq!(s.path.as_deref(), Some(path.as_str()));
    assert!(s.project.sequences().next().is_none(), "their empty project is open");
    let mut t = Session::default();
    t.execute("file.open", json!({"path": r["mine"]})).unwrap();
    assert_eq!(t.project.sequences().count(), mine.sequences().count());
}

#[test]
fn a_file_that_goes_counts_as_unsaved_and_save_puts_it_back() {
    let d = Dir::new("missing");
    let (mut s, path) = open(&d);
    assert!(!s.is_dirty());
    std::fs::remove_file(&path).unwrap();
    wait(&mut s, "the loss shows", Session::file_missing);
    assert!(s.is_dirty(), "closing asks");
    s.execute("file.save", json!({})).unwrap();
    assert!(Path::new(&path).exists() && !s.file_missing() && !s.is_dirty());
}

#[test]
fn nothing_is_watched_until_the_host_asks() {
    let d = Dir::new("off");
    let (mut s, path) = open(&d);
    s.file_watch = Default::default();
    write_theirs(&path);
    assert!(s.execute("file.save", json!({})).unwrap().get("ask").is_none());
}

#[test]
fn auto_save_leaves_somebody_elses_version_alone() {
    let d = Dir::new("autosave");
    let (mut s, path) = open(&d);
    let mut prefs = s.prefs.clone();
    prefs.auto_save.save_current_project = true;
    s.prefs = prefs;
    s.persistence = Some(autosave::Persistence::start(&autosave::AutosaveConfig::new(d.0.join("data")), s.prefs.auto_save.clone()).unwrap());
    // Its own saves go through, one after another, and are never taken for somebody else's.
    for _ in 0..2 {
        edit(&mut s);
        s.sync_persistence();
        let before = std::fs::read(&path).unwrap();
        s.persistence.as_ref().unwrap().auto_save_now().unwrap();
        wait(&mut s, "auto save saved the project", |s| !s.is_dirty());
        assert_ne!(std::fs::read(&path).unwrap(), before);
    }
    write_theirs(&path);
    let theirs = std::fs::read(&path).unwrap();
    edit(&mut s);
    s.sync_persistence();
    s.persistence.as_ref().unwrap().auto_save_now().unwrap();
    wait(&mut s, "the change shows", Session::file_changed);
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(s.is_dirty());
}

#[test]
fn a_recovered_project_says_so_and_knows_its_file_changed_since() {
    let d = Dir::new("recover");
    let (mut s, path) = open(&d);
    let cfg = autosave::AutosaveConfig::new(d.0.join("data"));
    s.persistence = Some(autosave::Persistence::start(&cfg, s.prefs.auto_save.clone()).unwrap());
    edit(&mut s);
    s.sync_persistence();
    s.persistence.take().unwrap().simulate_crash();
    write_theirs(&path);
    let mut t = Session::default();
    t.enable_file_watch();
    t.persistence = Some(autosave::Persistence::start(&cfg, t.prefs.auto_save.clone()).unwrap());
    t.execute("file.recover", json!({})).unwrap();
    assert!(t.recovered_at().is_some());
    assert_eq!(t.execute("file.save", json!({})).unwrap()["ask"], "fileChanged");
    t.execute("file.settleChange", json!({"keep": "both"})).unwrap();
    assert!(t.recovered_at().is_none());
}
