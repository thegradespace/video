//! Where the moments of the film went. Every change names its times in the film as it was before
//! any of them, while cuts, speed changes and moves shift what follows.

use std::collections::HashMap;

use filmcraft_project::{ClipId, Sequence, Track};
use filmcraft_time::{FrameRate, Tick, TimeRange};

use super::sound_of;

/// A stretch of the film as it was, and where it is now.
#[derive(Clone, Copy, Debug)]
struct Piece {
    was: TimeRange,
    now: TimeRange,
}

#[derive(Clone, Debug)]
pub(super) struct Clock {
    pieces: Vec<Piece>,
}

fn part(r: TimeRange, of: TimeRange, to: TimeRange) -> TimeRange {
    let at = |t: Tick| to.start + Tick(((t - of.start).0 as f64 * to.duration.0 as f64 / of.duration.0.max(1) as f64).round() as i64);
    TimeRange::from_bounds(at(r.start), at(r.end()))
}

fn overlap(a: TimeRange, b: TimeRange) -> Option<TimeRange> {
    let (start, end) = (a.start.max(b.start), a.end().min(b.end()));
    (end > start).then(|| TimeRange::from_bounds(start, end))
}

/// Where the moments of the film went when changes were made to it.
#[derive(Clone, Debug)]
pub struct When(pub(super) Clock);

impl When {
    /// Where a moment is now, in seconds. One that was cut out is where the film goes on after it.
    pub fn at(&self, seconds: f64) -> f64 {
        self.0.point(Tick::from_seconds_f64(seconds)).seconds()
    }
}

impl Clock {
    pub(super) fn new(film: Tick) -> Self {
        let whole = TimeRange::new(Tick::ZERO, film);
        Self { pieces: vec![Piece { was: whole, now: whole }] }
    }

    /// Where `r` of the film as it was is now: in order, with neighbours joined.
    pub(super) fn now(&self, r: TimeRange) -> Vec<TimeRange> {
        let mut found: Vec<TimeRange> = self.pieces.iter().filter_map(|p| overlap(p.was, r).map(|o| part(o, p.was, p.now))).collect();
        found.sort_by_key(|f| f.start);
        let mut out: Vec<TimeRange> = Vec::new();
        for f in found {
            match out.last_mut() {
                // rounding may leave a tick between two halves
                Some(l) if f.start - l.end() <= Tick(2) => *l = TimeRange::from_bounds(l.start, f.end().max(l.end())),
                _ => out.push(f),
            }
        }
        out
    }

    /// Where one moment is now; a moment that was cut out is where the film goes on after it.
    pub(super) fn point(&self, t: Tick) -> Tick {
        let inside = self.pieces.iter().find(|p| p.was.start <= t && t < p.was.end());
        if let Some(p) = inside {
            return part(TimeRange::new(t, Tick::ZERO), p.was, p.now).start;
        }
        let next = self.pieces.iter().filter(|p| p.was.start >= t).min_by_key(|p| p.was.start);
        next.map_or_else(|| self.pieces.iter().map(|p| p.now.end()).max().unwrap_or_default(), |p| p.now.start)
    }

    fn split(&mut self, at: Tick) {
        let mut more = Vec::new();
        for p in &mut self.pieces {
            if p.now.start < at && at < p.now.end() {
                let left = TimeRange::from_bounds(p.now.start, at);
                let was = part(left, p.now, p.was);
                more.push(Piece { was: TimeRange::from_bounds(was.end(), p.was.end()), now: TimeRange::from_bounds(at, p.now.end()) });
                *p = Piece { was, now: left };
            }
        }
        self.pieces.extend(more);
    }

    /// `r` was cut out and the gap closed.
    pub(super) fn cut(&mut self, r: TimeRange) {
        self.split(r.start);
        self.split(r.end());
        self.pieces.retain(|p| !(p.now.start >= r.start && p.now.end() <= r.end()));
        for p in self.pieces.iter_mut().filter(|p| p.now.start >= r.end()) {
            p.now.start -= r.duration;
        }
    }

    pub(super) fn shift(&mut self, s: &Shift) {
        for b in s.bounds() {
            self.split(b);
        }
        for p in &mut self.pieces {
            p.now = s.range(p.now);
        }
    }
}

/// A change of when things happen that loses nothing.
#[derive(Clone, Copy, Debug)]
pub(super) enum Shift {
    /// This stretch now takes `to` long.
    Speed { r: TimeRange, to: Tick },
    /// This stretch now begins where `to` was.
    Move { r: TimeRange, to: Tick },
}

impl Shift {
    fn bounds(&self) -> Vec<Tick> {
        match self {
            Self::Speed { r, .. } => vec![r.start, r.end()],
            Self::Move { r, to } => vec![r.start, r.end(), *to],
        }
    }

    /// Where a range that crosses none of the bounds goes.
    fn range(&self, x: TimeRange) -> TimeRange {
        match *self {
            Self::Speed { r, to } if x.start >= r.end() => TimeRange::new(x.start + to - r.duration, x.duration),
            Self::Speed { r, to } if x.start >= r.start => part(x, r, TimeRange::new(r.start, to)),
            Self::Move { r, to } if to < r.start && x.start >= to && x.start < r.start => TimeRange::new(x.start + r.duration, x.duration),
            Self::Move { r, to } if to < r.start && x.start >= r.start && x.start < r.end() => TimeRange::new(x.start - r.start + to, x.duration),
            Self::Move { r, to } if to > r.start && x.start >= r.end() && x.start < to => TimeRange::new(x.start - r.duration, x.duration),
            Self::Move { r, to } if to > r.start && x.start >= r.start && x.start < r.end() => TimeRange::new(x.start - r.start + to - r.duration, x.duration),
            _ => x,
        }
    }

    /// A range that may cross a bound, such as a caption: it goes where its beginning goes.
    fn loose(&self, x: TimeRange) -> TimeRange {
        let next = self.bounds().into_iter().filter(|b| *b > x.start && *b < x.end()).min().unwrap_or(x.end());
        self.range(TimeRange::from_bounds(x.start, next))
    }

    /// Do it to every track. A sound that lies under the whole of it, such as music, plays on.
    pub(super) fn apply(&self, q: &mut Sequence, ctx: &mut filmcraft_edit::EditCtx, room: &dyn Fn(&filmcraft_project::TrackItem) -> Tick) {
        let bounds = self.bounds();
        let (first, last) = (bounds.iter().copied().min().unwrap_or_default(), bounds.iter().copied().max().unwrap_or_default());
        let shown: Vec<ClipId> = q.video_tracks.iter().flat_map(|t| &t.items).flat_map(|v| sound_of(q, v)).collect();
        let rate = q.settings.frame_rate;
        // the picture and the sound of one clip stay linked on both sides of a cut
        let mut links = vec![HashMap::new(); bounds.len()];
        for t in &mut q.audio_tracks {
            let under = self.under(t, &shown, first, last, rate.frame_duration());
            let (stay, go): (Vec<_>, Vec<_>) = std::mem::take(&mut t.items).into_iter().partition(|i| under.contains(&i.id));
            t.items = go;
            self.track(t, rate, &bounds, ctx, &mut links);
            for mut i in stay {
                if let Self::Speed { r, to } = *self {
                    if i.start >= r.end() {
                        i.start += to - r.duration;
                    } else if i.end() >= r.end() {
                        // it still ends where it did in the film, as far as the recording goes
                        i.duration = (i.duration + to - r.duration).min(room(&i)).max(rate.frame_duration());
                    }
                }
                t.items.push(i);
            }
            t.sort();
        }
        for t in &mut q.video_tracks {
            self.track(t, rate, &bounds, ctx, &mut links);
        }
        for t in &mut q.caption_tracks {
            for c in &mut t.captions {
                let r = self.loose(TimeRange::new(c.start, c.duration));
                (c.start, c.duration) = (r.start, r.duration);
            }
            t.captions.sort_by_key(|c| c.start);
        }
        for m in &mut q.markers {
            m.start = self.range(TimeRange::new(m.start, Tick::ZERO)).start;
        }
    }

    /// The clips of a track that play on through the change: sound of its own, such as music, that
    /// covers all of it without a hole, in one piece or several.
    fn under(&self, t: &Track, shown: &[ClipId], first: Tick, last: Tick, frame: Tick) -> Vec<ClipId> {
        let mut own: Vec<_> = t.items.iter().filter(|i| !shown.contains(&i.id)).collect();
        own.sort_by_key(|i| i.start);
        let mut chain: Vec<&filmcraft_project::TrackItem> = Vec::new();
        for i in own {
            if chain.last().is_some_and(|l| l.end() != i.start) {
                if chain.last().is_some_and(|l| l.end() >= last) {
                    break;
                }
                chain.clear();
            }
            chain.push(i);
        }
        let (Some(a), Some(z)) = (chain.first(), chain.last()) else { return Vec::new() };
        // a sound that is exactly the part that changes belongs to it
        if a.start > first || z.end() < last || (a.start == first && z.end() == last) {
            return Vec::new();
        }
        if let Self::Speed { r, to } = *self {
            let over = chain.iter().find(|i| i.start < r.end() && i.end() >= r.end());
            if over.is_none_or(|i| i.duration + to - r.duration < frame) {
                return Vec::new();
            }
        }
        chain.iter().map(|i| i.id).collect()
    }

    fn track(&self, t: &mut Track, rate: FrameRate, bounds: &[Tick], ctx: &mut filmcraft_edit::EditCtx, links: &mut [HashMap<u64, u64>]) {
        for (b, links) in bounds.iter().zip(links) {
            filmcraft_edit::split_track_at(t, *b, ctx, links);
        }
        t.transitions.retain(|x| !bounds.iter().any(|b| x.start < *b && *b < x.end()));
        for x in &mut t.transitions {
            let r = self.range(x.range());
            (x.start, x.duration) = (r.start, r.duration);
        }
        for i in &mut t.items {
            let was = i.range();
            let mut r = self.range(was);
            if r.duration != was.duration {
                // a clip that was on a frame stays on one
                let snap = |old: Tick, new: Tick| if rate.snap_nearest(old) == old { rate.snap_nearest(new) } else { new };
                let start = snap(was.start, r.start);
                r = TimeRange::from_bounds(start, snap(was.end(), r.end()).max(start + rate.frame_duration()));
                i.speed *= was.duration.0 as f64 / r.duration.0 as f64;
                i.maintain_pitch = true;
            }
            (i.start, i.duration) = (r.start, r.duration);
        }
        t.sort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: i64, b: i64) -> TimeRange {
        TimeRange::from_bounds(Tick(a), Tick(b))
    }

    #[test]
    fn times_follow_cuts_speed_and_moves() {
        let mut c = Clock::new(Tick(1000));
        c.cut(r(100, 200));
        assert_eq!(c.now(r(50, 300)), [r(50, 200)]);
        assert_eq!((c.point(Tick(150)), c.point(Tick(300))), (Tick(100), Tick(200)));
        // twice as fast from 200 to 400, which was 300 to 500
        c.shift(&Shift::Speed { r: r(200, 400), to: Tick(100) });
        assert_eq!(c.now(r(300, 600)), [r(200, 400)]);
        assert_eq!(c.now(r(400, 500)), [r(250, 300)]);
        // the last hundred goes to the front
        c.shift(&Shift::Move { r: r(700, 800), to: Tick(0) });
        assert_eq!(c.now(r(900, 1000)), [r(0, 100)]);
        assert_eq!(c.now(r(0, 1000)), [r(0, 800)]);
        assert_eq!(c.point(Tick(0)), Tick(100));
        c.shift(&Shift::Move { r: r(0, 100), to: Tick(800) });
        assert_eq!((c.now(r(900, 1000)), c.point(Tick(0))), (vec![r(700, 800)], Tick(0)));
    }
}
