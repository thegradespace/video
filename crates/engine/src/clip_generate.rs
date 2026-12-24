//! Gradespace Video: what the Generate panel needs from one timeline clip, and where its results go.
//!
//! A clip is sent as it looks in the film, with its own framing and effects but without the other
//! tracks, captions and sound: [`last_frame`] and [`ClipFilm`]. A result never replaces anything
//! ([`land`]): it goes in free space after the clip, or on a new track just above the clip's own,
//! so a look or film bars on a higher track still cover it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use filmcraft_project::{ClipId, ItemId, Project, TrackItem};
use filmcraft_time::{Tick, TimeRange};
use serde_json::json;

use crate::media_pool::PoolProvider;
use crate::{EngineError, Result, Session};

fn other(text: &str) -> EngineError {
    EngineError::Other(text.into())
}

/// The one picture clip that is selected (its linked sound may be selected with it).
pub fn selected(s: &Session) -> Option<&TrackItem> {
    let q = s.active_sequence()?;
    let mut picked = q.video_tracks.iter().flat_map(|t| &t.items).filter(|i| s.state.selection.contains(&i.id));
    picked.next().filter(|_| picked.next().is_none())
}

/// The project with nothing but `clip` in the open sequence.
fn alone(s: &Session, clip: ClipId) -> Result<(Arc<Project>, ItemId, TrackItem)> {
    let seq = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
    let mut project = (*s.project).clone();
    let q = project.sequence_mut(seq).ok_or(EngineError::NoSequence)?;
    let item = q.video_tracks.iter().flat_map(|t| &t.items).find(|i| i.id == clip).cloned().ok_or_else(|| other("the clip is no longer in the film"))?;
    if !item.enabled {
        return Err(other("the clip is switched off"));
    }
    for t in &mut q.video_tracks {
        t.items.retain(|i| i.id == clip);
        t.transitions.clear();
        t.enabled = true;
    }
    for t in &mut q.audio_tracks {
        t.items.clear();
        t.transitions.clear();
    }
    q.caption_tracks.clear();
    Ok((Arc::new(project), seq, item))
}

/// The clip's last frame as a JPEG, at most `longest` pixels on its longer side.
pub fn last_frame(s: &Session, clip: ClipId, longest: u32) -> Result<Vec<u8>> {
    let (project, seq, item) = alone(s, clip)?;
    let q = project.sequence(seq).ok_or(EngineError::NoSequence)?;
    let rate = q.settings.frame_rate;
    let at = rate.tick_of((rate.frame_at(item.end() - Tick(1))).max(0)).max(item.start);
    let scale = (longest as f32 / q.settings.width.max(q.settings.height).max(1) as f32).min(1.0);
    let provider = s.media.full_res_provider(project.clone(), s.services.clone());
    let _ = filmcraft_media::pending::take();
    let options = filmcraft_render::RenderOptions { scale, captions: false, ..Default::default() };
    let image = filmcraft_render::render_sequence(&project, seq, at, options, &provider);
    if filmcraft_media::pending::take() {
        return Err(other("the frame is still loading; try again in a moment"));
    }
    filmcraft_export::still::encode(&image, filmcraft_export::still::StillFormat::Jpeg, 8).map_err(|e| EngineError::Other(e.to_string()))
}

/// How large the film of a clip may be.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Pixels on the longer side.
    pub longest: u32,
    pub kbps: u32,
}

/// One clip, ready to be written as a silent H.264 film on another thread.
pub struct ClipFilm {
    project: Arc<Project>,
    seq: ItemId,
    range: TimeRange,
    provider: PoolProvider,
}

impl std::fmt::Debug for ClipFilm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClipFilm({:?})", self.range)
    }
}

impl ClipFilm {
    pub fn new(s: &Session, clip: ClipId) -> Result<Self> {
        let (project, seq, item) = alone(s, clip)?;
        let provider = s.media.full_res_provider(project.clone(), s.services.clone()).own_sources();
        Ok(Self { project, seq, range: TimeRange::new(item.start, item.duration), provider })
    }

    pub fn seconds(&self) -> f64 {
        self.range.duration.seconds()
    }

    /// Write the film to `path`, a new file in a folder of the caller's. `watch` is told the part
    /// done (0..1) and answers whether to go on.
    pub fn write(self, path: &Path, limits: Limits, watch: &dyn Fn(f64) -> bool) -> Result<()> {
        let q = self.project.sequence(self.seq).ok_or(EngineError::NoSequence)?;
        let (w, h) = (q.settings.width.max(1), q.settings.height.max(1));
        let shrink = (f64::from(limits.longest) / f64::from(w.max(h))).min(1.0);
        let even = |n: u32| ((f64::from(n) * shrink / 2.0).round() as u32 * 2).max(16);
        let settings = filmcraft_export::ExportSettings {
            format: filmcraft_export::Format::H264,
            path: path.to_string_lossy().into_owned(),
            range: Some(self.range),
            include_audio: false,
            bitrate_kbps: limits.kbps,
            frame_size: Some((even(w), even(h))),
            sdr: true,
            // leave room for editing meanwhile
            max_threads: std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)) as u32,
            ..Default::default()
        };
        let progress = filmcraft_export::Progress::default();
        let mut stopped = false;
        let outcome = std::thread::scope(|scope| {
            let work = scope.spawn(|| filmcraft_export::export(&self.project, self.seq, &settings, &self.provider, &progress));
            while !work.is_finished() {
                if !watch(progress.fraction().into()) {
                    stopped = true;
                    progress.cancel.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            work.join()
        });
        match outcome {
            _ if stopped => Err(other("stopped")),
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(EngineError::Other(e.to_string())),
            Err(_) => Err(other("the clip could not be written")),
        }
    }
}

/// How a result belongs to the clip it was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Goes on where the clip ends.
    After,
    /// Light on black, laid over the clip.
    Over,
    /// The clip in a new version, on top of it.
    Instead,
    /// Sound under the clip.
    Sound,
}

/// Put the finished `item` with `clip`, as one undo step. Returns the new clip, and whether an
/// [`Fit::After`] had to go above what follows because there was no free space.
pub fn land(s: &mut Session, item: ItemId, clip: ClipId, fit: Fit) -> Result<(ClipId, bool)> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let gone = || other("the clip it was made for is no longer in the film");
    let index = q.video_tracks.iter().position(|t| t.items.iter().any(|i| i.id == clip)).ok_or_else(gone)?;
    let track = &q.video_tracks[index];
    let it = track.item(clip).ok_or_else(gone)?.clone();
    let media = s.project.item(item).ok_or_else(|| other("the new file is not in the project"))?;
    let full = crate::commands::full_duration(s, media);
    // the first frame of a continuation is the clip's last one again
    let skip = if fit == Fit::After { media.frame_rate().frame_duration() } else { Tick::ZERO };
    let length = Tick((full - skip).0.max(1));
    let (time, duration) = match fit {
        Fit::After => (it.end(), length),
        _ => (it.start, length.min(it.duration)),
    };
    let blocked = track.locked || track.items.iter().any(|i| i.start < time + duration && i.end() > time);
    let track_id = track.id;
    s.edit_group(
        match fit {
            Fit::After => "Extend Clip",
            Fit::Over => "Lay Effect Over Clip",
            Fit::Instead => "Change Clip",
            Fit::Sound => "Add Matching Sound",
        },
        |s| {
            let mut p = json!({"item": item.0, "time": time.0, "duration": duration.0, "sourceIn": skip.0});
            if fit == Fit::Sound {
                p["audioTrack"] = json!("new");
                p["video"] = json!(false);
            } else {
                let on = if fit == Fit::After && !blocked {
                    track_id.0
                } else {
                    let added = crate::sequence_tools::add_tracks(s, &json!({"video": 1, "videoAfter": index + 1}))?;
                    added["video"][0].as_u64().ok_or_else(|| other("no track could be added"))?
                };
                p["track"] = json!(on);
                p["audio"] = json!(false);
            }
            let placed = s.execute("timeline.place", p)?["clips"][0].as_u64().map(ClipId).ok_or_else(|| other("the clip was not placed"))?;
            if fit == Fit::Over {
                s.execute("effects.setParam", json!({"clip": placed.0, "effect": "opacity", "param": "blend", "value": "Screen"}))?;
            }
            Ok((placed, fit == Fit::After && blocked))
        },
    )
}

#[cfg(test)]
#[path = "clip_generate_tests.rs"]
mod tests;
