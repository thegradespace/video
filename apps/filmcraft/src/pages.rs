//! Draws an explainer's scenes with the system's own web engine (Gradespace Video, macOS).

use filmcraft_platform::web_film::{self, WebFilm};
use filmcraft_ui_egui::panels::explainer::maker::{Drawing, Drawn, Order, Pages, Seen};

pub struct WebPages;

struct Film(WebFilm);

impl Pages for WebPages {
    fn draw(&self, order: Order) -> Result<Box<dyn Drawing>, String> {
        let Order { html, width, height, frames, rate, path, anyway } = order;
        let film = WebFilm::new(web_film::Order { html, width, height, frames, rate, path, anyway })?;
        Ok(Box::new(Film(film)))
    }
}

impl Drawing for Film {
    fn poll(&mut self) -> Option<Result<Drawn, String>> {
        self.0.poll().map(|outcome| {
            outcome.map(|drawn| match drawn {
                web_film::Drawn::Film(path, faults) => {
                    if !faults.is_empty() {
                        log::info!("explainer: drawn although {faults:?}");
                    }
                    Drawn::Film(path)
                }
                web_film::Drawn::Faults(faults) => Drawn::Faults(faults),
            })
        })
    }

    fn part(&self) -> f32 {
        self.0.part()
    }

    fn seen(&self) -> Option<Seen> {
        self.0.small().map(|s| Seen { at: s.at, width: s.width, height: s.height, rgba: s.rgba })
    }
}
