use serde_json::json;

use super::{BARS, CAMERA, LOOKS, builtins, folder_of};
use crate::Session;
use filmcraft_project::{ClipId, ItemKind, TrackItem};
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

fn count(s: &Session, c: ClipId, effect: &str) -> usize {
    item(s, c).effects.iter().filter(|e| e.effect == effect).count()
}

fn names(folder: &str) -> Vec<String> {
    builtins().into_iter().map(|p| p.name).filter(|n| folder_of(n) == Some(folder)).collect()
}

fn film_layers(s: &Session) -> Vec<TrackItem> {
    let q = s.active_sequence().unwrap();
    q.video_tracks.iter().flat_map(|t| &t.items).filter(|i| matches!(s.project.item(i.item).unwrap().kind, ItemKind::AdjustmentLayer { .. })).cloned().collect()
}

/// The picture has to cover its whole frame at every moment of every move: a gap is a black edge.
#[test]
fn camera_moves_never_show_an_edge() {
    let (s, clip) = demo();
    let it = item(&s, clip);
    // upright and square photos too
    for size in [(1920u32, 1080u32), (1080, 1920), (3024, 4032), (1000, 1000)] {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        for p in builtins().iter().filter(|p| folder_of(&p.name) == Some(CAMERA)) {
            let e = &crate::presets::instantiate(p, &it, size)[0];
            for step in 0..=400 {
                let t = it.source_in + Tick((it.duration.0 as i128 * step / 400) as i64);
                let v = |id: &str| e.param(id).unwrap().value_at(t);
                let num = |id: &str| v(id).as_f64().unwrap();
                let vec = |id: &str| match v(id) {
                    filmcraft_project::ParamValue::Vec2(p) => p,
                    other => panic!("{id}: {other:?}"),
                };
                let (scale, turn) = (num("scale_height") / 100.0, num("rotation").to_radians());
                let (a, b) = (vec("anchor"), vec("position"));
                // each corner of the frame, taken back into the picture
                for (x, y) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
                    let (dx, dy) = ((x - b.x) / scale, (y - b.y) / scale);
                    let (px, py) = (a.x + dx * turn.cos() + dy * turn.sin(), a.y - dx * turn.sin() + dy * turn.cos());
                    assert!(
                        px >= -0.01 && py >= -0.01 && px <= w + 0.01 && py <= h + 0.01,
                        "{} {size:?} step {step}: corner {x},{y} reads {px:.1},{py:.1}",
                        p.name
                    );
                }
            }
        }
    }
}

#[test]
fn a_camera_move_keeps_the_clips_own_framing() {
    let (mut s, clip) = demo();
    let before = item(&s, clip).effect("motion").unwrap().clone();
    s.execute("presets.apply", json!({"preset": "Camera moves ▸ Push in", "clips": [clip.0]})).unwrap();
    assert_eq!(item(&s, clip).effect("motion").unwrap(), &before);
}

#[test]
fn a_second_preset_of_a_folder_takes_the_place_of_the_first() {
    let (mut s, clip) = demo();
    for name in names(CAMERA) {
        s.execute("presets.apply", json!({"preset": name, "clips": [clip.0]})).unwrap();
        assert_eq!(count(&s, clip, "transform"), 1, "{name}");
    }
    let base = (count(&s, clip, "lumetri"), count(&s, clip, "noise"));
    for name in names(LOOKS) {
        s.execute("presets.apply", json!({"preset": name, "clips": [clip.0]})).unwrap();
        assert_eq!((count(&s, clip, "lumetri"), count(&s, clip, "noise")), (base.0 + 1, base.1 + 1), "{name}");
    }
    for name in names(BARS) {
        s.execute("presets.apply", json!({"preset": name, "clips": [clip.0]})).unwrap();
        assert_eq!(count(&s, clip, "crop"), 1, "{name}");
    }
    assert_eq!(count(&s, clip, "transform"), 1, "looks and bars leave the camera move alone");
}

#[test]
fn trimming_the_clip_does_not_make_moves_pile_up_but_hand_changes_are_kept() {
    let (mut s, clip) = demo();
    s.execute("presets.apply", json!({"preset": "Camera moves ▸ Push in", "clips": [clip.0]})).unwrap();
    s.edit_sequence("Trim", |q, _, _| {
        let it = q.find_item_mut(clip).unwrap().1;
        it.duration = Tick(it.duration.0 / 2);
        Ok(())
    })
    .unwrap();
    s.execute("presets.apply", json!({"preset": "Camera moves ▸ Pan left", "clips": [clip.0]})).unwrap();
    assert_eq!(count(&s, clip, "transform"), 1);
    s.edit_sequence("By hand", |q, _, _| {
        let it = q.find_item_mut(clip).unwrap().1;
        it.effect_mut("transform").unwrap().params.get_mut("scale_height").unwrap().value = filmcraft_project::ParamValue::Float(130.0);
        Ok(())
    })
    .unwrap();
    s.execute("presets.apply", json!({"preset": "Camera moves ▸ Drift", "clips": [clip.0]})).unwrap();
    assert_eq!(count(&s, clip, "transform"), 2);
}

#[test]
fn a_look_covers_the_whole_film_on_one_layer_and_undoes_in_one_step() {
    let (mut s, clip) = demo();
    s.state.selection = vec![clip];
    let before = s.project.clone();
    let old_layers = film_layers(&s).len();
    let end = s.active_sequence().unwrap().all_tracks().flat_map(|t| &t.items).map(TrackItem::end).max().unwrap();
    for name in ["Cinematic looks ▸ Warm story", "Cinematic looks ▸ Classic mono", "Film bars ▸ Wide"] {
        s.execute("presets.applyToSequence", json!({"preset": name})).unwrap();
    }
    let layers = film_layers(&s);
    assert_eq!(layers.len(), old_layers + 1);
    let layer = layers.iter().find(|i| i.name == "Film look").unwrap();
    assert_eq!((layer.start, layer.end()), (Tick(0), end));
    for (effect, n) in [("lumetri", 1), ("noise", 1), ("crop", 1)] {
        assert_eq!(layer.effects.iter().filter(|e| e.effect == effect).count(), n, "{effect}");
    }
    assert_eq!(s.active_sequence().unwrap().video_tracks.last().unwrap().items[0].id, layer.id, "above everything else");
    assert_eq!(s.state.selection, vec![clip]);
    for _ in 0..3 {
        s.execute("edit.undo", json!({})).unwrap();
    }
    assert_eq!(*s.project, *before);
    assert!(s.execute("presets.applyToSequence", json!({"preset": "Camera moves ▸ Drift"})).is_err());
}
