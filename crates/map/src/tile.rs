//! One square of map data (a Mapbox Vector Tile in the OpenMapTiles schema), read into shapes ready
//! to draw. The bytes come from the network, so nothing here trusts a length or an index.

use tiny_skia::{Path, PathBuilder};

/// Filled shapes, in drawing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fill {
    Town,
    Green,
    Sand,
    Ice,
    Water,
    Building,
}

/// Drawn lines, in drawing order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    River,
    Path,
    Rail,
    Minor,
    Middle,
    Main,
    Motorway,
    Region,
    Border,
}

impl Fill {
    pub const ALL: [Fill; 6] = [Fill::Town, Fill::Green, Fill::Sand, Fill::Ice, Fill::Water, Fill::Building];
}
impl Line {
    pub const ALL: [Line; 9] = [Line::River, Line::Path, Line::Rail, Line::Minor, Line::Middle, Line::Main, Line::Motorway, Line::Region, Line::Border];
}

/// How large a named place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    Country,
    City,
    Town,
    Village,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub text: String,
    pub size: Size,
    /// 1 is the most important.
    pub rank: i64,
    /// Position inside the tile, 0 to 1.
    pub at: (f32, f32),
}

/// A tile is this many units wide, whatever the file used. (The path library takes distances under
/// 1/4096 for nothing, so a tile must not be 1 wide.)
pub const UNIT: f32 = 4096.0;

/// A tile's shapes, 0 to [`UNIT`] and a little outside at the edges.
#[derive(Debug, Default)]
pub struct Tile {
    pub fills: Vec<(Fill, Path)>,
    pub lines: Vec<(Line, Path)>,
    pub names: Vec<Name>,
}

struct Reader<'a>(&'a [u8]);

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Other,
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let (&b, rest) = self.0.split_first()?;
            self.0 = rest;
            out |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(out);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn field(&mut self) -> Option<(u64, Field<'a>)> {
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Field::Number(self.varint()?),
            1 => self.take(8).map(|_| Field::Other)?,
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Field::Bytes(self.take(n)?)
            }
            5 => self.take(4).map(|_| Field::Other)?,
            _ => return None,
        };
        Some((key >> 3, value))
    }
}

fn zigzag(n: u32) -> i64 {
    i64::from((n >> 1) as i32 ^ -((n & 1) as i32))
}

#[derive(Clone, Debug)]
enum Value<'a> {
    Text(&'a str),
    Number(i64),
    None,
}

fn value(bytes: &[u8]) -> Value<'_> {
    let mut r = Reader(bytes);
    match r.field() {
        Some((1, Field::Bytes(b))) => std::str::from_utf8(b).map_or(Value::None, Value::Text),
        Some((4 | 5 | 7, Field::Number(n))) => Value::Number(n as i64),
        Some((6, Field::Number(n))) => Value::Number((n >> 1) as i64 ^ -((n & 1) as i64)),
        _ => Value::None,
    }
}

struct Layer<'a> {
    name: &'a str,
    features: Vec<&'a [u8]>,
    keys: Vec<&'a str>,
    values: Vec<Value<'a>>,
    extent: f32,
}

fn layer(bytes: &[u8]) -> Option<Layer<'_>> {
    let mut l = Layer { name: "", features: vec![], keys: vec![], values: vec![], extent: 4096.0 };
    let mut r = Reader(bytes);
    while !r.0.is_empty() {
        match r.field()? {
            (1, Field::Bytes(b)) => l.name = std::str::from_utf8(b).ok()?,
            (2, Field::Bytes(b)) => l.features.push(b),
            (3, Field::Bytes(b)) => l.keys.push(std::str::from_utf8(b).unwrap_or("")),
            (4, Field::Bytes(b)) => l.values.push(value(b)),
            (5, Field::Number(n)) if (1..=65536).contains(&n) => l.extent = n as f32,
            _ => {}
        }
    }
    Some(l)
}

struct Feature<'a, 'l> {
    layer: &'l Layer<'a>,
    tags: Vec<u32>,
    kind: u64,
    shape: Vec<u32>,
}

fn numbers(bytes: &[u8]) -> Vec<u32> {
    let mut r = Reader(bytes);
    let mut out = Vec::with_capacity(bytes.len());
    while let Some(n) = r.varint() {
        out.push(n as u32);
    }
    out
}

impl<'a, 'l> Feature<'a, 'l> {
    fn read(layer: &'l Layer<'a>, bytes: &[u8]) -> Option<Self> {
        let mut f = Self { layer, tags: vec![], kind: 0, shape: vec![] };
        let mut r = Reader(bytes);
        while !r.0.is_empty() {
            match r.field()? {
                (2, Field::Bytes(b)) => f.tags = numbers(b),
                (3, Field::Number(n)) => f.kind = n,
                (4, Field::Bytes(b)) => f.shape = numbers(b),
                _ => {}
            }
        }
        Some(f)
    }

    fn get(&self, key: &str) -> Option<&Value<'a>> {
        let pair = self.tags.chunks_exact(2).find(|p| self.layer.keys.get(p[0] as usize) == Some(&key))?;
        self.layer.values.get(pair[1] as usize)
    }
    fn text(&self, key: &str) -> &'a str {
        match self.get(key) {
            Some(Value::Text(t)) => t,
            _ => "",
        }
    }
    fn number(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// Walk the drawing commands: `draw(op, x, y)` with op 1 = move, 2 = line, 7 = close.
    fn walk(&self, mut draw: impl FnMut(u32, f32, f32)) {
        let (mut x, mut y) = (0i64, 0i64);
        let mut it = self.shape.iter().copied();
        while let Some(command) = it.next() {
            let (op, count) = (command & 7, command >> 3);
            match op {
                1 | 2 => {
                    for _ in 0..count {
                        let (Some(dx), Some(dy)) = (it.next(), it.next()) else { return };
                        x += zigzag(dx);
                        y += zigzag(dy);
                        draw(op, x as f32 * (UNIT / self.layer.extent), y as f32 * (UNIT / self.layer.extent));
                    }
                }
                7 => draw(7, 0.0, 0.0),
                _ => return,
            }
        }
    }

    fn add_to(&self, path: &mut PathBuilder) {
        self.walk(|op, x, y| match op {
            1 => path.move_to(x, y),
            2 => path.line_to(x, y),
            _ => path.close(),
        });
    }

    fn point(&self) -> Option<(f32, f32)> {
        let mut at = None;
        self.walk(|_, x, y| at = at.or(Some((x, y))));
        at
    }

    fn fill(&self) -> Option<Fill> {
        Some(match self.layer.name {
            "water" if self.text("brunnel") != "tunnel" => Fill::Water,
            "building" => Fill::Building,
            "park" => Fill::Green,
            "landcover" => match self.text("class") {
                "wood" | "grass" | "farmland" | "wetland" => Fill::Green,
                "ice" => Fill::Ice,
                "sand" => Fill::Sand,
                _ => return None,
            },
            "landuse" => match self.text("class") {
                "residential" | "suburb" | "neighbourhood" | "commercial" | "retail" | "industrial" => Fill::Town,
                "cemetery" | "pitch" | "playground" => Fill::Green,
                _ => return None,
            },
            _ => return None,
        })
    }

    fn line(&self) -> Option<Line> {
        Some(match self.layer.name {
            "waterway" if self.text("brunnel") != "tunnel" => Line::River,
            "boundary" if self.number("maritime") != Some(1) && self.number("disputed") != Some(1) => match self.number("admin_level")? {
                ..=2 => Line::Border,
                3 | 4 => Line::Region,
                _ => return None,
            },
            "transportation" if self.text("brunnel") != "tunnel" => match self.text("class") {
                "motorway" => Line::Motorway,
                "trunk" | "primary" => Line::Main,
                "secondary" | "tertiary" => Line::Middle,
                "minor" | "service" => Line::Minor,
                "path" | "track" => Line::Path,
                "rail" => Line::Rail,
                _ => return None,
            },
            _ => return None,
        })
    }

    fn name(&self) -> Option<Name> {
        let size = match self.text("class") {
            "country" => Size::Country,
            "city" => Size::City,
            "town" => Size::Town,
            "village" | "suburb" => Size::Village,
            _ => return None,
        };
        let text = ["name:en", "name:latin", "name"].iter().map(|k| self.text(k).trim()).find(|t| !t.is_empty())?;
        let text: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
        let at = self.point().map(|(x, y)| (x / UNIT, y / UNIT))?;
        // the tile next door has the names that lie outside this one
        (0.0..1.0).contains(&at.0).then_some(())?;
        (0.0..1.0).contains(&at.1).then_some(())?;
        Some(Name { text, size, rank: self.number("rank").unwrap_or(99), at })
    }
}

/// Read a tile. A damaged one gives what could be read before the damage.
pub fn read(bytes: &[u8]) -> Tile {
    let mut fills = Fill::ALL.map(|_| PathBuilder::new());
    let mut lines = Line::ALL.map(|_| PathBuilder::new());
    let mut names = Vec::new();
    let mut r = Reader(bytes);
    while let Some((field, value)) = r.field() {
        let (3, Field::Bytes(b)) = (field, value) else { continue };
        let Some(layer) = layer(b) else { continue };
        if !matches!(layer.name, "water" | "building" | "park" | "landcover" | "landuse" | "waterway" | "boundary" | "transportation" | "place") {
            continue;
        }
        for f in layer.features.iter().filter_map(|b| Feature::read(&layer, b)) {
            match f.kind {
                1 if layer.name == "place" => names.extend(f.name()),
                2 => {
                    if let Some(kind) = f.line() {
                        f.add_to(&mut lines[kind as usize]);
                    }
                }
                3 => {
                    if let Some(kind) = f.fill() {
                        f.add_to(&mut fills[kind as usize]);
                    }
                }
                _ => {}
            }
        }
    }
    Tile {
        fills: Fill::ALL.into_iter().zip(fills).filter_map(|(k, p)| Some((k, p.finish()?))).collect(),
        lines: Line::ALL.into_iter().zip(lines).filter_map(|(k, p)| Some((k, p.finish()?))).collect(),
        names,
    }
}
