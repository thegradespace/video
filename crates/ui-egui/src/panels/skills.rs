//! The Skills page (Gradespace Video): notes on how a person likes a kind of film edited, which the
//! Assistant follows when one is chosen. The person writes them, opens a file someone else wrote,
//! or has one written from a conversation. They are files in the app's data folder
//! ([`filmcraft_assistant::shelf`]).
//!
//! Automation ids: `skills.new`, `skills.open`, `skills.film`, `skills.yours.<n>.<use|change>`,
//! `skills.ready.<n>.<use|copy>`, `skills.explainer`, and in the form `skills.name`, `skills.when`,
//! `skills.how`, `skills.addFiles`, `skills.file.<n>`, `skills.save`, `skills.try`, `skills.cancel`,
//! `skills.delete`, `skills.delete.yes`, `skills.delete.no`.

use std::path::{Path, PathBuf};

use egui::{Align, Frame, Rect, RichText, Sense, Stroke, vec2};
use filmcraft_assistant::shelf::{self, Kept};
use filmcraft_assistant::skill::{MOST_NAME, MOST_WHEN, MOST_WORDS, Skill, ready};

use super::generate::{button, heading, main_button, message, note};
use super::{assistant, explainer};
use crate::FilmcraftApp;
use crate::automation::Registry;
use crate::icons::{self, Icon};
use crate::native_dialogs::FileDialog;
use crate::theme::Tokens;

/// The page's workspace.
pub const PAGE: &str = "Skills";
/// The page with the film and the chat.
const FILM: &str = "Assistant";
const PAD: f32 = 20.0;
const GAP: f32 = 12.0;
/// Every card is as tall as the others, so the buttons line up.
const TALL: f32 = 132.0;

/// The skill the next requests go with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub skill: Skill,
    /// Where it is kept; none for one that comes with the app.
    pub folder: Option<PathBuf>,
}

impl Chosen {
    /// The files that go with it.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.folder.as_ref().map(|f| self.skill.files.iter().map(|n| f.join(n)).collect()).unwrap_or_default()
    }
}

impl From<Kept> for Chosen {
    fn from(k: Kept) -> Self {
        Self { skill: k.skill, folder: Some(k.folder) }
    }
}

/// A skill being written or changed.
#[derive(Clone, Debug, Default)]
struct Form {
    /// The folder it came from; a new one has none.
    was: Option<PathBuf>,
    skill: Skill,
    /// Files to copy in when it is saved.
    add: Vec<PathBuf>,
    /// As it was opened. A new or a written one counts as changed from the start.
    start: Option<Skill>,
    /// Where it came from, when that is worth a word.
    from: Option<String>,
    /// Asking whether to delete it.
    sure: bool,
}

impl Form {
    fn changed(&self) -> bool {
        !self.add.is_empty()
            || match &self.start {
                Some(start) => *start != self.skill,
                None => self.skill != Skill::default(),
            }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SkillsUi {
    /// The folder the skills are in, instead of the app's own; for tests.
    pub shelf: Option<PathBuf>,
    /// What was on the shelf, and in which frame it was last shown.
    yours: Option<Vec<Kept>>,
    seen: u64,
    form: Option<Form>,
    message: Option<(bool, String)>,
}

impl SkillsUi {
    fn shelf(&self) -> Option<PathBuf> {
        self.shelf.clone().or_else(|| filmcraft_engine::autosave::default_data_dir().map(|d| d.join("Skills")))
    }

    /// Whether the form has something in it that would be lost.
    pub fn unsaved(&self) -> bool {
        self.form.as_ref().is_some_and(Form::changed)
    }

    /// Open a skill that is not kept yet, to be read first.
    pub fn read_through(&mut self, skill: Skill, from: &str) {
        self.message = None;
        self.form = Some(Form { skill, from: Some(from.to_owned()), ..Form::default() });
    }

    fn say(&mut self, good: bool, text: impl Into<String>) {
        self.message = Some((good, text.into()));
    }
}

enum Action {
    Use(Chosen),
    Open(Box<Form>),
    OpenFile,
    Explain,
    Film,
    AddFiles,
    Save { run: bool },
    Cancel,
    Delete,
}

struct Cx<'a> {
    t: Tokens,
    auto: &'a mut Registry,
    action: Option<Action>,
}

impl Cx<'_> {
    fn seen(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str) {
        self.auto.add(&format!("skills.{id}"), r.rect.intersect(ui.clip_rect()), label);
    }

    /// A button; answers whether it was pressed. `name` says what it is for on its own.
    fn press(&mut self, ui: &mut egui::Ui, main: bool, id: &str, label: &str, name: &str, can: bool) -> bool {
        let t = self.t;
        let r = if main { main_button(ui, &t, label, can) } else { button(ui, &t, label, can) };
        let r = crate::widgets::accessible_name(r, name);
        self.seen(ui, id, &r, name);
        r.clicked()
    }
}

pub fn open_page(app: &mut FilmcraftApp) {
    app.go_to_workspace(PAGE);
}

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    let d = &mut app.ui.skills;
    // read the folder when the page comes into view: files may be put there by hand
    let now = ui.ctx().cumulative_frame_nr();
    if d.yours.is_none() || now > d.seen + 1 {
        d.yours = Some(d.shelf().map(|s| shelf::list(&s)).unwrap_or_default());
    }
    d.seen = now;
    let mut cx = Cx { t, auto: &mut app.auto, action: None };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(PAD, 14.0))).id_salt("skills"));
    let ui = &mut child;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, t.text_dim);
    egui::ScrollArea::vertical().id_salt(("skills-scroll", d.form.is_some())).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 10.0);
        let SkillsUi { form, yours, message: said, .. } = d;
        match form {
            Some(f) => form_page(f, said.as_ref(), ui, &mut cx),
            None => shelf_page(yours.as_deref().unwrap_or_default(), said.as_ref(), ui, &mut cx),
        }
        ui.add_space(10.0);
    });
    let ctx = ui.ctx().clone();
    if let Some(action) = cx.action {
        act(app, &ctx, action);
        ctx.request_repaint();
    }
}

fn shelf_page(yours: &[Kept], said: Option<&(bool, String)>, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tl!("Editing skills")).font(Tokens::semibold(20.0)).color(t.text));
        ui.add_space(10.0);
        if cx.press(ui, true, "new", tl!("New skill"), "New skill", true) {
            cx.action = Some(Action::Open(Box::default()));
        }
        if cx.press(ui, false, "open", tl!("Open a skill file"), "Open a skill file", true) {
            cx.action = Some(Action::OpenFile);
        }
        if cx.press(ui, false, "film", tl!("Back to the film"), "Back to the film", true) {
            cx.action = Some(Action::Film);
        }
    });
    note(ui, t, tl!("A skill is a note on how you like a kind of film edited. Choose one and the Assistant follows it."));
    if let Some(m) = said {
        message(ui, t, m);
    }
    title(ui, t, tl!("Yours"));
    if yours.is_empty() {
        note(ui, t, tl!("None yet. Write one, make a copy of one below, or edit a film in the chat and press Save as a skill."));
    }
    grid(ui, yours, |ui, n, k| {
        card(ui, t, Icon::Preset, &k.skill, |ui| {
            let name = &k.skill.name;
            if cx.press(ui, true, &format!("yours.{n}.use"), tl!("Use"), &tlf!("Use {name}", name = name), true) {
                cx.action = Some(Action::Use(k.clone().into()));
            }
            if cx.press(ui, false, &format!("yours.{n}.change"), tl!("Change"), &tlf!("Change {name}", name = name), true) {
                let form = Form { was: Some(k.folder.clone()), skill: k.skill.clone(), start: Some(k.skill.clone()), ..Form::default() };
                cx.action = Some(Action::Open(Box::new(form)));
            }
        });
    });
    title(ui, t, tl!("Ready to use"));
    let mut all: Vec<Option<Skill>> = ready().into_iter().map(Some).collect();
    all.push(None);
    grid(ui, &all, |ui, n, s| match s {
        Some(s) => card(ui, t, icon_of(n), s, |ui| {
            if cx.press(ui, true, &format!("ready.{n}.use"), tl!("Use"), &tlf!("Use {name}", name = s.name), true) {
                cx.action = Some(Action::Use(Chosen { skill: s.clone(), folder: None }));
            }
            if cx.press(ui, false, &format!("ready.{n}.copy"), tl!("Make a copy"), &tlf!("Make a copy of {name}", name = s.name), true) {
                let skill = Skill { name: tlf!("My {name}", name = s.name.to_lowercase()).chars().take(MOST_NAME).collect(), ..s.clone() };
                cx.action = Some(Action::Open(Box::new(Form { skill, ..Form::default() })));
            }
        }),
        None => {
            let s = Skill {
                name: tl!("Explainer").into(),
                when: tl!("Makes a short film from a question, a topic or a website, scene by scene on a storyboard.").into(),
                ..Skill::default()
            };
            card(ui, t, Icon::Film, &s, |ui| {
                if cx.press(ui, true, "explainer", tl!("Open the storyboard"), "Open the storyboard", true) {
                    cx.action = Some(Action::Explain);
                }
            });
        }
    });
    may(ui, t);
}

/// What a skill can and cannot lead to.
fn may(ui: &mut egui::Ui, t: &Tokens) {
    title(ui, t, tl!("What a skill may do"));
    note(
        ui,
        t,
        tl!(
            "A skill is only text for the Assistant to read. It cannot run programs, spend money or open websites. Every change it leads to is in the list you tick, and new shots, music and voices still wait for your press."
        ),
    );
    note(ui, t, tl!("When you use one, its words go to Claude with your request, and small pictures of its videos and photos."));
}

fn title(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(text).font(Tokens::semibold(14.0)).color(t.text));
    ui.add_space(6.0);
}

/// The built-in skills, in the order of [`ready`].
fn icon_of(n: usize) -> Icon {
    [Icon::Mic, Icon::Monitor, Icon::Type, Icon::Razor, Icon::Star].get(n).copied().unwrap_or(Icon::Preset)
}

/// Cards side by side, as many as there is room for.
fn grid<T>(ui: &mut egui::Ui, all: &[T], mut one: impl FnMut(&mut egui::Ui, usize, &T)) {
    let room = ui.available_width();
    let across = (((room + GAP) / 290.0).floor() as usize).clamp(1, 4);
    let wide = (room - GAP * (across - 1) as f32) / across as f32;
    for (r, row) in all.chunks(across).enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (c, item) in row.iter().enumerate() {
                ui.allocate_ui_with_layout(vec2(wide, TALL), egui::Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    one(ui, r * across + c, item);
                });
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
}

fn card(ui: &mut egui::Ui, t: &Tokens, icon: Icon, s: &Skill, buttons: impl FnOnce(&mut egui::Ui)) {
    let wide = ui.available_width();
    Frame::new().fill(t.field_bg).stroke(Stroke::new(1.0, t.field_border)).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(wide - 26.0);
        ui.set_height(TALL - 26.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), rect, icon, t.timecode);
            ui.add(egui::Label::new(RichText::new(&s.name).font(Tokens::semibold(13.5)).color(t.text)).truncate());
        });
        let mut job = egui::text::LayoutJob::simple(s.when.clone(), egui::FontId::proportional(12.0), t.text_dim, wide - 26.0);
        job.wrap.max_rows = 3;
        ui.add(egui::Label::new(job)).on_hover_text(&s.when);
        ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
            ui.horizontal(buttons);
        });
    });
}

fn form_page(f: &mut Form, said: Option<&(bool, String)>, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    ui.set_max_width(ui.available_width().min(720.0));
    let head = if f.was.is_some() { tl!("Change this skill") } else { tl!("New skill") };
    ui.label(RichText::new(head).font(Tokens::semibold(20.0)).color(t.text));
    if let Some(from) = &f.from {
        note(ui, t, from);
    }
    let mut field = |ui: &mut egui::Ui, id: &str, name: &str, hint: &str, text: &mut String, rows: usize, most: usize| {
        heading(ui, t, name);
        let edit = if rows == 1 { egui::TextEdit::singleline(text) } else { egui::TextEdit::multiline(text).desired_rows(rows) };
        let r = ui.add(edit.id(egui::Id::unique(("skill", id))).hint_text(hint).desired_width(f32::INFINITY).char_limit(most));
        let r = crate::widgets::accessible_name(r, name);
        cx.seen(ui, id, &r, name);
    };
    let s = &mut f.skill;
    field(ui, "name", tl!("Name"), tl!("Sunday talk"), &mut s.name, 1, MOST_NAME);
    field(ui, "when", tl!("When to use it"), tl!("Talks filmed from the front, cut down to ten minutes."), &mut s.when, 2, MOST_WHEN);
    let how = tl!("1. Cut the pauses.\n2. Put the name of the speaker low on the left for the first five seconds.\n3. Warm colours, at 40%.");
    field(ui, "how", tl!("How to edit it"), how, &mut s.how, 12, MOST_WORDS);
    files(f, ui, cx);
    ui.add_space(12.0);
    if let Some(m) = said {
        message(ui, t, m);
        ui.add_space(8.0);
    }
    if f.sure {
        ui.label(RichText::new(tl!("Delete this skill and its files?")).size(13.0).color(t.text));
        ui.horizontal(|ui| {
            if cx.press(ui, true, "delete.yes", tl!("Delete it"), "Delete it", true) {
                cx.action = Some(Action::Delete);
            }
            if cx.press(ui, false, "delete.no", tl!("Keep it"), "Keep it", true) {
                f.sure = false;
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            if cx.press(ui, true, "save", tl!("Save"), "Save", true) {
                cx.action = Some(Action::Save { run: false });
            }
            if cx.press(ui, false, "try", tl!("Save and try on this film"), "Save and try on this film", true) {
                cx.action = Some(Action::Save { run: true });
            }
            if cx.press(ui, false, "cancel", tl!("Cancel"), "Cancel", true) {
                cx.action = Some(Action::Cancel);
            }
            if f.was.is_some() && cx.press(ui, false, "delete", tl!("Delete"), "Delete", true) {
                f.sure = true;
            }
        });
    }
    may(ui, t);
}

fn files(f: &mut Form, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = &cx.t.clone();
    heading(ui, t, tl!("Files it uses"));
    note(ui, t, tl!("A logo, an opening, a song. Copies are kept with the skill. Name them in the notes above, so the Assistant knows where they go."));
    let named = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let all: Vec<String> = f.skill.files.iter().cloned().chain(f.add.iter().map(named)).collect();
    let mut gone = None;
    for (n, name) in all.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).size(13.0).color(t.text));
            let label = tlf!("Remove {name}", name = name);
            let r = crate::widgets::accessible_name(ui.link(RichText::new(tl!("Remove")).size(12.5).color(t.timecode)), &label);
            cx.seen(ui, &format!("file.{n}"), &r, &label);
            if r.clicked() {
                gone = Some(n);
            }
        });
    }
    if let Some(n) = gone {
        if n < f.skill.files.len() {
            f.skill.files.remove(n);
        } else {
            f.add.remove(n - f.skill.files.len());
        }
    }
    ui.add_space(4.0);
    if cx.press(ui, false, "addFiles", tl!("Add files"), "Add files", true) {
        cx.action = Some(Action::AddFiles);
    }
}

/// Take `skill` for the next requests and go to the film.
fn take(app: &mut FilmcraftApp, chosen: Chosen) {
    app.ui.assistant.skill = Some(chosen);
    app.ui.assistant.quiet();
    app.go_to_workspace(FILM);
}

fn save(app: &mut FilmcraftApp, ctx: &egui::Context, run: bool) {
    let d = &mut app.ui.skills;
    let Some(f) = &d.form else { return };
    let Some(shelf) = d.shelf() else { return d.say(false, tl!("There is no folder to keep skills in.")) };
    match shelf::save(&shelf, f.was.as_deref(), &f.skill, &f.add) {
        Ok(kept) => {
            d.say(true, tlf!("{name} is saved.", name = kept.skill.name));
            d.form = None;
            d.yours = None;
            let chosen = Chosen::from(kept);
            changed(app, chosen.folder.as_deref(), Some(&chosen));
            if run {
                app.ui.skills.message = None;
                take(app, chosen);
                assistant::run_skill(app, ctx);
            }
        }
        Err(e) => d.say(false, e),
    }
}

/// The skill in `folder` is now `chosen`, or gone: the chat follows.
fn changed(app: &mut FilmcraftApp, folder: Option<&Path>, chosen: Option<&Chosen>) {
    let d = &mut app.ui.assistant;
    if d.skill.as_ref().is_some_and(|s| s.folder.as_deref() == folder) {
        d.skill = chosen.cloned();
    }
    d.look_again();
}

fn delete(app: &mut FilmcraftApp) {
    let d = &mut app.ui.skills;
    let Some(folder) = d.form.as_ref().and_then(|f| f.was.clone()) else { return };
    let Some(shelf) = d.shelf() else { return };
    let kept = Kept { skill: Skill::default(), folder };
    match shelf::remove(&shelf, &kept) {
        Ok(()) => {
            d.form = None;
            d.yours = None;
            d.say(true, tl!("The skill is deleted."));
            changed(app, Some(&kept.folder), None);
        }
        Err(e) => d.say(false, e),
    }
}

fn open_file(app: &mut FilmcraftApp) {
    app.pick_ui(FileDialog::open_file(tl!("Skill"), &["md", "txt"]), |app, paths| {
        let Some(path) = paths.first() else { return };
        match shelf::read(Path::new(path)) {
            Ok(skill) => app.ui.skills.read_through(skill, tl!("Read it before you save it. Skills from other people can ask for things you may not want.")),
            Err(e) => app.ui.skills.say(false, e),
        }
    });
}

fn add_files(app: &mut FilmcraftApp) {
    let all = filmcraft_media::VIDEO_EXTENSIONS.iter().chain(filmcraft_media::AUDIO_EXTENSIONS).chain(filmcraft_media::STILL_EXTENSIONS);
    let all: Vec<&str> = all.copied().collect();
    app.pick_ui(FileDialog::open_files(&all), |app, paths| {
        let Some(f) = &mut app.ui.skills.form else { return };
        for path in paths.into_iter().map(PathBuf::from) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // the same name again takes the place of the old one
            f.skill.files.retain(|n| *n != name);
            f.add.retain(|p| p.file_name() != path.file_name());
            f.add.push(path);
        }
    });
}

fn act(app: &mut FilmcraftApp, ctx: &egui::Context, action: Action) {
    match action {
        Action::Use(chosen) => take(app, chosen),
        Action::Open(form) => {
            app.ui.skills.message = None;
            app.ui.skills.form = Some(*form);
        }
        Action::OpenFile => open_file(app),
        Action::Explain => explainer::open_page(app),
        Action::Film => app.go_to_workspace(FILM),
        Action::AddFiles => add_files(app),
        Action::Save { run } => save(app, ctx, run),
        Action::Cancel => {
            app.ui.skills.form = None;
            app.ui.skills.message = None;
        }
        Action::Delete => delete(app),
    }
}
