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
/// When the job has no pages, when a picture of a [`print::View`](crate::print::View)
/// cannot be read, or when a font or a picture of the job is broken.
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
    fault: Fault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Fault {
    /// The file could not be put together.
    File(dukui_pdf::Error),
    /// A picture that belongs on a page could not be read.
    Picture(String),
    /// The job has no pages.
    NothingToPrint,
    /// Every page chosen is past the last of the job's so many.
    PastTheEnd(usize),
}

impl Error {
    pub(crate) fn picture(name: String) -> Error {
        Error { fault: Fault::Picture(name) }
    }

    pub(crate) fn nothing_to_print() -> Error {
        Error { fault: Fault::NothingToPrint }
    }

    pub(crate) fn past_the_end(pages: usize) -> Error {
        Error { fault: Fault::PastTheEnd(pages) }
    }
}

impl From<dukui_pdf::Error> for Error {
    fn from(error: dukui_pdf::Error) -> Error {
        Error { fault: Fault::File(error) }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.fault {
            Fault::File(error) => error.fmt(f),
            Fault::Picture(name) => write!(f, "the picture {name} cannot be read"),
            Fault::NothingToPrint => f.write_str("there is nothing to print"),
            Fault::PastTheEnd(pages) => write!(f, "the document has {pages} pages"),
        }
    }
}

impl std::error::Error for Error {}

impl Reason for Error {
    fn reason(&self) -> Text {
        match &self.fault {
            // What is wrong is in the words of the format, which tell the
            // app's author something and the person nothing.
            Fault::File(error) => {
                crate::log::info(format_args!("a PDF could not be made: {error}"));
                Text::message("dukui-pdf-failed")
            }
            Fault::Picture(name) => Text::message("dukui-pdf-picture").arg("picture", name.clone()),
            Fault::NothingToPrint => Text::message("dukui-print-nothing"),
            Fault::PastTheEnd(pages) => {
                let pages = i64::try_from(*pages).unwrap_or(i64::MAX);
                Text::message("dukui-print-past-end").arg("pages", pages)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::write;
    use crate::print::{Paper, PrintJob};
    use crate::render::Painter;
    use crate::text::Text;

    /// A job with nothing in it, as a list of orders is before the first one.
    struct Orders(Vec<String>);

    impl PrintJob for Orders {
        fn name(&self) -> Text {
            Text::data("Orders")
        }

        fn pages(&self, _paper: &Paper) -> usize {
            self.0.len()
        }

        fn draw(&self, page: usize, _painter: &mut Painter<'_>, _paper: &Paper) {
            assert!(!self.0[page].is_empty());
        }
    }

    #[test]
    fn a_job_without_pages_is_an_error() {
        let error = write(&Orders(Vec::new()), &Paper::LETTER).expect_err("there is no page");
        assert_eq!(error.to_string(), "there is nothing to print");
    }
}
