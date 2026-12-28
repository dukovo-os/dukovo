// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! PDFs without printing (section 20.8 of the design): [`write()`] makes one of
//! any [`PrintJob`], for an Export or a file the app sends.
//!
//! Words stay words in it, in fonts cut down to the letters used, and
//! headings, paragraphs, lists, tables and pictures are marked as what they
//! are, so the file can be searched, copied from and read aloud. The same
//! job on the same paper gives the same bytes.

use std::fmt;

use crate::print::{Next, Paper, PrintJob, Printing};
use crate::text::{Reason, Text};

/// Writes the pages of `job` on `paper` and gives the file's bytes. The
/// job's name is the document's title.
///
/// It may take as long as the job is long, so an app calls it in a task:
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::{pdf, print};
///
/// # enum ReportCommand { Export, Made(Result<Vec<u8>, pdf::Error>) }
/// # fn export(rows: Vec<Vec<String>>) -> Result<Vec<u8>, pdf::Error> {
/// let job = print::Table::new(["Month".to_owned(), "Sales".to_owned()], rows);
/// pdf::write(&job, &Paper::default())
/// # }
/// ```
///
/// # Errors
///
/// When a font or a picture of the job is broken.
pub fn write(job: &(impl PrintJob + ?Sized), paper: &Paper) -> Result<Vec<u8>, Error> {
    let paper = paper.clone().supplied();
    let title = paper.words(&job.name());
    let written = Printing::whole(paper).write(job, title, |_, _| Next::Sheet)?;
    // Nothing ends the work, so there always are bytes.
    Ok(written.unwrap_or_default())
}

/// Why a PDF could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    error: dukui_pdf::Error,
}

impl From<dukui_pdf::Error> for Error {
    fn from(error: dukui_pdf::Error) -> Error {
        Error { error }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for Error {}

impl Reason for Error {
    fn reason(&self) -> Text {
        // What is wrong is in the words of the format, which tell the app's
        // author something and the person nothing.
        crate::log::info(format_args!("a PDF could not be made: {}", self.error));
        Text::message("dukui-pdf-failed")
    }
}
