// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The job on the sheet of Print, shared by the threads that count its
//! pages, draw those looked at, weigh the file and write it.
//!
//! A page's picture is an `ImageSource` that draws itself, so the app's
//! picture cache asks for the pages in sight first, takes back what the
//! person has scrolled past, and holds them all to its budget, however many
//! pages there are.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::image::{Draw, Drawer, Image, ImageSource};
use crate::pdf::Error;
use crate::pool;
use crate::print::sheets::{Next, Printing};
use crate::print::{Paper, PrintJob};
use crate::render::Painter;
use crate::text::Text;

/// How many pixels a point has at the most in a page's picture: a page at
/// four times its own size on a dense screen.
const LARGEST: f64 = 6.0;

/// How long the count waits for the first page to be drawn.
const FIRST_PAGE: Duration = Duration::from_millis(100);

/// How many sheets are written to weigh the file; fewer are weighed whole.
const WEIGHED: usize = 8;

/// The job, which one thread at a time has, for one page of it: whoever
/// looks at a page does not wait until all of a long file is written.
#[derive(Clone)]
pub(crate) struct Job(Arc<Mutex<Box<dyn PrintJob>>>);

impl Job {
    pub(super) fn new(job: Box<dyn PrintJob>) -> Job {
        Job(Arc::new(Mutex::new(job)))
    }

    /// What `work` makes of the job. One whose drawing of a page panicked
    /// still has its other pages.
    pub(crate) fn with<R>(&self, work: impl FnOnce(&dyn PrintJob) -> R) -> R {
        work(&**self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl PrintJob for Job {
    fn name(&self) -> Text {
        self.with(PrintJob::name)
    }

    fn pages(&self, paper: &Paper) -> usize {
        self.with(|job| job.pages(paper))
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        self.with(|job| job.draw(page, painter, paper));
    }

    fn numbered(&self) -> bool {
        self.with(PrintJob::numbered)
    }

    fn shrinks_to(&self, paper: &Paper) -> f64 {
        self.with(|job| job.shrinks_to(paper))
    }
}

impl fmt::Debug for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Job")
    }
}

/// What counting a job's pages found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Counted {
    pub(super) pages: usize,
    /// How much of its own size the job has where it is too wide for the
    /// paper, or 1.
    pub(super) fits: f64,
}

/// The job with one set of the person's choices. Another choice makes
/// another, so what a thread still finds for this one is told apart.
#[derive(Debug)]
pub(super) struct Setting {
    pub(super) number: u64,
    job: Job,
    pub(super) printing: Printing,
    /// Whether the first page looked at was drawn.
    drew: Mutex<bool>,
    drawn: Condvar,
}

impl Setting {
    pub(super) fn new(job: Job, printing: Printing) -> Setting {
        /// Counts the settings of every sheet, which the cache of pictures
        /// tells apart by it.
        static NUMBERS: AtomicU64 = AtomicU64::new(0);
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        Setting { number, job, printing, drew: Mutex::new(false), drawn: Condvar::new() }
    }

    /// Counts the pages, which may take a long document a while: the page the
    /// person looks at is drawn first, if they look at one.
    pub(super) fn count(&self) -> Counted {
        let drew = self.drew.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.drawn.wait_timeout_while(drew, FIRST_PAGE, |drew| !*drew));
        let paper = &self.printing.paper;
        Counted { pages: self.job.pages(paper), fits: self.job.shrinks_to(paper) }
    }

    /// The picture of the sheet `sheet` of a job of `count` pages.
    pub(super) fn picture(self: &Arc<Self>, sheet: usize, count: usize) -> ImageSource {
        let key = format!("{} {sheet}", self.number);
        ImageSource::drawn(PagePicture { setting: Arc::clone(self), sheet, count, key })
    }

    /// Draws the sheet `sheet` so that `width` pixels show all of it.
    fn draw(&self, sheet: usize, count: usize, width: u16) -> Image {
        let scale = f64::from(width) / self.printing.sheet_size().width;
        let pages = self.printing.on_sheet(sheet, count);
        self.printing.picture(scale, |painter| {
            self.printing.preview(&self.job, &pages, painter);
            *self.drew.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.drawn.notify_all();
        })
    }

    /// About how many bytes the PDF of `count` pages has, or none where it
    /// cannot be written, which the person is told when they save it.
    pub(super) fn weigh(&self, count: usize) -> Option<u64> {
        let sheets = self.printing.sheets(count);
        let first = |sheets: usize| -> Option<u64> {
            let went = |done, _| if done < sheets { Next::Sheet } else { Next::End };
            let file = self.write(String::new(), went).ok()??;
            u64::try_from(file.len()).ok()
        };
        let some = first(WEIGHED.min(sheets))?;
        if sheets <= WEIGHED {
            return Some(some);
        }
        // The fonts are in the file once, so each sheet more adds what it
        // alone has.
        let half = first(WEIGHED / 2)?;
        let one = some.saturating_sub(half) as f64 / (WEIGHED - WEIGHED / 2) as f64;
        Some(some + (one * (sheets - WEIGHED) as f64) as u64)
    }

    /// Writes the PDF, which `went` follows sheet by sheet, on the CPU pool.
    /// There the job's own loops run on the thread that has the job as well.
    /// On another one they would wait for the pool, whose threads may all
    /// wait for the job, to draw a page of it.
    pub(super) fn write(
        &self,
        title: String,
        went: impl FnMut(usize, usize) -> Next + Send,
    ) -> Result<Option<Vec<u8>>, Error> {
        pool::compute(|| self.printing.write(&self.job, title, went))
    }

    /// The job's own name, which may be empty.
    pub(super) fn name(&self) -> Text {
        self.job.name()
    }
}

/// A sheet as the picture the app's cache draws and keeps.
#[derive(Debug)]
struct PagePicture {
    setting: Arc<Setting>,
    sheet: usize,
    count: usize,
    key: String,
}

impl Draw for PagePicture {
    fn key(&self) -> &str {
        &self.key
    }

    fn size(&self) -> (u16, u16) {
        let size = self.setting.printing.sheet_size() * LARGEST;
        (size.width.round() as u16, size.height.round() as u16)
    }

    fn drawer(&self) -> Drawer {
        let (setting, sheet, count) = (Arc::clone(&self.setting), self.sheet, self.count);
        Box::new(move |width, _| setting.draw(sheet, count, width))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;
    use crate::Priority;
    use crate::par::prelude::*;
    use crate::print::Table;

    /// A job that shares out the work of each page, as an app's may.
    struct SharedOut;

    impl PrintJob for SharedOut {
        fn name(&self) -> Text {
            Text::data("Shared out")
        }

        fn pages(&self, _paper: &Paper) -> usize {
            20
        }

        fn draw(&self, _page: usize, _painter: &mut Painter<'_>, _paper: &Paper) {
            let pieces: Vec<u64> = (0..16).collect();
            pieces.par_iter().for_each(|_| std::thread::sleep(Duration::from_micros(200)));
        }
    }

    #[test]
    fn a_file_is_written_while_every_thread_draws_a_page_of_the_job() {
        let printing = Printing::whole(Paper::LETTER.supplied());
        let setting = Arc::new(Setting::new(Job::new(Box::new(SharedOut)), printing));
        let (done, is_done) = channel();
        let (cpu, blocking) = (&pool::pools().cpu, &pool::pools().blocking);
        for page in 0..4 * pool::workers() {
            let (setting, done) = (Arc::clone(&setting), done.clone());
            let draws = move || {
                drop(setting.draw(page % 20, 20, 40));
                let _ = done.send(false);
            };
            cpu.push(Priority::UserInitiated, (), false, Box::new(draws));
        }
        let writes = move || {
            let written = setting.write(String::new(), |_, _| Next::Sheet);
            let _ = done.send(matches!(written, Ok(Some(_))));
        };
        let kind = pool::BlockingKind::App;
        blocking.push(Priority::UserInitiated, kind, false, Box::new(writes));
        let mut written = 0;
        for _ in 0..=4 * pool::workers() {
            let one = is_done.recv_timeout(Duration::from_secs(30));
            written += usize::from(one.expect("no thread waits for another for ever"));
        }
        assert_eq!(written, 1);
    }

    fn setting(rows: usize) -> Setting {
        let rows = (0..rows).map(|row| [format!("Order {row}"), format!("{}", row * 7)]);
        let table = Table::new(["Name".to_owned(), "Count".to_owned()], rows);
        let printing = Printing::whole(Paper::LETTER.supplied());
        Setting::new(Job::new(Box::new(table)), printing)
    }

    #[test]
    fn a_long_file_is_weighed_by_its_first_sheets() {
        let setting = setting(2000);
        let count = setting.count().pages;
        assert!(count > 30, "{count}");
        let about = setting.weigh(count).expect("it can be written") as f64;
        let whole = setting.write(String::new(), |_, _| Next::Sheet);
        let whole = whole.expect("it is written").expect("it is whole").len() as f64;
        assert!((about / whole - 1.0).abs() < 0.1, "about {about}, and it is {whole}");
    }

    #[test]
    fn a_page_in_gray_has_no_color() {
        let mut setting = setting(3);
        setting.printing.paper = setting.printing.paper.in_gray();
        let image = setting.draw(0, 1, 200);
        assert_eq!((image.width(), image.height()), (200, 259));
        let pixels = image.drawn_pixels().as_chunks::<4>().0.iter();
        assert!(pixels.clone().all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]));
        assert!(pixels.clone().any(|pixel| pixel[0] < 200), "the words are drawn");
    }
}
