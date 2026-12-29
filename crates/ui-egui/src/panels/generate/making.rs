//! What is being made and what came of it: one card each, in the chat and on the Maps page.
//!
//! A finished file goes on the timeline by itself, except while the Assistant's suggestions are
//! open: those are about the film as it was, so it waits until they were applied or unticked.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use egui::{RichText, vec2};
use filmcraft_assistant::{Making as Wished, Range, Wish};
use filmcraft_engine::clip_generate::{self, Fit};
use filmcraft_generate::{Https, Request, Secret, Sharpness, Ticket};
use filmcraft_project::{ClipId, ItemId};
use filmcraft_time::Tick;
use serde_json::json;

use super::{Action, Cx, GenerateUi, Job, Kind, Order, Running, begin, button, card, clock, fill, folder, icon, main_button, net, note};
use crate::FilmcraftApp;
use crate::theme::Tokens;

/// Where a result goes in a sequence.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    /// On tracks of its own; `to_end` cuts it off where the film ends.
    At {
        time: Tick,
        to_end: bool,
        db: f64,
    },
    With(ClipId, Fit),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    sequence: u64,
    spot: Spot,
}

/// What puts the same request back in the form.
#[derive(Clone, Debug)]
struct Again {
    job: Job,
    words: String,
    seconds: f64,
    sharpness: Sharpness,
    from_frame: bool,
}

/// A finished file and where it went.
#[derive(Clone, Debug, Default)]
struct Landed {
    good: bool,
    text: String,
    /// Where the files are, shown on hover.
    kept: String,
    items: Vec<ItemId>,
    clips: Vec<ClipId>,
    take: usize,
    to_end: bool,
}

#[derive(Clone, Debug)]
enum State {
    Going(Arc<Running<Vec<PathBuf>>>),
    /// Finished, and not on the timeline yet.
    Ready(Vec<PathBuf>),
    Landed(Landed),
    Failed(String),
}

/// One thing being made.
#[derive(Clone, Debug)]
pub struct Making {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    /// The project it was asked for in.
    project: Arc<()>,
    place: Option<Place>,
    /// The Assistant's answer that offered it.
    answer: Option<u64>,
    again: Option<Again>,
    state: State,
}

impl Making {
    pub fn going(&self) -> bool {
        matches!(self.state, State::Going(_))
    }
    /// Finished one way or the other, with nothing left to happen by itself.
    pub fn over(&self) -> bool {
        matches!(self.state, State::Landed(_) | State::Failed(_))
    }
    /// The clips it is on the timeline as.
    pub fn clips(&self) -> &[ClipId] {
        if let State::Landed(l) = &self.state { &l.clips } else { &[] }
    }
}

/// The time of something once `cuts` were taken out of the film.
pub(in crate::panels) fn after_cuts(at: f64, cuts: &[Range]) -> f64 {
    cuts.iter().filter(|c| c.from < at).fold(at, |t, c| t - (c.to.min(at) - c.from)).max(0.0)
}

/// The film was cut by an answer: what that answer offered moves with it.
pub(in crate::panels) fn moved(d: &mut GenerateUi, answer: u64, cuts: &[Range]) {
    for m in d.makings.iter_mut().filter(|m| m.answer == Some(answer) && !m.over()) {
        if let Some(Place { spot: Spot::At { time, .. }, .. }) = &mut m.place {
            *time = Tick::from_seconds_f64(after_cuts(time.seconds(), cuts));
        }
    }
}

/// The kind of form that makes what Claude offered.
pub(in crate::panels) fn kind_of(wish: Wished) -> Kind {
    match wish {
        Wished::Shot => Kind::Video,
        Wished::Music => Kind::Music,
        Wished::Sound => Kind::Sound,
        Wished::Voice => Kind::Voice,
    }
}

/// The request for something Claude offered.
pub(in crate::panels) fn wished(d: &GenerateUi, wish: &Wish, film: &super::Film) -> Request {
    let words = wish.words.clone();
    match wish.kind {
        Wished::Shot => Request::Video { prompt: words, picture: None, long: wish.seconds > 7.0, shape: film.shape },
        Wished::Music => Request::Music { style: words, title: wish.title.clone(), seconds: wish.seconds.clamp(10.0, 360.0) as u32 },
        Wished::Sound => Request::Sound { text: words, seconds: Some(wish.seconds as f32) },
        Wished::Voice => Request::Voice { text: words, voice: d.voice_id.clone() },
    }
}

fn start(app: &mut FilmcraftApp, running: Arc<Running<Vec<PathBuf>>>, making: impl FnOnce(u64, Arc<()>, State) -> Making) {
    let project = app.session.project_instance.clone();
    let id = app.ui.generate.next();
    app.ui.generate.reveal = Some(id);
    app.ui.generate.makings.push(making(id, project, State::Going(running)));
}

fn send(app: &FilmcraftApp, ctx: &egui::Context, order: Order, key: Secret) -> Result<Arc<Running<Vec<PathBuf>>>, String> {
    let net = net(app);
    let Order { mut request, film } = order;
    begin(ctx, move |control| {
        if let Some(film) = film {
            fill(&mut request, film, control)?;
        }
        filmcraft_generate::run(&*net.to, &request, &key, &net.folder, control)
    })
}

/// The start of what was asked for, as the name of its card.
fn named(words: &str, kind: Kind) -> String {
    let words = words.trim();
    if words.is_empty() {
        return kind.label().to_owned();
    }
    let short: String = words.chars().take(60).collect();
    if short.len() < words.len() { format!("{}…", short.trim_end()) } else { short }
}

/// Send what the open form asks for.
pub(super) fn from_form(app: &mut FilmcraftApp, ctx: &egui::Context, order: Order, key: Secret) -> Result<(), String> {
    let d = &app.ui.generate;
    let (kind, job) = (d.kind, d.job);
    let (words, seconds) = match kind {
        Kind::Music => (d.music.clone(), f64::from(d.music_seconds)),
        Kind::Sound => (d.sound.clone(), f64::from(d.sound_seconds)),
        Kind::Voice => (d.voice.clone(), 0.0),
        Kind::Clip => (d.clip[job as usize].clone(), if d.long { 10.0 } else { 5.0 }),
        Kind::Video | Kind::Map => (d.video.clone(), if d.long { 10.0 } else { 5.0 }),
    };
    let title = match kind {
        Kind::Music if !d.title.trim().is_empty() => d.title.trim().to_owned(),
        Kind::Clip if words.trim().is_empty() => job.label().to_owned(),
        _ => named(&words, kind),
    };
    let again = Again { job, words, seconds, sharpness: d.sharpness, from_frame: d.from_frame };
    let place = if kind == Kind::Clip {
        let clip = clip_generate::selected(&app.session).map(|i| i.id);
        app.session.state.active_sequence.zip(clip).map(|(s, c)| Place { sequence: s.0, spot: Spot::With(c, job.fit()) })
    } else {
        at_playhead(app)
    };
    let running = send(app, ctx, order, key)?;
    start(app, running, |id, project, state| Making { id, kind, title, project, place, answer: None, again: Some(again), state });
    Ok(())
}

/// Send something Claude offered in answer number `answer`.
pub(in crate::panels) fn from_wish(app: &mut FilmcraftApp, ctx: &egui::Context, wish: &Wish, answer: u64, key: Secret) -> Result<(), String> {
    let request = wished(&app.ui.generate, wish, &super::Film::of(app));
    let kind = kind_of(wish.kind);
    let time = app.session.sequence_rate().snap_nearest(Tick::from_seconds_f64(wish.at));
    let spot = Spot::At { time, to_end: kind == Kind::Music, db: wish.db };
    let place = app.session.state.active_sequence.map(|s| Place { sequence: s.0, spot });
    let again = Again { job: Job::Extend, words: wish.words.clone(), seconds: wish.seconds, sharpness: Sharpness::default(), from_frame: false };
    let running = send(app, ctx, Order { request, film: None }, key)?;
    let title = wish.title.clone();
    start(app, running, |id, project, state| Making { id, kind, title, project, place, answer: Some(answer), again: Some(again), state });
    Ok(())
}

/// Draw a flight on this computer.
pub(super) fn fly(app: &mut FilmcraftApp, ctx: &egui::Context, film: filmcraft_map::Film) -> Result<(), String> {
    let title = if film.title.is_empty() { Kind::Map.label().to_owned() } else { film.title.clone() };
    let place = at_playhead(app);
    let running = begin(ctx, move |control| filmcraft_map::film(&Https::default(), &film, &folder(), control).map(|f| vec![f]))?;
    start(app, running, |id, project, state| Making { id, kind: Kind::Map, title, project, place, answer: None, again: None, state });
    Ok(())
}

/// Fetch the files of a request that was accepted earlier.
pub(super) fn fetch(app: &mut FilmcraftApp, ctx: &egui::Context, ticket: Ticket, key: Secret) -> Result<(), String> {
    let net = net(app);
    let title = ticket.name.clone();
    let kind = match ticket.provider {
        filmcraft_generate::Provider::Fal => Kind::Video,
        filmcraft_generate::Provider::Kie => Kind::Music,
        filmcraft_generate::Provider::ElevenLabs => Kind::Sound,
    };
    let running = begin(ctx, move |control| filmcraft_generate::resume(&*net.to, &ticket, &key, &net.folder, control))?;
    start(app, running, |id, project, state| Making { id, kind, title, project, place: None, answer: None, again: None, state });
    Ok(())
}

/// Where something asked for now goes, unless the user wants it off the timeline.
fn at_playhead(app: &FilmcraftApp) -> Option<Place> {
    let sequence = app.ui.generate.place.then_some(app.session.state.active_sequence).flatten()?;
    Some(Place { sequence: sequence.0, spot: Spot::At { time: app.session.playhead(), to_end: false, db: 0.0 } })
}

/// Take in what the background threads finished. Runs every frame, whichever page is on show.
pub(crate) fn poll(app: &mut FilmcraftApp) {
    if let Some(list) = app.ui.generate.listing.as_ref().and_then(|l| l.take()) {
        let d = &mut app.ui.generate;
        d.listing = None;
        match list {
            Ok(voices) if voices.is_empty() => d.message = Some((false, tl!("There are no voices in your ElevenLabs account.").to_owned())),
            Ok(voices) => d.voices = voices,
            Err(e) => d.message = Some((false, e)),
        }
    }
    let d = &mut app.ui.generate;
    let mut finished = false;
    for m in &mut d.makings {
        let State::Going(running) = &m.state else { continue };
        let Some(outcome) = running.take() else { continue };
        finished = true;
        m.state = outcome.map_or_else(State::Failed, State::Ready);
    }
    if finished {
        d.waiting = None;
    }
    if app.ui.generate.makings.iter().any(|m| matches!(m.state, State::Ready(_))) && !crate::panels::assistant::holds(app) {
        let ready: Vec<u64> = app.ui.generate.makings.iter().filter(|m| matches!(m.state, State::Ready(_))).map(|m| m.id).collect();
        for id in ready {
            land(app, id);
        }
    }
}

/// Import a finished making and put it where it was made for.
fn land(app: &mut FilmcraftApp, id: u64) {
    let Some(m) = app.ui.generate.makings.iter().find(|m| m.id == id).cloned() else { return };
    let State::Ready(files) = &m.state else { return };
    let landed = take_in(app, files, &m);
    if let Some(m) = app.ui.generate.makings.iter_mut().find(|m| m.id == id) {
        m.state = State::Landed(landed);
    }
}

fn take_in(app: &mut FilmcraftApp, files: &[PathBuf], m: &Making) -> Landed {
    let names = files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ");
    let kept = files.first().and_then(|p| p.parent()).unwrap_or(std::path::Path::new(""));
    let kept = tlf!("Saved in {folder}: {names}.", folder = kept.display(), names = names);
    let says = |good: bool, text: &str| Landed { good, text: text.to_owned(), kept: kept.clone(), ..Landed::default() };
    // not in the project, so the card has to say where to find it
    let outside = |good: bool, text: &str| says(good, &format!("{kept} {text}"));
    if !Arc::ptr_eq(&m.project, &app.session.project_instance) {
        return outside(true, tl!("The project it was made for is not open."));
    }
    let paths: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let items: Vec<ItemId> = match app.session.execute("file.import", json!({"paths": paths, "imageSequence": false})) {
        Ok(r) => r["items"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_u64).map(ItemId).collect(),
        Err(e) => return outside(false, &format!("It could not be imported: {e}")),
    };
    let Some(&first) = items.first() else { return outside(false, tl!("It could not be imported.")) };
    let Some(place) = m.place else { return Landed { items, ..says(true, tl!("It is in the Project panel.")) } };
    if app.session.state.active_sequence.map(|s| s.0) != Some(place.sequence) {
        return Landed { items, ..says(true, tl!("It is in the Project panel; the film it was made for is not open.")) };
    }
    let (placed, to_end) = match place.spot {
        Spot::At { time, to_end, db } => (clip_generate::add(&mut app.session, first, time, to_end, db).map(|c| (c, false)), to_end),
        Spot::With(clip, fit) => (clip_generate::land(&mut app.session, first, clip, fit).map(|(c, above)| (vec![c], above)), false),
    };
    match placed {
        Ok((clips, above)) => {
            let text = if above {
                tl!("Another clip follows directly, so the new part is on a track above it: move that clip along, or trim one of them.")
            } else {
                ""
            };
            let start = app.session.active_sequence().and_then(|q| q.all_tracks().flat_map(|t| &t.items).find(|i| clips.contains(&i.id)).map(|i| i.start));
            let added = start.map_or_else(String::new, |s| tlf!("Added at {time}.", time = clock(s.seconds())));
            Landed { items, clips, to_end, ..says(true, format!("{added} {text}").trim()) }
        }
        Err(e) => Landed { items, ..says(false, &format!("It is in the Project panel, but could not be put on the timeline: {e}")) },
    }
}

/// A small picture of each finished shot, by the number of its card.
pub(in crate::panels) type Faces = Vec<(u64, egui::TextureId, egui::Vec2)>;

pub(in crate::panels) fn faces(app: &mut FilmcraftApp, ctx: &egui::Context) -> Faces {
    let shots: Vec<(u64, ItemId)> = app
        .ui
        .generate
        .makings
        .iter()
        .filter_map(|m| if let State::Landed(l) = &m.state { l.items.get(l.take).map(|i| (m.id, *i)) } else { None })
        .filter(|(_, i)| app.session.project.source_streams(*i).0)
        .collect();
    shots.into_iter().filter_map(|(id, item)| app.thumbnail(ctx, item, Tick::from_seconds_f64(1.0), 480).map(|(t, size)| (id, t, size))).collect()
}

/// A card for each making that `which` picks. `held`: finished ones wait for the suggestions.
pub(in crate::panels) fn cards(d: &mut GenerateUi, faces: &Faces, held: bool, which: impl Fn(&Making) -> bool, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let reveal = d.reveal;
    let mut shown = false;
    for m in d.makings.iter().filter(|m| which(m)) {
        ui.add_space(10.0);
        let top = ui.cursor().min;
        let t = &cx.t.clone();
        card(ui, t, |ui| {
            ui.horizontal(|ui| {
                icon(ui, t, m.kind.icon());
                ui.add(egui::Label::new(RichText::new(&m.title).font(Tokens::semibold(13.5)).color(t.text)).truncate());
            });
            ui.add_space(4.0);
            one(m, faces, held, ui, cx);
        });
        if reveal == Some(m.id) {
            ui.scroll_to_rect(egui::Rect::from_min_max(top, egui::pos2(top.x + 1.0, ui.cursor().min.y)), None);
            shown = true;
        }
    }
    if shown {
        d.reveal = None;
    }
}

fn one(m: &Making, faces: &Faces, held: bool, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let id = m.id;
    match &m.state {
        State::Going(running) => {
            ui.horizontal(|ui| {
                ui.spinner();
                let stage = running.control.stage();
                ui.label(if stage.is_empty() { tl!("Starting").to_owned() } else { stage });
            });
            note(ui, t, tl!("You can go on editing."));
            ui.add_space(6.0);
            let r = button(ui, t, tl!("Stop waiting"), true);
            cx.on(ui, &format!("stop.{id}"), &r, "Stop waiting", || Action::Stop(id));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        State::Ready(_) => {
            note(ui, t, tl!("Ready. It goes on the timeline once you have applied the Assistant's suggestions or unticked them all."));
            if held {
                ui.add_space(6.0);
                let r = button(ui, t, tl!("Put it in now"), true).on_hover_text(tl!("The suggestions can no longer be applied after that."));
                cx.on(ui, &format!("now.{id}"), &r, "Put it in now", || Action::Now(id));
            }
        }
        State::Failed(why) => {
            ui.label(RichText::new(why).size(12.5).color(t.text));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if m.again.is_some() {
                    let r = button(ui, t, tl!("Try again"), true);
                    cx.on(ui, &format!("again.{id}"), &r, "Try again", || Action::Again(id));
                }
                dismiss(id, ui, cx);
            });
        }
        State::Landed(l) => landed(m, l, faces, ui, cx),
    }
}

fn dismiss(id: u64, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let r = button(ui, &cx.t.clone(), tl!("Close"), true).on_hover_text(tl!("Puts this card away. The file stays."));
    cx.on(ui, &format!("dismiss.{id}"), &r, "Close", || Action::Dismiss(id));
}

fn landed(m: &Making, l: &Landed, faces: &Faces, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let id = m.id;
    if let Some((_, face, size)) = faces.iter().find(|f| f.0 == id) {
        let w = ui.available_width();
        let h = (w * size.y / size.x.max(1.0)).min(180.0);
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
        // the whole width, or the whole height of a tall film
        let shown = egui::Rect::from_center_size(r.center(), vec2((h * size.x / size.y.max(1.0)).min(w), h));
        egui::Image::new((*face, shown.size())).corner_radius(5.0).paint_at(ui, shown);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &m.title));
        ui.add_space(4.0);
    }
    let ink = if l.good { t.text_dim } else { t.text };
    ui.label(RichText::new(&l.text).size(12.5).color(ink)).on_hover_text(&l.kept);
    if l.items.len() > 1 {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for n in 0..l.items.len() {
                let name = tlf!("Take {n}", n = n + 1);
                let r = if l.take == n { main_button(ui, t, &name, !l.clips.is_empty()) } else { button(ui, t, &name, !l.clips.is_empty()) };
                cx.on(ui, &format!("take.{id}.{n}"), &r, &name, || Action::Take(id, n));
            }
        });
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if !l.clips.is_empty() {
            let r = button(ui, t, tl!("Play"), true);
            cx.on(ui, &format!("play.{id}"), &r, "Play", || Action::Play(id));
        }
        if m.again.is_some() {
            let r = button(ui, t, tl!("Make another"), true).on_hover_text(tl!("Opens the form with the same words. You see the cost first."));
            cx.on(ui, &format!("again.{id}"), &r, "Make another", || Action::Again(id));
        }
        if l.clips.is_empty() {
            dismiss(id, ui, cx);
        } else {
            let r = button(ui, t, tl!("Remove"), true).on_hover_text(tl!("Takes it off the timeline. The file stays in the project."));
            cx.on(ui, &format!("remove.{id}"), &r, "Remove", || Action::Remove(id));
        }
    });
}

/// What the buttons on a card do.
pub(super) fn act(app: &mut FilmcraftApp, action: &Action) {
    let (Action::Stop(id) | Action::Now(id) | Action::Play(id) | Action::Take(id, _) | Action::Again(id) | Action::Remove(id) | Action::Dismiss(id)) = *action
    else {
        return;
    };
    let Some(m) = app.ui.generate.makings.iter().find(|m| m.id == id).cloned() else { return };
    match action {
        Action::Stop(_) => {
            if let State::Going(running) = &m.state {
                running.control.stop();
            }
        }
        Action::Now(_) => land(app, id),
        Action::Play(_) => {
            let start = app.session.active_sequence().and_then(|q| q.all_tracks().flat_map(|t| &t.items).find(|i| m.clips().contains(&i.id)).map(|i| i.start));
            match start {
                Some(start) => {
                    app.stop();
                    app.session.set_playhead(start);
                    app.play(1.0);
                }
                None => gone(app, id),
            }
        }
        Action::Take(_, n) => {
            let State::Landed(l) = &m.state else { return };
            let Some(&item) = l.items.get(*n) else { return };
            let swapped = clip_generate::swap(&mut app.session, &l.clips, item, l.to_end);
            if let Some(Making { state: State::Landed(l), .. }) = app.ui.generate.makings.iter_mut().find(|m| m.id == id) {
                match swapped {
                    Ok(()) => l.take = *n,
                    Err(e) => (l.good, l.text) = (false, format!("The take could not be changed: {e}.")),
                }
            }
        }
        Action::Again(_) => {
            if let Some(again) = m.again {
                put_back(&mut app.ui.generate, m.kind, again);
            }
        }
        Action::Remove(_) => {
            let clips: Vec<u64> = m.clips().iter().map(|c| c.0).collect();
            match app.session.execute("edit.clear", json!({"clips": clips})) {
                Ok(_) => app.ui.generate.makings.retain(|m| m.id != id),
                Err(_) => gone(app, id),
            }
        }
        _ => app.ui.generate.makings.retain(|m| m.id != id),
    }
}

/// The user took it off the timeline another way.
fn gone(app: &mut FilmcraftApp, id: u64) {
    if let Some(Making { state: State::Landed(l), .. }) = app.ui.generate.makings.iter_mut().find(|m| m.id == id) {
        l.clips.clear();
        l.text = tl!("It is no longer on the timeline. The file is in the Project panel.").to_owned();
    }
}

/// Open the form with what was asked for before.
fn put_back(d: &mut GenerateUi, kind: Kind, again: Again) {
    match kind {
        Kind::Video | Kind::Map => d.video = again.words,
        Kind::Music => (d.music, d.music_seconds) = (again.words, again.seconds.clamp(10.0, 360.0) as u32),
        Kind::Sound => (d.sound, d.sound_seconds) = (again.words, again.seconds as f32),
        Kind::Voice => d.voice = again.words,
        Kind::Clip => {
            d.job = again.job;
            d.clip[again.job as usize] = again.words;
            d.sharpness = again.sharpness;
        }
    }
    if matches!(kind, Kind::Video | Kind::Clip) {
        d.long = again.seconds > 7.0;
    }
    if kind == Kind::Video {
        d.from_frame = again.from_frame;
    }
    d.open_form(kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_moves_with_the_cuts_before_it() {
        let cuts = [Range { from: 2.0, to: 4.0 }, Range { from: 10.0, to: 11.0 }];
        for (at, want) in [(0.0, 0.0), (2.0, 2.0), (3.0, 2.0), (4.0, 2.0), (8.0, 6.0), (20.0, 17.0)] {
            assert!((after_cuts(at, &cuts) - want).abs() < 1e-9, "{at}");
        }
    }
}
