//! Gradespace Video: putting a finished explainer in the project.
//!
//! An explainer is a film of its own, so it gets a sequence of its own: the scenes on one video
//! track, the voice on one audio track, the music on the next, and its words as captions. The open
//! sequence is not touched, and one Undo takes all of it out again.

use std::path::{Path, PathBuf};

use filmcraft_project::{ItemId, TrackId};
use filmcraft_time::{FrameRate, Tick};
use serde_json::json;

use crate::{EngineError, Result, Session};

/// A caption within a scene: from, to (seconds in the scene) and its words.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub from: f64,
    pub to: f64,
    pub text: String,
}

/// One finished scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub film: PathBuf,
    /// How many frames of `film` are used.
    pub frames: i64,
    /// The voice, and the second in the scene it starts.
    pub voice: Option<(PathBuf, f64)>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Explainer {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub parts: Vec<Part>,
    /// The music, and how much louder or quieter it is.
    pub music: Option<(PathBuf, f64)>,
}

/// The storyboard kept in the project.
pub fn story(s: &Session) -> Option<filmcraft_assistant::explainer::Story> {
    serde_json::from_str(&s.project.storyboard).ok()
}

fn other(text: &str) -> EngineError {
    EngineError::Other(text.into())
}

fn import(s: &mut Session, path: &Path) -> Result<ItemId> {
    let r = s.execute("file.import", json!({"paths": [path.to_string_lossy()], "imageSequence": false}))?;
    r["items"][0].as_u64().map(ItemId).ok_or_else(|| EngineError::Other(format!("{} could not be imported", path.display())))
}

/// `title`, numbered when a sequence has that name: a film made again stands beside the one before.
fn free_name(s: &Session, title: &str) -> String {
    let taken = |name: &str| s.project.sequences().any(|q| q.name == name);
    if !taken(title) {
        return title.to_owned();
    }
    (2..).map(|n| format!("{title} ({n})")).find(|name| !taken(name)).unwrap_or_default()
}

/// Make the sequence and open it. Returns it.
pub fn land(s: &mut Session, made: &Explainer) -> Result<ItemId> {
    if made.parts.is_empty() {
        return Err(other("the explainer has no scenes"));
    }
    s.edit_group("Add Explainer", |s| {
        let films: Vec<ItemId> = made.parts.iter().map(|p| import(s, &p.film)).collect::<Result<_>>()?;
        let voices: Vec<Option<ItemId>> = made.parts.iter().map(|p| p.voice.as_ref().map(|(v, _)| import(s, v)).transpose()).collect::<Result<_>>()?;
        let music = made.music.as_ref().map(|(m, db)| import(s, m).map(|m| (m, *db))).transpose()?;

        let fps = made.rate.num as f64 / made.rate.den.max(1) as f64;
        let title = free_name(s, if made.title.trim().is_empty() { "Explainer" } else { made.title.trim() });
        let size = json!({"name": title, "width": made.width, "height": made.height, "fps": fps, "video": 1, "audio": if music.is_some() { 2 } else { 1 }});
        let sequence = s.execute("file.newSequence", size)?["sequence"].as_u64().map(ItemId).ok_or_else(|| other("the sequence could not be made"))?;
        let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
        let sound: Vec<TrackId> = q.audio_tracks.iter().map(|t| t.id).collect();
        let picture = q.video_tracks.first().map(|t| t.id).ok_or_else(|| other("the sequence has no video track"))?;
        let rate = s.sequence_rate();

        let mut frame = 0;
        let mut lines = Vec::new();
        for ((part, film), voice) in made.parts.iter().zip(films).zip(voices) {
            let start = rate.tick_of(frame);
            let length = rate.tick_of(frame + part.frames) - start;
            s.execute("timeline.place", json!({"item": film.0, "track": picture.0, "audio": false, "time": start.0, "duration": length.0}))?;
            if let (Some(voice), Some((_, after)), Some(track)) = (voice, &part.voice, sound.first()) {
                let at = start + Tick::from_seconds_f64(*after);
                s.execute("timeline.place", json!({"item": voice.0, "audioTrack": track.0, "video": false, "time": at.0}))?;
            }
            lines.extend(part.lines.iter().map(|l| (start.seconds() + l.from, l.to - l.from, l.text.clone())));
            frame += part.frames;
        }
        if let (Some((music, db)), Some(track)) = (music, sound.get(1)) {
            let full = s.project.item(music).map_or(Tick::ZERO, |m| crate::commands::full_duration(s, m));
            let length = full.min(rate.tick_of(frame));
            let placed = s.execute("timeline.place", json!({"item": music.0, "audioTrack": track.0, "video": false, "time": 0, "duration": length.0}))?;
            s.execute("clip.audioGain", json!({"clips": placed["clips"], "mode": "set", "db": db}))?;
        }
        for (from, seconds, text) in lines.into_iter().filter(|l| !l.2.trim().is_empty()) {
            s.execute("captions.add", json!({"text": text, "seconds": from, "durationSeconds": seconds}))?;
        }
        s.set_playhead(Tick::ZERO);
        Ok(sequence)
    })
}

#[cfg(test)]
#[path = "explainer_tests.rs"]
mod tests;
