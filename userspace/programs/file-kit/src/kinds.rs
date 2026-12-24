// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What kind of thing a file is, in words and as an icon.
//!
//! A kind is told by the name's ending, which the system's list knows
//! (types(5), `file-types`), and by what the folder says the name is, so a
//! row has it at once and no file is opened for it. An ending that the list
//! has not is said as it is: "RAW2 file".
//!
//! The order of the column "Kind" is folders, then the list's own: what holds
//! text, documents, pictures, songs, videos, archives, programs and the rest,
//! so that like stands beside like in every language.

use dukui::{Text, t};
use file_types::Acts;

pub use file_types::Class;

use crate::list::{Facts, Item, There, What};

/// The rights that let somebody run a file.
pub(crate) const RUNS: u32 = 0o111;

/// An ending the list has not, in capitals, as [`Kind::Ending`] holds it:
/// at most eight letters and digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ending([u8; 8]);

impl Ending {
    /// `ending` if it is short and plain enough to be said as a kind.
    fn new(ending: &str) -> Option<Ending> {
        let plain = !ending.is_empty()
            && ending.len() <= 8
            && ending.bytes().all(|byte| byte.is_ascii_alphanumeric());
        plain.then(|| {
            let mut kept = [0; 8];
            kept[..ending.len()].copy_from_slice(ending.as_bytes());
            kept.make_ascii_uppercase();
            Ending(kept)
        })
    }

    /// The ending, in capitals.
    #[must_use]
    pub fn as_str(&self) -> &str {
        let end = self.0.iter().position(|&byte| byte == 0).unwrap_or(self.0.len());
        str::from_utf8(&self.0[..end]).unwrap_or_default()
    }
}

/// The kind of a file or a folder. The order is that of the column "Kind".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// A folder.
    Folder,
    /// A link to a folder.
    LinkToFolder,
    /// A link to a file, or one that was not followed.
    Link,
    /// A link that leads nowhere.
    BrokenLink,
    /// A kind of the system's list.
    Known(&'static file_types::Kind),
    /// What can be run, and whose name says no more.
    Program,
    /// A file whose ending is not in the list.
    Ending(Ending),
    /// A file without an ending.
    File,
    /// A socket, a pipe or a device.
    Special,
}

impl Kind {
    /// The kind's words: "JPEG picture".
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Kind::Folder => t!("file-kit-kind-folder"),
            Kind::LinkToFolder => t!("file-kit-kind-link-to-folder"),
            Kind::Link => t!("file-kit-kind-link"),
            Kind::BrokenLink => t!("file-kit-kind-broken-link"),
            Kind::Known(kind) => Text::verbatim(kind.words()),
            Kind::Program => t!("file-kit-kind-program"),
            Kind::Ending(ending) => {
                t!("file-kit-kind-ending", ending = ending.as_str().to_owned())
            }
            Kind::File => t!("file-kit-kind-file"),
            Kind::Special => t!("file-kit-kind-special"),
        }
    }

    /// The kind's icon, by its name in the system's set.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Kind::Folder | Kind::LinkToFolder => "folder",
            Kind::Link => "emblem-symbolic-link",
            Kind::Known(kind) => kind.icon(),
            Kind::Program => "application-x-executable",
            Kind::BrokenLink | Kind::Ending(_) | Kind::File => "application-octet-stream",
            Kind::Special => "gear",
        }
    }

    /// What it is for.
    #[must_use]
    pub fn class(self) -> Class {
        match self {
            Kind::Folder | Kind::LinkToFolder => Class::Folder,
            Kind::Known(kind) => kind.class(),
            Kind::Program => Class::Program,
            Kind::Link | Kind::BrokenLink | Kind::Ending(_) | Kind::File | Kind::Special => {
                Class::Other
            }
        }
    }

    /// Whether it is a bundle of Dukovo's, which can be installed.
    pub(crate) fn is_package(self) -> bool {
        matches!(self, Kind::Known(kind) if kind.acts() == Some(Acts::Bundle))
    }

    /// Whether files of this kind are run by themselves: programs and
    /// scripts.
    pub(crate) fn is_run(self) -> bool {
        match self {
            Kind::Known(kind) => matches!(kind.acts(), Some(Acts::Program | Acts::Script)),
            kind => kind == Kind::Program,
        }
    }
}

/// The kind of what is called `name` and is a `what`, with what more its
/// facts tell once they are there: where a link leads, and whether a file
/// without an ending is a program.
#[must_use]
pub fn of(name: &str, what: What, facts: Option<&Facts>) -> Kind {
    match what {
        What::Folder => Kind::Folder,
        What::Special => Kind::Special,
        What::Link => match facts.and_then(|facts| facts.leads.as_ref()).map(|leads| leads.there) {
            Some(There::Is(What::Folder)) => Kind::LinkToFolder,
            Some(There::Nothing) => Kind::BrokenLink,
            _ => Kind::Link,
        },
        What::File => of_file(name, facts.is_some_and(|facts| facts.mode & RUNS != 0)),
    }
}

/// The kind of the file `name`, which can be run or cannot.
fn of_file(name: &str, runs: bool) -> Kind {
    if let Some(kind) = file_types::system().by_name(name) {
        return Kind::Known(kind);
    }
    // `backup.2026` that can be run is a program, whatever its dot.
    if runs {
        return Kind::Program;
    }
    let bare = name.strip_prefix('.').unwrap_or(name);
    let ending = bare.rsplit_once('.').filter(|(stem, _)| !stem.is_empty());
    ending.and_then(|(_, ending)| Ending::new(ending)).map_or(Kind::File, Kind::Ending)
}

/// Whether `name` tells a kind.
pub(crate) fn is_told_by(name: &str) -> bool {
    file_types::system().by_name(name).is_some()
}

/// The icon of a row, by its name in the system's set: a link has the icon
/// of what it leads to, as far as its name tells.
#[must_use]
pub fn icon(item: &Item) -> &'static str {
    let Kind::Link = item.kind else { return item.kind.icon() };
    let to = item.facts.as_ref().and_then(|facts| facts.leads.as_ref()).map(|leads| &*leads.to);
    let name = to.and_then(|to| to.rsplit('/').next()).unwrap_or(&item.name);
    match of_file(name, false) {
        Kind::File => of_file(&item.name, false).icon(),
        kind => kind.icon(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::Leads;
    use crate::scratch::{facts, item, said};

    const PICTURES: &str = include_str!("../../dukui/dukui-render/icons/index.toml");

    #[test]
    fn every_kind_has_a_picture_of_the_set() {
        for kind in file_types::system().iter() {
            let icon = Kind::Known(kind).icon();
            assert!(PICTURES.contains(&format!("\nname = \"{icon}\"\n")), "{kind:?}: {icon}");
        }
    }

    #[test]
    fn a_name_tells_the_kind_and_the_right_to_run_helps_where_it_does_not() {
        let words = |name: &str, runs| said(&of_file(name, runs).words());
        assert_eq!(of_file("a.JPG", false), of_file("b.jpeg", true), "as on every stick");
        assert_eq!(words("a.JPG", false), "JPEG picture");
        assert_eq!(words("README", false), "Text document");
        assert_eq!(of_file("tool", false), Kind::File);
        assert_eq!(of_file(".hushlogin", false), Kind::File);
        assert_eq!(words("a.xyzzy", false), "XYZZY file");
        assert_eq!(of_file("a.much too long an ending", false), Kind::File);
        assert_eq!(of_file("tool", true), Kind::Program);
        assert_eq!(of_file("tool.2026", true), Kind::Program);
        assert_eq!(of_file("tool", true).class(), Class::Program);
    }

    #[test]
    fn programs_and_scripts_are_run_and_text_is_not() {
        for (name, is_run) in
            [("a.sh", true), ("a.py", true), ("a.exe", false), ("a.txt", false), ("a.png", false)]
        {
            assert_eq!(of_file(name, true).is_run(), is_run, "{name}");
        }
        assert!(of_file("tool", true).is_run());
    }

    #[test]
    fn folders_come_first_and_what_says_nothing_last() {
        let of = |name| of_file(name, false);
        let mut kinds = [
            Kind::File,
            of("a.zip"),
            of("a.jpg"),
            of("a.xyzzy"),
            Kind::Folder,
            of("a.txt"),
            of("a.mp3"),
        ];
        kinds.sort();
        let said = kinds.map(|kind| said(&kind.words()));
        assert_eq!(said.first().map(String::as_str), Some("Folder"));
        assert_eq!(said[5..], ["XYZZY file", "File"]);
        assert!(said.iter().position(|kind| kind == "Text document") < Some(3), "{said:?}");
    }

    #[test]
    fn a_link_is_what_it_leads_to() {
        let link = |to: &str, there| {
            let mut facts = facts(0, 0);
            facts.leads = Some(Leads { to: to.into(), there });
            item("a", What::Link).with_facts(facts)
        };
        assert_eq!(link("b", There::Is(What::Folder)).kind, Kind::LinkToFolder);
        assert_eq!(icon(&link("b", There::Is(What::Folder))), "folder");
        assert_eq!(link("b", There::Nothing).kind, Kind::BrokenLink);
        let picture = link("../sea.jpg", There::Is(What::File));
        assert_eq!(picture.kind, Kind::Link);
        assert_eq!(icon(&picture), of_file("sea.jpg", false).icon());
        assert_eq!(item("a", What::Special).kind, Kind::Special);
    }
}
