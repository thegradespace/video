//! Asks Claude for a storyboard and the page of one scene, and writes them to a folder. Costs money.
//! `GS_LIVE_CLAUDE_KEY_FILE=… explainer_live <folder> <scene number> <request>`
use filmcraft_assistant::explainer::{Said, Size, board_prompt, page, read_board, read_scene, scene_prompt};
use filmcraft_assistant::{Secret, Transport, live::Live};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = std::path::PathBuf::from(args.next().ok_or("folder")?);
    let index = args.next().ok_or("scene")?.parse::<usize>()?.saturating_sub(1);
    let request = args.next().ok_or("request")?;
    let key = Secret::new(std::fs::read_to_string(std::env::var("GS_LIVE_CLAUDE_KEY_FILE")?)?);
    let start = std::time::Instant::now();
    let drafted = read_board(&Live.send(&key, &board_prompt(None, &request, 1920, 1080), &[])?, &request)?;
    println!("storyboard after {:.0} s: {} {:?}", start.elapsed().as_secs_f64(), drafted.say, drafted.questions);
    let Some(board) = drafted.board else { return Ok(()) };
    std::fs::write(folder.join("board.json"), serde_json::to_string_pretty(&board)?)?;
    let scene = board.scenes.get(index).ok_or("no such scene")?;
    let size = Size { width: 1920, height: 1080, seconds: scene.seconds() };
    // Without a voice yet, words are spread evenly.
    let words: Vec<&str> = scene.words.split_whitespace().collect();
    let said: Vec<Said> = words.iter().enumerate().map(|(i, w)| Said { t: i as f64 / 2.5, w: (*w).to_owned() }).collect();
    let start = std::time::Instant::now();
    let drawn = read_scene(&Live.send(&key, &scene_prompt(&board, index, size, None).ok_or("scene")?, &[])?)?;
    println!("scene after {:.0} s: {} bytes, {:.1} s long", start.elapsed().as_secs_f64(), drawn.len(), size.seconds);
    std::fs::write(folder.join("page.html"), page(&drawn, size, &said, ""))?;
    Ok(())
}
