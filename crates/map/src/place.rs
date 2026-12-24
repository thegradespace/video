//! Finding the place from coordinates or a link copied from a map. All of it is read here: nothing is looked up, so
//! no search service is asked and no address leaves the computer.

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    /// The short name, shown on the map unless the user writes another.
    pub name: String,
    /// The whole address, to tell results apart.
    pub detail: String,
    pub lat: f64,
    pub lon: f64,
}

fn pair(text: &str) -> Option<(f64, f64)> {
    let mut it = text.split([',', '/']).map(|p| p.trim().trim_end_matches('z').parse::<f64>());
    let (lat, lon) = (it.next()?.ok()?, it.next()?.ok()?);
    (lat.abs() <= 85.0 && lon.abs() <= 180.0).then_some((lat, lon))
}

fn after<'a>(text: &'a str, mark: &str, end: &[char]) -> Option<&'a str> {
    let rest = &text[text.find(mark)? + mark.len()..];
    Some(rest.split(end).next().unwrap_or(rest))
}

/// Coordinates typed as "51.5, -0.12", or inside a link copied from Google Maps, Apple Maps or
/// OpenStreetMap.
pub fn coordinates(text: &str) -> Option<(f64, f64)> {
    let text = text.trim();
    if !text.contains("://") {
        return pair(text).filter(|_| text.split(',').count() == 2);
    }
    let text = text.replace("%2C", ",").replace("%2c", ",");
    let ends = ['&', '?', '#', '!', '/'];
    // Google: the place itself, then the middle of the view
    if let (Some(lat), Some(lon)) = (after(&text, "!3d", &ends), after(&text, "!4d", &ends)) {
        return pair(&format!("{lat},{lon}"));
    }
    if let (Some(lat), Some(lon)) = (after(&text, "mlat=", &ends), after(&text, "mlon=", &ends)) {
        return pair(&format!("{lat},{lon}"));
    }
    for mark in ["coordinate=", "?ll=", "&ll=", "?q=", "&q=", "query=", "/@"] {
        if let Some(found) = after(&text, mark, &ends).and_then(pair) {
            return Some(found);
        }
    }
    // OpenStreetMap: #map=17/51.5/-0.12
    let (_, view) = after(&text, "#map=", &['&'])?.split_once('/')?;
    pair(view)
}

/// Undo a link's `%20` and `+`.
fn decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [b, tail @ ..] = rest {
        rest = tail;
        let hex = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(match (b, hex) {
            (b'%', Some(code)) => {
                rest = &tail[2..];
                code
            }
            (b'+', _) => b' ',
            _ => *b,
        });
    }
    String::from_utf8_lossy(&out).chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_owned()
}

/// The place's name, when its link carries one.
fn name(link: &str) -> String {
    let ends = ['&', '?', '#', '/'];
    ["/maps/place/", "?name=", "&name=", "?q=", "&q="]
        .iter()
        .filter_map(|mark| after(link, mark, &ends).map(decode))
        .find(|n| !n.is_empty() && pair(n).is_none() && !n.contains('°'))
        .unwrap_or_default()
}

/// The place in `text`: coordinates, or a link copied from a map.
pub fn read(text: &str) -> Result<Place, String> {
    let text = text.trim();
    if let Some((lat, lon)) = coordinates(text) {
        let name = if text.contains("://") { name(text) } else { String::new() };
        return Ok(Place { name, detail: format!("{lat:.5}, {lon:.5}"), lat, lon });
    }
    Err(if text.contains("://") {
        "That link has no position in it. Open it in a web browser, then copy the long address from the top of the window."
    } else {
        "Find the place in Google Maps or Apple Maps, then paste its link here."
    }
    .into())
}
