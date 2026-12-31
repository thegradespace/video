//! Asks Claude for a storyboard and the pages of its first scenes, writes them to a folder and says how
//! many tokens each took. Costs money.
//! `GS_LIVE_CLAUDE_KEY_FILE=… explainer_live <folder> <how many scenes> <request>`
use filmcraft_assistant::explainer::{Said, Shape, Size, page, timing};
use filmcraft_assistant::explainer::{board_prompt, read_board, read_scene, scene_prompt};
use filmcraft_assistant::{Secret, live::Live};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = std::path::PathBuf::from(args.next().ok_or("folder")?);
    let count = args.next().ok_or("how many scenes")?.parse::<usize>()?;
    let request = args.next().ok_or("request")?;
    let key = Secret::new(std::fs::read_to_string(std::env::var("GS_LIVE_CLAUDE_KEY_FILE")?)?);
    let start = std::time::Instant::now();
    let (text, tokens) = Live.measured(&key, &board_prompt(None, &request, Shape::Wide), &[])?;
    let drafted = read_board(&text, &request)?;
    println!("storyboard: {:.0} s, {tokens} tokens: {} {:?}", start.elapsed().as_secs_f64(), drafted.say, drafted.questions);
    let Some(board) = drafted.board else { return Ok(()) };
    std::fs::write(folder.join("board.json"), serde_json::to_string_pretty(&board)?)?;
    println!("{} scenes, guide for all of them ${:.2}", board.scenes.len(), board.dollars(|_| true));
    std::thread::scope(|s| {
        for (n, scene) in board.scenes.iter().enumerate().take(count) {
            let (board, key, folder) = (&board, &key, &folder);
            s.spawn(move || {
                // without a voice, the words are spread evenly
                let words: Vec<(String, f64)> = scene.words.split_whitespace().enumerate().map(|(i, w)| (w.to_owned(), i as f64 / 2.5)).collect();
                let (seconds, said): (f64, Vec<Said>) = timing(&words, words.len() as f64 / 2.5);
                let size = Size { width: 1920, height: 1080, seconds };
                let Some(prompt) = scene_prompt(board, n, size, None) else { return };
                let start = std::time::Instant::now();
                match Live.measured(key, &prompt, &[]).and_then(|(text, tokens)| Ok((read_scene(&text)?, tokens))) {
                    Ok((drawn, tokens)) => {
                        println!("scene {}: {:.0} s, {tokens} tokens, {} bytes, {seconds} s long", n + 1, start.elapsed().as_secs_f64(), drawn.len());
                        let _ = std::fs::write(folder.join(format!("page-{}.html", n + 1)), page(&drawn, size, &said, ""));
                    }
                    Err(e) => println!("scene {}: {e:?} after {:.0} s", n + 1, start.elapsed().as_secs_f64()),
                }
            });
        }
    });
    Ok(())
}
