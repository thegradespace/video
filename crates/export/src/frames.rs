//! A film from finished pictures, one after the other, for pictures that come from somewhere else
//! than a sequence (an explainer's scenes and website recordings).

use std::path::{Path, PathBuf};

use filmcraft_isobmff::{Brand, Mp4Writer, TrackConfig, WriteSample, WriterOptions};

use crate::job::make_venc;
use crate::output::Out;
use crate::{Arc, EncodedPacket, EncoderFrame, ExportError, ExportSettings, Format, FrameRate, HardwareEncoding, Result, VideoEncoder};

/// Writes H.264 in MP4 without sound. A film that is dropped before [`FilmWriter::finish`] leaves no
/// file behind.
pub struct FilmWriter {
    settings: ExportSettings,
    path: PathBuf,
    size: (u32, u32),
    encoder: Box<dyn VideoEncoder>,
    out: Option<(Mp4Writer<Out>, usize)>,
    frames: u64,
    finished: bool,
}

impl std::fmt::Debug for FilmWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FilmWriter({}x{}, {} frames)", self.size.0, self.size.1, self.frames)
    }
}

fn io(e: impl std::fmt::Display) -> ExportError {
    ExportError::Io(e.to_string())
}

impl FilmWriter {
    /// Start a film at `path`, where there must be no file yet. Width and height are even.
    pub fn new(path: &Path, width: u32, height: u32, rate: FrameRate) -> Result<Self> {
        if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) || rate.num == 0 || rate.den == 0 {
            return Err(ExportError::Unsupported(format!("a film of {width} by {height}")));
        }
        // drawn lines and small letters need more than a filmed scene
        let kbps = (32_000.0 * f64::from(width) * f64::from(height) / (1920.0 * 1080.0)).clamp(4_000.0, 120_000.0) as u32;
        let mut settings = ExportSettings {
            format: Format::H264,
            path: path.to_string_lossy().into_owned(),
            include_audio: false,
            bitrate_kbps: kbps,
            hardware_encoding: HardwareEncoding::Auto,
            ..Default::default()
        };
        let whole = settings.resolve(width, height, rate, 48_000);
        settings.max_bitrate_kbps = Some(whole.max_kbps);
        settings.keyframe_distance = Some(whole.keyint);
        settings.adaptive_bitrate = None;
        let (encoder, _) = make_venc(&settings, width, height, rate)?;
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(path).map_err(io)?;
        settings.output_file = Some(Arc::new(file));
        Ok(Self { settings, path: path.to_owned(), size: (width, height), encoder, out: None, frames: 0, finished: false })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Add the next picture: rows from the top, four bytes a pixel, the fourth unused.
    pub fn push(&mut self, rgba: &[u8]) -> Result<()> {
        let (width, height) = self.size;
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(ExportError::Encode("a picture has the wrong size".into()));
        }
        let packets = self.encoder.encode(&EncoderFrame { width, height, rgba, hdr: None, index: self.frames })?;
        self.frames += 1;
        self.write(&packets)
    }

    fn write(&mut self, packets: &[EncodedPacket]) -> Result<()> {
        if packets.is_empty() {
            return Ok(());
        }
        if self.out.is_none() {
            let mut mux = Mp4Writer::new(Out::create(&self.settings)?, WriterOptions::new(Brand::Mp4)).map_err(io)?;
            // the encoder knows its own description only once it has encoded something
            let mut track = TrackConfig::new(self.encoder.sample_entry(), self.encoder.timescale());
            track.media_start = self.encoder.media_start();
            let track = mux.add_track(track).map_err(io)?;
            self.out = Some((mux, track));
        }
        let Some((mux, track)) = self.out.as_mut() else { return Ok(()) };
        for p in packets {
            mux.write_sample(*track, WriteSample { data: &p.data, duration: p.duration, composition_offset: p.composition_offset, is_sync: p.key })
                .map_err(io)?;
        }
        Ok(())
    }

    /// Close the film. Returns where it is.
    pub fn finish(mut self) -> Result<PathBuf> {
        let rest = self.encoder.flush()?;
        self.write(&rest)?;
        let (mux, _) = self.out.take().ok_or_else(|| ExportError::Encode("the film has no pictures".into()))?;
        mux.finish_faststart().map_err(io)?.finish(&self.settings)?;
        self.finished = true;
        Ok(self.path.clone())
    }
}

impl Drop for FilmWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tick;

    fn picture(r: u8, g: u8) -> Vec<u8> {
        [r, g, 40, 255].repeat(320 * 180)
    }

    #[test]
    fn every_picture_is_in_the_film_in_order_and_an_unfinished_film_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.mp4");
        let rate = FrameRate { num: 30, den: 1 };
        let mut film = FilmWriter::new(&path, 320, 180, rate).unwrap();
        for i in 0..45u8 {
            film.push(&picture(if i < 20 { 220 } else { 20 }, 60)).unwrap();
        }
        assert!(film.push(&[0; 8]).is_err(), "a picture of another size is refused");
        assert!(FilmWriter::new(&path, 320, 180, rate).is_err(), "an existing file is kept");
        assert_eq!(film.finish().unwrap(), path);

        let source = filmcraft_codecs::open_bytes("scene.mp4", std::fs::read(&path).unwrap().into()).unwrap();
        assert!((source.info().duration.seconds() - 1.5).abs() < 0.001, "{:?}", source.info().duration);
        let red = |frame: i64| {
            let t = Tick(rate.tick_of(frame).0 + 1);
            let f = source.video_frame(filmcraft_media::FrameRequest::full(t)).unwrap();
            f.to_rgba8()[0]
        };
        assert!(red(0) > 180 && red(19) > 180, "{} {}", red(0), red(19));
        assert!(red(20) < 60 && red(44) < 60, "{} {}", red(20), red(44));

        let other = dir.path().join("stopped.mp4");
        let mut film = FilmWriter::new(&other, 320, 180, rate).unwrap();
        film.push(&picture(0, 0)).unwrap();
        drop(film);
        assert!(!other.exists());
        assert!(FilmWriter::new(&dir.path().join("odd.mp4"), 321, 180, rate).is_err());
    }
}
