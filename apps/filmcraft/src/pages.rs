//! Draws an explainer's scenes with the system's own web engine, and opens the websites it records
//! (Gradespace Video, macOS).

use filmcraft_assistant::visit::{Act, Step};
use filmcraft_platform::web_film::{self, Small, WebFilm};
use filmcraft_platform::web_page::Cookies;
use filmcraft_platform::web_visit::{self, Do, Find, WebVisit};
use filmcraft_ui_egui::panels::explainer::maker::{Drawing, Drawn, Order, Pages, Seen};
use filmcraft_ui_egui::panels::explainer::tour::{Reel, Shown, Visit};

/// Sign-ins are kept until the app is closed, so that a second scene does not ask again.
pub struct WebPages {
    cookies: Option<Cookies>,
}

impl WebPages {
    /// On the main thread.
    pub fn new() -> Self {
        Self { cookies: Cookies::new() }
    }
}

struct Film(WebFilm);

struct Window(WebVisit);

fn seen(s: Small) -> Seen {
    Seen { at: s.at, width: s.width, height: s.height, rgba: s.rgba }
}

impl Pages for WebPages {
    fn draw(&self, order: Order) -> Result<Box<dyn Drawing>, String> {
        let Order { html, width, height, frames, rate, path, anyway } = order;
        let film = WebFilm::new(web_film::Order { html, width, height, frames, rate, path, anyway })?;
        Ok(Box::new(Film(film)))
    }

    fn visit(&self, address: &str, width: u32, height: u32) -> Result<Box<dyn Visit>, String> {
        let cookies = self.cookies.as_ref().ok_or("a website can only be opened by the app itself")?;
        Ok(Box::new(Window(WebVisit::new(address, width, height, cookies)?)))
    }
}

impl Drawing for Film {
    fn poll(&mut self) -> Option<Result<Drawn, String>> {
        self.0.poll().map(|outcome| {
            outcome.map(|drawn| match drawn {
                web_film::Drawn::Film(path, faults) => {
                    if !faults.is_empty() {
                        log::info!("explainer: drawn although {faults:?}");
                    }
                    Drawn::Film(path)
                }
                web_film::Drawn::Faults(faults) => Drawn::Faults(faults),
            })
        })
    }

    fn part(&self) -> f32 {
        self.0.part()
    }

    fn seen(&self) -> Option<Seen> {
        self.0.small().map(seen)
    }
}

fn step(step: &Step, at: f64) -> web_visit::Step {
    let what = match &step.act {
        Act::Press => Do::Press,
        Act::Type { text, enter } => Do::Type { text: text.clone(), enter: *enter },
        Act::Scroll => Do::Scroll,
    };
    let thing = step.thing.clone();
    web_visit::Step { what, find: Find { kind: thing.kind, label: thing.label, path: thing.path }, at, notice: step.notice }
}

fn reel(reel: Reel) -> web_visit::Reel {
    let Reel { path, frames, rate } = reel;
    web_visit::Reel { path, frames, rate }
}

impl Visit for Window {
    fn poll(&mut self) -> Option<Result<Shown, String>> {
        self.0.poll().map(|outcome| {
            outcome.map(|shown| match shown {
                web_visit::Shown::Page(sight, picture) => Shown::Page(sight, seen(picture)),
                web_visit::Shown::Acted(done) => Shown::Acted(done),
                web_visit::Shown::Film(path, missed) => Shown::Film(path, missed),
            })
        })
    }
    fn open(&mut self) {
        self.0.open();
    }
    fn look(&mut self) {
        self.0.look();
    }
    fn act(&mut self, s: &Step) {
        self.0.act(step(s, 0.0));
    }
    fn hands(&mut self, theirs: bool) {
        self.0.hands(theirs);
    }
    fn film(&mut self, steps: Vec<(Step, f64)>, to: Reel) {
        self.0.film(steps.iter().map(|(s, at)| step(s, *at)).collect(), reel(to));
    }
    fn film_hands(&mut self, to: Reel) {
        self.0.film_hands(reel(to));
    }
    fn counting(&self) -> u32 {
        self.0.counting()
    }
    fn part(&self) -> f32 {
        self.0.part()
    }
    fn seen(&self) -> Option<Seen> {
        self.0.small().map(seen)
    }
    fn strip(&mut self, text: &str, buttons: &[&str]) {
        self.0.strip(text, buttons);
    }
    fn pressed(&mut self) -> Option<usize> {
        self.0.pressed()
    }
}
