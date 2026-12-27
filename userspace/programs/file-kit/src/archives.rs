// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing files into an archive and unpacking one: which kinds of files
//! can be unpacked, where what is in one goes, and what a new one is called.
//!
//! What a file holds is read by a program that can do nothing else, which
//! goes by the first bytes. A menu opens before anybody has read those, so
//! it goes by the kind.

use dukui::{Text, t};
use file_work::archive::{Format, Pack, Unpack};
use file_work::names::stem_and_ending;
use file_work::plan::{Act, Item as Planned};
use file_work::{join, split};

use crate::kinds::Kind;

/// The kinds that can be unpacked, as the system's list of kinds has them.
/// A document that is a ZIP file inside is none of them.
const KINDS: [&str; 35] = [
    "application/zip",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/vnd.ms-cab-compressed",
    "application/x-iso9660-image",
    "application/x-cpio",
    "application/x-archive",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-xz-compressed-tar",
    "application/x-zstd-compressed-tar",
    "application/x-lz4-compressed-tar",
    "application/x-lzma-compressed-tar",
    "application/gzip",
    "application/x-bzip2",
    "application/x-xz",
    "application/zstd",
    "application/x-lz4",
    "application/x-lzma",
    "application/java-archive",
    "application/vnd.debian.binary-package",
    "application/x-rpm",
    "application/x-source-rpm",
    "application/x-rust-crate",
    "application/x-ruby-gem",
    "application/x-wheel+zip",
    "application/x-python-egg",
    "application/x-nuget-package",
    "application/x-virtualbox-ova",
    "application/x-ipk",
    "application/vnd.comicbook+zip",
    "application/vnd.comicbook-rar",
    "application/x-cb7",
    "application/x-cbt",
];

/// Whether a file of the kind `kind` can be unpacked.
#[must_use]
pub fn unpacks(kind: Kind) -> bool {
    matches!(kind, Kind::Known(known) if KINDS.contains(&known.name()))
}

/// What docd is asked for to unpack the archives at `paths` into the folder
/// `into`, or each into the one that it is in. A folder is made there that is
/// called as the archive is, unless that holds a single thing, which goes
/// there by itself.
#[must_use]
pub fn unpacking(paths: &[String], into: Option<&str>) -> (Act, Vec<Planned>) {
    let planned = |path: &String| {
        let (folder, name) = split(path)?;
        let to = join(into.unwrap_or(folder), stem_and_ending(name).0);
        Some(Planned::going(path, to))
    };
    (Act::Unpack(Unpack::default()), paths.iter().filter_map(planned).collect())
}

/// What docd is asked for to pack the files at `paths` into the one archive
/// `to`, or beside one that has that name.
#[must_use]
pub fn packing(pack: Pack, paths: &[String], to: &str) -> (Act, Vec<Planned>) {
    let into = |path: &String| Planned { free: true, ..Planned::going(path, to) };
    (Act::Pack(pack), paths.iter().map(into).collect())
}

/// What an archive of `count` things is called, before its ending. The first
/// of them is called `first`.
#[must_use]
pub fn name_for(first: &str, is_folder: bool, count: usize) -> Text {
    let stem = if is_folder { first } else { stem_and_ending(first).0 };
    match count {
        0 | 1 => Text::data(stem),
        _ => t!("file-kit-archive-and-more", name = stem.to_owned()),
    }
}

/// `name` for an archive of the format `format`: with its ending in place of
/// another format's, or after what has none.
#[must_use]
pub fn named(name: &str, format: Format) -> String {
    let stem = match Format::of(name) {
        Some(other) => &name[..name.len() - other.ending().len()],
        None => name,
    };
    format!("{stem}{}", format.ending())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use file_work::archive::Format;

    use super::{KINDS, name_for, named, unpacking, unpacks};
    use crate::kinds::{self, Kind};
    use crate::list::What;
    use crate::opening::PREVIEW;
    use crate::scratch::said;

    fn kind(name: &str) -> Kind {
        kinds::of(name, What::File, None)
    }

    #[test]
    fn archives_can_be_unpacked_and_documents_cannot() {
        let archives = [
            "a.zip",
            "a.7z",
            "a.rar",
            "a.tar",
            "a.tar.gz",
            "a.tgz",
            "a.tar.zst",
            "a.tar.xz",
            "log.gz",
            "a.iso",
            "a.cab",
            "a.deb",
            "a.rpm",
            "a.cpio",
            "a.jar",
            "a.whl",
        ];
        for name in archives {
            assert!(unpacks(kind(name)), "{name}");
        }
        for name in ["a.odt", "a.docx", "a.epub", "a.png", "a.txt", "a.br", "a.lz", "a.arj"] {
            assert!(!unpacks(kind(name)), "{name}");
        }
        assert!(!unpacks(kinds::of("a.zip", What::Folder, None)));
    }

    #[test]
    fn every_kind_is_one_that_the_system_has() {
        for name in KINDS {
            assert!(file_types::system().by_type(name).is_some(), "{name}");
        }
    }

    #[test]
    fn the_system_s_preview_opens_each_that_apps_open() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let (all, _) = launchers::system_openers(&folder);
        let (_, opens) = all.iter().find(|(own, _)| own.launcher.id == PREVIEW).unwrap();
        let types = opens.iter().flat_map(|opens| &opens.types).map(|name| name.0.as_str());
        let types: Vec<&str> = types.filter(|name| !name.ends_with("/*")).collect();
        let has_apps = |name: &str| {
            let kind = file_types::system().by_type(name);
            kind.is_some_and(|kind| kind.has_apps() && kind.name() == name)
        };
        for name in &types {
            assert!(has_apps(name), "{name}");
        }
        let is_archive = |name: &&str| !name.starts_with("text/") && !name.starts_with("image/");
        let archives: Vec<_> = types.into_iter().filter(is_archive).collect();
        assert_eq!(archives, KINDS.into_iter().filter(|name| has_apps(name)).collect::<Vec<_>>());
    }

    #[test]
    fn an_archive_goes_into_a_folder_with_its_name() {
        let paths = ["/home/a/fonts.tar.gz", "/home/a/No ending"].map(String::from);
        let to = |into| {
            let (_, items) = unpacking(&paths, into);
            items.into_iter().filter_map(|item| item.to).collect::<Vec<_>>()
        };
        assert_eq!(to(Some("/home/a/new")), ["/home/a/new/fonts", "/home/a/new/No ending"]);
        assert_eq!(to(None), ["/home/a/fonts", "/home/a/No ending"]);
    }

    #[test]
    fn a_new_archive_is_called_as_what_goes_into_it() {
        assert_eq!(said(&name_for("notes.txt", false, 1)), "notes");
        assert_eq!(said(&name_for("Mr. Smith.d", true, 1)), "Mr. Smith.d");
        assert_eq!(said(&name_for("Taxes 2026", true, 3)), "Taxes 2026 and more");
        assert_eq!(named("Taxes", Format::Zip), "Taxes.zip");
        assert_eq!(named("Taxes.ZIP", Format::TarZst), "Taxes.tar.zst");
        assert_eq!(named("Taxes.tar.zst", Format::SevenZ), "Taxes.7z");
        assert_eq!(named("v1.2", Format::Zip), "v1.2.zip");
    }
}
