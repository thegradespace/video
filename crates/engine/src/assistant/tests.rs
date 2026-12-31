use filmcraft_assistant::{Backing, Captions, Edge, Edit, Ground, Keep, Lane, Look, Place, Range, Shape, Shot, sounds};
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
        Edit::Captions(Captions::default()),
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
    let mut again = Study::new(&s, &first.transcripts()).unwrap();
    let silent = FixedTranscriber { transcript: Transcript::default(), id: "never".into() };
    again.look(Ok(&silent), &Options::default(), &mut |_, _| true).unwrap();
    assert_eq!(again.material().lines, first.material().lines);
}

/// Ten seconds of one speaker on V1/A1, with music under the whole of it on A2.
fn talk(name: &str) -> (Session, std::path::PathBuf) {
    let dir = tmp_dir(name);
    let film = dir.join("talk.mov");
    make_movie(&film, DemoScene::Dunes, 640, 360, 240);
    let song = dir.join("song.wav");
    std::fs::write(&song, sounds::wav(&vec![0.2; 48_000 * 30])).unwrap();
    let mut s = Session::default();
    let items = import(&mut s, &[&film, &song]);
    s.execute("file.newSequence", json!({"name": "Talk", "fromItem": items[0].0, "video": 1, "audio": 1})).unwrap();
    let long = s.active_sequence().unwrap().duration();
    s.execute("timeline.place", json!({"item": items[1].0, "audioTrack": "new", "time": 0, "duration": long.0, "video": false})).unwrap();
    (s, dir)
}

fn r(from: f64, to: f64) -> Range {
    Range { from, to }
}

/// The colours of the film at `t`, as rows of RGBA.
fn seen(s: &mut Session, t: f64) -> (usize, usize, Vec<u8>) {
    s.set_playhead(Tick::from_seconds_f64(t));
    let i = s.render_program(1.0).unwrap();
    (i.w, i.h, i.over_black_rgba8())
}

fn near(a: Tick, b: f64) -> bool {
    (a.seconds() - b).abs() < 0.05
}

fn words(s: &Session) -> Vec<(String, f64)> {
    crate::transcript::sequence_words(s).iter().map(|w| (w.text.clone(), w.start.seconds())).collect()
}

#[test]
fn speed_and_moves_carry_every_track_and_leave_the_music_whole() {
    let (mut s, _) = talk("assistant-speed");
    let long = s.active_sequence().unwrap().duration().seconds();
    let study = look(&s);
    // 6 to 7 at half speed adds a second; then "Four five." opens the film
    let edits = [Edit::Speed { at: r(6.0, 7.0), percent: 50.0 }, Edit::Move { from: r(7.5, 9.5), to: 0.0 }, Edit::Remove(vec![r(1.0, 2.0)])];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap();
    q.check().unwrap();
    assert!(near(q.duration(), long), "one second out, one more in: {}", q.duration().seconds());
    let v = &q.video_tracks[0];
    assert!(v.items.windows(2).all(|w| w[0].end() == w[1].start), "no holes: {:?}", v.items.iter().map(|i| i.range()).collect::<Vec<_>>());
    for i in &v.items {
        let a = q.audio_tracks[0].item_at(i.start).unwrap();
        assert_eq!((a.range(), a.source_in, a.speed, a.link), (i.range(), i.source_in, i.speed, i.link), "the sound goes with its picture");
    }
    let slow: Vec<_> = v.items.iter().filter(|i| (i.speed - 0.5).abs() < 0.01).collect();
    assert!(slow.len() == 1 && near(slow[0].duration, 2.0) && near(slow[0].source_in, 6.0));
    assert!(near(v.items[0].source_in, 7.5) && near(v.items[0].duration, 2.0));
    let w = words(&s);
    assert!((w.iter().find(|w| w.0 == "Four").unwrap().1 - 0.5).abs() < 0.05, "{w:?}");
    assert!((w.iter().find(|w| w.0 == "One").unwrap().1 - 5.0).abs() < 0.05, "moved 2 later, cut 1: {w:?}");
    // the cut takes its second out of the music too, the rest leaves it alone
    let music = &q.audio_tracks[1].items;
    assert!(
        music.iter().all(|i| i.speed == 1.0) && near(music.iter().map(|i| i.end()).max().unwrap(), long),
        "{:?}",
        music.iter().map(|i| i.range()).collect::<Vec<_>>()
    );
    assert_eq!(music.len(), 2);
}

#[test]
fn a_look_colours_the_film_and_a_new_one_replaces_it() {
    let (mut s, _) = talk("assistant-look");
    let grey = |(_, _, p): &(usize, usize, Vec<u8>)| p.chunks(4).all(|c| c[0].abs_diff(c[1]) < 6 && c[1].abs_diff(c[2]) < 6);
    let plain = seen(&mut s, 3.0);
    assert!(!grey(&plain));
    let study = look(&s);
    apply(
        &mut s,
        &study,
        &[Edit::Look { look: Look::Mono, percent: 100.0, at: None }, Edit::Title { text: "Hi".into(), at: r(1.0, 2.0), place: Place::Middle }],
    );
    assert!(grey(&seen(&mut s, 3.0)) && grey(&seen(&mut s, 8.0)));
    let study = look(&s);
    let layer = study.material().clips.iter().find(|c| c.what == What::Layer).unwrap();
    assert_eq!(layer.name, "Look: Black and white 100%");
    let before = study.s.active_sequence().unwrap().video_tracks.len();
    // warm for the first half only, and weaker
    apply(&mut s, &study, &[Edit::Look { look: Look::Warm, percent: 50.0, at: Some(r(0.0, 5.0)) }]);
    let q = s.active_sequence().unwrap();
    assert_eq!((q.video_tracks.len(), track(q, "Look").items.len()), (before, 2), "on the same track, one after the other");
    let warm = seen(&mut s, 3.0);
    let red = |i: &(usize, usize, Vec<u8>)| i.2.chunks(4).map(|c| i64::from(c[0]) - i64::from(c[2])).sum::<i64>();
    assert!(!grey(&warm) && red(&warm) > red(&plain) && grey(&seen(&mut s, 8.0)));
    // titles stay above the colour
    let place = |q: &Sequence, name: &str| q.video_tracks.iter().position(|t| t.items.iter().any(|i| i.name.starts_with(name))).unwrap();
    let q = s.active_sequence().unwrap();
    assert!(place(q, "Hi") > place(q, "Look"));
    let study = look(&s);
    let all: Vec<String> = study.material().clips.iter().filter(|c| c.what == What::Layer).map(|c| c.id.clone()).collect();
    apply(&mut s, &study, &[Edit::TakeOut { clips: all, captions: false }]);
    assert_eq!(seen(&mut s, 3.0).2, plain.2, "taken out, the film is as it was");
    assert!(s.active_sequence().unwrap().video_tracks.iter().all(|t| t.name != "Look"));
}

#[test]
fn zooms_go_where_they_are_told_and_fill_the_frame() {
    let (mut s, _) = talk("assistant-zoom");
    let plain = seen(&mut s, 5.0);
    let study = look(&s);
    let edits = [
        Edit::Remove(vec![r(0.0, 1.0)]),
        Edit::Zoom { at: r(5.0, 7.0), percent: 200.0, x: 0.0, y: 0.0, slow: false },
        Edit::Zoom { at: r(8.0, 10.0), percent: 150.0, x: 0.5, y: 0.5, slow: true },
    ];
    apply(&mut s, &study, &edits);
    let zooms = track(s.active_sequence().unwrap(), "Zoom");
    assert!(near(zooms.items[0].start, 4.0) && near(zooms.items[1].start, 7.0), "after the cut");
    // the same moment of the recording, now a second earlier: its top left quarter fills the frame
    let big = seen(&mut s, 4.0);
    let at = |i: &(usize, usize, Vec<u8>), x: usize, y: usize| -> Vec<i32> { i.2[(y * i.0 + x) * 4..][..3].iter().map(|v| i32::from(*v)).collect() };
    let mut off = 0;
    for (x, y) in [(40, 40), (200, 60), (90, 120), (300, 170), (250, 30)] {
        off += at(&plain, x, y).iter().zip(at(&big, x * 2, y * 2)).map(|(a, b)| (a - b).abs()).max().unwrap();
    }
    assert!(off < 5 * 14, "{off}");
    let (start, late) = (seen(&mut s, 7.0), seen(&mut s, 8.4));
    s.undo().unwrap();
    assert_eq!(start.2, seen(&mut s, 8.0).2, "a slow zoom starts from the whole picture");
    assert_ne!(late.2, seen(&mut s, 9.4).2);
}

#[test]
fn an_upright_film_keeps_the_person_and_the_titles() {
    let (mut s, _) = talk("assistant-shape");
    let study = look(&s);
    apply(&mut s, &study, &[Edit::Title { text: "A longer title".into(), at: r(0.0, 9.0), place: Place::Lower }]);
    let study = look(&s);
    let v = id_of(&study, "talk");
    let edits = [Edit::Shape { shape: Shape::Upright, keep: vec![Keep { clip: v, x: 0.0 }] }, Edit::Captions(Captions::default())];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap().clone();
    assert_eq!((q.settings.width, q.settings.height), (360, 640));
    let place = q.video_tracks[0].items[0].effect("motion").unwrap().vec2_at("position", Tick::ZERO);
    // 640 x 360 fills 360 x 640 at 178 per cent; its left edge is the frame's left edge
    assert!((place.x - 640.0 * 640.0 / 360.0 / 2.0).abs() < 1.0 && place.y == 320.0, "{place:?}");
    let (w, h, p) = seen(&mut s, 7.0);
    let empty = p.chunks(4).filter(|c| c[0] == 0 && c[1] == 0 && c[2] == 0).count();
    assert!(empty * 50 < w * h, "no black bars: {empty}");
    let title = q.video_tracks.iter().flat_map(|t| &t.items).find(|i| i.name.starts_with("A longer")).unwrap();
    assert_eq!(super::picture::title_of(title, 640).unwrap().1, Place::Lower);
    let size = title.effect("graphic_text").unwrap().f64_at("size", Tick::ZERO);
    assert!(size * 0.55 * 14.0 < 360.0, "it fits: {size}");
    assert!(q.caption_tracks[0].captions.iter().flat_map(|c| c.text.lines()).all(|l| l.chars().count() <= 20));
    let again = look(&s).run(&[&Edit::Shape { shape: Shape::Upright, keep: vec![] }], &tmp_dir("assistant")).unwrap();
    assert!(again.failed[0].is_some());
}

#[test]
fn what_was_made_before_a_new_shape_fits_it() {
    let (mut s, _) = talk("assistant-reshape");
    let study = look(&s);
    let zoom = Edit::Zoom { at: r(0.0, 9.0), percent: 130.0, x: 0.5, y: 0.5, slow: false };
    let title = Edit::Title { text: "Hi".into(), at: r(0.0, 2.0), place: Place::Lower };
    apply(&mut s, &study, &[Edit::Look { look: Look::Mono, percent: 100.0, at: None }, zoom, title]);
    let size = |s: &Session| {
        let q = s.active_sequence().unwrap();
        let title = q.video_tracks.iter().flat_map(|t| &t.items).find(|i| i.name == "Hi").unwrap();
        title.effect("graphic_text").unwrap().f64_at("size", Tick::ZERO)
    };
    let before = size(&s);
    let study = look(&s);
    apply(&mut s, &study, &[Edit::Shape { shape: Shape::Upright, keep: vec![] }]);
    assert!((size(&s) - before).abs() < 0.5, "a short title is as large as it was: {} of {before}", size(&s));
    let (w, h, p) = seen(&mut s, 5.0);
    assert_eq!((w, h), (360, 640));
    let coloured = |y: usize| p[y * w * 4..(y + 1) * w * 4].chunks(4).filter(|c| c[0].abs_diff(c[2]) > 12).count();
    let rows: Vec<usize> = (0..h).filter(|y| coloured(*y) > 0).collect();
    let bright = |p: &[u8]| p[480 * w * 4..].chunks(4).filter(|c| c[..3].iter().all(|v| *v > 250)).count();
    let without = bright(&p);
    assert!(bright(&seen(&mut s, 1.0).2) > without + 30, "the title shows low on the taller frame");
    assert!(rows.is_empty(), "the look and the zoom reach every row: {:?} to {:?}", rows.first(), rows.last());
}

#[test]
fn titles_and_captions_are_changed_and_not_doubled() {
    let (mut s, _) = talk("assistant-change");
    let study = look(&s);
    apply(&mut s, &study, &[Edit::Title { text: "Helo".into(), at: r(1.0, 3.0), place: Place::Lower }, Edit::Captions(Captions::default())]);
    let study = look(&s);
    let m = study.material();
    let title = m.clips.iter().find(|c| c.what == What::Title).unwrap();
    assert_eq!(title.note, "says \"Helo\", place lower");
    assert!(m.captions.as_deref().is_some_and(|c| c.contains("style box") && c.contains("amount 100")), "{:?}", m.captions);
    let style = Captions { size: Some(150.0), color: Some([255, 204, 0]), backing: Some(Backing::Outline), place: Some(Place::Middle) };
    let edits = [Edit::ChangeTitle { clip: title.id.clone(), text: Some("Hello".into()), at: Some(r(2.0, 5.0)), place: None }, Edit::Captions(style)];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap();
    let titles: Vec<_> = q.video_tracks.iter().flat_map(|t| &t.items).filter(|i| i.name == "Hello").collect();
    assert_eq!((titles.len(), q.caption_tracks.len()), (1, 1));
    assert!(near(titles[0].start, 2.0) && near(titles[0].duration, 3.0));
    assert_eq!((q.caption_tracks[0].style.size, q.caption_tracks[0].style.color), (81.0, [255, 204, 0, 255]));
    let study = look(&s);
    apply(&mut s, &study, &[Edit::TakeOut { clips: vec![], captions: true }]);
    assert!(s.active_sequence().unwrap().caption_tracks.is_empty());
}

#[test]
fn moving_words_land_when_they_are_said() {
    let (mut s, _) = talk("assistant-words");
    let study = look(&s);
    let big = vec!["Two".to_owned()];
    let edits = [Edit::Remove(vec![r(0.0, 2.0)]), Edit::MovingWords { at: vec![r(3.5, 6.0)], ground: Ground::Paper, accent: [0xd6, 0x45, 0x2b], big }];
    apply(&mut s, &study, &edits);
    let q = s.active_sequence().unwrap().clone();
    let t = track(&q, "Moving words");
    assert_eq!(t.items.len(), 1);
    assert!(near(t.items[0].start, 1.5) && near(t.items[0].duration, 2.5));
    assert!(q.video_tracks.iter().all(|t| !t.items.is_empty()), "no empty track is left behind");
    // "One" is said at 2.0 now, "two" at 2.5, "three." at 3.0
    let ink = |i: &(usize, usize, Vec<u8>)| i.2.chunks(4).filter(|c| c[0].abs_diff(0xf6) > 40 || c[1].abs_diff(0xf2) > 40).count();
    let counts: Vec<usize> = [1.8, 2.3, 2.8, 3.4].iter().map(|t| ink(&seen(&mut s, *t))).collect();
    assert_eq!(counts[0], 0, "nothing before the first word");
    assert!(counts.windows(2).all(|w| w[1] > w[0] + 50), "{counts:?}");
    let m = look(&s);
    assert!(m.material().clips.iter().any(|c| c.what == What::Layer && c.name == "Moving words"));
    // and with the film cut again, the words go with the voice
    apply(&mut s, &m, &[Edit::Move { from: r(1.5, 4.0), to: 0.0 }]);
    assert!(track(s.active_sequence().unwrap(), "Moving words").items[0].start == Tick::ZERO);
}

#[test]
fn a_skills_files_reach_the_film_only_when_used() {
    let (mut s, dir) = talk("assistant-lent");
    let (a, b) = (dir.join("opening.wav"), dir.join("spare.wav"));
    for f in [&a, &b] {
        std::fs::write(f, sounds::wav(&vec![0.2; 48_000 * 2])).unwrap();
    }
    let mut study = Study::new(&s, &Transcripts::new()).unwrap();
    study.lend(&[a, b]).unwrap();
    study.look(Ok(&ears()), &Options::default(), &mut |_, _| true).unwrap();
    let id = id_of(&study, "opening");
    assert!(study.fits(&s), "the person's film is not touched");
    apply(&mut s, &study, &[Edit::AddSound { clip: id, at: r(0.0, 2.0), db: 0.0 }]);
    let names: Vec<&str> = s.project.items.values().map(|i| i.name.as_str()).collect();
    assert!(names.contains(&"opening.wav") && !names.contains(&"spare.wav"), "{names:?}");
}
