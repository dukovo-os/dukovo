// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures (section 22.5): decoded pixels and the color profile they
//! keep, and the `ImageSource` that `image(source, description)` and
//! [`decorative`] take. Of the sources only a picture the app holds is
//! here; a picture in the bundle, a file the person chose and a picture
//! on the web come with the decoders and the image cache.

pub use dukui_render::image::{Alpha, Image, ImageError, Profile};

use crate::controls::Picture;

/// Where a picture comes from.
#[derive(Clone, Debug)]
pub struct ImageSource(Image);

impl ImageSource {
    /// A picture the app holds, drawn at the size its element has.
    #[must_use]
    pub fn held(image: Image) -> ImageSource {
        ImageSource(image)
    }

    pub(crate) fn image(&self) -> &Image {
        &self.0
    }
}

impl From<Image> for ImageSource {
    fn from(image: Image) -> ImageSource {
        ImageSource::held(image)
    }
}

/// A picture that only decorates, which the screen reader skips. A
/// picture that carries meaning is `image(source, description)`: there is
/// no third way to make one.
#[must_use]
pub fn decorative(source: impl Into<ImageSource>) -> Picture {
    Picture::decorative(source.into())
}
