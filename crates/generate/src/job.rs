//! Sending a request, waiting for it, and saving what comes back.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Clip, KEPT_DAYS, Provider, Request, Secret, Voice};

const FAL: &str = "https://queue.fal.run/";
const FAL_IMAGE: &str = "fal-ai/kling-video/v2.5-turbo/pro/image-to-video";
const FAL_TEXT: &str = "fal-ai/kling-video/v2.5-turbo/pro/text-to-video";
const FAL_SOUND: &str = "mirelo-ai/sfx2.1/video-to-audio";
const FAL_CHANGE: &str = "kling/v4/video-to-video/edit";
const KIE: &str = "https://api.kie.ai/api/v1/jobs/";
const ELEVEN: &str = "https://api.elevenlabs.io/";

const ANSWER: u64 = 4 * 1024 * 1024;
const MEDIA: u64 = 512 * 1024 * 1024;
/// How long to wait for a finished video or song before leaving it for later.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// Failed looks in a row before waiting is given up (the job itself goes on).
const LOST: u32 = 12;

/// The connection to the services; tests put their own in its place.
pub trait Transport {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8], most: u64) -> Result<(u16, Vec<u8>), String>;
    fn get(&self, url: &str, header: Option<(&str, &str)>, most: u64) -> Result<(u16, Vec<u8>), String>;
    /// Time between two looks at a waiting job.
    fn pause(&self) -> Duration {
        Duration::from_secs(5)
    }
}

/// Shared with the interface while a job runs.
#[derive(Debug, Default)]
pub struct Control {
    stop: AtomicBool,
    stage: Mutex<String>,
}

impl Control {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    pub fn stage(&self) -> String {
        self.stage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub fn set(&self, text: &str) {
        text.clone_into(&mut self.stage.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    }
}

/// A job a service has accepted, kept on disk until its files have arrived. It holds no key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub provider: Provider,
    /// The service's own id of the job.
    pub id: String,
    /// The name its files get.
    pub name: String,
    status: String,
    result: String,
}

fn tickets(dir: &Path) -> PathBuf {
    dir.join(".waiting")
}

impl Ticket {
    fn path(&self, dir: &Path) -> PathBuf {
        let safe: String = self.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect();
        tickets(dir).join(format!("{}-{safe}.json", self.provider.id()))
    }
    fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(tickets(dir)).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(self.path(dir), text).map_err(|e| e.to_string())
    }
    fn drop_file(&self, dir: &Path) {
        let _ = std::fs::remove_file(self.path(dir));
    }
}

/// Jobs that were paid for and whose files have not arrived.
pub fn pending(dir: &Path) -> Vec<Ticket> {
    let Ok(entries) = std::fs::read_dir(tickets(dir)) else { return Vec::new() };
    let mut out: Vec<Ticket> = entries
        .flatten()
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        // the key goes to these addresses, so a changed file must not send it elsewhere
        .filter(|t: &Ticket| t.trusted())
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    out
}

impl Ticket {
    fn trusted(&self) -> bool {
        let home = match self.provider {
            Provider::Fal => FAL,
            Provider::Kie => KIE,
            Provider::ElevenLabs => return false,
        };
        self.status.starts_with(home) && self.result.starts_with(home)
    }
}

fn auth(provider: Provider, key: &Secret) -> (&'static str, String) {
    match provider {
        Provider::Fal => ("Authorization", format!("Key {}", key.expose())),
        Provider::Kie => ("Authorization", format!("Bearer {}", key.expose())),
        Provider::ElevenLabs => ("xi-api-key", key.expose().to_owned()),
    }
}

/// A service's refusal in words for the user.
fn refusal(provider: Provider, status: u16, body: &[u8]) -> String {
    let name = provider.label();
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let said = [&v["detail"][0]["msg"], &v["detail"]["message"], &v["detail"], &v["msg"], &v["message"], &v["error"]]
        .into_iter()
        .find_map(Value::as_str)
        .map(|s| s.chars().filter(|c| !c.is_control()).take(300).collect::<String>())
        .filter(|s| !s.trim().is_empty());
    let plain = match status {
        401 | 403 => format!("{name} did not accept the key. Check it under Keys, and that it may be used for this."),
        402 => format!("The {name} account has no credit left. Add credit there, then try again."),
        429 => format!("{name} is busy or your account's limit is reached. Wait a minute, then try again."),
        500.. => format!("{name} has a problem at the moment. Try again later."),
        _ => format!("{name} did not accept the request."),
    };
    match said {
        Some(s) => format!("{plain} It said: {s}"),
        None => plain,
    }
}

fn parse(provider: Provider, (status, body): (u16, Vec<u8>)) -> Result<Value, String> {
    if !(200..300).contains(&status) {
        return Err(refusal(provider, status, &body));
    }
    let v: Value = serde_json::from_slice(&body).map_err(|_| format!("{} sent an answer that could not be read.", provider.label()))?;
    // kie.ai answers 200 and puts the real status in the body
    if provider == Provider::Kie
        && let Some(code) = v["code"].as_u64().filter(|c| *c != 200)
    {
        return Err(refusal(provider, u16::try_from(code).unwrap_or(500), &body));
    }
    Ok(v)
}

/// The submit failed on the way: whether it arrived is unknown, so it is not sent again.
fn unsure(provider: Provider, error: &str) -> String {
    format!(
        "The connection to {} failed ({error}). It was not sent again, because it may have arrived: check your account there before you repeat it.",
        provider.label()
    )
}

fn fal_body(request: &Request) -> Option<(&'static str, Value)> {
    let data = |mime: &str, bytes: &[u8]| json!(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)));
    let film = |clip: &Clip| (!clip.bytes.is_empty()).then(|| data("video/mp4", &clip.bytes));
    let (prompt, picture, long, shape) = match request {
        Request::Video { prompt, picture, long, shape } => (prompt.trim().to_owned(), picture.as_ref(), long, shape),
        Request::Overlay { overlay, words, long, shape } => (overlay.prompt(words), None, long, shape),
        Request::ClipSound { clip, words } => {
            // one take, effects only: the clip's own sound stays on its own track
            let mut body = json!({"video_url": film(clip)?, "preserve_speech": false, "duration": clip.seconds, "num_samples": 1});
            if !words.trim().is_empty() {
                body["text_prompt"] = json!(words.trim());
            }
            return Some((FAL_SOUND, body));
        }
        Request::ClipChange { clip, words, sharpness } => {
            let prompt = format!("Edit @Video1: {}. Keep everything else, the camera movement and the timing as they are.", words.trim().trim_end_matches('.'));
            return Some((FAL_CHANGE, json!({"prompt": prompt, "video_url": film(clip)?, "resolution": sharpness.id(), "keep_audio": true})));
        }
        _ => return None,
    };
    let mut body = json!({"prompt": prompt, "duration": if *long { "10" } else { "5" }});
    Some(match picture {
        Some(p) => {
            body["image_url"] = data(p.mime, &p.bytes);
            (FAL_IMAGE, body)
        }
        None => {
            body["aspect_ratio"] = json!(shape.ratio());
            (FAL_TEXT, body)
        }
    })
}

/// Make what `request` asks for and save it in `dir`. Returns the new files.
pub fn run(net: &dyn Transport, request: &Request, key: &Secret, dir: &Path, control: &Control) -> Result<Vec<PathBuf>, String> {
    if let Some(problem) = request.problem() {
        return Err(problem);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("The folder for generated files could not be made: {e}"))?;
    let provider = request.provider();
    let (header, value) = auth(provider, key);
    let keep = json!({"expiration_duration_seconds": KEPT_DAYS * 24 * 3600}).to_string();
    let headers = [(header, value.as_str()), ("X-Fal-Object-Lifecycle-Preference", keep.as_str())];
    let headers = if provider == Provider::Fal { &headers[..] } else { &headers[..1] };
    let post = |url: &str, body: &Value| {
        control.set("Sending");
        net.post(url, headers, body.to_string().as_bytes(), if provider == Provider::ElevenLabs { MEDIA } else { ANSWER }).map_err(|e| unsure(provider, &e))
    };
    let name = request.file_stem();
    let ticket = match request {
        Request::Voice { text, voice } => {
            let sound = post(
                &format!("{ELEVEN}v1/text-to-speech/{voice}?output_format=mp3_44100_128"),
                &json!({"text": text.trim(), "model_id": "eleven_multilingual_v2"}),
            )?;
            return audio(provider, sound, dir, &name);
        }
        Request::Sound { text, seconds } => {
            let mut body = json!({"text": text.trim()});
            if let Some(s) = seconds {
                body["duration_seconds"] = json!(s);
            }
            return audio(provider, post(&format!("{ELEVEN}v1/sound-generation?output_format=mp3_44100_128"), &body)?, dir, &name);
        }
        Request::Video { .. } | Request::Overlay { .. } | Request::ClipSound { .. } | Request::ClipChange { .. } => {
            let (model, body) = fal_body(request).ok_or("The clip could not be read, so nothing was sent.")?;
            let v = parse(provider, post(&format!("{FAL}{model}"), &body)?)?;
            let field = |k: &str| {
                v[k].as_str().map(str::to_owned).ok_or_else(|| "fal accepted the request but gave no way to follow it. Look in your fal account.".to_owned())
            };
            Ticket { provider, id: field("request_id")?, name, status: field("status_url")?, result: field("response_url")? }
        }
        Request::Music { style, title, seconds } => {
            let title = if title.trim().is_empty() { "Backing track" } else { title.trim() };
            let body = json!({"model": "ai-music-api/generate", "input": {
                "custom_mode": true, "instrumental": true, "model": "V6", "title": title, "style": style.trim(), "duration": seconds,
            }});
            let v = parse(provider, post(&format!("{KIE}createTask"), &body)?)?;
            let id = v["data"]["taskId"].as_str().ok_or("kie.ai accepted the request but gave no task number. Look in your kie.ai account.")?.to_owned();
            if !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
                return Err("kie.ai gave a task number that could not be read. Look in your kie.ai account.".into());
            }
            let look = format!("{KIE}recordInfo?taskId={id}");
            Ticket { provider, id, name, status: look.clone(), result: look }
        }
    };
    if !ticket.trusted() {
        return Err(format!("{} answered with an unexpected address, so the key was not sent there.", provider.label()));
    }
    // being unable to write the ticket is no reason to drop a job that is already paid for
    let _ = ticket.save(dir);
    resume(net, &ticket, key, dir, control)
}

fn audio(provider: Provider, (status, bytes): (u16, Vec<u8>), dir: &Path, name: &str) -> Result<Vec<PathBuf>, String> {
    if !(200..300).contains(&status) {
        return Err(refusal(provider, status, &bytes));
    }
    if bytes.len() < 64 || bytes.first() == Some(&b'{') {
        return Err(format!("{} sent no sound.", provider.label()));
    }
    Ok(vec![save(dir, name, "mp3", &bytes)?])
}

enum Look {
    Waiting(&'static str),
    Ready(Vec<String>),
    Failed(String),
}

fn failed(provider: Provider, why: Option<&str>) -> Look {
    let why: String = why.unwrap_or("no reason given").chars().filter(|c| !c.is_control()).take(300).collect();
    Look::Failed(format!("{} could not make it: {why}", provider.label()))
}

fn look(net: &dyn Transport, ticket: &Ticket, header: (&str, &str)) -> Result<Look, String> {
    let provider = ticket.provider;
    let get = |url: &str| net.get(url, Some(header), ANSWER).and_then(|a| parse(provider, a));
    let v = get(&ticket.status)?;
    Ok(match provider {
        Provider::Fal => match v["status"].as_str() {
            Some("COMPLETED") => {
                if let Some(e) = v["error"].as_str() {
                    return Ok(failed(provider, Some(e)));
                }
                match net.get(&ticket.result, Some(header), ANSWER)? {
                    // a finished job whose result is a refusal will not change by waiting
                    (status @ 400..=499, body) if status != 429 && status != 401 => Look::Failed(refusal(provider, status, &body)),
                    answer => {
                        let v = parse(provider, answer)?;
                        // a film, or a list of sounds
                        let sounds = v["audio"].as_array().into_iter().flatten().filter_map(|a| a["url"].as_str());
                        let urls: Vec<String> = v["video"]["url"].as_str().into_iter().chain(sounds).map(str::to_owned).collect();
                        if urls.is_empty() { failed(provider, Some("the answer holds no file")) } else { Look::Ready(urls) }
                    }
                }
            }
            Some("IN_QUEUE") => Look::Waiting("In the queue"),
            _ => Look::Waiting("Being made"),
        },
        _ => {
            let data = &v["data"];
            match data["state"].as_str() {
                Some("success") => {
                    let inner: Value = data["resultJson"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
                    let urls: Vec<String> = [&data["response"]["data"], &inner["data"]]
                        .into_iter()
                        .filter_map(Value::as_array)
                        .map(|a| a.iter().filter_map(|t| t["audio_url"].as_str()).filter(|u| !u.is_empty()).map(str::to_owned).collect::<Vec<_>>())
                        .find(|a| !a.is_empty())
                        .unwrap_or_default();
                    if urls.is_empty() { failed(provider, Some("the answer holds no music")) } else { Look::Ready(urls) }
                }
                Some("fail") => failed(provider, data["failMsg"].as_str()),
                Some("waiting" | "queuing") => Look::Waiting("In the queue"),
                _ => Look::Waiting("Being made"),
            }
        }
    })
}

/// Wait for an accepted job and save its files. The ticket goes once they are safe on disk, or
/// when the service says the job failed.
pub fn resume(net: &dyn Transport, ticket: &Ticket, key: &Secret, dir: &Path, control: &Control) -> Result<Vec<PathBuf>, String> {
    if !ticket.trusted() {
        return Err("This waiting job cannot be read.".into());
    }
    let (header, value) = auth(ticket.provider, key);
    let later = "It is kept under Waiting, so you can fetch it later without paying again.";
    let (mut waited, mut lost) = (Duration::ZERO, 0u32);
    let urls = loop {
        if control.stopped() {
            return Err(format!("Stopped waiting. {} may still finish and charge for it. {later}", ticket.provider.label()));
        }
        match look(net, ticket, (header, &value)) {
            Ok(Look::Ready(urls)) => break urls,
            Ok(Look::Failed(why)) => {
                ticket.drop_file(dir);
                return Err(why);
            }
            Ok(Look::Waiting(stage)) => {
                lost = 0;
                control.set(stage);
            }
            Err(why) => {
                lost += 1;
                if lost >= LOST {
                    return Err(format!("{why} {later}"));
                }
            }
        }
        if waited >= PATIENCE {
            return Err(format!("{} is taking longer than usual. {later}", ticket.provider.label()));
        }
        // short naps, so Stop is felt at once
        let pause = net.pause();
        let mut slept = Duration::ZERO;
        while slept < pause && !control.stopped() {
            let nap = Duration::from_millis(200).min(pause - slept);
            std::thread::sleep(nap);
            slept += nap;
        }
        waited += pause.max(Duration::from_millis(1));
    };
    control.set("Downloading");
    let mut files = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        if !url.starts_with("https://") {
            return Err(format!("The finished file has an unsafe address. {later}"));
        }
        // the file's address needs no key, so none is sent
        let bytes = match net.get(url, None, MEDIA) {
            Ok((200..=299, bytes)) if !bytes.is_empty() => bytes,
            Ok((status, _)) => return Err(format!("The finished file could not be downloaded ({status}). {later}")),
            Err(e) => return Err(format!("The finished file could not be downloaded ({e}). {later}")),
        };
        let name = if urls.len() > 1 { format!("{} take {}", ticket.name, i + 1) } else { ticket.name.clone() };
        files.push(save(dir, &name, extension(ticket.provider, &bytes), &bytes)?);
    }
    ticket.drop_file(dir);
    Ok(files)
}

/// The kind of file, by what it holds: fal sends films and wave sounds.
fn extension(provider: Provider, bytes: &[u8]) -> &'static str {
    match provider {
        _ if bytes.starts_with(b"RIFF") => "wav",
        Provider::Fal => "mp4",
        _ => "mp3",
    }
}

/// Writes a new file, never over an earlier one.
fn save(dir: &Path, name: &str, extension: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write as _;
    for n in 1..10_000 {
        let path = dir.join(if n == 1 { format!("{name}.{extension}") } else { format!("{name} {n}.{extension}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return match file.write_all(bytes).and_then(|()| file.sync_all()) {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(format!("The file could not be saved: {e}"))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("The file could not be saved: {e}")),
        }
    }
    Err("The file could not be saved: too many files have this name.".into())
}

/// A voice saying some words, with when each word is said.
#[derive(Clone, Debug, PartialEq)]
pub struct Speech {
    /// An MP3 file.
    pub sound: Vec<u8>,
    pub words: Vec<Spoken>,
}

/// A word as it was written, and its start and end in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub word: String,
    pub start: f64,
    pub end: f64,
}

/// Say `text` with a voice of the user's account and learn when each word is said. `before` and
/// `after` are what is said around it, which are not spoken but keep the tone. Uses credits.
pub fn speak(net: &dyn Transport, key: &Secret, voice: &str, text: &str, before: &str, after: &str) -> Result<Speech, String> {
    let provider = Provider::ElevenLabs;
    if let Some(problem) = (Request::Voice { text: text.to_owned(), voice: voice.to_owned() }).problem() {
        return Err(problem);
    }
    let mut body = json!({"text": text.trim(), "model_id": "eleven_multilingual_v2"});
    for (name, around) in [("previous_text", before), ("next_text", after)] {
        if !around.trim().is_empty() {
            body[name] = json!(around.trim());
        }
    }
    let (header, value) = auth(provider, key);
    let url = format!("{ELEVEN}v1/text-to-speech/{voice}/with-timestamps?output_format=mp3_44100_128");
    let answer = net.post(&url, &[(header, value.as_str())], body.to_string().as_bytes(), MEDIA).map_err(|e| unsure(provider, &e))?;
    let v = parse(provider, answer)?;
    let sound = v["audio_base64"].as_str().and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok()).filter(|b| b.len() >= 64);
    let sound = sound.ok_or("ElevenLabs sent no sound.")?;
    Ok(Speech { sound, words: words_of(&v["alignment"]) })
}

/// Words from the times of single letters. Empty when the answer holds none that can be read.
fn words_of(letters: &Value) -> Vec<Spoken> {
    let list = |name: &str| letters[name].as_array().map(Vec::as_slice).unwrap_or_default();
    let times = list("character_start_times_seconds").iter().zip(list("character_end_times_seconds"));
    let mut words: Vec<Spoken> = Vec::new();
    let mut open = false;
    for (letter, (start, end)) in list("characters").iter().zip(times) {
        let (Some(letter), Some(start), Some(end)) = (letter.as_str(), start.as_f64(), end.as_f64()) else { return Vec::new() };
        if letter.trim().is_empty() {
            open = false;
            continue;
        }
        match words.last_mut().filter(|_| open) {
            Some(w) => {
                w.word.push_str(letter);
                w.end = end;
            }
            None => words.push(Spoken { word: letter.to_owned(), start, end }),
        }
        open = true;
    }
    words
}

/// The voices of the user's ElevenLabs account. Costs nothing.
pub fn voices(net: &dyn Transport, key: &Secret) -> Result<Vec<Voice>, String> {
    let provider = Provider::ElevenLabs;
    let (header, value) = auth(provider, key);
    let v = parse(provider, net.get(&format!("{ELEVEN}v2/voices?page_size=100"), Some((header, &value)), ANSWER)?)?;
    let list = v["voices"].as_array().ok_or("ElevenLabs sent no list of voices.")?;
    let mut out: Vec<Voice> =
        list.iter().filter_map(|x| Some(Voice { id: x["voice_id"].as_str()?.to_owned(), name: x["name"].as_str()?.to_owned() })).collect();
    out.sort_by_key(|v| v.name.to_lowercase());
    Ok(out)
}
