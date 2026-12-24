//! Sound Desk: the sound tracks as the channels of a mixing desk.
//!
//! Every channel has its gain, low cut, three-band EQ, compressor, reverb and pan in view over its mute, solo,
//! fader and meter. Clicking a channel's name (or double-clicking the channel) opens it on the left with large
//! knobs, the EQ curve to drag, noise reduction and de-essing, and leaves the others as faders. The reverb the
//! channels share and the Main fader, with its loudness and limiter, are at the right.
//!
//! The knobs are `desk.*` commands ([`filmcraft_engine::desk`]); faders and pan are the Track Mixer's own.
//!
//! Automation ids: `desk.<A1|S1>.<control|pan|fader|mute|solo|sound|name|meter>`, the opened channel's
//! `desk.channel.<control|pan|sound|save|name|back|curve|node.<band>>`, `desk.reverb.<preset|length|warmth>` and
//! `desk.main.<loudness|limiter|fader|meter>`.

use std::collections::HashMap;

use egui::{Align2, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};
use filmcraft_engine::desk::{self, Control};
use filmcraft_engine::mixer::strip_label;
use filmcraft_project::mixer::{FADER_MIN_DB, LANE_MUTE, LANE_PAN, LANE_VOLUME, MASTER_STRIP};
use filmcraft_project::{Sequence, Track, TrackId};
use filmcraft_time::Tick;
use serde_json::{Value, json};

use super::mixer::{db_text, db_to_pos, poll_meters, pos_to_db, run_actions, strip_scroll};
use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::theme::{ThemeKind, Tokens};

/// Room between strips.
const GAP: f32 = 6.0;
/// Heights of a row of small knobs and of large ones, with their texts.
const ROW: f32 = 56.0;
const BIG_ROW: f32 = 94.0;
/// The shortest strip that shows every knob; a shorter panel shows pan, mute, solo and the fader.
const FULL_H: f32 = 34.0 + 4.0 * ROW + 28.0 + 90.0 + 46.0;
const NAME_H: f32 = 24.0;

const MUTED: Color32 = Color32::from_rgb(0xc0, 0x3f, 0x2c);
const SOLOED: Color32 = Color32::from_rgb(0xf0, 0xd8, 0x4f);

/// What a knob's colour says it works on.
#[derive(Clone, Copy)]
enum Hue {
    Gain,
    Cut,
    Eq,
    Dynamics,
    Reverb,
}

fn hue(t: &Tokens, h: Hue) -> Color32 {
    let light = t.kind == ThemeKind::Light;
    let (r, g, b) = match (h, light) {
        (Hue::Gain, false) => (0xe8, 0x7a, 0x63),
        (Hue::Gain, true) => (0xb3, 0x3f, 0x28),
        (Hue::Cut, false) => (0xc9, 0xc9, 0xc9),
        (Hue::Cut, true) => (0x4a, 0x4a, 0x4a),
        (Hue::Eq, false) => (0x3b, 0xc9, 0xdb),
        (Hue::Eq, true) => (0x0b, 0x72, 0x85),
        (Hue::Dynamics, false) => (0xe3, 0xb0, 0x4b),
        (Hue::Dynamics, true) => (0x8a, 0x5a, 0x00),
        (Hue::Reverb, false) => (0x6e, 0xa8, 0xff),
        (Hue::Reverb, true) => (0x2f, 0x62, 0xc4),
    };
    Color32::from_rgb(r, g, b)
}

fn control_hue(c: Control) -> Hue {
    match c {
        Control::Gain => Hue::Gain,
        Control::LowCut => Hue::Cut,
        Control::Comp | Control::DeEss | Control::Noise => Hue::Dynamics,
        Control::Reverb => Hue::Reverb,
        _ => Hue::Eq,
    }
}

/// A control's name on the desk, and what it does.
fn words(c: Control) -> (&'static str, &'static str) {
    match c {
        Control::Gain => (tl!("Gain"), tl!("How loud the channel comes in, before everything else")),
        Control::LowCut => (tl!("Low cut"), tl!("Takes out rumble and handling noise below this pitch")),
        Control::Low => (tl!("Low"), tl!("Bass: warmth, or boom when there is too much")),
        Control::Mid => (tl!("Mid"), tl!("The body of the sound. A little less can clear a muddy voice")),
        Control::High => (tl!("High"), tl!("Treble: clearness and air")),
        Control::Comp => (tl!("Comp"), tl!("Compressor: evens out loud and quiet parts")),
        Control::DeEss => (tl!("De-ess"), tl!("Softens sharp S sounds")),
        Control::Noise => (tl!("Noise"), tl!("Takes away steady hiss and hum. Too much makes a voice sound watery")),
        Control::Reverb => (tl!("Reverb"), tl!("How much of the channel goes to the shared reverb")),
        Control::LowFreq | Control::MidFreq | Control::HighFreq => (tl!("Frequency"), ""),
    }
}

fn hz(v: f64) -> String {
    if v >= 1000.0 { format!("{:.1} kHz", v / 1000.0) } else { format!("{v:.0} Hz") }
}

fn value_text(c: Control, v: f64) -> String {
    match c {
        Control::LowCut if v <= desk::LOW_CUT_OFF => tl!("Off").into(),
        Control::LowCut | Control::LowFreq | Control::MidFreq | Control::HighFreq => hz(v),
        Control::Comp | Control::DeEss | Control::Noise if v < 0.5 => tl!("Off").into(),
        Control::Comp | Control::DeEss | Control::Noise => format!("{v:.0}%"),
        Control::Reverb if v <= FADER_MIN_DB => tl!("Off").into(),
        _ if v.abs() < 0.05 => "0 dB".into(),
        _ => format!("{v:+.1} dB"),
    }
}

/// Where a value sits on its knob, 0 … 1: by pitch for frequencies, by the fader's law for the reverb.
fn to_pos(c: Control, v: f64) -> f32 {
    let (lo, hi, _) = c.range();
    match c {
        Control::LowCut | Control::LowFreq | Control::MidFreq | Control::HighFreq => ((v / lo).ln() / (hi / lo).ln()) as f32,
        Control::Reverb => db_to_pos(v) / db_to_pos(hi),
        _ => ((v - lo) / (hi - lo)) as f32,
    }
}

fn from_pos(c: Control, p: f32) -> f64 {
    let (lo, hi, _) = c.range();
    let p = p.clamp(0.0, 1.0);
    match c {
        _ if p <= 0.0 => lo,
        _ if p >= 1.0 => hi,
        Control::LowCut | Control::LowFreq | Control::MidFreq | Control::HighFreq => lo * (hi / lo).powf(f64::from(p)),
        Control::Reverb => pos_to_db(p * db_to_pos(hi)),
        _ => lo + (hi - lo) * f64::from(p),
    }
}

/// One line of text in `width`, cut with "…".
fn line(ui: &egui::Ui, at: Pos2, align: Align2, text: &str, font: egui::FontId, col: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, col);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let g = ui.painter().layout_job(job);
    ui.painter().galley(align.anchor_size(at, g.size()).min, g, col);
}

// ------------------------------------------------------------------------------------- knob

struct Knob<'a> {
    id: &'a str,
    /// Turned from here, 0 … 1; `middle` draws its arc from the top instead of the left.
    pos: f32,
    middle: bool,
    label: &'a str,
    value: &'a str,
    tip: &'a str,
    col: Color32,
    big: bool,
}

/// The element just registered, cut to what shows of it: a strip half scrolled away is partly under Main, and a click
/// there is Main's.
fn only_seen(app: &mut FilmcraftApp, ui: &egui::Ui) {
    let Some(e) = app.auto.elements.last_mut() else { return };
    let [x, y, w, h] = e.rect;
    let r = Rect::from_min_size(pos2(x, y), vec2(w, h)).intersect(ui.clip_rect());
    if r.is_positive() {
        e.rect = [r.min.x, r.min.y, r.width(), r.height()];
    } else {
        app.auto.elements.pop();
    }
}

/// What was done to a knob this frame.
#[derive(Default)]
struct Turn {
    to: Option<f32>,
    reset: bool,
    let_go: bool,
    started: bool,
}

/// A knob in `cell` (its texts below it). Drag up or right to turn it, slower with Command; double-click puts it
/// back; the arrow keys turn it when it has the focus.
fn knob(app: &mut FilmcraftApp, ui: &egui::Ui, cell: Rect, k: &Knob<'_>) -> Turn {
    let t = app.tokens;
    let r = if k.big { 21.0 } else { 14.0 };
    let c = pos2(cell.center().x, cell.min.y + r + 6.0);
    let hit = Rect::from_center_size(c, vec2((r * 2.0 + 14.0).min(cell.width()), r * 2.0 + 12.0));
    let resp = ui.interact(hit, egui::Id::unique(("desk-knob", k.id)), Sense::click_and_drag());
    resp.widget_info(|| {
        let mut w = egui::WidgetInfo::slider(true, f64::from(k.pos), k.label);
        w.current_text_value = Some(k.value.to_owned());
        w
    });
    app.auto.add(k.id, hit, &format!("{} {}", k.label, k.value));
    only_seen(app, ui);
    let hot = resp.hovered() || resp.dragged() || resp.has_focus();
    let at = |p: f32, r: f32| {
        let a = (135.0 + 270.0 * p).to_radians();
        c + vec2(a.cos(), a.sin()) * r
    };
    let arc = |a: f32, b: f32| -> Vec<Pos2> {
        let n = ((b - a).abs() * 40.0).ceil().max(1.0) as usize;
        (0..=n).map(|i| at(a + (b - a) * i as f32 / n as f32, r + 4.0)).collect()
    };
    let p = ui.painter();
    p.add(egui::Shape::line(arc(0.0, 1.0), Stroke::new(2.5, t.control_border)));
    let from = if k.middle { 0.5 } else { 0.0 };
    if (k.pos - from).abs() > 0.004 {
        p.add(egui::Shape::line(arc(from.min(k.pos), from.max(k.pos)), Stroke::new(2.5, k.col)));
    }
    p.circle(c, r, if hot { t.hover } else { t.control_handle_bg }, Stroke::new(1.0, if resp.has_focus() { t.focus } else { t.control_handle_dim }));
    p.line_segment([at(k.pos, r * 0.3), at(k.pos, r * 0.86)], Stroke::new(2.5, k.col));
    let w = cell.width() - 2.0;
    let y = c.y + r + if k.big { 15.0 } else { 13.0 };
    if k.big {
        line(ui, pos2(c.x, y), Align2::CENTER_CENTER, k.label, Tokens::ui(12.0), t.text, w);
        line(ui, pos2(c.x, y + 15.0), Align2::CENTER_CENTER, k.value, Tokens::ui(12.0), t.hot_text, w);
    } else {
        // one line: the name, or the value while it is in hand
        let (text, col) = if hot { (k.value, t.hot_text) } else { (k.label, t.text_dim) };
        line(ui, pos2(c.x, y), Align2::CENTER_CENTER, text, Tokens::ui(11.0), col, w);
    }
    let mut turn = Turn { started: resp.drag_started(), let_go: resp.drag_stopped(), reset: resp.double_clicked(), to: None };
    if resp.dragged() {
        let d = resp.drag_delta();
        let fine = if ui.input(|i| i.modifiers.command) { 0.1 } else { 1.0 };
        let to = (k.pos + (d.x - d.y) / 160.0 * fine).clamp(0.0, 1.0);
        turn.to = (to != k.pos).then_some(to);
    } else if resp.has_focus() {
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
        let steps = ui.input_mut(|i| {
            let mut n = |key| i.count_and_consume_key(egui::Modifiers::NONE, key) as f32;
            n(egui::Key::ArrowUp) + n(egui::Key::ArrowRight) - n(egui::Key::ArrowDown) - n(egui::Key::ArrowLeft)
        });
        if steps != 0.0 {
            turn.to = Some((k.pos + steps * 0.02).clamp(0.0, 1.0));
            turn.let_go = true;
        }
    }
    if !resp.dragged() {
        resp.on_hover_text(format!("{}: {}\n{}", k.label, k.value, tl!("Drag up or down. Double-click to put it back.")).trim().to_owned() + &tip_line(k.tip));
    }
    turn
}

fn tip_line(tip: &str) -> String {
    if tip.is_empty() { String::new() } else { format!("\n{tip}") }
}

// ------------------------------------------------------------------------------------- desk

struct Desk<'a> {
    t: Tokens,
    seq: &'a Sequence,
    now: Tick,
    acts: Vec<(String, Value)>,
}

impl Desk<'_> {
    fn act(&mut self, id: &str, p: Value) {
        self.acts.push((id.to_owned(), p));
    }
}

/// Keep where the undo history stood when a drag began, and go back there when Escape ends it.
fn drag_undo(app: &mut FilmcraftApp, ui: &egui::Ui, turn: &Turn) {
    let id = egui::Id::unique("desk-drag-mark");
    if turn.started {
        let mark = app.session.undo_mark();
        ui.data_mut(|d| d.insert_temp(id, mark));
    }
    if turn.let_go
        && crate::framework::escape_pressed(ui.ctx())
        && let Some(mark) = ui.data(|d| d.get_temp::<filmcraft_engine::UndoMark>(id))
    {
        app.session.revert_to(mark);
    }
}

/// One of a channel's [`Control`]s.
fn control(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, c: Control, cell: Rect, prefix: &str) {
    // an opened channel has the large knobs
    let big = prefix == "desk.channel";
    let v = desk::value(&app.session, d.seq, tr, c, d.now);
    let neutral = c.range().2;
    let (label, tip) = words(c);
    let turn = knob(
        app,
        ui,
        cell,
        &Knob {
            id: &format!("{prefix}.{}", c.id()),
            pos: to_pos(c, v).clamp(0.0, 1.0),
            middle: matches!(c, Control::Gain | Control::Low | Control::Mid | Control::High),
            label,
            value: &value_text(c, v),
            tip,
            col: hue(&d.t, control_hue(c)),
            big,
        },
    );
    drag_undo(app, ui, &turn);
    if let Some(p) = turn.to {
        d.act("desk.set", json!({"strip": tr.id.0, "control": c.id(), "value": from_pos(c, p), "merge": true}));
    }
    if turn.reset && v != neutral {
        d.act("desk.set", json!({"strip": tr.id.0, "control": c.id(), "value": neutral}));
    }
    if turn.let_go {
        d.act("desk.release", json!({"strip": tr.id.0}));
    }
}

/// A strip's value on a mixer lane: held live, else as its automation plays it.
fn lane(app: &FilmcraftApp, tr: &Track, lane: &str, now: Tick) -> f64 {
    app.session.previews.live.get(tr.id, lane).map_or_else(|| tr.lane_value(lane, now), |o| o.value)
}

fn pan(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, cell: Rect, prefix: &str, big: bool) {
    let v = lane(app, tr, LANE_PAN, d.now);
    let value = match v {
        v if v.abs() < 0.5 => tl!("Centre").to_owned(),
        v if v < 0.0 => tlf!("Left {n}", n = format!("{:.0}", -v)),
        v => tlf!("Right {n}", n = format!("{v:.0}")),
    };
    let surround = d.seq.pans_51(tr.id);
    let tip = if surround { tl!("This channel feeds a 5.1 mix: place it in the Track Mixer") } else { tl!("Places the channel between left and right") };
    let k = Knob {
        id: &format!("{prefix}.pan"),
        pos: (v / 200.0 + 0.5) as f32,
        middle: true,
        label: tl!("Pan"),
        value: &value,
        tip,
        col: hue(&d.t, Hue::Cut),
        big,
    };
    let turn = knob(app, ui, cell, &k);
    let strip = tr.id.0;
    if let Some(p) = turn.to {
        // the middle is easy to find again
        let to = f64::from(p - 0.5) * 200.0;
        d.act("mixer.touch", json!({"strip": strip, "lane": LANE_PAN, "value": to, "time": d.now.0}));
    }
    if turn.let_go {
        d.act("mixer.release", json!({"strip": strip, "lane": LANE_PAN, "time": d.now.0}));
    }
    if turn.reset {
        d.act("mixer.setValue", json!({"strip": strip, "lane": LANE_PAN, "value": 0.0}));
    }
}

/// A button with a word or letter on it, filled with `on` when it is on.
fn button(app: &mut FilmcraftApp, ui: &egui::Ui, r: Rect, id: &str, text: &str, name: &str, on: Option<Color32>) -> Response {
    let t = app.tokens;
    let resp = ui.interact(r, egui::Id::unique(("desk-button", id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on.is_some(), name));
    app.auto.add_response(id, &resp, name);
    only_seen(app, ui);
    let p = ui.painter();
    let fill = on.unwrap_or(if resp.is_pointer_button_down_on() {
        t.pressed
    } else if resp.hovered() {
        t.hover
    } else {
        t.field_bg
    });
    p.rect_filled(r, 5.0, fill);
    let edge = if resp.has_focus() { Some(t.focus) } else { on.is_none().then_some(t.control_border) };
    if let Some(edge) = edge {
        p.rect_stroke(r, 5.0, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    let ink = match on {
        Some(c) if c == SOLOED => Color32::BLACK,
        Some(_) => Color32::WHITE,
        None => t.text,
    };
    line(ui, r.center(), Align2::CENTER_CENTER, text, Tokens::semibold(11.5), ink, r.width() - 6.0);
    resp
}

fn mute_solo(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, x: egui::Rangef, y: f32, id: &str) {
    let w = (x.span() - 6.0) / 2.0;
    let words = w > 40.0;
    let muted = lane(app, tr, LANE_MUTE, d.now) >= 0.5;
    let r = Rect::from_min_size(pos2(x.min, y), vec2(w, 22.0));
    let strip = tr.id.0;
    let text = if words { tl!("Mute") } else { "M" };
    if button(app, ui, r, &format!("{id}.mute"), text, tl!("Mute"), muted.then_some(MUTED)).on_hover_text(tl!("Silence this channel")).clicked() {
        if app.session.mixrec.active() && tr.mixer.mode.writes() {
            d.act("mixer.touch", json!({"strip": strip, "lane": LANE_MUTE, "value": if muted { 0.0 } else { 1.0 }, "time": d.now.0}));
            d.act("mixer.release", json!({"strip": strip, "lane": LANE_MUTE, "time": d.now.0}));
        } else {
            d.act("mixer.setStrip", json!({"strip": strip, "muted": !tr.muted}));
        }
    }
    let text = if words { tl!("Solo") } else { "S" };
    let r = r.translate(vec2(w + 6.0, 0.0));
    if button(app, ui, r, &format!("{id}.solo"), text, tl!("Solo"), tr.solo.then_some(SOLOED)).on_hover_text(tl!("Hear only this channel")).clicked() {
        d.act("mixer.setStrip", json!({"strip": strip, "solo": !tr.solo}));
    }
}

/// The meter: bars in segments, as on a desk.
fn meter(app: &mut FilmcraftApp, ui: &egui::Ui, r: Rect, m: &[[f32; 2]], channels: usize, id: &str) {
    let t = app.tokens;
    let n = m.len().max(channels).max(1);
    let gap = if n > 2 { 1.0 } else { 2.0 };
    let w = (r.width() - gap * (n as f32 - 1.0)) / n as f32;
    let mut loudest = -90f32;
    for c in 0..n {
        let v = m.get(c).copied().unwrap_or([-90.0; 2]);
        loudest = loudest.max(v[0]);
        let bar = Rect::from_min_size(pos2(r.min.x + c as f32 * (w + gap), r.min.y), vec2(w, r.height()));
        ui.painter().rect_filled(bar, 1.0, t.meter_bg);
        crate::widgets::meter_bar(ui.painter(), bar, v[0], v[1], &t);
        let mut y = bar.max.y - 4.0;
        while y > bar.min.y {
            ui.painter().hline(bar.x_range(), y, Stroke::new(1.0, t.meter_bg));
            y -= 5.0;
        }
    }
    app.auto.add(id, r, &format!("Level {loudest:.1} dB"));
    only_seen(app, ui);
}

/// The fader, its scale and the meter beside it, with its value under them.
fn fader(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, area: Rect, m: &[[f32; 2]], id: &str) {
    let t = d.t;
    let v = lane(app, tr, LANE_VOLUME, d.now);
    let main = tr.id == MASTER_STRIP;
    let (cap, meter_w) = if main { (vec2(34.0, 22.0), 26.0) } else { (vec2(28.0, 20.0), 14.0) };
    let value_y = area.max.y - 8.0;
    let x = area.center().x - if main { 14.0 } else { 6.0 };
    let track = Rect::from_min_max(pos2(x - 2.0, area.min.y + cap.y / 2.0), pos2(x + 2.0, area.max.y - 20.0 - cap.y / 2.0));
    if track.height() < 20.0 {
        return;
    }
    let y_of = |db: f64| track.max.y - db_to_pos(db) * track.height();
    let marks: &[f64] = if track.height() > 130.0 { &[15.0, 6.0, 0.0, -6.0, -12.0, -20.0, -30.0, -40.0] } else { &[15.0, 0.0, -12.0, -30.0] };
    for db in marks {
        let y = y_of(*db);
        let unity = *db == 0.0;
        let col = if unity { t.text } else { t.text_dim };
        ui.painter().hline(x - 13.0..=x - 6.0, y, Stroke::new(1.0, col));
        ui.painter().text(pos2(x - 17.0, y), Align2::RIGHT_CENTER, if *db > 0.0 { format!("+{db}") } else { format!("{db}") }, Tokens::ui(10.5), col);
    }
    ui.painter().rect_filled(track, 2.0, t.control_well);
    ui.painter().rect_stroke(track, 2.0, Stroke::new(1.0, t.control_border), StrokeKind::Outside);
    let r = Rect::from_center_size(pos2(x, y_of(v)), cap);
    let resp = ui.interact(r.expand(3.0), egui::Id::unique(("desk-fader", id)), Sense::click_and_drag());
    let text = if v <= FADER_MIN_DB { "−∞".to_owned() } else { format!("{} dB", db_text(v)) };
    resp.widget_info(|| {
        let mut w = egui::WidgetInfo::slider(true, v, tl!("Volume"));
        w.current_text_value = Some(text.clone());
        w
    });
    app.auto.add(id, r, &format!("Volume {}", db_text(v)));
    only_seen(app, ui);
    // the cap is light in both themes, with the mark across it, as on a desk
    let p = ui.painter();
    p.rect_filled(r, 4.0, if resp.hovered() || resp.dragged() { Color32::WHITE } else { Color32::from_gray(0xe6) });
    p.rect_stroke(r, 4.0, Stroke::new(1.0, Color32::from_gray(0x30)), StrokeKind::Inside);
    p.hline(r.min.x + 5.0..=r.max.x - 5.0, r.center().y, Stroke::new(2.5, Color32::from_rgb(0x0b, 0x72, 0x85)));
    let strip = tr.id.0;
    if resp.dragged() {
        let fine = if ui.input(|i| i.modifiers.command) { 0.1 } else { 1.0 };
        let dy = resp.drag_delta().y * fine;
        if dy != 0.0 || resp.drag_started() {
            let to = pos_to_db(db_to_pos(v) - dy / track.height());
            d.act("mixer.touch", json!({"strip": strip, "lane": LANE_VOLUME, "value": to, "time": d.now.0}));
        }
    }
    if resp.drag_stopped() {
        d.act("mixer.release", json!({"strip": strip, "lane": LANE_VOLUME, "time": d.now.0}));
    }
    if resp.double_clicked() {
        d.act("mixer.setValue", json!({"strip": strip, "lane": LANE_VOLUME, "value": 0.0}));
    }
    resp.on_hover_text(tl!("Volume. Double-click for 0 dB."));
    let channels = filmcraft_render::mixer::width_of(tr.channels);
    let bars = Rect::from_min_size(pos2(x + cap.x / 2.0 + 7.0, track.min.y), vec2(meter_w, track.height()));
    meter(app, ui, bars, m, channels, &format!("{}.meter", id.trim_end_matches(".fader")));
    line(ui, pos2(area.center().x, value_y), Align2::CENTER_CENTER, &text, Tokens::semibold(12.0), t.hot_text, area.width());
}

/// The plate with a strip's name at its foot.
fn plate(ui: &egui::Ui, r: Rect, name: &str, fill: Color32, ink: Color32) {
    ui.painter().rect_filled(r, 4.0, fill);
    line(ui, r.center(), Align2::CENTER_CENTER, name, Tokens::semibold(12.5), ink, r.width() - 8.0);
}

/// A drop-down that reads `text`.
fn drop_down(app: &mut FilmcraftApp, ui: &egui::Ui, r: Rect, id: &str, text: &str, name: &str) -> Response {
    let t = app.tokens;
    let resp = ui.interact(r, egui::Id::unique(("desk-drop", id)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("{name}: {text}")));
    app.auto.add_response(id, &resp, &format!("{name}: {text}"));
    only_seen(app, ui);
    let p = ui.painter();
    p.rect_filled(r, 5.0, if resp.hovered() { t.hover } else { t.field_bg });
    p.rect_stroke(r, 5.0, Stroke::new(1.0, if resp.has_focus() { t.focus } else { t.control_border }), StrokeKind::Inside);
    line(ui, pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, text, Tokens::ui(12.0), t.text, r.width() - 26.0);
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.max.x - 11.0, r.center().y), vec2(9.0, 9.0)), Icon::ChevronDown, t.text_dim);
    resp
}

/// The ready-made and saved sounds of a channel.
fn sounds(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, r: Rect, id: &str) {
    let now = desk::sound_of(&app.session, d.seq, tr, d.now);
    let text = now.as_deref().map_or(tl!("Own sound").to_owned(), |n| crate::i18n::t(n).to_owned());
    let resp = drop_down(app, ui, r, id, &text, tl!("Sound"));
    let saved: Vec<String> = app.session.prefs.audio.desk_sounds.iter().map(|x| x.name.clone()).collect();
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(170.0);
        for x in desk::SOUNDS {
            let r = ui.selectable_label(now.as_deref() == Some(x.name), crate::i18n::t(x.name));
            app.auto.add(&format!("{id}.{}", x.name), r.rect, x.name);
            if r.clicked() {
                d.act("desk.sound", json!({"strip": tr.id.0, "sound": x.name}));
            }
        }
        if !saved.is_empty() {
            ui.separator();
        }
        for name in &saved {
            ui.horizontal(|ui| {
                let r = ui.selectable_label(now.as_ref() == Some(name), name);
                app.auto.add(&format!("{id}.{name}"), r.rect, name);
                if r.clicked() {
                    d.act("desk.sound", json!({"strip": tr.id.0, "sound": name}));
                    ui.close();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, x) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                    icons::paint(ui.painter(), r.shrink(2.0), Icon::Trash, if x.hovered() { app.tokens.danger } else { app.tokens.icon });
                    app.auto.add(&format!("{id}.delete.{name}"), r, "Delete this sound");
                    if x.on_hover_text(tl!("Delete this saved sound")).clicked() {
                        d.act("desk.deleteSound", json!({"name": name}));
                    }
                });
            });
        }
    });
    if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
        resp.on_hover_text(tl!("Start from a ready-made sound, then finish it by ear"));
    }
}

/// A track's or submix's strip: all its knobs when `full`, else pan, mute, solo and the fader.
fn channel(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, sr: Rect, m: &[[f32; 2]], full: bool) {
    let t = d.t;
    let id = format!("desk.{}", strip_label(d.seq, tr.id));
    let chosen = app.ui.desk_open == Some(tr.id.0);
    // under the controls: a double-click that misses them opens the channel
    let back = ui.interact(sr, egui::Id::unique(("desk-strip", tr.id.0)), Sense::click());
    ui.painter().rect_filled(sr, 6.0, t.control_surface);
    ui.painter().rect_stroke(sr, 6.0, Stroke::new(1.0, if chosen { t.hot_text } else { t.separator }), StrokeKind::Inside);
    let (x, w) = (sr.min.x, sr.width());
    let mut y = sr.min.y + 6.0;
    let cell = |k: f32, n: f32, y: f32| Rect::from_min_size(pos2(x + 4.0 + (w - 8.0) / n * k, y), vec2((w - 8.0) / n, ROW));
    let is_track = d.seq.audio_tracks.iter().any(|a| a.id == tr.id);
    if full {
        sounds(app, ui, d, tr, Rect::from_min_size(pos2(x + 7.0, y), vec2(w - 14.0, 24.0)), &format!("{id}.sound"));
        y += 28.0;
        let rows: [&[Control]; 3] = [
            &[Control::Gain, Control::LowCut],
            &[Control::Low, Control::Mid, Control::High],
            if is_track { &[Control::Comp, Control::Reverb] } else { &[Control::Comp] },
        ];
        for row in rows {
            for (k, c) in row.iter().enumerate() {
                control(app, ui, d, tr, *c, cell(k as f32, row.len() as f32, y), &id);
            }
            y += ROW;
            ui.painter().hline(x + 10.0..=x + w - 10.0, y - 1.0, Stroke::new(1.0, t.separator));
        }
    }
    pan(app, ui, d, tr, cell(0.0, 1.0, y), &id, false);
    y += ROW - 2.0;
    mute_solo(app, ui, d, tr, egui::Rangef::new(x + 7.0, x + w - 7.0), y, &id);
    y += 30.0;
    let name = Rect::from_min_max(pos2(x + 5.0, sr.max.y - NAME_H - 4.0), pos2(x + w - 5.0, sr.max.y - 4.0));
    fader(app, ui, d, tr, Rect::from_min_max(pos2(x, y), pos2(x + w, name.min.y - 2.0)), m, &format!("{id}.fader"));
    let resp = ui.interact(name, egui::Id::unique(("desk-name", tr.id.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &tr.name));
    app.auto.add_response(&format!("{id}.name"), &resp, &tr.name);
    only_seen(app, ui);
    let (fill, ink) = if chosen { (t.accent, Color32::WHITE) } else { (if resp.hovered() { t.hover } else { t.control_well }, t.text) };
    plate(ui, name, &tr.name, fill, ink);
    if resp.has_focus() {
        ui.painter().rect_stroke(name, 4.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
    }
    if resp.clicked() || back.double_clicked() {
        app.ui.desk_open = (!chosen).then_some(tr.id.0);
    }
    resp.on_hover_text(if chosen { tl!("Close this channel") } else { tl!("Open this channel: large knobs and the EQ curve") });
}

/// The reverb the channels share. It is there to set before any channel is sent to it.
fn reverb(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, sr: Rect, meters: &HashMap<u64, Vec<[f32; 2]>>, full: bool) {
    let t = d.t;
    let bus = desk::reverb_bus(d.seq).cloned();
    let (length, warmth, preset) = desk::reverb_settings(d.seq).unwrap_or((70.0, 40.0, Some("Large Hall")));
    ui.painter().rect_filled(sr, 6.0, t.control_surface);
    ui.painter().rect_stroke(sr, 6.0, Stroke::new(1.0, hue(&t, Hue::Reverb).gamma_multiply(0.6)), StrokeKind::Inside);
    let (x, w) = (sr.min.x, sr.width());
    let mut y = sr.min.y + 6.0;
    let r = Rect::from_min_size(pos2(x + 7.0, y), vec2(w - 14.0, 24.0));
    let text = preset.map_or(tl!("Own room").to_owned(), |p| crate::i18n::t(p).to_owned());
    let resp = drop_down(app, ui, r, "desk.reverb.preset", &text, tl!("Reverb"));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(150.0);
        for p in filmcraft_project::essential::REVERB_PRESETS {
            let r = ui.selectable_label(preset == Some(p.name), crate::i18n::t(p.name));
            app.auto.add(&format!("desk.reverb.preset.{}", p.name), r.rect, p.name);
            if r.clicked() {
                d.act("desk.reverb", json!({"preset": p.name}));
            }
        }
    });
    y += 28.0;
    let knobs: [(&str, &str, f64, &str); 2] = [
        ("length", tl!("Length"), length, tl!("How long the sound rings on")),
        ("warmth", tl!("Warmth"), warmth, tl!("Less treble in the reverb: softer walls")),
    ];
    let columns = if full { 1.0 } else { 2.0 };
    for (k, (key, label, v, tip)) in knobs.into_iter().enumerate() {
        let cw = (w - 8.0) / columns;
        let cell = Rect::from_min_size(pos2(x + 4.0 + if full { 0.0 } else { cw * k as f32 }, y), vec2(cw, ROW));
        let value = format!("{v:.0}%");
        let knob_id = format!("desk.reverb.{key}");
        let look = Knob { id: &knob_id, pos: (v / 100.0) as f32, middle: false, label, value: &value, tip, col: hue(&t, Hue::Reverb), big: false };
        let turn = knob(app, ui, cell, &look);
        drag_undo(app, ui, &turn);
        if let Some(p) = turn.to {
            d.act("desk.reverb", json!({key: f64::from(p) * 100.0, "merge": true}));
        }
        if turn.reset {
            d.act("desk.reverb", json!({key: if key == "length" { 70.0 } else { 40.0 }}));
        }
        if turn.let_go {
            app.session.history.merge_key = None;
        }
        if full {
            y += ROW;
        }
    }
    if !full {
        y += ROW - 2.0;
    }
    let name = Rect::from_min_max(pos2(x + 5.0, sr.max.y - NAME_H - 4.0), pos2(x + w - 5.0, sr.max.y - 4.0));
    match &bus {
        Some(tr) => {
            mute_solo(app, ui, d, tr, egui::Rangef::new(x + 7.0, x + w - 7.0), y, "desk.reverb");
            y += 30.0;
            let m = meters.get(&tr.id.0).cloned().unwrap_or_default();
            fader(app, ui, d, tr, Rect::from_min_max(pos2(x, y), pos2(x + w, name.min.y - 2.0)), &m, "desk.reverb.fader");
        }
        None => {
            let area = Rect::from_min_max(pos2(x + 8.0, y + 6.0), pos2(x + w - 8.0, name.min.y));
            let text = tl!("Turn up Reverb on a channel to use this.");
            let g = ui.painter().layout(text.to_owned(), Tokens::ui(12.0), t.text_dim, area.width());
            ui.painter().with_clip_rect(area.intersect(ui.clip_rect())).galley(area.min, g, t.text_dim);
        }
    }
    plate(ui, name, tl!("Reverb"), hue(&t, Hue::Reverb).gamma_multiply(if t.kind == ThemeKind::Light { 1.0 } else { 0.45 }), Color32::WHITE);
}

/// How loud a film should be, for where it is going.
fn targets() -> [(&'static str, f64); 3] {
    [(tl!("YouTube and the web"), -14.0), (tl!("Podcast"), -16.0), (tl!("Television"), -23.0)]
}

/// The Main strip: loudness, limiter and the fader everything goes through.
fn main_strip(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, sr: Rect, m: &[[f32; 2]]) {
    let t = d.t;
    let Some(tr) = d.seq.strip(MASTER_STRIP).map(|c| c.into_owned()) else { return };
    ui.painter().rect_filled(sr, 6.0, t.control_surface);
    ui.painter().rect_stroke(sr, 6.0, Stroke::new(1.0, hue(&t, Hue::Gain).gamma_multiply(0.6)), StrokeKind::Inside);
    let (x, w) = (sr.min.x, sr.width());
    let mut y = sr.min.y + 8.0;
    let measured = app.loudness.as_ref().map(|(l, _)| l.integrated()).filter(|v| v.is_finite() && *v > -70.0);
    let text = measured.map_or("–".to_owned(), |v| format!("{v:.1}"));
    line(ui, pos2(sr.center().x, y + 12.0), Align2::CENTER_CENTER, &text, Tokens::semibold(22.0), t.text, w - 10.0);
    let under = if measured.is_some() { tl!("LUFS, as played so far") } else { tl!("Play to see the loudness") };
    line(ui, pos2(sr.center().x, y + 32.0), Align2::CENTER_CENTER, under, Tokens::ui(11.0), t.text_dim, w - 10.0);
    y += 46.0;
    let row = |y: f32| Rect::from_min_size(pos2(x + 10.0, y), vec2(w - 20.0, 26.0));
    let busy = app.session.jobs.iter().rev().find(|j| desk::measuring(&app.session) && j.label.starts_with("Measuring")).map(|j| j.progress.fraction());
    match busy {
        Some(f) => {
            let r = row(y);
            ui.painter().rect_filled(r, 5.0, t.field_bg);
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * f.clamp(0.0, 1.0), r.height())), 5.0, t.accent.gamma_multiply(0.5));
            line(ui, r.center(), Align2::CENTER_CENTER, &tlf!("Measuring {n}%", n = format!("{:.0}", f * 100.0)), Tokens::ui(12.0), t.text, r.width());
            app.auto.add("desk.main.measuring", r, "Measuring loudness");
        }
        None => {
            let resp = drop_down(app, ui, row(y), "desk.main.loudness", tl!("Set loudness for…"), tl!("Loudness"));
            egui::Popup::menu(&resp).show(|ui| {
                for (name, lufs) in targets() {
                    let r = ui.button(format!("{name} ({lufs:.0} LUFS)"));
                    app.auto.add(&format!("desk.main.loudness.{lufs:.0}"), r.rect, name);
                    if r.clicked() {
                        d.act("desk.loudness", json!({"target": lufs}));
                    }
                }
            });
            resp.on_hover_text(tl!("Listens to the whole film, then sets the Main fader and turns the limiter on"));
        }
    }
    y += 32.0;
    let on = desk::limiter_on(d.seq);
    let text = if on { tl!("Limiter on") } else { tl!("Limiter off") };
    let tip = tl!("Stops the loudest moments from distorting");
    if button(app, ui, row(y), "desk.main.limiter", text, tl!("Limiter"), on.then_some(t.accent)).on_hover_text(tip).clicked() {
        d.act("desk.limiter", json!({"on": !on}));
    }
    y += 36.0;
    let name = Rect::from_min_max(pos2(x + 5.0, sr.max.y - NAME_H - 4.0), pos2(x + w - 5.0, sr.max.y - 4.0));
    fader(app, ui, d, &tr, Rect::from_min_max(pos2(x, y), pos2(x + w, name.min.y - 2.0)), m, "desk.main.fader");
    plate(ui, name, tl!("Main"), MUTED, Color32::WHITE);
}

// ------------------------------------------------------------------------------------- the opened channel

const F_LO: f64 = 20.0;
const F_HI: f64 = 20000.0;
/// The curve shows this many dB up and down.
const CURVE_DB: f64 = 18.0;

/// A dot on the curve: what dragging it sideways and up sets.
const NODES: [(&str, Control, Option<Control>); 4] = [
    ("lowCut", Control::LowCut, None),
    ("low", Control::LowFreq, Some(Control::Low)),
    ("mid", Control::MidFreq, Some(Control::Mid)),
    ("high", Control::HighFreq, Some(Control::High)),
];

/// The channel's EQ as it is heard, with a dot to drag for each band.
fn curve(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, r: Rect) {
    let t = d.t;
    let ink = hue(&t, Hue::Eq);
    let x_of = |f: f64| r.min.x + ((f / F_LO).ln() / (F_HI / F_LO).ln()) as f32 * r.width();
    let f_of = |x: f32| F_LO * (F_HI / F_LO).powf(f64::from(((x - r.min.x) / r.width()).clamp(0.0, 1.0)));
    let y_of = |db: f64| r.center().y - (db.clamp(-CURVE_DB, CURVE_DB) / CURVE_DB) as f32 * (r.height() / 2.0 - 2.0);
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 5.0, t.plot_bg);
    for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
        p.vline(x_of(f), r.y_range(), Stroke::new(1.0, t.plot_grid));
        let text = if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
        p.text(pos2(x_of(f) + 3.0, r.max.y - 3.0), Align2::LEFT_BOTTOM, text, Tokens::ui(10.5), t.text_dim);
    }
    for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
        p.hline(r.x_range(), y_of(db), Stroke::new(1.0, if db == 0.0 { t.plot_axis } else { t.plot_grid }));
    }
    let eq = desk::slot_of(tr, "parametric_eq").map(|i| &tr.effects[i]).filter(|e| e.enabled);
    let dsp = eq.and_then(|e| filmcraft_render::audio_fx::configured(e, d.now, 48000));
    let heard = |f: f64| dsp.as_ref().and_then(|x| x.response_db(f)).unwrap_or(0.0);
    let pts: Vec<Pos2> = (0..=200).map(|i| r.min.x + r.width() * i as f32 / 200.0).map(|x| pos2(x, y_of(heard(f_of(x))))).collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.5, ink)));
    app.auto.add("desk.channel.curve", r, "EQ curve");
    for (id, fc, gc) in NODES {
        let f = desk::value(&app.session, d.seq, tr, fc, d.now);
        let g = gc.map(|c| desk::value(&app.session, d.seq, tr, c, d.now));
        let at = pos2(x_of(f).clamp(r.min.x + 8.0, r.max.x - 8.0), y_of(g.unwrap_or_else(|| heard(f))).clamp(r.min.y + 8.0, r.max.y - 8.0));
        let hit = Rect::from_center_size(at, vec2(20.0, 20.0));
        let resp = ui.interact(hit, egui::Id::unique(("desk-node", id)), Sense::click_and_drag());
        let col = if gc.is_some() { ink } else { hue(&t, Hue::Cut) };
        p.circle(at, if resp.hovered() || resp.dragged() { 8.0 } else { 6.0 }, t.plot_bg, Stroke::new(2.5, col));
        let name = words(gc.unwrap_or(fc)).0;
        app.auto.add(&format!("desk.channel.node.{id}"), hit, name);
        let mark = Turn { started: resp.drag_started(), let_go: resp.drag_stopped(), ..Default::default() };
        drag_undo(app, ui, &mark);
        if resp.dragged()
            && resp.drag_delta() != egui::Vec2::ZERO
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let mut set = serde_json::Map::new();
            set.insert(fc.id().into(), json!(f_of(pos.x)));
            if let Some(c) = gc {
                set.insert(c.id().into(), json!(f64::from((r.center().y - pos.y) / (r.height() / 2.0 - 2.0)) * CURVE_DB));
            }
            d.act("desk.set", json!({"strip": tr.id.0, "controls": set, "merge": true}));
        }
        if resp.drag_stopped() {
            d.act("desk.release", json!({"strip": tr.id.0}));
        }
        if resp.double_clicked() {
            let mut set = serde_json::Map::new();
            for c in [Some(fc), gc].into_iter().flatten() {
                set.insert(c.id().into(), json!(c.range().2));
            }
            d.act("desk.set", json!({"strip": tr.id.0, "controls": set}));
        }
        let value = g.map_or_else(|| value_text(fc, f), |g| format!("{}, {}", value_text(gc.unwrap_or(fc), g), hz(f)));
        if resp.dragged() {
            p.text(r.right_top() + vec2(-8.0, 6.0), Align2::RIGHT_TOP, format!("{name}: {value}"), Tokens::semibold(12.0), t.hot_text);
        } else {
            resp.on_hover_text(format!("{name}: {value}\n{}", tl!("Drag it. Double-click to put it back.")));
        }
    }
}

/// The opened channel in `sr`: its name, sound, curve and large knobs.
fn open_channel(app: &mut FilmcraftApp, ui: &mut egui::Ui, d: &mut Desk<'_>, tr: &Track, sr: Rect) {
    let t = d.t;
    ui.painter().rect_filled(sr, 6.0, t.control_surface);
    ui.painter().rect_stroke(sr, 6.0, Stroke::new(1.0, t.hot_text), StrokeKind::Inside);
    let inner = sr.shrink(10.0);
    let row = Rect::from_min_size(inner.min, vec2(inner.width(), 28.0));
    let back = Rect::from_min_size(row.min, vec2(28.0, 28.0));
    let resp = ui.interact(back, egui::Id::unique("desk-back"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tl!("All channels")));
    app.auto.add_response("desk.channel.back", &resp, "All channels");
    if resp.hovered() {
        ui.painter().rect_filled(back, 6.0, t.hover);
    }
    icons::paint(ui.painter(), back.shrink(7.0), Icon::ChevronLeft, t.icon);
    if resp.on_hover_text(tl!("All channels")).clicked() {
        app.ui.desk_open = None;
    }
    // sound, save
    let save = Rect::from_min_max(pos2(row.max.x - 96.0, row.min.y), row.max);
    let sound = Rect::from_min_max(pos2(save.min.x - 6.0 - 130.0, row.min.y), pos2(save.min.x - 6.0, row.max.y));
    sounds(app, ui, d, tr, sound, "desk.channel.sound");
    save_sound(app, ui, d, tr, save);
    // the name, to type over
    let field = Rect::from_min_max(pos2(back.max.x + 4.0, row.min.y), pos2(sound.min.x - 8.0, row.max.y));
    let draft_id = egui::Id::unique(("desk-name-draft", tr.id.0));
    let mut name: String = ui.data(|x| x.get_temp(draft_id)).unwrap_or_else(|| tr.name.clone());
    let edit = egui::TextEdit::singleline(&mut name).id(egui::Id::unique(("desk-name-edit", tr.id.0))).font(Tokens::semibold(14.0)).align(Align2::LEFT_CENTER);
    let resp = ui.put(field, edit).on_hover_text(tl!("The channel's name"));
    app.auto.add("desk.channel.name", field, &tr.name);
    if resp.lost_focus() {
        ui.data_mut(|x| x.remove::<String>(draft_id));
        let name = name.trim();
        if !name.is_empty() && name != tr.name && !crate::framework::escape_pressed(ui.ctx()) {
            d.act("mixer.setStrip", json!({"strip": tr.id.0, "name": name}));
        }
    } else if resp.has_focus() {
        ui.data_mut(|x| x.insert_temp(draft_id, name));
    }
    let top = row.max.y + 10.0;
    let knobs = inner.max.y - 2.0 * BIG_ROW;
    let plot = Rect::from_min_max(pos2(inner.min.x, top), pos2(inner.max.x, knobs - 6.0));
    if plot.height() > 40.0 {
        curve(app, ui, d, tr, plot);
    }
    let is_track = d.seq.audio_tracks.iter().any(|a| a.id == tr.id);
    let w = inner.width() / 5.0;
    let cell = |k: usize, y: f32| Rect::from_min_size(pos2(inner.min.x + w * k as f32, y), vec2(w, BIG_ROW));
    let knobs = knobs.max(top);
    for (k, c) in [Control::Gain, Control::LowCut, Control::Low, Control::Mid, Control::High].into_iter().enumerate() {
        control(app, ui, d, tr, c, cell(k, knobs), "desk.channel");
    }
    for (k, c) in [Control::Noise, Control::DeEss, Control::Comp, Control::Reverb].into_iter().enumerate().filter(|(_, c)| is_track || *c != Control::Reverb) {
        control(app, ui, d, tr, c, cell(k, knobs + BIG_ROW), "desk.channel");
    }
    pan(app, ui, d, tr, cell(4, knobs + BIG_ROW), "desk.channel", true);
}

/// Save sound: keep the channel's knobs under a name for any channel of any project.
fn save_sound(app: &mut FilmcraftApp, ui: &egui::Ui, d: &mut Desk<'_>, tr: &Track, r: Rect) {
    let resp = button(app, ui, r, "desk.channel.save", tl!("Save sound"), tl!("Save sound"), None);
    let id = egui::Id::unique("desk-save-name");
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(220.0);
        ui.label(tl!("Name this sound"));
        let mut name: String = ui.data(|x| x.get_temp(id)).unwrap_or_default();
        let e = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).align(Align2::LEFT_CENTER));
        app.auto.add("desk.channel.save.name", e.rect, "Name");
        if resp.clicked() {
            e.request_focus();
        }
        let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ok = ui.add_enabled(!name.trim().is_empty(), egui::Button::new(tl!("Save")));
        app.auto.add("desk.channel.save.ok", ok.rect, "Save");
        if (ok.clicked() || enter) && !name.trim().is_empty() {
            d.act("desk.saveSound", json!({"strip": tr.id.0, "name": name.trim()}));
            name.clear();
            ui.close();
        }
        ui.data_mut(|x| x.insert_temp(id, name));
    });
}

// ------------------------------------------------------------------------------------- panel

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    let project = app.session.project.clone();
    let Some(seq) = app.session.state.active_sequence.and_then(|id| project.sequence(id)) else {
        crate::dock::placeholder(ui, rect, &t, tl!("Open a film to mix its sound."));
        return;
    };
    let meters = poll_meters(app, ui);
    let mut d = Desk { t, seq, now: app.session.playhead(), acts: Vec::new() };
    let bus = desk::reverb_bus(seq).map(|b| b.id);
    let strips: Vec<TrackId> = seq.audio_tracks.iter().chain(&seq.submix_tracks).map(|x| x.id).filter(|id| Some(*id) != bus).collect();
    if app.ui.desk_open.is_some_and(|id| !strips.contains(&TrackId(id))) {
        app.ui.desk_open = None;
    }
    let area = rect.shrink2(vec2(8.0, 6.0));
    // from the right: Main, then the channels and the reverb
    let main_w = (area.width() * 0.15).clamp(120.0, 200.0);
    let main = Rect::from_min_max(pos2(area.max.x - main_w, area.min.y), area.max);
    main_strip(app, ui, &mut d, main, &meters.get(&MASTER_STRIP.0).cloned().unwrap_or_default());
    let mut left = area.min.x;
    if let Some(tr) = app.ui.desk_open.and_then(|id| seq.mix_track(TrackId(id))) {
        let w = (area.width() * 0.4).clamp(430.0, 620.0).min((main.min.x - left - 120.0).max(300.0));
        open_channel(app, ui, &mut d, tr, Rect::from_min_size(area.min, vec2(w, area.height())));
        left += w + GAP;
    }
    let body = Rect::from_min_max(pos2(left, area.min.y), pos2(main.min.x - GAP, area.max.y));
    let full = app.ui.desk_open.is_none() && body.height() >= FULL_H;
    let (least, most) = if full { (138.0, 178.0) } else { (92.0, if app.ui.desk_open.is_some() { 124.0 } else { 178.0 }) };
    let n = strips.len() as f32 + 1.0;
    let w = ((body.width() - GAP * (n - 1.0)) / n).clamp(least, most);
    let (off, bar) = strip_scroll(app, ui, body, body.min.x, n * (w + GAP) - GAP, body.width(), "desk");
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(body));
    cui.set_clip_rect(body.intersect(ui.clip_rect()));
    let at = |k: usize| Rect::from_min_size(pos2(body.min.x + k as f32 * (w + GAP) - off, body.min.y), vec2(w, body.height() - bar));
    for (k, tr) in strips.iter().filter_map(|id| seq.mix_track(*id)).enumerate() {
        if at(k).intersects(body) {
            channel(app, &cui, &mut d, tr, at(k), &meters.get(&tr.id.0).cloned().unwrap_or_default(), full);
        }
    }
    if at(strips.len()).intersects(body) {
        reverb(app, &cui, &mut d, at(strips.len()), &meters, full);
    }
    let acts = std::mem::take(&mut d.acts);
    run_actions(app, &ui.ctx().clone(), acts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knob_gives_back_the_value_it_shows() {
        for c in Control::ALL {
            let (lo, hi, neutral) = c.range();
            assert_eq!((from_pos(c, 0.0), from_pos(c, 1.0)), (lo, hi));
            for k in 1..20 {
                let p = k as f32 / 20.0;
                assert!((to_pos(c, from_pos(c, p)) - p).abs() < 0.02, "{} at {p}", c.id());
            }
            assert!((0.0..=1.0).contains(&to_pos(c, neutral)));
        }
    }
}
