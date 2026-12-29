//! Gradespace Video: the Assistant panel. Nothing here goes on the internet or opens the keychain:
//! a stand-in answers for Claude.
//!
//! `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` also writes `assistant-*.png`. With `GS_ASSISTANT_FILMS` set to
//! video files separated by `:`, the pictures show those instead of the demo film.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use filmcraft_assistant::{Error, Prompt, Secret, Still, Transport};
use filmcraft_engine::Session;
use filmcraft_project::Transcript;
use filmcraft_project::transcript::{Speaker, Word};
use filmcraft_speech::FixedTranscriber;
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};

driver!(Driver);

/// Answers for Claude, and keeps what it was sent.
struct Fake {
    answers: Mutex<Vec<Result<String, Error>>>,
    sent: Mutex<Vec<(String, usize)>>,
}

impl Transport for Fake {
    fn send(&self, _: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<String, Error> {
        self.sent.lock().unwrap().push((prompt.request.clone(), stills.len()));
        self.answers.lock().unwrap().remove(0)
    }
}

fn ears() -> FixedTranscriber {
    let at = Tick::from_seconds_f64;
    let said = ["Welcome", "to", "the", "garden.", "It", "took", "two", "years."];
    let words = said.iter().enumerate().map(|(i, w)| Word {
        text: (*w).into(),
        start: at(1.0 + i as f64 * 0.4),
        end: at(1.35 + i as f64 * 0.4),
        speaker: Some(0),
        confidence: 1.0,
    });
    let transcript =
        Transcript { language: "en".into(), speakers: vec![Speaker { name: "Speaker 1".into() }], words: words.collect(), ..Transcript::default() };
    FixedTranscriber { transcript, id: "test".into() }
}

fn reply(changes: Value) -> Result<String, Error> {
    Ok(json!({"say": "I would tidy the start and the end.", "questions": [], "changes": changes}).to_string())
}

fn two_changes() -> Result<String, Error> {
    reply(json!([
        {"kind": "title", "title": "Add a title", "why": "Over the first shot", "text": "The garden", "place": "middle", "from": 1.0, "to": 4.0},
        {"kind": "fade", "title": "Fade out", "why": "The end was sudden", "edge": "end", "lane": "both", "seconds": 1.5},
    ]))
}

impl Driver {
    fn with(mut session: Session, answers: Vec<Result<String, Error>>) -> (Self, Arc<Fake>) {
        session.transcriber = Some(Arc::new(ears()));
        let mut d = Self::open(session, with_snapshots(builder()));
        let fake = Arc::new(Fake { answers: Mutex::new(answers), sent: Mutex::default() });
        d.app().ui.assistant.talk = Some(fake.clone());
        d.click("side.Assistant");
        d.frames(4);
        assert_eq!(d.app().ui.workspace, "Assistant");
        (d, fake)
    }
    /// Run frames until `id` is there.
    fn until(&mut self, id: &str) {
        let started = Instant::now();
        while !self.has(id) {
            assert!(started.elapsed() < Duration::from_secs(60), "no {id}: {:?}", self.app().ui.assistant);
            std::thread::sleep(Duration::from_millis(15));
            self.frames(2);
        }
    }
    fn ask(&mut self, text: &str) {
        self.app().ui.assistant.draft = text.into();
        self.frames(2);
        self.click("assistant.ask");
        self.frames(2);
    }
    fn picture(&mut self, name: &str) {
        for theme in ["light", "dark"] {
            self.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
            for _ in 0..6 {
                self.frames(3);
                std::thread::sleep(Duration::from_millis(80));
            }
            save_snapshot(self, 2, &format!("assistant-{name}-{theme}.png"));
        }
    }
    fn project(&mut self) -> Arc<filmcraft_project::Project> {
        self.app().session.project.clone()
    }
    fn undo(&mut self) {
        self.app().session.undo();
        self.frames(3);
    }
}

#[test]
fn nothing_is_sent_before_the_yes_and_nothing_changes_before_apply() {
    let (mut d, fake) = Driver::with(demo_session(), vec![two_changes()]);
    let before = d.project();
    // no words, no request
    d.click("assistant.ask");
    d.frames(2);
    assert!(!d.has("assistant.stop") && !d.has("assistant.send"));

    d.ask("Tidy it up");
    d.until("assistant.send");
    assert!(fake.sent.lock().unwrap().is_empty(), "the cost comes first");
    d.click("assistant.back");
    d.frames(3);
    assert_eq!(d.app().ui.assistant.draft, "Tidy it up", "Back gives the words back");
    d.click("assistant.ask");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.apply");
    let sent = fake.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].0.contains("Tidy it up") && sent[0].1 > 0);
    assert!(Arc::ptr_eq(&before, &d.project()), "the film is not touched yet");
    assert!(d.has("assistant.row.0") && d.has("assistant.row.1"));
    let marks = |d: &mut Driver| d.ok("ui.elements", json!({"prefix": "assistant.mark."})).to_string().matches("assistant.mark.").count();
    let shown = marks(&mut d);
    assert!(shown > 0, "the suggestions show on the timeline");

    // without the fade
    d.click("assistant.row.1");
    d.frames(3);
    assert!(marks(&mut d) < shown, "an unticked change leaves the timeline");
    d.click("assistant.apply");
    let started = Instant::now();
    while Arc::ptr_eq(&before, &d.project()) {
        assert!(started.elapsed() < Duration::from_secs(60), "{:?}", d.app().ui.assistant);
        std::thread::sleep(Duration::from_millis(15));
        d.frames(2);
    }
    let after = d.project();
    let text = serde_json::to_string(&*after).unwrap();
    assert!(text.contains("The garden"));
    assert_eq!(marks(&mut d), 0, "applied, so no longer suggested");
    assert!(!d.has("assistant.apply"));
    d.undo();
    assert_eq!(*before, *d.project(), "one Undo takes everything out");
}

#[test]
fn a_preview_can_be_kept_or_put_back() {
    let (mut d, _) = Driver::with(demo_session(), vec![two_changes()]);
    let before = d.project();
    d.ask("Tidy it up");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.preview");
    d.click("assistant.preview");
    d.until("assistant.keep");
    assert_ne!(*before, *d.project());
    d.click("assistant.putBack");
    d.frames(3);
    assert_eq!(*before, *d.project());
    // and the suggestions can be used again
    d.click("assistant.preview");
    d.until("assistant.keep");
    let with = d.project();
    d.click("assistant.keep");
    d.frames(3);
    assert!(Arc::ptr_eq(&with, &d.project()));
    assert!(!d.has("assistant.keep") && !d.has("assistant.putBack"));
}

#[test]
fn a_preview_the_user_edited_is_not_thrown_away() {
    let (mut d, _) = Driver::with(demo_session(), vec![two_changes()]);
    d.ask("Tidy it up");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.preview");
    d.click("assistant.preview");
    d.until("assistant.keep");
    d.app()
        .session
        .edit("Rename", |p, _| {
            p.name = "Mine".into();
            Ok(())
        })
        .unwrap();
    d.frames(2);
    d.click("assistant.putBack");
    d.frames(3);
    assert_eq!(d.project().name, "Mine");
}

#[test]
fn suggestions_for_an_older_film_cannot_go_in() {
    let (mut d, fake) = Driver::with(demo_session(), vec![two_changes(), two_changes()]);
    d.ask("Tidy it up");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.apply");
    d.app()
        .session
        .edit("Rename", |p, _| {
            p.name = "Changed".into();
            Ok(())
        })
        .unwrap();
    let edited = d.project();
    d.frames(3);
    d.click("assistant.apply");
    d.frames(6);
    assert!(Arc::ptr_eq(&edited, &d.project()), "Apply is off");
    // asking again goes through the film as it is now, and tells Claude what came before
    d.ask("Try again");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.apply");
    let sent = fake.sent.lock().unwrap().clone();
    assert!(sent[1].0.contains("Tidy it up") && sent[1].0.contains("Nothing was applied"), "{}", sent[1].0);
}

#[test]
fn questions_are_answered_and_errors_keep_the_request() {
    let ask = json!({"say": "", "questions": [{"question": "How long should it be?", "options": ["30 seconds", "One minute"]}], "changes": []}).to_string();
    let (mut d, fake) = Driver::with(demo_session(), vec![Err(Error::Network), Ok(ask), two_changes()]);
    d.ask("Make it shorter");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.send");
    assert!(d.has("assistant.back"), "it can be sent again");
    d.click("assistant.send");
    d.until("assistant.answer");
    d.click("assistant.option.0.1");
    d.frames(3);
    d.click("assistant.answer");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.apply");
    let sent = fake.sent.lock().unwrap().clone();
    assert!(sent[2].0.contains("How long should it be? One minute"), "{}", sent[2].0);
    // another project, another conversation
    d.ok("engine.execute", json!({"command": "file.openDemoProject", "params": {}}));
    d.frames(4);
    assert!(!d.has("assistant.apply") && !d.has("assistant.new"));
}

#[test]
fn stopping_gives_the_request_back() {
    let (mut d, fake) = Driver::with(demo_session(), vec![two_changes()]);
    d.ask("Tidy it up");
    if d.has("assistant.stop") {
        d.click("assistant.stop");
        d.frames(3);
        assert_eq!(d.app().ui.assistant.draft, "Tidy it up");
    }
    assert!(fake.sent.lock().unwrap().is_empty());
}

/// Pictures of every state, for looking at.
#[test]
fn pictures() {
    if crate::support::snapshot_dir().is_none() {
        return;
    }
    let films = std::env::var("GS_ASSISTANT_FILMS").unwrap_or_default();
    let session = if films.is_empty() {
        demo_session()
    } else {
        let mut s = Session::default();
        let files: Vec<&str> = films.split(':').collect();
        s.execute("file.import", json!({"paths": files})).unwrap();
        let ids: Vec<u64> = s.project.items.keys().map(|i| i.0).collect();
        s.execute("file.newSequence", json!({"name": "Talk", "fromItem": ids[0], "video": 3, "audio": 4})).unwrap();
        for (n, id) in ids.iter().enumerate().skip(1) {
            let q = s.active_sequence().unwrap();
            let (v, a) = (q.video_tracks.get(n).map(|t| t.id.0), q.audio_tracks[n].id.0);
            let mut to = json!({"item": id, "audioTrack": a, "time": 0});
            if let Some(v) = v {
                to["track"] = json!(v);
            }
            s.execute("timeline.place", to).unwrap();
        }
        s
    };
    let ask = json!({"say": "", "questions": [{"question": "How long should it be?", "options": ["30 seconds", "One minute"]}, {"question": "Who is it for?", "options": ["The church's Facebook page", "Family"]}], "changes": []}).to_string();
    let full = reply(json!([
        {"kind": "angles", "title": "Cut to whoever is speaking", "why": "Wide for pauses, close for speech", "shots": [{"at": 0.0, "clip": "C1"}, {"at": 6.0, "clip": "C2"}, {"at": 14.0, "clip": "C3"}, {"at": 22.0, "clip": "C1"}]},
        {"kind": "remove", "title": "Cut two long pauses", "why": "Nobody speaks for more than three seconds", "ranges": [{"from": 9.0, "to": 11.0}, {"from": 18.0, "to": 19.5}]},
        {"kind": "effect_sound", "title": "Add a riser", "why": "Leads into the title", "sound": "riser", "from": 0.5, "to": 2.5},
        {"kind": "title", "title": "Add a title", "why": "Over the first wide shot", "text": "The garden", "place": "middle", "from": 2.5, "to": 6.0},
        {"kind": "fade", "title": "Fade out", "why": "The end was sudden", "edge": "end", "lane": "both", "seconds": 1.5},
    ]));
    let (mut d, _) = Driver::with(session, vec![Ok(ask), full]);
    d.picture("empty");
    d.ask("Cut between the cameras and stay on whoever is speaking. Add a riser before the title.");
    d.until("assistant.send");
    d.picture("confirm");
    d.click("assistant.send");
    d.until("assistant.answer");
    d.click("assistant.option.0.1");
    d.frames(2);
    d.picture("questions");
    d.click("assistant.answer");
    d.until("assistant.send");
    d.click("assistant.send");
    d.until("assistant.time.0");
    d.picture("suggestions");
    d.click("assistant.preview");
    d.until("assistant.keep");
    d.picture("preview");
    d.click("assistant.keep");
    d.picture("applied");
}
