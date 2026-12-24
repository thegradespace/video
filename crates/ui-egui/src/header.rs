//! The header bar: Home, Import / Edit / Export, Undo and Redo on the left, the document title centred,
//! Layout, the appearance, Progress and Export on the right. On macOS the menus
//! live in the native menu bar (set up by the app); elsewhere a compact in-window menu bar follows
//! the mode tabs.

use egui::{Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::FilmcraftApp;
use crate::icons::{self, Icon};
use crate::state::Mode;
use crate::theme::Tokens;

/// Height of the header bar. With `integrated_titlebar` it sits in the macOS title-bar strip.
pub const HEIGHT: f32 = 44.0;

/// Draws the header bar in `rect` and handles its clicks: Home, the mode switch, Undo, Redo, the
/// Layout menu (the workspaces, the side menu and the editing bar, then Reset to Saved Layout, Save Changes to this Workspace, Save as
/// New Workspace… and Edit Workspaces…) and the quick actions.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, t.header_bg);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, Color32::BLACK));
    let drag = ui.interact(rect, egui::Id::unique("header-drag"), Sense::click_and_drag());
    if drag.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    }
    let mut x = rect.min.x + if app.integrated_titlebar { 104.0 } else { 14.0 };
    // Home
    let home = Rect::from_center_size(pos2(x + 10.0, rect.center().y), vec2(26.0, 26.0));
    let hresp = ui.interact(home, egui::Id::unique("hdr-home"), Sense::click()).on_hover_text(tl!("Home"));
    app.auto.add("header.home", home, "Home");
    if hresp.hovered() {
        p.rect_filled(home, 4.0, t.hover);
    }
    icons::paint(&p, home.shrink(5.0), Icon::Home, if hresp.hovered() { t.text } else { t.text_dim });
    if hresp.clicked() {
        app.ui.mode = Mode::Import;
    }
    x = home.max.x + 12.0;
    x = modes_and_undo(app, ui, rect, x);
    let mut left_end = x;
    // In-window menus when there is no native menu bar.
    if app.ui.show_menu_bar {
        let menu_rect = Rect::from_min_max(pos2(x + 6.0, rect.min.y + 9.0), pos2(x + 520.0, rect.max.y - 9.0));
        let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(menu_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        mu.style_mut().visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        mu.style_mut().visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        mu.style_mut().visuals.override_text_color = Some(t.text_dim);
        crate::menus::menu_bar(app, &mut mu);
        left_end = mu.min_rect().max.x;
    }
    // Document title, centred
    let title = if app.session.is_dirty() { tlf!("{name} - Edited", name = app.session.project.name) } else { app.session.project.name.clone() };
    // Right cluster, from the right: Export, Progress, the appearance, Layout.
    // Export is the one solid button: a popup with File Name & Location, a preset list and Export (Premiere 26)
    let label = p.layout_no_wrap(tl!("Export").to_string(), Tokens::semibold(13.0), Color32::WHITE);
    let export = Rect::from_min_max(pos2(rect.max.x - 10.0 - label.size().x - 44.0, rect.center().y - 15.0), pos2(rect.max.x - 10.0, rect.center().y + 15.0));
    let resp = ui.interact(export, egui::Id::unique(("hdr", "quickExport")), Sense::click()).on_hover_text(tl!("Quick Export"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tl!("Quick Export")));
    app.auto.add("header.quickExport", export, "Quick Export");
    p.rect_filled(export, 7.0, if resp.hovered() { t.accent_hover } else { t.accent });
    if resp.has_focus() {
        p.rect_stroke(export, 7.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
    }
    icons::paint(&p, Rect::from_center_size(pos2(export.min.x + 20.0, export.center().y), vec2(17.0, 17.0)), Icon::Export, Color32::WHITE);
    p.galley(pos2(export.min.x + 34.0, export.center().y - label.size().y / 2.0), label, Color32::WHITE);
    if resp.clicked() {
        app.ui.export.quick_open = !app.ui.export.quick_open;
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("quick-export-toggled"), true));
    }
    crate::panels::export_mode::quick_export(app, ui.ctx(), pos2(export.max.x - 340.0, rect.max.y + 4.0));
    let mut rx = export.min.x - 8.0;
    let mut btn = |ui: &mut egui::Ui, icon: Icon, id: &str, tip: &str, app: &mut FilmcraftApp| -> egui::Response {
        let r = Rect::from_center_size(pos2(rx - 14.0, rect.center().y), vec2(28.0, 28.0));
        rx -= 34.0;
        let resp = ui.interact(r, egui::Id::unique(("hdr", id)), Sense::click()).on_hover_text(tip);
        app.auto.add(&format!("header.{id}"), r, tip);
        if resp.hovered() {
            ui.painter().rect_filled(r, 6.0, t.hover);
        }
        icons::paint(ui.painter(), r.shrink(5.0), icon, if resp.hovered() { t.tab_text_active } else { t.text });
        resp
    };
    if btn(ui, Icon::Bell, "notifications", tl!("Progress"), app).clicked() {
        app.set_mode(Mode::Export);
    }
    // Appearance Mode: click for the next one (Auto, Light, Dark); the icon shows the current one.
    let (icon, mode) = match app.session.prefs.appearance.appearance_mode.as_str() {
        "auto" => (Icon::Monitor, tl!("Sync with system")),
        "light" => (Icon::Sun, tl!("Light")),
        _ => (Icon::Moon, tl!("Dark")),
    };
    let tip = format!("{}: {mode}", tl!("Appearance Mode"));
    let appearance = btn(ui, icon, "appearance", &tip, app);
    appearance.context_menu(|ui| crate::panels::settings::appearance_context_menu(app, ui));
    if appearance.clicked() {
        crate::panels::settings::cycle_appearance(app, ui.ctx());
    }
    // Layout: the arrangement in use is in its tip and marked in its menu
    let ws = crate::i18n::t(&app.ui.workspace).to_string();
    let wg = p.layout_no_wrap(tl!("Layout").to_string(), Tokens::semibold(13.0), t.text);
    let wr = Rect::from_min_max(pos2(rx - wg.size().x - 42.0, rect.center().y - 14.0), pos2(rx, rect.center().y + 14.0));
    let wresp = ui.interact(wr, egui::Id::unique("hdr-ws-name"), Sense::click()).on_hover_text(tlf!("Layout: {name}", name = ws));
    wresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tl!("Layout")));
    app.auto.add("header.workspaces", wr, "Layout");
    app.auto.add("header.workspaceName", wr, &ws);
    if wresp.hovered() {
        p.rect_filled(wr, 6.0, t.hover);
    }
    if wresp.has_focus() {
        p.rect_stroke(wr, 6.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
    }
    icons::paint(&p, Rect::from_center_size(pos2(wr.min.x + 18.0, wr.center().y), vec2(18.0, 18.0)), Icon::Workspaces, t.text);
    p.galley(pos2(wr.min.x + 32.0, wr.center().y - wg.size().y / 2.0), wg, t.text);
    // Gradespace Video: upstream's Discord button stood here (`brand::COMMUNITY_CHAT`); the title
    // has its place.
    {
        // Localized menus and user titles can be wider than English. Use the actual gap.
        let left = left_end + 12.0;
        let right = wr.min.x - 12.0;
        if right > left + 40.0 {
            let mut job = egui::text::LayoutJob::simple_singleline(title, Tokens::ui(14.0), t.tab_text_active);
            job.wrap.max_width = right - left;
            job.wrap.max_rows = 1;
            let galley = p.layout_job(job);
            let half = galley.size().x / 2.0;
            let center = if rect.center().x - half >= left && rect.center().x + half <= right { rect.center().x } else { (left + right) / 2.0 };
            p.with_clip_rect(Rect::from_min_max(pos2(left, rect.min.y), pos2(right, rect.max.y))).galley(
                pos2(center - half, rect.center().y - galley.size().y / 2.0),
                galley,
                t.tab_text_active,
            );
        }
    }
    layout_menu(app, ui, rect, wr, &wresp);
}

/// The page switch from `x` on, then Undo and Redo; where they end.
fn modes_and_undo(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect, mut x: f32) -> f32 {
    let t = app.tokens;
    let p = ui.painter().clone();
    // Import, Edit, Export: one switch, the page in use raised
    let modes = [(Mode::Import, "Import", tl!("Import")), (Mode::Edit, "Edit", tl!("Edit")), (Mode::Export, "Export", tl!("Export"))];
    let names = modes.map(|(m, label, shown)| (m, label, p.layout_no_wrap(shown.to_string(), Tokens::semibold(13.0), t.tab_text)));
    let whole = names.iter().map(|n| n.2.size().x + 28.0).sum::<f32>();
    let well = Rect::from_min_size(pos2(x, rect.center().y - 15.0), vec2(whole + 6.0, 30.0));
    p.rect_filled(well, 8.0, t.app_bg);
    p.rect_stroke(well, 8.0, Stroke::new(1.0, t.separator), StrokeKind::Inside);
    x += 3.0;
    for (m, label, galley) in names {
        let active = app.ui.mode == m;
        let r = Rect::from_min_size(pos2(x, well.min.y + 3.0), vec2(galley.size().x + 28.0, 24.0));
        let resp = ui.interact(r, egui::Id::unique(("mode", label)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
        app.auto.add(&format!("header.mode.{}", label.to_ascii_lowercase()), r, label);
        if active || resp.hovered() {
            p.rect_filled(r, 6.0, if active { t.pressed } else { t.hover });
        }
        if resp.has_focus() {
            p.rect_stroke(r, 6.0, Stroke::new(1.5, t.focus), StrokeKind::Inside);
        }
        let col = if active || resp.hovered() { t.tab_text_active } else { t.tab_text };
        p.galley_with_override_text_color(r.center() - galley.size() / 2.0, galley, col);
        if resp.clicked() {
            app.set_mode(m);
        }
        x = r.max.x;
    }
    x = well.max.x + 10.0;
    for (icon, id, label, can) in
        [(Icon::Undo, "edit.undo", tl!("Undo"), app.session.history.can_undo()), (Icon::Redo, "edit.redo", tl!("Redo"), app.session.history.can_redo())]
    {
        let r = Rect::from_min_size(pos2(x, rect.center().y - 14.0), vec2(28.0, 28.0));
        let resp = ui.interact(r, egui::Id::unique(("hdr", id)), if can { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, label));
        app.auto.add(&format!("header.{}", &id[5..]), r, label);
        if can && resp.hovered() {
            p.rect_filled(r, 6.0, t.hover);
        }
        icons::paint(&p, r.shrink(4.5), icon, if can { t.text } else { t.text_faint });
        let resp = resp.on_hover_text(if can {
            label
        } else if icon == Icon::Undo {
            tl!("Nothing to undo")
        } else {
            tl!("Nothing to redo")
        });
        if resp.clicked()
            && let Err(e) = crate::menus::invoke(app, ui.ctx(), id, serde_json::json!({}))
        {
            app.ui.status = e;
        }
        x += 32.0;
    }
    x
}

/// The Layout button's menu: the workspaces, the side menu and the editing bar, and saving or resetting a layout.
fn layout_menu(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect, wr: Rect, wresp: &egui::Response) {
    let t = app.tokens;
    let popup_id = egui::Id::unique("workspaces-popup");
    if wresp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(popup_id, true));
    }
    let open = ui.ctx().data(|d| d.get_temp::<bool>(popup_id).unwrap_or(false));
    if open {
        let anchor = pos2((wr.max.x - 260.0).max(rect.min.x), rect.max.y + 4.0);
        let area = egui::Area::new(popup_id.with("area")).order(egui::Order::Foreground).fixed_pos(anchor).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    ui.set_min_width(250.0);
                    // our own layouts, the user's, then the rest; the pages are in the side menu
                    let all = crate::dock::names(&app.workspaces);
                    let ours: Vec<String> = crate::dock::LAYOUTS.iter().map(|n| (*n).to_owned()).collect();
                    let (jobs, yours): (Vec<String>, Vec<String>) = all
                        .into_iter()
                        .filter(|n| !ours.contains(n) && !crate::dock::PAGES.contains(&n.as_str()))
                        .partition(|n| crate::dock::WORKSPACES.contains(&n.as_str()));
                    for (heading, group) in [(tl!("Layouts"), ours), (tl!("Your own"), yours), (tl!("More"), jobs)] {
                        if group.is_empty() {
                            continue;
                        }
                        ui.label(egui::RichText::new(heading).size(11.5).color(t.text_dim));
                        for w in group {
                            let r = ui.selectable_label(app.ui.workspace == w, crate::i18n::t(&w));
                            app.auto.add(&format!("header.workspaces.to.{w}"), r.rect, &w);
                            if r.clicked() {
                                app.go_to_workspace(&w);
                                ui.ctx().data_mut(|d| d.insert_temp(popup_id, false));
                            }
                        }
                    }
                    ui.separator();
                    let mut side = app.workspaces.view.side_menu_shown();
                    let r = ui.checkbox(&mut side, tl!("Side Menu"));
                    app.auto.add("header.workspaces.sideMenu", r.rect, "Side Menu");
                    if r.changed() {
                        app.set_view_prefs(|v| v.side_menu = Some(side));
                    }
                    ui.horizontal(|ui| {
                        use crate::dock::EditBar;
                        ui.label(tl!("Editing bar"));
                        let place = app.workspaces.view.edit_bar_in(&app.ui.workspace);
                        for (id, to, label) in
                            [("above", EditBar::Above, tl!("Above")), ("below", EditBar::Below, tl!("Below")), ("hidden", EditBar::Hidden, tl!("Hidden"))]
                        {
                            let r = ui.selectable_label(place == to, label);
                            app.auto.add(&format!("header.workspaces.bar.{id}"), r.rect, label);
                            if r.clicked() {
                                app.set_view_prefs(|v| v.edit_bar = Some(to));
                            }
                        }
                    });
                    ui.separator();
                    // the actions of Window ▸ Workspaces, as in Premiere's workspace menu
                    let actions = [
                        ("reset", tl!("Reset to Saved Layout")),
                        ("saveChanges", tl!("Save Changes to this Workspace")),
                        ("saveAs", tl!("Save as New Workspace…")),
                        ("edit", tl!("Edit Workspaces…")),
                    ];
                    for (action, label) in actions {
                        let resp = ui.button(label);
                        app.auto.add(&format!("header.workspaces.{action}"), resp.rect, label);
                        if resp.clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(popup_id, false));
                            let ctx = ui.ctx().clone();
                            if let Err(e) = crate::menus::invoke(app, &ctx, &format!("window.workspace.{action}"), serde_json::json!({})) {
                                app.ui.status = e;
                            }
                        }
                    }
                });
            });
        });
        if area.response.clicked_elsewhere() && !wresp.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(popup_id, false));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_name_uppercasing_is_turkish_aware() {
        crate::i18n::set_current(crate::i18n::Language::Tr);
        assert_eq!(crate::i18n::to_uppercase("Birleştirme"), "BİRLEŞTİRME");
        assert_eq!(crate::i18n::to_uppercase("Altyazılar ve Grafikler"), "ALTYAZILAR VE GRAFİKLER");
        crate::i18n::set_current(crate::i18n::Language::En);
        assert_eq!(crate::i18n::to_uppercase("Birleştirme"), "BIRLEŞTIRME");
    }
}
