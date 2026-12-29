//! Gradespace Video: the side menu, the pages a film is made on (Media, Edit, Titles, Captions, Audio, …) down the
//! left of the window. Each opens a whole workspace laid out for that work, as the pages of DaVinci Resolve do; Edit
//! goes back to the editing layout last used. A page comes back as the user left it. View ▸ Side Menu hides it.

use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::FilmcraftApp;
use crate::dock::PAGES;
use crate::icons::{self, Icon};
use crate::panels::generate::Kind;
use crate::theme::Tokens;

pub const WIDTH: f32 = 82.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Media,
    Edit,
    Titles,
    Captions,
    Audio,
    Effects,
    Colour,
    Maps,
    Generate,
    Assistant,
}

impl Section {
    pub const ALL: [Section; 10] = [
        Section::Media,
        Section::Edit,
        Section::Titles,
        Section::Captions,
        Section::Audio,
        Section::Effects,
        Section::Colour,
        Section::Maps,
        Section::Generate,
        Section::Assistant,
    ];

    fn label(self) -> &'static str {
        match self {
            Section::Media => tl!("Media"),
            Section::Edit => tl!("Edit"),
            Section::Titles => tl!("Titles"),
            Section::Captions => tl!("Captions"),
            Section::Audio => tl!("Audio"),
            Section::Effects => tl!("Effects"),
            Section::Colour => tl!("Colour"),
            Section::Maps => tl!("Maps"),
            Section::Generate => tl!("Generate"),
            Section::Assistant => tl!("Assistant"),
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Section::Media => tl!("Your clips, photos and sounds"),
            Section::Edit => tl!("Cut the film together, in the layout you chose"),
            Section::Titles => tl!("Titles and graphics"),
            Section::Captions => tl!("Captions and transcript"),
            Section::Audio => tl!("Mix the sound, clean up voices and add spoken text"),
            Section::Effects => tl!("Effects, transitions and camera moves"),
            Section::Colour => tl!("Colour grading and scopes"),
            Section::Maps => tl!("Make a map opening"),
            Section::Generate => tl!("Make shots, music, sounds and voices"),
            Section::Assistant => tl!("Say what to change, and choose from its suggestions"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::Media => Icon::Folder,
            Section::Edit => Icon::Film,
            Section::Titles => Icon::Type,
            Section::Captions => Icon::Captions,
            Section::Audio => Icon::Music,
            Section::Effects => Icon::Nest,
            Section::Colour => Icon::Palette,
            Section::Maps => Icon::MapPin,
            Section::Generate => Icon::Robot,
            Section::Assistant => Icon::Chat,
        }
    }

    /// The page it opens; `None` is the user's editing layout.
    fn page(self) -> Option<&'static str> {
        Some(match self {
            Section::Media => "Media",
            Section::Edit => return None,
            Section::Titles => "Titles",
            Section::Captions => "Captions and Graphics",
            Section::Audio => "Audio",
            Section::Effects => "Effects",
            Section::Colour => "Color",
            Section::Maps | Section::Generate => "Generate",
            Section::Assistant => "Assistant",
        })
    }

    /// Whether its page is the one on show.
    fn shown(self, app: &FilmcraftApp) -> bool {
        let at = app.ui.workspace.as_str();
        match self {
            Section::Edit => !PAGES.contains(&at),
            Section::Maps => at == "Generate" && app.ui.generate.kind == Kind::Map,
            Section::Generate => at == "Generate" && app.ui.generate.kind != Kind::Map,
            _ => self.page() == Some(at),
        }
    }
}

/// Open `section`'s page.
pub fn open(app: &mut FilmcraftApp, section: Section) {
    match section {
        Section::Maps => app.ui.generate.kind = Kind::Map,
        Section::Generate if app.ui.generate.kind == Kind::Map => app.ui.generate.kind = Kind::Video,
        _ => {}
    }
    match section.page() {
        Some(page) => app.go_to_workspace(page),
        None if section.shown(app) => {}
        None => {
            let layout = app.edit_layout();
            app.go_to_workspace(&layout);
        }
    }
}

pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui, rect: Rect) {
    let t = app.tokens;
    ui.painter().rect_filled(rect, 0.0, t.header_bg);
    let n = Section::ALL.len() as f32;
    let h = ((rect.height() - 12.0) / n).clamp(24.0, 66.0);
    let names = h >= 44.0;
    for (i, section) in Section::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.min.x + 5.0, rect.min.y + 6.0 + i as f32 * h), vec2(rect.width() - 10.0, h - 4.0));
        if r.max.y > rect.max.y {
            break;
        }
        let on = section.shown(app);
        let label = section.label();
        let resp = ui.interact(r, egui::Id::unique(("side-menu", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
        app.auto.add_response(&format!("side.{section:?}"), &resp, label);
        let p = ui.painter();
        if on {
            p.rect_filled(r, 8.0, t.accent);
        } else if resp.hovered() {
            p.rect_filled(r, 8.0, t.hover);
        }
        let ink = if on { Color32::WHITE } else { t.text };
        let icon = if names { pos2(r.center().x, r.center().y - 9.0) } else { r.center() };
        let side = if names { 23.0 } else { (h - 8.0).min(20.0) };
        icons::paint(p, Rect::from_center_size(icon, vec2(side, side)), section.icon(), ink);
        if names {
            // a longer name in another language is cut with an ellipsis, never mid-letter
            let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), Tokens::semibold(12.0), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 4.0);
            let galley = p.layout_job(job);
            p.galley(Align2::CENTER_CENTER.anchor_size(pos2(r.center().x, r.center().y + 14.0), galley.size()).min, galley, ink);
        }
        if resp.has_focus() {
            p.rect_stroke(r, 8.0, Stroke::new(1.5, if on { Color32::WHITE } else { t.focus }), StrokeKind::Inside);
        }
        let resp = resp.on_hover_text(if names { section.tip().to_owned() } else { format!("{label}: {}", section.tip()) });
        if resp.clicked() {
            open(app, section);
        }
    }
}
