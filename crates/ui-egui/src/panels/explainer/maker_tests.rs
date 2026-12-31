use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use filmcraft_assistant::explainer::Scene;
use filmcraft_assistant::{Error, Prompt, Still};

use super::super::tour::Shown;
use super::*;
use filmcraft_assistant::visit::Step;

/// Answers for Claude with a page that names the scene it is for, and keeps what it was asked.
#[derive(Default)]
struct Writer {
    asked: Mutex<Vec<String>>,
    refuse: Mutex<Option<&'static str>>,
    /// The next steps on a website, one answer a time.
    ways: Mutex<Vec<serde_json::Value>>,
    /// Held by a test that wants the next steps to come late.
    late: Mutex<()>,
}

impl Transport for Writer {
    fn send(&self, _: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<String, Error> {
        self.asked.lock().unwrap().push(prompt.request.clone());
        if prompt.form == filmcraft_assistant::Form::Visit {
            assert_eq!(stills.len(), 1, "one picture of the page");
            let _late = self.late.lock().unwrap();
            return Ok(self.ways.lock().unwrap().remove(0).to_string());
        }
        if self.refuse.lock().unwrap().is_some_and(|w| prompt.request.contains(w)) {
            return Err(Error::Refused);
        }
        let again = if prompt.request.contains("<faults>") { " again" } else { "" };
        Ok(serde_json::json!({"page": format!("<p>{}{again}</p>", &prompt.request[..12])}).to_string())
    }
}

/// Draws nothing, but writes a file and keeps the orders. Pages with `faulty` in them have a fault.
#[derive(Default)]
struct Easel {
    orders: Rc<RefCell<Vec<Order>>>,
    faulty: Option<&'static str>,
    window: Option<Rc<RefCell<Shop>>>,
}

struct Stroke(Option<Result<Drawn, String>>, u32);

impl Pages for Easel {
    fn draw(&self, order: Order) -> Result<Box<dyn Drawing>, String> {
        let faulty = self.faulty.is_some_and(|f| order.html.contains(f)) && !order.anyway;
        let outcome = if faulty {
            Drawn::Faults(vec!["the label is cut off".into()])
        } else {
            std::fs::write(&order.path, b"film").unwrap();
            Drawn::Film(order.path.clone())
        };
        self.orders.borrow_mut().push(order);
        Ok(Box::new(Stroke(Some(Ok(outcome)), 0)))
    }
    fn visit(&self, address: &str, _: u32, _: u32) -> Result<Box<dyn Visit>, String> {
        let visit = self.window.clone().ok_or("no window")?;
        visit.borrow_mut().log.push(format!("window {address}"));
        visit.borrow_mut().page();
        Ok(Box::new(Window(visit)))
    }
}

/// A made-up website: what was done to it, what it answers next, and which button is pressed next.
#[derive(Default)]
struct Shop {
    log: Vec<String>,
    next: Option<Shown>,
    press: Option<usize>,
    strip: String,
    /// Films that miss a step.
    missing: usize,
}

struct Window(Rc<RefCell<Shop>>);

impl Shop {
    fn page(&mut self) {
        let thing = |kind: &str, label: &str| serde_json::json!({"kind": kind, "label": label, "path": label, "seen": true});
        let things = [thing("link", "Plans"), thing("heading", "Prices"), thing("button", "Buy now")];
        let sight = serde_json::json!({"title": "Shop", "address": "https://shop.example", "things": things});
        self.next = Some(Shown::Page(sight.to_string(), Seen { at: 0, width: 2, height: 2, rgba: Arc::new(vec![90; 16]) }));
    }
    fn film(&mut self, how: String, reel: &Reel) {
        self.log.push(how);
        std::fs::write(&reel.path, b"film").unwrap();
        self.next = Some(Shown::Film(reel.path.clone(), usize::from(self.missing > 0)));
        self.missing = self.missing.saturating_sub(1);
    }
}

impl Visit for Window {
    fn poll(&mut self) -> Option<Result<Shown, String>> {
        self.0.borrow_mut().next.take().map(Ok)
    }
    fn open(&mut self) {
        self.0.borrow_mut().log.push("open".into());
        self.0.borrow_mut().page();
    }
    fn look(&mut self) {
        self.0.borrow_mut().page();
    }
    fn act(&mut self, step: &Step) {
        let mut shop = self.0.borrow_mut();
        shop.log.push(format!("{:?} {}", step.act, step.thing.label));
        shop.next = Some(Shown::Acted(true));
    }
    fn hands(&mut self, theirs: bool) {
        let mut shop = self.0.borrow_mut();
        shop.next = None;
        shop.log.push(if theirs { "theirs" } else { "ours" }.into());
    }
    fn film(&mut self, steps: Vec<(Step, f64)>, reel: Reel) {
        let steps: Vec<String> = steps.iter().map(|(s, t)| format!("{}@{t:.1}", s.thing.label)).collect();
        self.0.borrow_mut().film(format!("film {}", steps.join(" ")), &reel);
    }
    fn film_hands(&mut self, reel: Reel) {
        self.0.borrow_mut().film("film by hand".into(), &reel);
    }
    fn counting(&self) -> u32 {
        0
    }
    fn part(&self) -> f32 {
        0.5
    }
    fn seen(&self) -> Option<Seen> {
        None
    }
    fn strip(&mut self, text: &str, _: &[&str]) {
        self.0.borrow_mut().strip = text.into();
    }
    fn pressed(&mut self) -> Option<usize> {
        self.0.borrow_mut().press.take()
    }
}

impl Drawing for Stroke {
    fn poll(&mut self) -> Option<Result<Drawn, String>> {
        self.1 += 1;
        if self.1 > 2 { self.0.take() } else { None }
    }
    fn part(&self) -> f32 {
        self.1 as f32 / 2.0
    }
}

fn scene(words: &str, shows: &str) -> Scene {
    Scene { picture: Picture::Animated, words: words.into(), shows: shows.into() }
}

fn board() -> Board {
    let scenes = vec![
        scene("Why does the moon change shape?", "The moon over a town"),
        scene("It never does. We see the side the sun lights.", "A lamp and a ball"),
        scene("", "The moon goes round"),
    ];
    Board { title: "The moon".into(), look: "Dark blue".into(), scenes }
}

fn plan(board: Board, talk: &Arc<Writer>, folder: &Path) -> Plan {
    Plan {
        board,
        width: 1920,
        height: 1080,
        rate: FrameRate { num: 30, den: 1 },
        voice: Voice::Own(filmcraft_tts::default_voice_id().into()),
        talk: talk.clone(),
        key: Secret::new("test"),
        folder: folder.to_owned(),
    }
}

fn run(maker: &mut Maker) {
    let started = Instant::now();
    while !maker.poll() {
        assert!(started.elapsed() < Duration::from_secs(30), "{maker:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn make(board: Board, talk: &Arc<Writer>, easel: Easel, folder: &Path, kept: Kept) -> Maker {
    let mut maker = Maker::new(plan(board, talk, folder), Rc::new(easel), kept, &egui::Context::default()).unwrap();
    run(&mut maker);
    maker
}

#[test]
fn a_storyboard_becomes_scenes_as_long_as_their_voice() {
    let (folder, talk, easel) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()), Easel::default());
    let orders = easel.orders.clone();
    let maker = make(board(), &talk, easel, folder.path(), Kept::default());
    let film = maker.film().expect("everything is there");
    assert_eq!((film.title.as_str(), film.parts.len()), ("The moon", 3));
    assert_eq!(talk.asked.lock().unwrap().len(), 3);
    for order in orders.borrow().iter() {
        assert!(order.html.contains("font-family:Jost") && order.html.contains("<p>Draw scene"));
    }
    let (voice, lead) = film.parts[0].voice.clone().unwrap();
    // a mono file of 32-bit samples: its length is the scene's, with a little quiet around it
    let seconds = (std::fs::metadata(voice).unwrap().len() as f64) / 4.0 / f64::from(filmcraft_tts::SAMPLE_RATE);
    let scene = film.parts[0].frames as f64 / 30.0;
    assert!(scene > lead + seconds && scene < lead + seconds + 0.8, "{seconds} in {scene}");
    assert_eq!(film.parts[0].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Why does the moon change shape?"]);
    assert_eq!(film.parts[1].lines.len(), 2, "a sentence each");
    assert!(film.parts[2].voice.is_none() && film.parts[2].lines.is_empty(), "nothing is said in the last one");
}

#[test]
fn making_it_again_only_makes_what_changed_or_failed() {
    let (folder, talk) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()));
    *talk.refuse.lock().unwrap() = Some("A lamp and a ball");
    let mut maker = make(board(), &talk, Easel::default(), folder.path(), Kept::default());
    assert!(maker.film().is_none());
    assert_eq!(maker.scenes().filter(|a| matches!(a, At::Failed(_))).count(), 1);
    *talk.refuse.lock().unwrap() = None;
    talk.asked.lock().unwrap().clear();
    let kept = std::mem::take(&mut maker.kept);
    let voice = filmcraft_tts::default_voice_id();
    let made = |kept: &Kept, board: &Board, voice| (0..3).map(|n| kept.made(board, n, voice, (1920, 1080))).collect::<Vec<_>>();
    assert_eq!(made(&kept, &board(), voice), [true, false, true]);
    assert_eq!(made(&kept, &board(), "another voice"), [false; 3], "its scenes would be of other lengths");
    let mut maker = make(board(), &talk, Easel::default(), folder.path(), kept);
    assert!(maker.film().is_some());
    assert_eq!(talk.asked.lock().unwrap().len(), 1, "only the one that failed");

    talk.asked.lock().unwrap().clear();
    let mut changed = board();
    changed.scenes[0].words = "Why does the moon look thin?".into();
    let kept = std::mem::take(&mut maker.kept);
    let maker = make(changed, &talk, Easel::default(), folder.path(), kept);
    assert!(maker.film().is_some());
    let asked = talk.asked.lock().unwrap().clone();
    assert!(asked.len() == 1 && asked[0].contains("look thin"), "{asked:?}");
}

#[test]
fn a_page_with_faults_is_written_once_more_and_then_drawn() {
    let (folder, talk) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()));
    let easel = Easel { faulty: Some("Draw scene 1"), ..Easel::default() };
    let orders = easel.orders.clone();
    let maker = make(board(), &talk, easel, folder.path(), Kept::default());
    assert!(maker.film().is_some());
    let asked = talk.asked.lock().unwrap().clone();
    let again: Vec<&String> = asked.iter().filter(|a| a.contains("<faults>the label is cut off</faults>")).collect();
    assert_eq!((asked.len(), again.len()), (4, 1));
    assert!(again[0].contains("<before><p>Draw scene 1</p></before>"));
    let orders = orders.borrow();
    assert!(orders.iter().any(|o| o.anyway && o.html.contains("again")));
}

#[test]
fn a_long_sentence_is_cut_into_even_captions() {
    let text = "The side that faces the lamp is always bright, whichever way you hold the ball. Yes.";
    let words = filmcraft_tts::by_length(text, 6.0);
    let lines = captions(&words, 0.25, 7.0);
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["The side that faces the lamp is always", "bright, whichever way you hold the ball.", "Yes."]);
    assert!(lines.windows(2).all(|w| w[0].to <= w[1].from) && lines.iter().all(|l| l.to <= 7.0 && l.from < l.to));
}

fn shop(address: &str) -> Board {
    let shows =
        Scene { picture: Picture::Website { address: address.into() }, words: "Open the plans, then look at prices.".into(), shows: "Press Plans".into() };
    Board { title: "Shop".into(), look: String::new(), scenes: vec![shows] }
}

fn way(steps: &[(&str, i32, &str)], done: bool) -> serde_json::Value {
    let steps: Vec<_> = steps.iter().map(|(act, n, said)| serde_json::json!({"do": act, "thing": n, "said": said})).collect();
    serde_json::json!({"steps": steps, "done": done, "sign_in": false, "stuck": ""})
}

#[test]
fn a_website_is_found_through_first_and_then_filmed_with_the_words() {
    let (folder, talk, window) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()), Rc::new(RefCell::new(Shop { missing: 1, ..Shop::default() })));
    // it asks for something the app does not do: that is left out and it is told so
    *talk.ways.lock().unwrap() = vec![way(&[("press", 0, "plans")], false), way(&[("press", 2, "")], true), way(&[("scroll", 1, "prices")], true)];
    let easel = Easel { window: Some(window.clone()), ..Easel::default() };
    let mut maker = make(shop("shop.example"), &talk, easel, folder.path(), Kept::default());
    assert!(maker.film().is_some(), "{maker:?}");
    let log = window.borrow().log.clone();
    assert_eq!(log[..3], ["window https://shop.example", "Press Plans", "Scroll Prices"]);
    let filmed: Vec<&String> = log.iter().filter(|l| l.starts_with("film ")).collect();
    assert_eq!(filmed.len(), 2, "once more, as a step was missed: {log:?}");
    assert!(filmed[1].starts_with("film Plans@") && filmed[1].contains(" Prices@"));
    assert!(!log.iter().any(|l| l.contains("Buy")));
    // a press and a scroll need 5.9 seconds, however short the words are
    let frames = maker.film().unwrap().parts[0].frames;
    assert!(frames >= 177, "{frames}");
    assert!(talk.asked.lock().unwrap()[2].contains("Not done: Buy now"));

    // it is kept, until the person wants it again
    let board = shop("shop.example");
    assert!(maker.kept.has(&board.scenes[0]));
    maker.kept.forget(&board.scenes[0]);
    assert!(!maker.kept.has(&board.scenes[0]) && !maker.kept.takes.is_empty(), "the voice stays");
}

#[test]
fn the_person_can_take_over_and_a_late_answer_changes_nothing() {
    let (folder, talk, window) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()), Rc::new(RefCell::new(Shop::default())));
    *talk.ways.lock().unwrap() = vec![way(&[("press", 0, "")], true)];
    let easel = Easel { window: Some(window.clone()), ..Easel::default() };
    let mut plan = plan(shop("shop.example"), &talk, folder.path());
    plan.voice = Voice::None;
    let mut maker = Maker::new(plan, Rc::new(easel), Kept::default(), &egui::Context::default()).unwrap();
    let polls = |maker: &mut Maker, n: usize| {
        for _ in 0..n {
            maker.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let late = talk.late.lock().unwrap();
    while talk.asked.lock().unwrap().is_empty() {
        polls(&mut maker, 1);
    }
    window.borrow_mut().press = Some(0);
    polls(&mut maker, 2);
    drop(late);
    polls(&mut maker, 20);
    assert_eq!(maker.scenes().next(), Some(&At::Site(Site::Yours)));
    assert!(window.borrow().log.contains(&"theirs".to_owned()) && !window.borrow().log.iter().any(|l| l.starts_with("Press")));
    assert!(window.borrow().strip.contains("press Record"), "{}", window.borrow().strip);
    window.borrow_mut().press = Some(0);
    polls(&mut maker, 5);
    assert!(maker.film().is_none(), "the person says whether it is good");
    // the same choices are in the app, not only in the website's window
    assert_eq!(maker.choices(), Some((0, vec!["Use it", "Record again"])));
    maker.choose(0);
    polls(&mut maker, 2);
    assert!(maker.film().is_some() && maker.choices().is_none());
    assert_eq!(talk.asked.lock().unwrap().len(), 1);
}

#[test]
fn a_scene_without_a_real_address_says_so() {
    let (folder, talk) = (tempfile::tempdir().unwrap(), Arc::new(Writer::default()));
    for address in ["", "https://good.example:x@evil.example", "file:///etc"] {
        let maker = make(shop(address), &talk, Easel { window: Some(Rc::default()), ..Easel::default() }, folder.path(), Kept::default());
        assert!(matches!(maker.scenes().next(), Some(At::Failed(why)) if why.contains("address")), "{address}");
    }
}
