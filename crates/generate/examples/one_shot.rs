//! Makes ONE real, paid 5 second shot from a picture, over the same code the app uses. About $0.35.
//!
//! `cargo run -p filmcraft-generate --example one_shot -- <key file> <picture.jpg> <folder> <words>`

use filmcraft_generate::{Control, Https, Picture, Request, Secret, Shape, run};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [key, picture, folder, words] = args.as_slice() else { return Err("needs: <key file> <picture.jpg> <folder> <words>".into()) };
    // the service's own message is shown on failure; the key never is
    let key = Secret::new(std::fs::read_to_string(key).map_err(|e| format!("key file: {e}"))?);
    let bytes = std::fs::read(picture).map_err(|e| format!("picture: {e}"))?;
    let request = Request::Video { prompt: words.clone(), picture: Some(Picture { mime: "image/jpeg", bytes }), long: false, shape: Shape::Wide };
    println!("{:?}", request.price());
    for file in run(&Https::default(), &request, &key, folder.as_ref(), &Control::default())? {
        println!("{}", file.display());
    }
    Ok(())
}
