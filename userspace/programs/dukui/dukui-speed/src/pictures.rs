// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list of photos from files, each shown small, as an app's list shows
//! them: DukUI reads and decodes each as its row comes near.

use std::path::Path;

use dukui::FileRef;
use dukui::image::ImageSource;
use dukui::prelude::*;

/// The size a photo is shown at, in logical pixels.
pub const SHOWN: (f64, f64) = (240.0, 180.0);

/// The window's size: the counter's.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The app, with the ID `id`, which lists the files of `folder` in the order
/// of their names.
///
/// # Errors
///
/// When the folder cannot be listed.
pub fn app(id: &str, folder: &Path) -> std::io::Result<App> {
    let mut paths = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(App::new(id).window(move || {
        Window::new(Pictures::of(paths.iter().map(FileRef::at).collect())).size(SIZE.0, SIZE.1)
    }))
}

/// The photos.
#[derive(Debug)]
pub struct Pictures {
    files: Vec<FileRef>,
    rows: Vec<usize>,
}

/// Nothing is done to the list but to scroll it.
#[derive(Commands)]
pub enum PicturesCommand {}

impl Pictures {
    fn of(files: Vec<FileRef>) -> Pictures {
        let rows = (0..files.len()).collect();
        Pictures { files, rows }
    }

    fn items(&self) -> &[usize] {
        &self.rows
    }

    // A list calls its row with the key by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn row(&self, row: &usize) -> Element<PicturesCommand> {
        image(ImageSource::file(&self.files[*row]), t!("pictures-photo", number = row + 1))
            .placeholder(text(t!("pictures-waiting")))
            .failed(|why| text(why.reason()))
            .into_element()
            .width(Length::Fixed(SHOWN.0))
            .height(Length::Fixed(SHOWN.1))
    }
}

impl Component for Pictures {
    type Command = PicturesCommand;

    fn view(&self) -> Element<PicturesCommand> {
        col![list(Self::items, Self::row).id("pictures")]
    }

    fn run(&mut self, command: PicturesCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dukui::testing::{Role, TestApp};

    use super::*;
    use crate::photos::{self, Format};

    /// What the rows of the app over `folder` say once it has settled: the
    /// text that stands where a picture does not show.
    fn said(folder: &Path) -> Vec<String> {
        let mut shown = TestApp::new(app(crate::PICTURES, folder).unwrap());
        shown.settle();
        shown.find(Role::List, "").items()
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("speed-{name}-{}", std::process::id()));
        photos::make(&folder, Format::Jpeg, 2, (48, 36)).unwrap();
        folder
    }

    #[test]
    fn two_small_pictures_are_both_shown() {
        let folder = folder("shown");
        assert_eq!(said(&folder), ["", ""]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_picture_that_cannot_be_read_says_why_in_its_row() {
        let folder = folder("damaged");
        // The second name is a link to the first file's bytes or a file of
        // its own, so it is replaced and not written into.
        std::fs::remove_file(folder.join("001.jpg")).unwrap();
        std::fs::write(folder.join("001.jpg"), "no picture").unwrap();
        let rows = said(&folder);
        assert_eq!(rows[0], "");
        assert!(!rows[1].is_empty() && rows[1] != "Waiting", "{rows:?}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
