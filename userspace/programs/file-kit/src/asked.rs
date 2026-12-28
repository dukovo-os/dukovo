// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop has Atlas do with files, as a link that Atlas is started
//! with: whatever needs a window with rows, a question or a sheet, such as
//! the properties of a file or the question whether a program may run.
//!
//! The link names the line of a menu and the files, `atlas://do/run?PATH`. A
//! link can come from anywhere, so none does more than open a window: each
//! line that changes something asks the person there first. Another link has
//! Atlas look for what was typed somewhere else, `atlas://search?WORDS`.
//!
//! The window server starts Atlas at a page of its launcher, which has one
//! word for the page and no room for a link. [`keep`] therefore writes the
//! link to the person's runtime folder, and the page is the number it has
//! there: `atlas://asked/N` means the link that is kept as N.

use std::borrow::Cow;
use std::fmt::Write;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::menus::Does;

/// What such a link begins with.
const BEFORE: &str = "atlas://do/";
/// What a link begins with that opens a search.
const SEARCH: &str = "atlas://search?";

/// The page of Atlas's launcher for a link that is kept. Its number goes
/// after it.
const PAGE: &str = "asked";
/// The folder of the links that are kept, in the person's runtime folder.
const FOLDER: &str = "atlas-asked";
/// How many are kept. The one after them takes the place of the first, which
/// Atlas has long read.
const KEPT: u64 = 64;
/// The most bytes of a link that is kept.
const LINK_MAX: u64 = 1 << 24;

/// The lines that Atlas does for others.
const LINES: [Does; 21] = [
    Does::Open,
    Does::OpenWithOther,
    Does::Preview,
    Does::Run,
    Does::Install,
    Does::Uninstall,
    Does::LookInside,
    Does::ExtractTo,
    Does::Compress,
    Does::Share,
    Does::EarlierVersions,
    Does::OpenItsFolder,
    Does::ShowTarget,
    Does::PointElsewhere,
    Does::CopyTo,
    Does::MoveTo,
    Does::Trash,
    Does::DeleteForGood,
    Does::Rename,
    Does::RenameDrive,
    Does::Properties,
];

/// The link that has Atlas do `does` with the files at `paths`; none for a
/// line that it does not do for others.
#[must_use]
pub fn link(does: &Does, paths: &[String]) -> Option<String> {
    let mut link = format!("{BEFORE}{}", LINES.iter().find(|line| *line == does)?.id());
    for (at, path) in paths.iter().enumerate() {
        link.push(if at == 0 { '?' } else { '&' });
        encode(path, &mut link);
    }
    Some(link)
}

/// The link that has Atlas look everywhere for what `typed` says.
#[must_use]
pub fn search(typed: &str) -> String {
    let mut link = SEARCH.to_owned();
    encode(typed, &mut link);
    link
}

/// What `link` has Atlas look for; none if it is no such link.
#[must_use]
pub fn of_search(link: &str) -> Option<String> {
    decoded(meant(link).strip_prefix(SEARCH)?)
}

/// Keeps `link` in the runtime folder `runtime` for the Atlas that is about
/// to be started, and gives the page of its launcher that leads to it.
///
/// # Errors
///
/// When the link is too long or the disk does not take it.
pub fn keep(runtime: &Path, link: &str) -> io::Result<String> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    if link.len() as u64 > LINK_MAX {
        return Err(io::ErrorKind::ArgumentListTooLong.into());
    }
    let folder = runtime.join(FOLDER);
    DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    let number = LAST.fetch_add(1, Ordering::Relaxed) % KEPT;
    fs::write(folder.join(number.to_string()), link)?;
    Ok(format!("{PAGE}/{number}"))
}

/// The link that `link` means: one that is kept, if it names that.
fn meant(link: &str) -> Cow<'_, str> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let kept = runtime.and_then(|runtime| kept(Path::new(&runtime), link));
    kept.map_or(Cow::Borrowed(link), Cow::Owned)
}

/// What is kept in `runtime` as the number that `link` names; none if it
/// names none, or nothing is kept there. The folder is in memory, so that the
/// thread that draws may read it.
fn kept(runtime: &Path, link: &str) -> Option<String> {
    let number = link.strip_prefix("atlas://")?.strip_prefix(PAGE)?.strip_prefix('/')?;
    let number: u64 = number.parse().ok()?;
    let mut text = String::new();
    let file = File::open(runtime.join(FOLDER).join(number.to_string())).ok()?;
    file.take(LINK_MAX).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Adds `text` to `link`, with each byte that has a meaning there as `%XX`.
fn encode(text: &str, link: &mut String) {
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                link.push(char::from(byte));
            }
            _ => write!(link, "%{byte:02X}").expect("a string takes all"),
        }
    }
}

/// What `link` has Atlas do, and with which files; none if it is no such
/// link, or names no whole path.
#[must_use]
pub fn of_link(link: &str) -> Option<(Does, Vec<String>)> {
    let link = meant(link);
    let (id, paths) = link.strip_prefix(BEFORE)?.split_once('?')?;
    let does = LINES.into_iter().find(|line| line.id() == id)?;
    let paths: Option<Vec<String>> = paths.split('&').map(decoded).collect();
    paths.filter(|paths| paths.iter().all(|path| path.starts_with('/'))).map(|paths| (does, paths))
}

/// `text` with each `%XX` as the byte it stands for, if that is text.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut parts = text.split('%');
    bytes.extend(parts.next()?.bytes());
    for part in parts {
        let digits =
            part.get(..2).filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend(part[2..].bytes());
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::{KEPT, keep, kept, link, of_link, of_search, search};
    use crate::menus::Does;

    #[test]
    fn a_link_names_a_line_and_the_files_whatever_they_are_called() {
        let paths = ["/users/dana/desktop/50 % & more?.txt", "/users/dana/desktop/größe#1"];
        let paths = paths.map(str::to_owned).to_vec();
        let link = link(&Does::OpenWithOther, &paths).unwrap();
        assert!(link.starts_with("atlas://do/open-with-other?/users/dana/desktop/50%20%25%20%26"));
        assert!(link.bytes().all(|byte| byte.is_ascii_graphic()));
        assert_eq!(of_link(&link), Some((Does::OpenWithOther, paths)));
    }

    #[test]
    fn a_search_comes_as_it_was_typed() {
        let typed = "größe \"50 % & more?\" kind:pdf #1";
        let link = search(typed);
        assert!(link.starts_with("atlas://search?gr%C3%B6%C3%9Fe%20%2250"));
        assert!(link.bytes().all(|byte| byte.is_ascii_graphic()));
        assert_eq!(of_search(&link).as_deref(), Some(typed));
        assert_eq!(of_search("atlas://search?%C3"), None);
        assert_eq!(of_search("atlas://do/open?/a"), None);
    }

    #[test]
    fn a_link_that_is_kept_is_meant_by_its_number() {
        let runtime = std::env::temp_dir().join(format!("atlas-asked-{}", std::process::id()));
        let page = keep(&runtime, "atlas://do/properties?/a").unwrap();
        assert_eq!(page, "asked/0");
        let named = format!("atlas://{page}");
        assert_eq!(kept(&runtime, &named).as_deref(), Some("atlas://do/properties?/a"));
        for none in ["atlas://asked/64", "atlas://asked/../0", "atlas://asked", "https://asked/0"] {
            assert_eq!(kept(&runtime, none), None, "{none}");
        }
        for _ in 0..2 * KEPT {
            keep(&runtime, "atlas://search?b").unwrap();
        }
        let files = std::fs::read_dir(runtime.join("atlas-asked")).unwrap().count();
        assert_eq!(files as u64, KEPT);
        assert_eq!(kept(&runtime, &named).as_deref(), Some("atlas://search?b"));
        std::fs::remove_dir_all(&runtime).unwrap();
    }

    #[test]
    fn a_link_does_nothing_by_itself() {
        assert_eq!(link(&Does::Cut, &["/a".into()]), None);
        for wrong in [
            "atlas://do/cut?/a",
            "atlas://do/run",
            "atlas://do/run?a",
            "atlas://do/run?/a&",
            "atlas://do/run?/%4",
            "atlas://do/run?/%C3",
            "atlas://do/run?/%+1",
            "atlas://trash",
            "https://do/run?/a",
        ] {
            assert_eq!(of_link(wrong), None, "{wrong}");
        }
    }
}
