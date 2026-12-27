// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is known of a file before anything is done with it.

use std::fs::File;
use std::io;
use std::os::unix::fs::{FileExt, PermissionsExt};

use crate::first_bytes;
use crate::kinds::form::HEAD;
use crate::marks::Origin;
use crate::{ANYTHING, Kind, Kinds, Opening, TEXT, opening};

/// What a file is, where it came from and what a double press does with it.
/// Nothing of it was opened for its meaning.
#[derive(Clone, Debug)]
pub struct Look<'a> {
    kinds: &'a Kinds,
    /// Its kind, if the list has one for it.
    pub kind: Option<&'a Kind>,
    /// Where it came from, if it is marked.
    pub origin: Option<Origin>,
    /// Whether anybody may run it.
    pub may_run: bool,
    /// What a double press does with it.
    pub opening: Opening,
    /// The address in a file that is a link, if it has one.
    pub link: Option<String>,
}

impl<'a> Look<'a> {
    /// The file `name` that begins with `head`, its first [`HEAD`] bytes.
    /// `may_run` is whether anybody may run it, and `origin` what its marks
    /// say.
    #[must_use]
    pub fn of(
        kinds: &'a Kinds,
        (name, head): (&str, &[u8]),
        may_run: bool,
        origin: Option<Origin>,
    ) -> Look<'a> {
        let kind = kinds.of(name, head);
        let opening = opening(kind, may_run, origin.as_ref().is_some_and(Origin::asks_first));
        let link = if opening == Opening::Link { first_bytes::address(head) } else { None };
        Look { kinds, kind, origin, may_run, opening, link }
    }

    /// The open file `file`, called `name`.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    pub fn at(kinds: &'a Kinds, file: &File, name: &str) -> io::Result<Look<'a>> {
        let mut head = [0; HEAD];
        let mut length = 0;
        while length < HEAD {
            match file.read_at(&mut head[length..], length as u64) {
                Ok(0) => break,
                Ok(more) => length += more,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let may_run = file.metadata()?.permissions().mode() & 0o111 != 0;
        Ok(Look::of(kinds, (name, &head[..length]), may_run, Origin::of(file)))
    }

    /// The type whose apps open it. What does something itself is of no app,
    /// but what is written as text can be read as that: a launcher of another
    /// system's. A script has apps of its own kind, and is text to others.
    #[must_use]
    pub fn opened_as(&self) -> &str {
        let Some(kind) = self.kind else { return ANYTHING };
        let is_text = || self.kinds.opened_as(kind.name()).iter().any(|name| name == TEXT);
        if !kind.has_apps() && is_text() { TEXT } else { kind.name() }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::system;

    #[test]
    fn a_look_says_what_a_file_is_and_which_apps_open_it() {
        let look = |name: &str, head: &str| Look::of(system(), (name, head.as_bytes()), true, None);
        let script = look("backup.sh", "tar c /");
        assert_eq!((script.opening, script.opened_as()), (Opening::Run, "text/x-shellscript"));
        let launcher = look("app.desktop", "[Desktop Entry]");
        assert_eq!((launcher.opening, launcher.opened_as()), (Opening::App, TEXT));
        let picture = look("sea.jpg", "");
        assert_eq!((picture.opening, picture.opened_as()), (Opening::App, "image/jpeg"));
        let program = look("tool", "\x7fELF\x02\x01\x01\0");
        assert_eq!(
            (program.opening, program.opened_as()),
            (Opening::Run, "application/x-executable")
        );
        assert_eq!(look("a.unheard-of", "\x01\x02").opened_as(), ANYTHING);
    }

    #[test]
    fn the_address_in_a_link_is_the_one_it_names() {
        let link = |head: &str| Look::of(system(), ("site.url", head.as_bytes()), true, None).link;
        assert_eq!(
            link("[InternetShortcut]\r\nIDList=\r\nurl = https://example.org/a?b=c\r\n").as_deref(),
            Some("https://example.org/a?b=c")
        );
        for none in [
            "",
            "[InternetShortcut]\r\n",
            "[InternetShortcut]\r\nURL=\r\n",
            "[InternetShortcut]\r\nURL=https://example.org/\u{1b}[2J\r\n",
            // An address is written in plain letters, which hide nothing.
            "[InternetShortcut]\r\nURL=https://example.org/\u{202e}gpj.a\r\n",
            "[InternetShortcut]\r\nURL=https://ex\u{e4}mple.org/\r\n",
            "[InternetShortcut]\r\nURL=https://example.org/ and more\r\n",
            "[Other]\r\nURL=https://example.org\r\n",
            // Cut off by the end of what is read, so nobody knows how it ends.
            "[InternetShortcut]\r\nURL=https://example.org/a",
        ] {
            assert_eq!(link(none), None, "{none:?}");
        }
        assert_eq!(Look::of(system(), ("a.txt", b"URL=x\n"), true, None).link, None);
    }

    #[test]
    fn a_file_is_looked_at_where_it_is_open() {
        let path = std::env::temp_dir().join(format!("file-types-look-{}", std::process::id()));
        fs::write(&path, "#!/bin/sh\n".repeat(1000)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let look = |name: &str| Look::at(system(), &File::open(&path).unwrap(), name).unwrap();
        assert_eq!(look("backup").kind, system().by_type("text/x-shellscript"));
        assert_eq!(look("backup").opening, Opening::App, "nobody may run it");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(look("backup").opening, Opening::Run);
        fs::remove_file(&path).unwrap();
        let folder = File::open(std::env::temp_dir()).unwrap();
        assert!(Look::at(system(), &folder, "tmp").is_err());
    }
}
