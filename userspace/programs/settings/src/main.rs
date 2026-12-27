// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Settings as a program (settings(1)): its command line, and the files of
//! the person who started it. The window is the library's.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

use std::process::ExitCode;

use settings::key::Files;
use settings::pages::Page;

const USAGE: &str = "usage: settings [PAGE [ID|new]]\n       settings --list";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asks {
    /// The window, on the page it names if it names one.
    Window,
    /// The pages, a line each.
    List,
    /// The list for the desktop's search.
    SearchList,
}

/// The pages that have things of their own, one of which can be named.
const NAMING: [&str; 2] = ["added-by-you", "wallpaper"];

/// Whether `word` can name such a thing: it is formed as the name of a
/// launcher's file.
fn names_one(word: &str) -> bool {
    launchers::check_id(&format!("own/{word}")).is_ok()
}

/// # Errors
///
/// What is wrong with the command line.
fn asks(words: &[String]) -> Result<Asks, String> {
    match words {
        [] => Ok(Asks::Window),
        [word] if word == "--list" => Ok(Asks::List),
        [word] if word == "--search-list" => Ok(Asks::SearchList),
        [word] if word.starts_with('-') => Err(format!("there is no option {word}")),
        [page] if Page::named(page).is_some() => Ok(Asks::Window),
        [page] => Err(format!("there is no page {page:?}: settings --list has them")),
        // A launcher of the person's own, by the name of its file, or `new`
        // for an empty row; or a desktop, by its screen and its number.
        [page, its] if NAMING.contains(&&**page) && names_one(its) => Ok(Asks::Window),
        _ => Err("it opens on one page".to_owned()),
    }
}

/// Opens the window, or has the one that is open go to the page.
fn open() -> ExitCode {
    let Some(home) = std::env::home_dir().filter(|home| home.is_absolute()) else {
        eprintln!("settings: you have no home folder, where your settings are");
        return ExitCode::FAILURE;
    };
    // DukUI reads the page from the command line, here and for a window that
    // is open already.
    match settings::app(Files::of_the_system(&home), true).launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("settings: {why}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match asks(&words) {
        Ok(Asks::Window) => return open(),
        Ok(Asks::List) => print!("{}", settings::listed()),
        Ok(Asks::SearchList) => print!("{}", settings::search::list()),
        Err(why) => {
            eprintln!("settings: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_on_a_page_that_there_is_and_lists_them() {
        let given =
            |words: &[&str]| asks(&words.iter().map(|&word| word.into()).collect::<Vec<_>>()).ok();
        assert_eq!(given(&[]), Some(Asks::Window));
        assert_eq!(given(&["taskbar"]), Some(Asks::Window));
        assert_eq!(given(&["--list"]), Some(Asks::List));
        assert_eq!(given(&["--search-list"]), Some(Asks::SearchList));
        assert_eq!(given(&["added-by-you", "backup-photos"]), Some(Asks::Window));
        assert_eq!(given(&["added-by-you", "new"]), Some(Asks::Window));
        assert_eq!(given(&["wallpaper", "virtio0-0-2"]), Some(Asks::Window));
        for wrong in [
            &["nothing"][..],
            &["--page"],
            &["taskbar", "super-menu"],
            &[""],
            &["added-by-you", "../x"],
            &["added-by-you", "a", "b"],
        ] {
            assert_eq!(given(wrong), None, "{wrong:?}");
        }
    }
}
