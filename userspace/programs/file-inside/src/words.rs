// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a worker is asked and what it says: lines of JSON
//! ([`file_work::lines`]) along a socket that is its standard input.
//!
//! The first line is the [`Question`], with the file beside it. What the
//! worker says ends with the last [`Said`] that the question's kind has.
//! Then it waits to be ended.

use std::time::Duration;

use file_work::archive::Unpack;
use file_work::inside;
use serde::{Deserialize, Serialize};

/// How much memory a worker may have, in bytes. A picture of 64 million
/// pixels, the largest that is read, has 256 MiB, and its file and the
/// smaller picture come on top.
pub const MEMORY: u64 = 384 << 20;

/// How long a worker may keep a processor busy.
pub const PROCESSOR: Duration = Duration::from_secs(4);

/// What a worker is asked: one question in its life.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The file's name, without the folders it is in. Where its bytes do
    /// not say what they are, its ending does.
    pub name: String,
    /// What is asked.
    pub ask: Ask,
}

/// What can be asked of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// A picture of it, answered with [`inside::Answer::Picture`].
    Picture {
        /// The longest side, in pixels.
        side: u32,
    },
    /// What a preview shows, answered with [`inside::Answer::Preview`] and,
    /// where that holds things, all [`inside::Answer::Names`].
    Preview {
        /// The longest side of its picture, in pixels.
        side: u32,
    },
    /// Its words, to find it by, answered with [`Said::Words`].
    Words {
        /// How many bytes of them at the most.
        most: usize,
    },
    /// All that is in it, answered with [`Out`](crate::unpack::Out) lines.
    /// Only a worker that was started to unpack answers it.
    Unpack(Unpack),
}

/// A line from a worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Said {
    /// An answer as docd gives it on. The pixels of a picture in it come
    /// right after the line.
    Inside(inside::Answer),
    /// The words. They come right after the line.
    Words(Words),
}

/// The words of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    /// How many bytes they have, in UTF-8.
    pub bytes: usize,
    /// The file's title, where it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether there are more than was asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}
