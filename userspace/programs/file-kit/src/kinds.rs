// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What kind of thing a file is, in words and as an icon.
//!
//! A kind is told by the name's ending and by what the folder says the name
//! is, so a row has it at once and no file is opened for it. An ending that
//! is not in the table is said as it is: "RAW2 file".
//!
//! The table's order is the order of the column "Kind": folders, then what
//! holds text, documents, pictures, songs, videos, archives, programs and
//! the rest, so that like stands beside like in every language.

use dukui::{Text, t};

use crate::list::{Facts, Item, There, What};

/// The rights that let somebody run a file.
pub(crate) const RUNS: u32 = 0o111;

/// What a file is for, one step above its [`Kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Folders.
    Folder,
    /// What a text editor opens.
    Text,
    /// What an office program or a reader opens.
    Document,
    /// Pictures.
    Picture,
    /// Songs and sounds.
    Song,
    /// Videos.
    Video,
    /// What holds other files.
    Archive,
    /// Programs and what they are installed from.
    Program,
    /// Anything else.
    Other,
}

/// An ending the table has not, in capitals, as [`Kind::Ending`] holds it:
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

macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident, $class:ident, $id:tt, $icon:literal, [$($ending:literal),*];)*) => {
        /// The kind of a file or a folder. The order is that of the column
        /// "Kind".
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
            $($(#[$doc])* $kind,)*
            /// A file whose ending is not in the table.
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
                    $(Kind::$kind => t!($id),)*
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
                    Kind::Link | Kind::BrokenLink => "emblem-symbolic-link",
                    $(Kind::$kind => $icon,)*
                    Kind::Ending(_) | Kind::File => "application-octet-stream",
                    Kind::Special => "gear",
                }
            }

            /// What it is for.
            #[must_use]
            pub fn class(self) -> Class {
                match self {
                    Kind::Folder | Kind::LinkToFolder => Class::Folder,
                    $(Kind::$kind => Class::$class,)*
                    Kind::Link
                    | Kind::BrokenLink
                    | Kind::Ending(_)
                    | Kind::File
                    | Kind::Special => Class::Other,
                }
            }
        }

        /// Every kind that endings tell, with those.
        #[cfg(test)]
        const TABLE: &[(Kind, &[&str])] = &[$((Kind::$kind, &[$($ending),*])),*];

        /// The kind of an ending in lower case.
        fn of_ending(ending: &str) -> Option<Kind> {
            match ending {
                $($($ending => Some(Kind::$kind),)*)*
                _ => None,
            }
        }
    };
}

kinds! {
    /// Text document.
    Text, Text, "file-kit-kind-text", "text-x-generic", ["txt", "text"];
    /// Markdown document.
    Markdown, Text, "file-kit-kind-markdown", "text-markdown", ["md", "markdown"];
    /// Rich text document.
    RichText, Text, "file-kit-kind-rich-text", "text-rtf", ["rtf"];
    /// Log.
    Log, Text, "file-kit-kind-log", "text-x-log", ["log"];
    /// Settings file.
    Settings, Text, "file-kit-kind-settings", "text-x-config", ["ini", "conf", "cfg", "config"];
    /// TOML file.
    Toml, Text, "file-kit-kind-toml", "text-x-toml", ["toml"];
    /// YAML file.
    Yaml, Text, "file-kit-kind-yaml", "text-x-yaml", ["yaml", "yml"];
    /// JSON file.
    Json, Text, "file-kit-kind-json", "application-json", ["json", "jsonl"];
    /// XML file.
    Xml, Text, "file-kit-kind-xml", "text-xml", ["xml", "xsd", "xsl"];
    /// Web page.
    Html, Text, "file-kit-kind-html", "text-html", ["html", "htm", "xhtml"];
    /// Style sheet.
    Css, Text, "file-kit-kind-css", "text-css", ["css", "scss", "sass", "less"];
    /// Shell script.
    Script, Text, "file-kit-kind-script", "text-x-script", ["sh", "bash", "zsh", "fish", "nu"];
    /// Python script.
    Python, Text, "file-kit-kind-python", "text-x-python", ["py", "pyw", "pyi"];
    /// JavaScript file.
    JavaScript, Text, "file-kit-kind-java-script", "text-x-javascript", ["js", "mjs", "cjs", "jsx"];
    /// TypeScript file.
    TypeScript, Text, "file-kit-kind-type-script", "text-x-typescript", ["ts", "mts", "cts", "tsx"];
    /// C source.
    C, Text, "file-kit-kind-c", "text-x-csrc", ["c"];
    /// C header.
    Header, Text, "file-kit-kind-header", "text-x-chdr", ["h", "hh", "hpp", "hxx"];
    /// C++ source.
    Cpp, Text, "file-kit-kind-cpp", "text-x-c++src", ["cc", "cpp", "cxx", "c++"];
    /// Rust source.
    Rust, Text, "file-kit-kind-rust", "text-x-rust", ["rs"];
    /// Go source.
    Go, Text, "file-kit-kind-go", "text-x-go", ["go"];
    /// Java source.
    Java, Text, "file-kit-kind-java", "text-x-java", ["java"];
    /// Kotlin source.
    Kotlin, Text, "file-kit-kind-kotlin", "text-x-kotlin", ["kt", "kts"];
    /// Swift source.
    Swift, Text, "file-kit-kind-swift", "text-x-swift", ["swift"];
    /// Lua script.
    Lua, Text, "file-kit-kind-lua", "text-x-lua", ["lua"];
    /// PHP script.
    Php, Text, "file-kit-kind-php", "text-x-php", ["php"];
    /// Ruby script.
    Ruby, Text, "file-kit-kind-ruby", "text-x-ruby", ["rb"];
    /// SQL file.
    Sql, Text, "file-kit-kind-sql", "text-x-sql", ["sql"];
    /// Patch.
    Patch, Text, "file-kit-kind-patch", "text-x-patch", ["patch", "diff"];
    /// PDF document.
    Pdf, Document, "file-kit-kind-pdf", "application-pdf", ["pdf"];
    /// Document.
    Document, Document, "file-kit-kind-document", "x-office-document", ["odt", "ott", "fodt", "doc", "docx", "docm", "dotx"];
    /// Spreadsheet.
    Spreadsheet, Document, "file-kit-kind-spreadsheet", "x-office-spreadsheet", ["ods", "ots", "fods", "xls", "xlsx", "xlsm", "csv", "tsv"];
    /// Presentation.
    Presentation, Document, "file-kit-kind-presentation", "x-office-presentation", ["odp", "otp", "fodp", "ppt", "pptx", "pptm", "ppsx"];
    /// Book.
    Book, Document, "file-kit-kind-book", "application-epub-zip", ["epub", "mobi", "azw", "azw3", "fb2"];
    /// Email message.
    Mail, Document, "file-kit-kind-mail", "message-rfc822", ["eml", "mbox"];
    /// Calendar.
    Calendar, Document, "file-kit-kind-calendar", "text-calendar", ["ics"];
    /// Contact.
    Contact, Document, "file-kit-kind-contact", "text-vcard", ["vcf"];
    /// JPEG picture.
    Jpeg, Picture, "file-kit-kind-jpeg", "image-x-generic", ["jpg", "jpeg", "jpe", "jfif"];
    /// PNG picture.
    Png, Picture, "file-kit-kind-png", "image-x-generic", ["png", "apng"];
    /// GIF picture.
    Gif, Picture, "file-kit-kind-gif", "image-x-generic", ["gif"];
    /// WebP picture.
    Webp, Picture, "file-kit-kind-webp", "image-x-generic", ["webp"];
    /// AVIF picture.
    Avif, Picture, "file-kit-kind-avif", "image-x-generic", ["avif"];
    /// HEIC picture.
    Heic, Picture, "file-kit-kind-heic", "image-x-generic", ["heic", "heif"];
    /// JPEG XL picture.
    JpegXl, Picture, "file-kit-kind-jpeg-xl", "image-x-generic", ["jxl"];
    /// TIFF picture.
    Tiff, Picture, "file-kit-kind-tiff", "image-x-generic", ["tif", "tiff"];
    /// Bitmap picture.
    Bitmap, Picture, "file-kit-kind-bitmap", "image-x-generic", ["bmp", "dib", "qoi", "ppm", "pgm", "pbm"];
    /// Icon.
    Icon, Picture, "file-kit-kind-icon", "image-x-generic", ["ico", "cur", "icns"];
    /// SVG drawing.
    Svg, Picture, "file-kit-kind-svg", "image-svg-xml", ["svg", "svgz"];
    /// Raw picture.
    RawPicture, Picture, "file-kit-kind-raw-picture", "image-raw", ["raw", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2", "pef", "srw"];
    /// Picture with layers.
    Layered, Picture, "file-kit-kind-layered", "image-x-generic", ["xcf", "psd", "kra", "ora"];
    /// MP3 song.
    Mp3, Song, "file-kit-kind-mp3", "audio-x-generic", ["mp3"];
    /// FLAC song.
    Flac, Song, "file-kit-kind-flac", "audio-x-generic", ["flac"];
    /// Ogg song.
    Ogg, Song, "file-kit-kind-ogg", "audio-x-generic", ["ogg", "oga", "opus"];
    /// AAC song.
    Aac, Song, "file-kit-kind-aac", "audio-x-generic", ["m4a", "aac", "m4b"];
    /// WAV sound.
    Wave, Song, "file-kit-kind-wave", "audio-x-generic", ["wav", "aif", "aiff"];
    /// MIDI song.
    Midi, Song, "file-kit-kind-midi", "audio-x-generic", ["mid", "midi"];
    /// Playlist.
    Playlist, Song, "file-kit-kind-playlist", "audio-playlist", ["m3u", "m3u8", "pls", "xspf"];
    /// MP4 video.
    Mp4, Video, "file-kit-kind-mp4", "video-x-generic", ["mp4", "m4v"];
    /// Matroska video.
    Matroska, Video, "file-kit-kind-matroska", "video-x-generic", ["mkv"];
    /// WebM video.
    Webm, Video, "file-kit-kind-webm", "video-x-generic", ["webm"];
    /// QuickTime video.
    QuickTime, Video, "file-kit-kind-quick-time", "video-x-generic", ["mov", "qt"];
    /// Video.
    Video, Video, "file-kit-kind-video", "video-x-generic", ["avi", "mpg", "mpeg", "wmv", "ogv", "flv", "3gp", "m2ts"];
    /// ZIP archive.
    Zip, Archive, "file-kit-kind-zip", "application-zip", ["zip"];
    /// TAR archive.
    Tar, Archive, "file-kit-kind-tar", "package-x-generic", ["tar", "tgz", "tbz2", "txz", "tzst"];
    /// 7-Zip archive.
    SevenZip, Archive, "file-kit-kind-seven-zip", "package-x-generic", ["7z"];
    /// RAR archive.
    Rar, Archive, "file-kit-kind-rar", "package-x-generic", ["rar"];
    /// Compressed file.
    Compressed, Archive, "file-kit-kind-compressed", "package-x-generic", ["gz", "xz", "zst", "bz2", "lz4", "lzma", "br"];
    /// Disk image.
    DiskImage, Archive, "file-kit-kind-disk-image", "application-x-cd-image", ["iso", "img"];
    /// Virtual disk.
    VirtualDisk, Archive, "file-kit-kind-virtual-disk", "application-x-cd-image", ["qcow2", "vdi", "vmdk", "vhd", "vhdx"];
    /// Program.
    Program, Program, "file-kit-kind-program", "application-x-executable", [];
    /// Dukovo app.
    Bundle, Program, "file-kit-kind-bundle", "package-x-bundle", ["dkv"];
    /// Shared library.
    Library, Program, "file-kit-kind-library", "application-x-sharedlib", ["so"];
    /// WebAssembly module.
    Wasm, Program, "file-kit-kind-wasm", "application-wasm", ["wasm"];
    /// Windows program.
    WindowsProgram, Program, "file-kit-kind-windows-program", "application-x-executable", ["exe", "msi", "com", "scr", "bat", "cmd"];
    /// Linux program.
    LinuxProgram, Program, "file-kit-kind-linux-program", "application-x-executable", ["appimage"];
    /// Linux package.
    LinuxPackage, Program, "file-kit-kind-linux-package", "package-x-generic", ["deb", "rpm", "flatpak", "snap"];
    /// Java program.
    JavaProgram, Program, "file-kit-kind-java-program", "package-x-generic", ["jar"];
    /// Font.
    Font, Other, "file-kit-kind-font", "font-x-generic", ["ttf", "otf", "ttc", "otc", "woff", "woff2"];
    /// Database.
    Database, Other, "file-kit-kind-database", "application-x-sqlite3", ["sqlite", "sqlite3", "db", "db3"];
    /// Certificate.
    Certificate, Other, "file-kit-kind-certificate", "application-certificate", ["pem", "crt", "cer", "der", "p7b"];
    /// Key or signature.
    Key, Other, "file-kit-kind-key", "application-pgp-keys", ["asc", "gpg", "pgp", "sig", "key", "pub", "p12", "pfx"];
    /// Torrent.
    Torrent, Other, "file-kit-kind-torrent", "application-x-bittorrent", ["torrent"];
}

/// Names without an ending, or whose ending says nothing, that everybody
/// who meets them knows as text.
const TEXTS: [&str; 6] = ["README", "LICENSE", "COPYING", "CHANGELOG", "AUTHORS", "TODO"];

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
    let bare = name.strip_prefix('.').unwrap_or(name);
    let ending = bare.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, end)| end);
    let Some(ending) = ending else {
        return match bare {
            _ if TEXTS.contains(&bare) => Kind::Text,
            "Makefile" | "Dockerfile" => Kind::Settings,
            _ if runs => Kind::Program,
            _ => Kind::File,
        };
    };
    // A library's name goes on with its version: `libz.so.1.3`.
    if bare.contains(".so.") && bare.starts_with("lib") {
        return Kind::Library;
    }
    let lower = ending.to_ascii_lowercase();
    match of_ending(&lower) {
        Some(Kind::Compressed) if is_tar(bare) => Kind::Tar,
        Some(kind) => kind,
        // `backup.2026` that can be run is a program, whatever its dot.
        None if runs => Kind::Program,
        None => Ending::new(ending).map_or(Kind::File, Kind::Ending),
    }
}

/// Whether the ending of `name` tells a kind.
pub(crate) fn is_told_by(name: &str) -> bool {
    let (_, ending) = file_work::names::stem_and_ending(name);
    let last = ending.rsplit('.').next().unwrap_or_default();
    of_ending(&last.to_ascii_lowercase()).is_some()
}

/// Whether a compressed file holds an archive: `site.tar.gz`.
fn is_tar(name: &str) -> bool {
    let mut parts = name.rsplit('.').skip(1);
    parts.next().is_some_and(|part| part.eq_ignore_ascii_case("tar")) && parts.next().is_some()
}

impl Kind {
    /// Whether files of this kind are run by themselves, given the right:
    /// programs and scripts.
    pub(crate) fn is_run(self) -> bool {
        matches!(
            self,
            Kind::Program
                | Kind::LinuxProgram
                | Kind::Script
                | Kind::Python
                | Kind::Ruby
                | Kind::Lua
                | Kind::Php
        )
    }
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
    use std::collections::HashMap;

    use super::*;
    use crate::list::Leads;
    use crate::scratch::{facts, item, said};

    const PICTURES: &str = include_str!("../../dukui/dukui-render/icons/index.toml");

    #[test]
    fn every_kind_has_words_of_its_own_and_a_picture_of_the_set() {
        let mut words = HashMap::new();
        for (kind, endings) in TABLE {
            let icon = kind.icon();
            assert!(PICTURES.contains(&format!("\nname = \"{icon}\"\n")), "{kind:?}: {icon}");
            let other = words.insert(said(&kind.words()), *kind);
            assert!(other.is_none(), "{kind:?} is called as {other:?} is");
            for ending in *endings {
                assert_eq!(of_ending(ending), Some(*kind), "{ending} is there twice");
            }
        }
    }

    #[test]
    fn a_name_tells_the_kind_and_the_right_to_run_helps_where_it_does_not() {
        let file = |name: &str, runs| of_file(name, runs);
        assert_eq!(file("a.JPG", false), file("b.jpeg", false));
        assert_eq!(file("site.tar.gz", false), Kind::Tar);
        assert_ne!(file("log.gz", false), Kind::Tar);
        assert_ne!(file("tar.gz", false), Kind::Tar, "its name is tar");
        assert_eq!(file("libz.so.1.3", false), Kind::Library);
        assert_eq!(file("README", false), Kind::Text);
        assert_eq!(file("tool", true), Kind::Program);
        assert_eq!(file("tool", false), Kind::File);
        assert_eq!(file("tool.2026", true), Kind::Program);
        assert_ne!(file("picture.png", true), Kind::Program, "as on every stick");
        assert_eq!(file(".profile", false), Kind::File);
        assert_eq!(said(&file("a.xyz", false).words()), "XYZ file");
        assert_eq!(file("a.much too long an ending", false), Kind::File);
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
