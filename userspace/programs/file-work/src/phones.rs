// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person's programs ask the server of `/phones` (phone-files(8)) by
//! its [`socket`](crate::served::Folder::socket), for what no file
//! operation says: whether a phone has to be unlocked, and which of its
//! files are pictures.
//!
//! Each line is one [`Ask`] or one [`Say`]. A connection's questions are
//! answered one after the other, each by the lines its description names.

use serde::{Deserialize, Serialize};

use crate::said::Why;

/// What is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// The phones there are, now and after every change, each time all of
    /// them: [`Say::Phones`], until the connection ends.
    Phones,
    /// The pictures and videos on the phone at this path, as they are
    /// found: any number of [`Say::Photos`], then [`Say::Done`] or
    /// [`Say::AllBut`].
    Photos(String),
    /// The phone's own small picture of the photo at this path:
    /// [`Say::Small`].
    Small(String),
    /// Letting go of the phone at this path, so that it can be unplugged:
    /// [`Say::Done`]. Until it is plugged in again it is not there.
    Disconnect(String),
}

/// What is answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Say {
    /// The phones there are.
    Phones(Vec<Phone>),
    /// Some of a phone's photos.
    Photos(Vec<Photo>),
    /// A small picture of so many bytes, in a file whose descriptor comes
    /// with this line. It is as the phone gave it, so it is only to be read
    /// by a program that can do no harm.
    Small(u32),
    /// That is all, and it is done.
    Done,
    /// That is all but so many files, which the phone named and did not
    /// describe: any of them may be a photo. Asked again, it may.
    AllBut(u64),
    /// It was not done.
    Refused(Why),
}

/// What kind of device it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A phone or a tablet.
    Phone,
    /// An iPhone or an iPad.
    Iphone,
    /// A camera.
    Camera,
    /// Something that plays music.
    Player,
}

/// A phone or a camera that is plugged in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    /// Its folder: `/phones/Pixel 9`.
    pub path: String,
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// What it is known by when it comes again: its maker's number of it,
    /// or its name if it has none.
    pub known_by: String,
    /// Whether it shows its files. It does not while it is locked, was not
    /// told to transfer files, or, an iPhone, does not trust this computer.
    pub is_open: bool,
}

/// A picture or a video.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    /// Its path.
    pub path: String,
    /// Its bytes.
    pub size: u64,
    /// When it was taken, in seconds from 1970, or when it was changed if
    /// the phone does not say.
    pub taken: Option<i64>,
    /// Whether it is a video.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
}

impl Photo {
    /// About how many bytes a line has of it.
    #[must_use]
    pub fn line(&self) -> usize {
        100 + self.path.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, Photo, Say};

    #[test]
    fn the_words_are_these() {
        let json = |said: &Say| serde_json::to_string(said).unwrap();
        let path = "/phones/Pixel 9/Internal shared storage/DCIM/a.jpg".to_owned();
        let photo = Photo { path, size: 7, taken: Some(1), video: false };
        assert_eq!(
            json(&Say::Photos(vec![photo])),
            r#"{"photos":[{"path":"/phones/Pixel 9/Internal shared storage/DCIM/a.jpg","size":7,"taken":1}]}"#
        );
        assert_eq!(json(&Say::Done), r#""done""#);
        assert_eq!(json(&Say::AllBut(3)), r#"{"all-but":3}"#);
        assert_eq!(
            serde_json::from_str::<Ask>(r#"{"disconnect":"/phones/Pixel 9"}"#).unwrap(),
            Ask::Disconnect("/phones/Pixel 9".into())
        );
    }
}
