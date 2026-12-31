//! A film of one of our own pages ([`WebPage`]): it is looked over at a few moments first, then
//! drawn frame by frame and written as it comes.
//!
//! The page works on the main thread in small steps between the app's own work, and the encoder on
//! a thread of its own. [`WebFilm::poll`] is called from the app's frames.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use filmcraft_export::FilmWriter;
use filmcraft_time::FrameRate;

use crate::web_page::{Picture, WebPage};

/// Pictures that may wait for the encoder; one of 1920 by 1080 is 8 MB.
pub(crate) const MOST_WAITING: usize = 8;
/// How long the page may take over one step.
const PATIENCE: Duration = Duration::from_secs(30);
/// How many moments are looked at before drawing.
const LOOKS: usize = 7;
/// Every so many pictures a small one is kept, about this wide or high.
pub(crate) const SMALL_EVERY: u64 = 10;
pub(crate) const SMALL: usize = 420;

/// What to draw.
#[derive(Clone, Debug)]
pub struct Order {
    pub html: String,
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub rate: FrameRate,
    /// Where the film goes; there must be no file yet.
    pub path: PathBuf,
    /// Draw it although faults were seen.
    pub anyway: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// Faults that were seen are listed with it.
    Film(PathBuf, Vec<String>),
    /// Not drawn, because of these.
    Faults(Vec<String>),
}

/// A small picture of the film, in 4 bytes a pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Small {
    /// Which picture of the film it is.
    pub at: u64,
    pub width: usize,
    pub height: usize,
    pub rgba: Arc<Vec<u8>>,
}

/// `p` made smaller by a whole number, each pixel the mean of those it stands for.
pub(crate) fn small(at: u64, p: &Picture, most: usize) -> Small {
    let by = p.width.max(p.height).div_ceil(most).max(1);
    let (width, height) = (p.width / by, p.height / by);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0_usize; 3];
            for row in 0..by {
                let from = ((y * by + row) * p.width + x * by) * 4;
                for pixel in p.rgbx.get(from..from + by * 4).unwrap_or_default().as_chunks::<4>().0 {
                    sum.iter_mut().zip(pixel).for_each(|(s, c)| *s += usize::from(*c));
                }
            }
            rgba.extend(sum.map(|s| (s / (by * by)) as u8));
            rgba.push(255);
        }
    }
    Small { at, width, height, rgba: Arc::new(rgba) }
}

pub(crate) enum Sent {
    /// A picture and how many times it is shown.
    Picture(Picture, u64),
    End,
}

/// What the encoder's thread leaves behind when it is over.
pub(crate) type Written = Arc<Mutex<Option<Result<PathBuf, String>>>>;

/// Start writing a film: pictures go in through the sender, and `waiting` counts those not written yet.
pub(crate) fn writer(film: FilmWriter, waiting: &Arc<AtomicUsize>, written: &Written) -> Result<Sender<Sent>, String> {
    let (to, from) = channel();
    let (waiting, written) = (waiting.clone(), written.clone());
    let spawned = std::thread::Builder::new().name("gradespace-scene".into()).spawn(move || {
        let outcome = write(film, &from, &waiting);
        *written.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
    });
    spawned.map(|_| to).map_err(|e| format!("the scene could not be saved: {e}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The page is loading, to be looked over (`true`) or drawn.
    Load(bool),
    Look(usize),
    Draw(u64),
    /// Waiting for the encoder.
    Close,
    Over,
}

type Outcome = Result<Drawn, String>;

struct Inner {
    page: WebPage,
    order: Order,
    step: Cell<Step>,
    /// Waiting for the page to answer.
    busy: Cell<bool>,
    since: Cell<Instant>,
    faults: RefCell<Vec<String>>,
    to: RefCell<Option<Sender<Sent>>>,
    waiting: Arc<AtomicUsize>,
    written: Written,
    small: RefCell<Option<Small>>,
    outcome: RefCell<Option<Outcome>>,
}

/// A film being drawn. Dropping it stops the drawing and leaves no file.
pub struct WebFilm(Rc<Inner>);

impl std::fmt::Debug for WebFilm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WebFilm({:?})", self.0.step.get())
    }
}

impl Drop for WebFilm {
    fn drop(&mut self) {
        self.0.step.set(Step::Over);
        self.0.to.borrow_mut().take();
    }
}

/// Writes what arrives. Without an end the film is given up, which removes its file.
fn write(mut film: FilmWriter, from: &Receiver<Sent>, waiting: &AtomicUsize) -> Result<PathBuf, String> {
    loop {
        match from.recv() {
            Ok(Sent::Picture(p, times)) => {
                let pushed = (0..times).try_for_each(|_| film.push(&p.rgbx));
                waiting.fetch_sub(1, Ordering::Relaxed);
                pushed.map_err(|e| e.to_string())?;
            }
            Ok(Sent::End) => return film.finish().map_err(|e| e.to_string()),
            Err(_) => return Err("stopped".into()),
        }
    }
}

impl WebFilm {
    /// Start drawing. Only on the main thread.
    pub fn new(order: Order) -> Result<Self, String> {
        let page = WebPage::new(order.width as usize, order.height as usize).ok_or("a page can only be drawn by the app itself")?;
        page.show_text(&order.html);
        Ok(Self(Rc::new(Inner {
            page,
            step: Cell::new(Step::Load(true)),
            busy: Cell::new(false),
            since: Cell::new(Instant::now()),
            faults: RefCell::default(),
            to: RefCell::new(None),
            waiting: Arc::default(),
            written: Arc::default(),
            small: RefCell::new(None),
            outcome: RefCell::new(None),
            order,
        })))
    }

    /// How much is drawn, 0 to 1.
    pub fn part(&self) -> f32 {
        match self.0.step.get() {
            Step::Load(_) | Step::Look(_) => 0.0,
            Step::Draw(n) => n as f32 / self.0.order.frames.max(1) as f32,
            Step::Close | Step::Over => 1.0,
        }
    }

    /// A small picture of how it looks by now.
    pub fn small(&self) -> Option<Small> {
        self.0.small.borrow().clone()
    }

    /// Move on. Answers once, when it is over.
    pub fn poll(&self) -> Option<Outcome> {
        let me = &self.0;
        if let Some(outcome) = me.outcome.borrow_mut().take() {
            me.step.set(Step::Over);
            return Some(outcome);
        }
        if me.step.get() == Step::Over {
            return None;
        }
        if me.since.get().elapsed() > PATIENCE {
            me.end(Err("the page stopped answering".into()));
            return self.poll();
        }
        if !me.busy.get() {
            me.go_on();
        }
        None
    }
}

impl Inner {
    fn end(&self, outcome: Outcome) {
        if self.step.get() != Step::Over {
            self.to.borrow_mut().take();
            *self.outcome.borrow_mut() = Some(outcome);
        }
    }

    fn at(&self, step: Step) {
        // a film that was dropped stays over
        if self.step.get() != Step::Over {
            self.step.set(step);
            self.since.set(Instant::now());
        }
    }

    fn seconds(&self) -> f64 {
        self.order.rate.tick_of(self.order.frames as i64).seconds()
    }

    /// Ask the page something and take its list of faults.
    fn ask(self: &Rc<Self>, script: &str, then: impl FnOnce(&Rc<Self>) + 'static) {
        let me = self.clone();
        self.busy.set(true);
        self.page.run(script, move |answer| {
            me.busy.set(false);
            match answer {
                Ok(list) => {
                    let new: Vec<String> = list.and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default();
                    let mut faults = me.faults.borrow_mut();
                    for f in new {
                        if !faults.contains(&f) && faults.len() < 12 {
                            faults.push(f);
                        }
                    }
                    drop(faults);
                    then(&me);
                }
                Err(e) => me.end(Err(format!("the page could not be drawn: {e}"))),
            }
        });
    }

    fn go_on(self: &Rc<Self>) {
        match self.step.get() {
            Step::Load(_) if self.page.loading() => {}
            Step::Load(first) => self.ask("return await __ready()", move |me| {
                me.at(if first { Step::Look(0) } else { Step::Draw(0) });
                me.go_on();
            }),
            Step::Look(n) if n < LOOKS => {
                let t = self.seconds() * (n as f64 + 0.9) / LOOKS as f64;
                self.ask(&format!("__seek({t}); return JSON.stringify(JSON.parse(__look()).concat(JSON.parse(__faults())))"), move |me| {
                    me.at(Step::Look(n + 1));
                    me.go_on();
                });
            }
            Step::Look(_) => self.looked(),
            Step::Draw(n) => self.draw(n),
            Step::Close => {
                let written = self.written.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some(written) = written {
                    let faults = self.faults.borrow().clone();
                    self.end(written.map(|path| Drawn::Film(path, faults)));
                }
            }
            Step::Over => {}
        }
    }

    /// Everything was looked at: hand the faults back, or load the page afresh and draw it.
    fn looked(self: &Rc<Self>) {
        let faults = self.faults.borrow().clone();
        if !faults.is_empty() && !self.order.anyway {
            self.end(Ok(Drawn::Faults(faults)));
            return;
        }
        let film = match FilmWriter::new(&self.order.path, self.order.width, self.order.height, self.order.rate) {
            Ok(film) => film,
            Err(e) => return self.end(Err(format!("the scene could not be saved: {e}"))),
        };
        match writer(film, &self.waiting, &self.written) {
            Ok(to) => *self.to.borrow_mut() = Some(to),
            Err(e) => return self.end(Err(e)),
        }
        self.page.show_text(&self.order.html);
        self.at(Step::Load(false));
    }

    fn draw(self: &Rc<Self>, n: u64) {
        let failed = self.written.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(Err(e)) = failed {
            return self.end(Err(format!("the scene could not be saved: {e}")));
        }
        if n >= self.order.frames {
            if let Some(to) = self.to.borrow_mut().take() {
                let _ = to.send(Sent::End);
            }
            return self.at(Step::Close);
        }
        if self.waiting.load(Ordering::Relaxed) >= MOST_WAITING {
            return; // the next poll tries again
        }
        let t = self.order.rate.tick_of(n as i64).seconds();
        self.ask(&format!("__seek({t})"), move |me| {
            if me.step.get() == Step::Over {
                return;
            }
            let me = me.clone();
            me.busy.set(true);
            me.clone().page.picture(move |picture| {
                me.busy.set(false);
                match picture {
                    Ok(p) => {
                        if n % SMALL_EVERY == SMALL_EVERY - 1 {
                            *me.small.borrow_mut() = Some(small(n, &p, SMALL));
                        }
                        me.waiting.fetch_add(1, Ordering::Relaxed);
                        if let Some(to) = me.to.borrow().as_ref() {
                            let _ = to.send(Sent::Picture(p, 1));
                        }
                        me.at(Step::Draw(n + 1));
                        me.go_on();
                    }
                    Err(e) => me.end(Err(format!("the page could not be drawn: {e}"))),
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_keeps_the_colours_and_the_shape() {
        // left half red, right half blue
        let (width, height) = (1080, 1920);
        let rgbx = (0..width * height).flat_map(|i| if i % width < width / 2 { [200, 0, 0, 0] } else { [0, 0, 100, 0] }).collect();
        let s = small(9, &Picture { width, height, rgbx }, SMALL);
        assert_eq!((s.at, s.width, s.height, s.rgba.len()), (9, 216, 384, 216 * 384 * 4));
        assert_eq!((&s.rgba[..4], &s.rgba[s.rgba.len() - 4..]), (&[200, 0, 0, 255][..], &[0, 0, 100, 255][..]));
    }
}
