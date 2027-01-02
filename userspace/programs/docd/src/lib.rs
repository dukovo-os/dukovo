// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8): the file service of one person (ADR 1220). Every program of
//! theirs has it copy, move, delete and undo, so that there is one list of
//! what runs, one history of what can be undone, and work that goes on when
//! the window that asked for it closes.

#![forbid(unsafe_code)]

pub mod authd;
pub mod bundled;
pub mod checks;
pub mod desk;
pub mod documents;
pub mod drafts;
pub mod finder;
pub mod git_settings;
pub mod guarded;
pub mod handing;
pub mod hands;
pub mod history;
pub mod in_place;
pub mod jobs;
pub mod kept;
pub mod looks;
pub mod opening;
pub mod outbox;
pub mod outside;
pub mod process;
pub mod recent;
pub mod records;
pub mod report;
pub mod saving;
pub mod sent;
pub mod service;
pub mod sharing;
pub mod tasks;
pub mod tickets;
pub mod trash;
pub mod versions;
pub mod watches;
pub mod way;
pub mod who;
