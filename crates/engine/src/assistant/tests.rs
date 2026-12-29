use filmcraft_assistant::{Edge, Edit, Lane, Place, Range, Shot, sounds};
use filmcraft_media::DemoScene;
use filmcraft_project::transcript::{Speaker, Word};
use filmcraft_speech::FixedTranscriber;
use filmcraft_time::TICKS_PER_SECOND;

use super::*;
use crate::media_test_util::{make_movie, tmp_dir};
use crate::multicam_tests::{fixtures, import};

/// Someone says "One two three." from 4 s to 5.5 s of the recording, and "Four five." at 8 s.
fn ears() -> FixedTranscriber {
    let at = |s: f64| Tick::from_seconds_f64(s);
    let words = [("One", 4.0), ("two", 4.5), ("three.", 5.0), ("Four", 8.0), ("five.", 8.5)];
    let words = words.iter().map(|(t, s)| Word { text: (*t).into(), start: at(*s), end: at(s + 0.5), speaker: Some(0), confidence: 1.0 }).collect();
    FixedTranscriber {
        transcript: Transcript { language: "en".into(), speakers: vec![Speaker { name: "Speaker 1".into() }], words, ..Transcript::default() },
        id: "test".into(),
    }
}

fn look(s: &Session) -> Study {
    let mut study = Study::new(s, &Transcripts::new()).unwrap();
    study.look(Ok(&ears()), &Options::default(), &mut |_, _| true).unwrap();
    study
}

/// Two cameras of one event, both put at the start of the film, camera B on V2/A2.
fn two_cameras() -> Option<Session> {
    let (a, b, _) = fixtures()?;
    let mut s = Session::default();
    let items = import(&mut s, &[&a, &b]);
    s.execute("file.newSequence", json!({"name": "Talk", "fromItem": items[0].0, "video": 2, "audio": 2})).unwrap();
    let q = s.active_sequence().unwrap();
    let (v, a) = (q.video_tracks[1].id, q.audio_tracks[1].id);
    s.execute("timeline.place", json!({"item": items[1].0, "track": v.0, "audioTrack": a.0, "time": 0})).unwrap();
    Some(s)
}

fn id_of(study: &Study, name: &str) -> String {
    study.material().clips.iter().find(|c| c.name.starts_with(name)).unwrap_or_else(|| panic!("no {name}: {:?}", study.material().clips)).id.clone()
}

fn track<'a>(q: &'a Sequence, name: &str) -> &'a Track {
    q.all_tracks().find(|t| t.name == name).unwrap_or_else(|| panic!("no track {name}"))
}

/// The film after `edits`, which must all work, landed in the session.
fn apply(s: &mut Session, study: &Study, edits: &[Edit]) {
    let dir = tmp_dir("assistant");
    let done = study.run(&edits.iter().collect::<Vec<_>>(), &dir).unwrap();
    assert_eq!(done.failed, vec![None; edits.len()]);
    land(s, study, &done, "Assistant").unwrap();
}

/// Exactly one camera is heard at every moment: two would echo, none would lose what was said.
fn one_voice_throughout(q: &Sequence) {
    let mut on: Vec<TimeRange> = q.audio_tracks.iter().flat_map(|t| &t.items).filter(|i| i.enabled).map(|i| i.range()).collect();
    on.sort_by_key(|r| r.start);
    assert_eq!((on[0].start, on[on.len() - 1].end()), (Tick::ZERO, q.duration()));
    assert!(on.windows(2).all(|w| w[0].end() == w[1].start), "{on:?}");
}

#[test]
fn cameras_are_lined_up_by_their_sound_on_a_copy() {
    let Some(s) = two_cameras() else { return };
    let before = s.project.clone();
    let study = look(&s);
    assert!(Arc::ptr_eq(&before, &s.project), "the user's film is not touched");
    let lined = study.lined_up().unwrap();
    assert_eq!(lined.cameras.len(), 2);
    let q = study.s.active_sequence().unwrap();
    let rate = q.settings.frame_rate;
    // camera B started 121 234 samples after camera A
    let (a, b) = (&q.video_tracks[0].items[0], &q.video_tracks[1].items[0]);
    let late = b.start - a.start;
    assert!((late - Tick::from_units(121_234, 48_000)).abs() <= rate.frame_duration(), "{late:?}");
    assert_eq!(q.audio_tracks[1].items[0].start, b.start, "the sound moves with its picture");
    one_voice_throughout(q);

    let m = study.material();
    assert_eq!(m.clips.iter().filter(|c| c.what == What::Camera).count(), 2);
    assert_eq!(m.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["One two three.", "Four five."]);
    assert!(!m.stills.is_empty() && m.stills.iter().all(|x| x.jpeg.starts_with(&[0xff, 0xd8])));
    // both cameras are seen at the same moments
    let (ca, cb) = (id_of(&study, "camA"), id_of(&study, "camB"));
    let times = |id: &str| m.stills.iter().filter(|x| x.clip == id).map(|x| x.at).collect::<Vec<_>>();
    assert!(times(&cb).iter().all(|t| times(&ca).contains(t)));
}

#[test]
fn the_camera_switch_is_in_step_and_goes_back_in_one_undo() {
    let Some(mut s) = two_cameras() else { return };
    let before = s.project.clone();
    let study = look(&s);
    let (a, b) = (id_of(&study, "camA"), id_of(&study, "camB"));
    // camera B had not started at 0: camera A fills in
    let shots = vec![Shot { at: 0.0, clip: b.clone() }, Shot { at: 5.0, clip: a }, Shot { at: 9.0, clip: b }];
    apply(&mut s, &study, &[Edit::Angles(shots), Edit::Dissolve { at: 9.1, seconds: 0.5 }]);
    let q = s.active_sequence().unwrap();
    let main = track(q, MAIN_EDIT);
    let names: Vec<&str> = main.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["camA.mov", "camB.mov", "camA.mov", "camB.mov"]);
    assert!(main.items.windows(2).all(|w| w[0].end() == w[1].start), "no holes between shots");
    for shot in &main.items {
        let whole = q.video_tracks.iter().filter(|t| t.id != main.id).flat_map(|t| &t.items).find(|i| i.item == shot.item).unwrap();
        assert_eq!(shot.source_in - shot.start, whole.source_in - whole.start, "a shot shows what its camera filmed then");
    }
    assert_eq!(main.transitions.len(), 1);
    assert_eq!((main.transitions[0].from, main.transitions[0].to), (Some(main.items[2].id), Some(main.items[3].id)));
    assert_eq!(s.undo().as_deref(), Some("Assistant"));
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn either_camera_can_be_the_one_heard() {
    let Some(mut s) = two_cameras() else { return };
    for name in ["camB", "camA", "camB"] {
        let study = look(&s);
        apply(&mut s, &study, &[Edit::SpeechFrom(id_of(&study, name))]);
        let q = s.active_sequence().unwrap();
        one_voice_throughout(q);
        let longest = q.audio_tracks.iter().flat_map(|t| &t.items).filter(|i| i.enabled).max_by_key(|i| i.duration).unwrap();
        assert!(longest.name.starts_with(name), "{name}: {}", longest.name);
    }
}

#[test]
fn a_second_camera_switch_replaces_the_first() {
    let Some(mut s) = two_cameras() else { return };
    let study = look(&s);
    let shot = |at: f64, clip: String| Shot { at, clip };
    apply(&mut s, &study, &[Edit::Angles(vec![shot(0.0, id_of(&study, "camA")), shot(6.0, id_of(&study, "camB"))])]);
    let tracks = s.active_sequence().unwrap().video_tracks.len();
    let study = look(&s);
    assert_eq!(study.cameras.len(), 2, "the whole recordings are still the cameras");
    assert!(study.lined_up().is_none(), "and they are lined up already");
    apply(&mut s, &study, &[Edit::Angles(vec![shot(0.0, id_of(&study, "camA"))])]);
    let q = s.active_sequence().unwrap();
    let shots: Vec<&str> = track(q, MAIN_EDIT).items.iter().map(|i| i.name.as_str()).collect();
    // camera B runs half a second longer than A, and fills the end
    assert_eq!((q.video_tracks.len(), shots), (tracks, vec!["camA.mov", "camB.mov"]));
    assert!(track(q, MAIN_EDIT).items[0].duration > Tick(11 * TICKS_PER_SECOND));
}

#[test]
fn cutting_shortens_every_track_and_keeps_them_in_step() {
    let Some(mut s) = two_cameras() else { return };
    let study = look(&s);
    let long = study.s.active_sequence().unwrap().duration();
    let edits = [
        Edit::Remove(vec![Range { from: 1.0, to: 2.0 }, Range { from: 6.0, to: 7.5 }]),
        Edit::Captions,
        Edit::Fade { edge: Edge::Start, lane: Lane::Both, seconds: 0.5 },
        Edit::Fade { edge: Edge::End, lane: Lane::Both, seconds: 0.5 },
    ];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap();
    assert_eq!(long - q.duration(), Tick(5 * TICKS_PER_SECOND / 2));
    for (v, a) in q.video_tracks.iter().zip(&q.audio_tracks) {
        // the sound may be in more pieces than the picture, each in step with it
        for i in &a.items {
            let shown = v.item_at(i.start).unwrap();
            assert!(i.end() <= shown.end());
            assert_eq!(i.source_in - i.start, shown.source_in - shown.start);
        }
        let long = |t: &Track| t.items.iter().map(|i| i.duration.0).sum::<i64>();
        assert_eq!(long(v), long(a));
    }
    assert_eq!(q.caption_tracks.len(), 1);
    let faded = |t: &Track| t.transitions.iter().filter(|x| x.from.is_none() != x.to.is_none()).count();
    assert!(q.video_tracks.iter().map(faded).sum::<usize>() >= 2 && q.audio_tracks.iter().map(faded).sum::<usize>() >= 1);
    let first = q.caption_tracks[0].captions[0].start;
    let word = crate::transcript::sequence_words(&s)[0].start;
    assert!((first - word).abs() <= q.settings.frame_rate.frame_duration(), "captions follow the cut film");
}

#[test]
fn titles_sounds_and_music() {
    let dir = tmp_dir("assistant-sounds");
    let film = dir.join("talk.mov");
    make_movie(&film, DemoScene::Dunes, 320, 180, 240);
    let song = dir.join("song.wav");
    std::fs::write(&song, sounds::wav(&vec![0.2; 48_000 * 10])).unwrap();
    let mut s = Session::default();
    let items = import(&mut s, &[&film, &song]);
    s.execute("file.newSequence", json!({"name": "Talk", "fromItem": items[0].0, "video": 1, "audio": 1})).unwrap();
    let study = look(&s);
    assert!(study.lined_up().is_none() && study.cameras.is_empty());
    let f = id_of(&study, "song");
    let edits = [
        // the music is lowered before it is added in this list, and still found
        Edit::MusicUnder { clip: f.clone(), db: -12.0, fade: 0.5 },
        Edit::AddSound { clip: f.clone(), at: Range { from: 0.0, to: 10.0 }, db: -3.0 },
        Edit::Title { text: "Hello\nthere".into(), at: Range { from: 1.0, to: 3.0 }, place: Place::Lower },
        Edit::EffectSound { kind: sounds::Kind::Riser, at: Range { from: 2.0, to: 4.0 } },
        Edit::EffectSound { kind: sounds::Kind::Riser, at: Range { from: 7.0, to: 9.0 } },
    ];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap().clone();
    let music = q.audio_tracks.iter().flat_map(|t| &t.items).find(|i| i.item == items[1]).unwrap();
    assert_eq!(music.gain_db, -3.0);
    let level = music.effect("volume").unwrap().param("level").unwrap();
    let at = |t: f64| level.keyframes.iter().rfind(|k| k.time.seconds() <= t).map(|k| k.value.as_f64().unwrap());
    assert_eq!((at(4.2), at(7.0), at(8.7)), (Some(-12.0), Some(0.0), Some(-12.0)), "down under speech, up between");
    let effects = track(&q, "Effects");
    let r: Vec<(f64, f64)> = effects.items.iter().map(|i| (i.start.seconds(), i.end().seconds())).collect();
    assert_eq!(r, [(2.0, 4.0), (7.0, 9.0)], "both on one track");
    assert_eq!(effects.items[0].item, effects.items[1].item, "and one file");
    let title = q.video_tracks.iter().flat_map(|t| &t.items).find(|i| i.name == "Hello").unwrap();
    assert_eq!((title.start.seconds(), title.duration.seconds()), (1.0, 2.0));
    // it is drawn, inside the frame, in its lower part
    s.set_playhead(Tick(2 * TICKS_PER_SECOND));
    let with = s.render_program(1.0).unwrap();
    s.undo().unwrap();
    s.set_playhead(Tick(2 * TICKS_PER_SECOND));
    let without = s.render_program(1.0).unwrap();
    let (w, h, x, y) = (with.w, with.h, with.over_black_rgba8(), without.over_black_rgba8());
    let lit: Vec<(usize, usize)> = (0..w * h).filter(|p| (0..3).any(|c| x[p * 4 + c].abs_diff(y[p * 4 + c]) > 60)).map(|p| (p % w, p / w)).collect();
    assert!(lit.len() > 20, "{}", lit.len());
    assert!(lit.iter().all(|(px, py)| *px > w / 20 && *px < w * 19 / 20 && *py > h / 2 && *py < h * 19 / 20), "{:?}", lit.iter().map(|p| p.1).max());
}

#[test]
fn a_change_that_cannot_be_made_is_named_and_the_others_kept() {
    let Some(mut s) = two_cameras() else { return };
    let study = look(&s);
    let title = Edit::Title { text: "Hi".into(), at: Range { from: 0.0, to: 2.0 }, place: Place::Middle };
    let edits = [Edit::Dissolve { at: 3.0, seconds: 1.0 }, title, Edit::Volume { clip: "C99".into(), db: 3.0 }];
    let done = study.run(&edits.iter().collect::<Vec<_>>(), &tmp_dir("assistant")).unwrap();
    assert_eq!(done.failed.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true]);
    land(&mut s, &study, &done, "Assistant").unwrap();
    assert!(s.active_sequence().unwrap().video_tracks.iter().flat_map(|t| &t.items).any(|i| i.name == "Hi"));
}

#[test]
fn a_film_edited_meanwhile_is_left_alone() {
    let Some(mut s) = two_cameras() else { return };
    let study = look(&s);
    let done = study.run(&[], &tmp_dir("assistant")).unwrap();
    s.execute("sequence.addTracks", json!({"video": 1})).unwrap();
    let edited = s.project.clone();
    assert!(land(&mut s, &study, &done, "Assistant").is_err());
    assert!(Arc::ptr_eq(&edited, &s.project));
    // undoing that edit brings back the film the suggestions were made for
    s.undo().unwrap();
    land(&mut s, &study, &done, "Assistant").unwrap();
}

#[test]
fn locked_tracks_stop_a_cut() {
    let Some(mut s) = two_cameras() else { return };
    let study = look(&s);
    let done = study.run(&[], &tmp_dir("assistant")).unwrap();
    land(&mut s, &study, &done, "Line up").unwrap();
    let mut p = (*s.project).clone();
    p.sequence_mut(s.state.active_sequence.unwrap()).unwrap().audio_tracks[0].locked = true;
    s.project = Arc::new(p);
    let study = look(&s);
    let done = study.run(&[&Edit::Remove(vec![Range { from: 1.0, to: 2.0 }])], &tmp_dir("assistant")).unwrap();
    assert!(done.failed[0].as_deref().is_some_and(|e| e.contains("locked")), "{:?}", done.failed);
}

#[test]
fn an_empty_film_is_put_together_from_the_project() {
    let Some((a, b, _)) = fixtures() else { return };
    let mut s = Session::default();
    import(&mut s, &[&a, &b]);
    let study = look(&s);
    let lined = study.lined_up().unwrap();
    assert!(lined.built && lined.cameras.len() == 2);
    let done = study.run(&[], &tmp_dir("assistant")).unwrap();
    land(&mut s, &study, &done, "Assistant").unwrap();
    assert_eq!(s.active_sequence().unwrap().video_tracks.iter().filter(|t| !t.items.is_empty()).count(), 2);
}

#[test]
fn clips_with_nothing_in_common_are_not_cameras() {
    let Some((a, _, _)) = fixtures() else { return };
    let scene = tmp_dir("assistant-apart").join("dunes.mov");
    make_movie(&scene, DemoScene::Dunes, 320, 180, 120);
    let mut s = Session::default();
    import(&mut s, &[&a, &scene]);
    let study = look(&s);
    assert!(study.cameras.is_empty());
    let q = study.s.active_sequence().unwrap();
    assert_eq!(q.video_tracks.iter().map(|t| t.items.len()).max(), Some(2), "one after the other");
}

#[test]
fn stopping_and_long_films() {
    let Some(s) = two_cameras() else { return };
    for stop in [Step::Match, Step::Listen, Step::Pictures] {
        let mut study = Study::new(&s, &Transcripts::new()).unwrap();
        assert!(study.look(Ok(&ears()), &Options::default(), &mut |step, _| step != stop).is_err());
    }
    let mut study = look(&s);
    // the same clips cut into hundreds of pieces still give at most the allowed number of stills
    let cuts: Vec<Range> = (0..100).map(|i| Range { from: f64::from(i) * 0.1, to: f64::from(i) * 0.1 + 0.05 }).collect();
    let done = study.run(&[&Edit::Remove(cuts)], &tmp_dir("assistant")).unwrap();
    study.s.project = done.project_for_tests();
    study.cameras.clear();
    study.describe(None).unwrap();
    assert!(study.material().clips.len() > filmcraft_assistant::MAX_STILLS);
    assert!(study.pictures(&mut |_, _| true).unwrap().len() <= filmcraft_assistant::MAX_STILLS);
}

#[test]
fn transcripts_are_not_made_twice() {
    let Some(s) = two_cameras() else { return };
    let first = look(&s);
    assert!(!first.transcripts().is_empty());
    let mut again = Study::new(&s, first.transcripts()).unwrap();
    let silent = FixedTranscriber { transcript: Transcript::default(), id: "never".into() };
    again.look(Ok(&silent), &Options::default(), &mut |_, _| true).unwrap();
    assert_eq!(again.material().lines, first.material().lines);
}
