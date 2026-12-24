//! A flight over a map to an address, as a film clip.
//!
//! Drawn here from OpenStreetMap data, so there is no account, key or charge, and the picture stays
//! sharp from the whole world down to one building. The place comes from a pasted map link or
//! coordinates and is read here ([`place`]). One public service is used, within its own rules:
//!
//! - **OpenFreeMap** gives the map squares. Commercial use and video are allowed; it asks for a
//!   credit ([`draw::CREDIT`], drawn on every frame), an app that names itself, at most four
//!   requests at once and at most 50 MB for one download ([`film`] stops before that).

pub mod draw;
mod film;
pub mod place;
#[cfg(test)]
mod tests;
pub mod tile;

pub use draw::{CREDIT, Look};
pub use film::{Film, From, film, frame};
