//! Drawing the map: the ground from tiles, the names, the pin and the credit.

use std::collections::HashMap;
use std::f64::consts::PI;

use filmcraft_text::layout::{ParagraphStyle, TextStyle, layout};
use filmcraft_text::raster::IDENTITY;
use filmcraft_text::render::layout_path;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

use crate::tile::{Fill, Line, Size, Tile, UNIT};

/// The words the map data's licences ask for, on every frame.
pub const CREDIT: &str = "OpenFreeMap  © OpenMapTiles  Data from OpenStreetMap";

/// The finest squares there are; closer views enlarge them, and lines stay sharp.
pub const FINEST: u32 = 14;
/// How far past a level's own zoom it is still used.
const LAG: f64 = 0.6;
/// The part of a level over which the next one fades in.
const FADE: f64 = 0.25;

/// How far the camera is turned at the start, in degrees; it is level on arrival.
pub const TURN: f64 = -16.0;

pub type Key = (u32, u32, u32);
pub type Tiles = HashMap<Key, std::sync::Arc<Tile>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Look {
    #[default]
    Night,
    Paper,
    Clear,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Night, Look::Paper, Look::Clear];
    pub fn id(self) -> &'static str {
        match self {
            Look::Night => "night",
            Look::Paper => "paper",
            Look::Clear => "clear",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Look::Night => "Night",
            Look::Paper => "Warm paper",
            Look::Clear => "Clear day",
        }
    }
}

struct Colours {
    land: u32,
    town: u32,
    green: u32,
    sand: u32,
    ice: u32,
    water: u32,
    building: u32,
    side: u32,
    edge: u32,
    path: u32,
    rail: u32,
    minor: u32,
    main: u32,
    motorway: u32,
    border: u32,
    text: u32,
    halo: u32,
    pin: u32,
    card: u32,
    card_text: u32,
}

impl Look {
    fn colours(self) -> Colours {
        match self {
            Look::Night => Colours {
                land: 0x1c2840,
                town: 0x202d47,
                green: 0x1b3539,
                sand: 0x30374a,
                ice: 0x2c3a52,
                water: 0x0a1526,
                building: 0x33435f,
                side: 0x141d30,
                edge: 0x172238,
                path: 0x3a4a68,
                rail: 0x435371,
                minor: 0x465778,
                main: 0x85806f,
                motorway: 0xd9a35c,
                border: 0x7486a8,
                text: 0xe8edf6,
                halo: 0x0c1422,
                pin: 0xff6b4a,
                card: 0xffffff,
                card_text: 0x141d2e,
            },
            Look::Paper => Colours {
                land: 0xf4eee2,
                town: 0xeee5d5,
                green: 0xdbe2c4,
                sand: 0xf0e3c0,
                ice: 0xfaf8f3,
                water: 0xb2ced6,
                building: 0xdccdb6,
                side: 0xbfae94,
                edge: 0xd8c9b0,
                path: 0xd2c2a7,
                rail: 0xc4b59c,
                minor: 0xfffdf8,
                main: 0xfbe6b4,
                motorway: 0xecb667,
                border: 0x9c8a70,
                text: 0x3b3226,
                halo: 0xf8f3e9,
                pin: 0xc8412b,
                card: 0x3b3226,
                card_text: 0xffffff,
            },
            Look::Clear => Colours {
                land: 0xf3f5f7,
                town: 0xe9edf1,
                green: 0xcfe6d2,
                sand: 0xf3ecd6,
                ice: 0xffffff,
                water: 0xa3cdf0,
                building: 0xd5dce4,
                side: 0xb4bfcb,
                edge: 0xc9d2dc,
                path: 0xc5ced9,
                rail: 0xb8c2ce,
                minor: 0xffffff,
                main: 0xffedb8,
                motorway: 0xf9c25c,
                border: 0x7d8da1,
                text: 0x1d2a3a,
                halo: 0xffffff,
                pin: 0xe0402f,
                card: 0x1d2a3a,
                card_text: 0xffffff,
            },
        }
    }
}

fn channels(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((rgb >> s) & 0xff) as f32 / 255.0)
}

fn colour(rgb: u32, alpha: f32) -> Color {
    let [r, g, b] = channels(rgb);
    Color::from_rgba(r, g, b, alpha.clamp(0.0, 1.0)).unwrap_or(Color::BLACK)
}

fn mix(from: u32, to: u32, t: f32) -> Color {
    let (a, b) = (channels(from), channels(to));
    let t = t.clamp(0.0, 1.0);
    let at = |i: usize| (a[i] + (b[i] - a[i]) * t).clamp(0.0, 1.0);
    Color::from_rgba(at(0), at(1), at(2), 1.0).unwrap_or(Color::BLACK)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(c);
    p
}

/// 0 to 1 while `x` goes from `a` to `b`, slow at both ends.
pub fn ease(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Position on the whole-world square, 0 to 1 from the top left.
pub fn world(lat: f64, lon: f64) -> (f64, f64) {
    let lat = lat.clamp(-85.05, 85.05).to_radians();
    ((lon + 180.0) / 360.0, (1.0 - lat.tan().asinh() / PI) / 2.0)
}

/// Where the camera is.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub centre: (f64, f64),
    pub zoom: f64,
    pub turn: f64,
    pub w: u32,
    pub h: u32,
}

impl View {
    /// Size of drawn things relative to a frame 1080 pixels on its shorter side.
    fn unit(&self) -> f64 {
        f64::from(self.w.min(self.h)) / 1080.0
    }
    fn world_px(&self) -> f64 {
        512.0 * self.zoom.exp2() * self.unit()
    }
    fn screen(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = ((x - self.centre.0) * self.world_px(), (y - self.centre.1) * self.world_px());
        let (sin, cos) = self.turn.sin_cos();
        (dx * cos - dy * sin + f64::from(self.w) / 2.0, dx * sin + dy * cos + f64::from(self.h) / 2.0)
    }

    /// The level drawn, and how much of the next one shows over it.
    fn levels(&self) -> (u32, f64) {
        let at = (self.zoom - LAG).max(0.0);
        let level = at.floor() as u32;
        if level >= FINEST {
            return (FINEST, 0.0);
        }
        (level, ease(1.0 - FADE, 1.0, at.fract()))
    }

    /// Squares of `level` in view, each with its column before wrapping round the world.
    fn squares(&self, level: u32) -> Vec<(i64, u32)> {
        let n = f64::from(1u32 << level);
        let reach = f64::from(self.w).hypot(f64::from(self.h)) / 2.0 / self.world_px();
        let range = |c: f64| ((c - reach) * n).floor() as i64..=((c + reach) * n).floor() as i64;
        let mut out = Vec::new();
        for y in range(self.centre.1).filter(|y| (0..1i64 << level).contains(y)) {
            for x in range(self.centre.0) {
                let corner = |dx: f64, dy: f64| self.screen((x as f64 + dx) / n, (y as f64 + dy) / n);
                let c = [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)];
                let outside = c.iter().all(|p| p.0 < 0.0)
                    || c.iter().all(|p| p.0 > f64::from(self.w))
                    || c.iter().all(|p| p.1 < 0.0)
                    || c.iter().all(|p| p.1 > f64::from(self.h));
                if !outside {
                    out.push((x, y as u32));
                }
            }
        }
        out
    }

    /// Every square this view draws.
    pub fn needs(&self) -> Vec<Key> {
        let (level, next) = self.levels();
        let wrap = |level: u32| move |(x, y): (i64, u32)| (level, x.rem_euclid(1 << level) as u32, y);
        let mut out: Vec<Key> = self.squares(level).into_iter().map(wrap(level)).collect();
        if next > 0.0 {
            out.extend(self.squares(level + 1).into_iter().map(wrap(level + 1)));
        }
        out
    }

    fn place(&self, level: u32, x: i64, y: u32) -> Transform {
        let n = f64::from(1u32 << level);
        let (ox, oy) = self.screen(x as f64 / n, f64::from(y) / n);
        let scale = self.world_px() / n / f64::from(UNIT);
        let (sin, cos) = self.turn.sin_cos();
        Transform::from_row((scale * cos) as f32, (scale * sin) as f32, (-scale * sin) as f32, (scale * cos) as f32, ox as f32, oy as f32)
    }
}

/// Line width at a zoom from known points, growing evenly between them; nothing before the first.
fn width(zoom: f64, points: &[(f64, f64)]) -> f64 {
    let Some(first) = points.first() else { return 0.0 };
    if zoom < first.0 {
        return 0.0;
    }
    for pair in points.windows(2) {
        let ((z0, w0), (z1, w1)) = (pair[0], pair[1]);
        if zoom <= z1 {
            return w0 * (w1 / w0).powf((zoom - z0) / (z1 - z0));
        }
    }
    points.last().map_or(0.0, |p| p.1)
}

fn line_width(line: Line, zoom: f64) -> f64 {
    let points: &[(f64, f64)] = match line {
        Line::River => &[(7.0, 0.4), (14.0, 3.0), (17.0, 9.0)],
        Line::Path => &[(14.0, 0.3), (17.0, 2.4)],
        Line::Rail => &[(11.0, 0.4), (17.0, 2.4)],
        Line::Minor => &[(12.0, 0.2), (14.0, 2.0), (17.0, 13.0)],
        Line::Middle => &[(9.5, 0.2), (14.0, 4.0), (17.0, 18.0)],
        Line::Main => &[(7.0, 0.2), (10.0, 1.4), (14.0, 6.0), (17.0, 23.0)],
        // earlier squares hold many more roads than the next ones, which would vanish on the way
        Line::Motorway => &[(6.6, 0.2), (10.0, 2.6), (14.0, 8.0), (17.0, 28.0)],
        Line::Region => &[(4.0, 0.4), (10.0, 1.4)],
        Line::Border => &[(0.0, 0.9), (6.0, 2.0), (12.0, 3.0)],
    };
    width(zoom, points)
}

/// The land, water, roads and buildings of one level.
fn ground(map: &mut Pixmap, view: &View, level: u32, tiles: &Tiles, c: &Colours) {
    map.fill(colour(c.water, 1.0));
    let unit = view.unit();
    let zoom = view.zoom;
    let placed: Vec<(&Tile, Transform)> = view
        .squares(level)
        .into_iter()
        .filter_map(|(x, y)| Some((tiles.get(&(level, x.rem_euclid(1 << level) as u32, y))?.as_ref(), view.place(level, x, y))))
        .collect();
    // open sea is a shape of its own in the data, so the land lies under everything
    if let Some(square) = Rect::from_ltrb(-1.0, -1.0, UNIT + 1.0, UNIT + 1.0) {
        for (_, at) in &placed {
            map.fill_rect(square, &paint(colour(c.land, 1.0)), *at, None);
        }
    }
    let mut fill = |kind: Fill, ink: Color, lift: f32| {
        let ink = paint(ink);
        for (tile, at) in &placed {
            for (_, path) in tile.fills.iter().filter(|f| f.0 == kind) {
                map.fill_path(path, &ink, FillRule::Winding, at.post_translate(0.0, lift), None);
            }
        }
    };
    fill(Fill::Town, mix(c.land, c.town, ease(7.0, 10.0, zoom) as f32), 0.0);
    fill(Fill::Green, mix(c.land, c.green, ease(3.0, 8.0, zoom) as f32), 0.0);
    fill(Fill::Sand, colour(c.sand, 1.0), 0.0);
    fill(Fill::Ice, colour(c.ice, 1.0), 0.0);
    fill(Fill::Water, colour(c.water, 1.0), 0.0);

    let mut stroke = |kind: Line, ink: Color, px: f64| {
        let ink = paint(ink);
        for (tile, at) in &placed {
            let scale = at.sx.hypot(at.ky).max(f32::MIN_POSITIVE);
            let pen = Stroke { width: (px * unit) as f32 / scale, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            for (_, path) in tile.lines.iter().filter(|l| l.0 == kind) {
                map.stroke_path(path, &ink, &pen, *at, None);
            }
        }
    };
    const ROADS: [Line; 4] = [Line::Minor, Line::Middle, Line::Main, Line::Motorway];
    // edges first, so that crossing roads join instead of cutting each other
    let edge = ease(12.5, 14.5, zoom);
    if edge > 0.0 {
        for road in ROADS {
            let px = line_width(road, zoom);
            if px > 0.0 {
                stroke(road, mix(c.land, c.edge, edge as f32), px + 2.0 * edge);
            }
        }
    }
    for line in Line::ALL {
        let px = line_width(line, zoom);
        if px <= 0.0 {
            continue;
        }
        let ink = match line {
            Line::River => c.water,
            Line::Path => c.path,
            Line::Rail => c.rail,
            Line::Minor | Line::Middle => c.minor,
            Line::Main => c.main,
            Line::Motorway => c.motorway,
            Line::Region | Line::Border => c.border,
        };
        stroke(line, colour(ink, if line == Line::Region { 0.5 } else { 1.0 }), px);
    }

    let built = ease(13.4, 14.6, zoom) as f32;
    if built > 0.0 {
        let mut fill = |ink: Color, lift: f64| {
            let ink = paint(ink);
            for (tile, at) in &placed {
                for (_, path) in tile.fills.iter().filter(|f| f.0 == Fill::Building) {
                    map.fill_path(path, &ink, FillRule::Winding, at.post_translate(0.0, (lift * unit) as f32), None);
                }
            }
        };
        let rise = 5.0 * ease(14.4, 16.6, zoom);
        if rise > 0.2 {
            fill(mix(c.town, c.side, built), rise);
        }
        fill(mix(c.town, c.building, built), 0.0);
    }
}

/// Words as one outline around (0, 0): centred across, the middle of the capitals at 0.
struct Words {
    path: Path,
    wide: f32,
}

fn words(text: &str, size: f32, style: &str) -> Option<Words> {
    // the bundled face, so that a film looks the same on every computer
    let family = filmcraft_text::fonts::DEFAULT_FAMILY;
    let l = layout(text, &TextStyle { family: family.into(), style: style.into(), size, ..Default::default() }, &ParagraphStyle::default());
    let outline = layout_path(&l, &IDENTITY);
    let (x0, _, x1, _) = outline.bounds()?;
    let base = l.lines.first().map_or(0.0, |line| line.baseline);
    let (dx, dy) = (-(x0 + x1) / 2.0, size * 0.35 - base);
    let mut path = PathBuilder::new();
    for contour in &outline.contours {
        let mut points = contour.iter();
        let Some(p) = points.next() else { continue };
        path.move_to(p.0 + dx, p.1 + dy);
        for p in points {
            path.line_to(p.0 + dx, p.1 + dy);
        }
        path.close();
    }
    Some(Words { path: path.finish()?, wide: x1 - x0 })
}

/// A place name on the ground.
struct Label {
    words: Words,
    size: f32,
    at: (f64, f64),
    /// The zooms it shows between.
    from: f64,
    to: f64,
}

/// Everything that stays the same through the film.
pub struct Scene {
    pub look: Look,
    pub tiles: Tiles,
    labels: Vec<Label>,
    title: Option<(Words, f32)>,
    credit: Option<(Words, f32)>,
}

impl Scene {
    pub fn new(look: Look, tiles: Tiles, title: &str, target: (f64, f64), w: u32, h: u32) -> Self {
        let unit = w.min(h) as f32 / 1080.0;
        let fit = |text: &str, size: f32, style: &str, most: f32| {
            let first = words(text, size, style)?;
            if first.wide <= most { Some((first, size)) } else { Some((words(text, size * most / first.wide, style)?, size * most / first.wide)) }
        };
        let title = Some(title.trim()).filter(|t| !t.is_empty()).and_then(|t| fit(t, 44.0 * unit, "SemiBold", w as f32 * 0.78));
        let credit = fit(CREDIT, 20.0 * unit, "Medium", w as f32 * 0.9);
        let labels = names(&tiles, target, w, h);
        Self { look, tiles, labels, title, credit }
    }

    /// Draw one frame. `pin` is how far the pin has landed (0 not there, 1 at rest).
    pub fn frame(&self, view: &View, pin: f64) -> Option<Pixmap> {
        let c = self.look.colours();
        let mut map = Pixmap::new(view.w, view.h)?;
        let (level, next) = view.levels();
        ground(&mut map, view, level, &self.tiles, &c);
        if next > 0.0 {
            let mut finer = Pixmap::new(view.w, view.h)?;
            ground(&mut finer, view, level + 1, &self.tiles, &c);
            let over = PixmapPaint { opacity: next as f32, ..Default::default() };
            map.draw_pixmap(0, 0, finer.as_ref(), &over, Transform::identity(), None);
        }
        let credit = self.credit.as_ref().map(|(words, size)| (credit_at(view, words), words, *size));
        for l in &self.labels {
            let shown = ease(l.from, l.from + 0.6, view.zoom) * (1.0 - ease(l.to - 0.6, l.to, view.zoom));
            if shown > 0.0 {
                let (x, y) = view.screen(l.at.0, l.at.1);
                // names give way to the credit
                let clear = credit.as_ref().map_or(1.0, |((cx, cy), words, size)| {
                    let across = (x - f64::from(*cx)).abs() - f64::from((words.wide + l.words.wide) / 2.0 + size);
                    let up = (y - f64::from(*cy)).abs() - f64::from((size + l.size) / 2.0);
                    ease(0.0, 40.0 * view.unit(), across.max(up))
                });
                let shown = shown * clear;
                write(&mut map, &l.words, l.size, (x as f32, y as f32), c.text, Some(c.halo), shown as f32);
            }
        }
        if pin > 0.0 {
            self.pin(&mut map, view, pin, &c);
        }
        if let Some((at, words, size)) = credit {
            write(&mut map, words, size, at, c.text, Some(c.halo), 1.0);
        }
        Some(map)
    }

    fn pin(&self, map: &mut Pixmap, view: &View, pin: f64, c: &Colours) {
        let unit = view.unit() as f32;
        let (x, y) = (view.w as f32 / 2.0, view.h as f32 / 2.0);
        let land = ease(0.0, 0.6, pin) as f32;
        // a little too large on the way in, then at rest
        let size = unit * land * (1.0 + 0.12 * (land * std::f32::consts::PI).sin());
        let drop = -60.0 * unit * (1.0 - land);
        if let Some(shadow) = Rect::from_ltrb(-15.0, -5.0, 15.0, 5.0).and_then(PathBuilder::from_oval) {
            let at = Transform::from_row(size, 0.0, 0.0, size, x, y);
            map.fill_path(&shadow, &paint(colour(0x000000, 0.28 * land)), FillRule::Winding, at, None);
        }
        let mut drawn = PathBuilder::new();
        drawn.move_to(0.0, 0.0);
        drawn.cubic_to(-6.0, -20.0, -30.0, -34.0, -30.0, -60.0);
        drawn.cubic_to(-30.0, -76.6, -16.6, -90.0, 0.0, -90.0);
        drawn.cubic_to(16.6, -90.0, 30.0, -76.6, 30.0, -60.0);
        drawn.cubic_to(30.0, -34.0, 6.0, -20.0, 0.0, 0.0);
        drawn.close();
        let at = Transform::from_row(size, 0.0, 0.0, size, x, y + drop);
        if let Some(path) = drawn.finish() {
            map.fill_path(&path, &paint(colour(c.pin, land)), FillRule::Winding, at, None);
            let pen = Stroke { width: 3.0, line_join: LineJoin::Round, ..Default::default() };
            map.stroke_path(&path, &paint(colour(0xffffff, land)), &pen, at, None);
        }
        if let Some(dot) = PathBuilder::from_circle(0.0, -60.0, 11.0) {
            map.fill_path(&dot, &paint(colour(0xffffff, land)), FillRule::Winding, at, None);
        }
        let shown = ease(0.5, 1.0, pin) as f32;
        if let Some((words, size)) = self.title.as_ref().filter(|_| shown > 0.0) {
            let (half, tall) = (words.wide / 2.0 + size * 0.7, size * 0.95);
            let middle = y - 90.0 * unit - 26.0 * unit - tall + 14.0 * unit * (1.0 - shown);
            if let Some(card) = rounded(x - half, middle - tall, x + half, middle + tall, size * 0.4) {
                map.fill_path(&card, &paint(colour(c.card, shown)), FillRule::Winding, Transform::identity(), None);
            }
            write(map, words, *size, (x, middle), c.card_text, None, shown);
        }
    }
}

/// The middle of the credit: at the right, above where film bars are drawn so that they never cover it.
fn credit_at(view: &View, words: &Words) -> (f32, f32) {
    let (w, h) = (view.w as f32, view.h as f32);
    let (margin, up) = if view.w > view.h { (w * 0.03, h * 0.155) } else { (w * 0.05, h * 0.05) };
    (w - margin - words.wide / 2.0, h - up)
}

fn rounded(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Option<Path> {
    let k = r * 0.4477;
    let mut p = PathBuilder::new();
    p.move_to(x0 + r, y0);
    p.line_to(x1 - r, y0);
    p.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + r);
    p.line_to(x1, y1 - r);
    p.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
    p.line_to(x0 + r, y1);
    p.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - r);
    p.line_to(x0, y0 + r);
    p.cubic_to(x0, y0 + k, x0 + k, y0, x0 + r, y0);
    p.close();
    p.finish()
}

fn write(map: &mut Pixmap, words: &Words, size: f32, at: (f32, f32), ink: u32, halo: Option<u32>, alpha: f32) {
    let to = Transform::from_translate(at.0, at.1);
    if let Some(halo) = halo {
        let pen = Stroke { width: size * 0.22, line_join: LineJoin::Round, ..Default::default() };
        map.stroke_path(&words.path, &paint(colour(halo, alpha * 0.85)), &pen, to, None);
    }
    map.fill_path(&words.path, &paint(colour(ink, alpha)), FillRule::Winding, to, None);
}

/// Choose the names to show. Two names only move apart as the camera comes closer, so names that do
/// not touch when they appear never will, and none has to blink out on the way.
fn names(tiles: &Tiles, target: (f64, f64), w: u32, h: u32) -> Vec<Label> {
    let unit = w.min(h) as f32 / 1080.0;
    let kinds = [
        (Size::Country, 3.6, 5.8, 38.0, "SemiBold", 14),
        (Size::City, 5.6, 11.4, 34.0, "SemiBold", 14),
        (Size::Town, 9.2, 13.2, 28.0, "Medium", 16),
        (Size::Village, 12.0, 15.0, 26.0, "Medium", 12),
    ];
    let mut out: Vec<Label> = Vec::new();
    for (kind, from, to, size, style, most) in kinds {
        let size = size * unit;
        // the camera turns on the way: names must stay apart at both ends of the turn
        let first = [0.0, TURN.to_radians()].map(|turn| View { centre: target, zoom: from, turn, w, h });
        // one entry for each name, from the finest square that has it
        let mut found: HashMap<&str, (u32, i64, (f64, f64))> = HashMap::new();
        for (&(level, x, y), tile) in tiles {
            let n = f64::from(1u32 << level);
            for name in tile.names.iter().filter(|n| n.size == kind) {
                let at = ((f64::from(x) + f64::from(name.at.0)) / n, (f64::from(y) + f64::from(name.at.1)) / n);
                let entry = (level, name.rank, at);
                let best = found.entry(&name.text).or_insert(entry);
                if level > best.0 {
                    *best = entry;
                }
            }
        }
        // of equally important names, the nearest to the place
        let far = |at: (f64, f64)| ((at.0 - target.0).hypot(at.1 - target.1) * 1e9) as i64;
        let mut list: Vec<_> = found.into_iter().map(|(text, (_, rank, at))| (rank, far(at), text, at)).collect();
        list.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        let mut taken: Vec<([(f64, f64); 2], f64)> = Vec::new();
        for (_, _, text, at) in list {
            if taken.len() >= most {
                break;
            }
            let spots = first.map(|v| v.screen(at.0, at.1));
            let (x, y) = spots[0];
            if x < 0.0 || y < 0.0 || x > f64::from(w) || y > f64::from(h) {
                continue;
            }
            let Some(words) = words(text, size, style) else { continue };
            let half = f64::from(words.wide) / 2.0 + f64::from(size) * 0.4;
            let touches = |a: (f64, f64), b: (f64, f64), wide: f64| (a.0 - b.0).abs() < wide && (a.1 - b.1).abs() < f64::from(size) * 1.5;
            if taken.iter().any(|(there, wide)| spots.iter().zip(there).any(|(a, b)| touches(*a, *b, wide + half))) {
                continue;
            }
            taken.push((spots, half));
            out.push(Label { words, size, at, from, to });
        }
    }
    out
}
