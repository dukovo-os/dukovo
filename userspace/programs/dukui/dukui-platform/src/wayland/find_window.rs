// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of other programs' processes: `dukovo_find_window_v1`
//! (ADR 1239).
//!
//! The window server answers the questions in the order they were asked, so
//! the first that waits is the one an answer is to. It offers this to the
//! person's own programs alone: to an app in its sandbox, and with the
//! connection gone, no process has a window, as an answer that is dropped
//! says.

use std::collections::VecDeque;

use window_protocols::client::FindWindow;

use super::{Told, access};
use crate::{PlatformError, WindowAnswer};

/// What finds the windows, and the questions that wait for an answer.
#[derive(Debug, Default)]
pub(super) struct Finder {
    /// Bound when the window server offered it.
    pub(super) object: Option<FindWindow>,
    asked: VecDeque<(u64, WindowAnswer)>,
}

impl Told {
    /// Asks whether `process` has a window, for `answer`.
    pub(super) fn find_window(
        &mut self,
        process: u64,
        answer: WindowAnswer,
    ) -> Result<(), PlatformError> {
        let Some(object) = &self.finder.object else { return Ok(()) };
        object.find(process).map_err(access::not_sent)?;
        self.finder.asked.push_back((process, answer));
        Ok(())
    }

    /// Has the person shown the window of `process`, by the last thing they
    /// did in the app.
    pub(super) fn show_window_of(&mut self, process: u64) -> Result<(), PlatformError> {
        let object =
            self.finder.object.as_ref().ok_or(PlatformError::Lacks("dukovo_find_window_v1"))?;
        object.show(process, self.person_serial()).map_err(access::not_sent)
    }

    /// Hands on the answers that came.
    pub(super) fn hear_found(&mut self) {
        let Finder { object: Some(object), asked } = &mut self.finder else { return };
        for found in object.found() {
            let answer = asked.pop_front().filter(|(process, _)| *process == found.process);
            if let Some((_, answer)) = answer {
                answer.give(found.has);
            }
        }
    }
}
