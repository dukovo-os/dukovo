// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a Trash folder is laid out: as freedesktop.org's Trash
//! specification 1.0 has it, so that a drive's Trash is the same for every
//! system it is plugged into.
//!
//! A Trash has two folders. What was thrown away is in `files`, and for
//! each thing there `info` has a file of its name with `.trashinfo` behind
//! it, which says where it was and when it went.

use crate::split;

/// The folder with what was thrown away.
pub const FILES: &str = "files";
/// The folder with where it was and when.
pub const INFO: &str = "info";
/// What ends the name of each file in [`INFO`].
pub const ENDING: &str = ".trashinfo";
/// The longest info file that is read: a path of 4 KiB with each byte
/// written as three, and room for keys others add.
pub const INFO_MAX: u64 = 16 << 10;
/// A person's own Trash, in their home.
pub const IN_HOME: &str = ".local/share/Trash";

/// The name of the Trash of the person `uid` at the top of a drive.
#[must_use]
pub fn on_drive(uid: u32) -> String {
    format!(".Trash-{uid}")
}

/// Whether `path` is something that was thrown away, or lies in a folder
/// that was: beneath the `files` of a Trash in a home or at the top of a
/// drive.
#[must_use]
pub fn holds(path: &str) -> bool {
    let mut path = path;
    while let Some((folder, _)) = split(path) {
        if split(folder).is_some_and(|(trash, name)| name == FILES && is_trash(trash)) {
            return true;
        }
        path = folder;
    }
    false
}

/// Whether the folder at `path` is a Trash by its place and name.
fn is_trash(path: &str) -> bool {
    let is_on_drive = split(path).is_some_and(|(_, name)| {
        let number = name.rsplit('-').next().and_then(|number| number.parse().ok());
        number.is_some_and(|uid| name == on_drive(uid))
    });
    is_on_drive
        || path.strip_suffix(IN_HOME).is_some_and(|home| home.len() > 1 && home.ends_with('/'))
}

/// Where something in the Trash was, and when it went there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// Its path: absolute in the Trash of a home, from the drive's top in
    /// a drive's.
    pub path: String,
    /// When, by the clock on the wall there: `2026-12-23T17:04:09`.
    pub when: String,
}

impl Info {
    /// The info file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        format!("[Trash Info]\nPath={}\nDeletionDate={}\n", encoded(&self.path), self.when)
    }

    /// What an info file says. None for one that says no path, or one that
    /// could lead elsewhere: the file may have been written by anyone who
    /// had the drive. Of keys it does not know it takes no notice, as the
    /// specification asks.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Info> {
        let mut lines = text.lines();
        if lines.next()?.trim_end() != "[Trash Info]" {
            return None;
        }
        let (mut path, mut when) = (None, None);
        for line in lines.take_while(|line| !line.starts_with('[')) {
            match line.split_once('=') {
                Some(("Path", value)) if path.is_none() => path = Some(decoded(value)?),
                Some(("DeletionDate", value)) if when.is_none() => when = Some(value.trim_end()),
                _ => {}
            }
        }
        let path = path?;
        let plain = if path.starts_with('/') { path.clone() } else { format!("/{path}") };
        split(&plain)?;
        let when = when.filter(|when| is_time(when)).unwrap_or_default().to_owned();
        Some(Info { path, when })
    }

    /// Its whole path, for a Trash at the top of the drive `top`, or in a
    /// home, which has none. None for an absolute path in a drive's Trash
    /// and for one that is not in a home's.
    #[must_use]
    pub fn whole_path(&self, top: Option<&str>) -> Option<String> {
        match top {
            None => self.path.starts_with('/').then(|| self.path.clone()),
            Some(top) => (!self.path.starts_with('/')).then(|| crate::join(top, &self.path)),
        }
    }
}

/// Whether `when` is a day and time as `2026-12-23T17:04:09`.
fn is_time(when: &str) -> bool {
    let like = b"0000-00-00T00:00:00";
    when.len() == like.len()
        && when.bytes().zip(like).all(|(byte, &like)| match like {
            b'0' => byte.is_ascii_digit(),
            _ => byte == like,
        })
}

/// `path` as a URI writes it (RFC 2396): bytes that are no letter, digit or
/// one of a few marks as `%` and two digits.
fn encoded(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

/// The path `text` writes; none when a `%` has no two digits behind it, or
/// it is no text.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
        let (high, low) = (digit(rest.next())?, digit(rest.next())?);
        bytes.push(u8::try_from(high * 16 + low).ok()?);
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::{Info, holds};

    fn info(path: &str) -> Info {
        Info { path: path.into(), when: "2026-12-23T17:04:09".into() }
    }

    #[test]
    fn a_trash_holds_what_is_beneath_its_files() {
        for path in [
            "/users/dana/.local/share/Trash/files/a",
            "/users/dana/.local/share/Trash/files/a/b/c",
            "/users/dana/files/.local/share/Trash/files/a",
            "/volumes/STICK/.Trash-1000/files/a",
            "/.Trash-0/files/a",
        ] {
            assert!(holds(path), "{path}");
        }
        for path in [
            "/users/dana/a",
            "/users/dana/.local/share/Trash/files",
            "/users/dana/.local/share/Trash/info/a.trashinfo",
            "/users/dana/a.local/share/Trash/files/a",
            "/users/dana/Trash/files/a",
            "/.local/share/Trash/files/a",
            "/volumes/STICK/.Trash-1000/files",
            "/volumes/STICK/.Trash-01/files/a",
            "/volumes/STICK/.Trash-/files/a",
            "/volumes/STICK/a.Trash-1/files/a",
            "/volumes/STICK/.Trash-1000/a/files/b",
        ] {
            assert!(!holds(path), "{path}");
        }
    }

    #[test]
    fn an_info_file_is_read_as_it_was_written() {
        for path in ["/users/dana/a b%20.txt", "photos/Zoë & co\n.jpg", "/users/dana/=x"] {
            assert_eq!(Info::from_text(&info(path).to_text()), Some(info(path)), "{path:?}");
        }
        assert_eq!(
            info("a b").to_text(),
            "[Trash Info]\nPath=a%20b\nDeletionDate=2026-12-23T17:04:09\n"
        );
    }

    #[test]
    fn what_others_wrote_is_read_with_care() {
        let read = |text: &str| Info::from_text(text);
        let others =
            "[Trash Info]\r\nX-Key=1\nPath=a\nPath=b\nDeletionDate=yesterday\n[Other]\nPath=c";
        assert_eq!(read(others), Some(Info { path: "a".into(), when: String::new() }));
        for bad in [
            "",
            "Path=a",
            "[Trash Info]\n",
            "[Trash Info]\nPath=",
            "[Trash Info]\nPath=%2",
            "[Trash Info]\nPath=%zz",
            "[Trash Info]\nPath=%FF",
            "[Trash Info]\nPath=../up",
            "[Trash Info]\nPath=a/../../up",
            "[Trash Info]\nPath=a%00b",
            "[Trash Info]\nPath=/",
        ] {
            assert_eq!(read(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_path_leads_only_onto_its_own_drive() {
        let whole = |path: &str, top| info(path).whole_path(top);
        assert_eq!(whole("/users/dana/a", None).as_deref(), Some("/users/dana/a"));
        assert_eq!(whole("a", None), None);
        assert_eq!(whole("b/a", Some("/volumes/S")).as_deref(), Some("/volumes/S/b/a"));
        assert_eq!(whole("/users/dana/a", Some("/volumes/S")), None);
    }
}
