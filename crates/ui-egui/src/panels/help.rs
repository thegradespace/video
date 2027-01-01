//! Help ▸ Help and Privacy: where to get help, what stays on this computer and what goes online,
//! the licences of the open source work inside, and what changed in this version. The same words
//! as the page of that name in the other Gradespace apps.
//!
//! Automation ids: `help.email`, `help.shortcuts`, `help.licences`, `help.credits`,
//! `help.changes`, `help.close`.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

use super::file_dialogs::{button, modal_frame};
use crate::theme::Tokens;
use crate::{Dialog, FilmcraftApp, brand, links};

const ONLINE: [&str; 5] = [
    "Your projects and media stay on this computer. There is no account and no tracking.",
    "These are the only things that go online, and only when you use them:",
    "•  Generate sends your request, and the pictures, clips or sound you choose for it, to fal, kie.ai or ElevenLabs through your own account. Your keys are kept in this computer's keychain.",
    "•  The first transcription or spoken voice downloads its model from Hugging Face or GitHub. Your media isn't sent.",
    "•  Links you press open in your browser.",
];
const KEPT: &str = "Work you haven't saved is copied to a private folder on this computer, so a crash doesn't lose it. Auto Save also keeps earlier versions beside your project.";

/// Draws the page; whether it stays open.
pub fn show(app: &mut FilmcraftApp, ctx: &egui::Context) -> bool {
    let t = app.tokens;
    let mut open = true;
    let r = egui::Modal::new(egui::Id::unique("help-modal")).frame(modal_frame(&t)).show(ctx, |ui| {
        ui.set_width(620.0_f32.min(ctx.content_rect().width() - 40.0));
        Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 20 }).show(ui, |ui| {
            ui.label(RichText::new("Help and privacy").size(18.0).strong().color(t.text));
            ui.add_space(4.0);
            let made_by = format!("{} {}. Early access. Made by {}.", brand::PRODUCT, crate::os_window::display_version(), brand::COMPANY);
            line(ui, &t, &made_by);
            ui.add_space(10.0);
            let height = (ctx.content_rect().height() - 220.0).max(160.0);
            egui::ScrollArea::vertical().max_height(height).show(ui, |ui| cards(app, ui, &t));
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(app, ui, "help.close", tl!("Close"), true) {
                    open = false;
                }
            });
        });
    });
    open && (app.dialog == Some(Dialog::Help)) && !(r.should_close() || crate::framework::escape_pressed(ctx))
}

fn cards(app: &mut FilmcraftApp, ui: &mut Ui, t: &Tokens) {
    let ctx = ui.ctx().clone();
    card(ui, t, "Get help", |ui| {
        line(ui, t, &format!("Write to {}. Say what you were doing and what you saw.", brand::SUPPORT_EMAIL));
        ui.horizontal_wrapped(|ui| {
            if button(app, ui, "help.email", "Email support", false) {
                links::open(app, &ctx, &format!("mailto:{}", brand::SUPPORT_EMAIL));
            }
            if button(app, ui, "help.shortcuts", "Keyboard shortcuts", false) {
                app.dialog = Some(Dialog::Shortcuts);
            }
        });
    });
    card(ui, t, "Support Gradespace", |ui| {
        line(ui, t, crate::support::WORDS);
        ui.horizontal_wrapped(|ui| {
            if button(app, ui, "help.star", "Star on GitHub", false) {
                links::open(app, &ctx, brand::SOURCE_URL);
            }
            if button(app, ui, "help.tip", "Leave a tip", false) {
                links::open(app, &ctx, crate::support::TIP_URL);
            }
        });
    });
    card(ui, t, "Privacy", |ui| {
        for text in ONLINE {
            line(ui, t, text);
        }
        line(ui, t, KEPT);
    });
    card(ui, t, "Licences", |ui| {
        line(ui, t, brand::ORIGIN);
        line(ui, t, "It is built on open source work by many people. Their licences are inside this app in full.");
        ui.horizontal_wrapped(|ui| {
            if let Some(folder) = licences_folder()
                && button(app, ui, "help.licences", "Show the licences", false)
                && let Some(open_path) = app.hooks.open_path.as_mut()
                && let Err(e) = open_path(&folder.to_string_lossy(), false)
            {
                app.ui.status = e;
            }
            if button(app, ui, "help.credits", "About and credits", false) {
                app.dialog = Some(Dialog::About);
            }
        });
    });
    card(ui, t, "What's new", |ui| {
        line(ui, t, "The changes in each version are listed on our releases page.");
        if button(app, ui, "help.changes", "See what changed", false) {
            links::open(app, &ctx, brand::RELEASES_URL);
        }
    });
}

fn line(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(t.text)).wrap());
}

fn card(ui: &mut Ui, t: &Tokens, title: &str, body: impl FnOnce(&mut Ui)) {
    Frame::new().fill(t.control_surface).stroke(Stroke::new(1.0, t.separator)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(14)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;
            ui.label(RichText::new(title).font(Tokens::semibold(14.0)).color(t.text));
            body(ui);
        },
    );
    ui.add_space(10.0);
}

/// The `Licences` folder packed inside the app (`scripts/gs-licences.py`), when this is a packed
/// copy: `Contents/Resources/Licences` in a Mac app, `Licences` beside the program elsewhere.
#[cfg(not(target_arch = "wasm32"))]
fn licences_folder() -> Option<std::path::PathBuf> {
    static FOLDER: std::sync::LazyLock<Option<std::path::PathBuf>> = std::sync::LazyLock::new(|| {
        let program = std::env::current_exe().ok()?;
        let beside = program.parent()?;
        [beside.parent().map(|contents| contents.join("Resources/Licences")), Some(beside.join("Licences"))].into_iter().flatten().find(|p| p.is_dir())
    });
    FOLDER.clone()
}

#[cfg(target_arch = "wasm32")]
fn licences_folder() -> Option<std::path::PathBuf> {
    None
}
