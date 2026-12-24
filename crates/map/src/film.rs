//! The flight itself: the camera's way, the squares it needs, and the finished file.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use filmcraft_export::{ExportSettings, Format, Progress};
use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_generate::{Control, Transport};
use filmcraft_media::generators::GeneratorSource;
use filmcraft_media::{FrameRequest, Generator, MediaError, MediaInfo, MediaSource};
use filmcraft_project::{ItemId, ItemKind, Label, MediaClip, MediaRef, Project, SequenceSettings, TrackKind};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::draw::{Key, Look, Scene, TURN, Tiles, View, ease, world};
use crate::tile;

/// Where the squares are listed. The list names the current edition of the map.
const LIST: &str = "https://tiles.openfreemap.org/planet";
const SQUARES: &str = "https://tiles.openfreemap.org/";
/// OpenFreeMap allows 50 MB and four requests at once for one download. The squares travel
/// compressed, to about 0.6 of the size counted here.
const MOST_BYTES: u64 = 75_000_000;
const AT_ONCE: usize = 4;
/// One square: the largest seen are about 1.3 MB.
const SQUARE: u64 = 8 << 20;

/// How high the flight starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum From {
    World,
    #[default]
    Country,
    City,
}

impl From {
    pub const ALL: [From; 3] = [From::World, From::Country, From::City];
    pub fn id(self) -> &'static str {
        match self {
            From::World => "world",
            From::Country => "country",
            From::City => "city",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            From::World => "The world",
            From::Country => "The country",
            From::City => "The town",
        }
    }
    fn zoom(self) -> f64 {
        match self {
            From::World => 1.9,
            From::Country => 5.4,
            From::City => 10.4,
        }
    }
}

/// What to make.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub lat: f64,
    pub lon: f64,
    /// Shown above the pin; empty for none.
    pub title: String,
    pub from: From,
    pub look: Look,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
}

/// The part of the clip spent travelling; the rest holds on the place.
const TRAVEL: f64 = 0.76;
const ARRIVE: f64 = 16.4;
/// The camera never quite stops, as in a crane shot.
const CREEP: f64 = 0.16;

impl Film {
    pub fn problem(&self) -> Option<&'static str> {
        if !self.lat.is_finite() || !self.lon.is_finite() || self.lat.abs() > 85.0 || self.lon.abs() > 180.0 {
            return Some("The map does not reach that place.");
        }
        if !(4.0..=20.0).contains(&self.seconds) {
            return Some("The flight can be 4 to 20 seconds long.");
        }
        if self.title.chars().count() > 80 {
            return Some("The name on the map can be 80 characters long.");
        }
        if !(16..=4096).contains(&self.width) || !(16..=4096).contains(&self.height) {
            return Some("The map can be drawn for frames up to 4096 pixels.");
        }
        None
    }

    /// The camera `t` seconds in.
    pub(crate) fn view(&self, t: f64) -> View {
        let t = t.clamp(0.0, self.seconds);
        let gone = ease(0.0, self.seconds * TRAVEL, t);
        let from = self.from.zoom();
        View {
            centre: world(self.lat, self.lon),
            zoom: from + (ARRIVE - from) * gone + CREEP * t / self.seconds,
            turn: (TURN * (1.0 - gone)).to_radians(),
            w: self.width,
            h: self.height,
        }
    }

    /// How far the pin has landed.
    fn pin(&self, t: f64) -> f64 {
        let lands = self.seconds * TRAVEL - 0.35;
        ((t - lands) / 1.1).clamp(0.0, 1.0)
    }

    pub(crate) fn frames(&self) -> i64 {
        self.rate.frame_at(Tick((self.seconds * TICKS_PER_SECOND as f64).round() as i64)).max(1)
    }

    pub(crate) fn squares(&self) -> BTreeSet<Key> {
        (0..=self.frames()).flat_map(|f| self.view(self.rate.tick_of(f).seconds()).needs()).collect()
    }
}

fn fetch(net: &(dyn Transport + Sync), url: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
    let mut last = String::new();
    // asking twice for a free, unchanging file is harmless
    for turn in 0..2 {
        if turn > 0 {
            std::thread::sleep(net.pause().min(Duration::from_secs(1)));
        }
        match net.get(url, None, most) {
            Ok((200, body)) => return Ok(Some(body)),
            // nothing but sea, or nothing at all, there
            Ok((204 | 404, _)) => return Ok(None),
            Ok((status, _)) => last = format!("OpenFreeMap answered {status}"),
            Err(e) => last = e,
        }
    }
    Err(format!("The map could not be loaded: {last}. Try again in a moment."))
}

/// Squares as they arrived, by position.
type Raw = HashMap<Key, Arc<Vec<u8>>>;

/// Squares from earlier flights over one edition of the map, so that trying another look or length
/// asks for nothing twice.
static KEPT: Mutex<Option<(String, Raw)>> = Mutex::new(None);

fn weight(raw: &Raw) -> u64 {
    raw.values().map(|b| b.len() as u64).sum()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Get the squares the flight passes over.
fn load(net: &(dyn Transport + Sync), keys: &BTreeSet<Key>, control: &Control) -> Result<Tiles, String> {
    let list = fetch(net, LIST, 4 << 20)?.ok_or("The map could not be loaded: OpenFreeMap has no list of it.")?;
    let list: serde_json::Value = serde_json::from_slice(&list).map_err(|_| "The map could not be loaded: its list could not be read.")?;
    let pattern = list["tiles"][0].as_str().filter(|t| t.starts_with(SQUARES)).ok_or("The map could not be loaded: its list names no squares.")?.to_owned();

    let have: Raw = match &*lock(&KEPT) {
        Some((p, raw)) if *p == pattern => keys.iter().filter_map(|k| Some((*k, raw.get(k)?.clone()))).collect(),
        _ => Raw::new(),
    };
    let missing = keys.len() - have.len();
    let keys: Vec<Key> = keys.iter().copied().collect();
    let (next, asked, bytes) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicU64::new(0));
    let (raw, tiles, trouble) = (Mutex::new(have.clone()), Mutex::new(Tiles::new()), Mutex::new(None));
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some(&(z, x, y)) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if control.stopped() || lock(&trouble).is_some() {
                        return;
                    }
                    let body = match have.get(&(z, x, y)) {
                        Some(body) => Ok(body.clone()),
                        None => {
                            control.set(&format!("Loading the map, {} of {missing}", asked.fetch_add(1, Ordering::Relaxed) + 1));
                            let url = pattern.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
                            fetch(net, &url, SQUARE).and_then(|body| {
                                let body = Arc::new(body.unwrap_or_default());
                                let size = body.len() as u64;
                                if bytes.fetch_add(size, Ordering::Relaxed) + size > MOST_BYTES {
                                    return Err(
                                        "This flight needs more of the map than one download may take. Start from the country or the town instead.".into()
                                    );
                                }
                                lock(&raw).insert((z, x, y), body.clone());
                                Ok(body)
                            })
                        }
                    };
                    match body {
                        Ok(body) => {
                            let tile = Arc::new(tile::read(&body));
                            lock(&tiles).insert((z, x, y), tile);
                        }
                        Err(e) => *lock(&trouble) = Some(e),
                    }
                }
            });
        }
    });
    let raw = raw.into_inner().unwrap_or_else(PoisonError::into_inner);
    match &mut *lock(&KEPT) {
        Some((p, kept)) if *p == pattern && weight(kept) + weight(&raw) <= 2 * MOST_BYTES => kept.extend(raw),
        other => *other = Some((pattern, raw)),
    }
    if control.stopped() {
        return Err("Stopped. Nothing was saved.".into());
    }
    match trouble.into_inner().unwrap_or_else(PoisonError::into_inner) {
        Some(e) => Err(e),
        None => Ok(tiles.into_inner().unwrap_or_else(PoisonError::into_inner)),
    }
}

/// How much of the map is remembered, in bytes.
#[cfg(test)]
pub(crate) fn kept() -> u64 {
    lock(&KEPT).as_ref().map_or(0, |(_, raw)| weight(raw))
}

fn scene(net: &(dyn Transport + Sync), film: &Film, keys: &BTreeSet<Key>, control: &Control) -> Result<Scene, String> {
    if let Some(problem) = film.problem() {
        return Err(problem.into());
    }
    let tiles = load(net, keys, control)?;
    Ok(Scene::new(film.look, tiles, &film.title, world(film.lat, film.lon), film.width, film.height))
}

/// One moment of the flight as RGBA, for a preview.
pub fn frame(net: &(dyn Transport + Sync), film: &Film, t: f64, control: &Control) -> Result<Vec<u8>, String> {
    let view = film.view(t);
    let scene = scene(net, film, &view.needs().into_iter().collect(), control)?;
    scene.frame(&view, film.pin(t)).map(tiny_skia::Pixmap::take).ok_or_else(|| "The map could not be drawn.".into())
}

/// The flight as something the exporter can read frames from.
struct Flight {
    film: Film,
    scene: Scene,
    info: MediaInfo,
}

impl MediaSource for Flight {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn video_frame(&self, req: FrameRequest) -> filmcraft_media::Result<Arc<VideoFrame>> {
        let at = self.film.rate.tick_of(self.film.rate.frame_at(req.time.max(Tick::ZERO)));
        let t = at.seconds();
        let drawn = self.scene.frame(&self.film.view(t), self.film.pin(t)).ok_or(MediaError::NoStream("video"))?;
        Ok(Arc::new(VideoFrame::rgba8(drawn.width(), drawn.height(), drawn.take()).with_pts(at)))
    }
    fn audio(&self, _: i64, _: usize, _: u32) -> filmcraft_media::Result<AudioBuffer> {
        Err(MediaError::NoStream("audio"))
    }
}

/// Reserve a name in `dir` that nothing has yet.
fn reserve(dir: &Path, stem: &str) -> Result<(PathBuf, std::fs::File), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("The folder could not be made: {e}"))?;
    for n in 1..10_000 {
        let path = dir.join(if n == 1 { format!("{stem}.mp4") } else { format!("{stem} {n}.mp4") });
        match std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("The film could not be saved: {e}")),
        }
    }
    Err("The film could not be saved: too many files have this name.".into())
}

/// Make the flight and save it in `dir`. Returns the new file.
pub fn film(net: &(dyn Transport + Sync), film: &Film, dir: &Path, control: &Control) -> Result<PathBuf, String> {
    let scene = scene(net, film, &film.squares(), control)?;
    let length = film.rate.tick_of(film.frames());
    let blank = Generator::ColorMatte { color: [0.0, 0.0, 0.0, 1.0] };
    let info = GeneratorSource::new(blank.clone(), film.width, film.height, film.rate, length).info().clone();
    let mut project = Project::new("Map");
    let clip = MediaClip {
        media: MediaRef::Generator(blank),
        info: info.clone(),
        interpret: Default::default(),
        mark_in: None,
        mark_out: None,
        markers: vec![],
        offline: false,
        proxy: None,
        identity: None,
    };
    let item = project.add_item("Map", Label::Iris, ItemKind::Media(Box::new(clip)), None);
    let settings = SequenceSettings { width: film.width, height: film.height, frame_rate: film.rate, ..Default::default() };
    let sequence = project.new_sequence("Map", settings, 1, 1, None);
    let whole = TimeRange::new(Tick::ZERO, length);
    let on_track = project.make_track_item(item, TrackKind::Video, Tick::ZERO, whole, film.rate).ok_or("The film could not be put together.")?;
    project.sequence_mut(sequence).ok_or("The film could not be put together.")?.video_tracks[0].items.push(on_track);

    let words: String = film.title.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = words.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
    let (path, file) = reserve(dir, format!("Map {words}").trim())?;
    let pixels = f64::from(film.width) * f64::from(film.height) / (1920.0 * 1080.0);
    let settings = ExportSettings {
        format: Format::H264,
        path: path.to_string_lossy().into_owned(),
        range: Some(whole),
        include_audio: false,
        // thin moving lines need more than a filmed scene
        bitrate_kbps: (32_000.0 * pixels).clamp(4_000.0, 120_000.0) as u32,
        hardware_encoding: filmcraft_export::HardwareEncoding::Auto,
        // leave room for editing while it draws
        max_threads: std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)) as u32,
        output_file: Some(Arc::new(file)),
        ..Default::default()
    };
    let source: filmcraft_media::SharedSource = Arc::new(Flight { film: film.clone(), scene, info });
    let sources = move |id: ItemId| (id == item).then(|| source.clone());
    let (project, progress) = (Arc::new(project), Progress::default());
    let outcome = std::thread::scope(|scope| {
        let work = scope.spawn(|| filmcraft_export::export(&project, sequence, &settings, &sources, &progress));
        while !work.is_finished() {
            if control.stopped() {
                progress.cancel.store(true, Ordering::Relaxed);
            }
            control.set(&format!("Drawing the flight, {:.0}%", progress.fraction() * 100.0));
            std::thread::sleep(Duration::from_millis(150));
        }
        work.join()
    });
    let failed = match outcome {
        Ok(Ok(_)) if !control.stopped() => return Ok(path),
        _ if control.stopped() => "Stopped. Nothing was saved.".to_owned(),
        Ok(Err(e)) => format!("The film could not be made: {e}"),
        _ => "The film could not be made.".to_owned(),
    };
    let _ = std::fs::remove_file(&path);
    Err(failed)
}
