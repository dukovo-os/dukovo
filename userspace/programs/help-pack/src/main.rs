// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `help-pack HANDBOOK MAN ANSWERS OUT` writes the file that Help reads,
//! when the system is built.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [handbook, man, answers, out] = &words[..] else {
        eprintln!("use: help-pack HANDBOOK MAN ANSWERS OUT");
        return ExitCode::from(2);
    };
    let from = help_pack::make::Sources {
        handbook: Path::new(handbook),
        man: Path::new(man),
        answers: Path::new(answers),
    };
    let made = help_pack::make::pack(&from).and_then(|pack| std::fs::write(out, pack));
    match made {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("help-pack: {why}");
            ExitCode::FAILURE
        }
    }
}
