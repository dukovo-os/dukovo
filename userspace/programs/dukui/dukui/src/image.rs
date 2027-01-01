// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures (section 22.5): decoded pixels and the color profile they
//! keep, the `ImageSource` that `image(source, description)` and
//! [`decorative`] take, and the app's decoding and cache of pictures.
//!
//! A source the app holds is drawn as it is. Every other source is read
//! and decoded on the CPU pool at the size it is shown, kept in the app's
//! one cache, and its waiting widgets laid out again once it arrives. A
//! file is read through its [`FileRef`] (`file.rs`) by the loading seam
//! here; a picture from the web is fetched by `image/web.rs`.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

pub use dukui_render::image::{Alpha, Image, ImageError, ImageKind, PixelFormat, Profile};
pub(crate) use dukui_render::image::{Frame, Frames, Header, Limits, Plays, probe};

use crate::controls::Picture;
use crate::{FileErrorKind, FileRef, Reason, Text};

mod animation;
pub(crate) mod pictures;
mod web;

pub(crate) use animation::{Animation, Play};
pub(crate) use pictures::{DEFAULT_BUDGET, Failure, Lookup, Nearness, Pictures, Shown};
pub(crate) use web::WebFailure;

/// Says where a picture comes from. Two sources are equal when they name the
/// same picture: the same held pixels, or the same name.
#[derive(Clone, Debug)]
pub struct ImageSource(Source);

#[derive(Clone, Debug)]
pub(crate) enum Source {
    /// Pixels the app holds.
    Held(Image),
    /// A picture in the app bundle's `images` folder, by its name.
    Asset(Arc<str>),
    /// A picture another part of DukUI reads, such as a file the person
    /// chose.
    Loaded(Rc<dyn Load>),
    /// A picture that DukUI draws itself, at the size it is shown.
    Drawn(Rc<dyn Draw>),
    /// A picture at an address on the web.
    Web(Arc<str>),
}

/// The loading seam: how DukUI reads a source that is neither held nor
/// in the bundle.
pub(crate) trait Load: fmt::Debug {
    /// What the source names, which equal sources share.
    fn key(&self) -> &str;

    /// What the person knows the picture as.
    fn name(&self) -> String;

    /// Reads the picture's file, on a pool thread.
    fn reader(&self) -> Box<dyn FnOnce() -> Result<Vec<u8>, Failure> + Send>;
}

/// Draws the picture on a pool thread, as near as its shape allows to the
/// width and the height in pixels it is given.
pub(crate) type Drawer = Box<dyn FnOnce(u16, u16) -> Image + Send>;

/// The drawing seam: a picture made when it is looked at, such as a page
/// before it is printed. It is asked for, kept and dropped as one that is
/// read from a file.
pub(crate) trait Draw: fmt::Debug {
    /// What the source names, which equal sources share.
    fn key(&self) -> &str;

    /// The largest it is drawn, in pixels, which gives its shape.
    fn size(&self) -> (u16, u16);

    /// Draws the picture.
    fn drawer(&self) -> Drawer;
}

impl ImageSource {
    /// A picture that `picture` draws.
    pub(crate) fn drawn(picture: impl Draw + 'static) -> ImageSource {
        ImageSource(Source::Drawn(Rc::new(picture)))
    }

    /// A picture the app holds, drawn at the size its element has.
    #[must_use]
    pub fn held(image: Image) -> ImageSource {
        ImageSource(Source::Held(image))
    }

    /// The picture `name` in the app bundle's `images` folder: a file name,
    /// or a name without its extension, which finds the file with the
    /// first of SVG, PNG, WebP, JPEG and GIF's extensions.
    #[must_use]
    pub fn asset(name: &str) -> ImageSource {
        ImageSource(Source::Asset(name.into()))
    }

    /// The picture in `file`, decoded at the size it is shown. Two sources
    /// of one file are equal until a call of its `FileRef` writes it or
    /// finds it changed, as `metadata` and a new listing of its folder do:
    /// a view that makes its source again then shows the new picture.
    /// Making one reads nothing.
    #[must_use]
    pub fn file(file: &FileRef) -> ImageSource {
        ImageSource(Source::Loaded(Rc::new(FilePicture::new(file.clone()))))
    }

    /// The picture at `address`, which DukUI fetches and keeps: an `https`
    /// address of a PNG, JPEG, GIF or WebP file of 8 MiB at most, on the
    /// internet. Making one reaches nothing; it is fetched when a view
    /// shows it, once, and kept in the app's cache of pictures. A picture
    /// that moves shows its first frame.
    ///
    /// The app's manifest asks for `network.outbound`. Without it, for any
    /// other address, and for one that leads to this computer or its
    /// network, the picture's place says that it cannot be shown, and the
    /// log says why. Nothing that names the person or the computer is sent,
    /// but the server learns that the picture was looked at.
    ///
    /// ```
    /// use dukui::prelude::*;
    ///
    /// let avatar = ImageSource::url("https://example.org/ada.png");
    /// let picture: dukui::Picture<()> = image(avatar, Text::verbatim("Ada"));
    /// # let _ = picture;
    /// ```
    #[must_use]
    pub fn url(address: &str) -> ImageSource {
        ImageSource(Source::Web(address.into()))
    }

    pub(crate) fn source(&self) -> &Source {
        &self.0
    }

    /// The pixels of a held picture.
    pub(crate) fn held_image(&self) -> Option<&Image> {
        match &self.0 {
            Source::Held(image) => Some(image),
            Source::Asset(_) | Source::Loaded(_) | Source::Drawn(_) | Source::Web(_) => None,
        }
    }
}

/// A picture in a file the app was given or made.
#[derive(Debug)]
struct FilePicture {
    file: FileRef,
    key: String,
}

impl FilePicture {
    fn new(file: FileRef) -> FilePicture {
        let key = file.content_key();
        FilePicture { file, key }
    }
}

impl Load for FilePicture {
    fn key(&self) -> &str {
        &self.key
    }

    fn name(&self) -> String {
        self.file.name()
    }

    fn reader(&self) -> Box<dyn FnOnce() -> Result<Vec<u8>, Failure> + Send> {
        let file = self.file.clone();
        Box::new(move || {
            let most = u64::try_from(Limits::FILE_BYTES).unwrap_or(u64::MAX);
            file.read_at_most(most).map_err(|error| match error.kind() {
                FileErrorKind::NotFound => Failure::Missing,
                FileErrorKind::TooLarge => Failure::Image(ImageError::TooLarge),
                _ => Failure::Unreadable,
            })
        })
    }
}

impl PartialEq for ImageSource {
    fn eq(&self, other: &ImageSource) -> bool {
        match (&self.0, &other.0) {
            (Source::Held(a), Source::Held(b)) => a.is_clone_of(b),
            (Source::Asset(a), Source::Asset(b)) => a == b,
            (Source::Loaded(a), Source::Loaded(b)) => a.key() == b.key(),
            (Source::Drawn(a), Source::Drawn(b)) => a.key() == b.key(),
            (Source::Web(a), Source::Web(b)) => a == b,
            _ => false,
        }
    }
}

impl From<Image> for ImageSource {
    fn from(image: Image) -> ImageSource {
        ImageSource::held(image)
    }
}

/// Shows a picture that only decorates, which the screen reader skips. A
/// picture that carries meaning is `image(source, description)`: there is
/// no third way to make one.
#[must_use]
#[track_caller]
pub fn decorative<C>(source: impl Into<ImageSource>) -> Picture<C> {
    Picture::decorative(source.into())
}

impl Reason for ImageError {
    fn reason(&self) -> Text {
        Text::message(match self {
            ImageError::Empty | ImageError::Length { .. } => "dukui-image-invalid",
            ImageError::Unknown => "dukui-image-unknown",
            ImageError::ExtraCodecs => "dukui-image-extra-codecs",
            ImageError::Damaged => "dukui-image-damaged",
            ImageError::TooLarge => "dukui-image-too-large",
            // A kind added later reads as a damaged file until it has words.
            _ => "dukui-image-damaged",
        })
    }
}

/// Says why a picture is not shown, which `.failed(..)` gets and
/// [`retry_button`] loads again.
#[derive(Clone, Debug)]
pub struct ImageFailure {
    source: ImageSource,
    failure: Failure,
}

impl ImageFailure {
    pub(crate) fn new(source: ImageSource, failure: Failure) -> ImageFailure {
        ImageFailure { source, failure }
    }

    /// The picture that failed.
    #[must_use]
    pub fn source(&self) -> &ImageSource {
        &self.source
    }

    /// What is wrong with the file, where it was read and does not
    /// decode; `None` where there is no file or it could not be read.
    #[must_use]
    pub fn error(&self) -> Option<ImageError> {
        match self.failure {
            Failure::Image(error) => Some(error),
            Failure::Missing | Failure::Unreadable | Failure::Web(_) => None,
        }
    }
}

impl Reason for ImageFailure {
    fn reason(&self) -> Text {
        match self.failure {
            Failure::Missing => Text::message("dukui-image-missing"),
            Failure::Unreadable => Text::message("dukui-image-unreadable"),
            Failure::Image(error) => error.reason(),
            Failure::Web(why) => Text::message(match why {
                WebFailure::Address => "dukui-image-address",
                WebFailure::Local => "dukui-image-local",
                WebFailure::Permission => "dukui-image-permission",
                WebFailure::Unreachable => "dukui-image-unreachable",
            }),
        }
    }
}

/// Shows a button that loads the picture of `failure` again, for the element
/// `.failed(..)` gives; the reason is its tooltip.
#[track_caller]
pub fn retry_button<C>(failure: &ImageFailure) -> crate::Element<C> {
    crate::controls::retry_button(failure)
}
