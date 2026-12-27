// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app prints (section 20.8 of the design), looked at in a test
//! without a printer, and answering the sheet of Print without using it.

use super::TestApp;
use crate::image::Image;
use crate::print::dialog::Job;
use crate::print::{Paper, PrintOutcome, Printing};

/// The job on the open sheet of Print, as [`TestApp::print_dialog`] gives it.
#[derive(Debug)]
pub struct PrintDialog {
    job: Job,
    name: String,
}

impl PrintDialog {
    /// What the job is called, in the test's language: its own name, or the
    /// title of the window it is printed from.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How many pages the job has on `paper`.
    #[must_use]
    pub fn pages(&self, paper: &Paper) -> usize {
        self.job.with(|job| job.pages(&paper.clone().supplied()))
    }

    /// The page `page`, counted from 0, on the person's paper, at 96 pixels
    /// to the inch, as the sheet shows it at 100 percent. It draws the same
    /// pixels everywhere, for [`snapshot_image`](super::snapshot_image).
    ///
    /// # Panics
    ///
    /// When the job has no such page.
    #[must_use]
    pub fn render(&self, page: usize) -> Image {
        let printing = Printing::whole(Paper::default().supplied());
        let pages = self.pages(&printing.paper);
        assert!(page < pages, "the job has {pages} pages, and {page} is asked for, from 0");
        printing.picture(96.0 / 72.0, |painter| {
            self.job.with(|job| printing.preview(job, &[page], painter));
        })
    }
}

impl TestApp {
    /// What the app gave `cx.print`, while the sheet of Print is open.
    ///
    /// # Panics
    ///
    /// When the window's sheet of Print is not open.
    #[must_use]
    pub fn print_dialog(&mut self) -> PrintDialog {
        self.start();
        let printed = self.engine_mut().host.printed_job();
        let (job, name) = printed.expect("nothing is printed: `cx.print` opens the sheet");
        PrintDialog { job, name }
    }

    /// Answers the sheet of Print with `outcome`, as if the person had
    /// printed, canceled, or met a printer that failed.
    ///
    /// # Panics
    ///
    /// When the window's sheet of Print is not open.
    pub fn answer_print(&mut self, outcome: PrintOutcome) {
        self.start();
        assert!(
            self.engine_mut().host.answer_print(outcome),
            "nothing is printed: `cx.print` opens the sheet"
        );
        self.show();
    }
}

#[cfg(test)]
mod tests;
