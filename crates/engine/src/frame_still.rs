//! Gradespace Video: the Program monitor's frame as a JPEG in memory, for a request that turns a
//! picture into a moving shot.

use crate::{EngineError, Result, Session};

/// The frame at the playhead, without captions, at most `longest` pixels on its longer side.
/// Reports what is wrong instead of returning an empty picture.
pub fn program_jpeg(s: &Session, longest: u32) -> Result<Vec<u8>> {
    let q = s.active_sequence().ok_or(EngineError::NoSequence)?;
    let playhead = s.playhead();
    if !q.video_tracks.iter().any(|t| t.enabled && t.item_at(playhead).is_some_and(|i| i.enabled)) {
        return Err(EngineError::Other("there is no picture at the playhead".into()));
    }
    let seq = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
    let side = q.settings.width.max(q.settings.height).max(1);
    let scale = (longest as f32 / side as f32).min(1.0);
    let provider = s.media.full_res_provider(s.project.clone(), s.services.clone());
    let _ = filmcraft_media::pending::take();
    let options = filmcraft_render::RenderOptions { scale, captions: false, ..Default::default() };
    let image = filmcraft_render::render_sequence(&s.project, seq, playhead, options, &provider);
    if filmcraft_media::pending::take() {
        return Err(EngineError::Other("the frame is still loading; try again in a moment".into()));
    }
    filmcraft_export::still::encode(&image, filmcraft_export::still::StillFormat::Jpeg, 8).map_err(|e| EngineError::Other(e.to_string()))
}
