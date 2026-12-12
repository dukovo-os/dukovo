// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tasks: the work a command starts off the UI thread (sections 18.3 to
//! 18.5 of the design, ADR 1028), and the values they hand back.

use crate::Text;

/// How soon a task's work is wanted. Each priority runs on threads of its
/// own class, so a raise moves queued work to the higher threads and never
/// changes a running thread's class (ADR 1028).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// DukUI's UI and render threads, and a full-screen game's renderer
    /// while it is in front. A task given it runs as `UserInitiated`, and
    /// a debug build says so once, so no app work holds up typing or a
    /// frame.
    Interactive,
    /// Work the person asked for and waits on: an open, a save, an
    /// export. A command's task has it unless the command says otherwise.
    #[default]
    UserInitiated,
    /// Work the person knows of but does not wait on, with progress: an
    /// import, a sync.
    Utility,
    /// Work nobody waits on: an index, a cleanup. It runs only on time the
    /// machine has to spare.
    Background,
}

/// Why a task ended without its result: the command that its `on_end`
/// maker receives.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TaskEnd {
    /// `cx.cancel` or `cx.cancel_with` stopped it, for the reason a person
    /// reads.
    Canceled(Text),
    /// A newer task with its `.replacing` key stopped it, or a `.latest`
    /// one dropped it before it ran.
    Replaced,
    /// The script or client whose call it was tied to canceled the call.
    CallerCanceled,
}

/// A task's progress report, which `.on_progress` hands its owner: how far
/// it is, when it knows, and what it is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    fraction: Option<f64>,
    text: Option<Text>,
}

impl Report {
    /// A report of `fraction` done, from 0 to 1, or of progress whose end
    /// is unknown when `None`, with what the task is doing, if it says.
    /// A fraction out of range or not a number is held to 0 to 1.
    #[cfg_attr(not(test), expect(dead_code, reason = "tasks report progress from step 2c"))]
    pub(crate) fn new(fraction: Option<f64>, text: Option<Text>) -> Report {
        let fraction =
            fraction.map(|fraction| if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) });
        Report { fraction, text }
    }

    /// How much is done, from 0 to 1, when the task knows.
    #[must_use]
    pub fn fraction(&self) -> Option<f64> {
        self.fraction
    }

    /// What the task is doing, when it says: "Copying 12 of 40 photos".
    #[must_use]
    pub fn text(&self) -> Option<&Text> {
        self.text.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::{Priority, Report};
    use crate::Text;

    #[test]
    fn priorities_order_from_most_wanted() {
        assert!(Priority::Interactive < Priority::UserInitiated);
        assert!(Priority::Utility < Priority::Background);
        assert_eq!(Priority::default(), Priority::UserInitiated);
    }

    #[test]
    fn a_report_holds_its_fraction_in_range() {
        assert_eq!(Report::new(Some(1.5), None).fraction(), Some(1.0));
        assert_eq!(Report::new(Some(-0.5), None).fraction(), Some(0.0));
        assert_eq!(Report::new(Some(f64::NAN), None).fraction(), Some(0.0));
        let unknown = Report::new(None, Some(Text::message("copying")));
        assert_eq!(unknown.fraction(), None);
        assert_eq!(unknown.text(), Some(&Text::message("copying")));
    }
}
