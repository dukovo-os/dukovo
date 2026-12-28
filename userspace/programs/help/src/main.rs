// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help: the handbook, the man pages and the answers of the version that is
//! installed, searched at once (help(1)). `help-pack` makes its pages when
//! the system is built.

#![forbid(unsafe_code)]

mod book;
mod reader;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;

use dukui::prelude::*;
use help_pack::Pack;

/// The pages of the system.
const PAGES: &str = "/system/resources/help/pages.help";

/// The window over the pages of `pack`, at the page `page`.
fn app(pack: Rc<Pack>, page: Option<String>) -> App {
    App::new("org.dukovo.help").window(move || {
        Window::new(reader::Help::new(pack.clone(), page.as_deref()))
            .size(960.0, 640.0)
            .min_size(480.0, 360.0)
    })
}

fn main() -> ExitCode {
    let pack = std::fs::read(Path::new(PAGES))
        .map_err(|why| why.to_string())
        .and_then(|bytes| Pack::read(bytes).map_err(|why| why.to_string()));
    let pack = match pack {
        Ok(pack) => Rc::new(pack),
        Err(why) => {
            eprintln!("help: reading {PAGES}: {why}");
            return ExitCode::FAILURE;
        }
    };
    let page = std::env::args().find_map(|word| word.strip_prefix("--page=").map(str::to_owned));
    match app(pack, page).launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("help: {why}");
            ExitCode::FAILURE
        }
    }
}
