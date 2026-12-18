//! Writes the sample handwriting and its four fonts to a folder:
//! `cargo run -p wordcraft-handwriting --example specimen -- <folder>`.

use std::path::PathBuf;

use wordcraft_handwriting::{Library, Weight, build_font, file_name, sample_handwriting};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args().nth(1).ok_or("usage: specimen <folder>")?);
    let hw = sample_handwriting();
    Library::new(&dir).save(&hw)?;
    for weight in Weight::ALL {
        let bytes = build_font(&hw, weight)?;
        let path = dir.join(file_name(&hw, weight));
        std::fs::write(&path, &bytes)?;
        println!("{} ({} bytes)", path.display(), bytes.len());
    }
    Ok(())
}
