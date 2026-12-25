//! Counts the lines, words and characters of files, or of what is piped in.

#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::process::ExitCode;

/// The program's name, as it says it.
const NAME: &str = env!("CARGO_PKG_NAME");

/// What follows the usage line.
const USAGE: &str = "\
Counts the lines, words and characters of each FILE, or of standard input
when there is none or FILE is -. With several files it adds a total.

  -l    lines only
  -w    words only
  -m    characters only
  -h    this text";

/// What was counted in one input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    lines: u64,
    words: u64,
    chars: u64,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.lines += other.lines;
        self.words += other.words;
        self.chars += other.chars;
    }
}

/// Which counts to print, and of what.
#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    lines: bool,
    words: bool,
    chars: bool,
    help: bool,
    files: Vec<OsString>,
}

fn options(arguments: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut only_files = false;
    for argument in arguments {
        let text = argument
            .to_str()
            .filter(|text| !only_files && text.len() > 1);
        match text {
            Some("--") => only_files = true,
            Some("-h" | "--help") => options.help = true,
            Some(flags) if flags.starts_with('-') => {
                for flag in flags.chars().skip(1) {
                    match flag {
                        'l' => options.lines = true,
                        'w' => options.words = true,
                        'm' => options.chars = true,
                        _ => return Err(format!("there is no option -{flag}")),
                    }
                }
            }
            _ => options.files.push(argument),
        }
    }
    if !(options.lines || options.words || options.chars) {
        (options.lines, options.words, options.chars) = (true, true, true);
    }
    Ok(options)
}

fn usage() -> String {
    format!("Usage: {NAME} [-l] [-w] [-m] [FILE...]\n\n{USAGE}")
}

/// Counts what `input` holds, a buffer at a time. A word is what stands
/// between blanks, and a character of several bytes counts once.
fn count(mut input: impl BufRead) -> io::Result<Counts> {
    let mut counts = Counts::default();
    let mut in_word = false;
    loop {
        let piece = input.fill_buf()?;
        if piece.is_empty() {
            return Ok(counts);
        }
        for &byte in piece {
            counts.lines += u64::from(byte == b'\n');
            // The bytes after the first of a UTF-8 character begin with 10.
            counts.chars += u64::from(byte & 0xC0 != 0x80);
            let blank = byte.is_ascii_whitespace();
            counts.words += u64::from(!blank && !in_word);
            in_word = !blank;
        }
        let read = piece.len();
        input.consume(read);
    }
}

fn line(options: &Options, counts: Counts, name: &OsStr) -> String {
    let wanted = [
        (options.lines, counts.lines),
        (options.words, counts.words),
        (options.chars, counts.chars),
    ];
    let numbers: String = wanted
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, count)| format!("{count:>8}"))
        .collect();
    if name.is_empty() {
        numbers
    } else {
        format!("{numbers}  {}", name.to_string_lossy())
    }
}

/// Does what `arguments` ask, and gives whether every input was read.
fn run(
    arguments: impl IntoIterator<Item = OsString>,
    standard_input: &mut dyn BufRead,
    output: &mut dyn Write,
    errors: &mut dyn Write,
) -> io::Result<ExitCode> {
    let mut options = match options(arguments) {
        Ok(options) => options,
        Err(why) => {
            writeln!(errors, "{NAME}: {why}\n{}", usage())?;
            return Ok(ExitCode::from(2));
        }
    };
    if options.help {
        writeln!(output, "{}", usage())?;
        return Ok(ExitCode::SUCCESS);
    }
    let files = std::mem::take(&mut options.files);
    if files.is_empty() {
        let counts = count(standard_input)?;
        writeln!(output, "{}", line(&options, counts, OsStr::new("")))?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut total = Counts::default();
    let mut status = ExitCode::SUCCESS;
    for name in &files {
        let counted = if name == "-" {
            count(&mut *standard_input)
        } else {
            File::open(name).and_then(|file| count(BufReader::new(file)))
        };
        match counted {
            Ok(counts) => {
                total.add(counts);
                writeln!(output, "{}", line(&options, counts, name))?;
            }
            Err(why) => {
                writeln!(errors, "{NAME}: {}: {why}", name.to_string_lossy())?;
                status = ExitCode::FAILURE;
            }
        }
    }
    if files.len() > 1 {
        writeln!(output, "{}", line(&options, total, OsStr::new("total")))?;
    }
    Ok(status)
}

fn main() -> ExitCode {
    let arguments = std::env::args_os().skip(1);
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    // A reader that went away, as `head` does, wants no more.
    run(arguments, &mut input, &mut output, &mut io::stderr().lock()).unwrap_or(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(arguments: &[&str], input: &str) -> (ExitCode, String, String) {
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        let status = run(
            arguments.iter().map(OsString::from),
            &mut input.as_bytes(),
            &mut output,
            &mut errors,
        )
        .unwrap();
        (
            status,
            String::from_utf8(output).unwrap(),
            String::from_utf8(errors).unwrap(),
        )
    }

    #[test]
    fn lines_words_and_characters_of_what_is_piped_are_counted() {
        let (status, output, _) = said(&[], "Grüße an alle\nzwei  Wörter\n");
        assert_eq!(status, ExitCode::SUCCESS);
        assert_eq!(output, "       2       5      27\n");
        assert_eq!(said(&["-w"], "a b").1, "       2\n");
        assert_eq!(said(&["-lm"], "a b\n").1, "       1       4\n");
    }

    #[test]
    fn several_files_are_counted_with_a_total_and_a_missing_one_is_said() {
        let folder = std::env::temp_dir().join(format!("{NAME}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("poem.txt");
        std::fs::write(&file, "one two\n").unwrap();
        let name = file.to_str().unwrap();
        let (status, output, errors) = said(&["-l", name, "-", "gone"], "x\ny\n");
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(status, ExitCode::FAILURE);
        assert_eq!(
            output,
            format!("       1  {name}\n       2  -\n       3  total\n")
        );
        assert!(errors.starts_with(&format!("{NAME}: gone: ")), "{errors}");
    }

    #[test]
    fn an_option_that_does_not_exist_ends_with_two() {
        let (status, output, errors) = said(&["-x"], "");
        assert_eq!((status, output.as_str()), (ExitCode::from(2), ""));
        assert!(errors.contains("-x") && errors.contains("Usage:"));
        assert!(said(&["--help"], "").1.starts_with("Usage:"));
    }
}
