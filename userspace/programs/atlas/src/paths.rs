// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The paths of the files that DukUI hands over, from the clipboard, a drop
//! or a window that asks for a folder.

use dukui::FileRef;

/// The path of `file`, unless it has a name that is no text, which docd
/// cannot be told.
#[must_use]
pub fn of(file: &FileRef) -> Option<String> {
    // Atlas sees every file by its own path, so it is what leads to it from
    // the top.
    let below = FileRef::at("/").path_of(file)?;
    Some(format!("/{}", below.as_str()))
}

#[cfg(test)]
mod tests {
    use dukui::FileRef;

    #[test]
    fn a_file_has_the_path_it_was_named_by() {
        assert_eq!(super::of(&FileRef::at("/a/b c")).as_deref(), Some("/a/b c"));
    }
}
