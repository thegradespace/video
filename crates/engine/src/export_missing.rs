//! The check before an export (`export.missingClips`): which clips the chosen range would draw as
//! the red "MEDIA NOT FOUND" card (or leave silent), and where each is used.
//!
//! It asks the disk now, so a file moved while the project is open counts. Only clips the export
//! would really use are listed: hidden, muted and switched-off ones are left out, and so is
//! anything outside the range. Clips inside a nested sequence count where the nest is.

use std::collections::{BTreeMap, BTreeSet};

use filmcraft_project::{ItemId, ItemKind, Project, Track};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use crate::Session;

/// How deep nested sequences are followed; the renderer stops there too.
const MAX_DEPTH: usize = 16;

/// Which streams the export writes.
#[derive(Clone, Copy)]
struct Streams {
    video: bool,
    audio: bool,
}

/// Where each media item is used, by its start on the exported timeline. A picture and its linked
/// sound start together and count as one use.
type Uses = BTreeMap<ItemId, BTreeSet<Tick>>;

fn heard(track: &Track, solo: bool) -> bool {
    track.enabled && !track.muted && (!solo || track.solo)
}

/// Collects the uses in `seq` between `from` and `to` (its own time). `at` is where a time in this
/// sequence falls on the exported timeline: the start of the nest, for a nested one.
fn collect(p: &Project, seq: ItemId, (from, to): (Tick, Tick), nest: Option<Tick>, streams: Streams, depth: usize, out: &mut Uses) {
    let Some(q) = p.sequence(seq).filter(|_| depth < MAX_DEPTH) else { return };
    let solo = q.audio_tracks.iter().any(|t| t.solo);
    let video = q.video_tracks.iter().filter(|t| streams.video && t.enabled).map(|t| (t, Streams { video: true, audio: false }));
    let audio = q.audio_tracks.iter().filter(|t| streams.audio && heard(t, solo)).map(|t| (t, Streams { video: false, audio: true }));
    for (track, kind) in video.chain(audio) {
        for clip in track.items.iter().filter(|c| c.enabled) {
            let end = Tick(clip.start.0.saturating_add(clip.duration.0));
            if clip.start >= to || end <= from {
                continue;
            }
            let shown = nest.unwrap_or(clip.start);
            if let Some(ItemKind::Sequence(_)) = p.item(clip.item).map(|i| &i.kind) {
                let length = (clip.duration.0 as f64 * clip.speed.abs()) as i64;
                let inside = (clip.source_in, Tick(clip.source_in.0.saturating_add(length)));
                collect(p, clip.item, inside, Some(shown), kind, depth + 1, out);
            } else if let Some((media, _, _)) = p.resolve_media(clip.item) {
                out.entry(media).or_default().insert(shown);
            }
        }
    }
}

/// The missing clips an export of `range` in `seq` would use, in the order they are first seen.
pub(crate) fn list(s: &mut Session, seq: ItemId, range: (Tick, Tick), video: bool, audio: bool) -> Value {
    let missing = crate::relink::refresh(s);
    let mut uses = Uses::new();
    if !missing.is_empty() {
        collect(&s.project, seq, range, None, Streams { video, audio }, 0, &mut uses);
    }
    let mut rows: Vec<(Tick, Value)> = missing
        .iter()
        .filter(|m| m.status != "proxyMissing")
        .filter_map(|m| {
            let at = uses.get(&ItemId(m.item))?;
            let first = *at.first()?;
            Some((first, json!({"item": m.item, "name": m.name, "fileName": m.file_name, "path": m.path, "status": m.status, "uses": at.len(), "firstSeconds": first.seconds()})))
        })
        .collect();
    rows.sort_by_key(|(first, _)| *first);
    Value::Array(rows.into_iter().map(|(_, row)| row).collect())
}
