// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is inside a file, as far as a program shows it: its picture, facts,
//! first lines, or what an archive holds (ADR 1229).
//!
//! file-worker(8) reads it, whoever started that checks it
//! (`file-inside`), and docd(8) hands it to the programs that ask, so the
//! words for it are the same on both ways.

use serde::{Deserialize, Serialize};

use crate::said::Group;

/// The longest side of a picture that can be asked for, in pixels.
pub const SIDE_MAX: u32 = 4096;

/// The most bytes that the pixels of one answer have: a picture of the
/// longest sides, or the frames of an animation.
pub const PIXELS_MAX: usize = 64 << 20;

/// How many lines of a text are shown at the most.
pub const LINES_MAX: usize = 200;

/// The most bytes of those.
pub const TEXT_MAX: usize = 128 << 10;

/// How many parts of it have a color of their own at the most.
pub const PARTS_MAX: usize = 8192;

/// How many names of an archive are listed at the most.
pub const NAMES_MAX: usize = 10_000;

/// The most bytes of a word that a file says about itself.
pub const WORD_MAX: usize = 1024;

/// What is asked of docd about the inside of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// A picture of the file no larger than `side` either way, answered
    /// with [`Answer::Picture`] or [`Answer::Nothing`]. One that is kept is
    /// there at once.
    Picture {
        /// The file.
        file: String,
        /// The longest side, in pixels.
        side: u32,
        /// Whether a picture is made of a large file on a network place or
        /// a stick too, as when the person asked for this one.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        large: bool,
    },
    /// All that a preview shows, answered with [`Answer::Preview`] and, for
    /// an archive, [`Answer::Names`] groups, or with [`Answer::Nothing`].
    Preview {
        /// The file.
        file: String,
        /// The longest side of its picture, in pixels.
        side: u32,
    },
    /// How much room the small pictures take that are kept, answered with
    /// [`Answer::Kept`].
    Kept {
        /// Whether they are all taken away first. They are made again as
        /// they are asked for.
        clear: bool,
    },
}

/// What docd answers to an [`Ask`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// A picture, whose pixels are in the memory of the one descriptor
    /// beside this line.
    Picture(Picture),
    /// What a preview shows. Its picture's pixels are beside this line.
    Preview(Box<Preview>),
    /// What an archive holds, in the archive's order.
    Names(Group<Name>),
    /// The small pictures that are kept take so many bytes.
    Kept(u64),
    /// There is nothing to show, and why.
    Nothing(Nothing),
}

impl Answer {
    /// How many descriptors are beside it.
    #[must_use]
    pub fn beside(&self) -> usize {
        match self {
            Answer::Picture(_) => 1,
            Answer::Preview(preview) => usize::from(preview.picture.is_some()),
            Answer::Names(_) | Answer::Kept(_) | Answer::Nothing(_) => 0,
        }
    }
}

/// The size of a picture whose pixels come beside it: rows from the top,
/// four bytes a pixel, red, green, blue and alpha, the colors multiplied by
/// alpha, in sRGB. Of an animation, one frame after the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// How long each frame of an animation shows, in milliseconds; none of
    /// a still picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<u32>,
}

impl Picture {
    /// How many bytes its pixels have; none for a size that no picture may
    /// have.
    #[must_use]
    pub fn bytes(&self) -> Option<usize> {
        let sides = 1..=SIDE_MAX;
        if !sides.contains(&self.width) || !sides.contains(&self.height) {
            return None;
        }
        let one = self.width as usize * self.height as usize * 4;
        one.checked_mul(self.frames.len().max(1)).filter(|&bytes| bytes <= PIXELS_MAX)
    }
}

/// What a preview shows of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    /// What the file says about itself, each fact once, in the order they
    /// are shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// Its picture, a song's or a book's cover, or a line in a font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// Its first lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Colored>,
    /// Of an archive, how much it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
}

/// Something that a file says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fact {
    /// The size of a picture, in pixels.
    Size {
        /// The width.
        width: u32,
        /// The height.
        height: u32,
    },
    /// When a photo was taken, by the camera's clock.
    Taken(Taken),
    /// Where, in millionths of a degree.
    Place {
        /// North of the equator, or south below 0.
        latitude: i32,
        /// East of Greenwich, or west below 0.
        longitude: i32,
    },
    /// The camera.
    Camera(String),
    /// Its lens.
    Lens(String),
    /// The title of a document or a song.
    Title(String),
    /// Who wrote a document.
    Author(String),
    /// Who plays a song.
    Artist(String),
    /// The album it is from.
    Album(String),
    /// How long it plays, in milliseconds.
    Plays(u64),
    /// How many pages or slides a document says it has.
    Pages(u32),
    /// The family and style of a font.
    Font(String),
}

impl Fact {
    /// The words in it, if it is made of words.
    #[must_use]
    pub fn words(&self) -> Option<&str> {
        match self {
            Fact::Camera(words)
            | Fact::Lens(words)
            | Fact::Title(words)
            | Fact::Author(words)
            | Fact::Artist(words)
            | Fact::Album(words)
            | Fact::Font(words) => Some(words),
            Fact::Size { .. }
            | Fact::Taken(_)
            | Fact::Place { .. }
            | Fact::Plays(_)
            | Fact::Pages(_) => None,
        }
    }
}

/// A day and a time by a clock whose place in the world is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Taken {
    /// The year.
    pub year: u16,
    /// The month, from 1.
    pub month: u8,
    /// The day, from 1.
    pub day: u8,
    /// The hour, from 0 to 23.
    pub hour: u8,
    /// The minute.
    pub minute: u8,
    /// The second.
    pub second: u8,
}

/// Text with the colors of what its parts are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colored {
    /// The text, its lines ended by a line feed.
    pub text: String,
    /// Which of its bytes are what, in their order and none twice. The rest
    /// is plain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    /// Whether it lines up only in a font whose letters are equally wide, as
    /// what is written for machines and the columns of a sheet do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    /// Whether the file has more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// A part of a [`Colored`] text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Its first byte.
    pub start: u32,
    /// The byte after its last.
    pub end: u32,
    /// What it is.
    pub what: What,
}

/// What a part of a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    /// A word of the language itself.
    Keyword,
    /// The name of a type.
    Type,
    /// The name of something that is called.
    Function,
    /// A name for a value that is set elsewhere: a variable, a key, an
    /// attribute.
    Name,
    /// A text.
    Text,
    /// A number, or another value of the language.
    Number,
    /// A remark for people.
    Comment,
    /// What is told to the tool that reads the text: a preprocessor's line,
    /// an annotation, a tag.
    Directive,
    /// A heading.
    Heading,
    /// Words that weigh more.
    Strong,
    /// Words said with stress.
    Emphasis,
    /// Where something leads.
    Link,
    /// Code in a text.
    Code,
    /// A line that was added, in a list of changes.
    Added,
    /// A line that was taken away.
    Removed,
}

/// How much an archive holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// How many files, folders and links, though not all may be listed.
    pub things: u64,
    /// How many bytes they are unpacked, as the archive says.
    pub bytes: u64,
    /// Whether something in it asks for a password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Whether there are more than were counted: the archive is too long to
    /// be read through for a preview.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// One of the things in an archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    /// Its name with the folders it is in, as the archive says it: it may
    /// lead anywhere.
    pub path: String,
    /// What it is.
    #[serde(default, skip_serializing_if = "Kind::is_file")]
    pub kind: Kind,
    /// How many bytes it is unpacked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// When it was changed, in seconds since 1970 began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
}

/// What a thing in an archive is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A file.
    #[default]
    File,
    /// A folder.
    Folder,
    /// A link.
    Link,
    /// Something else, which is not unpacked: a device, a pipe, a socket.
    Special,
}

impl Kind {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it so")]
    fn is_file(&self) -> bool {
        *self == Kind::File
    }
}

/// Why nothing of a file's inside is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Nothing {
    /// It is of no kind that is shown, or has no picture.
    Unknown,
    /// It is broken or cut short.
    Damaged,
    /// It is locked with a password.
    Locked,
    /// It is larger, or takes more work, than is shown.
    TooLarge,
    /// It cannot be read: it is gone, or not the person's to read.
    Unread,
    /// Not of files in this place, as the person set it, or not without
    /// being asked for.
    NotHere,
    /// Nobody could look into it now. Another try may do.
    Busy,
}

#[cfg(test)]
mod tests {
    use super::{Answer, Ask, Colored, Fact, Group, Holds, Kind, Name, Nothing, Part};
    use super::{PIXELS_MAX, Picture, Preview, SIDE_MAX, Taken, What};

    fn line(said: &impl serde::Serialize) -> String {
        serde_json::to_string(said).unwrap()
    }

    #[test]
    fn the_words_are_these() {
        let ask = Ask::Picture { file: "/users/ada/a.png".into(), side: 256, large: false };
        assert_eq!(line(&ask), r#"{"picture":{"file":"/users/ada/a.png","side":256}}"#);
        let picture = Picture { width: 2, height: 1, frames: vec![] };
        assert_eq!(
            line(&Answer::Picture(picture.clone())),
            r#"{"picture":{"width":2,"height":1}}"#
        );
        assert_eq!(line(&Answer::Nothing(Nothing::NotHere)), r#"{"nothing":"not-here"}"#);
        let name = Name { path: "a/b".into(), kind: Kind::File, size: Some(3), changed: None };
        let names = Answer::Names(Group { rows: vec![name], more: true });
        assert_eq!(line(&names), r#"{"names":{"rows":[{"path":"a/b","size":3}],"more":true}}"#);
        let taken = Taken { year: 2026, month: 8, day: 3, hour: 19, minute: 41, second: 0 };
        let preview = Preview {
            facts: vec![Fact::Taken(taken), Fact::Camera("Pixel 9".into())],
            picture: Some(picture),
            text: Some(Colored {
                text: "fn".into(),
                parts: vec![Part { start: 0, end: 2, what: What::Keyword }],
                code: true,
                more: false,
            }),
            holds: Some(Holds { things: 1, bytes: 2, locked: false, more: false }),
        };
        let answer = Answer::Preview(Box::new(preview));
        assert_eq!(answer.beside(), 1);
        assert_eq!(
            line(&answer),
            r#"{"preview":{"facts":[{"taken":{"year":2026,"month":8,"day":3,"hour":19,"minute":41,"second":0}},{"camera":"Pixel 9"}],"picture":{"width":2,"height":1},"text":{"text":"fn","parts":[{"start":0,"end":2,"what":"keyword"}],"code":true},"holds":{"things":1,"bytes":2}}}"#
        );
        assert_eq!(serde_json::from_str::<Answer>(&line(&answer)).unwrap(), answer);
    }

    #[test]
    fn a_picture_has_the_bytes_of_its_frames_within_the_most() {
        let picture = |width, height, frames| Picture { width, height, frames };
        assert_eq!(picture(3, 2, vec![]).bytes(), Some(24));
        assert_eq!(picture(3, 2, vec![40, 40]).bytes(), Some(48));
        assert_eq!(picture(SIDE_MAX, SIDE_MAX, vec![]).bytes(), Some(PIXELS_MAX));
        assert_eq!(picture(SIDE_MAX, SIDE_MAX, vec![40, 40]).bytes(), None);
        assert_eq!(picture(0, 2, vec![]).bytes(), None);
        assert_eq!(picture(SIDE_MAX + 1, 1, vec![]).bytes(), None);
        assert_eq!(picture(1, 1, vec![0; PIXELS_MAX / 4 + 1]).bytes(), None);
    }
}
