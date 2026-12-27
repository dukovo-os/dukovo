// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One piece of work on a person's files (ADR 1224): copies, moves, links,
//! the Trash, deletes, new files, rights, and the way back from each.
//!
//! docd(8) runs a job in a process of its own, file-job(8), which a program
//! can stop and which goes on when its window closes; what takes a call for
//! each item docd does itself, with this library. A job for which an
//! administrator said yes runs as root, started by authd(8), with the same
//! code.
//!
//! What a job promises, whatever happens at whatever moment:
//!
//! - **A name stands for a whole file.** A copy is written beside its place
//!   as `.NAME.part-XXXXXXXXXX` and gets its name at the end; on a drive that can
//!   be taken out, once it is written out.
//! - **Nothing is replaced unasked.** A name is only ever given where none
//!   is, in one step of the filesystem's (ADR 1236). What a person chose to
//!   replace goes to the Trash first.
//! - **A move never has the only copy in danger.** The old file goes once
//!   the new one is written out, and only if nobody changed it since.
//!   `tla/FileMove.tla` is a model of that, checked with the power cut at
//!   every moment.
//! - **It stays on its ground.** Everything is reached from a folder that is
//!   held open, never through a link.
//! - **It can be undone** by the steps it noted, which name each file by its
//!   number too: undo never touches a file that only has the same name.

#![forbid(unsafe_code)]

pub mod bins;
pub mod engine;
pub mod files;
#[cfg(test)]
mod model;
pub mod pace;
pub mod pack;
pub mod start;
pub mod system;
pub mod talk;
pub mod why;
pub mod write;
