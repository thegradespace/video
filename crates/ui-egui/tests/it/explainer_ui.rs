//! Gradespace Video: an explainer from the first words in the chat to the film on the timeline.
//! Stand-ins answer for Claude and draw the scenes: nothing goes on the internet.
//!
//! `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` also writes `explainer-*.png`.

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use filmcraft_assistant::{Error, Prompt, Secret, Still, Transport};
use filmcraft_engine::explainer::story;
use filmcraft_export::FilmWriter;
use filmcraft_ui_egui::panels::explainer::Reader;
use filmcraft_ui_egui::panels::explainer::maker::{Drawing, Drawn, Order, Pages, Seen};
use filmcraft_ui_egui::panels::generate::Net;
use serde_json::{Value, json};

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};

driver!(Driver);

/// Answers for Claude: storyboards from the list, and a page for every scene unless it is told not to.
#[derive(Default)]
struct Fake {
    boards: Mutex<Vec<Value>>,
    sent: Mutex<Vec<(String, usize)>>,
    refuse: Mutex<bool>,
}

impl Transport for Fake {
    fn send(&self, _: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<String, Error> {
        self.sent.lock().unwrap().push((format!("{}\n{}", prompt.film, prompt.request), stills.len()));
        if prompt.request.starts_with("Draw scene") {
            if *self.refuse.lock().unwrap() && prompt.request.starts_with("Draw scene 2") {
                return Err(Error::Refused);
            }
            return Ok(json!({"page": "<p>scene</p>"}).to_string());
        }
        Ok(self.boards.lock().unwrap().remove(0).to_string())
    }
}

struct NoNet;

impl filmcraft_generate::Transport for NoNet {
    fn post(&self, _: &str, _: &[(&str, &str)], _: &[u8], _: u64) -> Result<(u16, Vec<u8>), String> {
        Err("no".into())
    }
    fn get(&self, _: &str, _: Option<(&str, &str)>, _: u64) -> Result<(u16, Vec<u8>), String> {
        Err("no".into())
    }
}

/// How often the app asks before a scene is drawn, so that the page can be seen while it works.
const POLLS: u32 = 80;

/// Draws a plain film in one go, but says so a few polls later.
struct Easel;

struct Stroke(Option<Order>, u32);

impl Pages for Easel {
    fn draw(&self, order: Order) -> Result<Box<dyn Drawing>, String> {
        Ok(Box::new(Stroke(Some(order), 0)))
    }
    fn visit(&self, _: &str, _: u32, _: u32) -> Result<Box<dyn filmcraft_ui_egui::panels::explainer::tour::Visit>, String> {
        Err("no window".into())
    }
}

impl Drawing for Stroke {
    fn poll(&mut self) -> Option<Result<Drawn, String>> {
        self.1 += 1;
        if self.1 < POLLS {
            return None;
        }
        let order = self.0.take()?;
        // small: full-size films keep the other tests waiting for the shared threads
        let (width, height) = (order.width / 6, order.height / 6);
        let mut film = FilmWriter::new(&order.path, width, height, order.rate).unwrap();
        let picture = [40, 60, 120, 255].repeat((width * height) as usize);
        for _ in 0..order.frames {
            film.push(&picture).unwrap();
        }
        Some(Ok(Drawn::Film(film.finish().unwrap())))
    }
    fn part(&self) -> f32 {
        self.1 as f32 / POLLS as f32
    }
    fn seen(&self) -> Option<Seen> {
        let rgba = [40, 60, 120, 255].repeat(160 * 90);
        Some(Seen { at: 9, width: 160, height: 90, rgba: Arc::new(rgba) })
    }
}

fn moon() -> Value {
    let scene = |words: &str, shows: &str| json!({"kind": "animated", "words": words, "shows": shows});
    json!({
        "say": "I follow one ball round a lamp, so you see why the moon looks thin.",
        "questions": [],
        "title": "Why the moon changes",
        "shape": "square",
        "look": "Dark blue room, warm yellow lamp",
        "scenes": [
            scene("Why does the moon change shape?", "The moon over a town goes from round to thin"),
            scene("It never does.", "A lamp, and a ball carried round a head"),
            {"kind": "website", "address": "https://example.org", "words": "See tonight's moon.", "shows": "Scroll to the picture"},
        ],
    })
}

impl Driver {
    fn start(boards: Vec<Value>) -> (Self, Arc<Fake>, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let mut d = Self::open(demo_session(), with_snapshots(builder()));
        let fake = Arc::new(Fake { boards: Mutex::new(boards), ..Fake::default() });
        let app = d.app();
        app.ui.assistant.talk = Some(fake.clone());
        app.ui.generate.talk = Some(Net { to: Arc::new(NoNet), folder: folder.path().to_owned() });
        app.hooks.pages = Some(Rc::new(Easel));
        d.click("side.Assistant");
        d.frames(4);
        (d, fake, folder)
    }
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(60), "{what}: {:?} {:?}", self.app().ui.assistant.clone(), self.app().ui.explainer);
            std::thread::sleep(Duration::from_millis(10));
            self.frames(2);
        }
    }
    fn ask(&mut self, text: &str) {
        self.app().ui.assistant.draft = text.into();
        self.frames(2);
        self.click("assistant.ask");
        self.frames(3);
    }
    fn picture(&mut self, name: &str) {
        for theme in ["light", "dark"] {
            self.ok("engine.execute", json!({"command": format!("view.theme.{theme}"), "params": {}}));
            self.frames(6);
            save_snapshot(self, 2, &format!("explainer-{name}-{theme}.png"));
        }
    }
    fn words(&mut self, n: usize) -> String {
        story(&self.app().session).unwrap().board.scenes[n].words.clone()
    }
}

#[test]
fn a_question_becomes_a_storyboard_and_then_a_film_of_its_own() {
    let (mut d, fake, folder) = Driver::start(vec![moon()]);
    let before = d.app().session.project.clone();
    let open = d.app().session.state.active_sequence;
    d.click("assistant.explain");
    d.frames(4);
    assert_eq!(d.app().ui.workspace, "Storyboard");
    d.picture("empty");
    d.ask("Why does the moon change shape?");
    d.until("the cost comes first", |d| d.has("assistant.send"));
    assert!(fake.sent.lock().unwrap().is_empty());
    d.picture("confirm");
    d.click("assistant.send");
    d.until("the storyboard", |d| d.has("storyboard.make"));
    {
        let sent = fake.sent.lock().unwrap();
        assert_eq!((sent.len(), sent[0].1), (1, 0), "no picture of the film is sent");
        assert!(sent[0].0.contains("Why does the moon change shape?"));
    }
    d.picture("board");
    let kept = story(&d.app().session).unwrap();
    assert_eq!(kept.board.scenes.len(), 3);
    assert_eq!(kept.shape, filmcraft_assistant::explainer::Shape::Square, "the shape that was asked for");
    assert_eq!(kept.board.scenes[2].picture, filmcraft_assistant::explainer::Picture::Animated, "a website nobody named is not opened");

    // change the words, move a scene, and take the last one out
    d.click("storyboard.scene.0.change");
    d.frames(4);
    d.picture("change");
    d.click("storyboard.scene.0.words");
    d.frames(2);
    d.ok("ui.key", json!({"key": "End"}));
    d.ok("ui.type", json!({"text": " Look up"}));
    d.frames(3);
    assert!(d.words(0).contains("Look up"), "{}", d.words(0));
    d.click("storyboard.scene.0.down");
    d.frames(4);
    assert!(d.words(1).contains("Look up") && d.words(0) == "It never does.");
    d.app().session.undo();
    d.app().session.undo();
    d.frames(3);
    assert_eq!(d.words(0), "Why does the moon change shape?");
    d.click("storyboard.scene.2.change");
    d.frames(4);
    d.click("storyboard.scene.2.remove");
    d.frames(3);
    assert_eq!(story(&d.app().session).unwrap().board.scenes.len(), 2);

    // nothing is made before someone chose who reads
    d.click("storyboard.make");
    d.frames(3);
    assert!(d.app().ui.explainer.message.as_ref().is_some_and(|m| !m.0) && !d.app().ui.explainer.making());
    d.app().ui.explainer.reader = Some(Reader::Silent);
    let board = d.app().session.project.clone();
    d.frames(2);
    d.click("storyboard.make");
    d.until("drawing", |d| d.has("storyboard.stop"));
    d.frames(6);
    d.picture("making");
    d.until("the film", |d| !d.app().ui.explainer.making());
    d.frames(4);
    assert_eq!(d.app().ui.explainer.message.as_ref().map(|m| m.0), Some(true), "{:?}", d.app().ui.explainer);
    assert_eq!(d.app().ui.workspace, "Assistant", "back to the film");
    let app = d.app();
    let q = app.session.active_sequence().unwrap();
    assert_ne!(app.session.state.active_sequence, open);
    assert_eq!((q.settings.width, q.settings.height, q.video_tracks[0].items.len()), (1080, 1080, 2));
    assert!(serde_json::to_string(&*app.session.project).unwrap().contains("It never does."));
    assert!(folder.path().join("Explainers/Why the moon changes").is_dir());
    d.picture("done");
    d.app().session.undo();
    assert!(d.app().session.project.items.len() == before.items.len() && *d.app().session.project == *board, "one Undo takes it out");
}

#[test]
fn asking_for_an_explainer_opens_the_page_and_questions_are_answered_there() {
    let question = json!({"say": "", "questions": [{"question": "Who is it for?", "options": ["Children", "Adults"]}], "title": "", "look": "", "scenes": []});
    let (mut d, fake, _folder) = Driver::start(vec![question, moon()]);
    d.app().session.prefs.general.assistant_agreed = true;
    d.ask("Make me an explainer on the moon with example.org");
    assert_eq!(d.app().ui.workspace, "Storyboard");
    d.until("the question", |d| d.has("assistant.answer"));
    d.click("assistant.option.0.0");
    d.frames(2);
    d.click("assistant.answer");
    d.until("the storyboard", |d| d.has("storyboard.make"));
    let last = fake.sent.lock().unwrap().last().unwrap().0.clone();
    assert!(last.contains("explainer on the moon") && last.contains("Who is it for? Children"), "{last}");
    let kept = story(&d.app().session).unwrap();
    assert!(matches!(&kept.board.scenes[2].picture, filmcraft_assistant::explainer::Picture::Website { address } if address == "https://example.org"));
    d.picture("website");
}

#[test]
fn a_scene_that_fails_can_be_made_again_alone() {
    let (mut d, fake, _folder) = Driver::start(vec![moon()]);
    d.app().session.prefs.general.assistant_agreed = true;
    d.click("assistant.explain");
    d.frames(3);
    d.ask("Why does the moon change shape?");
    d.until("the storyboard", |d| d.has("storyboard.make"));
    *fake.refuse.lock().unwrap() = true;
    d.app().ui.explainer.reader = Some(Reader::Silent);
    d.frames(2);
    d.click("storyboard.make");
    d.frames(2);
    d.until("the end", |d| !d.app().ui.explainer.making());
    d.frames(3);
    assert_eq!(d.app().ui.workspace, "Storyboard");
    d.picture("failed");
    *fake.refuse.lock().unwrap() = false;
    let asked = fake.sent.lock().unwrap().len();
    d.click("storyboard.make");
    d.frames(2);
    d.until("the end", |d| !d.app().ui.explainer.making());
    assert_eq!(fake.sent.lock().unwrap().len(), asked + 1);
    assert_eq!(d.app().ui.explainer.message.as_ref().map(|m| m.0), Some(true));
}
