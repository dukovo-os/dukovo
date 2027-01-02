// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot menu's recorded voice (design 4): the firmware has no sound,
//! and the boot manager cannot run a synthesizer, so it plays recordings
//! that `ob boot speech` makes with eSpeak NG, the screen reader's voice,
//! and keeps in the tree.
//!
//! - [`vocabulary`] lists every text that has a recording. A recording is
//!   a [`vocabulary::Clip`], a place in the list.
//! - [`transcribe`] turns the text of a sentence into the clips that say
//!   it: whole sentences first, then phrases, words, numbers and, for a
//!   name nothing matches, its letters.
//! - [`adpcm`] decodes (and, for `ob`, encodes) the clips' four-bit
//!   coding, and [`data`] reads `speech.dat`, the file `ob` joins them
//!   into and the boot manager names by its hash.
//! - [`player`] plays what a sentence says through an output, resampled
//!   ([`resample`]) to the sound card's rate, with the pauses between
//!   words and sentences.
//! - [`announce`] says which sentences the menu says, and when: the
//!   screen as it appears, the entry a key chose, the countdown.
//!
//! The sentences themselves are [`crate::words`]'s. If a sentence is
//! spelled out or says nothing, look in [`transcribe::unrecorded`] for the
//! words it has no recording of, and run `./ob boot speech --check`.

pub mod announce;
pub mod data;
pub mod player;
pub mod resample;
pub mod transcribe;
pub mod vocabulary;

pub use adpcm;
