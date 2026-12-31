//! The Storyboard page: every scene with its words and what is seen, to read and change before
//! anything is made, and how far each one is while the film is made.

use egui::{Align, Color32, Frame, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use filmcraft_assistant::explainer::{MAX_SCENES, Picture, Scene, Shape, Story};

use super::maker::At;
use super::tour::Site;
use super::{ExplainerUi, engine};
use crate::FilmcraftApp;
use crate::automation::Registry;
use crate::icons::{self, Icon};
use crate::panels::generate::{button, clock, heading, main_button, message, note};
use crate::theme::Tokens;

const PAD: f32 = 20.0;
const TALL: f32 = 120.0;

enum Action {
    /// Keep the changed storyboard; the same text is one undo step.
    Keep(Story, Option<String>),
    Make,
    Stop,
    Film,
    /// What the person chose for the website being recorded.
    Choose(usize),
}

struct Cx<'a> {
    t: Tokens,
    auto: &'a mut Registry,
    action: Option<Action>,
    making: bool,
    /// The scene whose website is open, and what can be chosen there.
    choices: Option<(usize, Vec<&'static str>)>,
}

impl Cx<'_> {
    fn seen(&mut self, ui: &egui::Ui, id: &str, r: &egui::Response, label: &str) {
        self.auto.add(&format!("storyboard.{id}"), r.rect.intersect(ui.clip_rect()), label);
    }
}

fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Wide => tl!("Wide"),
        Shape::Upright => tl!("Upright"),
        Shape::Square => tl!("Square"),
    }
}

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.panel_bg);
    faces(app, ui.ctx());
    let story = engine::story(&app.session);
    let at = app.ui.explainer.at();
    let mut cx = Cx { t, auto: &mut app.auto, action: None, making: app.ui.explainer.making(), choices: None };
    cx.choices = app.ui.explainer.maker.as_ref().and_then(|m| m.borrow().choices());
    let d = &mut app.ui.explainer;
    let body = rect.shrink2(vec2(PAD, 14.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("storyboard"));
    let ui = &mut child;
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.bg_stroke = Stroke::new(1.0, t.text_dim);
    match story.filter(|s| !s.board.scenes.is_empty()) {
        Some(story) => {
            head(&story, !at.is_empty() && !cx.making, d, ui, &mut cx);
            egui::ScrollArea::vertical().id_salt("storyboard-scroll").auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 10.0);
                if let Some(m) = &d.message {
                    message(ui, &t, m);
                    ui.add_space(8.0);
                }
                scenes(&story, &at, d, ui, &mut cx);
            });
        }
        None => empty(d, ui, &mut cx),
    }
    let ctx = ui.ctx().clone();
    match cx.action {
        Some(Action::Keep(story, merge)) => super::keep(app, &story, merge),
        Some(Action::Make) => super::make(app, &ctx),
        Some(Action::Stop) => super::stop(app),
        Some(Action::Choose(n)) => {
            if let Some(maker) = &app.ui.explainer.maker {
                maker.borrow_mut().choose(n);
            }
        }
        Some(Action::Film) => app.go_to_workspace(super::FILM),
        None => return,
    }
    ctx.request_repaint();
}

fn empty(d: &ExplainerUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = cx.t;
    ui.add_space((ui.available_height() * 0.3).min(220.0));
    ui.vertical_centered(|ui| {
        ui.set_max_width(460.0);
        ui.label(RichText::new(tl!("Make an explainer")).font(Tokens::semibold(20.0)).color(t.text));
        ui.add_space(6.0);
        let how =
            tl!("Say in the chat what it should explain. You get a storyboard here to read and change. The film is only made when you press Make the video.");
        ui.label(RichText::new(how).size(13.5).color(t.text));
        ui.add_space(14.0);
        let r = button(ui, &t, tl!("Back to the film"), true);
        cx.seen(ui, "film", &r, "Back to the film");
        if r.clicked() {
            cx.action = Some(Action::Film);
        }
        if let Some(m) = &d.message {
            ui.add_space(10.0);
            message(ui, &t, m);
        }
    });
}

fn head(story: &Story, again: bool, d: &mut ExplainerUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = cx.t;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if cx.making {
                let r = main_button(ui, &t, tl!("Stop"), true);
                cx.seen(ui, "stop", &r, "Stop");
                if r.clicked() {
                    cx.action = Some(Action::Stop);
                }
            } else {
                let label = if again { tl!("Try again") } else { tl!("Make the video") };
                let r = main_button(ui, &t, label, true);
                cx.seen(ui, "make", &r, label);
                if r.clicked() {
                    cx.action = Some(Action::Make);
                }
            }
            let r = button(ui, &t, tl!("Back to the film"), true);
            cx.seen(ui, "film", &r, "Back to the film");
            if r.clicked() {
                cx.action = Some(Action::Film);
            }
            ui.add_enabled_ui(!cx.making, |ui| {
                let mut on = !story.no_captions;
                let r = ui.checkbox(&mut on, tl!("Captions"));
                cx.seen(ui, "captions", &r, "Captions");
                if r.changed() {
                    cx.action = Some(Action::Keep(Story { no_captions: !on, ..story.clone() }, None));
                }
                let cb =
                    crate::legacy_dropdown::Dropdown::from_id_salt("storyboard-shape").selected_text(shape_name(story.shape)).width(96.0).show_ui(ui, |ui| {
                        for shape in Shape::ALL {
                            if ui.selectable_label(story.shape == shape, shape_name(shape)).clicked() {
                                cx.action = Some(Action::Keep(Story { shape, ..story.clone() }, None));
                            }
                        }
                    });
                let r = crate::widgets::accessible_name(cb.response, tl!("Shape"));
                cx.seen(ui, "shape", &r, "Shape");
                ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                    let mut title = story.board.title.clone();
                    let edit = egui::TextEdit::singleline(&mut title)
                        .id(egui::Id::unique("storyboard-title"))
                        .font(Tokens::semibold(19.0))
                        .text_color(t.text)
                        .hint_text(tl!("Name of the film"))
                        .frame(Frame::NONE)
                        .desired_width(ui.available_width())
                        .char_limit(120);
                    let r = crate::widgets::accessible_name(ui.add(edit), tl!("Name of the film"));
                    cx.seen(ui, "title", &r, "Name of the film");
                    typed(&r, "title", d, cx, || {
                        let mut next = story.clone();
                        next.board.title = title;
                        next
                    });
                });
            });
        });
    });
    ui.add_space(10.0);
}

/// Keep what was typed. Going into a box starts an undo step of its own.
fn typed(r: &egui::Response, field: &str, d: &mut ExplainerUi, cx: &mut Cx<'_>, next: impl FnOnce() -> Story) {
    if r.gained_focus() {
        d.typing += 1;
    }
    if r.changed() {
        cx.action = Some(Action::Keep(next(), Some(format!("{field}.{}", d.typing))));
    }
}

fn scenes(story: &Story, at: &[At], d: &mut ExplainerUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = cx.t;
    let mut from = 0.0;
    let mut tops = Vec::new();
    for (n, scene) in story.board.scenes.iter().enumerate() {
        let to = from + scene.seconds();
        let stroke = if d.dragged == Some(n) { Stroke::new(1.5, t.focus) } else { Stroke::new(1.0, t.field_border) };
        let shown = Frame::new().fill(t.panel_bg).stroke(stroke).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| one(story, &Row { n, scene, time: (from, to), at: at.get(n) }, d, ui, cx));
        });
        tops.push(shown.response.rect);
        ui.add_space(10.0);
        from = to;
    }
    drag(story, &tops, d, ui, cx);
    let room = story.board.scenes.len() < MAX_SCENES;
    ui.horizontal(|ui| {
        let r = button(ui, &t, tl!("Add a scene"), room && !cx.making);
        cx.seen(ui, "add", &r, "Add a scene");
        if r.clicked() {
            let mut next = story.clone();
            next.board.scenes.push(Scene { picture: Picture::Animated, words: String::new(), shows: String::new() });
            d.open = Some(story.board.scenes.len());
            cx.action = Some(Action::Keep(next, None));
        }
        note(ui, &t, if cx.making { tl!("You can go on editing your film meanwhile.") } else { tl!("Drag a scene by its number to move it.") });
    });
    ui.add_space(8.0);
}

/// Where a dragged scene would go, and moving it there when it is let go.
fn drag(story: &Story, places: &[Rect], d: &mut ExplainerUi, ui: &egui::Ui, cx: &mut Cx<'_>) {
    let (Some(from), Some(pointer)) = (d.dragged, ui.input(|i| i.pointer.interact_pos())) else { return };
    let to = places.iter().filter(|r| r.center().y < pointer.y).count();
    if let Some(r) = places.get(to.min(places.len().saturating_sub(1))) {
        let y = if to < places.len() { r.min.y - 5.0 } else { r.max.y + 5.0 };
        ui.painter().hline(r.x_range(), y, Stroke::new(2.5, cx.t.focus));
    }
    if ui.input(|i| i.pointer.any_released()) {
        d.dragged = None;
        // taking it out moves the places after it up by one
        moved(story, from, if to > from { to - 1 } else { to }, d, cx);
    }
}

fn moved(story: &Story, from: usize, to: usize, d: &mut ExplainerUi, cx: &mut Cx<'_>) {
    if from == to || from >= story.board.scenes.len() || to >= story.board.scenes.len() {
        return;
    }
    let mut next = story.clone();
    let scene = next.board.scenes.remove(from);
    next.board.scenes.insert(to, scene);
    if d.open == Some(from) {
        d.open = Some(to);
    } else {
        d.open = None;
    }
    d.left.clear();
    d.faces.clear();
    cx.action = Some(Action::Keep(next, None));
}

fn kind(picture: &Picture) -> (Icon, &'static str) {
    match picture {
        Picture::Animated => (Icon::Film, tl!("Animated")),
        Picture::Website { .. } => (Icon::Globe, tl!("Website")),
    }
}

/// A scene on the page.
struct Row<'a> {
    n: usize,
    scene: &'a Scene,
    time: (f64, f64),
    at: Option<&'a At>,
}

fn one(story: &Story, row: &Row<'_>, d: &mut ExplainerUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = cx.t;
    let &Row { n, scene, time: (from, to), at } = row;
    let (r, grip) = ui.allocate_exact_size(vec2(30.0, TALL), if cx.making { Sense::hover() } else { Sense::drag() });
    ui.painter().text(pos2(r.min.x + 10.0, r.center().y), egui::Align2::CENTER_CENTER, n + 1, Tokens::semibold(15.0), t.text);
    let grip = grip.on_hover_cursor(if cx.making { egui::CursorIcon::Default } else { egui::CursorIcon::Grab });
    cx.seen(ui, &format!("scene.{n}.grip"), &grip, "Move this scene");
    if grip.drag_started() {
        d.dragged = Some(n);
    }
    let editing = d.open == Some(n) && !cx.making;
    if ui.available_width() > 520.0 {
        picture(story, n, scene, d, ui, &t);
        ui.add_space(8.0);
    }
    let side = 170.0;
    let width = (ui.available_width() - side - 12.0).max(120.0);
    ui.vertical(|ui| {
        ui.set_width(width);
        if editing {
            fields(story, n, scene, d, ui, cx);
        } else {
            let words = if scene.words.is_empty() { tl!("Nothing is said here.") } else { &scene.words };
            ui.label(RichText::new(words).size(14.5).color(t.text));
            ui.add_space(2.0);
            note(ui, &t, &tlf!("{from} to {to}", from = clock(from), to = clock(to)));
        }
    });
    ui.vertical(|ui| {
        ui.set_width(side);
        let (icon, name) = kind(&scene.picture);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, t.timecode);
            ui.label(RichText::new(name).font(Tokens::semibold(13.0)).color(t.text));
        });
        if let Some(at) = at {
            progress(at, ui, &t);
        }
        if let Some((_, choices)) = cx.choices.clone().filter(|(scene, _)| *scene == n) {
            for (i, label) in choices.into_iter().enumerate() {
                let r = ui.link(RichText::new(label).size(12.5).color(t.timecode));
                cx.seen(ui, &format!("scene.{n}.choice.{i}"), &r, label);
                if r.clicked() {
                    cx.action = Some(Action::Choose(i));
                }
            }
        }
        if cx.making {
            return;
        }
        let (id, label) = if editing { ("done", tl!("Done")) } else { ("change", tl!("Change words or picture")) };
        let r = ui.link(RichText::new(label).size(12.5).color(t.timecode));
        cx.seen(ui, &format!("scene.{n}.{id}"), &r, label);
        if r.clicked() {
            d.open = (!editing).then_some(n);
        }
        if !editing && d.kept.has(scene) {
            let r = ui.link(RichText::new(tl!("Record again")).size(12.5).color(t.timecode));
            cx.seen(ui, &format!("scene.{n}.again"), &r, "Record again");
            if r.clicked() {
                d.kept.forget(scene);
                d.faces.remove(&n);
                d.say(true, tlf!("Scene {n} is recorded again when you make the video.", n = n + 1));
            }
        }
    });
}

fn progress(at: &At, ui: &mut egui::Ui, t: &Tokens) {
    let text = match at {
        At::Voice => tl!("Waiting for its words").to_owned(),
        At::Write(false) | At::Draw(None) => tl!("Waiting its turn").to_owned(),
        At::Write(true) => tl!("Claude is writing it").to_owned(),
        At::Draw(Some(part)) => tlf!("Drawing, {part}%", part = (part * 100.0).round()),
        At::Site(Site::Waiting) => tl!("Waiting its turn").to_owned(),
        At::Site(Site::Finding) => tl!("Claude is finding the way").to_owned(),
        At::Site(Site::Yours) => tl!("Your turn, in the website's window").to_owned(),
        At::Site(Site::Filming(part)) => tlf!("Recording, {part}%", part = (part * 100.0).round()),
        At::Done => tl!("Done").to_owned(),
        At::Failed(why) => {
            message(ui, t, &(false, why.clone()));
            return;
        }
    };
    ui.horizontal(|ui| {
        if matches!(at, At::Write(true) | At::Draw(Some(_)) | At::Site(Site::Finding | Site::Filming(_))) {
            ui.add(egui::Spinner::new().size(13.0));
        }
        note(ui, t, &text);
    });
    if let At::Draw(Some(part)) | At::Site(Site::Filming(part)) = at {
        let r = ui.add(egui::ProgressBar::new(*part).desired_height(5.0).desired_width(150.0).fill(t.accent));
        crate::widgets::accessible_name(r, tl!("Drawing"));
    }
}

/// The scene's picture once there is one; before that, what will be seen, in words.
fn picture(story: &Story, n: usize, scene: &Scene, d: &ExplainerUi, ui: &mut egui::Ui, t: &Tokens) {
    let (w, h) = story.shape.size();
    let (r, seen) = ui.allocate_exact_size(vec2(214.0, TALL), Sense::hover());
    if let Some((_, face)) = d.faces.get(&n) {
        let fit = Rect::from_center_size(r.center(), vec2(TALL * w as f32 / h as f32, TALL));
        egui::Image::new((face.id(), fit.size())).corner_radius(6.0).paint_at(ui, fit);
        return;
    }
    let p = ui.painter();
    p.rect_filled(r, 6.0, t.field_bg);
    p.rect_stroke(r, 6.0, Stroke::new(1.0, t.field_border), StrokeKind::Inside);
    let words = if scene.shows.is_empty() { tl!("Say what is seen here") } else { &scene.shows };
    let mut job = egui::text::LayoutJob::simple(words.to_owned(), Tokens::ui(12.0), t.text, r.width() - 20.0);
    job.wrap = egui::text::TextWrapping { max_width: r.width() - 20.0, max_rows: 6, ..Default::default() };
    let galley = p.layout_job(job);
    p.with_clip_rect(r.shrink(6.0)).galley(pos2(r.min.x + 10.0, r.center().y - galley.size().y.min(TALL - 12.0) / 2.0), galley, Color32::PLACEHOLDER);
    seen.on_hover_text(words);
}

fn fields(story: &Story, n: usize, scene: &Scene, d: &mut ExplainerUi, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let t = cx.t;
    let with = |change: &dyn Fn(&mut Scene)| {
        let mut next = story.clone();
        next.board.scenes.get_mut(n).into_iter().for_each(change);
        next
    };
    let site = matches!(scene.picture, Picture::Website { .. });
    ui.horizontal(|ui| {
        for (id, label, on, to) in
            [("animated", tl!("Animated"), !site, Picture::Animated), ("website", tl!("Website"), site, Picture::Website { address: String::new() })]
        {
            let r = ui.radio(on, label);
            cx.seen(ui, &format!("scene.{n}.{id}"), &r, label);
            if r.clicked() && !on {
                cx.action = Some(Action::Keep(with(&|s| s.picture = to.clone()), None));
            }
        }
    });
    let mut field = |id: &str, title: &str, text: &str, rows: usize, set: &dyn Fn(&mut Scene, String), ui: &mut egui::Ui, cx: &mut Cx<'_>| {
        heading(ui, &t, title);
        let mut now = text.to_owned();
        let box_id = egui::Id::unique(("storyboard", n, id));
        let edit = if rows == 1 { egui::TextEdit::singleline(&mut now) } else { egui::TextEdit::multiline(&mut now).desired_rows(rows) };
        let r = ui.add(edit.id(box_id).desired_width(f32::INFINITY).char_limit(1500));
        let r = crate::widgets::accessible_name(r, title);
        cx.seen(ui, &format!("scene.{n}.{id}"), &r, title);
        typed(&r, &format!("{n}.{id}"), d, cx, || with(&|s| set(s, now.clone())));
    };
    if let Picture::Website { address } = &scene.picture {
        field("address", tl!("Address of the website"), address, 1, &|s, v| s.picture = Picture::Website { address: v }, ui, cx);
    }
    field("words", tl!("What the voice says"), &scene.words, 2, &|s, v| s.words = v, ui, cx);
    let shows = if site { tl!("What to press and scroll to") } else { tl!("What is seen") };
    field("shows", shows, &scene.shows, 3, &|s, v| s.shows = v, ui, cx);
    ui.add_space(6.0);
    let count = story.board.scenes.len();
    ui.horizontal(|ui| {
        let press = |id: &str, label: &str, can: bool, ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let r = ui.add_enabled(can, egui::Button::new(label));
            cx.seen(ui, &format!("scene.{n}.{id}"), &r, label);
            r.clicked()
        };
        if press("up", tl!("Move up"), n > 0, ui, cx) {
            moved(story, n, n.saturating_sub(1), d, cx);
        }
        if press("down", tl!("Move down"), n + 1 < count, ui, cx) {
            moved(story, n, n + 1, d, cx);
        }
        if press("remove", tl!("Remove"), count > 1, ui, cx) {
            let mut next = story.clone();
            next.board.scenes.remove(n);
            d.open = None;
            d.left.clear();
            d.faces.clear();
            cx.action = Some(Action::Keep(next, None));
        }
    });
}

/// Take in the newest small picture of each scene.
fn faces(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(maker) = app.ui.explainer.maker.clone() else { return };
    for (n, seen) in maker.borrow().seen() {
        let faces = &mut app.ui.explainer.faces;
        if faces.get(&n).is_some_and(|(at, _)| *at == seen.at) {
            continue;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([seen.width, seen.height], &seen.rgba);
        faces.insert(n, (seen.at, ctx.load_texture(format!("storyboard-{n}"), image, egui::TextureOptions::LINEAR)));
    }
}
