//! Generate panel (Gradespace Video): make a shot, bring the Program frame to life, or make music,
//! sound effects and a voice, with the user's own fal, kie.ai and ElevenLabs accounts.
//!
//! Every request costs the user money, so the first click only shows what would be sent, where it
//! goes and what it costs; a second one sends it. Finished files are kept in the Generated folder,
//! imported, and put on tracks of their own at the playhead the request was made from.
//!
//! The Clip tab works on the picture clip selected in the timeline: go on where it ends, lay smoke or
//! rain over it, make sound that follows it, or change it. Nothing in the film is replaced; see
//! `filmcraft_engine::clip_generate`. The timeline's clip menu opens it under Generate.
//!
//! The Map tab is the exception: a flight to an address is drawn on this computer from open map data,
//! costs nothing and needs no key.
//!
//! Automation ids: `generate.tab.<video|clip|map|music|sound|voice>`, `generate.text`, `generate.title`,
//! `generate.source.<frame|words>`, `generate.length`, `generate.filmLength`, `generate.place`,
//! `generate.job.<extend|effect|sound|change>`, `generate.effect.<id>`, `generate.sharpness.<720p|1080p>`,
//! `generate.loadVoices`, `generate.voice`, `generate.make`, `generate.send`, `generate.back`,
//! `generate.stop`, `generate.map.search`, `generate.map.find`, `generate.map.found.<n>`,
//! `generate.map.title`, `generate.map.from.<world|country|city>`, `generate.map.look.<night|paper|clear>`,
//! `generate.map.length`, `generate.map.make`, `generate.fetch.<n>`, `generate.keys`, `generate.key.<service>`,
//! `generate.key.<service>.save`, `generate.key.<service>.remove`, `generate.key.<service>.get`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use egui::{Rect, pos2};
use filmcraft_engine::clip_generate::{self, ClipFilm, Fit, Limits};
use filmcraft_generate::{Clip, Control, Https, MAX_SOUND_CLIP, Overlay, Picture, Price, Provider, Request, Secret, Shape, Sharpness, Ticket, Voice, keys};
use filmcraft_map::place::Place;
use filmcraft_project::{ClipId, ItemId};
use filmcraft_time::{FrameRate, Tick};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::FilmcraftApp;
use crate::theme::Tokens;

const PAD: f32 = 14.0;
/// The longer side of a picture that is sent.
const PICTURE_SIDE: u32 = 1920;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Video,
    Clip,
    Map,
    Music,
    Sound,
    Voice,
}

impl Kind {
    const ALL: [Kind; 6] = [Kind::Video, Kind::Clip, Kind::Map, Kind::Music, Kind::Sound, Kind::Voice];

    fn id(self) -> &'static str {
        match self {
            Kind::Video => "video",
            Kind::Clip => "clip",
            Kind::Map => "map",
            Kind::Music => "music",
            Kind::Sound => "sound",
            Kind::Voice => "voice",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Video => tl!("Video"),
            Kind::Clip => tl!("Clip"),
            Kind::Map => tl!("Map"),
            Kind::Music => tl!("Music"),
            Kind::Sound => tl!("Sound"),
            Kind::Voice => tl!("Voice"),
        }
    }
    /// The paid service behind it; none for the map.
    fn provider(self) -> Option<Provider> {
        match self {
            Kind::Video | Kind::Clip => Some(Provider::Fal),
            Kind::Map => None,
            Kind::Music => Some(Provider::Kie),
            Kind::Sound | Kind::Voice => Some(Provider::ElevenLabs),
        }
    }
}

/// What the Clip tab does with the selected clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    #[default]
    Extend,
    Effect,
    Sound,
    Change,
}

impl Job {
    pub const ALL: [Job; 4] = [Job::Extend, Job::Effect, Job::Sound, Job::Change];

    pub fn id(self) -> &'static str {
        match self {
            Job::Extend => "extend",
            Job::Effect => "effect",
            Job::Sound => "sound",
            Job::Change => "change",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Job::Extend => tl!("Extend it"),
            Job::Effect => tl!("Lay an effect over it"),
            Job::Sound => tl!("Make sound to match"),
            Job::Change => tl!("Change it"),
        }
    }
    fn note(self) -> &'static str {
        match self {
            Job::Extend => tl!("A new shot goes on from the clip's last frame. It cannot see the movement before it, so the join may show."),
            Job::Effect => tl!("Made on black and laid over the clip, with the black taken out. The clip is not sent."),
            Job::Sound => tl!("Sound effects that follow what happens in the picture, on a track of their own. For clips of 1 to 30 seconds."),
            Job::Change => tl!("A new version goes on top; the clip stays underneath. Faces can change. For clips of 3 to 10 seconds."),
        }
    }
    fn fit(self) -> Fit {
        match self {
            Job::Extend => Fit::After,
            Job::Effect => Fit::Over,
            Job::Sound => Fit::Sound,
            Job::Change => Fit::Instead,
        }
    }
}

/// Where a result goes: the sequence, and a time or the clip it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    At(Tick),
    With(ClipId, Fit),
}
pub(crate) type Goal = Option<(u64, Spot)>;

/// What came out of the background thread.
#[derive(Debug)]
enum Done {
    Files(Vec<PathBuf>),
    Voices(Vec<Voice>),
    Places(Vec<Place>),
}

/// The one request under way.
#[derive(Debug)]
pub struct Running {
    control: Control,
    done: Mutex<Option<Result<Done, String>>>,
    place: Goal,
}

/// A request waiting for the user's yes.
#[derive(Clone, Debug)]
pub struct Asked {
    request: Request,
    place: Goal,
    /// The clip whose film the request still needs.
    film: Option<ClipId>,
}

impl Asked {
    pub fn request(&self) -> &Request {
        &self.request
    }
}

/// The Map tab's fields.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MapUi {
    pub search: String,
    pub title: String,
    pub from: filmcraft_map::From,
    pub look: filmcraft_map::Look,
    pub seconds: f64,
    pub chosen: Option<Place>,
    #[serde(skip)]
    pub found: Vec<Place>,
}

impl Default for MapUi {
    fn default() -> Self {
        Self { search: String::new(), title: String::new(), from: Default::default(), look: Default::default(), seconds: 8.0, chosen: None, found: Vec::new() }
    }
}

/// The panel's fields. Keys are never part of it: a typed key goes to the keychain and is cleared.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GenerateUi {
    pub kind: Kind,
    pub video: String,
    pub music: String,
    pub title: String,
    pub sound: String,
    pub voice: String,
    /// Bring the Program frame to life (otherwise: from words alone).
    pub from_frame: bool,
    pub long: bool,
    pub job: Job,
    /// The Clip tab's words, one for each job.
    pub clip: [String; 4],
    pub overlay: Overlay,
    pub sharpness: Sharpness,
    pub music_seconds: u32,
    pub sound_seconds: f32,
    pub voice_id: String,
    pub voice_name: String,
    pub place: bool,
    pub map: MapUi,
    #[serde(skip)]
    pub keys_open: bool,
    #[serde(skip)]
    typed: [String; 3],
    #[serde(skip)]
    saved: Option<[bool; 3]>,
    #[serde(skip)]
    voices: Vec<Voice>,
    #[serde(skip)]
    waiting: Option<Vec<Ticket>>,
    #[serde(skip)]
    pub asked: Option<Asked>,
    #[serde(skip)]
    pub running: Option<Arc<Running>>,
    #[serde(skip)]
    pub message: Option<(bool, String)>,
}

impl Default for GenerateUi {
    fn default() -> Self {
        Self {
            kind: Kind::Video,
            video: String::new(),
            music: String::new(),
            title: String::new(),
            sound: String::new(),
            voice: String::new(),
            from_frame: true,
            long: false,
            job: Job::Extend,
            clip: Default::default(),
            overlay: Overlay::Smoke,
            sharpness: Sharpness::FullHd,
            music_seconds: 120,
            sound_seconds: 5.0,
            voice_id: String::new(),
            voice_name: String::new(),
            place: true,
            map: MapUi::default(),
            keys_open: false,
            typed: Default::default(),
            saved: None,
            voices: Vec::new(),
            waiting: None,
            asked: None,
            running: None,
            message: None,
        }
    }
}

enum Action {
    Ask,
    Send,
    Back,
    Stop,
    LoadVoices,
    Fetch(usize),
    OpenKeys,
    SaveKey(usize),
    RemoveKey(usize),
    GetKey(usize),
    FindPlace,
    Fly,
}

/// Where generated files are kept.
fn folder() -> PathBuf {
    if let Some(root) = filmcraft_engine::autosave::data_dir_override() {
        return root.join("Generated");
    }
    PathBuf::from(filmcraft_engine::export_tools::expand_home("~/Movies/Gradespace Video/Generated"))
}

/// The film's length in whole seconds, within what a song can be.
fn film_seconds(app: &FilmcraftApp) -> Option<u32> {
    let end = app.session.active_sequence()?.duration().seconds();
    (end >= 1.0).then(|| (end.ceil() as u32).clamp(10, 360))
}

/// The open film's shape.
fn shape(app: &FilmcraftApp) -> Shape {
    app.session.active_sequence().map(|q| Shape::of(q.settings.width, q.settings.height)).unwrap_or_default()
}

/// Build the Clip tab's request. A clip's film is only described here; it is written when the
/// request is sent.
fn clip_request(app: &FilmcraftApp) -> Result<Asked, String> {
    let d = &app.ui.generate;
    let target = clip_generate::selected(&app.session).ok_or("Select one picture clip in the timeline first.")?;
    let (id, seconds) = (target.id, target.duration.seconds());
    let words = d.clip[d.job as usize].clone();
    let film = Clip { bytes: Vec::new(), seconds };
    let mut request = match d.job {
        Job::Extend => Request::Video { prompt: words, picture: None, long: d.long, shape: shape(app) },
        Job::Effect => Request::Overlay { overlay: d.overlay, words, long: d.long, shape: shape(app) },
        Job::Sound => Request::ClipSound { clip: film, words },
        Job::Change => Request::ClipChange { clip: film, words, sharpness: d.sharpness },
    };
    if let Some(problem) = request.problem() {
        return Err(problem);
    }
    if let Request::Video { picture, .. } = &mut request {
        let bytes = clip_generate::last_frame(&app.session, id, PICTURE_SIDE).map_err(|e| format!("The clip's last frame could not be read: {e}."))?;
        *picture = Some(Picture { mime: "image/jpeg", bytes });
        if let Some(problem) = request.problem() {
            return Err(problem);
        }
    }
    let sequence = app.session.state.active_sequence.ok_or("Open a film first.")?;
    Ok(Asked { request, place: Some((sequence.0, Spot::With(id, d.job.fit()))), film: matches!(d.job, Job::Sound | Job::Change).then_some(id) })
}

/// The size the clip's film is written at for a request.
fn limits(request: &Request) -> Limits {
    match request {
        Request::ClipSound { clip, .. } => {
            // the picture only has to show what happens; it must stay under the service's limit
            let most = MAX_SOUND_CLIP as f64 * 0.85 * 8.0 / 1000.0 / clip.seconds.max(1.0);
            Limits { longest: 640, kbps: most.min(1500.0) as u32 }
        }
        Request::ClipChange { sharpness: Sharpness::Hd, .. } => Limits { longest: 1280, kbps: 6_000 },
        _ => Limits { longest: 1920, kbps: 10_000 },
    }
}

/// Write the clip's film to a private folder that is gone afterwards, and read it into the request.
fn fill(request: &mut Request, film: ClipFilm, control: &Control) -> Result<(), String> {
    let limits = limits(request);
    let (Request::ClipSound { clip, .. } | Request::ClipChange { clip, .. }) = request else { return Ok(()) };
    let dir = tempfile::tempdir().map_err(|e| format!("The clip could not be prepared: {e}"))?;
    let path = dir.path().join("clip.mp4");
    let watch = |part: f64| {
        control.set(&format!("Preparing the clip, {:.0}%", part * 100.0));
        !control.stopped()
    };
    film.write(&path, limits, &watch).map_err(|e| {
        if control.stopped() { "Stopped. Nothing was sent.".to_owned() } else { format!("The clip could not be prepared: {e}. Nothing was sent.") }
    })?;
    clip.bytes = std::fs::read(&path).map_err(|e| format!("The clip could not be prepared: {e}. Nothing was sent."))?;
    Ok(())
}

/// Build the request from the fields; the picture is read from the Program monitor.
fn request(app: &FilmcraftApp) -> Result<Request, String> {
    let d = &app.ui.generate;
    let request = match d.kind {
        Kind::Video => {
            let shape = shape(app);
            // the words are checked before the frame is drawn
            let words = Request::Video { prompt: d.video.clone(), picture: None, long: d.long, shape };
            if let Some(problem) = words.problem() {
                return Err(problem);
            }
            if d.from_frame {
                let bytes =
                    filmcraft_engine::frame_still::program_jpeg(&app.session, PICTURE_SIDE).map_err(|e| format!("The picture could not be read: {e}."))?;
                Request::Video { prompt: d.video.clone(), picture: Some(Picture { mime: "image/jpeg", bytes }), long: d.long, shape }
            } else {
                words
            }
        }
        Kind::Music => Request::Music { style: d.music.clone(), title: d.title.clone(), seconds: d.music_seconds },
        Kind::Sound => Request::Sound { text: d.sound.clone(), seconds: Some(d.sound_seconds) },
        Kind::Voice => Request::Voice { text: d.voice.clone(), voice: d.voice_id.clone() },
        Kind::Clip | Kind::Map => return Err("This is asked for another way.".into()),
    };
    match request.problem() {
        Some(problem) => Err(problem),
        None => Ok(request),
    }
}

/// The flight the Map tab describes, in the size and rate of the open film.
fn flight(app: &FilmcraftApp) -> Result<filmcraft_map::Film, String> {
    let d = &app.ui.generate.map;
    let place = d.chosen.as_ref().ok_or("Find the place first.")?;
    let (w, h, rate) = app.session.active_sequence().map_or((1920, 1080, FrameRate::FPS_25), |q| (q.settings.width, q.settings.height, q.settings.frame_rate));
    let shrink = (3840.0 / f64::from(w.max(h).max(1))).min(1.0);
    let even = |n: u32| ((f64::from(n) * shrink / 2.0).round() as u32 * 2).max(16);
    let film = filmcraft_map::Film {
        lat: place.lat,
        lon: place.lon,
        title: d.title.trim().to_owned(),
        from: d.from,
        look: d.look,
        seconds: d.seconds,
        width: even(w),
        height: even(h),
        rate,
    };
    film.problem().map_or(Ok(film), |p| Err(p.into()))
}

fn price_text(price: Price) -> String {
    match price {
        Price::About(usd) => format!("About ${usd:.2}, by the price fal listed on {}.", filmcraft_generate::PRICES_READ),
        Price::CreditsByLength(n) => format!("Charged in credits by length: {n} characters."),
        Price::Credits => "Charged in credits from your account.".into(),
    }
}

/// What leaves the computer, in one sentence.
fn sends_text(request: &Request) -> &'static str {
    match request {
        Request::ClipSound { .. } | Request::ClipChange { .. } => "The clip's picture, without its sound, and your words are sent.",
        Request::Video { picture: Some(_), .. } => "One frame and your words are sent.",
        _ => "Your words are sent.",
    }
}

fn read_key(provider: Provider) -> Result<Secret, String> {
    match keys::read(provider) {
        Ok(Some(key)) => Ok(key),
        Ok(None) => Err(format!("Add your {} key first.", provider.label())),
        Err(e) => Err(format!("The keychain could not be read: {e}")),
    }
}

fn start(
    app: &mut FilmcraftApp,
    ctx: &egui::Context,
    provider: Provider,
    place: Goal,
    work: impl FnOnce(&Secret, &Control) -> Result<Done, String> + Send + 'static,
) {
    let key = match read_key(provider) {
        Ok(key) => key,
        Err(e) => {
            app.ui.generate.message = Some((false, e));
            open_keys(app);
            return;
        }
    };
    begin(app, ctx, place, move |control| work(&key, control));
}

/// Do `work` on a thread of its own; [`poll`] takes in what it brings.
fn begin(app: &mut FilmcraftApp, ctx: &egui::Context, place: Goal, work: impl FnOnce(&Control) -> Result<Done, String> + Send + 'static) {
    let running = Arc::new(Running { control: Control::default(), done: Mutex::new(None), place });
    let (theirs, ctx) = (running.clone(), ctx.clone());
    let spawned = std::thread::Builder::new().name("gradespace-generate".into()).spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&theirs.control)))
            .unwrap_or_else(|_| Err("Something went wrong while waiting. If the request was accepted it is under Waiting.".into()));
        *theirs.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        ctx.request_repaint();
    });
    match spawned {
        Ok(_) => {
            app.ui.generate.message = None;
            app.ui.generate.running = Some(running);
        }
        Err(e) => app.ui.generate.message = Some((false, format!("The request could not be started: {e}"))),
    }
}

/// Which services have a key. Read only on a click, so the panel never opens the keychain unasked.
fn open_keys(app: &mut FilmcraftApp) {
    app.ui.generate.keys_open = true;
    app.ui.generate.saved = Some(Provider::ALL.map(|p| matches!(keys::read(p), Ok(Some(_)))));
}

/// Take in what the background thread finished.
fn poll(app: &mut FilmcraftApp) {
    let Some(running) = app.ui.generate.running.clone() else { return };
    let Some(outcome) = running.done.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
    app.ui.generate.running = None;
    app.ui.generate.waiting = None;
    app.ui.generate.message = Some(match outcome {
        Ok(Done::Voices(list)) => {
            let n = list.len();
            app.ui.generate.voices = list;
            (true, format!("{n} voices from your ElevenLabs account."))
        }
        Ok(Done::Places(places)) => {
            if let [only] = places.as_slice() {
                choose(&mut app.ui.generate.map, only.clone());
            }
            app.ui.generate.map.found = places;
            return;
        }
        Ok(Done::Files(files)) => take_in(app, &files, running.place),
        Err(e) => (false, e),
    });
}

/// Import finished files and put the first one on the timeline.
pub(crate) fn take_in(app: &mut FilmcraftApp, files: &[PathBuf], place: Goal) -> (bool, String) {
    let paths: Vec<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let names = files.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ");
    let kept = || format!("Saved in {}: {names}.", folder().display());
    let item = match app.session.execute("file.import", json!({"paths": paths, "imageSequence": false})) {
        Ok(r) => r["items"][0].as_u64(),
        Err(e) => return (false, format!("{} It could not be imported: {e}", kept())),
    };
    let Some(item) = item else { return (false, format!("{} It could not be imported.", kept())) };
    let Some((sequence, spot)) = place else { return (true, format!("{} It is in the Project panel.", kept())) };
    if app.session.state.active_sequence.map(|s| s.0) != Some(sequence) {
        return (true, format!("{} It is in the Project panel; the film it was made for is not open.", kept()));
    }
    let time = match spot {
        Spot::At(time) => time,
        Spot::With(clip, fit) => {
            return match clip_generate::land(&mut app.session, ItemId(item), clip, fit) {
                Ok((_, true)) => (
                    true,
                    format!("{} Another clip follows directly, so the new part is on a track above it: move that clip along, or trim one of them.", kept()),
                ),
                Ok(_) => (true, format!("{} It is on the timeline.", kept())),
                Err(e) => (true, format!("{} It is in the Project panel, but could not be put on the timeline: {e}", kept())),
            };
        }
    };
    match app.session.execute("timeline.place", json!({"item": item, "track": "new", "audioTrack": "new", "time": time.0})) {
        Ok(_) if files.len() > 1 => (true, format!("{} Take 1 is on the timeline; the others are in the Project panel.", kept())),
        Ok(_) => (true, format!("{} It is on the timeline.", kept())),
        Err(e) => (true, format!("{} It is in the Project panel, but could not be put on the timeline: {e}", kept())),
    }
}

/// Take a place; its name goes on the map unless the user wrote one that is not from a place.
fn choose(d: &mut MapUi, place: Place) {
    let ours = d.chosen.as_ref().is_some_and(|c| c.name == d.title);
    if d.title.trim().is_empty() || ours {
        d.title.clone_from(&place.name);
    }
    d.chosen = Some(place);
}

/// The Clip tab's fields.
fn clip_fields(
    d: &mut GenerateUi,
    target: Option<&(String, f64)>,
    ui: &mut egui::Ui,
    t: &Tokens,
    w: f32,
    seen: &mut dyn FnMut(&egui::Ui, &str, &egui::Response, &str),
) {
    heading(ui, t, tl!("The selected clip"));
    match target {
        Some((name, seconds)) => {
            ui.add(egui::Label::new(egui::RichText::new(name).color(t.text).size(12.5)).truncate());
            note(ui, t, &tlf!("{seconds} seconds", seconds = format!("{seconds:.1}")));
        }
        None => note(ui, t, tl!("Select one picture clip in the timeline.")),
    }
    heading(ui, t, tl!("What to do"));
    for job in Job::ALL {
        let r = ui.radio_value(&mut d.job, job, job.label());
        seen(ui, &format!("job.{}", job.id()), &r, job.label());
    }
    note(ui, t, d.job.note());
    if d.job == Job::Effect {
        heading(ui, t, tl!("Effect"));
        ui.horizontal_wrapped(|ui| {
            for overlay in Overlay::ALL {
                let r = ui.radio_value(&mut d.overlay, overlay, crate::i18n::t(overlay.label()));
                seen(ui, &format!("effect.{}", overlay.id()), &r, overlay.label());
            }
        });
    }
    let (title, hint) = match d.job {
        Job::Extend => (tl!("What happens next"), tl!("For example: the camera keeps moving forward, leaves drift past")),
        Job::Effect if d.overlay == Overlay::Own => (tl!("Describe the effect"), tl!("For example: gold confetti falling slowly")),
        Job::Effect => (tl!("Anything to add"), tl!("Optional. For example: heavier, from the left")),
        Job::Sound => (tl!("Sounds to include"), tl!("Optional. For example: distant church bells")),
        Job::Change => (tl!("Describe the change"), tl!("For example: add gently falling snow")),
    };
    heading(ui, t, title);
    let r = ui.add(egui::TextEdit::multiline(&mut d.clip[d.job as usize]).hint_text(hint).desired_width(w).desired_rows(3).char_limit(2500));
    let r = crate::widgets::accessible_name(r, title);
    seen(ui, "text", &r, title);
    match d.job {
        Job::Extend | Job::Effect => length(&mut d.long, ui, t, seen),
        Job::Sound => {}
        Job::Change => {
            heading(ui, t, tl!("Sharpness"));
            ui.horizontal(|ui| {
                for (sharpness, label) in [(Sharpness::FullHd, tl!("Full HD")), (Sharpness::Hd, tl!("HD, for a third less"))] {
                    let r = ui.radio_value(&mut d.sharpness, sharpness, label);
                    seen(ui, &format!("sharpness.{}", sharpness.id()), &r, label);
                }
            });
        }
    }
}

/// 5 or 10 seconds.
fn length(long: &mut bool, ui: &mut egui::Ui, t: &Tokens, seen: &mut dyn FnMut(&egui::Ui, &str, &egui::Response, &str)) {
    heading(ui, t, tl!("Length"));
    ui.horizontal(|ui| {
        ui.radio_value(long, false, tl!("5 seconds"));
        let r = ui.radio_value(long, true, tl!("10 seconds"));
        seen(ui, "length", &r, "10 seconds");
    });
}

/// The Map tab's fields.
fn map_fields(d: &mut MapUi, ui: &mut egui::Ui, t: &Tokens, w: f32, seen: &mut dyn FnMut(&egui::Ui, &str, &egui::Response, &str)) -> Option<Action> {
    let mut action = None;
    heading(ui, t, tl!("Where"));
    ui.horizontal(|ui| {
        let edit = egui::TextEdit::singleline(&mut d.search)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(tl!("Address, postcode or map link"))
            .desired_width((w - 70.0).max(90.0))
            .char_limit(2000);
        let r = crate::widgets::accessible_name(ui.add(edit), tl!("Where"));
        seen(ui, "map.search", &r, "Where");
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if r.changed() {
            d.found.clear();
            d.chosen = None;
        }
        let r = ui.add_enabled(!d.search.trim().is_empty(), egui::Button::new(tl!("Find")));
        seen(ui, "map.find", &r, "Find");
        if r.clicked() || (enter && !d.search.trim().is_empty()) {
            action = Some(Action::FindPlace);
        }
    });
    if d.found.is_empty() {
        match &d.chosen {
            Some(place) => note(ui, t, &place.detail),
            None => note(ui, t, tl!("Find sends these words to OpenStreetMap's search. Coordinates and full map links are read here and sent nowhere.")),
        }
    }
    let mut picked = None;
    for (i, place) in d.found.iter().enumerate() {
        let on = d.chosen.as_ref() == Some(place);
        let r = ui.radio(on, egui::RichText::new(&place.detail).size(12.0));
        seen(ui, &format!("map.found.{i}"), &r, &place.detail);
        if r.clicked() {
            picked = Some(place.clone());
        }
    }
    if let Some(place) = picked {
        choose(d, place);
    }
    heading(ui, t, tl!("Name on the map"));
    let r = ui.add(
        egui::TextEdit::singleline(&mut d.title)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(tl!("Leave empty for the pin alone"))
            .desired_width(w)
            .char_limit(80),
    );
    let r = crate::widgets::accessible_name(r, tl!("Name on the map"));
    seen(ui, "map.title", &r, "Name on the map");
    heading(ui, t, tl!("Start from"));
    ui.horizontal_wrapped(|ui| {
        for from in filmcraft_map::From::ALL {
            let r = ui.radio_value(&mut d.from, from, crate::i18n::t(from.label()));
            seen(ui, &format!("map.from.{}", from.id()), &r, from.label());
        }
    });
    heading(ui, t, tl!("Look"));
    ui.horizontal_wrapped(|ui| {
        for look in filmcraft_map::Look::ALL {
            let r = ui.radio_value(&mut d.look, look, crate::i18n::t(look.label()));
            seen(ui, &format!("map.look.{}", look.id()), &r, look.label());
        }
    });
    heading(ui, t, tl!("Length"));
    let r = ui.add(crate::widgets::number_drag(&mut d.seconds).range(4.0..=20.0).speed(0.1).fixed_decimals(1).suffix(" s"));
    seen(ui, "map.length", &r, "Length");
    action
}

fn heading(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).color(t.text).size(12.5).strong());
    ui.add_space(2.0);
}

fn note(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(egui::RichText::new(text).color(t.text_dim).size(11.5));
}

fn main_button(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let label = egui::RichText::new(text).size(13.0).strong().color(if enabled { egui::Color32::WHITE } else { t.text_dim });
    let fill = if enabled { t.accent } else { t.field_bg };
    ui.add_enabled(enabled, egui::Button::new(label).fill(fill).min_size(egui::vec2(ui.available_width().min(220.0), 30.0)))
}

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    poll(app);
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    let film = film_seconds(app);
    let has_film = app.session.active_sequence().is_some();
    let target = clip_generate::selected(&app.session).map(|i| (i.name.clone(), i.duration.seconds()));
    if app.ui.generate.waiting.is_none() {
        app.ui.generate.waiting = Some(filmcraft_generate::pending(&folder()));
    }
    let mut action = None;
    let auto = &mut app.auto;
    let d = &mut app.ui.generate;
    let body = Rect::from_min_max(pos2(rect.min.x + PAD, rect.min.y + 8.0), pos2(rect.max.x - PAD, rect.max.y - 6.0));
    // the part below the fields: as high as it was last drawn, but never most of the panel
    let foot_id = egui::Id::unique("generate-foot-height");
    let foot = ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(60.0).min(body.height() * 0.6).max(0.0);
    let fields = Rect::from_min_max(body.min, pos2(body.max.x, (body.max.y - foot - 12.0).max(body.min.y)));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(fields).id_salt("generate-body"));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        let w = ui.available_width();
        let mut seen = |ui: &egui::Ui, id: &str, r: &egui::Response, label: &str| auto.add(&format!("generate.{id}"), r.rect.intersect(ui.clip_rect()), label);
        let free = d.running.is_none() && d.asked.is_none();

        ui.add_enabled_ui(free, |ui| {
            ui.horizontal_wrapped(|ui| {
                for kind in Kind::ALL {
                    let on = d.kind == kind;
                    let text = egui::RichText::new(kind.label()).size(12.5).color(if on { egui::Color32::WHITE } else { t.text });
                    let r = ui.selectable_label(on, text);
                    seen(ui, &format!("tab.{}", kind.id()), &r, kind.label());
                    if r.clicked() {
                        d.kind = kind;
                        d.message = None;
                    }
                }
            });
            if d.kind == Kind::Clip {
                clip_fields(d, target.as_ref(), ui, &t, w, &mut seen);
            } else if d.kind == Kind::Map {
                action = map_fields(&mut d.map, ui, &t, w, &mut seen);
            } else {
                let (title, hint) = match d.kind {
                    Kind::Video => (tl!("Describe the shot"), tl!("For example: slow push in, soft morning light, leaves moving gently")),
                    Kind::Music => (tl!("Describe the music"), tl!("For example: warm piano and strings, hopeful, builds slowly")),
                    Kind::Sound => (tl!("Describe the sound"), tl!("For example: light rain on a window")),
                    Kind::Voice | Kind::Clip | Kind::Map => (tl!("What the voice says"), tl!("Type or paste the words")),
                };
                if d.kind == Kind::Video {
                    heading(ui, &t, tl!("Start from"));
                    let r = ui.radio_value(&mut d.from_frame, true, tl!("The frame in the Program monitor"));
                    seen(ui, "source.frame", &r, "The frame in the Program monitor");
                    let r = ui.radio_value(&mut d.from_frame, false, tl!("Words only"));
                    seen(ui, "source.words", &r, "Words only");
                    if d.from_frame {
                        note(
                            ui,
                            &t,
                            tl!(
                                "Faces can change in a generated shot. For photos of people, a camera move from Effects, under Presets, keeps them as they are."
                            ),
                        );
                    }
                }
                heading(ui, &t, title);
                let text = match d.kind {
                    Kind::Video => &mut d.video,
                    Kind::Music => &mut d.music,
                    Kind::Sound => &mut d.sound,
                    Kind::Voice | Kind::Clip | Kind::Map => &mut d.voice,
                };
                let rows = if d.kind == Kind::Voice { 7 } else { 4 };
                let r = ui.add(egui::TextEdit::multiline(text).hint_text(hint).desired_width(w).desired_rows(rows).char_limit(5000));
                let r = crate::widgets::accessible_name(r, title);
                seen(ui, "text", &r, title);
                match d.kind {
                    Kind::Video => length(&mut d.long, ui, &t, &mut seen),
                    Kind::Music => {
                        heading(ui, &t, tl!("Title"));
                        let r = ui.add(egui::TextEdit::singleline(&mut d.title).align(egui::Align2::LEFT_CENTER).desired_width(w).char_limit(80));
                        let r = crate::widgets::accessible_name(r, tl!("Title"));
                        seen(ui, "title", &r, "Title");
                        heading(ui, &t, tl!("Length"));
                        ui.horizontal(|ui| {
                            let r = ui.add(crate::widgets::number_drag(&mut d.music_seconds).range(10..=360).suffix(" s"));
                            seen(ui, "length", &r, "Length");
                            if let Some(film) = film {
                                let r = ui.button(tl!("Use the film's length"));
                                seen(ui, "filmLength", &r, "Use the film's length");
                                if r.clicked() {
                                    d.music_seconds = film;
                                }
                            }
                        });
                        note(ui, &t, tl!("Music without singing. It usually comes in two takes."));
                    }
                    Kind::Sound => {
                        heading(ui, &t, tl!("Length"));
                        let r = ui.add(crate::widgets::number_drag(&mut d.sound_seconds).range(0.5..=30.0).speed(0.1).fixed_decimals(1).suffix(" s"));
                        seen(ui, "length", &r, "Length");
                    }
                    Kind::Clip | Kind::Map => {}
                    Kind::Voice => {
                        heading(ui, &t, tl!("Voice"));
                        if d.voices.is_empty() {
                            if !d.voice_name.is_empty() {
                                note(ui, &t, &d.voice_name);
                            }
                            let r = ui.button(tl!("Show my ElevenLabs voices"));
                            seen(ui, "loadVoices", &r, "Show my ElevenLabs voices");
                            if r.clicked() {
                                action = Some(Action::LoadVoices);
                            }
                        } else {
                            let shown = if d.voice_name.is_empty() { tl!("Choose a voice") } else { &d.voice_name }.to_owned();
                            let cb =
                                crate::legacy_dropdown::Dropdown::from_id_salt("generate-voice").selected_text(shown).width(w.min(300.0)).show_ui(ui, |ui| {
                                    for v in &d.voices {
                                        if ui.selectable_label(d.voice_id == v.id, &v.name).clicked() {
                                            d.voice_id.clone_from(&v.id);
                                            d.voice_name.clone_from(&v.name);
                                        }
                                    }
                                });
                            seen(ui, "voice", &cb.response, "Voice");
                        }
                    }
                }
            }
            if d.kind != Kind::Clip {
                ui.add_space(10.0);
                let r = ui.add_enabled(has_film, egui::Checkbox::new(&mut d.place, tl!("Put it on the timeline at the playhead")));
                seen(ui, "place", &r, "Put it on the timeline at the playhead");
            }
        });
        if let Some(waiting) = d.waiting.as_ref().filter(|w| !w.is_empty() && d.running.is_none()) {
            heading(ui, &t, tl!("Waiting"));
            note(ui, &t, tl!("Accepted earlier and not fetched yet. Fetching costs nothing more."));
            for (i, ticket) in waiting.iter().enumerate() {
                ui.horizontal(|ui| {
                    let r = ui.button(tl!("Fetch"));
                    seen(ui, &format!("fetch.{i}"), &r, "Fetch");
                    if r.clicked() {
                        action = Some(Action::Fetch(i));
                    }
                    ui.add(egui::Label::new(&ticket.name).truncate());
                });
            }
        }

        ui.add_space(14.0);
        ui.separator();
        let (r, open) = crate::widgets::section_header(ui, egui::Id::unique("generate-keys"), tl!("Keys"), d.keys_open, &t, true);
        seen(ui, "keys", &r, "Keys");
        if open && !d.keys_open {
            action = Some(Action::OpenKeys);
        } else if !open {
            d.keys_open = false;
        }
        if d.keys_open {
            note(ui, &t, tl!("Your own accounts. Keys are kept in this computer's keychain and go only to the service they belong to."));
            for (i, provider) in Provider::ALL.into_iter().enumerate() {
                heading(ui, &t, provider.label());
                note(ui, &t, crate::i18n::t(provider.makes()));
                ui.horizontal(|ui| {
                    if d.saved.is_some_and(|s| s[i]) {
                        ui.label(tl!("Key saved"));
                        let r = ui.button(tl!("Remove"));
                        seen(ui, &format!("key.{}.remove", provider.id()), &r, "Remove");
                        if r.clicked() {
                            action = Some(Action::RemoveKey(i));
                        }
                    } else {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut d.typed[i])
                                .align(egui::Align2::LEFT_CENTER)
                                .password(true)
                                .hint_text(tl!("Paste the key"))
                                .desired_width((w - 130.0).max(90.0)),
                        );
                        let r = crate::widgets::accessible_name(r, tlf!("{service} key", service = provider.label()));
                        seen(ui, &format!("key.{}", provider.id()), &r, provider.label());
                        let r = ui.add_enabled(!d.typed[i].trim().is_empty(), egui::Button::new(tl!("Save")));
                        seen(ui, &format!("key.{}.save", provider.id()), &r, "Save");
                        if r.clicked() {
                            action = Some(Action::SaveKey(i));
                        }
                        let r = ui.link(tl!("Get a key"));
                        seen(ui, &format!("key.{}.get", provider.id()), &r, "Get a key");
                        if r.clicked() {
                            action = Some(Action::GetKey(i));
                        }
                    }
                });
            }
        }
        ui.add_space(10.0);
    });

    // the button, the cost and what came of it stay in view however far the fields are scrolled
    let line = rect.max.y - 6.0 - foot;
    ui.painter().hline(rect.x_range(), line - 6.0, egui::Stroke::new(1.0, t.field_border));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(body.min.x, line), body.max)).id_salt("generate-foot"));
    let drawn = egui::ScrollArea::vertical().id_salt("generate-foot-scroll").auto_shrink([false, true]).max_height(foot).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        let w = ui.available_width();
        let mut seen = |ui: &egui::Ui, id: &str, r: &egui::Response, label: &str| auto.add(&format!("generate.{id}"), r.rect.intersect(ui.clip_rect()), label);
        if let Some(running) = &d.running {
            ui.horizontal(|ui| {
                ui.spinner();
                let stage = running.control.stage();
                ui.label(if stage.is_empty() { tl!("Starting").to_owned() } else { stage });
                let r = ui.button(tl!("Stop waiting"));
                seen(ui, "stop", &r, "Stop waiting");
                if r.clicked() {
                    action = Some(Action::Stop);
                }
            });
            note(ui, &t, tl!("You can go on editing."));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        } else if let Some(asked) = &d.asked {
            egui::Frame::new().fill(t.field_bg).stroke(egui::Stroke::new(1.0, t.field_border)).corner_radius(6.0).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(w - 26.0);
                let provider = asked.request.provider();
                ui.label(egui::RichText::new(tlf!("Send this to {service}?", service = provider.label())).color(t.text).size(13.0).strong());
                note(ui, &t, sends_text(&asked.request));
                note(ui, &t, &price_text(asked.request.price()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let r = ui.add(egui::Button::new(egui::RichText::new(tl!("Send")).color(egui::Color32::WHITE).strong()).fill(t.accent));
                    seen(ui, "send", &r, "Send");
                    if r.clicked() {
                        action = Some(Action::Send);
                    }
                    let r = ui.button(tl!("Back"));
                    seen(ui, "back", &r, "Back");
                    if r.clicked() {
                        action = Some(Action::Back);
                    }
                });
            });
        } else if d.kind == Kind::Map {
            let r = main_button(ui, &t, tl!("Make the flight"), d.map.chosen.is_some());
            seen(ui, "map.make", &r, "Make the flight");
            if r.clicked() {
                action = Some(Action::Fly);
            }
            note(ui, &t, tl!("Free, and no key needed. It is drawn on this computer from OpenStreetMap data. Keep the small credit in the picture: the map's licence asks for it."));
        } else {
            let r = main_button(ui, &t, tl!("Make it…"), d.kind != Kind::Clip || target.is_some());
            seen(ui, "make", &r, "Make it…");
            if r.clicked() {
                action = Some(Action::Ask);
            }
            if let Some(provider) = d.kind.provider() {
                note(ui, &t, &tlf!("Uses your {service} account. You see the cost before anything is sent.", service = provider.label()));
            }
        }
        if let Some((good, text)) = &d.message {
            ui.add_space(8.0);
            egui::Frame::new().fill(t.field_bg).stroke(egui::Stroke::new(1.0, if *good { t.accent } else { t.field_border })).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(w - 22.0);
                ui.label(egui::RichText::new(text).color(t.text).size(12.0));
            });
        }
    });
    let wanted = drawn.content_size.y.ceil() + 2.0;
    if (wanted - ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(0.0)).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(foot_id, wanted));
        ui.ctx().request_repaint();
    }
    if let Some(action) = action {
        act(app, ui.ctx(), action);
    }
}

/// Where a result asked for now goes on the timeline.
fn place_now(app: &FilmcraftApp) -> Goal {
    app.ui.generate.place.then(|| app.session.state.active_sequence.map(|s| (s.0, Spot::At(app.session.playhead())))).flatten()
}

/// Open the panel on what the clip menu asked for.
pub(crate) fn open_for_clip(app: &mut FilmcraftApp, job: Job) {
    app.show_panel(crate::dock::PanelKind::Generate);
    let d = &mut app.ui.generate;
    // a request that is waiting for an answer or running is not disturbed
    if d.asked.is_none() && d.running.is_none() {
        d.kind = Kind::Clip;
        d.job = job;
        d.message = None;
    }
}

fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Ask => match if app.ui.generate.kind == Kind::Clip {
            clip_request(app)
        } else {
            request(app).map(|request| Asked { request, place: place_now(app), film: None })
        } {
            Ok(asked) => {
                app.ui.generate.message = None;
                app.ui.generate.asked = Some(asked);
            }
            Err(e) => app.ui.generate.message = Some((false, e)),
        },
        Action::FindPlace => {
            let words = app.ui.generate.map.search.clone();
            app.ui.generate.map.chosen = None;
            begin(app, ctx, None, move |control| {
                control.set("Looking for the place");
                filmcraft_map::place::find(&Https::default(), filmcraft_map::place::SEARCH, &words).map(Done::Places)
            });
        }
        Action::Fly => match flight(app) {
            Ok(film) => {
                let place = place_now(app);
                begin(app, ctx, place, move |control| filmcraft_map::film(&Https::default(), &film, &folder(), control).map(|f| Done::Files(vec![f])));
            }
            Err(e) => app.ui.generate.message = Some((false, e)),
        },
        Action::Back => app.ui.generate.asked = None,
        Action::Send => {
            let Some(mut asked) = app.ui.generate.asked.take() else { return };
            // the clip as it is now; its length must still be the one the price was given for
            let film = match asked.film.map(|clip| ClipFilm::new(&app.session, clip)).transpose() {
                Ok(film) => film,
                Err(e) => {
                    app.ui.generate.message = Some((false, format!("The clip could not be read: {e}. Nothing was sent.")));
                    return;
                }
            };
            if let (Some(film), Request::ClipSound { clip, .. } | Request::ClipChange { clip, .. }) = (&film, &asked.request)
                && (film.seconds() - clip.seconds).abs() > 0.001
            {
                app.ui.generate.message = Some((false, "The clip's length has changed, and with it the cost. Nothing was sent: press Make it again.".into()));
                return;
            }
            start(app, ctx, asked.request.provider(), asked.place, move |key, control| {
                if let Some(film) = film {
                    fill(&mut asked.request, film, control)?;
                }
                filmcraft_generate::run(&Https::default(), &asked.request, key, &folder(), control).map(Done::Files)
            });
        }
        Action::Stop => {
            if let Some(running) = &app.ui.generate.running {
                running.control.stop();
            }
        }
        Action::LoadVoices => start(app, ctx, Provider::ElevenLabs, None, |key, _| filmcraft_generate::voices(&Https::default(), key).map(Done::Voices)),
        Action::Fetch(i) => {
            let Some(ticket) = app.ui.generate.waiting.as_ref().and_then(|w| w.get(i)).cloned() else { return };
            start(app, ctx, ticket.provider, None, move |key, control| {
                filmcraft_generate::resume(&Https::default(), &ticket, key, &folder(), control).map(Done::Files)
            });
        }
        Action::OpenKeys => open_keys(app),
        Action::SaveKey(i) => {
            let key = Secret::new(std::mem::take(&mut app.ui.generate.typed[i]));
            app.ui.generate.message = Some(match keys::store(Provider::ALL[i], &key) {
                Ok(()) => (true, format!("{} key saved in the keychain.", Provider::ALL[i].label())),
                Err(e) => (false, format!("The key could not be saved: {e}")),
            });
            open_keys(app);
        }
        Action::RemoveKey(i) => {
            app.ui.generate.message = Some(match keys::remove(Provider::ALL[i]) {
                Ok(()) => (true, format!("{} key removed.", Provider::ALL[i].label())),
                Err(e) => (false, format!("The key could not be removed: {e}")),
            });
            open_keys(app);
        }
        Action::GetKey(i) => crate::links::open(app, ctx, Provider::ALL[i].keys_page()),
    }
}
