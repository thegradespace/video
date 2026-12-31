use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use filmcraft_assistant::explainer::Scene;
use filmcraft_assistant::{Error, Prompt, Still};

use super::*;

/// Answers for Claude with a page that names the scene it is for, and keeps what it was asked.
#[derive(Default)]
struct Writer {
    asked: Mutex<Vec<String>>,
    refuse: Mutex<Option<&'static str>>,
}

impl Transport for Writer {
    fn send(&self, _: &Secret, prompt: &Prompt, _: &[Still]) -> Result<String, Error> {
        self.asked.lock().unwrap().push(prompt.request.clone());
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
