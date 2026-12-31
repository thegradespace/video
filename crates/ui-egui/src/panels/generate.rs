//! Making new things (Gradespace Video): a shot, music, a sound effect, a voice, something for the
//! selected clip, or a map flight, with the user's own fal, kie.ai and ElevenLabs accounts.
//!
//! The Assistant shows this in its chat: a menu of kinds, the form for one, and a card for each
//! thing being made ([`making`]). This module is also the Maps panel, which shows the flight alone.
//!
//! Every request costs the user money, so where it goes, what is sent and what it costs stand right
//! above the button that sends it. Finished files are kept in the Generated folder, imported, and
//! put on tracks of their own at the playhead the request was made from.
//!
//! The clip form works on the picture clip selected in the timeline: go on where it ends, lay smoke or
//! rain over it, make sound that follows it, or change it. Nothing in the film is replaced; see
//! `filmcraft_engine::clip_generate`. The timeline's clip menu opens it under Make with Assistant.
//!
//! A flight to an address is drawn on this computer from open map data, costs nothing and needs no key.
//!
//! Automation ids: `generate.menu`, `generate.kind.<video|clip|map|music|sound|voice>`, `generate.text`,
//! `generate.title`, `generate.source.<frame|words>`, `generate.length`, `generate.filmLength`,
//! `generate.place`, `generate.job.<extend|effect|sound|change>`, `generate.effect.<id>`,
//! `generate.sharpness.<720p|1080p>`, `generate.loadVoices`, `generate.voice`, `generate.make`,
//! `generate.cancel`, `generate.map.search`, `generate.map.title`, `generate.map.from.<world|country|city>`,
//! `generate.map.look.<night|paper|clear>`, `generate.map.length`, `generate.map.make`,
//! `generate.fetch.<n>`, `generate.key.<service>`, `generate.key.<service>.<save|remove|get>`, and for the
//! card with number n `generate.<stop|now|play|again|remove|dismiss>.<n>`, `generate.take.<n>.<take>`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Color32, Rect, RichText, Stroke, pos2, vec2};
use filmcraft_engine::clip_generate::{self, ClipFilm, Fit, Limits};
use filmcraft_generate::{
    Clip, Control, Https, MAX_SOUND_CLIP, Overlay, Picture, Price, Provider, Request, Secret, Shape, Sharpness, Ticket, Transport, Voice, keys,
};
use filmcraft_map::place::Place;
use filmcraft_time::FrameRate;
use serde::{Deserialize, Serialize};

use crate::FilmcraftApp;
use crate::icons::Icon;
use crate::theme::Tokens;

pub mod making;

use making::{Making, cards};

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
            Kind::Video => tl!("A new shot"),
            Kind::Clip => tl!("Something for the selected clip"),
            Kind::Map => tl!("A map flight"),
            Kind::Music => tl!("Music"),
            Kind::Sound => tl!("A sound effect"),
            Kind::Voice => tl!("A voice"),
        }
    }
    fn about(self) -> &'static str {
        match self {
            Kind::Video => tl!("From words, or from the frame on screen"),
            Kind::Clip => tl!("Extend it, add an effect, match sound, change it"),
            Kind::Map => tl!("Free, no key needed"),
            Kind::Music => tl!("Usually comes in two takes"),
            Kind::Sound => tl!("Rain, a door, a crowd"),
            Kind::Voice => tl!("Reads your words in a voice you choose"),
        }
    }
    pub(super) fn icon(self) -> Icon {
        match self {
            Kind::Video => Icon::Film,
            Kind::Clip => Icon::Nest,
            Kind::Map => Icon::MapPin,
            Kind::Music => Icon::Music,
            Kind::Sound => Icon::Audio,
            Kind::Voice => Icon::Mic,
        }
    }
}

/// What the clip form does with the selected clip.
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

/// What came out of a background thread.
type Slot<T> = Mutex<Option<Result<T, String>>>;

/// Work under way on a thread of its own.
#[derive(Debug)]
pub struct Running<T> {
    control: Control,
    done: Slot<T>,
}

impl<T> Running<T> {
    fn take(&self) -> Option<Result<T, String>> {
        self.done.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The map form's fields.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MapUi {
    pub search: String,
    pub title: String,
    pub from: filmcraft_map::From,
    pub look: filmcraft_map::Look,
    pub seconds: f64,
    pub chosen: Option<Place>,
}

impl Default for MapUi {
    fn default() -> Self {
        Self { search: String::new(), title: String::new(), from: Default::default(), look: Default::default(), seconds: 8.0, chosen: None }
    }
}

/// The connection to the services, and the folder finished files are kept in.
#[derive(Clone)]
pub struct Net {
    pub to: Arc<dyn Transport + Send + Sync>,
    pub folder: PathBuf,
}

impl std::fmt::Debug for Net {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Net")
    }
}

/// What is asked for. Keys are never part of it: a typed key goes to the keychain and is cleared.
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
    /// The clip form's words, one for each job.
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
    listing: Option<Arc<Running<Vec<Voice>>>>,
    #[serde(skip)]
    waiting: Option<Vec<Ticket>>,
    /// The menu of kinds is open in the chat.
    #[serde(skip)]
    pub menu: bool,
    /// The form for `kind` is open in the chat.
    #[serde(skip)]
    pub form: bool,
    /// Bring the menu or form into view.
    #[serde(skip)]
    scroll: bool,
    /// What is being made and what was, oldest first.
    #[serde(skip)]
    pub makings: Vec<Making>,
    /// The card to bring into view: the one just started.
    #[serde(skip)]
    reveal: Option<u64>,
    #[serde(skip)]
    last: u64,
    #[serde(skip)]
    pub message: Option<(bool, String)>,
    /// Stands in for the services in tests; no key is read then.
    #[serde(skip)]
    pub talk: Option<Net>,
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
            listing: None,
            waiting: None,
            menu: false,
            form: false,
            scroll: false,
            makings: Vec::new(),
            reveal: None,
            last: 0,
            message: None,
            talk: None,
        }
    }
}

impl GenerateUi {
    /// The voices of the user's ElevenLabs account, once they were asked for.
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }
    /// A number not used before, for a request or something being made.
    pub(super) fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Another conversation: what is finished leaves the chat. What was paid for and is still on
    /// its way stays.
    pub(super) fn put_away(&mut self) {
        self.makings.retain(|m| !m.over());
        self.menu = false;
        self.form = false;
        self.message = None;
    }

    /// Whether anything is still on its way.
    fn going(&self) -> bool {
        self.makings.iter().any(Making::going)
    }

    /// Open the menu of kinds, or close it and the form.
    pub(super) fn toggle_menu(&mut self) {
        self.menu = !(self.menu || self.form);
        self.form = false;
        self.scroll = self.menu;
        self.message = None;
    }

    fn open_form(&mut self, kind: Kind) {
        self.kind = kind;
        self.menu = false;
        self.form = true;
        self.scroll = true;
        self.message = None;
    }
}

pub(super) enum Action {
    Open(Kind),
    Make,
    Cancel,
    LoadVoices,
    Fetch(usize),
    SaveKey(usize),
    RemoveKey(usize),
    GetKey(usize),
    Fly,
    Stop(u64),
    /// Put it on the timeline although suggestions are open.
    Now(u64),
    Play(u64),
    Take(u64, usize),
    Again(u64),
    Remove(u64),
    Dismiss(u64),
}

/// What the forms and cards need to know about the open film.
pub(super) struct Film {
    /// Its length in whole seconds, within what a song can be.
    seconds: Option<u32>,
    open: bool,
    shape: Shape,
    /// The one selected picture clip.
    target: Option<(String, f64)>,
}

impl Film {
    pub(super) fn of(app: &FilmcraftApp) -> Self {
        Self {
            seconds: film_seconds(app),
            open: app.session.active_sequence().is_some(),
            shape: shape(app),
            target: clip_generate::selected(&app.session).map(|i| (i.name.clone(), i.duration.seconds())),
        }
    }
}

/// Where generated files are kept.
pub(super) fn folder() -> PathBuf {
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

/// The request the open form describes, still without its picture or clip; none when a clip is
/// needed and not selected.
fn outline(d: &GenerateUi, film: &Film) -> Option<Request> {
    let shape = film.shape;
    Some(match d.kind {
        Kind::Video => Request::Video { prompt: d.video.clone(), picture: None, long: d.long, shape },
        Kind::Music => Request::Music { style: d.music.clone(), title: d.title.clone(), seconds: d.music_seconds },
        Kind::Sound => Request::Sound { text: d.sound.clone(), seconds: Some(d.sound_seconds) },
        Kind::Voice => Request::Voice { text: d.voice.clone(), voice: d.voice_id.clone() },
        Kind::Map => return None,
        Kind::Clip => {
            let words = d.clip[d.job as usize].clone();
            let clip = Clip { bytes: Vec::new(), seconds: film.target.as_ref()?.1 };
            match d.job {
                Job::Extend => Request::Video { prompt: words, picture: None, long: d.long, shape },
                Job::Effect => Request::Overlay { overlay: d.overlay, words, long: d.long, shape },
                Job::Sound => Request::ClipSound { clip, words },
                Job::Change => Request::ClipChange { clip, words, sharpness: d.sharpness },
            }
        }
    })
}

/// Whether one frame of the film goes with the request.
fn sends_frame(d: &GenerateUi) -> bool {
    match d.kind {
        Kind::Video => d.from_frame,
        Kind::Clip => d.job == Job::Extend,
        _ => false,
    }
}

/// Something ready to be sent.
struct Order {
    request: Request,
    /// The clip whose film the request still needs.
    film: Option<ClipFilm>,
}

/// Fill in what the open form asks for. The frame is read here; a clip's film is only written on
/// the way out.
fn order(app: &FilmcraftApp) -> Result<Order, String> {
    let d = &app.ui.generate;
    let missing = tl!("Select one picture clip in the timeline first.");
    let mut request = outline(d, &Film::of(app)).ok_or(missing)?;
    // the words are checked before a frame is drawn
    if let Some(problem) = request.problem() {
        return Err(problem);
    }
    let clip = (d.kind == Kind::Clip).then(|| clip_generate::selected(&app.session).map(|i| i.id).ok_or(missing)).transpose()?;
    if let (true, Request::Video { picture, .. }) = (sends_frame(d), &mut request) {
        let bytes = match clip {
            Some(clip) => clip_generate::last_frame(&app.session, clip, PICTURE_SIDE),
            None => filmcraft_engine::frame_still::program_jpeg(&app.session, PICTURE_SIDE),
        };
        *picture = Some(Picture { mime: "image/jpeg", bytes: bytes.map_err(|e| format!("The picture could not be read: {e}."))? });
        if let Some(problem) = request.problem() {
            return Err(problem);
        }
    }
    let film = match (&request, clip) {
        (Request::ClipSound { .. } | Request::ClipChange { .. }, Some(clip)) => {
            Some(ClipFilm::new(&app.session, clip).map_err(|e| format!("The clip could not be read: {e}. Nothing was sent."))?)
        }
        _ => None,
    };
    Ok(Order { request, film })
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

/// The flight the map form describes, in the size and rate of the open film.
fn flight(app: &FilmcraftApp) -> Result<filmcraft_map::Film, String> {
    let d = &app.ui.generate.map;
    let place = d.chosen.as_ref().ok_or("Paste a map link or coordinates first.")?;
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
        Price::About(usd) => tlf!("About ${usd}, by the price fal listed on {date}.", usd = format!("{usd:.2}"), date = filmcraft_generate::PRICES_READ),
        Price::CreditsByLength(n) => tlf!("Charged in credits by length: {n} characters.", n = n),
        Price::Credits => tl!("Charged in credits from your account.").to_owned(),
    }
}

/// The price beside one thing in a list.
pub(super) fn short_price(price: Price) -> String {
    match price {
        Price::About(usd) => tlf!("About ${usd}", usd = format!("{usd:.2}")),
        Price::CreditsByLength(_) | Price::Credits => tl!("Credits").to_owned(),
    }
}

/// What several requests cost together.
#[derive(Default)]
pub(super) struct Total {
    dollars: f64,
    credits: Vec<&'static str>,
}

impl Total {
    pub(super) fn add(&mut self, request: &Request) {
        match request.price() {
            Price::About(usd) => self.dollars += usd,
            Price::Credits | Price::CreditsByLength(_) => {
                let service = request.provider().label();
                if !self.credits.contains(&service) {
                    self.credits.push(service);
                }
            }
        }
    }

    pub(super) fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.dollars > 0.0 {
            parts.push(tlf!("About ${usd} with fal, by its prices on {date}.", usd = format!("{:.2}", self.dollars), date = filmcraft_generate::PRICES_READ));
        }
        if !self.credits.is_empty() {
            parts.push(tlf!("Credits from your {services} account.", services = self.credits.join(tl!(" and "))));
        }
        parts.join(" ")
    }
}

/// What leaves the computer, in one sentence.
fn sends_text(request: &Request, frame: bool) -> &'static str {
    match request {
        Request::ClipSound { .. } | Request::ClipChange { .. } => tl!("the clip's picture, without its sound, and your words."),
        _ if frame => tl!("one frame and your words."),
        _ => tl!("your words."),
    }
}

fn read_key(app: &FilmcraftApp, provider: Provider) -> Result<Secret, String> {
    if app.ui.generate.talk.is_some() {
        return Ok(Secret::new("test"));
    }
    match keys::read(provider) {
        Ok(Some(key)) => Ok(key),
        Ok(None) => Err(tlf!("Add your {service} key first.", service = provider.label())),
        Err(e) => Err(format!("The keychain could not be read: {e}")),
    }
}

/// The key for `provider`; without one the keys are opened and the reason is given.
pub(super) fn need_key(app: &mut FilmcraftApp, provider: Provider) -> Result<Secret, String> {
    read_key(app, provider).inspect_err(|_| open_keys(app))
}

pub(super) fn net(app: &FilmcraftApp) -> Net {
    app.ui.generate.talk.clone().unwrap_or_else(|| Net { to: Arc::new(Https::default()), folder: folder() })
}

/// Do `work` on a thread of its own.
fn begin<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce(&Control) -> Result<T, String> + Send + 'static) -> Result<Arc<Running<T>>, String> {
    let running = Arc::new(Running { control: Control::default(), done: Mutex::new(None) });
    let (theirs, ctx) = (running.clone(), ctx.clone());
    let spawned = std::thread::Builder::new().name("gradespace-generate".into()).spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&theirs.control)))
            .unwrap_or_else(|_| Err("Something went wrong while waiting. If the request was accepted it is under Waiting.".into()));
        *theirs.done.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        ctx.request_repaint();
    });
    spawned.map(|_| running).map_err(|e| format!("The request could not be started: {e}"))
}

/// Open the keys and look which services have one. Only a click leads here, so the panel never
/// opens the keychain unasked.
pub(super) fn open_keys(app: &mut FilmcraftApp) {
    let test = app.ui.generate.talk.is_some();
    app.ui.generate.keys_open = true;
    app.ui.generate.saved = Some(Provider::ALL.map(|p| !test && matches!(keys::read(p), Ok(Some(_)))));
}

/// Take a place; its name goes on the map unless the user wrote one that is not from a place.
fn choose(d: &mut MapUi, place: Place) {
    let ours = d.chosen.as_ref().is_some_and(|c| c.name == d.title);
    if d.title.trim().is_empty() || ours {
        d.title.clone_from(&place.name);
    }
    d.chosen = Some(place);
}

/// The clip form's fields.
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

/// The map form's fields.
fn map_fields(d: &mut MapUi, ui: &mut egui::Ui, t: &Tokens, w: f32, seen: &mut dyn FnMut(&egui::Ui, &str, &egui::Response, &str)) {
    heading(ui, t, tl!("Where"));
    let edit = egui::TextEdit::singleline(&mut d.search)
        .align(egui::Align2::LEFT_CENTER)
        .hint_text(tl!("Paste a map link or coordinates"))
        .desired_width(w)
        .char_limit(2000);
    let r = crate::widgets::accessible_name(ui.add(edit), tl!("Where"));
    seen(ui, "map.search", &r, "Where");
    if r.changed() {
        match filmcraft_map::place::read(&d.search) {
            Ok(place) => choose(d, place),
            Err(_) => d.chosen = None,
        }
    }
    match &d.chosen {
        Some(place) => note(ui, t, &tlf!("Found: {place}", place = place.detail)),
        None if d.search.trim().is_empty() => {
            note(
                ui,
                t,
                tl!("Find the place in Google Maps or Apple Maps, copy its link and paste it here. The link is read on this computer and sent nowhere."),
            );
        }
        None => note(ui, t, &filmcraft_map::place::read(&d.search).err().unwrap_or_default()),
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
}

pub(super) fn heading(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).color(t.text).size(12.5).strong());
    ui.add_space(2.0);
}

pub(super) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub(super) fn note(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(egui::RichText::new(text).color(t.text_dim).size(11.5));
}

pub(super) fn button(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let ink = if enabled { t.text } else { t.text_dim };
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).size(13.0).color(ink)).stroke(Stroke::new(1.0, t.text_dim)).min_size(vec2(0.0, 30.0)))
}

pub(super) fn main_button(ui: &mut egui::Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let ink = if enabled { Color32::WHITE } else { t.text_dim };
    let fill = if enabled { t.accent } else { t.field_bg };
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).font(Tokens::semibold(13.0)).color(ink)).fill(fill).min_size(vec2(0.0, 30.0)))
}

pub(super) fn card(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    egui::Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, t.field_border)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(w - 26.0);
        add(ui);
    });
}

/// What went well or wrong.
pub(super) fn message(ui: &mut egui::Ui, t: &Tokens, (good, text): &(bool, String)) {
    ui.add_space(8.0);
    let w = ui.available_width();
    let line = if *good { t.accent } else { t.text_dim };
    egui::Frame::new().fill(t.panel_bg).stroke(Stroke::new(1.0, line)).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(w - 22.0);
        ui.label(RichText::new(text).color(t.text).size(12.5));
    });
}

/// What the parts share: colours, the control register, and what was clicked.
pub(super) struct Cx<'a> {
    pub t: Tokens,
    pub auto: &'a mut crate::automation::Registry,
    pub film: Film,
    pub action: Option<Action>,
}

impl Cx<'_> {
    /// Registers a control for automation, cut to the part in view.
    fn seen(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str) {
        self.auto.add(&format!("generate.{id}"), r.rect.intersect(ui.clip_rect()), label);
    }
    /// The action of a button that was clicked.
    fn on(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str, action: impl FnOnce() -> Action) {
        self.seen(ui, id, r, label);
        if r.clicked() {
            self.action = Some(action());
        }
    }
}

fn icon(ui: &mut egui::Ui, t: &Tokens, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
    crate::icons::paint(ui.painter(), rect, icon, t.timecode);
}

/// The menu of kinds and the form for one, in the chat.
pub(super) fn making_part(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    if !d.menu && !d.form {
        return;
    }
    ui.add_space(10.0);
    let top = ui.cursor().min;
    card(ui, t, |ui| if d.menu { menu(ui, cx) } else { form(d, ui, cx) });
    if std::mem::take(&mut d.scroll) {
        ui.scroll_to_rect(Rect::from_min_max(top, pos2(top.x + 1.0, ui.cursor().min.y)), None);
        // its height is only known once it was drawn
        ui.ctx().request_repaint();
    }
}

fn menu(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    ui.label(RichText::new(tl!("Make something")).font(Tokens::semibold(13.5)).color(t.text));
    ui.add_space(6.0);
    for kind in Kind::ALL {
        let w = ui.available_width();
        let (rect, r) = ui.allocate_exact_size(vec2(w, 44.0), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, kind.label()));
        let p = ui.painter();
        p.hline(rect.x_range(), rect.min.y, Stroke::new(1.0, t.field_border));
        if r.hovered() {
            p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 5.0, t.hover);
        }
        if r.has_focus() {
            p.rect_stroke(rect.shrink(1.0), 5.0, Stroke::new(1.5, t.focus), egui::StrokeKind::Inside);
        }
        crate::icons::paint(p, Rect::from_center_size(pos2(rect.min.x + 13.0, rect.center().y), vec2(18.0, 18.0)), kind.icon(), t.timecode);
        let line = |text: &str, font: egui::FontId, ink: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w - 36.0);
            p.layout_job(job)
        };
        p.galley(pos2(rect.min.x + 32.0, rect.min.y + 6.0), line(kind.label(), Tokens::semibold(13.0), t.text), t.text);
        p.galley(pos2(rect.min.x + 32.0, rect.min.y + 24.0), line(kind.about(), Tokens::ui(11.5), t.text_dim), t.text_dim);
        cx.on(ui, &format!("kind.{}", kind.id()), &r, kind.label(), || Action::Open(kind));
    }
}

/// The form for the chosen kind, down to the button that sends it.
fn form(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    ui.horizontal(|ui| {
        icon(ui, t, d.kind.icon());
        ui.label(RichText::new(d.kind.label()).font(Tokens::semibold(13.5)).color(t.text));
    });
    fields(d, ui, cx);
    ui.add_space(10.0);
    if let Some(request) = outline(d, &cx.film) {
        let to = tlf!("Sent to {service}:", service = request.provider().label());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(to).font(Tokens::semibold(12.5)).color(t.text));
            ui.label(RichText::new(sends_text(&request, sends_frame(d))).size(12.5).color(t.text));
        });
        ui.label(RichText::new(price_text(request.price())).size(12.5).color(t.text));
    } else if d.kind == Kind::Map {
        map_note(ui, t);
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if d.kind == Kind::Map {
            let r = main_button(ui, t, tl!("Make the flight"), d.map.chosen.is_some());
            cx.on(ui, "map.make", &r, "Make the flight", || Action::Fly);
        } else {
            let r = main_button(ui, t, tl!("Make it"), d.kind != Kind::Clip || cx.film.target.is_some());
            cx.on(ui, "make", &r, "Make it", || Action::Make);
        }
        let r = button(ui, t, tl!("Cancel"), true);
        cx.on(ui, "cancel", &r, "Cancel", || Action::Cancel);
    });
    if let Some(m) = &d.message {
        message(ui, t, m);
    }
}

fn map_note(ui: &mut egui::Ui, t: &Tokens) {
    note(
        ui,
        t,
        tl!(
            "Free, and no key needed. It is drawn on this computer from OpenStreetMap data. Keep the small credit in the picture: the map's licence asks for it."
        ),
    );
}

/// The fields of the open form.
fn fields(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let w = ui.available_width();
    {
        let mut seen = |ui: &egui::Ui, id: &str, r: &egui::Response, label: &str| cx.seen(ui, id, r, label);
        match d.kind {
            Kind::Clip => {
                let target = cx.film.target.clone();
                let mut seen = |ui: &egui::Ui, id: &str, r: &egui::Response, label: &str| cx.seen(ui, id, r, label);
                clip_fields(d, target.as_ref(), ui, t, w, &mut seen);
                return;
            }
            Kind::Map => map_fields(&mut d.map, ui, t, w, &mut seen),
            _ => {
                words(d, ui, t, w, &mut seen);
                match d.kind {
                    Kind::Video => length(&mut d.long, ui, t, &mut seen),
                    Kind::Music => music_fields(d, ui, cx),
                    Kind::Sound => {
                        heading(ui, t, tl!("Length"));
                        let r = ui.add(crate::widgets::number_drag(&mut d.sound_seconds).range(0.5..=30.0).speed(0.1).fixed_decimals(1).suffix(" s"));
                        seen(ui, "length", &r, "Length");
                    }
                    _ => voice_field(d, ui, cx),
                }
            }
        }
    }
    place_box(d, ui, cx);
}

fn place_box(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    ui.add_space(10.0);
    let r = ui.add_enabled(cx.film.open, egui::Checkbox::new(&mut d.place, tl!("Put it on the timeline at the playhead")));
    cx.seen(ui, "place", &r, "Put it on the timeline at the playhead");
}

/// What a shot starts from, and the words of a shot, music, a sound or a voice.
fn words(d: &mut GenerateUi, ui: &mut egui::Ui, t: &Tokens, w: f32, seen: &mut dyn FnMut(&egui::Ui, &str, &egui::Response, &str)) {
    if d.kind == Kind::Video {
        heading(ui, t, tl!("Start from"));
        let r = ui.radio_value(&mut d.from_frame, true, tl!("The frame in the Program monitor"));
        seen(ui, "source.frame", &r, "The frame in the Program monitor");
        let r = ui.radio_value(&mut d.from_frame, false, tl!("Words only"));
        seen(ui, "source.words", &r, "Words only");
        if d.from_frame {
            note(ui, t, tl!("Faces can change in a generated shot. For photos of people, a camera move from Effects, under Presets, keeps them as they are."));
        }
    }
    let (title, hint, text, rows) = match d.kind {
        Kind::Video => (tl!("Describe the shot"), tl!("For example: slow push in, soft morning light, leaves moving gently"), &mut d.video, 4),
        Kind::Music => (tl!("Describe the music"), tl!("For example: warm piano and strings, hopeful, builds slowly"), &mut d.music, 4),
        Kind::Sound => (tl!("Describe the sound"), tl!("For example: light rain on a window"), &mut d.sound, 4),
        Kind::Voice | Kind::Clip | Kind::Map => (tl!("What the voice says"), tl!("Type or paste the words"), &mut d.voice, 5),
    };
    heading(ui, t, title);
    let r = ui.add(egui::TextEdit::multiline(text).hint_text(hint).desired_width(w).desired_rows(rows).char_limit(5000));
    let r = crate::widgets::accessible_name(r, title);
    seen(ui, "text", &r, title);
}

fn music_fields(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    heading(ui, t, tl!("Title"));
    let r = ui.add(egui::TextEdit::singleline(&mut d.title).align(egui::Align2::LEFT_CENTER).desired_width(f32::INFINITY).char_limit(80));
    let r = crate::widgets::accessible_name(r, tl!("Title"));
    cx.seen(ui, "title", &r, "Title");
    heading(ui, t, tl!("Length"));
    ui.horizontal(|ui| {
        let r = ui.add(crate::widgets::number_drag(&mut d.music_seconds).range(10..=360).suffix(" s"));
        cx.seen(ui, "length", &r, "Length");
        if let Some(film) = cx.film.seconds {
            let r = ui.button(tl!("Use the film's length"));
            cx.seen(ui, "filmLength", &r, "Use the film's length");
            if r.clicked() {
                d.music_seconds = film;
            }
        }
    });
    note(ui, t, tl!("Music without singing. It usually comes in two takes."));
}

/// The button that asks ElevenLabs which voices the user has.
pub(super) fn list_voices(d: &GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    if d.listing.is_some() {
        ui.spinner();
        return;
    }
    let r = ui.button(tl!("Show my ElevenLabs voices"));
    cx.on(ui, "loadVoices", &r, "Show my ElevenLabs voices", || Action::LoadVoices);
}

/// The voice that reads, from the user's own list.
pub(super) fn voice_field(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    heading(ui, t, tl!("Voice"));
    if d.voices.is_empty() {
        if !d.voice_name.is_empty() {
            note(ui, t, &d.voice_name);
        }
        list_voices(d, ui, cx);
        return;
    }
    let shown = if d.voice_name.is_empty() { tl!("Choose a voice") } else { &d.voice_name }.to_owned();
    let w = ui.available_width().min(300.0);
    let cb = crate::legacy_dropdown::Dropdown::from_id_salt("generate-voice").selected_text(shown).width(w).show_ui(ui, |ui| {
        for v in &d.voices {
            if ui.selectable_label(d.voice_id == v.id, &v.name).clicked() {
                d.voice_id.clone_from(&v.id);
                d.voice_name.clone_from(&v.name);
            }
        }
    });
    cx.seen(ui, "voice", &cb.response, "Voice");
}

/// Requests a service accepted whose files never arrived.
pub(super) fn unfetched(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    // a request under way is kept on disk as well
    if d.going() {
        return;
    }
    let kept = d.talk.as_ref().map(|n| n.folder.clone());
    let waiting = d.waiting.get_or_insert_with(|| filmcraft_generate::pending(&kept.unwrap_or_else(folder)));
    if waiting.is_empty() {
        return;
    }
    ui.add_space(10.0);
    card(ui, t, |ui| {
        ui.label(RichText::new(tl!("Waiting")).font(Tokens::semibold(13.5)).color(t.text));
        note(ui, t, tl!("Accepted earlier and not fetched yet. Fetching costs nothing more."));
        for (i, ticket) in waiting.iter().enumerate() {
            ui.horizontal(|ui| {
                let r = button(ui, t, tl!("Fetch"), true);
                cx.on(ui, &format!("fetch.{i}"), &r, "Fetch", || Action::Fetch(i));
                ui.add(egui::Label::new(&ticket.name).truncate());
            });
        }
    });
}

/// The keys of the services that make things.
pub(super) fn key_rows(d: &mut GenerateUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    for (i, provider) in Provider::ALL.into_iter().enumerate() {
        heading(ui, t, provider.label());
        note(ui, t, crate::i18n::t(provider.makes()));
        ui.horizontal(|ui| {
            let id = provider.id();
            if d.saved.is_some_and(|s| s[i]) {
                ui.label(tl!("Key saved"));
                let r = ui.button(tl!("Remove"));
                cx.on(ui, &format!("key.{id}.remove"), &r, "Remove", || Action::RemoveKey(i));
                return;
            }
            let w = (ui.available_width() - 130.0).max(90.0);
            let edit = egui::TextEdit::singleline(&mut d.typed[i]).align(egui::Align2::LEFT_CENTER).password(true).hint_text(tl!("Paste the key"));
            let r = crate::widgets::accessible_name(ui.add(edit.desired_width(w)), tlf!("{service} key", service = provider.label()));
            cx.seen(ui, &format!("key.{id}"), &r, provider.label());
            let r = ui.add_enabled(!d.typed[i].trim().is_empty(), egui::Button::new(tl!("Save")));
            cx.on(ui, &format!("key.{id}.save"), &r, "Save", || Action::SaveKey(i));
            let r = ui.link(tl!("Get a key"));
            cx.on(ui, &format!("key.{id}.get"), &r, "Get a key", || Action::GetKey(i));
        });
    }
}

/// The Maps panel: the flight, and how the last one is doing.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    let held = super::assistant::holds(app);
    let faces = making::faces(app, ui.ctx());
    let film = Film::of(app);
    let d = &mut app.ui.generate;
    let mut cx = Cx { t, auto: &mut app.auto, film, action: None };
    let body = Rect::from_min_max(pos2(rect.min.x + PAD, rect.min.y + 8.0), pos2(rect.max.x - PAD, rect.max.y - 6.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("generate-body"));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        let w = ui.available_width();
        map_fields(&mut d.map, ui, &t, w, &mut |ui, id, r, label| cx.seen(ui, id, r, label));
        place_box(d, ui, &mut cx);
        ui.add_space(12.0);
        let r = main_button(ui, &t, tl!("Make the flight"), d.map.chosen.is_some());
        cx.on(ui, "map.make", &r, "Make the flight", || Action::Fly);
        ui.add_space(4.0);
        map_note(ui, &t);
        let last = d.makings.iter().rfind(|m| m.kind == Kind::Map).map(|m| m.id);
        cards(d, &faces, held, |m| Some(m.id) == last, ui, &mut cx);
        if let Some(m) = &d.message {
            message(ui, &t, m);
        }
        ui.add_space(10.0);
    });
    if let Some(action) = cx.action {
        act(app, ui.ctx(), action);
    }
}

/// Open the form on what the clip menu asked for.
pub(crate) fn open_for_clip(app: &mut FilmcraftApp, job: Job) {
    app.show_panel(crate::dock::PanelKind::Assistant);
    app.ui.generate.job = job;
    app.ui.generate.open_form(Kind::Clip);
}

pub(super) fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Open(kind) => app.ui.generate.open_form(kind),
        Action::Cancel => {
            app.ui.generate.form = false;
            app.ui.generate.message = None;
        }
        Action::Make => {
            let made = order(app).and_then(|order| {
                let key = need_key(app, order.request.provider())?;
                making::from_form(app, ctx, order, key)
            });
            formed(app, made);
        }
        Action::Fly => {
            let made = flight(app).and_then(|film| making::fly(app, ctx, film));
            formed(app, made);
        }
        Action::LoadVoices => {
            let listing = need_key(app, Provider::ElevenLabs).and_then(|key| {
                let net = net(app);
                begin(ctx, move |_| filmcraft_generate::voices(&*net.to, &key))
            });
            match listing {
                Ok(l) => app.ui.generate.listing = Some(l),
                Err(e) => app.ui.generate.message = Some((false, e)),
            }
        }
        Action::Fetch(i) => {
            let Some(ticket) = app.ui.generate.waiting.as_ref().and_then(|w| w.get(i)).cloned() else { return };
            if let Err(e) = need_key(app, ticket.provider).and_then(|key| making::fetch(app, ctx, ticket, key)) {
                app.ui.generate.message = Some((false, e));
            }
        }
        Action::SaveKey(i) => {
            let key = Secret::new(std::mem::take(&mut app.ui.generate.typed[i]));
            let service = Provider::ALL[i].label();
            app.ui.generate.message = Some(match keys::store(Provider::ALL[i], &key) {
                Ok(()) => (true, tlf!("{service} key saved in the keychain.", service = service)),
                Err(e) => (false, format!("The key could not be saved: {e}")),
            });
            open_keys(app);
        }
        Action::RemoveKey(i) => {
            let service = Provider::ALL[i].label();
            app.ui.generate.message = Some(match keys::remove(Provider::ALL[i]) {
                Ok(()) => (true, tlf!("{service} key removed.", service = service)),
                Err(e) => (false, format!("The key could not be removed: {e}")),
            });
            open_keys(app);
        }
        Action::GetKey(i) => crate::links::open(app, ctx, Provider::ALL[i].keys_page()),
        Action::Stop(_) | Action::Now(_) | Action::Play(_) | Action::Take(..) | Action::Again(_) | Action::Remove(_) | Action::Dismiss(_) => {
            making::act(app, &action);
        }
    }
    ctx.request_repaint();
}

/// Close the form when what it asked for is on its way; otherwise say why not.
fn formed(app: &mut FilmcraftApp, made: Result<(), String>) {
    let d = &mut app.ui.generate;
    match made {
        Ok(()) => {
            d.form = false;
            d.message = None;
        }
        Err(e) => d.message = Some((false, e)),
    }
}
