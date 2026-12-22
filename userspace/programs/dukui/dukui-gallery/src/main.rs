// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-gallery`: every widget of DukUI, page by page, in its states.
//! `--page NAME` opens at a page and `--pages` prints the names.

#![forbid(unsafe_code)]

mod pages;
mod window;

use std::process::ExitCode;

use window::{Gallery, PageName};

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Start {
    Open(PageName),
    List,
    Unknown(String),
}

fn start(arguments: impl IntoIterator<Item = String>) -> Start {
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == "--pages" {
            return Start::List;
        }
        if argument == "--page" {
            let name = arguments.next().unwrap_or_default();
            return PageName::named(&name).map_or(Start::Unknown(name), Start::Open);
        }
    }
    Start::Open(PageName::Welcome)
}

fn names() -> String {
    PageName::ALL.iter().map(|page| page.slug()).collect::<Vec<_>>().join("\n")
}

fn main() -> ExitCode {
    let page = match start(std::env::args().skip(1)) {
        Start::Open(page) => page,
        Start::List => {
            println!("{}", names());
            return ExitCode::SUCCESS;
        }
        Start::Unknown(name) => {
            eprintln!("dukui-gallery: no page named \"{name}\". The pages are:\n{}", names());
            return ExitCode::from(2);
        }
    };
    match dukui::App::new("org.dukovo.DukuiGallery").window(move || Gallery::new(page)).launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dukui-gallery: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
