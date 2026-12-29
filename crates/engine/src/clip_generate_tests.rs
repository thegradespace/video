use serde_json::json;

use super::{ClipFilm, Fit, Limits, add, land, last_frame, selected, swap};
use crate::Session;
use filmcraft_project::{ClipId, ItemId, TrackItem};
use filmcraft_time::Tick;

fn demo() -> (Session, ClipId) {
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
    (s, clip)
}

fn item(s: &Session, c: ClipId) -> TrackItem {
    s.active_sequence().unwrap().find_item(c).unwrap().1.clone()
}

/// The track a clip is on, counted from the bottom.
fn row(s: &Session, c: ClipId) -> usize {
    s.active_sequence().unwrap().video_tracks.iter().position(|t| t.item(c).is_some()).unwrap()
}

/// A result of five seconds.
fn result(s: &mut Session) -> ItemId {
    let v = s.execute("file.newColorMatte", json!({"color": "#404040", "name": "Result", "seconds": 5.0})).unwrap();
    ItemId(v["item"].as_u64().unwrap())
}

#[test]
fn a_continuation_uses_free_space_and_never_covers_a_cut_silently() {
    let (mut s, first) = demo();
    let made = result(&mut s);
    let before = s.active_sequence().unwrap().clone();
    // another clip follows: nothing is moved or overwritten
    let (new, above) = land(&mut s, made, first, Fit::After).unwrap();
    assert!(above);
    assert_eq!((item(&s, new).start, row(&s, new)), (item(&s, first).end(), row(&s, first) + 1));
    for old in before.all_tracks().flat_map(|t| &t.items) {
        assert_eq!(&item(&s, old.id), old);
    }
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.active_sequence().unwrap(), &before, "one undo step");
    // at the end of the track there is room
    let last = before.video_tracks[0].items.last().unwrap().id;
    let (new, above) = land(&mut s, made, last, Fit::After).unwrap();
    assert!(!above);
    assert_eq!((item(&s, new).start, row(&s, new)), (item(&s, last).end(), 0));
    assert!(item(&s, new).source_in > Tick::ZERO, "the shared frame is not shown twice");
}

#[test]
fn effects_and_new_versions_lie_on_the_clip_under_a_look() {
    let (mut s, first) = demo();
    s.execute("presets.applyToSequence", json!({"preset": "Film bars ▸ Wide"})).unwrap();
    let top = s.active_sequence().unwrap().video_tracks.len();
    let made = result(&mut s);
    for (fit, blend) in [(Fit::Over, "Screen"), (Fit::Instead, "Normal")] {
        let (new, _) = land(&mut s, made, first, fit).unwrap();
        let (it, under) = (item(&s, new), item(&s, first));
        assert_eq!((it.start, row(&s, new)), (under.start, row(&s, first) + 1));
        assert!(it.duration <= under.duration);
        assert!(row(&s, new) < top, "below the look");
        let mode = it.effects.iter().find(|e| e.effect == "opacity").and_then(|e| e.param("blend")).map(|p| p.value.clone());
        let want = filmcraft_project::effect::BLEND_MODES.iter().position(|m| *m == blend).unwrap();
        assert_eq!(mode, Some(filmcraft_project::ParamValue::Choice(want as u32)));
        s.execute("edit.undo", json!({})).unwrap();
    }
    s.execute("timeline.select", json!({"clips": [first.0]})).unwrap();
    s.execute("edit.clear", json!({})).unwrap();
    assert!(land(&mut s, made, first, Fit::Over).is_err(), "the clip is gone");
}

#[test]
fn a_clip_is_sent_alone_small_and_silent() {
    let (mut s, first) = demo();
    s.execute("timeline.select", json!({"clips": [first.0]})).unwrap();
    assert_eq!(selected(&s).map(|i| i.id), Some(first));
    let jpeg = last_frame(&s, first, 640).unwrap();
    assert_eq!(jpeg[..2], [0xff, 0xd8]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.mp4");
    let film = ClipFilm::new(&s, first).unwrap();
    let seconds = film.seconds();
    assert_eq!(seconds, item(&s, first).duration.seconds());
    film.write(&path, Limits { longest: 640, kbps: 1000 }, &|_| true).unwrap();
    let size = std::fs::metadata(&path).unwrap().len() as f64;
    assert!(size > 1000.0 && size < seconds * 1_000_000.0 / 8.0 * 1.6 + 50_000.0, "{size} bytes for {seconds} s");
    let p = path.to_string_lossy().into_owned();
    let id = ItemId(s.execute("file.import", json!({"paths": [p]})).unwrap()["items"][0].as_u64().unwrap());
    assert_eq!(s.project.source_streams(id), (true, false));
    let stop = dir.path().join("stopped.mp4");
    assert!(ClipFilm::new(&s, first).unwrap().write(&stop, Limits { longest: 640, kbps: 1000 }, &|_| false).is_err());
}

#[test]
fn a_new_file_gets_its_own_track_and_ends_with_the_film() {
    let (mut s, _) = demo();
    let before = s.active_sequence().unwrap().clone();
    let (one, two) = (result(&mut s), result(&mut s));
    let whole = add(&mut s, one, Tick::ZERO, false, 0.0).unwrap();
    let full = item(&s, whole[0]).duration;
    for old in before.all_tracks().flat_map(|t| &t.items) {
        assert_eq!(&item(&s, old.id), old, "nothing else moves");
    }
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.active_sequence().unwrap(), &before, "one undo step");

    let late = before.duration() - Tick(full.0 / 2);
    let cut = add(&mut s, one, late, true, 0.0).unwrap();
    assert_eq!(s.active_sequence().unwrap().duration(), before.duration(), "cut off where the film ends");
    // another take keeps the place and still ends with the film
    swap(&mut s, &cut, two, true).unwrap();
    let it = item(&s, cut[0]);
    assert_eq!((it.item, it.start), (two, late));
    assert_eq!(s.active_sequence().unwrap().duration(), before.duration());
    s.execute("edit.clear", json!({"clips": [cut[0].0]})).unwrap();
    assert!(swap(&mut s, &cut, one, true).is_err(), "the clip is gone");
}
