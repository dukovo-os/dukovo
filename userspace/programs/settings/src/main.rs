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

const USAGE: &str =
    "usage: settings [PAGE [SETTING|ID|new|APP [ITS-PAGE]]]\n       settings --list";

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

/// The page that can be opened at an app.
const OF_APPS: &str = "installed-apps";

/// Whether `word` can name something on a page: it is formed as the name of a
/// launcher's file.
fn names_one(word: &str) -> bool {
    launchers::check_id(&format!("own/{word}")).is_ok()
}

/// Whether `word` is formed as the name of a page, or as two with a `/`
/// between them, for a page in a page.
fn names_a_page(word: &str) -> bool {
    let is_of = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    word.splitn(2, '/').all(|name| {
        name.len() <= 64 && !name.starts_with('-') && !name.is_empty() && name.chars().all(is_of)
    })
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
        // A word that names no page opens the first one, which says so: an
        // app may ask for a page of a later release.
        [page] if Page::named(page).is_some() || names_a_page(page) => Ok(Asks::Window),
        [page] => Err(format!("there is no page {page:?}: settings --list has them")),
        // A setting of the page, a launcher of the person's own by the name of
        // its file, a desktop by its screen and its number, or a kind of
        // permission. The page says so where it has no such thing.
        [page, its] if names_a_page(page) && names_one(its) => Ok(Asks::Window),
        [page, app, its @ ..]
            if page == OF_APPS
                && manifest::bundle::check_full_id(app).is_ok()
                && (its.is_empty() || its.len() == 1 && names_one(&its[0])) =>
        {
            Ok(Asks::Window)
        }
        _ => Err("it opens on one page".to_owned()),
    }
}

/// Opens the window, or has the one that is open go to the page.
fn open() -> ExitCode {
    let Some(home) = std::env::home_dir().filter(|home| home.is_absolute()) else {
        eprintln!("settings: you have no home folder, where your settings are");
        return ExitCode::FAILURE;
    };
    let files = Files::of_the_system(&home);
    files.computer.starter.leave_session();
    // DukUI reads the page from the command line, here and for a window that
    // is open already.
    match settings::app(files, true).launch() {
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
        assert_eq!(given(&["taskbar", "taskbar-date"]), Some(Asks::Window));
        assert_eq!(given(&["permissions", "microphone"]), Some(Asks::Window));
        assert_eq!(given(&["added-by-you", "backup-photos"]), Some(Asks::Window));
        assert_eq!(given(&["added-by-you", "new"]), Some(Asks::Window));
        assert_eq!(given(&["wallpaper", "virtio0-0-2"]), Some(Asks::Window));
        assert_eq!(given(&["installed-apps", "org.example.water"]), Some(Asks::Window));
        let page = ["installed-apps", "org.example.water", "general"];
        assert_eq!(given(&page), Some(Asks::Window));
        assert_eq!(given(&["nothing"]), Some(Asks::Window));
        assert_eq!(given(&["apps/documents"]), Some(Asks::Window));
        for wrong in [
            &["--page"][..],
            &["No Page"],
            &["taskbar", "taskbar.date"],
            &["taskbar", "--list"],
            &["taskbar", "taskbar-date", "taskbar-size"],
            &[""],
            &["apps/"],
            &["apps/a/b"],
            &["apps/--list"],
            &["added-by-you", "../x"],
            &["installed-apps", "../x"],
            &["installed-apps", "org.example.water", "../x"],
            &["installed-apps", "org.example.water", "a", "b"],
            &["added-by-you", "a", "b"],
        ] {
            assert_eq!(given(wrong), None, "{wrong:?}");
        }
    }
}
