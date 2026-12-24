//! macOS open-documents and quit Apple events.
//!
//! A Finder double-click, Open With, a drop on the Dock icon and `open -a` don't pass paths on the
//! command line: macOS sends the running (or just-launched) app a `kAEOpenDocuments` Apple event.
//! winit doesn't handle it, so AppKit answered "Gradespace Video cannot open files in the
//! “Gradespace Video Project” format". The `fmv-macos-events` crate handles it behind a safe
//! main-thread API and leaves winit's application delegate alone.

use filmcraft_ui_egui::OsRequest;
use fmv_macos_events::{Event, Inbox, Registration};

/// Keeps the handlers registered; hold it until the event loop returns.
pub struct AppleEvents {
    _registration: Registration,
    inbox: Inbox,
}

impl AppleEvents {
    /// Call on the main thread before the event loop starts, so the event that launched the app is
    /// caught too.
    pub fn install() -> Self {
        let (registration, inbox) = Registration::install();
        Self { _registration: registration, inbox }
    }

    pub fn inbox(&self) -> Inbox {
        self.inbox.clone()
    }
}

/// What the app asks once per frame. The inbox belongs to the main thread and can't be drained
/// inside its own wake, so an arriving event only wakes `ctx`.
pub fn requests(inbox: Inbox, ctx: &egui::Context) -> Box<dyn FnMut() -> Vec<OsRequest>> {
    let wake = ctx.clone();
    inbox.set_wake(move || wake.request_repaint());
    Box::new(move || {
        let request = |event| match event {
            Event::Open(paths) => OsRequest::Open(paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()),
            Event::Quit => OsRequest::Quit,
        };
        inbox.drain().into_iter().map(request).collect()
    })
}
