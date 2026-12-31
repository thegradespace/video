//! A paid check of the assistant from files to finished film, with the real services. The key
//! comes from a file named in the environment and is never printed:
//!
//! ```sh
//! GS_LIVE_CLAUDE_KEY_FILE=… cargo run --release -p filmcraft-engine --features whisper \
//!   --example assistant_live -- MODELS_DIR MODEL OUT_DIR "What to do || What to do next" FILE…
//! ```
//!
//! Requests after `||` go on from the film the one before left. `GS_SKILL=<file.md>` is a skill to
//! follow in the first one. Without a key it stops after looking through the film, which is free.

use filmcraft_assistant::{Secret, Turn, ask, live::Live, prompt, shelf};
use filmcraft_engine::Session;
use filmcraft_engine::assistant::{Study, Transcripts, land};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [models, model, out, requests, files @ ..] = args.as_slice() else { panic!("MODELS_DIR MODEL OUT_DIR REQUEST FILE…") };
    let ears = filmcraft_speech::load(std::path::Path::new(models), model).expect("speech model");
    let mut skill = std::env::var_os("GS_SKILL").map(|f| shelf::read(std::path::Path::new(&f)).expect("skill"));
    let key = std::env::var_os("GS_LIVE_CLAUDE_KEY_FILE").and_then(|f| std::fs::read_to_string(f).ok()).map(Secret::new);
    let mut s = Session::default();
    s.execute("file.import", json!({"paths": files})).expect("import");
    let started = std::time::Instant::now();
    let mut known = Transcripts::new();
    let mut turns: Vec<Turn> = Vec::new();
    for (n, request) in requests.split("||").map(str::trim).enumerate() {
        println!("\n===== {request}");
        let mut study = Study::new(&s, &known).expect("study");
        study.look(Ok(ears.as_ref()), &filmcraft_speech::Options::default(), &mut |_, _| true).expect("look");
        known = study.transcripts();
        let m = study.material().clone();
        let p = prompt(&m, &turns, request, skill.take().as_ref());
        println!("{:.1}s looked. {:?}", started.elapsed().as_secs_f32(), study.lined_up());
        println!("{}\n{} words, {} stills, about ${:.2}", p.film, m.words(), m.stills.len(), m.dollars(&p));
        let Some(key) = &key else { return };
        let reply = ask(&Live, Some(key), &m, &p).unwrap_or_else(|e| panic!("ask: {e:?}"));
        println!("{:.1}s answered: {}", started.elapsed().as_secs_f32(), reply.say);
        println!(
            "to make {:?}\nexport {:?}\nproject {:?}\nquestions {:?}\ndropped {:?}",
            reply.make, reply.export, reply.project, reply.questions, reply.dropped
        );
        let edits: Vec<_> = reply.changes.iter().map(|c| &c.edit).collect();
        let done = study.run(&edits, std::path::Path::new(out)).expect("run");
        for (c, failed) in reply.changes.iter().zip(&done.failed) {
            println!("- {} ({})\n    {:?}\n    {}", c.title, c.why, c.edit, failed.as_deref().unwrap_or("made"));
        }
        land(&mut s, &study, &done, "Assistant").expect("land");
        let titles: Vec<&str> = reply.changes.iter().map(|c| c.title.as_str()).collect();
        turns.push(Turn { asked: request.into(), answered: format!("{}\nApplied: {}.", reply.say, titles.join("; ")) });
        let params = json!({"path": format!("{out}/result-{n}.mp4"), "format": "h264", "scale": 0.5, "burnCaptions": true, "wait": true});
        let r = s.execute("file.exportMedia", params);
        println!("{:.1}s export {:?}", started.elapsed().as_secs_f32(), r.map(|_| ()));
    }
}
