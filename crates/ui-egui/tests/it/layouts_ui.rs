//! Gradespace Video's own layouts (Studio, Classic, Focus), the side menu, the editing bar, the picture's zoom
//! buttons and the header.
//!
//! `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` also writes `layout-*.png` there.

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};
use filmcraft_ui_egui::dock::{LAYOUTS, LayoutExt as _, PanelKind};
use filmcraft_ui_egui::state::{Mode, Tool};
use serde_json::json;

driver!(Driver);

/// The demo project in `layout`, its first video clip chosen and the playhead inside it.
fn open(layout: &str) -> Driver {
    let mut d = Driver::open(demo_session(), with_snapshots(builder()));
    let (id, inside) = {
        let c = first_clip(&mut d);
        (c.0, c.1 + c.2 / 3)
    };
    d.exec("timeline.select", json!({"clips": [id]}));
    d.app().session.set_playhead(filmcraft_time::Tick(inside));
    d.app().set_workspace(layout);
    d.frames(6);
    d
}

/// The first video clip's id, start and length.
fn first_clip(d: &mut Driver) -> (u64, i64, i64) {
    let s = &d.app().session;
    let seq = s.active_sequence().expect("a sequence");
    let c = seq.video_tracks.iter().find_map(|t| t.items.first()).expect("a video clip");
    (c.id.0, c.start.0, c.duration.0)
}

fn clips(d: &mut Driver) -> usize {
    d.app().session.active_sequence().unwrap().video_tracks.iter().map(|t| t.items.len()).sum()
}

#[test]
fn every_layout_shows_the_timeline_the_viewer_and_the_side_menu() {
    for mode in ["dark", "light"] {
        for layout in LAYOUTS {
            let mut d = open(layout);
            d.app().session.prefs.appearance.appearance_mode = mode.into();
            for id in ["panel.Timeline", "panel.Program", "side.Media", "side.Generate"] {
                assert!(d.has(id), "{layout}: no {id}");
            }
            save_snapshot(&mut d, 30, &format!("layout-{}-{mode}.png", layout.to_lowercase()));
        }
    }
}

#[test]
fn each_side_menu_item_opens_its_own_page_and_edit_comes_back() {
    let mut d = open("Focus");
    for (item, workspace, panels) in [
        ("Assistant", "Assistant", &[PanelKind::Assistant, PanelKind::Program, PanelKind::Timeline][..]),
        ("Media", "Media", &[PanelKind::MediaBrowser, PanelKind::Project, PanelKind::Source]),
        ("Titles", "Titles", &[PanelKind::EssentialGraphics, PanelKind::Program]),
        ("Captions", "Captions and Graphics", &[PanelKind::Text, PanelKind::Program]),
        ("Audio", "Audio", &[PanelKind::SoundDesk, PanelKind::Program]),
        ("Effects", "Effects", &[PanelKind::Effects, PanelKind::EffectControls, PanelKind::Program]),
        ("Colour", "Color", &[PanelKind::LumetriColor, PanelKind::LumetriScopes, PanelKind::Program]),
        ("Maps", "Generate", &[PanelKind::Generate, PanelKind::Program]),
        ("Generate", "Generate", &[PanelKind::Generate, PanelKind::Program]),
    ] {
        d.click(&format!("side.{item}"));
        d.frames(4);
        assert_eq!(d.app().ui.workspace, workspace);
        for panel in panels.iter().chain(&[PanelKind::Timeline]) {
            assert!(d.app().ui.dock.is_visible(*panel), "{item} shows {panel:?}");
        }
        save_snapshot(&mut d, 30, &format!("layout-page-{}.png", item.to_lowercase()));
        if item == "Colour" {
            d.click("lumetri.add");
            d.frames(3);
            assert!(!d.has("lumetri.add"), "the grade's controls take its place");
            save_snapshot(&mut d, 30, "layout-page-colour-graded.png");
        }
    }
    d.click("side.Edit");
    d.frames(3);
    assert_eq!(d.app().ui.workspace, "Focus", "Edit is the layout the user chose");
}

#[test]
fn a_page_comes_back_as_the_user_left_it_until_it_is_reset() {
    let mut d = open("Studio");
    d.click("side.Audio");
    d.ok("ui.panel.close", json!({"panel": "EssentialSound"}));
    d.click("side.Edit");
    d.click("side.Audio");
    d.frames(3);
    assert!(!d.app().ui.dock.contains(&PanelKind::EssentialSound), "the panel closed on the page stays closed");
    d.menu("window.workspace.reset");
    d.frames(3);
    assert!(d.app().ui.dock.contains(&PanelKind::EssentialSound), "Reset brings it back");
    d.click("side.Edit");
    d.click("side.Audio");
    assert!(d.app().ui.dock.contains(&PanelKind::EssentialSound), "and it stays");
}

#[test]
fn the_side_menu_and_the_editing_bar_are_set_from_the_layout_menu() {
    let mut d = open("Studio");
    save_open_menu(&mut d);
    d.click("header.workspaces.sideMenu");
    d.frames(2);
    assert!(!d.has("side.Media"), "the side menu is hidden");
    d.click("header.workspaces.sideMenu");
    d.click("header.workspaces.bar.hidden");
    d.frames(2);
    assert!(d.has("side.Media") && !d.has("bar.trim.ripplePrevious"), "the bar is hidden and the menu back");
    d.click("header.workspaces.bar.above");
    d.click("header.workspaces.to.Classic");
    d.frames(3);
    assert_eq!(d.app().ui.workspace, "Classic");
    assert!(d.has("bar.trim.ripplePrevious"));
}

fn save_open_menu(d: &mut Driver) {
    d.click("header.workspaces");
    d.frames(2);
    save_snapshot(d, 10, "layout-menu.png");
}

#[test]
fn the_bar_picks_tools_cuts_at_the_playhead_and_undo_in_the_header_takes_it_back() {
    let mut d = open("Studio");
    d.click("bar.tool.Razor");
    assert_eq!(d.app().ui.tool, Tool::Razor);
    d.click("bar.tool.Selection");
    assert_eq!(d.app().ui.tool, Tool::Selection);
    let before = clips(&mut d);
    d.click("bar.sequence.addEdit");
    d.frames(2);
    assert!(clips(&mut d) > before, "Split cuts the clip");
    d.click("header.undo");
    d.frames(2);
    assert_eq!(clips(&mut d), before, "Undo joins it again");
    d.click("header.redo");
    d.frames(2);
    assert!(clips(&mut d) > before, "Redo cuts it again");
}

#[test]
fn zooming_to_the_chosen_clip_fills_the_timeline_with_it() {
    let mut d = open("Studio");
    let (id, ..) = first_clip(&mut d);
    let whole = d.expect_rect("panel.Timeline")[2];
    let width = |d: &mut Driver| d.element_rect(&format!("timeline.clip.{id}")).map_or(0.0, |r| r[2]);
    d.click("bar.zoom.fit");
    d.frames(3);
    let fit = width(&mut d);
    let (tracks, total) = {
        let end = d.app().session.active_sequence().unwrap().duration().seconds();
        (d.expect_rect("timeline.tracks")[2], end * d.app().ui.timeline.pps)
    };
    assert!(total > tracks * 0.8 && total <= tracks, "Fit shows the whole film across the timeline: {total} of {tracks}");
    d.click("bar.zoom.clip");
    d.frames(3);
    let close = width(&mut d);
    assert!(close > fit && close > whole * 0.5 && close <= whole, "fit {fit}, clip {close}, panel {whole}");
    d.click("bar.zoom.out");
    d.frames(3);
    assert!(width(&mut d) < close, "− shows more");
    let out = width(&mut d);
    d.click("bar.zoom.in");
    d.frames(3);
    assert!(width(&mut d) > out, "+ shows less");
}

#[test]
fn the_viewer_zooms_a_step_from_fit_and_goes_full_screen() {
    let mut d = open("Studio");
    assert_eq!(d.app().ui.program.zoom, None);
    d.click("program.zoomIn");
    d.frames(2);
    let once = d.app().ui.program.zoom.expect("a magnification");
    d.click("program.zoomIn");
    d.frames(2);
    assert!(d.app().ui.program.zoom.unwrap() > once);
    d.click("program.zoomOut");
    d.frames(2);
    assert_eq!(d.app().ui.program.zoom, Some(once));
    d.click("program.fullScreen");
    d.frames(2);
    assert!(d.app().ui.fullscreen_program);
}

#[test]
fn the_header_switches_the_page() {
    let mut d = open("Studio");
    for (id, mode) in [("import", Mode::Import), ("export", Mode::Export), ("edit", Mode::Edit)] {
        d.click(&format!("header.mode.{id}"));
        d.frames(3);
        assert_eq!(d.app().ui.mode, mode);
    }
}
