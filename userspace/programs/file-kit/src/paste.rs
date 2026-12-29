// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files that come into a folder from the clipboard or from a drag, whether
//! from this program or another one, and what else the clipboard may hold.

use dukui::clipboard::{ClipboardData, PasteError};
use dukui::drag::{DataKind, DropData, DropOperation};
use dukui::{Component, Cx, FileRef, Text, system, t};
use file_work::plan::{Act, Item as Planned};
use file_work::{join, split};

use crate::content::{Content, Draft};

/// The path of `file`, unless it has a name that is no text, which docd
/// cannot be told.
#[must_use]
pub fn path_of(file: &FileRef) -> Option<String> {
    // These programs see every file by its own path, so it is what leads to
    // it from the top. No names lead to the top itself, which alone is
    // called "/".
    if file.name() == "/" {
        return Some("/".into());
    }
    let below = FileRef::at("/").path_of(file)?;
    Some(format!("/{}", below.as_str()))
}

/// What the clipboard has of the files at `paths`, which are `cut` or
/// copied.
#[must_use]
pub fn on_clipboard(paths: &[String], cut: bool) -> ClipboardData {
    let files = ClipboardData::files(paths.iter().map(FileRef::at));
    // A field that takes no files takes their paths.
    let files = files.and(ClipboardData::text(paths.join("\n")));
    if cut { files.cut() } else { files }
}

/// That the clipboard has nothing to paste.
#[must_use]
pub fn nothing() -> Text {
    t!("file-kit-nothing-to-paste")
}

/// That what was pasted could not be written to the disk, and `why`.
#[must_use]
pub fn not_kept(why: Text) -> Text {
    t!("file-kit-paste-not-kept", why = why)
}

/// That the paths of `count` files were copied as text.
#[must_use]
pub fn path_copied(count: usize) -> Text {
    t!("file-kit-path-copied", count = count)
}

/// Files that were pasted, or dropped, into a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Paste {
    /// The folder's path.
    pub into: String,
    /// What becomes of them there.
    pub act: Act,
    /// Their paths.
    pub paths: Vec<String>,
    /// Whether they are on the clipboard as cut, which they leave once docd
    /// has taken the work ([`leave`]).
    pub cut: bool,
    /// Whether they were dragged here from a window of this program.
    pub own: bool,
}

/// What a paste into a folder brings.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    /// Files.
    Files(Paste),
    /// Text or a picture, for a file that has yet to be made.
    Content(Content),
    /// The same in a file, which is to be copied into the folder with the
    /// path `into`, with this name.
    Draft {
        /// The folder's path.
        into: String,
        /// The name.
        name: Text,
        /// The file.
        draft: Draft,
    },
    /// Nothing: the clipboard is empty by now.
    Nothing,
    /// Text or a picture that could not be written, and why.
    NotKept(Text),
}

/// What a folder can take of what the clipboard holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pasting {
    /// Nothing.
    #[default]
    Nothing,
    /// Text or a picture, which make a file.
    Content,
    /// Files.
    Files,
}

impl Pasting {
    /// What it holds now.
    #[must_use]
    pub fn now() -> Pasting {
        let clipboard = system::clipboard();
        if clipboard.has(DataKind::Files) {
            Pasting::Files
        } else if clipboard.has(DataKind::Image) || clipboard.has(DataKind::Text) {
            Pasting::Content
        } else {
            Pasting::Nothing
        }
    }
}

impl Paste {
    /// Asks the clipboard for its files, to come into the folder `into`:
    /// here or in another program they may have been cut. If it has a
    /// picture or text and no files, `make` gets that, unless it is
    /// `as_links` that they are to come.
    pub fn read<T: Component>(
        into: String,
        as_links: bool,
        cx: &mut Cx<T>,
        make: impl FnOnce(Came) -> T::Command + 'static,
    ) {
        let act = match system::clipboard().has(DataKind::Cut) {
            _ if as_links => Act::Link,
            true => Act::Move,
            false => Act::Copy,
        };
        let kinds = [DataKind::Files, DataKind::Image, DataKind::Text];
        let kinds = if as_links { &kinds[..1] } else { &kinds };
        cx.paste(kinds, move |read: Result<ClipboardData, PasteError>| {
            let came = read.ok().and_then(|data| {
                let Some(files) = data.as_files() else {
                    return Content::of(into, data).map(Came::Content);
                };
                let paths: Vec<String> = files.iter().filter_map(path_of).collect();
                let cut = act == Act::Move;
                (!paths.is_empty()).then_some(Came::Files(Paste {
                    into,
                    act,
                    paths,
                    cut,
                    own: false,
                }))
            });
            make(came.unwrap_or(Came::Nothing))
        });
    }

    /// The same once it is about to be done. Files that were cut can be
    /// moved once: what is on the clipboard by now decides.
    #[must_use]
    pub fn taken(self) -> Paste {
        if self.cut && !system::clipboard().has(DataKind::Cut) {
            return Paste { act: Act::Copy, cut: false, ..self };
        }
        self
    }

    /// The files of `data`, which were dropped on the folder `into`.
    #[must_use]
    pub fn dropped(into: String, data: &DropData) -> Paste {
        let act = match data.operation() {
            DropOperation::Copy => Act::Copy,
            DropOperation::Move => Act::Move,
            DropOperation::Link => Act::Link,
        };
        let own = data.kinds().contains(&DataKind::own::<Vec<String>>());
        Paste { into, act, paths: paths_of(data), cut: false, own }
    }

    /// The items of a plan. What comes back to the folder it is in gets a
    /// name of its own there, with nothing asked, and moving it there does
    /// nothing.
    #[must_use]
    pub fn items(&self) -> Vec<Planned> {
        let one = |path: &String| {
            let (above, name) = split(path)?;
            let stays = above == self.into;
            let free = stays || self.act == Act::Link;
            let item = Planned { free, ..Planned::going(path.clone(), join(&self.into, name)) };
            (!stays || self.act != Act::Move).then_some(item)
        };
        self.paths.iter().filter_map(one).collect()
    }
}

/// Takes files that were cut off the clipboard, now that docd moves them.
/// Until then they stay there: work that docd does not take can be asked for
/// again.
pub fn leave<T: Component>(cx: &mut Cx<T>) {
    // Something else may have been copied since.
    if system::clipboard().has(DataKind::Cut) {
        cx.copy(ClipboardData::text(""));
    }
}

/// The paths of the files of `data`, which were dropped.
#[must_use]
pub fn paths_of(data: &DropData) -> Vec<String> {
    data.files().unwrap_or_default().iter().filter_map(path_of).collect()
}

#[cfg(test)]
mod tests {
    use dukui::FileRef;
    use file_work::plan::Act;

    use super::{Paste, path_of};

    #[test]
    fn a_file_has_the_path_it_was_named_by() {
        for path in ["/a/b c", "/a", "/"] {
            assert_eq!(path_of(&FileRef::at(path)).as_deref(), Some(path));
        }
    }

    #[test]
    fn what_is_there_already_gets_a_name_of_its_own_and_is_not_moved() {
        let items = |act: Act| {
            let paths = vec!["/a/one".to_owned(), "/b/two".to_owned()];
            let paste = Paste { into: "/a".into(), act, paths, cut: false, own: false };
            let items = paste.items().into_iter();
            items.map(|item| (item.to.unwrap_or_default(), item.free)).collect::<Vec<_>>()
        };
        let both = |free| vec![("/a/one".to_owned(), true), ("/a/two".to_owned(), free)];
        assert_eq!(items(Act::Copy), both(false));
        assert_eq!(items(Act::Link), both(true));
        assert_eq!(items(Act::Move), [("/a/two".to_owned(), false)]);
    }
}
