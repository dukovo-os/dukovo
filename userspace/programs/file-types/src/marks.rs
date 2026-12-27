// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mark of a file that came from elsewhere (ADR 1228).
//!
//! It is what others write already, and there is no third of Dukovo's:
//! [`URL`], the address a file was downloaded from, which `curl` and
//! browsers set, and [`ZONE`], which Windows writes and drives with NTFS
//! have. The zone has the lines of an INI file:
//!
//! ```text
//! [ZoneTransfer]
//! ZoneId=3
//! HostUrl=https://example.org/backup.sh
//! ```
//!
//! Zones 3 and 4 are the internet and places that are not to be trusted. A
//! file in one is asked about before it first runs. A person's yes leaves
//! the address and sets the zone to 2, the trusted places, so nobody is
//! asked again and the file still says where it came from.

use std::io;
use std::os::fd::AsFd;

use sysapi::fs::{set_xattr_of, xattr_of};

/// The attribute with the address that a file was downloaded from.
pub const URL: &str = "user.xdg.origin.url";

/// The attribute with the zone that a file came from.
pub const ZONE: &str = "user.Zone.Identifier";

/// The zone of a place the person trusts, and that of the internet.
const TRUSTED: u32 = 2;
const INTERNET: u32 = 3;

/// The most characters of a host's name that are shown: the most that a
/// name has.
const HOST_MAX: usize = 253;

/// Where a file came from, by its marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The host it was downloaded from, if the mark names one:
    /// `example.org`.
    pub host: Option<String>,
    /// The ID of the app that saved it, if the mark names that alone.
    pub app: Option<String>,
    zone: Option<u32>,
}

impl Origin {
    /// What the marks say whose values these are, unless a file has
    /// neither.
    #[must_use]
    pub fn of_values(url: Option<&[u8]>, zone: Option<&[u8]>) -> Option<Origin> {
        if url.is_none() && zone.is_none() {
            return None;
        }
        let words =
            |value: Option<&[u8]>| String::from_utf8_lossy(value.unwrap_or_default()).into_owned();
        let (url, zone) = (words(url), words(zone));
        let says = |key| zone.lines().find_map(|line| value_of(line, key));
        let urls = [Some(url.as_str()), says("HostUrl"), says("ReferrerUrl")];
        Some(Origin {
            host: urls.into_iter().flatten().find_map(host),
            app: says("LastWriterPackageFamilyName").filter(|id| is_id(id)).map(str::to_owned),
            zone: says("ZoneId").and_then(|zone| zone.parse().ok()),
        })
    }

    /// What the marks of the open file `file` say, unless it has none. A
    /// mark that cannot be read counts as one that says nothing more.
    #[must_use]
    pub fn of(file: impl AsFd) -> Option<Origin> {
        let value = |name| match xattr_of(&file, name) {
            Ok(value) => Some(value),
            Err(e) if is_none(&e) => None,
            Err(_) => Some(Vec::new()),
        };
        Origin::of_values(value(URL).as_deref(), value(ZONE).as_deref())
    }

    /// Whether the person is asked before the file first runs: unless a
    /// zone says that its place is trusted.
    #[must_use]
    pub fn asks_first(&self) -> bool {
        self.zone.is_none_or(|zone| zone > TRUSTED)
    }
}

/// The value that `line` of a zone gives `key`, if it is that key's.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (named, value) = line.split_once('=')?;
    named.trim().eq_ignore_ascii_case(key).then(|| value.trim())
}

/// Whether `error` says that a file has no such attribute, or its drive no
/// attributes at all.
fn is_none(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ENODATA | libc::EOPNOTSUPP))
}

/// Marks the new file `file`, open to write, as saved by the app `app`,
/// which reaches the network. One that has a mark already keeps it, since
/// the app said more.
///
/// # Errors
///
/// What the system refuses it with. A drive that keeps no attributes takes
/// no mark, which is no error.
pub fn mark_saved(file: impl AsFd, app: &str) -> io::Result<()> {
    if Origin::of(&file).is_some() {
        return Ok(());
    }
    let zone =
        format!("[ZoneTransfer]\r\nZoneId={INTERNET}\r\nLastWriterPackageFamilyName={app}\r\n");
    set(file, &zone)
}

/// Notes the person's yes to run the file `file`, open to write, if it has
/// a mark that is asked about: it is not from then on.
///
/// # Errors
///
/// What the system refuses it with.
pub fn trust(file: impl AsFd) -> io::Result<()> {
    if !Origin::of(&file).is_some_and(|origin| origin.asks_first()) {
        return Ok(());
    }
    let zone = xattr_of(&file, ZONE).unwrap_or_default();
    set(file, &trusted(&String::from_utf8_lossy(&zone)))
}

/// What [`ZONE`] holds after the person's yes, if it held `zone`: its place
/// is trusted, and what else it says stays.
#[must_use]
pub fn trusted(zone: &str) -> String {
    let mut trusted = format!("[ZoneTransfer]\r\nZoneId={TRUSTED}\r\n");
    let others =
        zone.lines().filter(|line| line.contains('=') && value_of(line, "ZoneId").is_none());
    for line in others {
        trusted.push_str(line.trim_end());
        trusted.push_str("\r\n");
    }
    trusted
}

fn set(file: impl AsFd, zone: &str) -> io::Result<()> {
    match set_xattr_of(file, ZONE, Some(zone.as_bytes())) {
        Err(e) if e.raw_os_error() == Some(libc::EOPNOTSUPP) => Ok(()),
        set => set,
    }
}

/// The host of a web address, if it has one that is plainly a name.
fn host(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if !["https", "http", "ftp", "ftps"].iter().any(|known| scheme.eq_ignore_ascii_case(known)) {
        return None;
    }
    let place = rest.split(['/', '?', '#', '\\']).next()?;
    // What stands before the last @ is a name and a password, which may be
    // written to pass for the host.
    let place = place.rsplit('@').next()?;
    let host = match place.strip_prefix('[') {
        Some(address) => address.split(']').next()?,
        None => place.split(':').next()?,
    };
    let is_name = !host.is_empty()
        && host.len() <= HOST_MAX
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'));
    is_name.then(|| host.to_ascii_lowercase())
}

/// Whether `id` can be an app's: words, dots and dashes.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= HOST_MAX
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    #[test]
    fn a_host_is_read_from_a_web_address_and_nothing_else() {
        for (url, name) in [
            ("https://Example.org/a?b=c", "example.org"),
            ("http://example.org:8080", "example.org"),
            ("https://bank.com@example.org/", "example.org"),
            ("https://bank.com\\@example.org/", "bank.com"),
            ("https://example.org#@bank.com", "example.org"),
            ("https://[2001:db8::1]:443/a", "2001:db8::1"),
            (" ftp://example.org/ ", "example.org"),
        ] {
            assert_eq!(host(url).as_deref(), Some(name), "{url}");
        }
        for url in [
            "about:internet",
            "file:///home/kim/a",
            "https://",
            "https://a b/",
            "https://\u{202e}a/",
        ] {
            assert_eq!(host(url), None, "{url}");
        }
    }

    #[test]
    fn the_marks_of_others_are_read() {
        let of = |url: Option<&str>, zone: Option<&str>| {
            Origin::of_values(url.map(str::as_bytes), zone.map(str::as_bytes))
        };
        assert_eq!(of(None, None), None);
        let curl = of(Some("https://example.org/a.sh"), None).expect("a mark");
        assert_eq!((curl.host.as_deref(), curl.asks_first()), (Some("example.org"), true));

        let windows = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.org/\r\n\
                       HostUrl=https://files.example.org/setup.exe\r\n";
        let origin = of(None, Some(windows)).expect("a mark");
        assert_eq!(origin.host.as_deref(), Some("files.example.org"));
        assert!(origin.asks_first());

        for (zone, asks) in [
            ("ZoneId=0", false),
            ("ZoneId=1", false),
            ("zoneid = 2", false),
            ("ZoneId=3", true),
            ("ZoneId=4", true),
            ("ZoneId=", true),
            ("ZoneId=-1", true),
            ("", true),
        ] {
            assert_eq!(of(None, Some(zone)).map(|o| o.asks_first()), Some(asks), "{zone}");
        }
    }

    #[test]
    fn a_yes_keeps_where_the_file_came_from() {
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.org/a\r\n";
        let origin = Origin::of_values(None, Some(trusted(zone).as_bytes())).expect("a mark");
        assert_eq!((origin.host.as_deref(), origin.asks_first()), (Some("example.org"), false));
        assert_eq!(trusted(""), "[ZoneTransfer]\r\nZoneId=2\r\n");
    }

    #[test]
    fn a_file_is_marked_once_and_trusted_at_a_yes() {
        let path = std::env::temp_dir().join(format!("file-types-{}", std::process::id()));
        let file = File::create_new(&path).expect("a file");
        std::fs::remove_file(&path).expect("it is not left behind");
        assert_eq!(Origin::of(&file), None);
        trust(&file).expect("there is nothing to trust");
        assert_eq!(Origin::of(&file), None);

        mark_saved(&file, "org.example.Browser").expect("the mark");
        let origin = Origin::of(&file).expect("a mark");
        assert_eq!(origin.app.as_deref(), Some("org.example.Browser"));
        assert!(origin.asks_first() && origin.host.is_none());
        mark_saved(&file, "org.example.Other").expect("the mark");
        assert_eq!(Origin::of(&file), Some(origin));
        trust(&file).expect("the yes");
        let origin = Origin::of(&file).expect("a mark");
        assert_eq!(origin.app.as_deref(), Some("org.example.Browser"));
        assert!(!origin.asks_first());
    }
}
