// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a job left out, and why: read from docd once the job ended, shown
//! in its row, and copied as lines of text.

use std::sync::Arc;

use dukui::Truncate;
use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use file_kit::work::words;
use file_work::said::{Left, Why};

use super::{WorkCommand, WorkWindow};

/// How high the list in a row is, in points: a few lines, and it scrolls.
const HEIGHT: f64 = 120.0;

/// What is known of what a job left out.
#[derive(Debug, Default)]
pub(super) enum LeftOut {
    /// It was not asked for.
    #[default]
    Unasked,
    /// docd is being asked.
    Reading,
    /// These, and their numbers in this list, which are its rows.
    Read(Arc<Vec<Left>>, Vec<usize>),
    /// docd did not say.
    Unread,
}

impl LeftOut {
    pub(super) fn read(left: Vec<Left>) -> LeftOut {
        let rows = (0..left.len()).collect();
        LeftOut::Read(Arc::new(left), rows)
    }

    pub(super) fn is_unasked(&self) -> bool {
        matches!(self, LeftOut::Unasked)
    }

    /// Whether an administrator could do some of it.
    pub(super) fn has_denied(&self) -> bool {
        matches!(self, LeftOut::Read(all, _) if all.iter().any(|left| left.why == Why::Denied))
    }

    fn all(&self) -> Option<(&[Left], &[usize])> {
        match self {
            LeftOut::Read(all, rows) => Some((all, rows)),
            _ => None,
        }
    }
}

/// What the job `job` left out, under its row.
pub(super) fn list_of(job: u64, left: &LeftOut) -> Element<WorkCommand> {
    match left {
        LeftOut::Unasked | LeftOut::Reading => {
            text(t!("atlas-work-left-reading")).caption().into_element()
        }
        LeftOut::Unread => text(t!("atlas-work-left-unread")).caption().into_element(),
        LeftOut::Read(..) => {
            let rows = items(move |window| window.left_rows(job));
            let line = move |window: &WorkWindow, at: &usize| window.left_line(job, *at);
            col![
                list(rows, line)
                    .accessible_name(t!("atlas-work-left-title"))
                    .height(Length::Fixed(HEIGHT)),
                button(WorkCommand::CopyList(job)),
            ]
            .spacing(Space::Related)
        }
    }
}

/// `method`, as one for a window borrowed for any time.
fn items<F: for<'a> Fn(&'a WorkWindow) -> &'a [usize]>(method: F) -> F {
    method
}

impl WorkWindow {
    fn left_of(&self, job: u64) -> Option<(&[Left], &[usize])> {
        self.notes.get(&job)?.left.all()
    }

    fn left_rows(&self, job: u64) -> &[usize] {
        self.left_of(job).map_or(&[], |(_, rows)| rows)
    }

    /// One thing that was left out: its name, and why.
    fn left_line(&self, job: u64, at: usize) -> Element<WorkCommand> {
        let Some(left) = self.left_of(job).and_then(|(all, _)| all.get(at)) else {
            return Element::empty();
        };
        let path = self.common.get().places().words(&left.path);
        row![
            text(path).truncate(Truncate::Middle).single_line().width(Length::Fill),
            text(words::why(&left.why)).caption(),
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Tight)
    }

    /// Puts what `job` left out on the clipboard, a line for each: the path
    /// and the reason.
    pub(super) fn copy_list(&self, job: u64, cx: &mut Cx<WorkWindow>) {
        let Some((all, _)) = self.left_of(job) else { return };
        let line = |left: &Left| format!("{}\t{}", left.path, cx.words(&words::why(&left.why)));
        let lines: Vec<String> = all.iter().map(line).collect();
        cx.copy(ClipboardData::text(lines.join("\n")));
        cx.announce(t!("atlas-work-list-copied", count = all.len() as u64));
    }
}
