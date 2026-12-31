//! Making the changes, on a copy.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use filmcraft_assistant::{Edge, Edit, Lane, Place, Range, Shot, sounds};
use filmcraft_project::{ClipId, ItemId, ParamValue, Project, Sequence, Track, TrackId, TrackItem};
use filmcraft_time::{FrameRate, Tick, TimeRange};
use serde_json::json;

use super::clock::{Clock, Shift, When};
use super::picture::{Set, is_adjustment, look_name};
use super::{Camera, MAIN_EDIT, Mark, On, Study, Target, copy_of, heard, other, pieces, sound_of, span};
use crate::{EngineError, Result, Session};

/// A dissolve may name its cut this far off (seconds).
const NEAR_CUT: f64 = 0.25;
/// Speech closer together than this keeps the music down (seconds).
const SAME_SPEECH: f64 = 1.0;

/// The film with changes made.
#[derive(Clone, Debug)]
pub struct Done {
    project: Arc<Project>,
    sequence: ItemId,
    /// For each change, in the order given: why it could not be made.
    pub failed: Vec<Option<String>>,
    /// Where the moments of the film went.
    pub when: When,
}

/// Put the changed film in place of the open one, as one undo step. Refused when the film was
/// edited after `study` was made.
pub fn land(s: &mut Session, study: &Study, done: &Done, label: &str) -> Result<()> {
    if !study.fits(s) {
        return Err(other("The film has changed since these suggestions were made. Ask again to get suggestions for the film as it is now."));
    }
    s.edit(label, |p, st| {
        *p = (*done.project).clone();
        st.active_sequence = Some(done.sequence);
        if !st.open_sequences.contains(&done.sequence) {
            st.open_sequences.push(done.sequence);
        }
        st.selection.clear();
        st.transition_selection.clear();
        st.edit_points.clear();
        Ok(())
    })?;
    s.fix_state();
    Ok(())
}

/// The order changes are made in: what takes away first, then the frame, what adds clips, what
/// changes the film's times, and last what depends on the times that come out.
fn turn(e: &Edit) -> u8 {
    match e {
        Edit::TakeOut { .. } | Edit::ChangeTitle { .. } => 0,
        Edit::Shape { .. } => 1,
        Edit::AddSound { .. } | Edit::AddPicture { .. } => 2,
        Edit::SpeechFrom(_) => 3,
        Edit::Angles(_) => 4,
        Edit::Volume { .. } => 5,
        Edit::Dissolve { .. } => 6,
        Edit::Title { .. } | Edit::EffectSound { .. } => 7,
        Edit::Remove(_) => 8,
        Edit::Speed { .. } => 9,
        Edit::Move { .. } => 10,
        Edit::MusicUnder { .. } => 11,
        Edit::Zoom { .. } => 12,
        Edit::Look { .. } => 13,
        Edit::MovingWords { .. } => 14,
        Edit::Captions(_) => 15,
        Edit::Fade { .. } => 16,
    }
}

/// Shorter holes in the kept sound are left (seconds).
const SMALL_HOLE: f64 = 0.2;

/// Keep the sound of one camera and switch the other cameras' sound off, except where the kept one
/// recorded nothing: there the longest of the others is heard.
pub(super) fn only_hear(s: &mut Session, cameras: &[Camera], keep: &Camera) -> Result<()> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let sounds = |c: &Camera| -> Vec<ClipId> {
        q.track(c.track).map(|t| t.items.iter().filter(|i| i.item == c.item).flat_map(|v| sound_of(q, v)).collect()).unwrap_or_default()
    };
    let on = sounds(keep);
    if on.is_empty() {
        return Err(other(format!("{} has no sound in the film", keep.name)));
    }
    let length = |ids: &[ClipId]| -> i64 { ids.iter().filter_map(|c| q.find_item(*c)).map(|(_, i)| i.duration.0).sum() };
    let mut others: Vec<Vec<ClipId>> = cameras.iter().filter(|c| *c != keep).map(sounds).collect();
    others.sort_by_key(|ids| std::cmp::Reverse(length(ids)));
    s.edit_sequence("Choose Sound", |q, ctx, _| {
        let mut covered: Vec<TimeRange> = Vec::new();
        for (first, ids) in std::iter::once((true, on)).chain(others.into_iter().map(|o| (false, o))) {
            let mut filled = Vec::new();
            for t in &mut q.audio_tracks {
                let mine: Vec<TrackItem> = t.items.iter().filter(|i| ids.contains(&i.id)).cloned().collect();
                let mut pieces = ids.clone();
                for i in &mine {
                    // cut it where the sound heard so far begins and ends, if it has more to give
                    let holes = without(i.range(), &covered);
                    if holes.len() == 1 && holes.first() == Some(&i.range()) {
                        continue;
                    }
                    // a piece stays linked to its picture
                    let mut links: HashMap<u64, u64> = i.link.map(|l| (l, l)).into_iter().collect();
                    for at in holes.iter().filter(|h| h.duration.seconds() >= SMALL_HOLE).flat_map(|h| [h.start, h.end()]) {
                        pieces.extend(filmcraft_edit::split_track_at(t, at, ctx, &mut links));
                    }
                }
                let mut heard = false;
                for i in t.items.iter_mut().filter(|i| pieces.contains(&i.id)) {
                    i.enabled = first || without(i.range(), &covered) == [i.range()];
                    if i.enabled {
                        filled.push(i.range());
                        heard = true;
                    }
                }
                if heard {
                    t.enabled = true;
                    t.muted = false;
                }
            }
            covered.extend(filled);
        }
        Ok(())
    })
}

/// The parts of `r` that none of `covers` reaches.
fn without(r: TimeRange, covers: &[TimeRange]) -> Vec<TimeRange> {
    let mut left = vec![r];
    for c in covers {
        left = left
            .into_iter()
            .flat_map(|l| {
                [TimeRange::from_bounds(l.start, c.start.min(l.end()).max(l.start)), TimeRange::from_bounds(c.end().max(l.start).min(l.end()), l.end())]
            })
            .filter(|p| p.duration > Tick::ZERO)
            .collect();
    }
    left
}

pub(super) struct Hands<'a> {
    pub(super) study: &'a Study,
    pub(super) s: Session,
    folder: &'a Path,
    /// Files put in the film by this run, by their id in the material: the file and its tracks.
    added: BTreeMap<String, (ItemId, Vec<TrackId>)>,
    pub(super) clock: Clock,
    /// The frame has a new shape, so what is laid over it fills it.
    pub(super) reshaped: bool,
}

impl Study {
    /// Make `edits` on a fresh copy of the film. A change that cannot be made is left out and the
    /// reason given. Sounds the app makes itself are written to `folder`.
    pub fn run(&self, edits: &[&Edit], folder: &Path) -> Result<Done> {
        let film = self.s.active_sequence().map(|q| q.duration()).unwrap_or_default();
        let s = copy_of(&self.s, self.s.project.clone());
        let mut h = Hands { study: self, s, folder, added: BTreeMap::new(), clock: Clock::new(film), reshaped: false };
        let mut failed: Vec<Option<String>> = vec![None; edits.len()];
        let mut order: Vec<usize> = (0..edits.len()).collect();
        order.sort_by_key(|i| edits.get(*i).map(|e| turn(e)));
        for i in order {
            let Some(edit) = edits.get(i) else { continue };
            let mark = h.s.undo_mark();
            let clock = h.clock.clone();
            if let Err(e) = h.make(edit) {
                h.s.revert_to(mark);
                h.clock = clock;
                if let Some(slot) = failed.get_mut(i) {
                    *slot = Some(e.to_string());
                }
            }
            // each try starts with an empty history, so a long list cannot push a mark out of it
            h.s.history.clear();
        }
        h.drop_unused();
        let sequence = h.s.state.active_sequence.ok_or(EngineError::NoSequence)?;
        Ok(Done { project: h.s.project.clone(), sequence, failed, when: When(h.clock) })
    }

    /// Where a change shows on the timeline, in the lined-up film.
    pub fn marks(&self, edit: &Edit) -> Vec<Mark> {
        let Some(q) = self.s.active_sequence() else { return Vec::new() };
        let rate = q.settings.frame_rate;
        let film = TimeRange::new(Tick::ZERO, q.duration());
        let one = |on: On, range: TimeRange, text: &str| vec![Mark { on, range, text: text.into() }];
        let name = |id: &str| self.material.clips.iter().find(|c| c.id == id).map_or("", |c| c.name.as_str());
        let clips = |ids: Vec<ClipId>, text: &str| -> Vec<Mark> {
            ids.into_iter().filter_map(|c| q.find_item(c)).map(|(t, i)| Mark { on: On::Track(t), range: i.range(), text: text.into() }).collect()
        };
        match edit {
            Edit::Angles(shots) => {
                let ends = shots.iter().skip(1).map(|s| s.at).chain([self.material.seconds]);
                shots
                    .iter()
                    .zip(ends)
                    .map(|(s, end)| Mark { on: On::Above, range: ticks(rate, Range { from: s.at, to: end }), text: name(&s.clip).into() })
                    .collect()
            }
            Edit::SpeechFrom(id) => clips(self.sounds(q, id), "Keep this sound"),
            Edit::Remove(ranges) => ranges.iter().map(|r| Mark { on: On::All, range: ticks(rate, *r), text: "Cut".into() }).collect(),
            Edit::Title { text, at, .. } => one(On::Above, ticks(rate, *at), text.lines().next().unwrap_or_default()),
            Edit::Captions(_) => one(On::Above, film, "Captions"),
            Edit::ChangeTitle { clip, text, at, .. } => {
                let Some(Target::Over(c)) = self.targets.get(clip) else { return Vec::new() };
                let Some((t, i)) = q.find_item(*c) else { return Vec::new() };
                let text = text.as_deref().and_then(|t| t.lines().next()).unwrap_or(&i.name).to_owned();
                vec![Mark { on: On::Track(t), range: at.map_or(i.range(), |r| ticks(rate, r)), text }]
            }
            Edit::MovingWords { at, .. } => at.iter().map(|r| Mark { on: On::Above, range: ticks(rate, *r), text: "Moving words".into() }).collect(),
            Edit::Zoom { at, percent, .. } => one(On::Above, ticks(rate, *at), &format!("Zoom {percent:.0}%")),
            Edit::Speed { at, percent } => one(On::All, ticks(rate, *at), &format!("{percent:.0}% speed")),
            Edit::Look { look, at, .. } => one(On::Above, at.map_or(film, |r| ticks(rate, r)), look_name(*look)),
            Edit::Shape { .. } => Vec::new(),
            Edit::Move { from, to } => {
                let r = ticks(rate, *from);
                let to = ticks(rate, Range { from: *to, to: *to }).start;
                let long = rate.frame_duration();
                vec![
                    Mark { on: On::All, range: r, text: "Moves".into() },
                    Mark { on: On::All, range: TimeRange::new(to.min((film.end() - long).max(Tick::ZERO)), long), text: "To here".into() },
                ]
            }
            Edit::TakeOut { clips: ids, captions } => {
                let over = |id: &String| match self.targets.get(id) {
                    Some(Target::Over(c) | Target::Picture(c)) => vec![*c],
                    _ => self.sounds(q, id),
                };
                let mut out = clips(ids.iter().flat_map(over).collect(), "Take out");
                if *captions {
                    out.extend(one(On::Above, film, "Take out captions"));
                }
                out
            }
            Edit::AddSound { clip, at, .. } => one(On::Below, ticks(rate, *at), name(clip)),
            Edit::AddPicture { clip, at } => one(On::Above, ticks(rate, *at), name(clip)),
            Edit::EffectSound { kind, at } => one(On::Below, effect_range(rate, *kind, *at), sound_name(*kind)),
            Edit::MusicUnder { clip, db, .. } => clips(self.sounds(q, clip), &format!("{db:.0} dB under speech")),
            Edit::Volume { clip, db } => clips(self.sounds(q, clip), &format!("{db:+.0} dB")),
            Edit::Fade { edge, seconds, .. } => {
                let long = Tick::from_seconds_f64(*seconds).min(film.duration);
                let start = if *edge == Edge::Start { Tick::ZERO } else { film.end() - long };
                one(On::All, TimeRange::new(start, long), "Fade")
            }
            Edit::Dissolve { at, seconds } => one(On::Above, ticks(rate, Range { from: (at - seconds / 2.0).max(0.0), to: at + seconds / 2.0 }), "Dissolve"),
        }
    }

    /// The audio clips a clip id stands for.
    fn sounds(&self, q: &Sequence, id: &str) -> Vec<ClipId> {
        match self.targets.get(id) {
            Some(Target::Camera(n)) => {
                let Some(c) = self.cameras.get(*n) else { return Vec::new() };
                q.track(c.track).map(|t| pieces(t, c.item).flat_map(|v| sound_of(q, v)).collect()).unwrap_or_default()
            }
            Some(Target::Picture(c)) => q.find_item(*c).map(|(_, v)| sound_of(q, v)).unwrap_or_default(),
            Some(Target::Sound(t, item)) => q.track(*t).map(|t| pieces(t, *item).map(|i| i.id).collect()).unwrap_or_default(),
            Some(Target::File(_) | Target::Over(_)) | None => Vec::new(),
        }
    }

    /// Whether the film had this track before any change.
    pub(super) fn knows(&self, track: TrackId) -> bool {
        self.s.active_sequence().is_some_and(|q| q.track(track).is_some())
    }
}

pub(super) fn ticks(rate: FrameRate, r: Range) -> TimeRange {
    let at = |s: f64| rate.snap_nearest(Tick::from_seconds_f64(s.max(0.0)));
    let start = at(r.from);
    TimeRange::from_bounds(start, at(r.to).max(start + rate.frame_duration()))
}

/// Where a made sound goes: a riser keeps its end, the others keep their start.
fn effect_range(rate: FrameRate, kind: sounds::Kind, at: Range) -> TimeRange {
    let long = kind.fit(at.to - at.from);
    match kind {
        sounds::Kind::Riser => ticks(rate, Range { from: (at.to - long).max(0.0), to: at.to }),
        sounds::Kind::Whoosh | sounds::Kind::Hit => ticks(rate, Range { from: at.from, to: at.from + long }),
    }
}

fn sound_name(kind: sounds::Kind) -> &'static str {
    match kind {
        sounds::Kind::Riser => "Riser",
        sounds::Kind::Whoosh => "Whoosh",
        sounds::Kind::Hit => "Hit",
    }
}

/// A track with something on it that cannot be changed.
fn locked(q: &Sequence) -> bool {
    q.all_tracks().any(|t| t.locked && !t.items.is_empty()) || q.caption_tracks.iter().any(|t| t.locked && !t.captions.is_empty())
}

impl Hands<'_> {
    pub(super) fn film(&self) -> Result<&Sequence> {
        self.s.active_sequence().ok_or(EngineError::NoSequence)
    }

    fn make(&mut self, edit: &Edit) -> Result<()> {
        let rate = self.s.sequence_rate();
        match edit {
            Edit::Angles(shots) => self.angles(shots),
            Edit::SpeechFrom(id) => {
                let Some(Target::Camera(n)) = self.study.targets.get(id) else { return Err(other("it is not one of the cameras")) };
                let keep = self.study.cameras.get(*n).ok_or_else(|| other("it is not one of the cameras"))?;
                only_hear(&mut self.s, &self.study.cameras, keep)
            }
            Edit::Remove(ranges) => {
                if locked(self.film()?) {
                    return Err(other("a track is locked, so the film cannot be cut without losing its timing"));
                }
                let mut ranges: Vec<TimeRange> = ranges.iter().flat_map(|r| self.clock.now(ticks(rate, *r))).collect();
                ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
                for r in &ranges {
                    self.clock.cut(*r);
                }
                crate::transcript::remove_ranges(&mut self.s, "Cut", ranges).map(|_| ())
            }
            Edit::Speed { at, percent } => {
                let r = self.now(*at)?;
                let to = rate.snap_nearest(Tick((r.duration.0 as f64 * 100.0 / percent).round() as i64)).max(rate.frame_duration());
                self.shift("Speed", Shift::Speed { r, to })
            }
            Edit::Move { from, to } => {
                let r = self.now(*from)?;
                let to = rate.snap_nearest(self.clock.point(Tick::from_seconds_f64(*to)));
                if to >= r.start && to <= r.end() {
                    return Err(other("it is there already"));
                }
                self.shift("Move", Shift::Move { r, to })
            }
            Edit::Shape { shape, keep } => self.shape(*shape, keep),
            Edit::Look { look, percent, at } => self.look(*look, *percent, *at),
            Edit::Zoom { at, percent, x, y, slow } => self.zoom(*at, *percent, (*x, *y), *slow),
            Edit::ChangeTitle { clip, text, at, place } => self.change_title(clip, text.as_deref(), *at, *place),
            Edit::MovingWords { at, ground, accent, big } => self.moving_words(at, *ground, *accent, big),
            Edit::TakeOut { clips, captions } => self.take_out(clips, *captions),
            Edit::Title { text, at, place } => self.title(text, ticks(rate, *at), *place),
            Edit::Captions(c) => self.captions(c),
            Edit::AddSound { clip, at, db } => {
                let placed = self.add(clip, ticks(rate, *at), false)?;
                self.louder(&placed, *db)
            }
            Edit::AddPicture { clip, at } => self.add(clip, ticks(rate, *at), true).map(|_| ()),
            Edit::EffectSound { kind, at } => self.effect_sound(*kind, effect_range(rate, *kind, *at)),
            Edit::MusicUnder { clip, db, fade } => {
                let clips = self.sounds(clip)?;
                self.music_under(&clips, *db, *fade)
            }
            Edit::Volume { clip, db } => {
                let clips = self.sounds(clip)?;
                self.louder(&clips, *db)
            }
            Edit::Fade { edge, lane, seconds } => self.fade(*edge, *lane, *seconds),
            Edit::Dissolve { at, seconds } => self.dissolve(*at, *seconds),
        }
    }

    fn sounds(&self, id: &str) -> Result<Vec<ClipId>> {
        let clips = match self.added.get(id) {
            Some((item, tracks)) => self.film()?.audio_tracks.iter().filter(|t| tracks.contains(&t.id)).flat_map(|t| pieces(t, *item)).map(|i| i.id).collect(),
            None => self.study.sounds(self.film()?, id),
        };
        if clips.is_empty() { Err(other("it has no sound in the film")) } else { Ok(clips) }
    }

    /// Cut between the cameras on a track of their own, above them. The cameras stay whole below.
    fn angles(&mut self, shots: &[Shot]) -> Result<()> {
        let cams = &self.study.cameras;
        let q = self.film()?;
        let rate = q.settings.frame_rate;
        let end = cams.iter().filter_map(|c| q.track(c.track).and_then(|t| span(pieces(t, c.item)))).map(|r| r.end()).max().unwrap_or_default();
        let mut wanted: Vec<(TimeRange, usize)> = Vec::new();
        for (n, shot) in shots.iter().enumerate() {
            let Some(Target::Camera(cam)) = self.study.targets.get(&shot.clip) else { return Err(other("a shot is not from one of the cameras")) };
            let from = rate.snap_nearest(Tick::from_seconds_f64(shot.at));
            let to = shots.get(n + 1).map_or(end, |s| rate.snap_nearest(Tick::from_seconds_f64(s.at))).min(end);
            if to > from {
                wanted.push((TimeRange::from_bounds(from, to), *cam));
            }
        }
        let track = match q.video_tracks.iter().find(|t| t.name == MAIN_EDIT) {
            Some(t) if t.locked => return Err(other("the Main edit track is locked")),
            Some(t) => t.id,
            None => {
                let top =
                    q.video_tracks.iter().rposition(|t| cams.iter().any(|c| c.track == t.id)).ok_or_else(|| other("the cameras are no longer in the film"))?;
                let added = self.s.execute("sequence.addTracks", json!({"video": 1, "audio": 0, "videoAfter": top + 1}))?;
                added["video"][0].as_u64().map(TrackId).ok_or_else(|| other("no track could be added"))?
            }
        };
        self.s.edit_sequence("Cut Between Cameras", |q, ctx, _| {
            let source = |q: &Sequence, c: &Camera| -> Vec<TrackItem> { q.track(c.track).map(|t| pieces(t, c.item).cloned().collect()).unwrap_or_default() };
            let all: Vec<Vec<TrackItem>> = cams.iter().map(|c| source(q, c)).collect();
            let mut out: Vec<TrackItem> = Vec::new();
            for (range, cam) in wanted {
                // the chosen camera first; the others fill what it did not film
                let mut open = vec![range];
                for c in std::iter::once(cam).chain((0..all.len()).filter(|c| *c != cam)) {
                    let mut left = Vec::new();
                    for gap in open {
                        let mut lane = Track::new(TrackId(0), filmcraft_project::TrackKind::Video, String::new());
                        lane.items = all.get(c).cloned().unwrap_or_default();
                        let mut links = HashMap::new();
                        filmcraft_edit::split_track_at(&mut lane, gap.start, ctx, &mut links);
                        filmcraft_edit::split_track_at(&mut lane, gap.end(), ctx, &mut links);
                        let mut at = gap.start;
                        for mut i in lane.items.into_iter().filter(|i| i.start >= gap.start && i.end() <= gap.end()) {
                            if i.start > at {
                                left.push(TimeRange::from_bounds(at, i.start));
                            }
                            at = i.end();
                            i.id = ClipId(ctx.alloc());
                            // the sound stays with the camera's own clip
                            i.link = None;
                            i.group = None;
                            out.push(i);
                        }
                        if at < gap.end() {
                            left.push(TimeRange::from_bounds(at, gap.end()));
                        }
                    }
                    open = left;
                    if open.is_empty() {
                        break;
                    }
                }
            }
            for t in &mut q.video_tracks {
                if t.id == track {
                    t.name = MAIN_EDIT.into();
                    t.enabled = true;
                    t.transitions.clear();
                    t.items = std::mem::take(&mut out);
                    t.sort();
                } else if cams.iter().any(|c| c.track == t.id) && t.items.iter().all(|i| cams.iter().any(|c| c.track == t.id && c.item == i.item)) {
                    // hidden below the edit, so a dissolve or a fade does not show it through
                    t.enabled = false;
                }
            }
            Ok(())
        })
    }

    /// Put a project file on a track of its own.
    fn add(&mut self, id: &str, at: TimeRange, picture: bool) -> Result<Vec<ClipId>> {
        let Some(Target::File(item)) = self.study.targets.get(id) else { return Err(other("it is not a file of the project")) };
        let item = *item;
        let length =
            self.s.project.item(item).map(|i| crate::commands::full_duration(&self.s, i)).ok_or_else(|| other("the file is no longer in the project"))?;
        let still = self.s.project.item(item).and_then(|i| i.as_media()).is_some_and(|m| matches!(m.info.kind, filmcraft_media::MediaKind::Still));
        let duration = if still { at.duration } else { at.duration.min(length) };
        let mut p = json!({"item": item.0, "time": at.start.0, "duration": duration.0, "sourceIn": 0, "video": picture, "audio": !picture});
        p[if picture { "track" } else { "audioTrack" }] = json!("new");
        let placed = self.s.execute("timeline.place", p)?;
        let clips: Vec<ClipId> = placed["clips"].as_array().into_iter().flatten().filter_map(|c| c.as_u64().map(ClipId)).collect();
        if clips.is_empty() {
            return Err(other("the file could not be placed"));
        }
        if picture {
            let project = self.s.project.clone();
            self.s.edit_sequence("Fit to Frame", |q, _, _| {
                let frame = (q.settings.width, q.settings.height);
                for i in q.video_tracks.iter_mut().flat_map(|t| &mut t.items).filter(|i| clips.contains(&i.id)) {
                    i.scale_to_frame |= project.source_size(i.item).is_some_and(|s| s != frame);
                }
                Ok(())
            })?;
        }
        if picture && self.reshaped {
            self.s.execute("clip.fillFrame", json!({"clips": clips.iter().map(|c| c.0).collect::<Vec<_>>()}))?;
        }
        let tracks: Vec<TrackId> = self.film()?.audio_tracks.iter().filter(|t| t.items.iter().any(|i| clips.contains(&i.id))).map(|t| t.id).collect();
        self.added.entry(id.to_owned()).or_insert((item, Vec::new())).1.extend(tracks);
        Ok(clips)
    }

    /// Change when things happen, on every track.
    fn shift(&mut self, label: &str, shift: Shift) -> Result<()> {
        if locked(self.film()?) {
            return Err(other("a track is locked, so the film cannot be changed without losing its timing"));
        }
        let project = self.s.project.clone();
        let study = self.study;
        self.s.edit_sequence(label, |q, ctx, _| {
            let room = |i: &TrackItem| {
                let all = project.item(i.item).map_or(i.source_in + i.duration, |x| crate::commands::full_duration(&study.s, x));
                Tick(((all - i.source_in).0 as f64 / i.speed.abs().max(0.01)) as i64)
            };
            shift.apply(q, ctx, &room);
            q.check().map_err(other)
        })?;
        self.clock.shift(&shift);
        Ok(())
    }

    /// A skill's files that no change used do not stay in the project.
    fn drop_unused(&mut self) {
        let used = |p: &Project, id: ItemId| {
            p.items
                .keys()
                .filter_map(|k| p.sequence(*k))
                .any(|q| q.all_tracks().flat_map(|t| &t.items).any(|i| p.resolve_media(i.item).is_some_and(|r| r.0 == id)))
        };
        let gone: Vec<ItemId> = self.study.lent.iter().copied().filter(|id| !used(&self.s.project, *id)).collect();
        if !gone.is_empty() {
            let p = std::sync::Arc::make_mut(&mut self.s.project);
            for id in gone {
                p.items.remove(&id);
                p.transcripts.remove(&id);
            }
        }
    }

    fn louder(&mut self, clips: &[ClipId], db: f64) -> Result<()> {
        if db == 0.0 {
            return Ok(());
        }
        self.s.edit_sequence("Volume", |q, _, _| {
            for t in &mut q.audio_tracks {
                for i in t.items.iter_mut().filter(|i| clips.contains(&i.id)) {
                    if t.locked {
                        return Err(other("its track is locked"));
                    }
                    i.gain_db = (i.gain_db + db).clamp(-96.0, 24.0);
                }
            }
            Ok(())
        })
    }

    fn title(&mut self, text: &str, at: TimeRange, place: Place) -> Result<()> {
        let frame = self.film().map(|q| (f64::from(q.settings.width), f64::from(q.settings.height)))?;
        let set = Set::new(frame, text, place);
        let made = self.s.execute(
            "graphics.newText",
            json!({"text": text, "newClip": true, "position": [set.at.x, set.at.y], "size": set.size, "time": at.start.0, "seconds": at.duration.seconds()}),
        )?;
        let id = made["clip"].as_u64().map(ClipId).ok_or_else(|| other("the title could not be added"))?;
        self.s.edit_sequence("Title", |q, _, _| {
            let (_, clip) = q.find_item_mut(id).ok_or_else(|| other("the title could not be added"))?;
            clip.duration = at.duration;
            if let Some(layer) = clip.effect_mut(filmcraft_project::graphic::TEXT_LAYER) {
                set.onto(layer);
            }
            Ok(())
        })
    }

    /// Make a sound, keep it as a file and put it on the timeline.
    fn effect_sound(&mut self, kind: sounds::Kind, at: TimeRange) -> Result<()> {
        let seconds = at.duration.seconds();
        // the same sound every time, so one file serves every use of it
        let path = self.folder.join(format!("{} {seconds:.2} s.wav", sound_name(kind))).to_string_lossy().into_owned();
        if self.s.services.file_size(&path).is_err() {
            std::fs::create_dir_all(self.folder).map_err(|e| other(format!("the sound could not be saved: {e}")))?;
            let bytes = sounds::wav(&sounds::make(kind, seconds));
            self.s.services.write_file(&path, &bytes).map_err(|e| other(format!("the sound could not be saved: {e}")))?;
        }
        let known = self
            .s
            .project
            .items
            .iter()
            .find(|(_, i)| i.as_media().is_some_and(|m| matches!(&m.media, filmcraft_project::MediaRef::File { path: p } if *p == path)));
        let item = match known {
            Some((id, _)) => id.0,
            None => {
                let made = self.s.execute("file.import", json!({"paths": [path], "imageSequence": false}))?;
                made["items"][0].as_u64().ok_or_else(|| other("the sound could not be added"))?
            }
        };
        // one track for all of them, unless two would touch
        let name = "Effects";
        let free = self.film()?.audio_tracks.iter().find(|t| t.name == name && !t.locked && !t.items.iter().any(|i| i.range().overlaps(&at))).map(|t| t.id);
        let on = free.map_or(json!("new"), |t| json!(t.0));
        let placed =
            self.s.execute("timeline.place", json!({"item": item, "audioTrack": on, "time": at.start.0, "duration": at.duration.0, "video": false}))?;
        let clip = placed["clips"][0].as_u64().map(ClipId);
        self.s.edit_sequence("Name Track", |q, _, _| {
            if let Some(t) = q.audio_tracks.iter_mut().find(|t| t.items.iter().any(|i| Some(i.id) == clip)) {
                t.name = name.into();
            }
            Ok(())
        })
    }

    /// Lower `clips` while anyone speaks.
    fn music_under(&mut self, clips: &[ClipId], db: f64, fade: f64) -> Result<()> {
        let mut speech: Vec<(f64, f64)> = Vec::new();
        for w in crate::transcript::sequence_words(&self.s).iter().filter(|w| !clips.contains(&w.clip)) {
            let (a, b) = (w.start.seconds(), w.end.seconds());
            match speech.last_mut() {
                Some(l) if a - l.1 <= SAME_SPEECH => l.1 = l.1.max(b),
                _ => speech.push((a, b)),
            }
        }
        if speech.is_empty() {
            return Err(other("nobody speaks in the film"));
        }
        self.s.edit_sequence("Music Under Speech", |q, _, _| {
            for t in &mut q.audio_tracks {
                for i in t.items.iter_mut().filter(|i| clips.contains(&i.id)) {
                    if t.locked {
                        return Err(other("its track is locked"));
                    }
                    let base = i.effect("volume").and_then(|e| e.param("level")).map_or(0.0, |p| {
                        let loudest = p.keyframes.iter().filter_map(|k| k.value.as_f64()).fold(f64::NEG_INFINITY, f64::max);
                        if p.is_animated() { loudest } else { p.value.as_f64().unwrap_or(0.0) }
                    });
                    let keys = filmcraft_audio_dsp::ducking::duck_keyframes(&speech, i.start.seconds(), i.end().seconds(), base, db.abs(), fade);
                    let keys: Vec<(Tick, f64)> = keys.into_iter().map(|(t, v)| (crate::essential_sound::mt_of(i, Tick::from_seconds_f64(t)), v)).collect();
                    let level = i.effect_mut("volume").and_then(|e| e.param_mut("level")).ok_or_else(|| other("its volume cannot be changed"))?;
                    level.keyframes.clear();
                    level.value = ParamValue::Float(base);
                    for (t, v) in keys {
                        level.put_keyframe(t, ParamValue::Float(v));
                    }
                }
            }
            Ok(())
        })
    }

    /// Fade the film in or out: every clip that starts (or ends) where the film does.
    fn fade(&mut self, edge: Edge, lane: Lane, seconds: f64) -> Result<()> {
        let q = self.film()?;
        let frame = q.settings.frame_rate.frame_duration();
        let frames = q.settings.frame_rate.frame_at(Tick::from_seconds_f64(seconds)).max(1);
        let ends = |clips: Vec<&TrackItem>| -> Vec<ClipId> {
            let edge_of = |i: &TrackItem| if edge == Edge::Start { i.start } else { i.end() };
            let film = if edge == Edge::Start { clips.iter().map(|i| edge_of(i)).min() } else { clips.iter().map(|i| edge_of(i)).max() };
            clips.iter().filter(|i| film.is_some_and(|f| (edge_of(i) - f).abs() <= frame)).map(|i| i.id).collect()
        };
        let mut work: Vec<(ClipId, &str)> = Vec::new();
        if lane != Lane::Sound {
            let shown =
                q.video_tracks.iter().filter(|t| t.enabled).flat_map(|t| &t.items).filter(|i| i.enabled && !is_adjustment(&self.s.project, i)).collect();
            work.extend(ends(shown).into_iter().map(|c| (c, "sequence.applyVideoTransition")));
        }
        if lane != Lane::Picture {
            let playing = q.audio_tracks.iter().flat_map(|t| &t.items).filter(|i| heard(q, i.id)).collect();
            work.extend(ends(playing).into_iter().map(|c| (c, "sequence.applyAudioTransition")));
        }
        if work.is_empty() {
            return Err(other("there is nothing to fade there"));
        }
        for (clip, command) in work {
            let effect = if command.contains("Video") { "cross_dissolve" } else { "constant_power" };
            self.s.execute(command, json!({"clip": clip.0, "effect": effect, "frames": frames, "edge": if edge == Edge::Start { "in" } else { "out" }}))?;
        }
        Ok(())
    }

    /// Dissolve at the cut nearest `at`, on the highest track that has one there.
    fn dissolve(&mut self, at: f64, seconds: f64) -> Result<()> {
        let q = self.film()?;
        let at = Tick::from_seconds_f64(at);
        let near = Tick::from_seconds_f64(NEAR_CUT);
        let cut = q.video_tracks.iter().rev().filter(|t| t.enabled).find_map(|t| {
            let joins = t.items.iter().zip(t.items.iter().skip(1)).filter(|(a, b)| a.end() == b.start);
            joins.map(|(_, b)| ((b.start - at).abs(), b.id)).filter(|c| c.0 <= near).min_by_key(|c| c.0)
        });
        let (_, clip) = cut.ok_or_else(|| other("there is no cut there"))?;
        let frames = q.settings.frame_rate.frame_at(Tick::from_seconds_f64(seconds)).max(2);
        self.s
            .execute("sequence.applyVideoTransition", json!({"clip": clip.0, "effect": "cross_dissolve", "frames": frames, "edge": "in", "align": "center"}))?;
        Ok(())
    }
}

#[cfg(test)]
impl Done {
    pub(super) fn project_for_tests(&self) -> Arc<Project> {
        self.project.clone()
    }
}
