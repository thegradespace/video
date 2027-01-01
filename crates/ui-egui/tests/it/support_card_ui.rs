//! The card that asks for a star on GitHub or a tip (Help ▸ Support Gradespace), driven by its
//! automation ids.
//!
//! Set `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` to also render offscreen with wgpu and write `support-card-*.png`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use crate::support::{Drive, Launch, builder, demo_session, driver, with_snapshots};
use serde_json::json;

driver!(Driver);

#[test]
fn each_button_opens_its_page_and_closes_the_card() {
    let mut d = Driver::open(demo_session(), with_snapshots(builder()));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = opened.clone();
    d.parts().0.state_mut().hooks.open_url = Some(Box::new(move |url| {
        seen.lock().unwrap().push(url.to_owned());
        Ok(())
    }));
    assert!(d.ids("support").is_empty(), "the card waits to be asked for");
    for (button, theme) in [("support.star", "dark"), ("support.tip", "light"), ("support.close", "dark")] {
        d.ok("ui.set", json!({"theme": theme}));
        d.ok("ui.menu.invoke", json!({"command": "help.support"}));
        d.frames(3);
        d.snapshot(&format!("support-card-{theme}"), None);
        d.click(button);
        assert!(d.ids("support").is_empty(), "{button} closes the card");
    }
    assert_eq!(*opened.lock().unwrap(), ["https://github.com/thegradespace/video", "https://thegradespace.com/suite/support"]);
}
