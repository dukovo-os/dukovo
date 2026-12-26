// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chosen preview in all its variants: a picture of each, and what is
//! wrong in it.
//!
//! The app's test program makes them, which takes a second or two. The
//! last ones stay until the new come, each in its place.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Arc;
use std::thread;

use app_watch::previews::{self, Program, Question, Stop};
use app_watch::variants;
use dukui_host::report::{Finding, Listed, Seen};

use super::work::AtWork;

/// More than the file of any picture there is.
const PICTURE_MOST: u64 = 64 * 1024 * 1024;

/// A variant of the preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Its name.
    pub variant: String,
    /// Its picture, a PNG file. None until it came, or if none was made.
    pub picture: Option<Arc<[u8]>>,
    /// What is wrong with it.
    pub findings: Vec<Finding>,
    /// Why it could not be shown, if it could not.
    pub failed: Option<String>,
    /// It is of an older build, or was not seen yet.
    pub old: bool,
}

/// What comes of an asking.
#[derive(Debug)]
pub enum Said {
    /// A variant was seen.
    Seen(Cell),
    /// All were, or the program did not start.
    Done(io::Result<()>),
}

/// The variants of the preview that was asked for last.
pub struct Grid {
    /// The preview's test.
    test: Option<String>,
    cells: Vec<Cell>,
    /// The number of the last asking.
    number: u64,
    /// Ends it, while it goes on.
    asks: Option<Stop>,
    /// Why the program did not start.
    failed: Option<String>,
    at_work: AtWork,
}

impl Drop for Grid {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Grid {
    /// One that no preview was asked for, whose threads say `at_work` that
    /// they are.
    pub fn new(at_work: AtWork) -> Grid {
        Grid { test: None, cells: Vec::new(), number: 0, asks: None, failed: None, at_work }
    }

    /// The variants, in the order they are always in.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Whether some are still to come.
    pub fn is_asking(&self) -> bool {
        self.asks.is_some()
    }

    /// Why there are none.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Has `program` show `preview` in every variant, and `said` told of
    /// each with the number of this asking.
    pub fn ask(
        &mut self,
        program: Program,
        preview: Listed,
        said: impl Fn(u64, Said) + Send + 'static,
    ) {
        self.stop();
        self.number += 1;
        self.failed = None;
        if self.test.as_ref() == Some(&preview.test) {
            for cell in &mut self.cells {
                cell.old = true;
            }
        } else {
            self.test = Some(preview.test.clone());
            let empty = |variant: dukui_host::report::Variant| Cell {
                variant: variant.name,
                picture: None,
                findings: Vec::new(),
                failed: None,
                old: true,
            };
            self.cells = variants().into_iter().map(empty).collect();
        }
        let (number, stop) = (self.number, Stop::default());
        self.asks = Some(stop.clone());
        let work = self.at_work.begin();
        let asks = thread::Builder::new().name("preview-grid".into());
        let asks = asks.spawn(move || {
            let question =
                Question { variants: variants(), pictures: true, findings: true, in_turn: false };
            let seen = |_: &Listed, seen: &Seen| said(number, Said::Seen(cell(seen)));
            let asked = previews::ask(&program, &[preview], &question, &stop, seen);
            said(number, Said::Done(asked.map(drop)));
            drop(work);
        });
        if let Err(error) = asks {
            self.hear(self.number, Said::Done(Err(error)));
        }
    }

    /// Ends the asking that goes on.
    pub fn stop(&mut self) {
        if let Some(asks) = self.asks.take() {
            asks.stop();
        }
    }

    /// Forgets the variants, as when there is no preview any more.
    pub fn clear(&mut self) {
        self.stop();
        (self.test, self.failed) = (None, None);
        self.cells.clear();
    }

    /// Hears what came of the asking `number`.
    pub fn hear(&mut self, number: u64, said: Said) {
        if number != self.number || self.asks.is_none() {
            return;
        }
        match said {
            Said::Seen(cell) => {
                if let Some(place) = self.cells.iter_mut().find(|one| one.variant == cell.variant) {
                    *place = cell;
                }
            }
            Said::Done(done) => {
                self.asks = None;
                self.failed = done.err().map(|error| error.to_string());
            }
        }
    }
}

/// What was seen, with its picture, whose file goes with the asking.
fn cell(seen: &Seen) -> Cell {
    let picture = seen.picture.as_deref().map(read).transpose();
    let unread = picture.as_ref().err().map(ToString::to_string);
    Cell {
        variant: seen.variant.clone(),
        picture: picture.unwrap_or_default(),
        findings: seen.findings.clone(),
        failed: seen.failed.clone().or(unread),
        old: false,
    }
}

/// The bytes of the picture in `file`, which a program of the app's wrote.
pub fn read(file: &Path) -> io::Result<Arc<[u8]>> {
    let mut bytes = Vec::new();
    File::open(file)?.take(PICTURE_MOST).read_to_end(&mut bytes)?;
    Ok(bytes.into())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A grid that was asked of a program that is not there, which came to
    /// nothing.
    fn asked(test: &str) -> Grid {
        let mut grid = Grid::new(AtWork::default());
        ask(&mut grid, test);
        grid
    }

    fn ask(grid: &mut Grid, test: &str) {
        let program =
            Program { path: "no-such-program".into(), project: ".".into(), resources: None };
        let (name, file) = ("Quick".to_owned(), "src/main.rs".into());
        let preview =
            Listed { test: test.to_owned(), name, file, line: 1, golden: false, page: false };
        grid.ask(program, preview, |_, _| ());
    }

    fn seen(variant: &str) -> Said {
        Said::Seen(cell(&Seen {
            variant: variant.to_owned(),
            picture: None,
            findings: Vec::new(),
            failed: Some("it ended".into()),
            opened: Duration::ZERO,
        }))
    }

    #[test]
    fn the_last_variants_stay_until_the_new_come() {
        let mut grid = asked("quick");
        assert!(grid.cells().iter().all(|cell| cell.old && cell.picture.is_none()));
        assert_eq!(grid.cells().len(), 9);
        grid.hear(1, seen("light"));
        assert!(!grid.cells()[1].old && grid.is_asking());
        ask(&mut grid, "quick");
        assert!(grid.cells()[1].old);
        assert_eq!(grid.cells()[1].failed.as_deref(), Some("it ended"));
        grid.hear(1, seen("dark"));
        assert_eq!(grid.cells()[0].failed, None, "it was asked before the last build");
        ask(&mut grid, "other");
        assert_eq!(grid.cells()[1].failed, None, "it is another preview's");
    }

    #[test]
    fn an_asking_ends_with_its_error_or_none() {
        let mut grid = asked("quick");
        grid.hear(1, Said::Done(Ok(())));
        assert!(!grid.is_asking() && grid.failed().is_none());
        ask(&mut grid, "quick");
        grid.hear(2, Said::Done(Err(io::Error::other("no room"))));
        assert_eq!(grid.failed(), Some("no room"));
        grid.clear();
        assert!(grid.cells().is_empty() && grid.failed().is_none());
    }

    #[test]
    fn a_picture_that_cannot_be_read_is_said_to_be_so() {
        let gone = Seen {
            variant: "dark".into(),
            picture: Some("no-such-picture.png".into()),
            findings: Vec::new(),
            failed: None,
            opened: Duration::ZERO,
        };
        let cell = cell(&gone);
        assert!(cell.picture.is_none() && cell.failed.is_some());
    }
}
