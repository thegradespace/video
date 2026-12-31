use filmcraft_time::FrameRate;
use serde_json::json;

use super::{Explainer, Line, Part, land};
use crate::Session;

fn made(dir: &std::path::Path, music: bool) -> Explainer {
    let rate = FrameRate { num: 30, den: 1 };
    let tone = |name: &str, seconds: usize| {
        let path = dir.join(name);
        let wav = filmcraft_export::write_wav(&vec![0.1; 48_000 * seconds], 1, 48_000, filmcraft_export::SampleFormat::Float32).unwrap();
        std::fs::write(&path, wav).unwrap();
        path
    };
    let part = |name: &str, frames: i64, words: &str| {
        let path = dir.join(name);
        let mut film = filmcraft_export::FilmWriter::new(&path, 320, 180, rate).unwrap();
        for _ in 0..frames {
            film.push(&[90; 320 * 180 * 4]).unwrap();
        }
        let lines = vec![Line { from: 0.25, to: 1.0, text: words.into() }];
        Part { film: film.finish().unwrap(), frames, voice: Some((tone(&format!("{name}.wav"), 1), 0.25)), lines }
    };
    let parts = vec![part("one.mp4", 47, "Where does it go?"), part("two.mp4", 61, "To the crew.")];
    Explainer { title: "Tickets".into(), width: 320, height: 180, rate, parts, music: music.then(|| (tone("music.wav", 9), -18.0)) }
}

#[test]
fn an_explainer_gets_a_sequence_of_its_own_and_one_undo_takes_it_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let before = s.project.clone();
    let open = s.state.active_sequence;

    let made = made(dir.path(), true);
    let sequence = land(&mut s, &made).unwrap();
    assert_eq!(s.state.active_sequence, Some(sequence));
    assert_eq!(s.project.sequence(open.unwrap()), before.sequence(open.unwrap()), "the open film is as it was");
    let q = s.active_sequence().unwrap().clone();
    let rate = q.settings.frame_rate;
    assert_eq!((q.settings.width, q.settings.height, rate), (320, 180, made.rate));
    let scenes: Vec<_> = q.video_tracks[0].items.iter().map(|i| (rate.frame_at(i.start), rate.frame_at(i.end()))).collect();
    assert_eq!(scenes, [(0, 47), (47, 108)], "no gap between the scenes");
    let voices: Vec<f64> = q.audio_tracks[0].items.iter().map(|i| i.start.seconds()).collect();
    assert!((voices[0] - 0.25).abs() < 0.02 && (voices[1] - 47.0 / 30.0 - 0.25).abs() < 0.02, "{voices:?}");
    assert_eq!(rate.frame_at(q.audio_tracks[1].items[0].end()), 108, "the music ends with the film");
    let lines: Vec<_> = q.caption_tracks[0].captions.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(lines, ["Where does it go?", "To the crew."]);

    let again = land(&mut s, &made).unwrap();
    assert_eq!(s.project.item(sequence).unwrap().name, "Tickets");
    assert_eq!(s.project.item(again).unwrap().name, "Tickets (2)");
    s.execute("edit.undo", json!({})).unwrap();

    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(*s.project, *before, "one undo step");
}

#[test]
fn an_explainer_with_a_missing_file_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::default();
    s.execute("file.openDemoProject", json!({})).unwrap();
    let before = s.project.clone();
    let mut made = made(dir.path(), false);
    made.parts[1].film = dir.path().join("gone.mp4");
    assert!(land(&mut s, &made).is_err());
    assert_eq!(*s.project, *before);
    made.parts.clear();
    assert!(land(&mut s, &made).is_err());
}
