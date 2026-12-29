//! The speech model that writes down what is said, on this computer.

use std::sync::Arc;

use filmcraft_speech::models::{self, ModelInfo};
use filmcraft_speech::{SpeechError, Transcriber};

use super::other;
use crate::Result;

pub enum Ears {
    Ready(Arc<dyn Transcriber>),
    /// The model has to be downloaded first, which the user is asked about.
    Download(&'static ModelInfo),
    /// Why speech cannot be written down.
    None(String),
}

/// The speech model to use. Checking the model's files takes a moment: not for the UI thread.
pub fn ears() -> Ears {
    if !filmcraft_speech::available() {
        return Ears::None("this version of the app cannot write down speech".into());
    }
    let Some(dir) = crate::transcript::models_dir() else { return Ears::None("there is no folder for the speech model".into()) };
    match (filmcraft_speech::load(&dir, models::DEFAULT_MODEL), models::find(models::DEFAULT_MODEL)) {
        (Ok(ears), _) => Ears::Ready(ears),
        (Err(SpeechError::NotInstalled(_)), Some(model)) if cfg!(feature = "speech-download") => Ears::Download(model),
        (Err(e), _) => Ears::None(e.to_string()),
    }
}

/// Download the speech model. `watch` is told the part done and answers whether to go on.
pub fn download_ears(watch: &mut dyn FnMut(f64) -> bool) -> Result<()> {
    #[cfg(feature = "speech-download")]
    {
        let model = models::find(models::DEFAULT_MODEL).ok_or_else(|| other("there is no speech model to download"))?;
        let dir = crate::transcript::models_dir().ok_or_else(|| other("there is no folder for the speech model"))?;
        models::download(&dir, model, &mut |done, total, _| watch(done as f64 / total.max(1) as f64)).map_err(|e| other(e.to_string()))
    }
    #[cfg(not(feature = "speech-download"))]
    {
        let _ = watch;
        Err(other("this version of the app cannot download the speech model"))
    }
}
