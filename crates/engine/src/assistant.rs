//! Gradespace Video: the assistant's hands.
//!
//! A [`Study`] is a private copy of the film. [`Study::look`] goes through it on a background
//! thread: it finds the cameras that filmed the same moment (by their sound), lines them up on the
//! copy, writes down what is said and takes still pictures. [`Study::run`] makes changes on a
//! further copy, so each one can be tried before the user sees it. The user's film changes only in
//! [`land`], in one undo step, and only if nobody edited it meanwhile.

use std::collections::BTreeMap;
use std::sync::Arc;

use filmcraft_assistant::{Clip, Line, Material, What};
use filmcraft_audio_dsp::sync::{SyncOptions, find_offset};
use filmcraft_media::MediaKind;
use filmcraft_project::{ClipId, ItemId, ItemKind, Project, Sequence, Track, TrackId, TrackItem, Transcript};
use filmcraft_speech::{Options, Transcriber};
use filmcraft_time::{Tick, TimeRange};
use serde_json::json;

use crate::sync::{self, SyncClip};
use crate::{EngineError, Result, Session};

mod clock;
mod ears;
mod picture;
mod run;
mod stills;
mod words;

pub use clock::When;
pub use ears::{Ears, download_ears, ears};
pub use run::{Done, land};

/// The track the chosen camera shots go on.
pub const MAIN_EDIT: &str = "Main edit";
/// Most cameras compared by their sound.
const MOST_CAMERAS: usize = 12;
/// Most clips listed one by one.
const MOST_CLIPS: usize = 400;
/// A phrase ends at a pause this long (seconds), or after [`PHRASE_WORDS`] words.
const PHRASE_PAUSE: f64 = 0.35;
const PHRASE_WORDS: usize = 14;

pub type Transcripts = BTreeMap<ItemId, Arc<Transcript>>;

fn other(text: impl Into<String>) -> EngineError {
    EngineError::Other(text.into())
}

/// What [`Study::look`] is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Comparing the cameras' sound.
    Match,
    /// Writing down what is said.
    Listen,
    /// Taking still pictures.
    Pictures,
}

/// One camera: everything one track shows of one file.
#[derive(Clone, Debug, PartialEq)]
struct Camera {
    track: TrackId,
    item: ItemId,
    name: String,
}

/// What a clip id of the [`Material`] stands for.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Camera(usize),
    Picture(ClipId),
    /// A title or a layer above the picture.
    Over(ClipId),
    /// Every piece of one file on one audio track.
    Sound(TrackId, ItemId),
    File(ItemId),
}

/// What was done to the copy before anything was proposed: every change builds on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinedUp {
    /// The cameras by name.
    pub cameras: Vec<String>,
    /// The film was empty and was put together from the project's files.
    pub built: bool,
    /// The camera whose sound is kept.
    pub sound_of: Option<String>,
    /// Where moved clips go.
    pub marks: Vec<Mark>,
}

/// Where a suggestion shows on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub on: On,
    pub range: TimeRange,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Track(TrackId),
    /// A new track above the picture.
    Above,
    /// A new track below the sound.
    Below,
    /// Every track.
    All,
}

pub struct Study {
    s: Session,
    /// The project the copy was made from.
    base: Arc<Project>,
    base_sequence: Option<ItemId>,
    targets: BTreeMap<String, Target>,
    cameras: Vec<Camera>,
    lined: Option<LinedUp>,
    material: Material,
    /// Files of the chosen skill that the project did not have.
    lent: Vec<ItemId>,
}

impl std::fmt::Debug for Study {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Study({} clips, {} cameras)", self.material.clips.len(), self.cameras.len())
    }
}

/// A session of its own on `project`, with the same settings and files.
fn copy_of(s: &Session, project: Arc<Project>) -> Session {
    let mut x = Session::new(s.services.clone());
    x.project = project;
    x.state = s.state.clone();
    x.prefs = s.prefs.clone();
    // the study decides itself what to transcribe
    x.prefs.media_analysis.auto_transcribe = false;
    x.media = Arc::new(s.media.apart());
    x
}

/// Moving picture with sound.
fn films(p: &Project, item: ItemId) -> bool {
    p.resolve_media(item).is_some_and(|(_, m, _)| m.info.has_video() && m.info.has_audio() && !matches!(m.info.kind, MediaKind::Still))
}

fn span<'a>(items: impl Iterator<Item = &'a TrackItem>) -> Option<TimeRange> {
    items.fold(None, |r: Option<TimeRange>, i| Some(r.map_or(i.range(), |r| TimeRange::from_bounds(r.start.min(i.start), r.end().max(i.end())))))
}

fn pieces(t: &Track, item: ItemId) -> impl Iterator<Item = &TrackItem> {
    t.items.iter().filter(move |i| i.item == item && i.enabled)
}

/// The audio clips that carry the sound of the picture clip `v`: those linked to it, and every
/// piece of the same recording that runs in step with it.
fn sound_of(q: &Sequence, v: &TrackItem) -> Vec<ClipId> {
    let in_step = |a: &TrackItem| a.item == v.item && a.start - a.source_in == v.start - v.source_in && a.range().overlaps(&v.range());
    let same = |a: &TrackItem| (v.link.is_some() && a.link == v.link) || in_step(a);
    q.audio_tracks.iter().flat_map(|t| &t.items).filter(|a| same(a)).map(|a| a.id).collect()
}

fn heard(q: &Sequence, clip: ClipId) -> bool {
    let solo = q.audio_tracks.iter().any(|t| t.solo);
    q.audio_tracks.iter().any(|t| t.enabled && !t.muted && (t.solo || !solo) && t.items.iter().any(|i| i.id == clip && i.enabled))
}

/// How far speech stands out from the room: the loud parts over the quiet parts, in dB.
fn clearness(audio: &[f32]) -> f64 {
    let mut db: Vec<f64> = audio
        .chunks(sync::ANALYSIS_RATE as usize / 20)
        .map(|c| 10.0 * (c.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / c.len().max(1) as f64).max(1e-9).log10())
        .collect();
    db.sort_by(f64::total_cmp);
    let at = |part: usize| db.get(db.len() * part / 10).copied().unwrap_or(0.0);
    at(9) - at(2)
}

/// Mono sound of a whole media item at the speech model's rate, read a minute at a time.
fn speech_audio(s: &Session, item: ItemId) -> Option<Vec<f32>> {
    let src = s.source(item)?;
    if !src.info().has_audio() {
        return None;
    }
    let rate = filmcraft_speech::SAMPLE_RATE;
    let total = src.info().duration.to_units_floor(i64::from(rate)).max(0) as usize;
    let mut out = Vec::with_capacity(total);
    while out.len() < total {
        let n = (60 * rate as usize).min(total - out.len());
        let part = filmcraft_speech::downmix(&src.audio(out.len() as i64, n, rate).ok()?.channels);
        let short = part.len() < n;
        out.extend(part);
        if short {
            break;
        }
    }
    Some(out)
}

impl Study {
    /// Copy the open film. `known` holds transcripts from an earlier study that were not kept.
    /// With no film open, or an empty one, the videos selected in the Project panel (or all of
    /// them) are what is looked at.
    pub fn new(s: &Session, known: &Transcripts) -> Result<Self> {
        let mut project = s.project.clone();
        let missing: Vec<_> = known.iter().filter(|(i, _)| project.item(**i).is_some() && !project.transcripts.contains_key(i)).collect();
        if !missing.is_empty() {
            let p = Arc::make_mut(&mut project);
            for (i, t) in missing {
                p.transcripts.insert(*i, t.clone());
            }
        }
        let x = copy_of(s, project);
        if x.active_sequence().is_none_or(|q| q.all_tracks().all(|t| t.items.is_empty())) && x.videos().is_empty() {
            return Err(other("Add a video to the project first."));
        }
        Ok(Self {
            s: x,
            base: s.project.clone(),
            base_sequence: s.state.active_sequence,
            targets: BTreeMap::new(),
            cameras: Vec::new(),
            lined: None,
            material: Material::default(),
            lent: Vec::new(),
        })
    }

    /// Bring a skill's files into the copy, so that they can be used. They reach the person's
    /// project only with a change that uses them.
    pub fn lend(&mut self, paths: &[std::path::PathBuf]) -> Result<()> {
        let path_of = |i: &filmcraft_project::ProjectItem| match i.as_media().map(|m| &m.media) {
            Some(filmcraft_project::MediaRef::File { path }) => Some(path.clone()),
            _ => None,
        };
        let known: Vec<String> = self.s.project.items.values().filter_map(path_of).collect();
        let new: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| !known.contains(p)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let before: Vec<ItemId> = self.s.project.items.keys().copied().collect();
        self.s.execute("file.import", json!({"paths": new, "imageSequence": false}))?;
        self.lent = self.s.project.items.keys().copied().filter(|i| !before.contains(i)).collect();
        self.s.history.clear();
        Ok(())
    }

    /// A copy to work on in another thread: a session cannot be shared between threads.
    pub fn fork(&self) -> Self {
        Self {
            s: copy_of(&self.s, self.s.project.clone()),
            base: self.base.clone(),
            base_sequence: self.base_sequence,
            targets: self.targets.clone(),
            cameras: self.cameras.clone(),
            lined: self.lined.clone(),
            material: self.material.clone(),
            lent: self.lent.clone(),
        }
    }

    /// Whether the film is still the one this was made from, so changes can be brought in.
    pub fn fits(&self, s: &Session) -> bool {
        s.state.active_sequence == self.base_sequence && (Arc::ptr_eq(&s.project, &self.base) || s.project == self.base)
    }

    pub fn material(&self) -> &Material {
        &self.material
    }

    pub fn lined_up(&self) -> Option<&LinedUp> {
        self.lined.as_ref()
    }

    /// Everything transcribed so far, for the next study. A lent file is left out: outside this
    /// copy its number may come to mean another file.
    pub fn transcripts(&self) -> Transcripts {
        self.s.project.transcripts.iter().filter(|(i, _)| !self.lent.contains(i)).map(|(i, t)| (*i, t.clone())).collect()
    }

    /// Whether some of the film's sound still has to be written down.
    pub fn needs_ears(&self) -> bool {
        let p = &self.s.project;
        match self.s.active_sequence().filter(|q| q.all_tracks().any(|t| !t.items.is_empty())) {
            Some(q) => q
                .audio_tracks
                .iter()
                .flat_map(|t| &t.items)
                .any(|i| i.enabled && p.resolve_media(i.item).is_some_and(|(root, m, _)| m.info.has_audio() && !p.transcripts.contains_key(&root))),
            None => self.s.videos().iter().any(|i| films(p, *i) && !p.transcripts.contains_key(i)),
        }
    }

    /// Go through the film. `watch` is told the step and the part of it done, and answers whether
    /// to go on; `ears` is the speech model, or why there is none.
    pub fn look(&mut self, ears: std::result::Result<&dyn Transcriber, String>, options: &Options, watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<()> {
        if self.s.active_sequence().is_none_or(|q| q.all_tracks().all(|t| t.items.is_empty())) {
            self.build(watch)?;
        } else {
            self.line_up(watch)?;
        }
        let no_words = match ears {
            Ok(ears) => self.listen(ears, options, watch)?,
            Err(why) => self.needs_ears().then_some(why),
        };
        self.describe(no_words)?;
        self.material.stills = self.pictures(watch)?;
        Ok(())
    }

    /// Put a film together from the project's videos: those with the same sound on top of each
    /// other, lined up. With nothing in common they go one after another.
    fn build(&mut self, watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<()> {
        let mut videos = self.s.videos();
        videos.truncate(MOST_CAMERAS);
        let clips: Vec<SyncClip> = videos.iter().filter(|i| films(&self.s.project, **i)).filter_map(|i| sync::project_clip(&self.s.project, *i)).collect();
        let found = self.compare(&clips, watch)?;
        let name = "Film";
        if found.offsets.len() < 2 {
            let ids: Vec<u64> = videos.iter().map(|i| i.0).collect();
            self.s.execute("file.newSequence", json!({"name": name, "fromItems": ids, "video": 1, "audio": 1}))?;
            self.lined = Some(LinedUp { built: true, ..LinedUp::default() });
            return Ok(());
        }
        let first = found.offsets.iter().map(|o| o.1).min().unwrap_or_default();
        let item = |i: usize| clips.get(i).map(|c| c.item).ok_or_else(|| other("a video is missing"));
        // the picture size and rate of the longest one
        let lead = item(found.reference)?;
        self.s.execute("file.newSequence", json!({"name": name, "fromItem": lead.0, "video": 1, "audio": 1}))?;
        let rate = self.s.sequence_rate();
        let lead_start = found.offsets.iter().find(|o| o.0 == found.reference).map_or(Tick::ZERO, |o| rate.snap_nearest(o.1 - first));
        self.s.edit_sequence("Line Up", |q, _, _| {
            for i in q.all_tracks_mut().flat_map(|t| &mut t.items) {
                i.start = lead_start;
            }
            Ok(())
        })?;
        for (i, at) in found.offsets.iter().filter(|o| o.0 != found.reference) {
            self.s.execute("timeline.place", json!({"item": item(*i)?.0, "track": "new", "audioTrack": "new", "time": rate.snap_nearest(*at - first).0}))?;
        }
        self.fit_to_frame()?;
        if let Some(q) = self.s.active_sequence() {
            self.cameras = q.video_tracks.iter().filter_map(|t| t.items.first().map(|i| Camera { track: t.id, item: i.item, name: i.name.clone() })).collect();
        }
        let sound_of = clips.get(found.clearest).and_then(|c| self.cameras.iter().find(|k| k.item == c.item)).cloned();
        if let Some(k) = &sound_of {
            self.only_hear(k)?;
        }
        self.lined = Some(LinedUp {
            cameras: self.cameras.iter().map(|c| c.name.clone()).collect(),
            built: true,
            sound_of: sound_of.map(|k| k.name),
            marks: Vec::new(),
        });
        Ok(())
    }

    /// Scale clips of another size to the film's frame.
    fn fit_to_frame(&mut self) -> Result<()> {
        let project = self.s.project.clone();
        self.s.edit_sequence("Fit to Frame", |q, _, _| {
            let frame = (q.settings.width, q.settings.height);
            for i in q.video_tracks.iter_mut().flat_map(|t| &mut t.items) {
                i.scale_to_frame |= project.source_size(i.item).is_some_and(|size| size != frame);
            }
            Ok(())
        })
    }

    /// Find the cameras of the film and move them so their sound matches.
    fn line_up(&mut self, watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<()> {
        let q = self.s.active_sequence().ok_or(EngineError::NoSequence)?;
        let mut groups: Vec<(Camera, TimeRange, TrackItem)> = Vec::new();
        for t in q.video_tracks.iter().filter(|t| t.name != MAIN_EDIT) {
            let mut seen: Vec<ItemId> = Vec::new();
            for i in t.items.iter().filter(|i| i.enabled && films(&self.s.project, i.item)) {
                if seen.contains(&i.item) {
                    continue;
                }
                seen.push(i.item);
                let plain = |p: &&TrackItem| p.speed == 1.0 && !p.reverse && p.frame_hold.is_none();
                if let (Some(range), Some(longest)) = (span(pieces(t, i.item)), pieces(t, i.item).filter(plain).max_by_key(|p| p.duration)) {
                    groups.push((Camera { track: t.id, item: i.item, name: i.name.clone() }, range, longest.clone()));
                }
            }
        }
        // a camera shares at least half its time with one on another track
        let shares = |a: &(Camera, TimeRange, TrackItem)| {
            groups.iter().any(|b| {
                let both = a.1.end().min(b.1.end()) - a.1.start.max(b.1.start);
                a.0.track != b.0.track && a.0.item != b.0.item && both.0 * 2 >= a.1.duration.min(b.1.duration).0
            })
        };
        let mut cams: Vec<_> = groups.iter().filter(|g| shares(g)).cloned().collect();
        cams.sort_by_key(|g| std::cmp::Reverse(g.2.duration));
        cams.truncate(MOST_CAMERAS);
        if cams.len() < 2 {
            return Ok(());
        }
        let clips: Vec<SyncClip> = cams.iter().map(|g| sync::timeline_clip(&self.s.project, &g.2)).collect();
        let found = self.compare(&clips, watch)?;
        if found.offsets.len() < 2 {
            return Ok(());
        }
        let q = self.s.active_sequence().ok_or(EngineError::NoSequence)?;
        let rate = q.settings.frame_rate;
        let origin = cams.get(found.reference).map_or(Tick::ZERO, |g| g.2.start);
        let mut moves: Vec<(ClipId, Tick)> = Vec::new();
        let mut off = false;
        for (i, at) in &found.offsets {
            let Some((cam, _, piece)) = cams.get(*i) else { continue };
            self.cameras.push(cam.clone());
            let delta = rate.snap_nearest(origin + *at) - piece.start;
            if delta.abs() <= rate.frame_duration() {
                continue;
            }
            off = true;
            moves.push((piece.id, delta));
            moves.extend(sound_of(q, piece).into_iter().map(|a| (a, delta)));
        }
        // in track order, as the user sees them
        let place = |t: TrackId| q.video_tracks.iter().position(|x| x.id == t);
        self.cameras.sort_by_key(|c| place(c.track));
        if !off {
            return Ok(());
        }
        // only a clip that is alone on its track can move without pushing into another
        let movable = |id: ClipId| q.all_tracks().find(|t| t.item(id).is_some()).is_some_and(|t| !t.locked && t.items.len() == 1);
        if !moves.iter().all(|m| movable(m.0)) {
            return Err(other("The cameras are not lined up, and other clips or a locked track are in the way. Put each camera on a track of its own first."));
        }
        let start_of = |id: ClipId| q.find_item(id).map_or(Tick::ZERO, |(_, i)| i.start);
        let early = moves.iter().map(|(id, d)| start_of(*id) + *d).min().unwrap_or_default().min(Tick::ZERO);
        if early < Tick::ZERO && (!q.caption_tracks.is_empty() || q.all_tracks().any(|t| t.locked)) {
            return Err(other("The cameras are not lined up, and there is no room before the first one. Move the whole film later first."));
        }
        let several = self.cameras.iter().filter(|c| self.hears(c)).count() > 1;
        self.s.edit_sequence("Line Up", |q, _, _| {
            for i in q.all_tracks_mut().flat_map(|t| &mut t.items) {
                let d = moves.iter().find(|m| m.0 == i.id).map_or(Tick::ZERO, |m| m.1);
                i.start = i.start + d - early;
            }
            for tr in q.all_tracks_mut().flat_map(|t| &mut t.transitions) {
                tr.start -= early;
            }
            for m in &mut q.markers {
                m.start -= early;
            }
            Ok(())
        })?;
        let best = cams.get(found.clearest).map(|g| g.0.clone()).filter(|_| several);
        if let Some(k) = &best {
            self.only_hear(k)?;
        }
        let q = self.s.active_sequence().ok_or(EngineError::NoSequence)?;
        let moved = q.all_tracks().flat_map(|t| t.items.iter().map(move |i| (t.id, i))).filter(|(_, i)| moves.iter().any(|m| m.0 == i.id));
        let marks = moved.map(|(t, i)| Mark { on: On::Track(t), range: i.range(), text: i.name.clone() }).collect();
        self.lined = Some(LinedUp { cameras: self.cameras.iter().map(|c| c.name.clone()).collect(), built: false, sound_of: best.map(|k| k.name), marks });
        Ok(())
    }

    /// Match every clip's sound to the longest one's.
    fn compare(&self, clips: &[SyncClip], watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<Matched> {
        let mut m = Matched::default();
        let Some(reference) = (0..clips.len()).max_by_key(|i| (clips.get(*i).map(|c| c.range.duration), std::cmp::Reverse(*i))) else { return Ok(m) };
        m.reference = reference;
        let hear = |i: usize| clips.get(i).and_then(|c| sync::clip_audio(&self.s, c));
        let Some(lead) = hear(reference) else { return Ok(m) };
        m.offsets.push((reference, Tick::ZERO));
        m.clearest = reference;
        let mut best = clearness(&lead);
        for i in (0..clips.len()).filter(|i| *i != reference) {
            if !watch(Step::Match, i as f64 / clips.len() as f64) {
                return Err(other("stopped"));
            }
            let Some(audio) = hear(i) else { continue };
            let Some(r) = find_offset(&lead, &audio, sync::ANALYSIS_RATE, &SyncOptions::default()).filter(|r| r.reliable()) else { continue };
            m.offsets.push((i, Tick::from_units(r.lag, i64::from(sync::ANALYSIS_RATE))));
            let clear = clearness(&audio);
            if clear > best {
                (best, m.clearest) = (clear, i);
            }
        }
        Ok(m)
    }

    fn hears(&self, c: &Camera) -> bool {
        self.s.active_sequence().is_some_and(|q| q.track(c.track).is_some_and(|t| pieces(t, c.item).any(|v| sound_of(q, v).iter().any(|a| heard(q, *a)))))
    }

    /// Keep the sound of one camera ([`run::only_hear`]).
    fn only_hear(&mut self, keep: &Camera) -> Result<()> {
        run::only_hear(&mut self.s, &self.cameras, keep)
    }

    /// Write down what is said. Returns why there are no words, if that is not silence.
    fn listen(&mut self, ears: &dyn Transcriber, options: &Options, watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<Option<String>> {
        let q = self.s.active_sequence().ok_or(EngineError::NoSequence)?;
        let p = &self.s.project;
        // a sound file counts only where no picture's own sound is heard, so music under speech is
        // not written down
        let shown: Vec<ClipId> = q.video_tracks.iter().flat_map(|t| &t.items).flat_map(|v| sound_of(q, v)).collect();
        let playing: Vec<&TrackItem> = q.audio_tracks.iter().flat_map(|t| &t.items).filter(|i| heard(q, i.id)).collect();
        let covered = |i: &TrackItem| playing.iter().any(|o| shown.contains(&o.id) && o.range().overlaps(&i.range()));
        let mut wanted: Vec<ItemId> = Vec::new();
        for i in playing.iter().filter(|i| shown.contains(&i.id) || !covered(i)) {
            if let Some((root, m, _)) = p.resolve_media(i.item)
                && m.info.has_audio()
                && !p.transcripts.contains_key(&root)
                && !wanted.contains(&root)
            {
                wanted.push(root);
            }
        }
        let mut done: Vec<(ItemId, Arc<Transcript>)> = Vec::new();
        let count = wanted.len().max(1) as f64;
        for (n, item) in wanted.into_iter().enumerate() {
            let Some(audio) = speech_audio(&self.s, item) else { continue };
            let mut part = |f: f32, _: &str| watch(Step::Listen, (n as f64 + f64::from(f)) / count);
            match ears.transcribe(&audio, options, &mut part) {
                Ok(mut t) => {
                    t.normalize();
                    done.push((item, Arc::new(t)));
                }
                Err(filmcraft_speech::SpeechError::Cancelled) => return Err(other("stopped")),
                Err(e) => return Ok(Some(format!("the speech could not be written down: {e}"))),
            }
        }
        if !done.is_empty() {
            self.s.edit("Transcribe", |p, _| {
                p.transcripts.extend(done);
                Ok(())
            })?;
        }
        Ok(None)
    }

    /// Fill in everything of the material but the stills.
    fn describe(&mut self, no_words: Option<String>) -> Result<()> {
        let q = self.s.active_sequence().ok_or(EngineError::NoSequence)?;
        let p = &self.s.project;
        let mut m = Material {
            seconds: q.duration().seconds(),
            width: q.settings.width,
            height: q.settings.height,
            fps: q.settings.frame_rate.as_f64(),
            no_words,
            captions: picture::captions_note(q),
            ..Material::default()
        };
        let mut targets = BTreeMap::new();
        let mut add = |target: Target, name: &str, what: What, track: &str, r: TimeRange, sound: &[ClipId], note: String| {
            let file = matches!(what, What::File { .. });
            let heard =
                span(q.all_tracks().flat_map(|t| &t.items).filter(|i| sound.contains(&i.id) && heard(q, i.id))).map(|r| (r.start.seconds(), r.end().seconds()));
            let id = format!("{}{}", if file { "F" } else { "C" }, targets.len() + 1);
            m.clips.push(Clip { id: id.clone(), name: name.into(), what, track: track.into(), start: r.start.seconds(), end: r.end().seconds(), heard, note });
            targets.insert(id, target);
        };
        for (n, c) in self.cameras.iter().enumerate() {
            if let Some(t) = q.track(c.track)
                && let Some(r) = span(pieces(t, c.item))
            {
                add(Target::Camera(n), &c.name, What::Camera, &t.name, r, &pieces(t, c.item).flat_map(|v| sound_of(q, v)).collect::<Vec<_>>(), String::new());
            }
        }
        let camera = |t: TrackId, i: ItemId| self.cameras.iter().any(|c| c.track == t && c.item == i);
        let mut with_picture: Vec<ClipId> = Vec::new();
        for t in &q.video_tracks {
            for i in t.items.iter().filter(|i| i.enabled) {
                let sound = sound_of(q, i);
                if t.enabled && !camera(t.id, i.item) && with_picture.len() < MOST_CLIPS {
                    let made = p.item(i.item).map(|x| &x.kind);
                    let title = matches!(made, Some(ItemKind::Graphic { .. })).then(|| picture::title_of(i, q.settings.height)).flatten();
                    if i.name == picture::WORDS {
                        add(Target::Over(i.id), &i.name, What::Layer, &t.name, i.range(), &[], "the words as they are said".into());
                    } else if let Some((text, place)) = title {
                        let note = format!("says {}, place {}", serde_json::Value::from(text), format!("{place:?}").to_lowercase());
                        add(Target::Over(i.id), &i.name, What::Title, &t.name, i.range(), &[], note);
                    } else if picture::is_adjustment(p, i) {
                        add(Target::Over(i.id), &i.name, What::Layer, &t.name, i.range(), &[], String::new());
                    } else {
                        let note = if (i.speed - 1.0).abs() > 0.004 { format!("at {:.0} per cent speed", i.speed * 100.0) } else { String::new() };
                        add(Target::Picture(i.id), &i.name, What::Picture, &t.name, i.range(), &sound, note);
                    }
                }
                with_picture.extend(sound);
            }
        }
        for t in &q.audio_tracks {
            let mut seen: Vec<ItemId> = Vec::new();
            for i in t.items.iter().filter(|i| i.enabled && !with_picture.contains(&i.id)) {
                if !seen.contains(&i.item) {
                    seen.push(i.item);
                    let r = span(pieces(t, i.item)).unwrap_or(i.range());
                    add(Target::Sound(t.id, i.item), &i.name, What::Sound, &t.name, r, &pieces(t, i.item).map(|i| i.id).collect::<Vec<_>>(), String::new());
                }
            }
        }
        let used: Vec<ItemId> = q.all_tracks().flat_map(|t| &t.items).filter_map(|i| p.resolve_media(i.item)).map(|r| r.0).collect();
        for (id, item) in p.items.iter().filter(|(id, _)| !used.contains(id)).take(MOST_CLIPS) {
            if let Some(media) = item.as_media().filter(|m| !m.offline) {
                let length = crate::commands::full_duration(&self.s, item);
                add(Target::File(*id), &item.name, What::File { picture: media.info.has_video() }, "", TimeRange::new(Tick::ZERO, length), &[], String::new());
            }
        }
        m.lines = phrases(&crate::transcript::sequence_words(&self.s));
        self.targets = targets;
        self.material = m;
        Ok(())
    }
}

/// How clips' sounds match: each matching clip with where it starts against the reference.
#[derive(Default)]
struct Matched {
    reference: usize,
    offsets: Vec<(usize, Tick)>,
    clearest: usize,
}

/// Words as short phrases, so that a cut between two lines falls between two words.
fn phrases(words: &[filmcraft_edit::transcript::SeqWord]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut count = 0;
    let mut ended = true;
    for w in words {
        let (start, end) = (w.start.seconds(), w.end.seconds());
        match out.last_mut().filter(|l| !ended && count < PHRASE_WORDS && l.speaker == w.speaker && start - l.end < PHRASE_PAUSE) {
            Some(l) => {
                l.text.push(' ');
                l.text.push_str(w.text.trim());
                l.end = l.end.max(end);
                count += 1;
            }
            None => {
                out.push(Line { start, end, speaker: w.speaker.clone(), text: w.text.trim().to_owned() });
                count = 1;
            }
        }
        ended = w.text.trim_end().ends_with(['.', '?', '!', '。', '؟']);
    }
    out
}

impl Session {
    /// The moving pictures selected in the Project panel, or all of the project's when none is.
    fn videos(&self) -> Vec<ItemId> {
        let moving = |i: &ItemId| {
            self.project.item(*i).and_then(|i| i.as_media()).is_some_and(|m| m.info.has_video() && !m.offline && !matches!(m.info.kind, MediaKind::Still))
        };
        let picked: Vec<ItemId> = self.state.project_selection.iter().copied().filter(moving).collect();
        if picked.is_empty() { self.project.items.keys().copied().filter(moving).collect() } else { picked }
    }
}

#[cfg(test)]
mod tests;
