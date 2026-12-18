//! `gradespace-convert IN OUT`: turns a file into another type, such as Word to PDF or PDF to Word.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!(
            "usage: gradespace-convert IN OUT\n\nThe file types are read from the names, for example:\n  gradespace-convert letter.docx letter.pdf\n  gradespace-convert scan.pdf scan.docx\n\nWhat each editor opens and writes:\n{}",
            wordcraft_convert::summary()
        );
        return ExitCode::from(2);
    };
    match wordcraft_convert::convert(Path::new(input), Path::new(output)) {
        Ok(bytes) => {
            println!("wrote {output} ({bytes} bytes)");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("gradespace-convert: {e}");
            ExitCode::FAILURE
        }
    }
}
