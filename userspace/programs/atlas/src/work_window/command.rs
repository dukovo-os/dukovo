// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What reaches the window with the work: what a person asks of it, by a
//! button or a key, and what docd and the clock tell it.

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::work::{Failure, Step};
use file_work::ask::Saying;
use file_work::said::Left;

/// The keys that close the window.
const CLOSE: &[&str] = &["Escape", "Ctrl+W"];

/// What reaches the window with the work.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkCommand {
    /// Closes the window. The work goes on.
    Close,
    /// The list of jobs changed.
    Jobs,
    /// A second went by while a job ran.
    Tick(DateTime),
    /// The keyboard is on the row of this job.
    Choose(u64),
    /// An arrow on a row: to the next one, or to the one before.
    Walk(u64, bool),
    /// Space on a row.
    PauseOrGo(u64),
    /// Delete on a row.
    Delete(u64),
    /// The answer to the question before a stop: whether to stop.
    Confirm(bool),
    /// A button of a row: what it says to the job, under these words.
    Say(u64, Saying, Text),
    /// The button that asks once more about the names of a job.
    Answer(u64),
    /// What a job left out is to be done once more, as an administrator if
    /// this says so.
    TryAgain(u64, bool),
    /// docd told something of that second try.
    Again(u64, Step),
    /// The details of a job are to show, or not.
    More(u64, bool),
    /// What a job left out was read, or was not.
    Left(u64, Result<Vec<Left>, Failure>),
    /// What a job left out goes to the clipboard.
    CopyList(u64),
    /// docd took what was said, or why it did not.
    Told(Result<(), Failure>),
}

impl WorkCommand {
    /// Whether a person asked for it: the window then stays until they close
    /// it.
    pub(super) fn is_the_persons(&self) -> bool {
        !matches!(
            self,
            WorkCommand::Jobs
                | WorkCommand::Tick(_)
                | WorkCommand::Again(..)
                | WorkCommand::Left(..)
                | WorkCommand::Told(_)
                // The first row gets the keyboard by itself.
                | WorkCommand::Choose(_)
        )
    }
}

impl Commands for WorkCommand {
    fn id(&self) -> &'static str {
        match self {
            WorkCommand::Close => "atlas-work.close",
            WorkCommand::Jobs => "atlas-work.jobs",
            WorkCommand::Tick(_) => "atlas-work.tick",
            WorkCommand::Choose(_) => "atlas-work.choose",
            WorkCommand::Walk(..) => "atlas-work.walk",
            WorkCommand::PauseOrGo(_) => "atlas-work.pause-or-go",
            WorkCommand::Delete(_) => "atlas-work.delete",
            WorkCommand::Confirm(_) => "atlas-work.confirm",
            WorkCommand::Say(..) => "atlas-work.say",
            WorkCommand::Answer(_) => "atlas-work.answer",
            WorkCommand::TryAgain(..) => "atlas-work.try-again",
            WorkCommand::Again(..) => "atlas-work.again",
            WorkCommand::More(..) => "atlas-work.more",
            WorkCommand::Left(..) => "atlas-work.left",
            WorkCommand::CopyList(_) => "atlas-work.copy-list",
            WorkCommand::Told(_) => "atlas-work.told",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            WorkCommand::Close => Attributes::new().shortcuts(CLOSE),
            // Never the answer that Enter gives.
            WorkCommand::Confirm(true) => Attributes::new().internal().destructive(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            WorkCommand::Close => t!("atlas-work-close"),
            WorkCommand::Confirm(true) => t!("atlas-work-stop"),
            WorkCommand::Confirm(false) => t!("atlas-work-keep"),
            WorkCommand::Say(_, _, words) => words.clone(),
            WorkCommand::Answer(_) => t!("atlas-work-answer"),
            WorkCommand::TryAgain(_, false) => t!("atlas-work-try-again"),
            WorkCommand::TryAgain(_, true) => t!("atlas-work-try-again-administrator"),
            WorkCommand::CopyList(_) => t!("atlas-work-copy-list"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for WorkCommand {
    fn with_value(self, value: bool) -> WorkCommand {
        match self {
            WorkCommand::More(job, _) => WorkCommand::More(job, value),
            WorkCommand::Say(job, Saying::Check(_), words) => {
                WorkCommand::Say(job, Saying::Check(value), words)
            }
            other => other,
        }
    }
}
