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

driver!(pub Driver);

/// Answers for Claude, and keeps what it was sent.
pub struct Fake {
    answers: Mutex<Vec<Result<String, Error>>>,
    pub sent: Mutex<Vec<(String, usize)>>,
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

pub fn reply(changes: Value) -> Result<String, Error> {
    Ok(json!({"say": "I would tidy the start and the end.", "questions": [], "changes": changes}).to_string())
}

pub fn two_changes() -> Result<String, Error> {
    reply(json!([
        {"kind": "title", "title": "Add a title", "why": "Over the first shot", "text": "The garden", "place": "middle", "from": 1.0, "to": 4.0},
        {"kind": "fade", "title": "Fade out", "why": "The end was sudden", "edge": "end", "lane": "both", "seconds": 1.5},
    ]))
}

impl Driver {
    pub fn with(mut session: Session, answers: Vec<Result<String, Error>>) -> (Self, Arc<Fake>) {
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
    pub fn until(&mut self, id: &str) {
        let started = Instant::now();
        while !self.has(id) {
            assert!(started.elapsed() < Duration::from_secs(180), "no {id}: {:?}", self.app().ui.assistant);
            std::thread::sleep(Duration::from_millis(15));
            self.frames(2);
        }
    }
    pub fn ask(&mut self, text: &str) {
        self.app().ui.assistant.draft = text.into();
        self.frames(2);
        self.click("assistant.ask");
        self.frames(2);
    }
    pub fn picture(&mut self, name: &str) {
        for theme in ["light", "dark"] {
            self.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
            for _ in 0..6 {
                self.frames(3);
                std::thread::sleep(Duration::from_millis(80));
            }
            save_snapshot(self, 2, &format!("assistant-{name}-{theme}.png"));
        }
    }
    pub fn project(&mut self) -> Arc<filmcraft_project::Project> {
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
    d.until("assistant.apply");
    let sent = fake.sent.lock().unwrap().clone();
    assert!(sent[1].0.contains("Tidy it up") && sent[1].0.contains("Nothing was applied"), "{}", sent[1].0);
}

/// Return sends and Shift+Return does not; the question comes with the first request only, and
/// again once the key was removed.
#[test]
fn return_sends_and_claude_is_asked_about_once() {
    let (mut d, fake) = Driver::with(demo_session(), vec![two_changes(), two_changes()]);
    let press = |d: &mut Driver, modifiers: egui::Modifiers| {
        d.harness.key_press_modifiers(modifiers, egui::Key::Enter);
        d.frames(2);
    };
    d.click("assistant.text");
    d.harness.input_mut().events.push(egui::Event::Text("Tidy it".into()));
    d.frames(2);
    press(&mut d, egui::Modifiers::SHIFT);
    d.harness.input_mut().events.push(egui::Event::Text("up".into()));
    d.frames(2);
    assert_eq!(d.app().ui.assistant.draft, "Tidy it\nup");
    press(&mut d, egui::Modifiers::NONE);
    d.until("assistant.send");
    assert!(fake.sent.lock().unwrap().is_empty(), "the first time it asks");
    d.click("assistant.send");
    d.until("assistant.apply");
    d.ask("Again");
    d.frames(3);
    assert!(!d.has("assistant.send"), "the second time it does not");
    d.until("assistant.apply");
    assert_eq!(fake.sent.lock().unwrap().len(), 2);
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

/// Stands in for the services: music comes in two takes, a shot is refused.
struct Shop {
    asked: Mutex<Vec<String>>,
}

/// `seconds` of a quiet tone.
pub fn wave(seconds: u32) -> Vec<u8> {
    let rate = 8000u32;
    let data: Vec<u8> = (0..rate * seconds).flat_map(|i| (((f64::from(i) * 0.2).sin() * 4000.0) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1u16, 1].map(u16::to_le_bytes).concat());
    w.extend([rate, rate * 2].map(u32::to_le_bytes).concat());
    w.extend([2u16, 16].map(u16::to_le_bytes).concat());
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

impl filmcraft_generate::Transport for Shop {
    fn post(&self, url: &str, _: &[(&str, &str)], body: &[u8], _: u64) -> Result<(u16, Vec<u8>), String> {
        self.asked.lock().unwrap().push(format!("{url} {}", String::from_utf8_lossy(body)));
        if url.contains("fal.") {
            return Ok((422, br#"{"detail": "No"}"#.to_vec()));
        }
        Ok((200, br#"{"code": 200, "data": {"taskId": "t1"}}"#.to_vec()))
    }
    fn get(&self, url: &str, _: Option<(&str, &str)>, _: u64) -> Result<(u16, Vec<u8>), String> {
        Ok((
            200,
            match url {
                "https://files.example/1" => wave(200),
                "https://files.example/2" => wave(190),
                _ => {
                    let takes = json!([{"audio_url": "https://files.example/1"}, {"audio_url": "https://files.example/2"}]);
                    json!({"code": 200, "data": {"state": "success", "response": {"data": takes}}}).to_string().into_bytes()
                }
            },
        ))
    }
    fn pause(&self) -> Duration {
        Duration::from_millis(1)
    }
}

/// Cuts two seconds near the start and offers a shot and music after them.
fn cut_and_make() -> Result<String, Error> {
    Ok(json!({"say": "I would cut the pause.", "questions": [], "changes": [
        {"kind": "remove", "title": "Cut a pause", "why": "Nobody speaks", "ranges": [{"from": 1.0, "to": 3.0}]},
    ], "make": [
        {"kind": "shot", "title": "Drone shot of a coast", "why": "", "words": "A coast from above", "from": 6.0, "seconds": 5.0},
        {"kind": "music", "title": "Soft piano", "why": "", "words": "Soft piano, warm", "from": 5.0, "amount": -16.0},
    ]})
    .to_string())
}

impl Driver {
    fn with_shop(answers: Vec<Result<String, Error>>) -> (Self, Arc<Shop>, tempfile::TempDir) {
        let (mut d, _) = Self::with(demo_session(), answers);
        let shop = Arc::new(Shop { asked: Mutex::default() });
        let dir = tempfile::tempdir().unwrap();
        d.app().ui.generate.talk = Some(filmcraft_ui_egui::panels::generate::Net { to: shop.clone(), folder: dir.path().to_owned() });
        d.ask("Cut the pause, open on a drone shot and add soft piano");
        d.until("assistant.send");
        d.click("assistant.send");
        d.until("assistant.makeAll");
        (d, shop, dir)
    }
    /// Scroll the chat until `id` is in view, then click it.
    fn press(&mut self, id: &str) {
        for dy in [0.0].into_iter().chain([2000.0]).chain([-60.0; 60]) {
            let panel = self.ok("ui.elements", json!({"prefix": "assistant.text"}))[0]["rect"].clone();
            let (x, y) = (panel[0].as_f64().unwrap() + 40.0, panel[1].as_f64().unwrap() - 160.0);
            if dy != 0.0 {
                self.ok("ui.scroll", json!({"x": x, "y": y, "dy": dy}));
                self.frames(12);
            }
            let found = self.ok("ui.elements", json!({"prefix": id}));
            if found.as_array().into_iter().flatten().any(|e| e["id"] == id && e["rect"][3].as_f64().is_some_and(|h| h > 12.0)) {
                self.click(id);
                self.frames(3);
                return;
            }
        }
        panic!("{id} never came into view");
    }
    /// Run frames until `done` says so.
    fn wait(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}: {:?}", self.app().ui.generate.makings);
            std::thread::sleep(Duration::from_millis(15));
            self.frames(2);
        }
    }
    /// The number of the card called `title`.
    fn card(&mut self, title: &str) -> u64 {
        self.app().ui.generate.makings.iter().find(|m| m.title == title).expect(title).id
    }
}

#[test]
fn what_is_made_waits_for_the_changes_and_moves_with_the_cut() {
    let (mut d, shop, _dir) = Driver::with_shop(vec![cut_and_make()]);
    let before = d.project();
    assert!(shop.asked.lock().unwrap().is_empty(), "offered, not sent");
    // without the shot
    d.press("assistant.wish.0");
    d.frames(3);
    d.press("assistant.makeAll");
    d.wait("the music is ready", |d| d.app().ui.generate.makings.first().is_some_and(|m| !m.going()));
    d.frames(6);
    let sent = shop.asked.lock().unwrap().clone();
    assert!(sent.len() == 1 && sent[0].contains("Soft piano, warm"), "{sent:?}");
    assert!(Arc::ptr_eq(&before, &d.project()), "it waits, so the changes can still go in");
    assert!(d.has("assistant.wish.0") && !d.has("assistant.wish.1"), "the shot is still on offer");

    d.press("assistant.apply");
    d.wait("the music is in the film", |d| d.app().ui.generate.makings[0].over());
    d.frames(3);
    let clips = d.app().ui.generate.makings[0].clips().to_vec();
    let q = d.app().session.active_sequence().unwrap().clone();
    let music = q.all_tracks().flat_map(|t| &t.items).find(|i| i.id == clips[0]).unwrap().clone();
    assert!((music.start.seconds() - 3.0).abs() < 0.05, "asked for at 5 s, two of which were cut: {}", music.start.seconds());
    let rest = q.all_tracks().flat_map(|t| &t.items).filter(|i| i.id != clips[0]).map(|i| i.end()).max().unwrap();
    assert!(music.end() <= rest, "it ends with the film");
    assert!((music.gain_db + 16.0).abs() < 0.01, "{}", music.gain_db);

    // the other take, in the same place
    let id = d.card("Soft piano");
    d.press(&format!("generate.take.{id}.1"));
    d.frames(3);
    let other = d.app().session.active_sequence().unwrap().find_item(clips[0]).unwrap().1.clone();
    assert!(other.item != music.item && other.start == music.start && other.gain_db == music.gain_db);
    d.press(&format!("generate.remove.{id}"));
    d.frames(3);
    assert!(d.app().session.active_sequence().unwrap().find_item(clips[0]).is_none());
    assert!(d.app().ui.generate.makings.is_empty());
}

#[test]
fn a_refused_shot_says_so_and_can_be_asked_again() {
    let (mut d, _shop, _dir) = Driver::with_shop(vec![cut_and_make()]);
    d.press("assistant.wish.1");
    d.frames(2);
    d.press("assistant.change.0");
    d.frames(3);
    assert!(d.has("assistant.words.0"));
    d.press("assistant.makeAll");
    d.wait("the shot failed", |d| d.app().ui.generate.makings.first().is_some_and(|m| m.over()));
    d.frames(4);
    let id = d.card("Drone shot of a coast");
    d.press(&format!("generate.again.{id}"));
    d.frames(5);
    assert!(d.app().ui.generate.form);
    assert_eq!(d.app().ui.generate.video, "A coast from above", "the words are back in the form");
    // a new conversation puts finished cards away
    d.press("assistant.new");
    d.frames(3);
    assert!(d.app().ui.generate.makings.is_empty() && !d.app().ui.generate.form);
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
    d.until("assistant.time.0");
    d.picture("suggestions");
    d.click("assistant.preview");
    d.until("assistant.keep");
    d.picture("preview");
    d.click("assistant.keep");
    d.picture("applied");
    let (mut d, _shop, _dir) = Driver::with_shop(vec![cut_and_make()]);
    d.press("assistant.change.0");
    d.frames(3);
    d.picture("offers");
    d.press("assistant.change.0");
    d.frames(2);
    d.press("assistant.makeAll");
    d.wait("both came back", |d| d.app().ui.generate.makings.iter().all(|m| !m.going()));
    d.picture("held");
    d.press("assistant.apply");
    d.wait("the music is in the film", |d| d.app().ui.generate.makings.iter().all(|m| m.over()));
    d.picture("made");
    d.press("assistant.keys");
    d.frames(3);
    d.picture("keys");
}
