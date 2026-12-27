// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text or a picture of the clipboard that is pasted into a folder, where a
//! file is made of it.
//!
//! docd makes files, so that each can be undone, and it makes them of others:
//! what was pasted waits in a file of its own among the temporary ones,
//! which goes once docd is done with it.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dukui::clipboard::ClipboardData;
use dukui::drag::DataKind;
use dukui::{Component, Cx, Text, t};

use crate::paste::Came;

/// What was pasted into a folder that is no file.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    into: String,
    data: ClipboardData,
}

/// A file that holds what was pasted, for as long as anybody holds this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft(Arc<Waiting>);

/// The path of a file that goes with it.
#[derive(Debug, PartialEq, Eq)]
struct Waiting(PathBuf);

impl Drop for Waiting {
    fn drop(&mut self) {
        // Should it stay after all, it goes with the other temporary files.
        let _ = fs::remove_file(&self.0);
    }
}

impl Content {
    /// The text or the picture in `data`, to come into the folder `into`:
    /// none if there is nothing in it.
    #[must_use]
    pub fn of(into: String, data: ClipboardData) -> Option<Content> {
        let content = Content { into, data };
        (!content.bytes().is_empty()).then_some(content)
    }

    fn bytes(&self) -> &[u8] {
        let picture = self.data.as_image();
        picture.or_else(|| self.data.as_text().map(str::as_bytes)).unwrap_or_default()
    }

    /// What the file is called.
    fn name(&self) -> Text {
        if self.data.has(DataKind::Image) {
            t!("file-kit-name-pasted-picture")
        } else {
            t!("file-kit-name-pasted-text")
        }
    }

    /// Writes it to a file that waits for docd, and tells `make` of it.
    pub fn draft<T: Component>(
        self,
        cx: &mut Cx<T>,
        make: impl FnOnce(Came) -> T::Command + 'static,
    ) {
        cx.spawn_blocking(move || self.drafted(&std::env::temp_dir()), make);
    }

    fn drafted(self, folder: &Path) -> Came {
        match written(folder, self.bytes()) {
            Ok(draft) => Came::Draft { name: self.name(), into: self.into, draft },
            Err(why) => Came::NotKept(why.to_string().into()),
        }
    }
}

impl Draft {
    /// Its path.
    #[must_use]
    pub fn path(&self) -> String {
        self.0.0.to_string_lossy().into_owned()
    }
}

/// `bytes` in a new file in `folder`, which only the person can read.
fn written(folder: &Path, bytes: &[u8]) -> io::Result<Draft> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("pasted-{}-{next}", std::process::id()));
    // A name that is taken is somebody else's, who may wait for this.
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    let draft = Draft(Arc::new(Waiting(path)));
    file.write_all(bytes)?;
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, said};

    fn drafted(scratch: &Scratch, data: ClipboardData) -> (String, Draft) {
        let content = Content::of("/users/dana".into(), data).expect("there is something");
        match content.drafted(Path::new(&scratch.path(""))) {
            Came::Draft { into, draft, name } => {
                assert_eq!(into, "/users/dana");
                (said(&name), draft)
            }
            other => panic!("it is kept: {other:?}"),
        }
    }

    #[test]
    fn text_and_a_picture_wait_in_files_that_go_with_the_last_holder() {
        let scratch = Scratch::new();
        let (name, text) = drafted(&scratch, ClipboardData::text("Buy milk"));
        assert_eq!(name, "Pasted text.txt");
        assert_eq!(fs::read(text.path()).unwrap(), b"Buy milk");
        let (name, picture) = drafted(&scratch, ClipboardData::image(vec![1, 2, 3]));
        assert_eq!(name, "Pasted picture.png");
        assert_eq!(fs::read(picture.path()).unwrap(), [1, 2, 3]);
        let (path, other) = (text.path(), text.clone());
        drop(text);
        assert!(fs::exists(&path).unwrap());
        drop(other);
        assert!(!fs::exists(&path).unwrap());
    }

    #[test]
    fn nothing_makes_no_file_and_a_full_disk_is_told() {
        assert_eq!(Content::of("/a".into(), ClipboardData::text("")), None);
        let scratch = Scratch::new();
        let content = Content::of("/a".into(), ClipboardData::text("a")).unwrap();
        let nowhere = scratch.path("nowhere");
        assert!(matches!(content.drafted(Path::new(&nowhere)), Came::NotKept(_)));
    }
}
