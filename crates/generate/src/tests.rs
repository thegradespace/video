use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use serde_json::{Value, json};

use crate::{Clip, Control, Overlay, Picture, Price, Provider, Request, Secret, Shape, Sharpness, Transport, pending, resume, run, voices};

type Answer = Result<(u16, Vec<u8>), String>;

/// Answers in order and remembers what was asked.
#[derive(Default)]
struct Script {
    answers: RefCell<VecDeque<Answer>>,
    asked: RefCell<Vec<(String, String, Option<String>, Value)>>,
}

impl Script {
    fn new(answers: Vec<Answer>) -> Self {
        Self { answers: RefCell::new(answers.into()), asked: RefCell::default() }
    }
    fn next(&self, how: &str, url: &str, header: Option<(&str, &str)>, body: &[u8]) -> Answer {
        let header = header.map(|(n, v)| format!("{n}: {v}"));
        self.asked.borrow_mut().push((how.into(), url.into(), header, serde_json::from_slice(body).unwrap_or(Value::Null)));
        self.answers.borrow_mut().pop_front().unwrap_or_else(|| panic!("nothing scripted for {how} {url}"))
    }
}

impl Transport for Script {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8], _: u64) -> Answer {
        // only fal is told how long to keep its files
        assert_eq!(headers.len(), if url.starts_with("https://queue.fal.run/") { 2 } else { 1 });
        self.next("POST", url, Some(headers[0]), body)
    }
    fn get(&self, url: &str, header: Option<(&str, &str)>, _: u64) -> Answer {
        self.next("GET", url, header, b"")
    }
    fn pause(&self) -> Duration {
        Duration::ZERO
    }
}

fn ok(v: Value) -> Answer {
    Ok((200, v.to_string().into_bytes()))
}

fn shot(picture: bool) -> Request {
    let picture = picture.then(|| Picture { mime: "image/jpeg", bytes: vec![1, 2, 3] });
    Request::Video { prompt: "Slow push in, morning light".into(), picture, long: false, shape: Shape::Upright }
}

fn accepted() -> Answer {
    let at = "https://queue.fal.run/fal-ai/kling-video/requests/abc-1";
    ok(json!({"request_id": "abc-1", "status_url": format!("{at}/status"), "response_url": at}))
}

fn key() -> Secret {
    Secret::new(" top-secret \n")
}

#[test]
fn a_photo_becomes_a_shot() {
    let dir = tempfile::tempdir().unwrap();
    let net = Script::new(vec![
        accepted(),
        ok(json!({"status": "IN_QUEUE"})),
        Err("reset".into()),
        ok(json!({"status": "IN_PROGRESS"})),
        ok(json!({"status": "COMPLETED"})),
        ok(json!({"video": {"url": "https://v3.fal.media/files/x.mp4"}})),
        Ok((200, b"film".to_vec())),
    ]);
    let files = run(&net, &shot(true), &key(), dir.path(), &Control::default()).unwrap();
    assert_eq!(files, [dir.path().join("Shot Slow push in morning light.mp4")]);
    assert_eq!(std::fs::read(&files[0]).unwrap(), b"film");
    assert!(pending(dir.path()).is_empty());
    let asked = net.asked.borrow();
    assert_eq!(asked.iter().filter(|a| a.0 == "POST").count(), 1);
    assert_eq!(asked[0].1, "https://queue.fal.run/fal-ai/kling-video/v2.5-turbo/pro/image-to-video");
    assert_eq!(asked[0].2.as_deref(), Some("Authorization: Key top-secret"));
    assert_eq!(asked[0].3, json!({"prompt": "Slow push in, morning light", "duration": "5", "image_url": "data:image/jpeg;base64,AQID"}));
    assert_eq!(asked.last().unwrap().2, None, "the download carries no key");
}

#[test]
fn words_alone_take_the_shape_of_the_film() {
    let dir = tempfile::tempdir().unwrap();
    let net = Script::new(vec![Ok((402, b"{}".to_vec()))]);
    let e = run(&net, &shot(false), &key(), dir.path(), &Control::default()).unwrap_err();
    assert!(e.contains("no credit"), "{e}");
    let asked = net.asked.borrow();
    assert!(asked[0].1.ends_with("text-to-video"));
    assert_eq!(asked[0].3["aspect_ratio"], "9:16");
}

#[test]
fn a_broken_send_is_never_repeated() {
    let dir = tempfile::tempdir().unwrap();
    let net = Script::new(vec![Err("timed out".into())]);
    let e = run(&net, &shot(false), &key(), dir.path(), &Control::default()).unwrap_err();
    assert!(e.contains("not sent again"), "{e}");
    assert_eq!(net.asked.borrow().len(), 1);
}

#[test]
fn a_paid_job_outlives_a_stop_and_a_failed_download() {
    let dir = tempfile::tempdir().unwrap();
    let stop = Control::default();
    stop.stop();
    let e = run(&Script::new(vec![accepted()]), &shot(false), &key(), dir.path(), &stop).unwrap_err();
    assert!(e.contains("without paying again"), "{e}");
    let waiting = pending(dir.path());
    assert_eq!((waiting.len(), waiting[0].id.as_str()), (1, "abc-1"));
    for entry in std::fs::read_dir(dir.path().join(".waiting")).unwrap() {
        assert!(!std::fs::read_to_string(entry.unwrap().path()).unwrap().contains("top-secret"));
    }
    let done = || vec![ok(json!({"status": "COMPLETED"})), ok(json!({"video": {"url": "https://v3.fal.media/x.mp4"}}))];
    let mut answers = done();
    answers.push(Ok((503, vec![])));
    assert!(resume(&Script::new(answers), &waiting[0], &key(), dir.path(), &Control::default()).is_err());
    assert_eq!(pending(dir.path()).len(), 1);
    let mut answers = done();
    answers.push(Ok((200, b"film".to_vec())));
    assert_eq!(resume(&Script::new(answers), &waiting[0], &key(), dir.path(), &Control::default()).unwrap().len(), 1);
    assert!(pending(dir.path()).is_empty());
}

#[test]
fn the_key_only_goes_to_its_own_service() {
    let dir = tempfile::tempdir().unwrap();
    for bad in ["https://queue.fal.run.evil.example/x", "http://queue.fal.run/x", "https://evil.example/x"] {
        let net = Script::new(vec![ok(json!({"request_id": "a", "status_url": bad, "response_url": bad}))]);
        assert!(run(&net, &shot(false), &key(), dir.path(), &Control::default()).unwrap_err().contains("unexpected address"));
        assert_eq!(net.asked.borrow().len(), 1);
    }
    let folder = dir.path().join(".waiting");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("x.json"),
        json!({"provider": "Fal", "id": "a", "name": "n", "status": "https://evil.example", "result": "https://evil.example"}).to_string(),
    )
    .unwrap();
    assert!(pending(dir.path()).is_empty(), "a changed ticket is not followed");
    assert!(!format!("{:?}", key()).contains("top-secret"));
}

#[test]
fn music_comes_in_takes() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::Music { style: "Warm piano and strings".into(), title: "Our Year".into(), seconds: 150 };
    let net = Script::new(vec![
        ok(json!({"code": 200, "data": {"taskId": "t_1"}})),
        ok(json!({"code": 200, "data": {"state": "generating"}})),
        ok(
            json!({"code": 200, "data": {"state": "success", "response": {"data": [{"audio_url": "https://a.example/1.mp3"}, {"audio_url": "https://a.example/2.mp3"}]}}}),
        ),
        Ok((200, b"one".to_vec())),
        Ok((200, b"two".to_vec())),
    ]);
    let files = run(&net, &request, &key(), dir.path(), &Control::default()).unwrap();
    assert_eq!(files, [dir.path().join("Music Our Year take 1.mp3"), dir.path().join("Music Our Year take 2.mp3")]);
    let asked = net.asked.borrow();
    let input = &asked[0].3["input"];
    assert_eq!((&input["instrumental"], &input["duration"], &input["style"]), (&json!(true), &json!(150), &json!("Warm piano and strings")));
    assert_eq!(asked[1].1, "https://api.kie.ai/api/v1/jobs/recordInfo?taskId=t_1");
    // kie.ai says 200 and means 402
    let net = Script::new(vec![ok(json!({"code": 402, "msg": "Insufficient credits"}))]);
    let e = run(&net, &request, &key(), dir.path(), &Control::default()).unwrap_err();
    assert!(e.contains("no credit left") && e.contains("Insufficient credits"), "{e}");
    // a job that failed is not kept waiting
    let net =
        Script::new(vec![ok(json!({"code": 200, "data": {"taskId": "t2"}})), ok(json!({"code": 200, "data": {"state": "fail", "failMsg": "blocked words"}}))]);
    assert!(run(&net, &request, &key(), dir.path(), &Control::default()).unwrap_err().contains("blocked words"));
    assert!(pending(dir.path()).is_empty());
}

#[test]
fn voice_and_sound_arrive_at_once_and_never_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::Voice { text: "Welcome home.".into(), voice: "abc123".into() };
    for expected in ["Voice Welcome home.mp3", "Voice Welcome home 2.mp3"] {
        let net = Script::new(vec![Ok((200, vec![7; 200]))]);
        assert_eq!(run(&net, &request, &key(), dir.path(), &Control::default()).unwrap(), [dir.path().join(expected)]);
        assert_eq!(net.asked.borrow()[0].2.as_deref(), Some("xi-api-key: top-secret"));
    }
    let net = Script::new(vec![Ok((401, json!({"detail": {"message": "Invalid API key"}}).to_string().into_bytes()))]);
    let e = run(&net, &Request::Sound { text: "Rain".into(), seconds: Some(4.0) }, &key(), dir.path(), &Control::default()).unwrap_err();
    assert!(e.contains("did not accept the key") && e.contains("Invalid API key"), "{e}");
    let net = Script::new(vec![ok(json!({"voices": [{"voice_id": "2", "name": "Zed"}, {"voice_id": "1", "name": "amy"}]}))]);
    assert_eq!(voices(&net, &key()).unwrap().iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["amy", "Zed"]);
}

#[test]
fn unusable_requests_are_stopped_before_sending() {
    let dir = tempfile::tempdir().unwrap();
    let none = Script::default();
    for request in [
        Request::Video { prompt: "  ".into(), picture: None, long: false, shape: Shape::Wide },
        Request::Music { style: "Piano".into(), title: String::new(), seconds: 5 },
        Request::Sound { text: "Rain".into(), seconds: Some(31.0) },
        Request::Voice { text: "Hello".into(), voice: "../v1/user".into() },
        Request::Voice { text: "a".repeat(5001), voice: "abc".into() },
    ] {
        assert!(run(&none, &request, &key(), dir.path(), &Control::default()).is_err(), "{request:?}");
    }
    assert_eq!(shot(true).price(), Price::About(0.35));
    assert_eq!(shot(true).provider(), Provider::Fal);
    assert_eq!((Shape::of(1920, 1080), Shape::of(1080, 1920), Shape::of(1000, 1000)), (Shape::Wide, Shape::Upright, Shape::Square));
}

fn clip(seconds: f64) -> Clip {
    Clip { bytes: vec![1, 2, 3], seconds }
}

fn made_by_fal(answer: Value, file: &[u8]) -> Script {
    Script::new(vec![accepted(), ok(json!({"status": "COMPLETED"})), ok(answer), Ok((200, file.to_vec()))])
}

#[test]
fn an_effect_is_asked_for_on_black() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::Overlay { overlay: Overlay::Rain, words: "heavy, from the left.".into(), long: true, shape: Shape::Wide };
    let net = made_by_fal(json!({"video": {"url": "https://v3.fal.media/files/x.mp4"}}), b"film");
    assert_eq!(run(&net, &request, &key(), dir.path(), &Control::default()).unwrap(), [dir.path().join("Effect Rain.mp4")]);
    let asked = net.asked.borrow();
    assert!(asked[0].1.ends_with("/text-to-video"));
    let words = asked[0].3["prompt"].as_str().unwrap();
    assert!(words.starts_with("Fine rain falling, backlit streaks, heavy, from the left. Isolated on a pure solid black background"), "{words}");
    assert_eq!(request.price(), Price::About(0.70));
    let empty = Request::Overlay { overlay: Overlay::Own, words: " ".into(), long: false, shape: Shape::Wide };
    assert_eq!(empty.problem().as_deref(), Some("Describe the effect first."));
}

#[test]
fn sound_is_matched_to_a_clip() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::ClipSound { clip: clip(6.0), words: String::new() };
    let net = made_by_fal(json!({"audio": [{"url": "https://v3.fal.media/files/x.wav"}]}), b"RIFFsound");
    assert_eq!(run(&net, &request, &key(), dir.path(), &Control::default()).unwrap(), [dir.path().join("Matched sound.wav")]);
    let asked = net.asked.borrow();
    assert_eq!(asked[0].1, "https://queue.fal.run/mirelo-ai/sfx2.1/video-to-audio");
    assert_eq!(asked[0].3, json!({"video_url": "data:video/mp4;base64,AQID", "preserve_speech": false, "duration": 6.0, "num_samples": 1}));
    assert_eq!(request.price(), Price::About(0.12));
}

#[test]
fn a_clip_is_changed_and_its_cost_counts_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let request = |seconds, sharpness| Request::ClipChange { clip: clip(seconds), words: "Add falling snow.".into(), sharpness };
    let net = made_by_fal(json!({"video": {"url": "https://v3.fal.media/files/x.mp4"}}), b"film");
    assert_eq!(
        run(&net, &request(5.0, Sharpness::FullHd), &key(), dir.path(), &Control::default()).unwrap(),
        [dir.path().join("Changed Add falling snow.mp4")]
    );
    let asked = net.asked.borrow();
    assert_eq!(asked[0].1, "https://queue.fal.run/kling/v4/video-to-video/edit");
    assert_eq!((&asked[0].3["resolution"], &asked[0].3["keep_audio"]), (&json!("1080p"), &json!(true)));
    assert!(asked[0].3["prompt"].as_str().unwrap().starts_with("Edit @Video1: Add falling snow. Keep everything else"));
    let Price::About(full) = request(5.0, Sharpness::FullHd).price() else { panic!() };
    let Price::About(hd) = request(5.0, Sharpness::Hd).price() else { panic!() };
    assert!((full - 1.41).abs() < 1e-9 && (hd - 0.94).abs() < 1e-9);
    // too short, too long, and a clip that could not be read: nothing is sent
    let none = Script::default();
    for bad in [request(2.0, Sharpness::Hd), request(12.0, Sharpness::Hd), Request::ClipSound { clip: clip(40.0), words: String::new() }] {
        assert!(run(&none, &bad, &key(), dir.path(), &Control::default()).unwrap_err().contains("cut the clip first"));
    }
    let unread = Request::ClipSound { clip: Clip { bytes: Vec::new(), seconds: 5.0 }, words: String::new() };
    assert!(run(&none, &unread, &key(), dir.path(), &Control::default()).unwrap_err().contains("nothing was sent"));
}

#[test]
fn a_spoken_scene_comes_with_the_time_of_every_word() {
    let letters: Vec<String> = "Hi, you.".chars().map(String::from).collect();
    let starts: Vec<f64> = (0..8).map(|i| f64::from(i) / 10.0).collect();
    let ends: Vec<f64> = (1..9).map(|i| f64::from(i) / 10.0).collect();
    let alignment = json!({"characters": letters, "character_start_times_seconds": starts, "character_end_times_seconds": ends});
    let sound = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [7u8; 100]);
    let net = Script::new(vec![
        ok(json!({"audio_base64": sound, "alignment": alignment})),
        ok(json!({"audio_base64": sound, "alignment": null})),
        ok(json!({"audio_base64": ""})),
    ]);
    let say = || crate::speak(&net, &Secret::new("k"), "abc123", "Hi, you.", "Before.", "");
    let speech = say().unwrap();
    assert_eq!(speech.sound, vec![7; 100]);
    let words: Vec<_> = speech.words.iter().map(|w| (w.word.as_str(), w.start, w.end)).collect();
    assert_eq!(words, [("Hi,", 0.0, 0.3), ("you.", 0.4, 0.8)]);
    assert!(say().unwrap().words.is_empty(), "sound without times is still sound");
    assert!(say().is_err());
    assert!(crate::speak(&net, &Secret::new("k"), "../user", "Hi", "", "").is_err(), "nothing is sent to another address");
}
