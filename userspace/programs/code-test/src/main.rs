// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that shows code, without a window: the program of the
//! code-service boot test (`tools/xtask/src/test/cases/code-service.rs`).
//!
//! It has a text in JSON and asks for its colors, as an editor does. Each
//! line on its input has it type another number, which waits for its color.
//! It says so each time, and ends with its input, or with 1 when a color does
//! not come.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::io;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use dukui::{Edit, TextDocument};
use dukui_code::{Highlighter, Language, Token};

/// How long a color may take, on a slow machine whose parser was ended.
const PATIENCE: Duration = Duration::from_secs(60);

/// The text, and where a number is typed in it.
const TEXT: &str = "{\"numbers\": [0]}\n";
const TYPED_AT: usize = 14;

struct App {
    document: TextDocument,
    colors: Highlighter,
    answers: Receiver<()>,
}

impl App {
    fn new() -> App {
        let document = TextDocument::from(TEXT);
        let (tell, answers) = channel();
        let colors = Highlighter::new(Language::Json, &document).on_answer(move || {
            // The program may be about to end.
            let _ = tell.send(());
        });
        App { document, colors, answers }
    }

    /// Waits until all `count` numbers have their color.
    fn colored(&self, count: usize) -> Result<(), String> {
        let end = Instant::now() + PATIENCE;
        loop {
            let spans = self.colors.spans(0..self.document.len());
            if spans.iter().filter(|span| span.token == Token::Number).count() == count {
                println!("code-test: numbers with their color: {count}");
                return Ok(());
            }
            let left = end.saturating_duration_since(Instant::now());
            if self.answers.recv_timeout(left).is_err() {
                return Err(format!("no color for {count} numbers: {:?}", self.colors.state()));
            }
        }
    }

    fn run(&mut self) -> Result<(), String> {
        self.colored(1)?;
        for (line, count) in io::stdin().lines().zip(2..) {
            line.map_err(|why| format!("the input: {why}"))?;
            let typed = self.document.apply(Edit::replace(TYPED_AT..TYPED_AT, ", 1"));
            typed.map_err(|why| why.to_string())?;
            self.colors.changed(&self.document);
            self.colored(count)?;
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    match App::new().run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            println!("code-test: FAILED: {why}");
            ExitCode::FAILURE
        }
    }
}
