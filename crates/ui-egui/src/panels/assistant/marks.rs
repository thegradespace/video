//! What the Assistant suggests, dashed on the Timeline until it is applied.

use egui::{Align2, Color32, Rect, Stroke, pos2, vec2};
use filmcraft_engine::assistant::{Mark, On};

use super::{Shown, Stage};
use crate::FilmcraftApp;
use crate::panels::timeline::Layout;
use crate::theme::Tokens;

/// A new track is shown this high.
const STRIP: f32 = 24.0;

/// The marks to draw: one group for each change.
fn groups(app: &mut FilmcraftApp) -> Vec<Vec<Mark>> {
    let d = &app.ui.assistant;
    let (Some(study), Some(super::Now { stage: Stage::Answer(a), .. })) = (&d.study, &d.now) else { return Vec::new() };
    if !matches!(a.shown, Shown::Suggested) || a.reply.changes.is_empty() {
        return Vec::new();
    }
    let lined = study.lined_up().map(|l| l.marks.clone());
    let out: Vec<Vec<Mark>> = lined.into_iter().chain(a.rows.iter().filter(|r| r.ticked).map(|r| r.marks.clone())).filter(|m| !m.is_empty()).collect();
    if super::fits(app) { out } else { Vec::new() }
}

/// `video` and `audio` are the parts of the Timeline their tracks may be drawn in.
pub fn paint(app: &mut FilmcraftApp, painter: &egui::Painter, layout: &Layout, video: Rect, audio: Rect) {
    let groups = groups(app);
    if groups.is_empty() {
        return;
    }
    let t = app.tokens;
    let strips = |on: On| groups.iter().filter(|g| g.iter().any(|m| m.on == on)).count() as f32 * STRIP;
    let tops = |lower: bool| layout.rows.iter().filter(move |r| (r.rect.min.y >= layout.split_y) == lower);
    // new tracks go above the picture and below the sound; without room there, over the outer tracks
    let above = tops(false).map(|r| r.rect.min.y).fold(video.max.y, f32::min).max(video.min.y + strips(On::Above));
    let below = tops(true).map(|r| r.rect.max.y).fold(audio.min.y, f32::max).min(audio.max.y - strips(On::Below));
    let (mut up, mut down) = (0.0, 0.0);
    for (n, group) in groups.iter().enumerate() {
        for (i, m) in group.iter().enumerate() {
            let (x0, x1) = (layout.x_of(m.range.start), layout.x_of(m.range.end()));
            let (y0, y1, clip) = match m.on {
                On::Above => (above - up - STRIP, above - up, video),
                On::Below => (below + down, below + down + STRIP, audio),
                On::All => (video.min.y, audio.max.y, Rect::from_min_max(video.min, audio.max)),
                On::Track(track) => {
                    let Some(row) = layout.rows.iter().find(|r| r.track == track) else { continue };
                    (row.rect.min.y, row.rect.max.y, layout.shown(row).intersect(if row.rect.min.y >= layout.split_y { audio } else { video }))
                }
            };
            let r = Rect::from_min_max(pos2(x0, y0), pos2(x1.max(x0 + 3.0), y1)).shrink2(vec2(0.5, 1.5));
            let shown = r.intersect(clip);
            if !shown.is_positive() {
                continue;
            }
            let p = painter.with_clip_rect(painter.clip_rect().intersect(clip));
            draw(&p, r, m, &t);
            app.auto.add(&format!("assistant.mark.{n}.{i}"), shown, &m.text);
        }
        up += if group.iter().any(|m| m.on == On::Above) { STRIP } else { 0.0 };
        down += if group.iter().any(|m| m.on == On::Below) { STRIP } else { 0.0 };
    }
}

fn draw(p: &egui::Painter, r: Rect, m: &Mark, t: &Tokens) {
    // new tracks cover what is under them; the rest is seen through
    let new = matches!(m.on, On::Above | On::Below);
    p.rect_filled(r, 3.0, if new { t.tl_bg } else { t.suggested.gamma_multiply(0.12) });
    // only the part in view: a long film zoomed in would make thousands of dashes
    let view = r.intersect(p.clip_rect().expand(16.0));
    let edge = [view.left_top(), view.right_top(), view.right_bottom(), view.left_bottom(), view.left_top()];
    // a plain line under the dashes keeps them clear of any clip's colour
    p.add(egui::Shape::closed_line(edge[..4].to_vec(), Stroke::new(3.0, t.tl_bg)));
    p.extend(egui::Shape::dashed_line(&edge, Stroke::new(1.6, t.suggested), 5.0, 3.5));
    let room = view.width() - 10.0;
    if room < 24.0 || m.text.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(super::plain(&m.text).to_owned(), Tokens::semibold(11.0), t.suggested);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let galley = p.layout_job(job);
    let at = if new { Align2::LEFT_CENTER.align_size_within_rect(galley.size(), view.shrink2(vec2(5.0, 0.0))).min } else { view.min + vec2(5.0, 3.0) };
    if !new {
        p.rect_filled(Rect::from_min_size(at, galley.size()).expand(2.0), 2.0, t.tl_bg);
    }
    p.galley(at, galley, Color32::PLACEHOLDER);
}
