// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person types in the address field, read into the one place it
//! means. Reading opens no file: whether the path is there is looked up
//! after it (`look`).
//!
//! It takes a path from the top, one from the home folder (`~`), one from
//! the folder in the window, each also in quotes, as a program printed it, and
//! the addresses `file://`, `smb://`, `nfs://`, `sftp://`, `atlas://` and
//! `\\server\share`. The word for one of Atlas's own places, such as Trash,
//! is that place; `./Trash` is the file.

use file_kit::places::Where;
use sysapi::mounts::Mount;

/// What the typed text means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Nothing was typed.
    Nothing,
    /// One of Atlas's own places.
    Place(Where),
    /// This path, with no `.`, `..` or empty part.
    Path(String),
    /// A folder of another computer.
    Elsewhere(Elsewhere),
    /// An address of a kind that names no folder, such as `https`.
    NoFolder(String),
}

/// The scheme of Atlas's own links.
pub const OWN: &str = "atlas";

/// The place that Atlas's own link to `name` leads to, as other programs
/// and the desktop write it. The person's home is `home`.
#[must_use]
pub fn own(name: &str, home: &str) -> Option<Where> {
    Some(match name {
        "home" => Where::Folder(home.to_owned()),
        "computer" => Where::Computer,
        "trash" => Where::Trash,
        "recent" => Where::Recent,
        "shared" => Where::Shared,
        "network" => Where::Network,
        _ => return None,
    })
}

/// How a folder of another computer is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Windows shares, `smb://` and `\\server\share`.
    Smb,
    /// `nfs://`.
    Nfs,
    /// `sftp://`.
    Sftp,
}

/// A folder of another computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    /// How it is reached.
    pub way: Way,
    /// Who signs in there, where the address says so.
    pub person: Option<String>,
    /// The computer, with the port behind a colon where the address has one.
    pub computer: String,
    /// The folder there, from the top: `/media/films`, or `/`.
    pub folder: String,
}

/// The folder of this computer at which `elsewhere` is attached, or the one
/// it is in, among `mounts`.
#[must_use]
pub fn attached(elsewhere: &Elsewhere, mounts: &[Mount]) -> Option<String> {
    let below = |mount: &Mount| {
        let (computer, folder) = shared_folder(&mount.source)?;
        let same = computer.eq_ignore_ascii_case(&elsewhere.computer);
        let folder = folder.trim_end_matches('/');
        let rest = elsewhere.folder.strip_prefix(folder).filter(|_| same)?;
        let whole = rest.is_empty() || rest.starts_with('/');
        let here = mount.path.to_str().filter(|_| whole)?.trim_end_matches('/');
        Some((folder.len(), format!("{here}{rest}")))
    };
    mounts.iter().filter_map(below).max().map(|(_, path)| path)
}

/// The computer and the folder on it that `source`, of something attached,
/// names: `//nas/media`, `nas:/media`, and either as an address.
fn shared_folder(source: &str) -> Option<(&str, &str)> {
    let bare = source.split_once("://").map_or(source, |(_, rest)| rest);
    let bare = bare.trim_start_matches('/');
    let (computer, folder) = bare.split_at(bare.find('/')?);
    let computer = computer.rsplit_once('@').map_or(computer, |(_, computer)| computer);
    let is_far = bare.len() < source.len() || computer.ends_with(':');
    is_far.then_some((computer.trim_end_matches(':'), folder))
}

/// Where the person is, as far as what they type depends on it.
#[derive(Clone, Copy, Debug)]
pub struct Here<'a> {
    /// Their home folder.
    pub home: &'a str,
    /// The folder in the window, which a path that begins with a name goes
    /// on from; the home folder where a place that is no folder shows.
    pub folder: &'a str,
    /// The name of this computer, which `file://NAME/` may carry.
    pub computer: &'a str,
}

/// Reads `typed`. `places` are the words for Atlas's own places, in the
/// person's language and in English.
#[must_use]
pub fn read(typed: &str, here: Here<'_>, places: &[(&str, Where)]) -> Reading {
    let typed = typed.trim();
    let bare = unquoted(typed);
    if bare.is_empty() {
        return Reading::Nothing;
    }
    // What is in quotes is a path, whatever it looks like.
    if bare.len() == typed.len() {
        if let Some((_, place)) = places.iter().find(|(word, _)| same_word(word, bare)) {
            return Reading::Place(place.clone());
        }
        if let Some(shared) = windows_share(bare) {
            return shared;
        }
        if let Some(address) = address(bare, here) {
            return address;
        }
    }
    Reading::Path(path(bare, here))
}

/// `typed` without the quotes around it, if it has two of a kind.
fn unquoted(typed: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&mark| typed.strip_prefix(mark)?.strip_suffix(mark))
        .unwrap_or(typed)
}

fn same_word(word: &str, typed: &str) -> bool {
    word == typed || word.to_lowercase() == typed.to_lowercase()
}

/// `typed` as a path from the top, without following links: the folder
/// above `a/b` is `a`, as the steps show it.
fn path(typed: &str, here: Here<'_>) -> String {
    let whole = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", here.home),
        _ if typed.starts_with('/') => typed.to_owned(),
        _ => return from(here.folder, typed),
    };
    straight(&whole)
}

/// Where `path`, as a link holds it, leads from the folder `folder`.
#[must_use]
pub fn from(folder: &str, path: &str) -> String {
    if path.starts_with('/') { straight(path) } else { straight(&format!("{folder}/{path}")) }
}

/// `whole` without a step that goes nowhere or back.
fn straight(whole: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            name => parts.push(name),
        }
    }
    format!("/{}", parts.join("/"))
}

/// `\\server\share\folder`.
fn windows_share(typed: &str) -> Option<Reading> {
    let rest = typed.strip_prefix(r"\\")?;
    let mut parts = rest.split(['\\', '/']).filter(|part| !part.is_empty());
    let computer = parts.next()?.to_owned();
    let folder = format!("/{}", parts.collect::<Vec<_>>().join("/"));
    Some(Reading::Elsewhere(Elsewhere { way: Way::Smb, person: None, computer, folder }))
}

/// `typed` as an address with a scheme, if it has one: a name before a
/// colon with two slashes, or `file:/`, as some programs write it.
fn address(typed: &str, here: Here<'_>) -> Option<Reading> {
    let (scheme, rest) = typed.split_once(':')?;
    let named = !scheme.is_empty()
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let scheme = scheme.to_ascii_lowercase();
    if scheme == "file" && rest.starts_with('/') && !rest.starts_with("//") {
        return Some(Reading::Path(path(&decoded(rest), here)));
    }
    let rest = rest.strip_prefix("//").filter(|_| named)?;
    let (computer, folder) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let way = match scheme.as_str() {
        "file" if is_this(computer, here) => {
            return Some(Reading::Path(path(&format!("/{}", decoded(folder)), here)));
        }
        // A file of another computer's own is reached by none of the ways.
        "smb" | "cifs" => Way::Smb,
        "nfs" => Way::Nfs,
        "sftp" => Way::Sftp,
        OWN => {
            let place = own(computer, here.home);
            return Some(place.map_or(Reading::NoFolder(scheme), Reading::Place));
        }
        _ => return Some(Reading::NoFolder(scheme)),
    };
    let (person, computer) = match computer.rsplit_once('@') {
        // A password in an address is nobody's to keep.
        Some((person, computer)) => (person.split(':').next(), computer),
        None => (None, computer),
    };
    if computer.is_empty() {
        return Some(Reading::NoFolder(scheme));
    }
    Some(Reading::Elsewhere(Elsewhere {
        way,
        person: person.filter(|person| !person.is_empty()).map(decoded),
        computer: computer.to_ascii_lowercase(),
        folder: path(&format!("/{}", decoded(folder)), here),
    }))
}

fn is_this(computer: &str, here: Here<'_>) -> bool {
    computer.is_empty()
        || computer.eq_ignore_ascii_case("localhost")
        || computer.eq_ignore_ascii_case(here.computer)
}

/// `text` with each `%XX` as the byte it stands for. Text whose bytes would
/// be no text stays as it was typed: it was a name with a percent sign.
fn decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let digit = |at: usize| after.get(at).and_then(|&byte| char::from(byte).to_digit(16));
        match (first, digit(0), digit(1)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Elsewhere, Here, Reading, Way, read};
    use file_kit::places::Where;

    const HERE: Here<'_> =
        Here { home: "/users/alex", folder: "/volumes/SANDISK/Trips", computer: "duke" };

    fn reading(typed: &str) -> Reading {
        let computer = Where::Computer;
        let places =
            [("Papierkorb", Where::Trash), ("Trash", Where::Trash), ("This computer", computer)];
        read(typed, HERE, &places)
    }

    #[test]
    fn a_path_has_one_reading() {
        for (typed, path) in [
            // From the top.
            ("/", "/"),
            ("//", "/"),
            ("/users", "/users"),
            ("/users/", "/users"),
            ("/users/alex/documents", "/users/alex/documents"),
            ("/users//alex", "/users/alex"),
            ("/users/./alex", "/users/alex"),
            ("/users/alex/..", "/users"),
            ("/..", "/"),
            ("/../../users", "/users"),
            ("  /users  ", "/users"),
            ("/users/alex/taxes 2026", "/users/alex/taxes 2026"),
            ("/tmp/50% off", "/tmp/50% off"),
            ("/tmp/a\\b", "/tmp/a\\b"),
            // From home.
            ("~", "/users/alex"),
            ("~/", "/users/alex"),
            ("~/x", "/users/alex/x"),
            ("~/x/../y", "/users/alex/y"),
            ("~/..", "/users"),
            // From the folder in the window.
            ("August", "/volumes/SANDISK/Trips/August"),
            ("August/At the lake", "/volumes/SANDISK/Trips/August/At the lake"),
            ("./August", "/volumes/SANDISK/Trips/August"),
            (".", "/volumes/SANDISK/Trips"),
            ("..", "/volumes/SANDISK"),
            ("../..", "/volumes"),
            ("../Letters", "/volumes/SANDISK/Letters"),
            (".hidden", "/volumes/SANDISK/Trips/.hidden"),
            ("~backup", "/volumes/SANDISK/Trips/~backup"),
            ("./Trash", "/volumes/SANDISK/Trips/Trash"),
            ("Trash/old", "/volumes/SANDISK/Trips/Trash/old"),
            ("12:30", "/volumes/SANDISK/Trips/12:30"),
            ("notes: old", "/volumes/SANDISK/Trips/notes: old"),
            // In quotes.
            ("\"/users/alex/taxes 2026\"", "/users/alex/taxes 2026"),
            ("'/users/alex/taxes 2026'", "/users/alex/taxes 2026"),
            ("\"~/x\"", "/users/alex/x"),
            ("'Trash'", "/volumes/SANDISK/Trips/Trash"),
            ("\"/a", "/volumes/SANDISK/Trips/\"/a"),
            ("'http://a'", "/volumes/SANDISK/Trips/http:/a"),
            // As an address of this computer.
            ("file:///users/alex", "/users/alex"),
            ("file:///users/alex/taxes%202026", "/users/alex/taxes 2026"),
            ("file:///users/alex/d%C3%A9j%C3%A0", "/users/alex/déjà"),
            ("file:///tmp/50%25", "/tmp/50%"),
            ("file:///tmp/%FF", "/tmp/%FF"),
            ("file://localhost/users", "/users"),
            ("file://duke/users", "/users"),
            ("FILE:///users", "/users"),
            ("file:/users", "/users"),
            ("file://", "/"),
        ] {
            assert_eq!(reading(typed), Reading::Path(path.into()), "{typed:?}");
        }
    }

    #[test]
    fn a_folder_of_another_computer_has_one_reading() {
        let elsewhere = |way, person: Option<&str>, computer: &str, folder: &str| {
            Reading::Elsewhere(Elsewhere {
                way,
                person: person.map(str::to_owned),
                computer: computer.to_owned(),
                folder: folder.to_owned(),
            })
        };
        for (typed, is) in [
            (r"\\nas\media", elsewhere(Way::Smb, None, "nas", "/media")),
            (r"\\nas\media\films\old", elsewhere(Way::Smb, None, "nas", "/media/films/old")),
            (r"\\nas", elsewhere(Way::Smb, None, "nas", "/")),
            ("smb://nas/media", elsewhere(Way::Smb, None, "nas", "/media")),
            ("smb://NAS/Media/", elsewhere(Way::Smb, None, "nas", "/Media")),
            ("smb://dana@nas/media", elsewhere(Way::Smb, Some("dana"), "nas", "/media")),
            ("smb://dana:secret@nas/a%20b", elsewhere(Way::Smb, Some("dana"), "nas", "/a b")),
            ("nfs://nas/export", elsewhere(Way::Nfs, None, "nas", "/export")),
            ("sftp://dana@studio", elsewhere(Way::Sftp, Some("dana"), "studio", "/")),
            ("sftp://studio:2222/srv", elsewhere(Way::Sftp, None, "studio:2222", "/srv")),
        ] {
            assert_eq!(reading(typed), is, "{typed:?}");
        }
    }

    #[test]
    fn a_word_and_what_is_no_folder_have_one_reading() {
        for (typed, is) in [
            ("", Reading::Nothing),
            ("   ", Reading::Nothing),
            ("\"\"", Reading::Nothing),
            ("Trash", Reading::Place(Where::Trash)),
            ("trash", Reading::Place(Where::Trash)),
            ("papierkorb", Reading::Place(Where::Trash)),
            ("this computer", Reading::Place(Where::Computer)),
            ("atlas://computer", Reading::Place(Where::Computer)),
            ("atlas://trash/", Reading::Place(Where::Trash)),
            ("atlas://home", Reading::Place(Where::Folder("/users/alex".into()))),
            ("atlas://settings", Reading::NoFolder("atlas".into())),
            ("https://example.org/a", Reading::NoFolder("https".into())),
            ("file://other/users", Reading::NoFolder("file".into())),
            ("smb://", Reading::NoFolder("smb".into())),
        ] {
            assert_eq!(reading(typed), is, "{typed:?}");
        }
    }
}
