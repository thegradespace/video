//! A visit to a website that ends in a film of it. The website is in a window on screen
//! ([`WebPage::on_screen`]). First the way is found, one step at a time ([`WebVisit::look`],
//! [`WebVisit::act`]); then the website is opened afresh and the same steps are filmed at the times
//! given ([`WebVisit::film`]), with a pointer drawn on the page. Or the person uses it with their own
//! hands and that is filmed ([`WebVisit::film_hands`]).
//!
//! The film's clock stops while a new page loads, so nobody watches a website load.
//!
//! Each of these is one piece of work, written as an `async` function and moved on by a timer of the
//! main thread and by the page's answers. [`WebVisit::poll`] hands over what came of it.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use filmcraft_export::FilmWriter;
use filmcraft_time::FrameRate;
use serde_json::{Value, json};

use crate::web_film::{MOST_WAITING, SMALL, SMALL_EVERY, Sent, Small, Written, small, writer};
use crate::web_page::{Beat, Cookies, Picture, WebPage};

const KIT: &str = include_str!("web_visit.js");
/// How long the website may take over one answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// Longest side of the picture that goes with [`Shown::Page`].
const LOOK: usize = 1000;

/// How long the parts of a step take, in seconds.
const SCROLL: f64 = 0.8;
const MOVE: f64 = 0.6;
const RING: f64 = 0.35;
const LETTER: f64 = 0.07;
const REST: f64 = 0.45;
/// How long the page is shown after the last step, when there is room.
const LAST: f64 = 1.2;

/// How a thing on a page is found again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Find {
    pub kind: String,
    pub label: String,
    pub path: String,
}

impl Find {
    fn json(&self) -> Value {
        json!({"kind": self.kind, "label": self.label, "path": self.path})
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Press,
    Type { text: String, enter: bool },
    Scroll,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub what: Do,
    pub find: Find,
    /// When it should be done, in seconds of the film. Only for filming.
    pub at: f64,
    /// It only closes something in the way, which may not come up again.
    pub notice: bool,
}

/// Where a film goes and how long it is.
#[derive(Clone, Debug)]
pub struct Reel {
    pub path: PathBuf,
    pub frames: u64,
    pub rate: FrameRate,
}

#[derive(Clone, Debug)]
pub enum Shown {
    /// What is on the page (`web_visit.js`, `sight`) and how it looks.
    Page(String, Small),
    /// Whether the step could be done: the thing was there and may be used.
    Acted(bool),
    /// The film, and how many steps could not be done in it.
    Film(PathBuf, usize),
}

type Outcome = Result<Shown, String>;
type Work = Pin<Box<dyn Future<Output = Outcome>>>;

/// The website and what the work on it shares.
struct Site {
    page: WebPage,
    address: String,
    size: (usize, usize),
    part: Cell<f32>,
    small: RefCell<Option<Small>>,
    /// Seconds until the person's film starts.
    count: Cell<u32>,
    /// The visit, to be moved on as soon as the page answers.
    visit: RefCell<Weak<Inner>>,
}

struct Inner {
    site: Rc<Site>,
    work: RefCell<Option<Work>>,
    outcome: RefCell<Option<Outcome>>,
}

/// A visit. Dropping it closes the window; a film that is not finished leaves no file.
pub struct WebVisit {
    inner: Rc<Inner>,
    _beat: Beat,
}

impl std::fmt::Debug for WebVisit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WebVisit({})", self.inner.site.address)
    }
}

impl Drop for WebVisit {
    fn drop(&mut self) {
        // the work holds the site, which would otherwise outlive the visit
        self.inner.work.borrow_mut().take();
    }
}

impl WebVisit {
    /// Open a window for `address`. Nothing is loaded before the first piece of work. Only on the main thread.
    pub fn new(address: &str, width: u32, height: u32, cookies: &Cookies) -> Result<Self, String> {
        let size = (width as usize, height as usize);
        let page = WebPage::on_screen(size.0, size.1, address, cookies).ok_or("a website can only be opened by the app itself")?;
        let site = Site {
            page,
            address: address.to_owned(),
            size,
            part: Cell::new(0.0),
            small: RefCell::new(None),
            count: Cell::new(0),
            visit: RefCell::new(Weak::new()),
        };
        let inner = Rc::new(Inner { site: Rc::new(site), work: RefCell::new(None), outcome: RefCell::new(None) });
        *inner.site.visit.borrow_mut() = Rc::downgrade(&inner);
        let to = Rc::downgrade(&inner);
        let beat = Beat::new(move || {
            if let Some(inner) = to.upgrade() {
                inner.go_on();
            }
        });
        let visit = Self { inner, _beat: beat };
        visit.open();
        Ok(visit)
    }

    /// Open the website afresh and see what is on it. Answers [`Shown::Page`]; a new visit does it by itself.
    pub fn open(&self) {
        self.start(|site| async move {
            site.open().await?;
            site.look().await
        });
    }

    /// What the strip above the website says, and its buttons.
    pub fn strip(&self, text: &str, buttons: &[&str]) {
        self.inner.site.page.strip(text, buttons);
    }

    /// Which button was pressed, once.
    pub fn pressed(&self) -> Option<usize> {
        self.inner.site.page.pressed()
    }

    /// Seconds until the person's film starts; 0 once it runs.
    pub fn counting(&self) -> u32 {
        self.inner.site.count.get()
    }

    fn start<F: Future<Output = Outcome> + 'static>(&self, work: impl FnOnce(Rc<Site>) -> F) {
        self.inner.outcome.borrow_mut().take();
        self.inner.site.part.set(0.0);
        *self.inner.work.borrow_mut() = Some(Box::pin(work(self.inner.site.clone())));
    }

    /// See what is on the page now. Answers [`Shown::Page`].
    pub fn look(&self) {
        self.start(|site| async move { site.look().await });
    }

    /// Do one step now. Answers [`Shown::Acted`].
    pub fn act(&self, step: Step) {
        self.start(|site| async move { site.act(&step).await });
    }

    /// Give the page to the person, or take it back.
    pub fn hands(&self, theirs: bool) {
        self.inner.work.borrow_mut().take();
        self.inner.outcome.borrow_mut().take();
        let site = &self.inner.site;
        site.page.hands(theirs, &site.address);
    }

    /// Open the website afresh and film `steps`. Answers [`Shown::Film`].
    pub fn film(&self, steps: Vec<Step>, reel: Reel) {
        self.start(|site| async move {
            site.open().await?;
            site.ask("return __kit.show({scroll: 0})").await?;
            site.sleep(0.3).await;
            let hand = Hand::new(steps, reel.frames as f64 / fps(reel.rate), site.page.points());
            site.record(Some(hand), &reel).await
        });
    }

    /// Film what the person does, after counting down.
    pub fn film_hands(&self, reel: Reel) {
        self.hands(true);
        self.start(|site| async move {
            for left in (1..=3).rev() {
                site.count.set(left);
                site.sleep(1.0).await;
            }
            site.count.set(0);
            site.record(None, &reel).await
        });
    }

    /// How much is filmed, 0 to 1.
    pub fn part(&self) -> f32 {
        self.inner.site.part.get()
    }

    /// A small picture of how the film looks by now.
    pub fn small(&self) -> Option<Small> {
        self.inner.site.small.borrow().clone()
    }

    /// What came of the last piece of work, once.
    pub fn poll(&self) -> Option<Outcome> {
        if !self.inner.site.page.open_still() {
            self.inner.work.borrow_mut().take();
            return Some(Err("The website's window was closed.".into()));
        }
        self.inner.outcome.borrow_mut().take()
    }
}

impl Inner {
    fn go_on(&self) {
        // an answer that comes while the work is being moved on waits for the next beat
        let Ok(mut slot) = self.work.try_borrow_mut() else { return };
        let Some(work) = slot.as_mut() else { return };
        if let Poll::Ready(outcome) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            *slot = None;
            *self.outcome.borrow_mut() = Some(outcome);
        }
    }
}

fn fps(rate: FrameRate) -> f64 {
    rate.num as f64 / rate.den.max(1) as f64
}

/// Something the page will answer.
struct Reply<T> {
    slot: Rc<RefCell<Option<Result<T, String>>>>,
    until: Instant,
}

impl<T> Future for Reply<T> {
    type Output = Result<T, String>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        match self.slot.borrow_mut().take() {
            Some(answer) => Poll::Ready(answer),
            None if Instant::now() > self.until => Poll::Ready(Err("The website stopped answering.".into())),
            None => Poll::Pending,
        }
    }
}

struct Sleep(Instant);

impl Future for Sleep {
    type Output = ();
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
        if Instant::now() >= self.0 { Poll::Ready(()) } else { Poll::Pending }
    }
}

/// Where a thing is on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// How far the page is scrolled, and should be to show it well.
    from: f64,
    to: f64,
}

impl Place {
    fn middle(&self) -> (f64, f64) {
        (self.x + self.w.min(400.0) / 2.0, self.y + self.h / 2.0)
    }
}

impl Site {
    /// Ask through `call`, and move the work on when the answer comes.
    fn reply<T: 'static>(&self, call: impl FnOnce(Box<dyn FnOnce(Result<T, String>)>)) -> Reply<T> {
        let slot = Rc::new(RefCell::new(None));
        let (to, visit) = (slot.clone(), self.visit.borrow().clone());
        call(Box::new(move |answer| {
            *to.borrow_mut() = Some(answer);
            if let Some(visit) = visit.upgrade() {
                visit.go_on();
            }
        }));
        Reply { slot, until: Instant::now() + PATIENCE }
    }

    fn ask(&self, script: &str) -> Reply<Option<String>> {
        self.reply(|done| self.page.run_apart(&format!("{KIT}\n{script}"), done))
    }

    fn picture(&self) -> Reply<Picture> {
        self.reply(|done| self.page.picture(done))
    }

    fn sleep(&self, seconds: f64) -> Sleep {
        Sleep(Instant::now() + Duration::from_secs_f64(seconds.clamp(0.0, 60.0)))
    }

    async fn open(&self) -> Result<(), String> {
        self.page.hands(false, &self.address);
        if !self.page.open(&self.address) {
            return Err("That is not the address of a website.".into());
        }
        self.settle(20.0).await
    }

    /// Wait until the page is there and has stopped changing, but not longer than `most` seconds.
    async fn settle(&self, most: f64) -> Result<(), String> {
        let start = Instant::now();
        let mut there = false;
        self.sleep(0.25).await;
        while start.elapsed().as_secs_f64() < most {
            // while one page makes way for the next there is nobody to answer
            if let Ok(Some(answer)) = self.ask("return __kit.still()").await {
                let v: Value = serde_json::from_str(&answer).unwrap_or_default();
                let on = v["at"].as_str().is_some_and(|a| a.starts_with("http"));
                let (ready, quiet) = (v["ready"].as_str().unwrap_or_default(), v["quiet"].as_f64().unwrap_or(0.0));
                there |= on && ready != "loading";
                if on && ((ready == "complete" && quiet > 350.0) || (ready == "interactive" && quiet > 1500.0)) {
                    return Ok(());
                }
                if !on && !self.page.loading() {
                    break;
                }
            }
            self.sleep(0.1).await;
        }
        if there { Ok(()) } else { Err("The website could not be opened. Check its address and the internet connection.".into()) }
    }

    async fn look(&self) -> Outcome {
        self.settle(8.0).await?;
        self.ask("return __kit.clear()").await?;
        let sight = self.ask("return __kit.sight()").await?.unwrap_or_default();
        let picture = self.picture().await?;
        let seen = small(0, &picture, LOOK);
        *self.small.borrow_mut() = Some(small(0, &picture, SMALL));
        Ok(Shown::Page(sight, seen))
    }

    /// Where a thing is; none when it is not there or the app must not use it.
    async fn aim(&self, find: &Find) -> Option<Place> {
        let answer = self.ask(&format!("return __kit.aim({})", find.json())).await.ok()??;
        let v: Value = serde_json::from_str(&answer).ok()?;
        let n = |key: &str| v[key].as_f64();
        (v["shut"].as_str() == Some("")).then_some(())?;
        Some(Place { x: n("x")?, y: n("y")?, w: n("w")?, h: n("h")?, from: n("from")?, to: n("to")? })
    }

    /// Whether the page did it.
    async fn tell(&self, call: &str, find: &Find, more: &str) -> bool {
        self.ask(&format!("return __kit.{call}({}{more})", find.json())).await.is_ok_and(|a| a.as_deref() == Some("1"))
    }

    async fn act(&self, step: &Step) -> Outcome {
        let Some(place) = self.aim(&step.find).await else { return Ok(Shown::Acted(false)) };
        self.ask(&format!("return __kit.show({{scroll: {}}})", place.to)).await?;
        let done = match &step.what {
            Do::Scroll => true,
            Do::Press => self.tell("press", &step.find, "").await,
            Do::Type { text, enter } => {
                let typed = self.tell("type", &step.find, &format!(", {}", json!(text))).await;
                typed && (!enter || self.tell("enter", &step.find, "").await)
            }
        };
        self.settle(10.0).await?;
        Ok(Shown::Acted(done))
    }

    /// Film for as long as `reel` is: `hand` does the steps, or the person does.
    async fn record(&self, mut hand: Option<Hand>, reel: &Reel) -> Outcome {
        let rate = fps(reel.rate);
        let film = FilmWriter::new(&reel.path, self.size.0 as u32, self.size.1 as u32, reel.rate).map_err(|e| format!("The film could not be saved: {e}"))?;
        let (waiting, written): (Arc<AtomicUsize>, Written) = Default::default();
        let to = writer(film, &waiting, &written)?;
        let failed = || written.lock().unwrap_or_else(PoisonError::into_inner).take();
        let mut clock = Clock::new();
        let (mut sent, mut kept, mut loading) = (0_u64, 0_u64, Loading::No);
        while sent < reel.frames {
            let t = clock.now();
            let due = ((t * rate).floor() as u64 + 1).min(reel.frames).saturating_sub(sent);
            if due == 0 {
                self.sleep(sent as f64 / rate - t).await;
                continue;
            }
            let mut moment = match &mut hand {
                Some(hand) => hand.at(t, self).await,
                None => json!({"hand": true}),
            };
            moment["t"] = json!(t);
            let shown = self.ask(&format!("{} return __kit.show({moment})", if hand.is_none() { "__kit.follow();" } else { "" })).await;
            // between two pages there may be nothing to show the pointer on: the picture is taken all the same
            if shown.is_err() && !self.page.loading() {
                self.sleep(0.02).await;
            }
            let picture = self.picture().await?;
            if sent == 0 || sent >= kept + SMALL_EVERY {
                kept = sent;
                *self.small.borrow_mut() = Some(small(sent, &picture, SMALL));
            }
            waiting.fetch_add(1, Ordering::Relaxed);
            let _ = to.send(Sent::Picture(picture, due));
            sent += due;
            self.part.set(sent as f32 / reel.frames.max(1) as f32);
            loading = loading.next(self.page.loading(), t);
            if loading == Loading::Long || waiting.load(Ordering::Relaxed) >= MOST_WAITING {
                clock.stop();
                if loading == Loading::Long {
                    self.settle(8.0).await?;
                    loading = Loading::Seen;
                }
                while waiting.load(Ordering::Relaxed) >= MOST_WAITING {
                    if let Some(Err(e)) = failed() {
                        return Err(format!("The film could not be saved: {e}"));
                    }
                    self.sleep(0.01).await;
                }
                clock.go();
            }
        }
        let _ = to.send(Sent::End);
        let path = loop {
            if let Some(written) = failed() {
                break written.map_err(|e| format!("The film could not be saved: {e}"))?;
            }
            self.sleep(0.03).await;
        };
        Ok(Shown::Film(path, hand.map_or(0, |h| h.missing())))
    }
}

/// The film's clock, which can stand still.
struct Clock {
    since: Option<Instant>,
    before: f64,
}

impl Clock {
    fn new() -> Self {
        Self { since: Some(Instant::now()), before: 0.0 }
    }
    fn now(&self) -> f64 {
        self.before + self.since.map_or(0.0, |s| s.elapsed().as_secs_f64())
    }
    fn stop(&mut self) {
        self.before = self.now();
        self.since = None;
    }
    fn go(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }
}

/// Whether a new page is on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Loading {
    No,
    Since(f64),
    /// Long enough to be cut out of the film.
    Long,
    /// It was waited for once; what still loads is shown.
    Seen,
}

impl Loading {
    fn next(self, now: bool, t: f64) -> Self {
        match self {
            _ if !now => Self::No,
            Self::No => Self::Since(t),
            Self::Since(s) if t - s > 0.35 => Self::Long,
            same => same,
        }
    }
}

fn ease(p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// For the next step's time, or for its thing to appear, since when.
    Wait(Option<f64>),
    Scroll(Place, f64),
    /// The page is where it should be: see where the thing is now.
    Arrive,
    Move(Place, (f64, f64), f64),
    Ring(Place, f64),
    Type(usize, f64),
    Rest(f64),
}

/// The pointer that does the steps in a film.
struct Hand {
    steps: Vec<Step>,
    /// When each step begins.
    starts: Vec<f64>,
    n: usize,
    phase: Phase,
    at: (f64, f64),
    /// Whether there is anything to point at.
    shown: bool,
    missed: usize,
}

/// When each step begins: soon enough to be done at its time, after the one before, and early
/// enough that the rest still fit in `total` seconds.
fn starts(steps: &[Step], total: f64) -> Vec<f64> {
    let need = |s: &Step| match &s.what {
        _ if s.notice => 0.0,
        Do::Scroll => SCROLL + REST,
        Do::Press => SCROLL + MOVE + RING + REST,
        Do::Type { text, .. } => SCROLL + MOVE + RING + REST + 0.25 + text.chars().count() as f64 * LETTER,
    };
    let mut latest = total - LAST;
    let mut out: Vec<f64> = steps
        .iter()
        .rev()
        .map(|s| {
            latest -= need(s);
            (s.at - if s.what == Do::Scroll { 0.2 } else { MOVE + RING }).min(latest)
        })
        .collect();
    out.reverse();
    let mut after = 0.0_f64;
    for (start, s) in out.iter_mut().zip(steps) {
        *start = start.max(after);
        after = *start + need(s);
    }
    out
}

impl Hand {
    fn new(steps: Vec<Step>, total: f64, page: (f64, f64)) -> Self {
        let shown = steps.iter().any(|s| s.what != Do::Scroll);
        Self { starts: starts(&steps, total), steps, n: 0, phase: Phase::Wait(None), at: (page.0 * 0.62, page.1 * 0.72), shown, missed: 0 }
    }

    /// Steps that could not be done, or that the film was over before.
    fn missing(&self) -> usize {
        let under_way = usize::from(matches!(self.phase, Phase::Rest(_)));
        self.missed + self.steps.len().saturating_sub(self.n + under_way)
    }

    fn next(&mut self) {
        self.n += 1;
        self.phase = Phase::Wait(None);
    }

    fn pointer(&self, down: bool) -> Value {
        if self.shown { json!({"x": self.at.0, "y": self.at.1, "down": down}) } else { json!({"hand": true}) }
    }

    /// Move on to `t` seconds, and say what to show.
    async fn at(&mut self, t: f64, site: &Site) -> Value {
        let mut show = self.pointer(false);
        let Some(step) = self.steps.get(self.n).cloned() else { return show };
        match self.phase {
            Phase::Wait(since) => {
                if self.starts.get(self.n).is_some_and(|s| t < *s) {
                    return show;
                }
                match site.aim(&step.find).await {
                    Some(place) if (place.to - place.from).abs() > 2.0 => self.phase = Phase::Scroll(place, t),
                    Some(_) => self.phase = Phase::Arrive,
                    None if step.notice => self.next(),
                    None if since.is_some_and(|s| t - s > 3.0) => {
                        self.missed += 1;
                        self.next();
                    }
                    None => self.phase = Phase::Wait(since.or(Some(t))),
                }
            }
            Phase::Scroll(place, since) => {
                let p = (t - since) / SCROLL;
                show["scroll"] = json!(place.from + (place.to - place.from) * ease(p));
                if p >= 1.0 {
                    self.phase = if step.what == Do::Scroll { Phase::Rest(t + REST) } else { Phase::Arrive };
                }
            }
            Phase::Arrive => {
                let mut place = site.aim(&step.find).await;
                let page = site.page.points();
                if place.is_some_and(|p| p.y + p.h < 0.0 || p.y > page.1 || p.x > page.0) {
                    site.tell("bring", &step.find, "").await;
                    place = site.aim(&step.find).await;
                }
                self.phase = match place {
                    _ if step.what == Do::Scroll => Phase::Rest(t + REST),
                    Some(place) => Phase::Move(place, self.at, t),
                    None => Phase::Wait(Some(t)),
                };
            }
            Phase::Move(place, from, since) => {
                let (p, to) = (ease((t - since) / MOVE), place.middle());
                self.at = (from.0 + (to.0 - from.0) * p, from.1 + (to.1 - from.1) * p);
                show = self.pointer(false);
                if p >= 1.0 {
                    self.phase = Phase::Ring(place, t);
                }
            }
            Phase::Ring(place, since) => {
                let p = (t - since) / RING;
                show = self.pointer(p > 0.6);
                show["ring"] = json!({"x": place.x, "y": place.y, "w": place.w, "h": place.h, "strength": ease(p * 2.0)});
                if p >= 1.0 {
                    let done = site.tell("press", &step.find, "").await;
                    self.missed += usize::from(!done);
                    self.phase = if done && matches!(step.what, Do::Type { .. }) { Phase::Type(0, t) } else { Phase::Rest(t + REST) };
                }
            }
            Phase::Type(typed, since) => {
                let Do::Type { text, enter } = &step.what else { return show };
                let all = text.chars().count();
                let now = (((t - since) / LETTER) as usize + 1).min(all);
                if now > typed {
                    let part: String = text.chars().take(now).collect();
                    site.tell("type", &step.find, &format!(", {}", json!(part))).await;
                }
                self.phase = Phase::Type(now, since);
                if now == all && t - since > all as f64 * LETTER + 0.25 {
                    if *enter {
                        site.tell("enter", &step.find, "").await;
                    }
                    self.phase = Phase::Rest(t + REST);
                }
            }
            Phase::Rest(until) => {
                if t >= until {
                    self.next();
                }
            }
        }
        show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(at: f64) -> Step {
        Step { what: Do::Press, find: Find::default(), at, notice: false }
    }

    #[test]
    fn steps_begin_in_time_and_leave_room_for_the_rest() {
        let s = starts(&[press(3.0), press(3.2), press(30.0)], 10.0);
        let step = SCROLL + MOVE + RING + REST;
        assert!((s[0] - 2.05).abs() < 1e-9, "{s:?}");
        assert!(s[1] >= s[0] + step - 1e-9 && s[2] >= s[1] + step - 1e-9, "{s:?}");
        assert!(s[2] + step + LAST <= 10.0 + 1e-9, "{s:?}");
        // more than fit still come one after another
        let s = starts(&[press(0.0), press(0.0), press(0.0)], 2.0);
        assert_eq!(s, [0.0, step, 2.0 * step]);
    }

    #[test]
    fn a_page_that_loads_is_cut_out_once() {
        let mut l = Loading::No.next(true, 1.0);
        assert_eq!(l, Loading::Since(1.0));
        l = l.next(true, 1.2);
        assert_eq!(l, Loading::Since(1.0));
        assert_eq!(l.next(true, 1.4), Loading::Long);
        assert_eq!(Loading::Seen.next(true, 9.0), Loading::Seen);
        assert_eq!(Loading::Seen.next(false, 9.0), Loading::No);
    }
}
