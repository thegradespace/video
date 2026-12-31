//! `cargo run -p filmcraft-platform --release --example web_film -- <page.html> <seconds> <out.mp4> [width height]`
//!
//! Draws a page of an explainer as a film, the way the app does.

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use filmcraft_platform::web_film::{Order, WebFilm};
    use objc2_foundation::{NSDate, NSRunLoop};

    filmcraft_platform::register();
    let main = objc2::MainThreadMarker::new().ok_or("not on the main thread")?;
    let app = objc2_app_kit::NSApplication::sharedApplication(main);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Prohibited);
    app.finishLaunching();
    let a: Vec<String> = std::env::args().collect();
    let number = |i: usize, or: f64| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let order = Order {
        html: std::fs::read_to_string(a.get(1).ok_or("which page?")?)?,
        width: number(4, 1920.0) as u32,
        height: number(5, 1080.0) as u32,
        frames: (number(2, 3.0) * 30.0) as u64,
        rate: filmcraft_time::FrameRate { num: 30, den: 1 },
        path: a.get(3).ok_or("where to?")?.into(),
        anyway: true,
    };
    let (frames, start) = (order.frames, std::time::Instant::now());
    let film = WebFilm::new(order)?;
    let outcome = loop {
        if let Some(outcome) = film.poll() {
            break outcome;
        }
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.016));
    };
    println!("{outcome:?}\n{frames} frames in {:.2} s", start.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}
