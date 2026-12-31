//! Gradespace Video: starting and saving projects from the chat, and the question about unsaved
//! changes before a new project takes the open one's place.

use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use filmcraft_engine::Session;
use filmcraft_ui_egui::native_dialogs::FileDialog;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::assistant_ui::{Driver, reply, two_changes};
use crate::support::{Drive, demo_session};

type Names = Arc<Mutex<Vec<String>>>;

impl Driver {
    /// Save dialogs put the file into `dir` under the name they suggest, which is noted.
    fn files_into(&mut self, dir: &Path) -> Names {
        let (names, dir) = (Names::default(), dir.to_path_buf());
        let seen = names.clone();
        self.app().hooks.run_dialog = Some(Box::new(move |dialog: FileDialog| {
            let FileDialog::SaveProject { name } = dialog else { panic!("{dialog:?}") };
            let (tx, rx) = channel();
            tx.send(vec![dir.join(&name).to_string_lossy().into_owned()]).unwrap();
            seen.lock().unwrap().push(name);
            rx
        }));
        names
    }
    fn change(&mut self, name: &str) {
        let name = name.to_owned();
        self.app()
            .session
            .edit("Rename", |p, _| {
                p.name = name;
                Ok(())
            })
            .unwrap();
        self.frames(2);
    }
    fn message(&mut self) -> String {
        format!("{:?}", self.app().ui.assistant)
    }
}

fn start(session: Session, answers: Vec<Result<String, filmcraft_assistant::Error>>) -> (Driver, Arc<crate::assistant_ui::Fake>, TempDir, Names) {
    let (mut d, fake) = Driver::with(session, answers);
    d.app().session.prefs.general.assistant_agreed = true;
    let dir = tempfile::tempdir().unwrap();
    let names = d.files_into(dir.path());
    (d, fake, dir, names)
}

fn path(d: &mut Driver) -> Option<PathBuf> {
    d.app().session.path.clone().map(PathBuf::from)
}

#[test]
fn with_nothing_open_a_project_is_started_and_saved_without_claude() {
    let (mut d, fake, dir, _) = start(Session::default(), vec![]);
    d.ask("Start a new project called Garden day and save it");
    d.frames(6);
    let file = dir.path().join("Garden day.fcproj");
    assert_eq!(path(&mut d), Some(file.clone()));
    assert!(file.exists());
    assert_eq!(d.project().name, "Garden day");
    assert!(d.message().contains("saved as Garden day"), "{}", d.message());
    d.picture("project-started");

    // the next save goes to the same file, without a dialog
    d.app().hooks.run_dialog = None;
    d.change("Garden day two");
    assert!(d.app().session.is_dirty());
    d.ask("Save the project");
    d.frames(4);
    assert!(!d.app().session.is_dirty());
    assert_eq!(path(&mut d), Some(file));
    assert!(fake.sent.lock().unwrap().is_empty());
}

#[test]
fn unsaved_changes_are_asked_about_before_a_new_project() {
    let (mut d, _, dir, names) = start(demo_session(), vec![]);
    d.change("Holiday");
    let before = d.project();
    d.ask("Start a new project called Garden and save it");
    d.frames(3);
    assert!(d.has("newProject.save") && Arc::ptr_eq(&before, &d.project()));
    d.click("newProject.cancel");
    d.frames(3);
    assert!(Arc::ptr_eq(&before, &d.project()) && names.lock().unwrap().is_empty());

    d.ask("Start a new project called Garden and save it");
    d.frames(3);
    d.click("newProject.save");
    d.frames(8);
    assert_eq!(*names.lock().unwrap(), ["Holiday.fcproj", "Garden.fcproj"]);
    assert!(dir.path().join("Holiday.fcproj").exists());
    assert_eq!(path(&mut d), Some(dir.path().join("Garden.fcproj")));
    assert!(d.project().items.values().all(|i| i.as_media().is_none()));
}

/// File > New > Project used to throw the changes away without a word.
#[test]
fn the_menu_asks_about_unsaved_changes_too() {
    let (mut d, _, _dir, _) = start(demo_session(), vec![]);
    d.change("Holiday");
    for command in ["file.newProject", "file.openDemoProject"] {
        d.ok("ui.menu.invoke", json!({"command": command}));
        d.frames(3);
        assert!(d.has("newProject.dontSave"), "{command}");
        assert_eq!(d.project().name, "Holiday");
        d.click("newProject.cancel");
        d.frames(3);
    }
    d.ok("ui.menu.invoke", json!({"command": "file.newProject"}));
    d.frames(3);
    d.click("newProject.dontSave");
    d.frames(3);
    assert_eq!(d.project().name, "Untitled");
    // nothing to lose, nothing to ask
    d.ok("ui.menu.invoke", json!({"command": "file.newProject"}));
    d.frames(3);
    assert!(!d.has("newProject.save"));
}

#[test]
fn claude_can_offer_to_save_and_it_waits_for_the_changes() {
    let with = |r: Result<String, filmcraft_assistant::Error>, what: &str, name: &str| {
        let mut v: Value = serde_json::from_str(&r.unwrap()).unwrap();
        v["project"] = json!({"do": what, "name": name});
        Ok(v.to_string())
    };
    let answers = vec![with(two_changes(), "save", "Garden"), with(reply(json!([])), "new", "Next one")];
    let (mut d, _, dir, _) = start(demo_session(), answers);
    d.ask("Tidy it up, then save the project as Garden");
    d.until("assistant.project");
    d.click("assistant.project");
    d.frames(4);
    assert_eq!(path(&mut d), None, "the changes have to go in first");
    d.picture("project-waits");
    d.click("assistant.apply");
    d.until("assistant.skill.write");
    d.frames(3);
    d.click("assistant.project");
    d.frames(6);
    assert_eq!(path(&mut d), Some(dir.path().join("Garden.fcproj")));
    assert!(!d.app().session.is_dirty() && !d.has("assistant.project"));
    d.picture("project-saved");

    d.ask("That one is finished, give me an empty one for the next film");
    d.until("assistant.project");
    d.click("assistant.project");
    d.frames(4);
    assert_eq!(d.project().name, "Next one");
    assert!(!d.has("assistant.project") && path(&mut d).is_none(), "another project, another conversation");
}
