// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file is for, as its name's ending says it.

use serde::{Deserialize, Serialize};

/// What a file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    /// A folder.
    Folder,
    /// What a text editor opens.
    Text,
    /// What an office program or a reader opens.
    Document,
    /// A picture.
    Picture,
    /// A song or another sound.
    Song,
    /// A video.
    Video,
    /// What holds other files.
    Archive,
    /// A program, or what one is installed from.
    Program,
    /// Anything else.
    Other,
}

/// The endings of each class but folders and the rest.
const ENDINGS: [(Class, &[&str]); 7] = [
    (
        Class::Text,
        &[
            "adoc",
            "bash",
            "bat",
            "bib",
            "c",
            "cc",
            "cfg",
            "cmake",
            "conf",
            "cpp",
            "cs",
            "css",
            "csv",
            "cxx",
            "dart",
            "diff",
            "ex",
            "exs",
            "fish",
            "go",
            "gradle",
            "h",
            "hh",
            "hpp",
            "hs",
            "html",
            "ini",
            "java",
            "js",
            "json",
            "jsonl",
            "jsx",
            "kt",
            "less",
            "lock",
            "log",
            "lua",
            "m",
            "markdown",
            "md",
            "mjs",
            "nix",
            "patch",
            "php",
            "pl",
            "po",
            "properties",
            "ps1",
            "py",
            "r",
            "rb",
            "rs",
            "rst",
            "scala",
            "scd",
            "scss",
            "sh",
            "sql",
            "srt",
            "svelte",
            "swift",
            "tex",
            "toml",
            "ts",
            "tsv",
            "tsx",
            "txt",
            "vcf",
            "vtt",
            "vue",
            "xml",
            "yaml",
            "yml",
            "zig",
            "zsh",
        ],
    ),
    (
        Class::Document,
        &[
            "djvu", "doc", "docm", "docx", "dot", "dotx", "epub", "fodp", "fods", "fodt", "ics",
            "key", "mobi", "numbers", "odg", "odp", "ods", "odt", "otp", "ots", "ott", "pages",
            "pdf", "pot", "potx", "pps", "ppsx", "ppt", "pptx", "ps", "rtf", "xls", "xlsm", "xlsx",
            "xps",
        ],
    ),
    (
        Class::Picture,
        &[
            "ai", "arw", "avif", "bmp", "cr2", "cr3", "dng", "eps", "gif", "heic", "heif", "ico",
            "jpe", "jpeg", "jpg", "jxl", "kra", "nef", "orf", "pbm", "pgm", "png", "ppm", "psd",
            "qoi", "raf", "rw2", "svg", "svgz", "tga", "tif", "tiff", "webp", "xcf",
        ],
    ),
    (
        Class::Song,
        &[
            "aac", "aif", "aiff", "ape", "flac", "m3u", "m3u8", "m4a", "m4b", "mid", "midi", "mka",
            "mp3", "oga", "ogg", "opus", "pls", "wav", "weba", "wma",
        ],
    ),
    (
        Class::Video,
        &[
            "3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "ogv",
            "vob", "webm", "wmv",
        ],
    ),
    (
        Class::Archive,
        &[
            "7z", "bz2", "cab", "cbr", "cbz", "gz", "img", "iso", "lz", "lz4", "lzma", "rar",
            "tar", "tbz", "tbz2", "tgz", "txz", "tzst", "xz", "zip", "zst",
        ],
    ),
    (Class::Program, &["apk", "appimage", "deb", "dkv", "dmg", "exe", "jar", "msi", "rpm", "run"]),
];

impl Class {
    /// Every class, with its word in a question: `kind:picture`.
    pub const WORDS: [(Class, &str); 9] = [
        (Class::Folder, "folder"),
        (Class::Text, "text"),
        (Class::Document, "document"),
        (Class::Picture, "picture"),
        (Class::Song, "song"),
        (Class::Video, "video"),
        (Class::Archive, "archive"),
        (Class::Program, "program"),
        (Class::Other, "other"),
    ];

    /// The class of the file with this name.
    #[must_use]
    pub fn of(name: &str) -> Class {
        let Some(ending) = ending(name) else { return Class::Other };
        let ending = ending.to_ascii_lowercase();
        let has = |endings: &[&str]| endings.binary_search(&ending.as_str()).is_ok();
        ENDINGS.iter().find(|(_, endings)| has(endings)).map_or(Class::Other, |(class, _)| *class)
    }

    /// Its word in a question.
    #[must_use]
    pub fn word(self) -> &'static str {
        Class::WORDS[self as usize].1
    }

    /// The class that `word` names, which may be in the plural, or the word
    /// other programs have for it.
    #[must_use]
    pub fn read(word: &str) -> Option<Class> {
        let one = word.strip_suffix('s').unwrap_or(word);
        if let Some((class, _)) = Class::WORDS.iter().find(|(_, name)| *name == one) {
            return Some(*class);
        }
        Some(match one {
            "directory" | "directorie" => Class::Folder,
            "doc" | "paper" => Class::Document,
            "photo" | "image" | "pic" => Class::Picture,
            "music" | "audio" | "sound" => Class::Song,
            "film" | "movie" => Class::Video,
            "app" => Class::Program,
            _ => return None,
        })
    }
}

/// The ending of a name, without its full stop. A name that only begins
/// with one has none.
#[must_use]
pub fn ending(name: &str) -> Option<&str> {
    let (stem, ending) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ending.is_empty()).then_some(ending)
}

#[cfg(test)]
mod tests {
    use super::{Class, ENDINGS, ending};

    #[test]
    fn each_ending_is_in_one_class_and_in_order() {
        let mut all: Vec<&str> = Vec::new();
        for (class, endings) in ENDINGS {
            assert!(endings.is_sorted(), "{class:?}");
            all.extend(endings);
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn a_name_tells_what_a_file_is_for() {
        for (name, class) in [
            ("Tax 2026.ods", Class::Document),
            ("PHOTO.JPG", Class::Picture),
            ("notes", Class::Other),
            (".jpg", Class::Other),
            ("src.tar.gz", Class::Archive),
            ("main.rs", Class::Text),
            ("what.xyz", Class::Other),
        ] {
            assert_eq!(Class::of(name), class, "{name}");
        }
        assert_eq!(ending("a.b.c"), Some("c"));
        assert_eq!(ending("a."), None);
    }

    #[test]
    fn a_class_is_read_by_its_words() {
        for (class, word) in Class::WORDS {
            assert_eq!(class.word(), word);
            assert_eq!(Class::read(word), Some(class));
            assert_eq!(Class::read(&format!("{word}s")), Some(class));
        }
        assert_eq!(Class::read("photos"), Some(Class::Picture));
        assert_eq!(Class::read("music"), Some(Class::Song));
        assert_eq!(Class::read("pdf"), None);
    }
}
