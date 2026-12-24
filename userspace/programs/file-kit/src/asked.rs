// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop has Atlas do with files, as a link that Atlas is started
//! with: whatever needs a window with rows, a question or a sheet, such as
//! the properties of a file or the question whether a program may run.
//!
//! The link names the line of a menu and the files, `atlas://do/run?PATH`. A
//! link can come from anywhere, so none does more than open a window: each
//! line that changes something asks the person there first.

use std::fmt::Write;

use crate::menus::Does;

/// What such a link begins with.
const BEFORE: &str = "atlas://do/";

/// The lines that Atlas does for others.
const LINES: [Does; 19] = [
    Does::Open,
    Does::OpenWithOther,
    Does::Preview,
    Does::Run,
    Does::Install,
    Does::Uninstall,
    Does::LookInside,
    Does::ExtractTo,
    Does::Compress,
    Does::EarlierVersions,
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
        for byte in path.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => {
                    link.push(char::from(byte));
                }
                _ => write!(link, "%{byte:02X}").expect("a string takes all"),
            }
        }
    }
    Some(link)
}

/// What `link` has Atlas do, and with which files; none if it is no such
/// link, or names no whole path.
#[must_use]
pub fn of_link(link: &str) -> Option<(Does, Vec<String>)> {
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
    use super::{link, of_link};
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
