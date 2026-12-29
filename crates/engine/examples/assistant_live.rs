//! A paid check of the assistant from files to finished film, with the real services. The key
//! comes from a file named in the environment and is never printed:
//!
//! ```sh
//! GS_LIVE_CLAUDE_KEY_FILE=… cargo run --release -p filmcraft-engine --features whisper \
//!   --example assistant_live -- MODELS_DIR MODEL OUT_DIR "What to do" FILE…
//! ```
//!
//! Without a key it stops after looking through the film, which is free.

use filmcraft_assistant::{Secret, ask, live::Live, prompt};
use filmcraft_engine::Session;
use filmcraft_engine::assistant::{Study, Transcripts, land};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [models, model, out, request, files @ ..] = args.as_slice() else { panic!("MODELS_DIR MODEL OUT_DIR REQUEST FILE…") };
    let ears = filmcraft_speech::load(std::path::Path::new(models), model).expect("speech model");
    let mut s = Session::default();
    s.execute("file.import", json!({"paths": files})).expect("import");
    let started = std::time::Instant::now();
    let mut study = Study::new(&s, &Transcripts::new()).expect("study");
    let mut last = None;
    study
        .look(Ok(ears.as_ref()), &filmcraft_speech::Options::default(), &mut |step, _| {
            if last != Some(step) {
                println!("{:.1}s {step:?}", started.elapsed().as_secs_f32());
                last = Some(step);
            }
            true
        })
        .expect("look");
    let m = study.material().clone();
    let p = prompt(&m, &[], request);
    println!("{:.1}s looked. {:?}", started.elapsed().as_secs_f32(), study.lined_up());
    println!("{}\n{} words, {} stills, about ${:.2}", p.film, m.words(), m.stills.len(), m.dollars(&p));
    for x in &m.stills {
        std::fs::write(format!("{out}/still-{}-{}.jpg", x.clip, x.at), &x.jpeg).expect("still");
    }
    let Some(key) = std::env::var_os("GS_LIVE_CLAUDE_KEY_FILE").and_then(|f| std::fs::read_to_string(f).ok()).map(Secret::new) else { return };
    let reply = ask(&Live, Some(&key), &m, &p).unwrap_or_else(|e| panic!("ask: {e:?}"));
    println!("{:.1}s answered: {}", started.elapsed().as_secs_f32(), reply.say);
    println!("to make {:#?}", reply.make);
    println!("questions {:?}\ndropped {:?}", reply.questions, reply.dropped);
    let edits: Vec<_> = reply.changes.iter().map(|c| &c.edit).collect();
    let done = study.run(&edits, std::path::Path::new(out)).expect("run");
    for (c, failed) in reply.changes.iter().zip(&done.failed) {
        println!("- {} ({})\n    {:?}\n    {}", c.title, c.why, c.edit, failed.as_deref().unwrap_or("made"));
    }
    land(&mut s, &study, &done, "Assistant").expect("land");
    let r = s.execute("file.exportMedia", json!({"path": format!("{out}/result.mp4"), "format": "h264", "wait": true}));
    println!("{:.1}s export {:?}", started.elapsed().as_secs_f32(), r.map(|_| ()));
}
