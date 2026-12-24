//! Finding the place: from a pasted map link or coordinates without asking anybody, or by name or
//! address from OpenStreetMap's search.
//!
//! The search is a shared public service with rules this code keeps: one request for each press of
//! the button (never while typing), an answer is remembered, and the app names itself.
//! <https://operations.osmfoundation.org/policies/nominatim/>

use std::sync::{Mutex, PoisonError};

use filmcraft_generate::Transport;
use serde_json::Value;

/// The place search. Its rules ask that an app can change to another one, so callers pass it in.
pub const SEARCH: &str = "https://nominatim.openstreetmap.org/search";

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

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

static FOUND: Mutex<Vec<(String, Vec<Place>)>> = Mutex::new(Vec::new());

/// Places that match, the best first.
pub fn find(net: &dyn Transport, search: &str, text: &str) -> Result<Vec<Place>, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((lat, lon)) = coordinates(&text) {
        return Ok(vec![Place { name: String::new(), detail: format!("{lat:.5}, {lon:.5}"), lat, lon }]);
    }
    if text.contains("://") {
        return Err("That link has no coordinates in it. Open it in a browser and copy the address from there, or type the address of the place.".into());
    }
    if text.chars().count() < 3 {
        return Err("Type the address or the name of the place first.".into());
    }
    if text.chars().count() > 200 {
        return Err("That address is too long.".into());
    }
    let url = format!("{search}?q={}&format=jsonv2&limit=6&accept-language=en", encode(&text));
    if let Some((_, places)) = FOUND.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(u, _)| *u == url) {
        return Ok(places.clone());
    }
    let (status, body) = net.get(&url, None, 1 << 20).map_err(|e| format!("The place could not be looked up: {e}"))?;
    if status != 200 {
        return Err(format!("The place could not be looked up: OpenStreetMap answered {status}. Try again later, or paste the coordinates."));
    }
    let answer: Value = serde_json::from_slice(&body).map_err(|_| "OpenStreetMap sent an answer that could not be read.".to_owned())?;
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()).filter(|n| n.is_finite());
    let places: Vec<Place> = answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let detail = p["display_name"].as_str()?.chars().filter(|c| !c.is_control()).take(300).collect::<String>();
            let name = p["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| detail.split(',').next().unwrap_or(""));
            let (lat, lon) = (number(&p["lat"])?, number(&p["lon"])?);
            (lat.abs() <= 85.0 && lon.abs() <= 180.0).then(|| Place { name: name.trim().to_owned(), detail: detail.clone(), lat, lon })
        })
        .collect();
    if places.is_empty() {
        return Err("Nothing was found. Try the street and town, or a postcode, or paste a link from a map.".into());
    }
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if found.len() >= 50 {
        found.remove(0);
    }
    found.push((url, places.clone()));
    Ok(places)
}
