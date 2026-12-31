//! Skills in the chat: the one that is chosen, and writing one from the changes that were kept.

use egui::{Color32, Frame, RichText, Sense, Stroke, vec2};
use filmcraft_assistant::skill;

use super::view::Cx;
use super::{Answer, AssistantUi, Doing, Now, Outcome, Shown, Stage};
use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::panels::skills::{self, Chosen};
use crate::theme::Tokens;

/// Longest description of one change in what a skill is written from.
const MOST_DETAIL: usize = 600;

pub(super) enum Action {
    /// Open the page with the skills.
    Page,
    /// Stop using the chosen one.
    Drop,
    /// Write one from this conversation.
    Write,
}

/// The skill the next request goes with, and a way to let go of it.
pub(super) fn chosen(skill: &Chosen, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    let room = ui.available_width() - 70.0;
    Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, t.accent)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Preset, t.timecode);
            let name = tlf!("Skill: {name}", name = skill.skill.name);
            ui.scope(|ui| {
                ui.set_max_width(room.max(60.0));
                ui.add(egui::Label::new(RichText::new(&name).size(12.5).color(t.text)).truncate());
            });
            let label = tlf!("Stop using {name}", name = skill.skill.name);
            let (rect, r) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
            if r.hovered() || r.has_focus() {
                ui.painter().rect_filled(rect, 4.0, t.field_border);
            }
            icons::paint(ui.painter(), rect.shrink(4.0), Icon::Close, t.text);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            let r = r.on_hover_text(&label);
            cx.seen(ui, "skill.drop", &r, &label);
            if r.clicked() {
                cx.skill = Some(Action::Drop);
            }
        });
    });
    ui.add_space(6.0);
}

/// A small round button above the text box.
pub(super) fn chip(ui: &mut egui::Ui, t: &Tokens, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).size(12.0).color(t.text)).corner_radius(12.0).stroke(Stroke::new(1.0, t.text_dim)).fill(Color32::TRANSPARENT))
}

/// What was changed, with its numbers, for writing a skill.
pub(super) fn kept(a: &Answer) -> String {
    if matches!(a.shown, Shown::Suggested) {
        return String::new();
    }
    let changes = a.reply.changes.iter().zip(&a.rows);
    let lines = changes.map(|(c, r)| {
        let what: String = if r.ticked { format!("{} {:?}", c.why, c.edit) } else { "left out".into() };
        format!("- {}: {}", c.title, what.chars().take(MOST_DETAIL).collect::<String>())
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The conversation as material for a skill.
fn edits(d: &AssistantUi) -> String {
    let mut parts: Vec<String> = d.past.iter().filter(|p| !p.kept.is_empty()).map(|p| format!("Asked: {}\n{}", p.asked, p.kept)).collect();
    if let Some(Now { asked, stage: Stage::Answer(a), skill, .. }) = &d.now {
        if let Some(s) = skill {
            parts.insert(0, format!("They edited with this skill of theirs, which the new one replaces:\n{}", s.skill.how));
        }
        parts.push(format!("Asked: {asked}\n{}", kept(a)));
    }
    parts.join("\n\n")
}

/// Have Claude write down how this film was edited. It opens in the form, to read before it is kept.
fn write(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if app.ui.assistant.work.is_some() {
        return;
    }
    if app.ui.skills.unsaved() {
        app.ui.assistant.say(false, tl!("A skill is open on the Skills page and not saved yet. Save it or cancel it first."));
        return;
    }
    let key = match super::key(app) {
        Ok(Some(key)) => key,
        Ok(None) => return app.ui.assistant.say(false, tl!("Add your Claude key first. It is under Keys.")),
        Err(e) => return app.ui.assistant.say(false, format!("The keychain could not be read: {e}")),
    };
    let prompt = skill::draft_prompt(&edits(&app.ui.assistant));
    let talk = super::talk(app);
    super::begin(app, ctx, Doing::Write, false, move |_| {
        let text = talk.send(&key, &prompt, &[]).map_err(|e| e.message().to_owned())?;
        skill::read_draft(&text).map(Outcome::Skill).map_err(|e| e.message().to_owned())
    });
}

/// The written skill opens in the form.
pub(super) fn written(app: &mut FilmcraftApp, skill: skill::Skill) {
    if app.ui.skills.unsaved() {
        app.ui.assistant.say(false, tl!("Another skill was opened meanwhile. Save it, then press Save as a skill again."));
        return;
    }
    app.ui.skills.read_through(skill, tl!("Written from this conversation. Read it and change what you like before you save it."));
    skills::open_page(app);
}

pub(super) fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Page => skills::open_page(app),
        Action::Drop => app.ui.assistant.skill = None,
        Action::Write => write(app, ctx),
    }
    ctx.request_repaint();
}
