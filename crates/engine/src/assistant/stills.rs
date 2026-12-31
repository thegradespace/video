//! Still pictures of each clip on its own, so every camera is seen at the same moments.

use std::sync::Arc;

use filmcraft_assistant::{MAX_STILLS, STILL_SIDE, Still};
use filmcraft_project::{ItemId, Project, TrackItem, TrackKind};
use filmcraft_time::{Tick, TimeRange};

use super::{Step, Study, Target, other, pieces};
use crate::media_pool::PoolProvider;
use crate::{EngineError, Result};

/// Most stills spent on files that are not in the film, one each.
const MOST_FILES: usize = 12;
/// Closest together that stills of one clip are taken (seconds).
const CLOSEST: f64 = 2.0;

/// A still to take: the clip's id, the time in the film, and what to draw.
struct Shot {
    id: String,
    at: Tick,
    clip: TrackItem,
}

impl Study {
    pub(super) fn pictures(&self, watch: &mut dyn FnMut(Step, f64) -> bool) -> Result<Vec<Still>> {
        let seq = self.s.state.active_sequence.ok_or(EngineError::NoSequence)?;
        let mut project = (*self.s.project).clone();
        let mut shots = self.files(&mut project);
        let room = MAX_STILLS - shots.len();
        // take them further apart until they fit
        let mut step = CLOSEST;
        let mut film = self.moments(step);
        while film.len() > room && step < self.material.seconds {
            step *= 1.25;
            film = self.moments(step);
        }
        if film.len() > room {
            let all = film.len();
            film = film.into_iter().enumerate().filter(|(i, _)| i * room / all != (i + 1) * room / all).map(|(_, s)| s).collect();
        }
        film.append(&mut shots);
        let count = film.len().max(1) as f64;
        let mut out = Vec::with_capacity(film.len());
        for (n, shot) in film.into_iter().enumerate() {
            if !watch(Step::Pictures, n as f64 / count) {
                return Err(other("stopped"));
            }
            if let Some(jpeg) = self.still(&project, seq, &shot) {
                out.push(Still { clip: shot.id, at: (shot.at.seconds() * 10.0).round().max(0.0) as u32, jpeg });
            }
        }
        Ok(out)
    }

    /// The moments to take when stills are `step` seconds apart: at least one of every clip.
    fn moments(&self, step: f64) -> Vec<Shot> {
        let Some(q) = self.s.active_sequence() else { return Vec::new() };
        let rate = q.settings.frame_rate;
        let mut out = Vec::new();
        for (id, target) in &self.targets {
            let found: Vec<&TrackItem> = match target {
                Target::Camera(n) => self.cameras.get(*n).and_then(|c| q.track(c.track).map(|t| pieces(t, c.item).collect())).unwrap_or_default(),
                Target::Picture(c) => q.find_item(*c).map(|(_, i)| i).into_iter().collect(),
                Target::Sound(..) | Target::File(_) | Target::Over(_) => continue,
            };
            // titles and colour mattes are described by their names
            let found: Vec<&TrackItem> = found.into_iter().filter(|i| self.shows_something(i.item)).collect();
            let before = out.len();
            let mut at = step / 2.0;
            while at < self.material.seconds {
                let t = rate.snap(Tick::from_seconds_f64(at));
                if let Some(i) = found.iter().find(|i| i.range().contains(t)) {
                    out.push(Shot { id: id.clone(), at: t, clip: (*i).clone() });
                }
                at += step;
            }
            if out.len() == before
                && let Some(i) = found.iter().max_by_key(|i| i.duration)
            {
                let middle = rate.snap(Tick(i.start.0 + i.duration.0 / 2)).max(i.start);
                out.push(Shot { id: id.clone(), at: middle, clip: (*i).clone() });
            }
        }
        out.sort_by_key(|s| s.at);
        out
    }

    fn shows_something(&self, item: ItemId) -> bool {
        let p = &self.s.project;
        p.sequence(item).is_some() || p.resolve_media(item).is_some_and(|(_, m, _)| m.info.has_video() && !m.offline)
    }

    /// The middle of each video or photo that is not in the film.
    fn files(&self, project: &mut Project) -> Vec<Shot> {
        let rate = self.s.sequence_rate();
        let mut out = Vec::new();
        for (id, target) in &self.targets {
            let Target::File(item) = target else { continue };
            if out.len() >= MOST_FILES || !self.shows_something(*item) {
                continue;
            }
            let length = project.item(*item).map_or(Tick::ZERO, |i| i.duration()).max(rate.frame_duration());
            if let Some(mut clip) = project.make_track_item(*item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, length), rate) {
                let frame = self.s.active_sequence().map_or((1920, 1080), |q| (q.settings.width, q.settings.height));
                let size = project.source_size(*item).unwrap_or(frame);
                for e in &mut clip.effects {
                    filmcraft_project::resolve_auto_points(e, frame, size);
                }
                clip.scale_to_frame = size != frame;
                out.push(Shot { id: id.clone(), at: rate.snap(Tick(length.0 / 2)), clip });
            }
        }
        out
    }

    /// One clip drawn alone, as a JPEG. `None` when it cannot be read.
    fn still(&self, project: &Project, seq: ItemId, shot: &Shot) -> Option<Vec<u8>> {
        let mut p = project.clone();
        let q = p.sequence_mut(seq)?;
        for t in &mut q.video_tracks {
            t.items.clear();
            t.transitions.clear();
        }
        for t in &mut q.audio_tracks {
            t.items.clear();
            t.transitions.clear();
        }
        q.caption_tracks.clear();
        let t = q.video_tracks.first_mut()?;
        t.enabled = true;
        t.items.push(shot.clip.clone());
        let scale = (STILL_SIDE as f32 / q.settings.width.max(q.settings.height).max(1) as f32).min(1.0);
        let p = Arc::new(p);
        let provider: PoolProvider = self.s.media.full_res_provider(p.clone(), self.s.services.clone());
        let _ = filmcraft_media::pending::take();
        let options = filmcraft_render::RenderOptions { scale, captions: false, ..Default::default() };
        let image = filmcraft_render::render_sequence(&p, seq, shot.at, options, &provider);
        if filmcraft_media::pending::take() {
            return None;
        }
        filmcraft_export::still::encode(&image, filmcraft_export::still::StillFormat::Jpeg, 8).ok()
    }
}
