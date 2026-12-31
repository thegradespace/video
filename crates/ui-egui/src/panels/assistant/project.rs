//! Starting and saving a project from the chat. A plain request is done straight away; in an answer
//! of Claude it is a card with a button.

use egui::RichText;
use filmcraft_assistant::ProjectAsk;
use serde_json::json;

use super::view::Cx;
use super::{Shown, Stage};
use crate::FilmcraftApp;
use crate::native_dialogs::FileDialog;
use crate::panels::generate::{card, main_button, note};
use crate::theme::Tokens;

/// What the card says.
pub(super) struct Offer {
    ask: ProjectAsk,
    /// The project was saved, under this name.
    saved: Option<String>,
    /// It has a file already.
    placed: bool,
    unsaved: bool,
    not_yet: Option<&'static str>,
}

/// The name of the open project's file.
fn file(app: &FilmcraftApp) -> Option<String> {
    let path = std::path::Path::new(app.session.path.as_deref()?);
    Some(path.file_stem()?.to_string_lossy().into_owned())
}

/// Whether saving goes to the file the project has, not to a new one.
fn placed(app: &FilmcraftApp, ask: &ProjectAsk) -> bool {
    file(app).is_some_and(|f| ask.name.as_ref().is_none_or(|n| *n == f))
}

/// What to show under the answer, if a project is to be started or saved.
pub(super) fn offer(app: &FilmcraftApp, fits: bool) -> Option<Offer> {
    let Stage::Answer(a) = &app.ui.assistant.now.as_ref()?.stage else { return None };
    let ask = a.reply.project.clone()?;
    let not_yet = match a.shown {
        Shown::Preview { .. } => Some(tl!("Keep the preview or put it back first.")),
        Shown::Suggested if fits && a.rows.iter().any(|r| r.ticked) => Some(tl!("Apply the changes first, or untick them.")),
        _ => None,
    };
    Some(Offer { placed: placed(app, &ask), unsaved: app.session.is_dirty(), saved: a.saved.clone(), ask, not_yet })
}

pub(super) fn show(o: &Offer, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t: &Tokens = &cx.t.clone();
    ui.add_space(8.0);
    card(ui, t, |ui| {
        let title = match (&o.saved, o.ask.start) {
            (Some(_), _) => tl!("The project is saved"),
            (None, true) => tl!("Start a new project"),
            (None, false) => tl!("Save the project"),
        };
        ui.label(RichText::new(title).font(Tokens::semibold(13.5)).color(t.text));
        if let Some(name) = o.saved.as_ref().or(o.ask.name.as_ref()) {
            ui.label(RichText::new(name).size(13.0).color(t.text));
        }
        if o.saved.is_some() {
            return;
        }
        if o.ask.start && o.unsaved {
            note(ui, t, tl!("You are asked first whether to save the changes in this one."));
        }
        if let Some(why) = o.not_yet {
            note(ui, t, why);
        }
        ui.add_space(6.0);
        let label = match (o.ask.start, o.placed) {
            (true, _) => tl!("Start it"),
            (false, true) => tl!("Save"),
            (false, false) => tl!("Choose where to save"),
        };
        let r = main_button(ui, t, label, o.not_yet.is_none() && !cx.busy);
        cx.seen(ui, "project", &r, label);
        if r.clicked() {
            cx.project = Some(o.ask.clone());
        }
    });
}

/// The request `text` makes about the project itself, if it is only about that.
pub(super) fn plainly(app: &FilmcraftApp, text: &str) -> Option<ProjectAsk> {
    let p = &app.session.project;
    let nothing = p.items.values().all(|i| i.as_media().is_none()) && app.session.active_sequence().is_none_or(|q| q.all_tracks().all(|t| t.items.is_empty()));
    filmcraft_assistant::plainly(text, nothing)
}

pub(super) fn act(app: &mut FilmcraftApp, ctx: &egui::Context, ask: ProjectAsk) {
    if !ask.start {
        save(app, ctx, ask);
    } else if app.session.is_dirty() {
        crate::panels::clip_dialogs::ask_before_new(app, ask.name.as_deref(), Some(ask.save));
    } else {
        start(app, ask.name.as_deref(), ask.save);
    }
    ctx.request_repaint();
}

/// Open a new project in place of the one that is open, whose changes are saved or given up.
pub(crate) fn start(app: &mut FilmcraftApp, name: Option<&str>, save: bool) {
    let params = name.map_or_else(|| json!({}), |n| json!({"name": n}));
    if let Err(e) = app.session.execute("file.newProject", params) {
        app.ui.assistant.say(false, e.to_string());
        return;
    }
    super::follow_project(app);
    app.ui.assistant.say(true, tl!("This is a new project. Add your clips, then say what to do with them."));
    if save {
        pick(app, name.map(str::to_owned));
    }
}

fn save(app: &mut FilmcraftApp, ctx: &egui::Context, ask: ProjectAsk) {
    if !placed(app, &ask) {
        pick(app, ask.name);
        return;
    }
    match crate::menus::invoke(app, ctx, "file.save", json!({})) {
        // a question about the file may be on show instead
        Ok(_) if !app.session.is_dirty() => saved(app),
        Ok(_) => {}
        Err(e) => app.ui.assistant.say(false, e),
    }
}

/// Ask where the open project goes, and save it there.
fn pick(app: &mut FilmcraftApp, name: Option<String>) {
    let name = name.unwrap_or_else(|| app.session.project.name.clone());
    let project = app.session.document_epoch;
    app.pick_ui(FileDialog::SaveProject { name: format!("{name}.fcproj") }, move |app, paths| {
        let Some(path) = paths.into_iter().next().filter(|_| app.session.document_epoch == project) else { return };
        match app.session.execute("file.saveAs", json!({"path": path})) {
            Ok(_) => {
                crate::menus::saved_status(app, "file.saveAs", &path);
                saved(app);
            }
            Err(e) => app.ui.assistant.say(false, e.to_string()),
        }
    });
}

fn saved(app: &mut FilmcraftApp) {
    let name = file(app).unwrap_or_default();
    match app.ui.assistant.answer().filter(|a| a.reply.project.is_some()) {
        Some(a) => a.saved = Some(name),
        None => app.ui.assistant.say(true, tlf!("The project is saved as {name}.", name = name)),
    }
}
