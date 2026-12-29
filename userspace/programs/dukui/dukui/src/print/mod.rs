// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Printing (sections 20.8 and 20.9 of the design): the trait of a job, the
//! paper it is counted and drawn on, and the jobs that are ready made.
//!
//! An app prints a value: it owns what it draws, so it is counted and drawn
//! on the CPU pool while the person goes on working. The ready-made jobs
//! are [`Text`], a document's words; [`Picture`]; [`Table`]; and [`View`], a
//! view as a window would show it. Each is a [`PrintJob`], as an app's own
//! is, and [`pdf::write`](crate::pdf::write) takes them all.
//!
//! # Where to look
//!
//! - A page breaks in the wrong place: the job's own file, `text.rs` or
//!   `table.rs`, whose lines all have one height, so a break is a division,
//!   or for a view `window_tree/apart.rs`, which finds its edges.
//! - A page looks right and its place on the sheet does not, or its number:
//!   `sheets.rs`.
//! - Words come in another language or font than in the window: `kit.rs`.

pub(crate) mod dialog;
mod kit;
mod paper;
mod picture;
mod sheets;
mod table;
#[cfg(test)]
mod tests;
mod text;
mod view;

pub(crate) use kit::{Kit, carried, looks_as};
pub use paper::{Orientation, PageText, Paper};
pub use picture::Picture;
pub(crate) use sheets::{Next, Printing};
pub use table::Table;
pub use text::Text;
pub use view::View;

/// What a job tells the PDF that a part of its page is, for who has it read
/// aloud: `painter.tagged(Tag::Heading(1), None, |painter| ..)`.
pub use dukui_render::paper::Tag;

use crate::render::Painter;
use crate::text::Text as Words;

/// Pages an app prints: how many there are on a given paper, and each one
/// drawn. DukUI calls it off the UI thread, for one page at a time.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::print::PrintJob;
/// use dukui::{TextStyle, pdf};
///
/// /// A sign for each door.
/// struct Signs {
///     rooms: Vec<String>,
/// }
///
/// impl PrintJob for Signs {
///     fn name(&self) -> Text {
///         Text::data("Signs")
///     }
///
///     fn pages(&self, _paper: &Paper) -> usize {
///         self.rooms.len()
///     }
///
///     fn draw(&self, page: usize, painter: &mut Painter, paper: &Paper) {
///         let area = paper.printable();
///         let room = paper.layout_text(&self.rooms[page], &TextStyle::display(), Some(area.width()));
///         room.draw(painter, area.origin, paper.ink(Token::Text));
///     }
/// }
///
/// let signs = Signs { rooms: vec!["Kitchen".to_owned(), "Office".to_owned()] };
/// let file = pdf::write(&signs, &Paper::A4.landscape())?;
/// assert!(file.starts_with(b"%PDF"));
/// # Ok::<(), pdf::Error>(())
/// ```
pub trait PrintJob: Send + 'static {
    /// What the job is called: the title of a PDF, and the name its file is
    /// offered under. An empty one stands for the title of the window it is
    /// printed from.
    fn name(&self) -> Words;

    /// How many pages it takes on `paper`. It is asked again when the
    /// person changes the paper, the margins or the size.
    fn pages(&self, paper: &Paper) -> usize;

    /// Draws the page `page`, counted from 0, in points from the page's top
    /// left corner. [`Paper::printable`] is the part inside the margins.
    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper);

    /// Whether each page has its number at its foot, as long as the person
    /// does not say otherwise. The ready-made jobs of several pages do; a
    /// job of an app's own does not unless it says so here.
    fn numbered(&self) -> bool {
        false
    }

    /// How much smaller than its own size the job draws itself so that it
    /// fits `paper`: 0.8 is four fifths. The person is told of it. It is 1
    /// for a job that flows into whatever room there is.
    fn shrinks_to(&self, _paper: &Paper) -> f64 {
        1.0
    }
}

impl PrintJob for Box<dyn PrintJob> {
    fn name(&self) -> Words {
        (**self).name()
    }

    fn pages(&self, paper: &Paper) -> usize {
        (**self).pages(paper)
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        (**self).draw(page, painter, paper);
    }

    fn numbered(&self) -> bool {
        (**self).numbered()
    }

    fn shrinks_to(&self, paper: &Paper) -> f64 {
        (**self).shrinks_to(paper)
    }
}

/// What became of a print the person was asked about.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintOutcome {
    /// It was printed, or saved as a PDF.
    Printed,
    /// The person called it off, or it never came to be asked.
    Canceled,
    /// It could not be printed, and why.
    Failed(Words),
}

crate::recording::kept::own_variants!(PrintOutcome { Printed, Canceled; Failed(why) });
