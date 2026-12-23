// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the news of a run to the advice on the app's permissions.

use std::path::{Path, PathBuf};

use dkv::develop::{News, Refused};

use crate::advice::{Advice, RUNS_KEPT, Refusal, Run};
use crate::run::frames;

/// A run is told of no more different refusals than this.
const REFUSALS_MOST: usize = 64;

/// What one run has shown so far.
#[derive(Debug)]
pub struct Seen {
    /// The program, whose lines the refusals are in.
    program: PathBuf,
    /// What the runs before showed.
    before: Advice,
    /// What this run was refused, in the order it was said.
    refusals: Vec<Refusal>,
    /// What this run used, once it has ended.
    used: Option<Vec<String>>,
}

impl Seen {
    /// Nothing yet of a run of `program`, after the runs `before` showed.
    #[must_use]
    pub fn new(program: &Path, before: Advice) -> Seen {
        Seen { program: program.to_path_buf(), before, refusals: Vec::new(), used: None }
    }

    /// Takes in a line of news.
    pub fn hear(&mut self, news: &News) {
        match news {
            News::Refused(Refused { permission: Some(permission), what, asked, frames }) => {
                if *asked || self.refusals.len() == REFUSALS_MOST {
                    return;
                }
                self.refusals.push(Refusal {
                    permission: permission.clone(),
                    words: what.clone(),
                    count: 1,
                    place: frames::own(&self.program, frames).into_iter().next(),
                });
            }
            News::Ended { used, .. } => self.used = Some(used.clone()),
            _ => {}
        }
    }

    /// What the runs, this one with them, have shown. A run that did not
    /// say what it used counts for nothing.
    #[must_use]
    pub fn end(self) -> Advice {
        let mut runs = self.before.runs;
        if let Some(used) = self.used {
            runs.push(Run { used });
        }
        runs.drain(..runs.len().saturating_sub(RUNS_KEPT));
        Advice { refusals: self.refusals, runs }
    }
}
