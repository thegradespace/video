use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use filmcraft_generate::{Control, Transport};
use filmcraft_time::FrameRate;

use crate::place::{SEARCH, coordinates, find};
use crate::tile::{Fill, Line, Size, UNIT};
use crate::{Film, From, Look, film, tile};

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = vec![];
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}
fn number(field: u64, n: u64) -> Vec<u8> {
    [varint(field << 3), varint(n)].concat()
}
fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
    [varint(field << 3 | 2), varint(b.len() as u64), b.to_vec()].concat()
}
fn packed(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|n| varint(u64::from(*n))).collect()
}
fn zig(n: i32) -> u32 {
    ((n << 1) ^ (n >> 31)) as u32
}
/// A layer with one feature that has the tags `key: value`.
fn layer(name: &str, kind: u64, shape: &[u32], tags: &[(&str, &str)]) -> Vec<u8> {
    let list: Vec<u32> = (0..tags.len() as u32).flat_map(|n| [n, n]).collect();
    let feature = [bytes(2, &packed(&list)), number(3, kind), bytes(4, &packed(shape))].concat();
    let mut out = [bytes(1, name.as_bytes()), bytes(2, &feature)].concat();
    for (k, _) in tags {
        out.extend(bytes(3, k.as_bytes()));
    }
    for (_, v) in tags {
        out.extend(bytes(4, &bytes(1, v.as_bytes())));
    }
    out.extend(number(5, 4096));
    bytes(3, &out)
}
fn square(x: i32, y: i32, side: i32) -> Vec<u32> {
    vec![9, zig(x), zig(y), 26, zig(side), 0, 0, zig(side), zig(-side), 0, 15]
}
fn sample() -> Vec<u8> {
    [
        layer("water", 3, &square(0, 0, 1000), &[("class", "lake")]),
        layer("building", 3, &square(2000, 2000, 90), &[]),
        layer("transportation", 2, &[9, zig(0), zig(2048), 10, zig(4096), 0], &[("class", "primary")]),
        layer("place", 1, &[9, zig(1024), zig(2048)], &[("class", "city"), ("name", "Example")]),
    ]
    .concat()
}

#[test]
fn a_square_is_read_into_shapes() {
    let t = tile::read(&sample());
    assert_eq!(t.fills.iter().map(|f| f.0).collect::<Vec<_>>(), [Fill::Water, Fill::Building]);
    assert_eq!(t.lines.iter().map(|l| l.0).collect::<Vec<_>>(), [Line::Main]);
    assert_eq!(t.fills[0].1.bounds().right(), 1000.0);
    assert_eq!(t.lines[0].1.bounds().width(), UNIT);
    assert_eq!((t.names[0].text.as_str(), t.names[0].size, t.names[0].at), ("Example", Size::City, (0.25, 0.5)));
}

/// Whatever arrives from the network, reading it ends without a panic.
#[test]
fn damaged_squares_are_survived() {
    let good = sample();
    for n in 0..good.len() {
        tile::read(&good[..n]);
        for flip in [0x01, 0x80, 0xff] {
            let mut bad = good.clone();
            bad[n] ^= flip;
            tile::read(&bad);
        }
    }
}

#[test]
fn links_and_coordinates_need_no_search() {
    let near = |text: &str, lat: f64, lon: f64| {
        let got = coordinates(text).unwrap_or_else(|| panic!("nothing in {text}"));
        assert!((got.0 - lat).abs() < 1e-6 && (got.1 - lon).abs() < 1e-6, "{text}: {got:?}");
    };
    near("51.508, -0.128", 51.508, -0.128);
    near("https://www.google.com/maps/place/X/@51.5,-0.1,17z/data=!3m1!4b1!8m2!3d51.508!4d-0.128", 51.508, -0.128);
    near("https://www.google.com/maps/@51.508,-0.128,15z", 51.508, -0.128);
    near("https://maps.apple.com/?ll=51.508,-0.128&q=Square", 51.508, -0.128);
    near("https://maps.apple.com/place?coordinate=51.508%2C-0.128&name=Square", 51.508, -0.128);
    near("https://www.openstreetmap.org/#map=17/51.508/-0.128", 51.508, -0.128);
    near("https://www.openstreetmap.org/?mlat=51.508&mlon=-0.128#map=9/50/1", 51.508, -0.128);
    for none in ["12 High Street, Leeds", "SW1A 1AA", "12, 14 High Street", "https://maps.app.goo.gl/abc", "95, 10", "10"] {
        assert_eq!(coordinates(none), None, "{none}");
    }
}

/// Stands in for both services and writes down what was asked.
#[derive(Default)]
struct Net {
    asked: Mutex<Vec<String>>,
    square: Vec<u8>,
    refuse: bool,
}
impl Transport for Net {
    fn post(&self, _: &str, _: &[(&str, &str)], _: &[u8], _: u64) -> Result<(u16, Vec<u8>), String> {
        panic!("the map never sends anything")
    }
    fn get(&self, url: &str, header: Option<(&str, &str)>, _: u64) -> Result<(u16, Vec<u8>), String> {
        assert!(header.is_none(), "no key belongs here");
        self.asked.lock().unwrap().push(url.to_owned());
        if self.refuse {
            return Ok((503, vec![]));
        }
        Ok(match url {
            "https://tiles.openfreemap.org/planet" => (200, br#"{"tiles":["https://tiles.openfreemap.org/planet/test/{z}/{x}/{y}.pbf"]}"#.to_vec()),
            u if u.starts_with(SEARCH) && u.contains("nowhere") => (200, b"[]".to_vec()),
            u if u.starts_with(SEARCH) => (
                200,
                br#"[{"name":"Example Church","display_name":"Example Church, High Street, Town","lat":"51.508","lon":"-0.128"},{"display_name":"broken"}]"#
                    .to_vec(),
            ),
            _ => (200, self.square.clone()),
        })
    }
    fn pause(&self) -> Duration {
        Duration::ZERO
    }
}

#[test]
fn a_place_is_looked_up_once() {
    let net = Net::default();
    let places = find(&net, SEARCH, "  Example   Church & Hall ").unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!((places[0].name.as_str(), places[0].lat), ("Example Church", 51.508));
    assert_eq!(find(&net, SEARCH, "Example Church & Hall").unwrap(), places);
    let asked = net.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "a remembered answer is not asked for again");
    assert!(asked[0].contains("q=Example%20Church%20%26%20Hall&"), "{asked:?}");
    drop(asked);

    // a link never leaves the computer
    assert_eq!(find(&net, SEARCH, "https://www.google.com/maps/@51.508,-0.128,15z").unwrap()[0].lon, -0.128);
    assert!(find(&net, SEARCH, "https://maps.app.goo.gl/abc").unwrap_err().contains("no coordinates"));
    assert_eq!(net.asked.lock().unwrap().len(), 1);
    assert!(find(&net, SEARCH, "nowhere at all").unwrap_err().starts_with("Nothing was found"));
    assert!(find(&Net { refuse: true, ..Default::default() }, SEARCH, "some other place").unwrap_err().contains("503"));
}

fn small() -> Film {
    Film {
        lat: 51.508,
        lon: -0.128,
        title: "Example Church".into(),
        from: From::City,
        look: Look::Night,
        seconds: 4.0,
        width: 320,
        height: 180,
        rate: FrameRate::FPS_24,
    }
}

/// One flight stays inside what OpenFreeMap allows for one download, and every start works.
#[test]
fn a_flight_asks_for_a_reasonable_part_of_the_map() {
    for from in From::ALL {
        for (width, height) in [(1920, 1080), (1080, 1920), (1080, 1080), (3840, 2160)] {
            let n = Film { from, width, height, seconds: 10.0, ..small() }.squares().len();
            assert!((20..400).contains(&n), "{from:?} {width}x{height}: {n} squares");
        }
    }
    // beside the date line the map carries on round the world
    let edge = Film { lon: 179.99, from: From::World, ..small() }.squares();
    assert!(edge.iter().all(|(z, x, y)| *x < 1 << z && *y < 1 << z));
}

/// Going closer never goes back, the camera has no jumps, and it ends at the place.
#[test]
fn the_camera_moves_smoothly() {
    let f = Film { from: From::World, seconds: 8.0, ..small() };
    let views: Vec<_> = (0..=f.frames()).map(|n| f.view(f.rate.tick_of(n).seconds())).collect();
    let steps: Vec<f64> = views.windows(2).map(|v| v[1].zoom - v[0].zoom).collect();
    assert!(steps.iter().all(|s| *s > 0.0 && *s < 0.2), "{steps:?}");
    assert!(steps.windows(2).all(|s| (s[1] - s[0]).abs() < 0.01), "{steps:?}");
    assert!(views.last().unwrap().turn.abs() < 1e-9);
}

#[test]
fn a_flight_becomes_a_clip_and_never_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let net = Net { square: sample(), ..Default::default() };
    let first = film(&net, &small(), dir.path(), &Control::default()).unwrap();
    assert_eq!(first.file_name().unwrap(), "Map Example Church.mp4");
    let asked = net.asked.lock().unwrap().len();
    assert_eq!(asked, small().squares().len() + 1);
    // another look needs no more of the map
    let second = film(&net, &Film { look: Look::Paper, ..small() }, dir.path(), &Control::default()).unwrap();
    assert_eq!(second.file_name().unwrap(), "Map Example Church 2.mp4");
    assert_eq!(net.asked.lock().unwrap().len(), asked + 1, "only the list again");
    let size = std::fs::metadata(&first).unwrap().len();
    assert!(size > 20_000, "{size} bytes");

    // stopping leaves nothing behind
    let control = Control::default();
    control.stop();
    assert!(film(&net, &small(), dir.path(), &control).unwrap_err().starts_with("Stopped"));
    let far = Film { lat: 30.0, ..small() };
    assert!(film(&Net { refuse: true, ..Default::default() }, &far, dir.path(), &Control::default()).unwrap_err().contains("503"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

/// Every frame carries the credit, in all looks: its words change the picture where they stand.
#[test]
fn the_credit_is_on_every_frame() {
    let net = Net { square: sample(), ..Default::default() };
    for look in Look::ALL {
        // elsewhere than the test that counts requests
        let f = Film { look, lat: 40.0, width: 640, height: 360, ..small() };
        for t in [0.0, 2.0, 4.0] {
            let px = crate::frame(&net, &f, t, &Control::default()).unwrap();
            let row = |y: u32| (400..620u32).map(|x| px[((y * f.width + x) * 4) as usize]).collect::<BTreeSet<u8>>().len();
            assert!((298..310).any(|y| row(y) > 12), "{look:?} at {t}");
        }
    }
}

/// Real pictures of a public square, to look at: `MAP_SHOTS=<folder> cargo test -p filmcraft-map --
/// --ignored`. Uses the network.
#[test]
#[ignore = "uses the network and writes pictures"]
fn pictures() {
    let dir = std::path::PathBuf::from(std::env::var("MAP_SHOTS").unwrap());
    let net = filmcraft_generate::Https::default();
    let f = Film { title: "St Martin-in-the-Fields".into(), lat: 51.5089, lon: -0.1267, from: From::World, seconds: 9.0, width: 1920, height: 1080, ..small() };
    for look in Look::ALL {
        let f = Film { look, ..f.clone() };
        for (n, t) in [0.0, 2.0, 3.0, 4.0, 5.0, 6.0, 9.0].into_iter().enumerate() {
            let began = std::time::Instant::now();
            let px = crate::frame(&net, &f, t, &Control::default()).unwrap();
            println!("{look:?} {t}: zoom {:.2}, {:?}", f.view(t).zoom, began.elapsed());
            std::fs::write(dir.join(format!("{}-{n}.png", look.id())), filmcraft_export::encode_png(px, f.width, f.height).unwrap()).unwrap();
        }
    }
    let began = std::time::Instant::now();
    let path = film(&net, &f, &dir, &Control::default()).unwrap();
    println!("{} squares, {} bytes, {:?}, {}", f.squares().len(), crate::film::kept(), began.elapsed(), path.display());
}
