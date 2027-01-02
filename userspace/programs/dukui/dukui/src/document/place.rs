// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a file is, in the words of the list of recent documents and the
//! start page: "Documents", or "Code › site" for a folder in a folder.

use std::path::{Component, Path};

use crate::Text;
use crate::format::file_name;

/// The folders each home is made with, which have words of their own in the
/// person's language.
const IN_HOME: [&str; 8] = [
    "applications",
    "desktop",
    "development",
    "documents",
    "downloads",
    "music",
    "pictures",
    "videos",
];

fn message(name: &str) -> Text {
    Text::message(format!("dukui-place-{name}"))
}

/// The folder `folder`, as the person knows it: from their home, which nobody
/// needs to be told, or from the drive. Of one deep among others it says the
/// nearest two.
pub(super) fn words(folder: &Path) -> Text {
    let names: Vec<String> = folder
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = |at: usize| match (parts.as_slice(), at) {
        (["users", _, first, ..], 2) if IN_HOME.contains(first) => message(first),
        _ => Text::data(&file_name(parts[at])),
    };
    // `/users/dana` and `/volumes` say whose it is and that it is a drive,
    // and no more.
    let start = match parts.as_slice() {
        [] => return message("main-disk"),
        ["users", _, _, ..] => 2,
        ["users" | "volumes", _, ..] => 1,
        _ => 0,
    };
    let last = parts.len() - 1;
    if last > start {
        message("in").arg("outer", shown(last - 1)).arg("inner", shown(last))
    } else {
        shown(last)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::words;

    /// What keeps a name from turning the words around it.
    const MARKS: [char; 2] = ['\u{2068}', '\u{2069}'];

    #[test]
    fn a_folder_is_named_from_the_persons_home_and_the_nearest_are() {
        let of = |path: &str| words(Path::new(path)).in_english().replace(MARKS, "");
        assert_eq!(of("/users/dana/documents"), "Documents");
        assert_eq!(of("/users/dana/code/site"), "code \u{203a} site");
        assert_eq!(of("/users/dana/code/site/docs"), "site \u{203a} docs");
        assert_eq!(of("/users/dana/documents/taxes"), "Documents \u{203a} taxes");
        assert_eq!(of("/volumes/SANDISK"), "SANDISK");
        assert_eq!(of("/users/dana"), "dana");
        assert_eq!(of("/system/settings"), "system \u{203a} settings");
        assert_eq!(of("/"), "Main disk");
    }
}
