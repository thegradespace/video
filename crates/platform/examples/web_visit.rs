//! `cargo run -p filmcraft-platform --release --example web_visit -- <address> <seconds> <out.mp4> [width height] -- [step…]`
//!
//! Visits a website the way the app does: finds the way with the steps given (`press:Label`,
//! `scroll:Label`, `type:Label=words`, `search:Label=words`), then films them, evenly spread.

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use filmcraft_platform::web_page::Cookies;
    use filmcraft_platform::web_visit::{Do, Find, Reel, Shown, Step, WebVisit};
    use objc2_foundation::{NSDate, NSRunLoop};

    filmcraft_platform::register();
    let main = objc2::MainThreadMarker::new().ok_or("not on the main thread")?;
    let app = objc2_app_kit::NSApplication::sharedApplication(main);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let cut = a.iter().position(|x| x == "--").unwrap_or(a.len());
    let (a, steps) = (a.get(..cut).unwrap_or_default(), a.get(cut + 1..).unwrap_or_default());
    let number = |i: usize, or: f64| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
    let visit =
        WebVisit::new(a.first().ok_or("which website?")?, number(3, 1920.0) as u32, number(4, 1080.0) as u32, &Cookies::new().ok_or("no main thread")?)?;
    let wait = || loop {
        if let Some(outcome) = visit.poll() {
            break outcome;
        }
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
    };
    visit.strip("Claude is finding the way for scene 3. You can watch.", &["Do it myself"]);
    let mut found = Vec::new();
    let seconds = number(1, 8.0);
    let mut sight = wait()?;
    for (n, step) in steps.iter().enumerate() {
        let Shown::Page(text, _) = &sight else { return Err("no page".into()) };
        let page: serde_json::Value = serde_json::from_str(text)?;
        println!("{} {}", page["address"], page["title"]);
        let (kind, rest) = step.split_once(':').ok_or("kind:label")?;
        let (label, words) = rest.split_once('=').unwrap_or((rest, ""));
        let things = page["things"].as_array().cloned().unwrap_or_default();
        let thing = things.iter().find(|t| t["label"].as_str() == Some(label));
        let Some(thing) = thing else {
            things.iter().for_each(|t| println!("  {} | {} | {} | {}", t["kind"], t["label"], t["shut"], t["seen"]));
            return Err(format!("no {label}").into());
        };
        println!("{step}: {thing}");
        let word = |key: &str| thing[key].as_str().unwrap_or_default().to_owned();
        let what = match kind {
            "press" => Do::Press,
            "scroll" => Do::Scroll,
            _ => Do::Type { text: words.into(), enter: kind == "search" },
        };
        let find = Find { kind: word("kind"), label: word("label"), path: word("path") };
        let step = Step { what, find, at: seconds * (n as f64 + 0.5) / steps.len() as f64, notice: false };
        visit.act(step.clone());
        println!("  {:?}", wait()?);
        found.push(step);
        visit.look();
        sight = wait()?;
    }
    if let Shown::Page(text, _) = &sight {
        println!("{}", text.chars().take(300).collect::<String>());
    }
    let start = std::time::Instant::now();
    let rate = filmcraft_time::FrameRate { num: 30, den: 1 };
    visit.film(found, Reel { path: a.get(2).ok_or("where to?")?.into(), frames: (seconds * 30.0) as u64, rate });
    println!("{:?} in {:.1} s", wait()?, start.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}
