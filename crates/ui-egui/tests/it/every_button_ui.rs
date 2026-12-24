//! Every registered control of every panel is clicked, each from the same fresh state, and has to do something: change
//! the project, the app's state, what is drawn, or say why not. A click that changes nothing is a dead button.
//!
//! `FILMCRAFT_SWEEP_OUT=<dir>` writes what every click did, one line each, for reading.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;

use crate::support::{Drive, Launch, builder, demo_session, driver, painted_texts};
use serde_json::{Value, json};

driver!(Driver);

/// The demo project with a clip open in Source, a video clip and its sound selected, and the playhead inside them.
fn fresh(panel: &str) -> Driver {
    let mut d = Driver::open(demo_session(), builder());
    let (item, clips, inside) = {
        let app = d.app();
        let session = &app.session;
        let id = session.state.active_sequence.expect("a sequence");
        let Some(filmcraft_project::ItemKind::Sequence(seq)) = session.project.item(id).map(|i| i.kind.clone()) else { panic!("no sequence") };
        let v = seq.video_tracks.iter().find_map(|t| t.items.first()).expect("a video clip").clone();
        let a = seq.audio_tracks.iter().find_map(|t| t.items.first()).map(|c| c.id.0);
        let mut clips = vec![v.id.0];
        clips.extend(a);
        (5u64, clips, v.start.0 + v.duration.0 / 3)
    };
    d.exec("source.open", json!({"item": item}));
    d.exec("timeline.select", json!({"clips": clips}));
    d.app().session.set_playhead(filmcraft_time::Tick(inside));
    d.ok("ui.menu.invoke", json!({"id": format!("window.panel.{panel}")}));
    d.frames(4);
    d
}

fn hash(v: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// What the app holds and shows: project, state, elements, texts, and every painted shape.
#[derive(PartialEq, Clone)]
struct Seen {
    parts: Vec<(&'static str, u64)>,
}

/// Where a shape is and what colour it has: a toggle may change nothing but its colour.
fn look(shape: &egui::Shape, out: &mut String) {
    use std::fmt::Write as _;
    let _ = match shape {
        egui::Shape::Vec(v) => return v.iter().for_each(|s| look(s, out)),
        egui::Shape::Rect(r) => write!(out, "{:?}{:?}{:?}", r.rect, r.fill, r.stroke),
        egui::Shape::Circle(c) => write!(out, "{:?}{:?}{:?}{:?}", c.center, c.radius, c.fill, c.stroke),
        egui::Shape::LineSegment { points, stroke } => write!(out, "{points:?}{stroke:?}"),
        egui::Shape::Path(p) => write!(out, "{:?}{:?}{:?}", p.visual_bounding_rect(), p.fill, p.stroke.color),
        egui::Shape::Mesh(m) => write!(out, "{:?}{:?}", m.calc_bounds(), m.vertices.first().map(|v| v.color)),
        other => write!(out, "{:?}", other.visual_bounding_rect()),
    };
}

fn seen(d: &mut Driver) -> Seen {
    let mut ui = d.ok("ui.inspect", json!({}));
    for volatile in ["fps", "playback", "keyboardFocus"] {
        ui[volatile] = if volatile == "playback" { ui[volatile]["playing"].clone() } else { Value::Null };
    }
    let elements = d.ok("ui.elements", json!({"prefix": ""}));
    let project = serde_json::to_string(&d.app().session.project).unwrap();
    let state = format!("{:?}", d.app().session.state);
    let prefs = serde_json::to_string(&d.app().session.prefs).unwrap();
    let texts: Vec<String> = painted_texts(&d.harness).iter().map(|t| t.galley.text().to_string()).collect();
    let mut shapes = String::new();
    for s in &d.harness.output().shapes {
        look(&s.shape, &mut shapes);
    }
    let commands = d.harness.output().platform_output.commands.len();
    Seen {
        parts: vec![
            ("project", hash(&project)),
            ("state", hash(&state)),
            ("prefs", hash(&prefs)),
            ("ui", hash(&ui.to_string())),
            ("elements", hash(&elements.to_string())),
            ("texts", hash(&texts)),
            ("shapes", hash(&shapes)),
            ("commands", hash(&commands)),
        ],
    }
}

/// Clicks `id` of `panel` in a fresh app; which parts changed, and the status line after.
fn click(panel: &str, id: &str) -> (Vec<&'static str>, String) {
    click_in(fresh(panel), id)
}

fn click_in(mut d: Driver, id: &str) -> (Vec<&'static str>, String) {
    // the click moves the panel focus and leaves the pointer there: do both first, off any control
    let Some([x, y, w, h]) = d.element(id) else { return (vec!["gone"], String::new()) };
    d.ok("ui.move", json!({"x": 2.0, "y": 978.0}));
    d.frames(4);
    let before = seen(&mut d);
    d.ok("ui.click", json!({"x": x + w / 2.0, "y": y + h / 2.0}));
    d.frames(3);
    d.ok("ui.move", json!({"x": 2.0, "y": 978.0}));
    d.frames(4);
    let after = seen(&mut d);
    let changed = before.parts.iter().zip(&after.parts).filter(|(b, a)| b != a).map(|(b, _)| b.0).collect();
    (changed, d.app().ui.status.clone())
}

fn sweep(panels: &[&str]) {
    let mut log = String::new();
    for panel in panels {
        let mut d = fresh(panel);
        let Some([px, py, pw, ph]) = d.element(&format!("panel.{panel}")) else { panic!("{panel} did not open") };
        let mut found: Vec<(String, String)> = Vec::new();
        for e in d.elements("") {
            let id = e["id"].as_str().unwrap().to_string();
            let r: Vec<f32> = e["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
            let inside = cx > px && cx < px + pw && cy > py && cy < py + ph;
            if inside && !id.starts_with("panel.") && !id.starts_with("dock.") && !found.iter().any(|(f, _)| *f == id) {
                found.push((id, format!("{} enabled={}", e["label"].as_str().unwrap_or("").replace(['\n', '\t'], " "), e["enabled"])));
            }
        }
        for (id, label) in found {
            let (changed, status) = click(panel, &id);
            log.push_str(&format!("{panel}\t{id}\t{label}\t{}\t{status}\n", if changed.is_empty() { "NOTHING".into() } else { changed.join(",") }));
        }
    }
    finish(panels[0], &log);
}

/// What a single click rightly leaves alone, by the end or the start of its id: sliders, dials, resize handles, text
/// fields and rows that only show something; what is already chosen; and what the demo project has nothing for (an
/// event to clear, a marker to delete, a template to remove, words to speak). Some lie past the edge of a short panel.
const QUIET: &[&str] = &[
    // dragged, typed in or double-clicked
    "*.fader",
    "*.pan",
    "*.gain",
    "*.lowCut",
    "*.low",
    "*.mid",
    "*.high",
    "*.comp",
    "*.reverb",
    "desk.scroll",
    "*.resize",
    "*.volume",
    "*.picture",
    "*.playhead",
    "*.track",
    "*.zoomBar",
    "*.lane",
    "*.search",
    "*.timecode",
    "source.drag.*",
    "source.range.*",
    "tts.text",
    "generate.text",
    "notes.text",
    "timecode.row.*",
    "mediaBrowser.path",
    "properties.speed",
    "markers.search",
    // only shown
    "audioMeters*",
    "*.meter",
    "*.name",
    "*.count",
    "*.breadcrumb",
    "*.header*",
    "info.*",
    "metadata.*",
    "scopes.space",
    "mediaBrowser.tree.*",
    "script.getStarted*",
    "script.toolbar",
    "project.empty",
    // chosen already, or with nothing to act on in the demo project
    "*.tab.*",
    "*.view.*",
    "history.row.0",
    "tools.Selection",
    "markers.scope.*",
    "generate.source.frame",
    "timeline.clip.*",
    "*.goIn",
    "*.stepBack",
    "*.back",
    "*.forward",
    "*.up",
    "events.clearAll",
    "markers.bulkColor",
    "markers.deleteSelected",
    "gfxTemplates.apply",
    "gfxTemplates.remove",
    "project.button.clip.automateToSequence",
    "project.button.project.delete",
    "tts.preview",
    "tts.save",
    "effectControls.motion.scale_width*",
    "effectControls.motion.0.scale_width*",
    // ask for a file through the host, which a headless app has none of
    "script.import",
    "text.captions.import",
    "gfxTemplates.install",
    "file.open",
    "file.exportAle",
    "file.saveAll",
    "file.save",
    "file.saveAs",
    "file.saveCopy",
    "file.import",
    "file.importImageSequence",
    "file.mediaPropertiesFile",
    "graphics.newFromFile",
    "graphics.template.install",
    "help.filmcraftHelp",
    // menu commands that are how the demo project already stands
    "view.pausedRes.full",
    "view.playbackRes.half",
    "view.display.composite",
    "view.zoomToSequence",
    "view.magnification.fit",
    "view.resetInterfaceZoom",
    "view.theme.dark",
    "window.workspace.editing",
    "window.workspace.reset",
    "window.panel.Timeline",
    "bar.zoom.fit",
    "header.mode.edit",
    "side.Edit",
    "bar.tool.Selection",
    "header.undo",
    "header.redo",
    // past the edge of the short panel of this window
    "effectControls.effect.volume*",
    "mediaBrowser.entry.*",
    "timeline.track.A2.*",
    "timeline.track.V3.*",
];

fn quiet(id: &str) -> bool {
    QUIET.iter().any(|q| match (q.strip_prefix('*'), q.strip_suffix('*')) {
        (Some(end), None) => id.ends_with(end),
        (Some(_), Some(_)) => id.contains(q.trim_matches('*')),
        (None, Some(start)) => id.starts_with(start),
        (None, None) => id == *q,
    })
}

fn finish(name: &str, log: &str) {
    if let Some(dir) = std::env::var_os("FILMCRAFT_SWEEP_OUT") {
        let path = std::path::Path::new(&dir).join(format!("{name}.tsv"));
        std::fs::File::create(path).unwrap().write_all(log.as_bytes()).unwrap();
    }
    let dead: Vec<&str> = log.lines().filter(|l| l.contains("\tNOTHING\t") && !l.split('\t').nth(1).is_some_and(quiet)).collect();
    assert!(dead.is_empty(), "these do nothing when clicked:\n{}", dead.join("\n"));
}

/// Every part of the window outside the panels: the header, the side menu, the editing bar.
#[test]
#[ignore = "clicks every control in a fresh app; run it before a release"]
fn sweep_window() {
    let mut log = String::new();
    let studio = || {
        let mut d = fresh("Timeline");
        d.app().set_workspace("Studio");
        d.frames(4);
        d
    };
    let mut d = studio();
    let ids: Vec<String> = ["header.", "side.", "bar."].iter().flat_map(|p| d.ids(p)).collect();
    assert!(ids.len() > 30, "{ids:?}");
    for id in ids {
        let (changed, status) = click_in(studio(), &id);
        log.push_str(&format!("window\t{id}\t\t{}\t{status}\n", if changed.is_empty() { "NOTHING".into() } else { changed.join(",") }));
    }
    finish("window", &log);
}

/// Every enabled menu command: runs, and changes something or says why not. `part` of 4.
fn sweep_menus(part: usize) {
    let mut log = String::new();
    let items: Vec<_> = filmcraft_ui_egui::menus::menu_items(fresh("Timeline").app()).into_iter().filter(|i| i.enabled).collect();
    for item in items.iter().skip(part).step_by(4) {
        let mut d = fresh("Timeline");
        let before = seen(&mut d);
        d.app().ui.status = String::new();
        let answer = d.call("ui.menu.invoke", json!({"id": item.id}));
        d.frames(5);
        let after = seen(&mut d);
        let changed: Vec<&str> = before.parts.iter().zip(&after.parts).filter(|(b, a)| b != a).map(|(b, _)| b.0).collect();
        let said = if answer["ok"] == json!(true) { d.app().ui.status.clone() } else { answer["error"].to_string() };
        let what = if !changed.is_empty() {
            changed.join(",")
        } else if said.is_empty() {
            "NOTHING".into()
        } else {
            "said".into()
        };
        log.push_str(&format!("menu\t{}\t{} > {}\t{what}\t{said}\n", item.id, item.path.join(" > "), item.label));
    }
    finish(&format!("menu{part}"), &log);
}

#[test]
#[ignore = "runs every menu command in a fresh app; run it before a release"]
fn sweep_menus_1() {
    sweep_menus(0);
}
#[test]
#[ignore = "runs every menu command in a fresh app; run it before a release"]
fn sweep_menus_2() {
    sweep_menus(1);
}
#[test]
#[ignore = "runs every menu command in a fresh app; run it before a release"]
fn sweep_menus_3() {
    sweep_menus(2);
}
#[test]
#[ignore = "runs every menu command in a fresh app; run it before a release"]
fn sweep_menus_4() {
    sweep_menus(3);
}

#[test]
#[ignore = "clicks every control in a fresh app; run it before a release"]
fn sweep_media() {
    sweep(&["Project", "MediaBrowser", "Libraries", "Info", "Effects", "Markers", "History", "Tools"]);
}
#[test]
#[ignore = "clicks every control in a fresh app; run it before a release"]
fn sweep_monitors() {
    sweep(&["Source", "Program", "ReferenceMonitor", "Timeline", "Timecode"]);
}
#[test]
#[ignore = "clicks every control in a fresh app; run it before a release"]
fn sweep_inspectors() {
    sweep(&["EffectControls", "Properties", "LumetriColor", "LumetriScopes", "EssentialGraphics", "Generate", "Text"]);
}
#[test]
#[ignore = "clicks every control in a fresh app; run it before a release"]
fn sweep_sound() {
    sweep(&[
        "AudioMeters",
        "SoundDesk",
        "AudioTrackMixer",
        "AudioClipMixer",
        "EssentialSound",
        "TextToSpeech",
        "Metadata",
        "Script",
        "Events",
        "Progress",
        "ProjectNotes",
    ]);
}
