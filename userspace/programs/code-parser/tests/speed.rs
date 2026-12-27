// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long the colors of what shows take to come back: measured by hand,
//! with `cargo test --release -p code-parser --test speed -- --ignored
//! --nocapture`.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{Seek, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use code_parser::serve::serve;
use dukui_code_protocol::frame::{Reader, put};
use dukui_code_protocol::{FromParser, Language, Replace, ToParser};
use sysapi::net::{receive_with_fds, send_with_fds};

/// About how much a screen shows.
const SCREEN: usize = 4000;

/// A hand is not faster.
const BETWEEN_KEYS: Duration = Duration::from_millis(25);

struct App {
    stream: UnixStream,
    reader: Reader,
}

impl App {
    fn say(&self, message: &ToParser<'_>, beside: Option<&File>) {
        let mut bytes = Vec::new();
        put(&mut bytes, |out| message.write(out));
        let fds: Vec<_> = beside.iter().map(|file| file.as_fd()).collect();
        send_with_fds(&self.stream, &bytes, &fds).unwrap();
    }

    fn hear(&mut self) -> FromParser {
        loop {
            if let Some(message) = self.reader.message().unwrap() {
                let message = FromParser::read(message).unwrap();
                if message != FromParser::Working {
                    return message;
                }
            }
            let stream = &self.stream;
            assert!(self.reader.receive(|to, fds| receive_with_fds(stream, to, fds, 1)).unwrap());
        }
    }
}

/// The largest that this process ever was, in MiB.
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmHWM")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() >> 10
}

/// About `length` bytes of what a file of the language looks like.
fn text(language: Language, length: usize) -> String {
    let sample = |name| {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples");
        std::fs::read_to_string(folder.join(name)).unwrap()
    };
    let (start, part, end) = match language {
        Language::Json => ("[", sample("all.json") + ",", "0]"),
        Language::Yaml => ("", "- id: 1\n  label: \"one\"\n  sizes: [1, 2]\n".into(), ""),
        Language::Markdown => ("", sample("all.md").split_off(24), ""),
        Language::Rust => ("", sample("all.rs"), ""),
        Language::Python => ("", sample("all.py"), ""),
        Language::Shell => ("", sample("all.sh"), ""),
        _ => ("", sample("all.log"), ""),
    };
    start.to_owned() + &part.repeat(length / part.len() + 1) + end
}

fn measure(language: Language, megabytes: usize, word: &str) {
    let text = text(language, megabytes * 1_000_000);
    let path = std::env::temp_dir().join(format!("code-parser-speed-{}", std::process::id()));
    let mut file =
        File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.rewind().unwrap();

    let (here, there) = UnixStream::pair().unwrap();
    let parser = std::thread::spawn(move || serve(&there));
    let mut app = App { stream: here, reader: Reader::default() };
    let (document, length) = (1, text.len());
    let middle = text.floor_char_boundary(length / 2);
    let began = Instant::now();
    app.say(&ToParser::Open { document, revision: 0, language, length }, Some(&file));
    app.say(&ToParser::Show { document, range: middle..middle + SCREEN }, None);
    app.hear();
    let first = began.elapsed();
    let mut times: Vec<Duration> = Vec::new();
    // A word grows and is taken away again.
    let at = middle + text[middle..].find(word).unwrap() + 1;
    for key in 0..100_usize {
        let typed = key % 10;
        let (range, text) =
            if key % 20 < 10 { (at + typed..at + typed, "a") } else { (at..at + 1, "") };
        std::thread::sleep(BETWEEN_KEYS);
        let began = Instant::now();
        let parts = vec![Replace { range, text }];
        app.say(&ToParser::Edit { document, revision: 1 + key as u64, parts }, None);
        let mut spans = Vec::new();
        while spans.is_empty() {
            if let FromParser::Colored { revision, spans: new, .. } = app.hear()
                && revision == 1 + key as u64
            {
                spans = new;
            }
        }
        times.push(began.elapsed());
    }
    let began = Instant::now();
    app.say(&ToParser::Folds { document }, None);
    let folds = loop {
        if let FromParser::Folds { folds, .. } = app.hear() {
            break folds;
        }
    };
    let fold = began.elapsed();
    drop(app);
    parser.join().unwrap().unwrap();
    times.sort_unstable();
    println!(
        "{language:?}, {megabytes} MB: first {first:?}; key {:?}, 95 of 100 under {:?}, at most {:?}; {} folds {fold:?}; peak {} MiB",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1],
        folds.len(),
        peak(),
    );
}

#[test]
#[ignore = "it measures"]
fn a_key_has_its_color() {
    for megabytes in [1, 10] {
        for (language, word) in [
            (Language::Json, "label\": \"one"),
            (Language::Markdown, "Words"),
            (Language::Rust, "row.to"),
            (Language::Python, "why"),
            (Language::Shell, "none"),
            (Language::Yaml, "one"),
            (Language::Log, "start"),
        ] {
            measure(language, megabytes, word);
        }
    }
}
