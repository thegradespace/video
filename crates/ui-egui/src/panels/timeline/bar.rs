//! Gradespace Video: the editing bar over (or under) the Timeline: the everyday tools, the cutting
//! buttons, snapping and linking, and the zoom controls. Every button runs a command that also has a
//! menu item or a shortcut, which its tip shows. `EditBar` says where the bar sits.

use egui::{Align2, Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};
use filmcraft_project::Sequence;
use serde_json::json;

use super::layout::{Layout, min_pps, zoom_about};
use crate::FilmcraftApp;
use crate::dock::{EditBar, LayoutExt as _, PanelKind};
use crate::icons::{self, Icon};
use crate::state::Tool;
use crate::theme::Tokens;

/// The bar's height.
pub(super) const HEIGHT: f32 = 44.0;
/// A panel lower than this shows no bar: the tracks need the room.
const MIN_PANEL_H: f32 = 190.0;
const BUTTON: f32 = 32.0;
const GAP: f32 = 4.0;
const SLIDER_W: f32 = 130.0;
/// The most the slider zooms in to, in points a second; the zoom keys go further.
const SLIDER_MAX_PPS: f64 = 1200.0;

/// The tools the bar shows; the rest are in its "More tools" menu.
const TOOLS: [Tool; 6] = [Tool::Selection, Tool::TrackSelectForward, Tool::Razor, Tool::Slip, Tool::Hand, Tool::Type];

/// The cutting buttons: command, icon, name and what they do.
fn cuts() -> [(&'static str, Icon, &'static str, &'static str); 4] {
    [
        ("sequence.addEdit", Icon::Split, tl!("Split"), tl!("Split the clips at the playhead")),
        ("trim.ripplePrevious", Icon::TrimStart, tl!("Trim start"), tl!("Cut away everything before the playhead")),
        ("trim.rippleNext", Icon::TrimEnd, tl!("Trim end"), tl!("Cut away everything after the playhead")),
        ("edit.rippleDelete", Icon::CloseGap, tl!("Delete and close gap"), tl!("Delete the chosen clip and close the gap")),
    ]
}

/// What fits in a bar `width` points wide.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    names: bool,
    slider: bool,
    tools: bool,
}

/// Splits the Timeline's `rect` into the bar's strip, if it has one, and the rest.
pub(super) fn split(rect: Rect, place: EditBar) -> (Option<Rect>, Rect) {
    if place == EditBar::Hidden || rect.height() < MIN_PANEL_H {
        return (None, rect);
    }
    let (mut bar, mut rest) = (rect, rect);
    if place == EditBar::Below {
        bar.min.y = rect.max.y - HEIGHT;
        rest.max.y = bar.min.y;
    } else {
        bar.max.y = rect.min.y + HEIGHT;
        rest.min.y = bar.max.y;
    }
    (Some(bar), rest)
}

fn name_width(ui: &egui::Ui, name: &str) -> f32 {
    ui.painter().layout_no_wrap(name.to_owned(), Tokens::semibold(12.5), Color32::WHITE).size().x
}

/// A button's tip: what it does and its shortcut.
fn tip(app: &FilmcraftApp, text: &str, command: &str) -> String {
    match app.session.shortcuts.primary(command) {
        Some(keys) => format!("{text} ({})", crate::menus::shortcut_text(&keys)),
        None => text.to_owned(),
    }
}

/// Why `command` can't run now.
fn refusal(app: &FilmcraftApp, command: &str) -> Option<String> {
    filmcraft_engine::find_command(command).and_then(|c| (c.enabled)(&app.session).err()).map(|e| e.to_string())
}

/// One button: its icon, and its name beside it when `name` is given. `on` fills it (a tool in use), `lit`
/// colours its icon (a setting that is on), and a dimmed button says in its tip why it can't run.
struct Button<'a> {
    id: &'a str,
    icon: Icon,
    name: Option<&'a str>,
    tip: String,
    on: bool,
    lit: bool,
    refused: Option<String>,
}

fn button(app: &mut FilmcraftApp, ui: &egui::Ui, r: Rect, b: Button<'_>) -> Response {
    let t = app.tokens;
    let label = b.name.map_or_else(|| b.tip.clone(), str::to_owned);
    let resp = ui.interact(r, egui::Id::unique(("edit-bar", b.id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, b.refused.is_none(), b.on || b.lit, &label));
    app.auto.add_response(b.id, &resp, &label);
    let p = ui.painter();
    if b.on {
        p.rect_filled(r, 7.0, t.accent);
    } else if resp.is_pointer_button_down_on() && b.refused.is_none() {
        p.rect_filled(r, 7.0, t.pressed);
    } else if resp.hovered() && b.refused.is_none() {
        p.rect_filled(r, 7.0, t.hover);
    }
    let ink = if b.on {
        Color32::WHITE
    } else if b.refused.is_some() {
        t.text_faint
    } else if b.lit {
        t.hot_text
    } else {
        t.text
    };
    let at = if b.name.is_some() { pos2(r.min.x + 17.0, r.center().y) } else { r.center() };
    icons::paint(p, Rect::from_center_size(at, vec2(18.0, 18.0)), b.icon, ink);
    if let Some(name) = b.name {
        p.text(pos2(r.min.x + 31.0, r.center().y), Align2::LEFT_CENTER, name, Tokens::semibold(12.5), ink);
    }
    if resp.has_focus() {
        p.rect_stroke(r, 7.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
    }
    let text = match &b.refused {
        Some(why) => format!("{}\n{why}", b.tip),
        None => b.tip,
    };
    resp.on_hover_text(text)
}

/// Run `command`, or say in the status bar why it can't.
fn run(app: &mut FilmcraftApp, ui: &egui::Ui, command: &str) {
    if let Err(e) = crate::menus::invoke(app, ui.ctx(), command, json!({})) {
        app.ui.status = e;
    }
}

/// The four cutting buttons from `x`; returns where they end.
fn cut_buttons(app: &mut FilmcraftApp, ui: &egui::Ui, mut x: f32, y: f32, names: bool, prefix: &str) -> f32 {
    for (command, icon, name, what) in cuts() {
        let w = if names { 39.0 + name_width(ui, name) } else { BUTTON };
        let r = Rect::from_min_size(pos2(x, y - BUTTON / 2.0), vec2(w, BUTTON));
        let b = Button {
            id: &format!("{prefix}.{command}"),
            icon,
            name: names.then_some(name),
            tip: tip(app, what, command),
            on: false,
            lit: false,
            refused: refusal(app, command),
        };
        if button(app, ui, r, b).clicked() {
            run(app, ui, command);
        }
        x += w + GAP;
    }
    x
}

fn cuts_width(ui: &egui::Ui, names: bool) -> f32 {
    cuts().iter().map(|(_, _, name, _)| GAP + if names { 39.0 + name_width(ui, name) } else { BUTTON }).sum()
}

/// The bar's width with what `fit` keeps.
fn width_of(ui: &egui::Ui, fit: Fit, cuts: bool) -> f32 {
    let step = BUTTON + GAP;
    let tools = if fit.tools { step * (TOOLS.len() as f32 + 1.0) + 13.0 } else { 0.0 };
    let cutting = if cuts { cuts_width(ui, fit.names) + 13.0 } else { 0.0 };
    // snap, link; zoom to clip, −, +, Fit
    let rest = step * 2.0 + step * 3.0 + 46.0 + 24.0 + if fit.slider { SLIDER_W + 12.0 } else { 0.0 };
    tools + cutting + rest
}

/// Draw the bar in `bar`.
pub(super) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, bar: Rect, seq: &Sequence, place: EditBar, names: bool) {
    let t = app.tokens;
    ui.painter().rect_filled(bar, 0.0, t.panel_bg);
    let edge = if place == EditBar::Below { bar.min.y } else { bar.max.y };
    ui.painter().hline(bar.x_range(), edge, Stroke::new(1.0, t.separator));
    // under the Timeline the cutting buttons float by the chosen clip instead
    let with_cuts = place != EditBar::Below;
    // the Tools panel already shows the tools
    let tools = !app.ui.dock.is_visible(PanelKind::Tools);
    let fits = [
        Fit { names, slider: true, tools },
        Fit { names: false, slider: true, tools },
        Fit { names: false, slider: false, tools },
        Fit { names: false, slider: false, tools: false },
    ];
    let fit = fits.into_iter().find(|f| width_of(ui, *f, with_cuts) <= bar.width()).unwrap_or(fits[3]);
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(bar));
    let y = bar.center().y;
    let step = BUTTON + GAP;
    let mut x = bar.min.x + 8.0;
    let square = |x: f32| Rect::from_min_size(pos2(x, y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
    let rule = |ui: &egui::Ui, x: f32| ui.painter().vline(x + 2.0, y - 11.0..=y + 11.0, Stroke::new(1.0, t.separator));
    if fit.tools {
        for tool in TOOLS {
            let label = app.ui.language.tr(tool.label()).to_owned();
            let b = Button {
                id: &format!("bar.tool.{tool:?}"),
                icon: tool.icon(),
                name: None,
                tip: tool.command_id().map_or_else(|| label.clone(), |id| tip(app, &label, id)),
                on: app.ui.tool == tool,
                lit: false,
                refused: None,
            };
            if button(app, ui, square(x), b).clicked() {
                app.ui.tool = tool;
            }
            x += step;
        }
        more_tools(app, ui, square(x));
        x += step;
        rule(ui, x);
        x += 9.0 + GAP;
    }
    if with_cuts {
        x = cut_buttons(app, ui, x, y, fit.names, "bar");
        rule(ui, x);
        x += 9.0 + GAP;
    }
    for (id, icon, on, what, command) in [
        ("timeline.toggle.snap", Icon::Magnet, app.session.state.snapping, tl!("Snap clips to each other"), "sequence.snap"),
        ("timeline.toggle.linked", Icon::Link, app.session.state.linked_selection, tl!("Move a clip and its sound together"), "sequence.linkedSelection"),
    ] {
        let b = Button { id, icon, name: None, tip: tip(app, what, command), on: false, lit: on, refused: None };
        if button(app, ui, square(x), b).clicked()
            && let Err(e) = app.session.execute(command, json!({}))
        {
            app.ui.status = e.to_string();
        }
        x += step;
    }
    zoom_controls(app, ui, bar, seq, fit.slider);
    ui.set_clip_rect(clip);
}

/// The menu of the tools the bar has no button for; it lights up while one of them is in use.
fn more_tools(app: &mut FilmcraftApp, ui: &egui::Ui, r: Rect) {
    let rest = || Tool::ALL.into_iter().filter(|tool| !TOOLS.contains(tool));
    let current = rest().find(|tool| *tool == app.ui.tool);
    let b = Button {
        id: "bar.tools.more",
        icon: current.map_or(Icon::ChevronDown, Tool::icon),
        name: None,
        tip: match current {
            Some(tool) => format!("{}: {}", tl!("More tools"), app.ui.language.tr(tool.label())),
            None => tl!("More tools").to_owned(),
        },
        on: current.is_some(),
        lit: false,
        refused: None,
    };
    let resp = button(app, ui, r, b);
    egui::Popup::menu(&resp).show(|ui| {
        for tool in rest() {
            let label = app.ui.language.tr(tool.label()).to_owned();
            let text = tool.command_id().map_or_else(|| label.clone(), |id| tip(app, &label, id));
            let (row, resp) = ui.allocate_exact_size(vec2(230.0, 28.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, app.ui.tool == tool, &text));
            let t = app.tokens;
            if app.ui.tool == tool {
                ui.painter().rect_filled(row, 5.0, t.accent);
            } else if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(row, 5.0, t.hover);
            }
            let ink = if app.ui.tool == tool { Color32::WHITE } else { t.text };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(row.min.x + 16.0, row.center().y), vec2(17.0, 17.0)), tool.icon(), ink);
            ui.painter().text(pos2(row.min.x + 34.0, row.center().y), Align2::LEFT_CENTER, &text, Tokens::ui(12.5), ink);
            app.auto.add_response(&format!("bar.tools.{tool:?}"), &resp, &label);
            if resp.clicked() {
                app.ui.tool = tool;
                ui.close();
            }
        }
    });
}

/// Where the slider's knob is for `pps`: even steps along it zoom by even factors.
fn slider_at(pps: f64, floor: f64) -> f64 {
    let top = SLIDER_MAX_PPS.max(floor * 2.0);
    ((pps / floor).ln() / (top / floor).ln()).clamp(0.0, 1.0)
}

fn slider_pps(at: f64, floor: f64) -> f64 {
    floor * (SLIDER_MAX_PPS.max(floor * 2.0) / floor).powf(at.clamp(0.0, 1.0))
}

/// Zoom to the chosen clip, −, the slider, + and Fit, from the bar's right end.
fn zoom_controls(app: &mut FilmcraftApp, ui: &egui::Ui, bar: Rect, seq: &Sequence, slider: bool) {
    let t = app.tokens;
    let y = bar.center().y;
    let mut right = bar.max.x - 8.0;
    let mut take = |w: f32| {
        let r = Rect::from_min_max(pos2(right - w, y - BUTTON / 2.0), pos2(right, y + BUTTON / 2.0));
        right -= w + GAP;
        r
    };
    let (fit, plus) = (take(46.0), take(BUTTON));
    let track = slider.then(|| take(SLIDER_W + 8.0).shrink2(vec2(8.0, 0.0)));
    let (minus, clip) = (take(BUTTON), take(BUTTON));

    let chosen = (app.session.state.selection.is_empty()).then(|| tl!("Choose a clip first").to_owned());
    let b = Button {
        id: "bar.zoom.clip",
        icon: Icon::ZoomClip,
        name: None,
        tip: tip(app, tl!("Zoom to the chosen clip"), "view.zoomToClip"),
        on: false,
        lit: false,
        refused: chosen,
    };
    if button(app, ui, clip, b).clicked() {
        run(app, ui, "view.zoomToClip");
    }
    for (id, icon, what, command, r) in
        [("bar.zoom.out", Icon::ZoomOut, tl!("Zoom out"), "view.zoomOut", minus), ("bar.zoom.in", Icon::ZoomIn, tl!("Zoom in"), "view.zoomIn", plus)]
    {
        let b = Button { id, icon, name: None, tip: tip(app, what, command), on: false, lit: false, refused: None };
        if button(app, ui, r, b).clicked() {
            run(app, ui, command);
        }
    }
    let resp = ui.interact(fit, egui::Id::unique(("edit-bar", "fit")), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Fit"));
    app.auto.add_response("bar.zoom.fit", &resp, "Fit");
    if resp.hovered() {
        ui.painter().rect_filled(fit, 7.0, t.hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(fit, 7.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
    }
    ui.painter().text(fit.center(), Align2::CENTER_CENTER, tl!("Fit"), Tokens::semibold(12.5), t.text);
    let resp = resp.on_hover_text(tip(app, tl!("Fit the whole film in view"), "view.zoomToSequence"));
    if resp.clicked() {
        run(app, ui, "view.zoomToSequence");
    }

    let Some(track) = track else { return };
    let width = app.last_timeline_width;
    let seconds = seq.duration().seconds();
    let floor = min_pps(seconds, width).max(1e-6);
    let resp = ui.interact(track, egui::Id::unique(("edit-bar", "slider")), Sense::click_and_drag());
    let at = slider_at(app.ui.timeline.target_pps, floor);
    resp.widget_info(|| egui::WidgetInfo::slider(true, at * 100.0, "Timeline zoom"));
    app.auto.add_response("bar.zoom.slider", &resp, "Timeline zoom");
    let mut to = None;
    if (resp.clicked() || resp.dragged())
        && let Some(p) = resp.interact_pointer_pos()
    {
        to = Some(f64::from((p.x - track.min.x) / track.width()));
    } else if resp.has_focus() {
        // the arrow keys nudge a focused slider
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() });
        });
        let steps = ui.input(|i| f64::from(i.num_presses(egui::Key::ArrowRight) as i32 - i.num_presses(egui::Key::ArrowLeft) as i32));
        to = (steps != 0.0).then_some(at + steps * 0.05);
    }
    if let Some(to) = to {
        let factor = slider_pps(to, floor) / app.ui.timeline.target_pps;
        let playhead = app.session.playhead().seconds();
        let v = &mut app.ui.timeline;
        zoom_about(v, factor, playhead, width, seconds);
        // under the pointer the view keeps up with the knob
        (v.pps, v.scroll) = (v.target_pps, v.target_scroll);
    }
    let at = slider_at(app.ui.timeline.target_pps, floor) as f32;
    let p = ui.painter();
    let line = Rect::from_center_size(track.center(), vec2(track.width(), 4.0));
    p.rect_filled(line, 2.0, t.control_border);
    let knob = pos2(track.min.x + at * track.width(), y);
    p.rect_filled(Rect::from_min_max(line.min, pos2(knob.x, line.max.y)), 2.0, t.focus);
    p.circle_filled(knob, if resp.hovered() || resp.dragged() { 7.5 } else { 6.5 }, t.hot_text);
    if resp.has_focus() {
        p.circle_stroke(knob, 10.0, Stroke::new(1.5, t.focus));
    }
    resp.on_hover_text(tl!("Timeline zoom"));
}

/// The cutting buttons by the chosen clip, for the layout with its bar under the Timeline. They hide while
/// something is dragged.
pub(super) fn floating_cuts(app: &mut FilmcraftApp, ui: &egui::Ui, seq: &Sequence, layout: &Layout) {
    if app.tl.drag.is_some() || app.tl.pressed.is_some() || app.playback.playing {
        return;
    }
    let content = layout.content;
    let Some(clip) = layout.rows.iter().find_map(|row| {
        let track = seq.track(row.track)?;
        let item = track.items.iter().find(|item| app.session.state.selection.contains(&item.id))?;
        let r = Rect::from_x_y_ranges(layout.x_of(item.start)..=layout.x_of(item.end()), row.rect.y_range()).intersect(content);
        (r.width() > 4.0 && r.height() > 4.0).then_some(r)
    }) else {
        return;
    };
    let mut names = true;
    let mut size = vec2(cuts_width(ui, true) + 12.0, BUTTON + 12.0);
    if size.x > content.width() - 16.0 {
        names = false;
        size.x = cuts_width(ui, false) + 12.0;
    }
    if size.x > content.width() || size.y > content.height() {
        return;
    }
    let x = (clip.center().x - size.x / 2.0).clamp(content.min.x + 4.0, (content.max.x - size.x - 4.0).max(content.min.x + 4.0));
    let below = clip.max.y + 8.0;
    let y = if below + size.y <= content.max.y { below } else { (clip.min.y - size.y - 8.0).max(content.min.y) };
    let frame = Rect::from_min_size(pos2(x, y), size);
    egui::Area::new(egui::Id::unique("edit-bar-floating")).order(egui::Order::Middle).fixed_pos(frame.min).constrain(false).show(ui.ctx(), |ui| {
        let t = app.tokens;
        ui.allocate_rect(frame, Sense::click());
        let p = ui.painter();
        p.add(egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(frame, CornerRadius::same(10)));
        p.rect_filled(frame, 10.0, t.control_surface);
        p.rect_stroke(frame, 10.0, Stroke::new(1.0, t.control_border), StrokeKind::Inside);
        cut_buttons(app, ui, frame.min.x + 6.0, frame.center().y, names, "float");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slider_reads_back_the_zoom_it_sets_and_covers_its_whole_travel() {
        for floor in [0.01, 1.5, 900.0, 5000.0] {
            assert_eq!(slider_at(floor, floor), 0.0);
            for at in [0.0, 0.25, 0.5, 1.0] {
                assert!((slider_at(slider_pps(at, floor), floor) - at).abs() < 1e-9, "{at} at floor {floor}");
            }
        }
        // further in than the slider goes, the knob rests at its end
        assert_eq!(slider_at(24_000.0, 1.5), 1.0);
    }

    #[test]
    fn a_low_panel_keeps_its_tracks_and_shows_no_bar() {
        let low = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 150.0));
        assert_eq!(split(low, EditBar::Above), (None, low));
        let high = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));
        assert_eq!(split(high, EditBar::Hidden), (None, high));
        for place in [EditBar::Above, EditBar::Below] {
            let (bar, rest) = split(high, place);
            assert_eq!(bar.unwrap().height() + rest.height(), 400.0);
        }
    }
}
