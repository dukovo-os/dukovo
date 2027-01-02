// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a text to read gets its pictures from: the app's own, or a folder
//! that the app names. A text cannot name a file outside of these, whoever
//! wrote it.

use std::path::PathBuf;
use std::rc::Rc;

use crate::Text;
use crate::controls::picture::{Picture, image};
use crate::file::FileRef;
use crate::image::ImageSource;
use crate::rich::{BlockKind, RichText, decoded};

/// The most pictures of a text that show: each is held while the text is.
const MOST: usize = 500;

/// Where the pictures of a [`rich_text`](crate::rich_text) are, whose
/// addresses are the paths of files.
///
/// An address that leads out of there (`../`, `/`), and one of the web, gives
/// no picture: its description stands in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Pictures(Place);

#[derive(Clone, Debug, PartialEq)]
enum Place {
    Assets(Rc<str>),
    Folder(Rc<PathBuf>),
}

impl Pictures {
    /// The pictures in the folder `folder` of the app's assets, or with an
    /// empty name in the assets themselves.
    #[must_use]
    pub fn in_assets(folder: &str) -> Pictures {
        Pictures(Place::Assets(folder.trim_matches('/').into()))
    }

    /// The pictures in a folder that the app may read, as the one a document
    /// is in. A link in the folder is followed, wherever it leads: whoever
    /// can put one there, as an archive can, chooses among the pictures that
    /// the app can read, which the person alone sees.
    #[must_use]
    pub fn in_folder(folder: impl Into<PathBuf>) -> Pictures {
        Pictures(Place::Folder(Rc::new(folder.into())))
    }

    /// The pictures of `text` that are there, each with its block.
    pub(super) fn of<C>(&self, text: &RichText) -> Vec<(usize, Picture<C>)> {
        let blocks = text.blocks().iter().enumerate();
        let pictures = blocks.filter_map(|(number, block)| {
            let BlockKind::Picture(picture) = block.kind() else { return None };
            let source = self.find(picture.address())?;
            Some((number, image(source, Text::data(picture.description()))))
        });
        pictures.take(MOST).collect()
    }

    /// The picture that has `address`.
    pub(super) fn find(&self, address: &str) -> Option<ImageSource> {
        let address = decoded(address);
        // `./a.png` is the same picture as `a.png`.
        let parts: Vec<&str> = address.split('/').filter(|part| *part != ".").collect();
        let is_outside = parts.is_empty() || parts.iter().any(|part| matches!(*part, "" | ".."));
        // A colon parts a scheme, and on some disks a stream, from the rest.
        if is_outside || address.contains(['\\', ':', '\0']) {
            return None;
        }
        let address = &*parts.join("/");
        Some(match &self.0 {
            Place::Assets(folder) if folder.is_empty() => ImageSource::asset(address),
            Place::Assets(folder) => ImageSource::asset(&format!("{folder}/{address}")),
            Place::Folder(folder) => ImageSource::file(&FileRef::at(folder.join(address))),
        })
    }
}
