// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Help: the handbook, the man pages and the answers of the version that is
//! installed, searched at once (help(1)). `help-pack` makes its pages when
//! the system is built.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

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

/// The window over the pages of `pack`, at the page `page`, or one that says
/// why there are none.
fn app(pack: Result<Rc<Pack>, String>, page: Option<String>) -> App {
    let app = App::new("org.dukovo.help");
    match pack {
        Ok(pack) => app.window(move || {
            Window::new(reader::Help::new(pack.clone(), page.as_deref()))
                .size(960.0, 640.0)
                .min_size(480.0, 360.0)
        }),
        Err(why) => app.window(move || {
            Window::new(reader::Unreadable { why: why.clone() })
                .size(480.0, 360.0)
                .min_size(320.0, 240.0)
        }),
    }
}

/// The pages in the file `path`, or why they cannot be read.
fn pages(path: &Path) -> Result<Rc<Pack>, String> {
    let bytes = std::fs::read(path).map_err(|why| why.to_string())?;
    Pack::read(bytes).map(Rc::new).map_err(|why| why.to_string())
}

fn main() -> ExitCode {
    let pack = pages(Path::new(PAGES));
    if let Err(why) = &pack {
        eprintln!("help: reading {PAGES}: {why}");
    }
    let page = std::env::args().find_map(|word| word.strip_prefix("--page=").map(str::to_owned));
    match app(pack, page).launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("help: {why}");
            ExitCode::FAILURE
        }
    }
}
