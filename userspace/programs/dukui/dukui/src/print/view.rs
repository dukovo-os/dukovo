// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `print::View`: a view on pages (section 20.9 of the design).
//!
//! The view is laid out as wide as the printable area and as high as it
//! gets, and parted where `window_tree::apart` finds an edge. A logical
//! pixel is 1/96 of an inch there, as large as on an ordinary screen, so
//! text comes out at the size people print it in.
//!
//! A laid-out view belongs to the thread that made it, and a job goes from
//! thread to thread. So the job keeps where its pages begin, and the view
//! itself stays with the thread only while that thread draws several pages
//! ([`keeping`]).

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};

use super::PrintJob;
use super::paper::{INCH, Paper};
use crate::element::{Element, IntoElement};
use crate::render::picture::still_env;
use crate::render::{Painter, Static};
use crate::style::Scheme;
use crate::text::Text;
use crate::widget::Constraints;
use crate::window_tree::apart::Apart;

/// The size of a logical pixel on paper, in points.
const PIXEL: f64 = INCH / 96.0;

/// A view is made no smaller than this to fit the page: past it no one could
/// read it, and what is still too wide is cut off.
pub(super) const SMALLEST: f64 = 0.25;

/// Prints a view that `make` builds for the paper: a receipt, a form as it
/// looks on the screen, a report of texts, charts and pictures. It goes on
/// from page to page at the edges of its rows, paragraphs and list items,
/// never through a line of text, and
/// [`.keep_together()`](IntoElement::keep_together) keeps an element whole.
/// A view wider than the paper is made smaller. Every picture in it is read
/// before its page is drawn, and a PDF with one that cannot be read is an
/// error that names it.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::render::Static;
/// use dukui::{pdf, print};
///
/// fn receipt(items: &[(String, String)]) -> Element<Static> {
///     let rows = items.iter().map(|(name, price)| {
///         row![text(name.clone()), spacer(), text(price.clone())].into_element()
///     });
///     col![text(Text::data("Receipt")).heading(), col(rows)].into_element()
/// }
///
/// let items = vec![("Tea".to_owned(), "2.50".to_owned())];
/// let job = print::View::new(move |_: &Paper| receipt(&items));
/// assert!(pdf::write(&job, &Paper::A4)?.starts_with(b"%PDF"));
/// # Ok::<(), pdf::Error>(())
/// ```
pub struct View {
    make: Make,
    name: Text,
    /// Which of the views on a thread is this job's.
    number: u64,
    pages: RefCell<Option<Pages>>,
}

/// Builds the view for a paper.
type Make = Box<dyn Fn(&Paper) -> Element<Static> + Send>;

/// How the view goes onto pages of one paper.
#[derive(Clone, Debug)]
struct Pages {
    room: [u64; 3],
    /// How wide it is laid out, in logical pixels.
    width: f64,
    /// How large a logical pixel of it is on the page, in the job's points.
    scale: f64,
    /// How much of its own size that is.
    shrunk: f64,
    /// Where each page begins, from the view's top.
    starts: Vec<f64>,
    height: f64,
}

/// A view as a thread keeps it: the job's number, the room it is for, and
/// the view.
type Kept = (u64, [u64; 3], Rc<Apart>);

thread_local! {
    /// The first picture that was missing from a page drawn on this thread.
    static MISSING: RefCell<Option<String>> = const { RefCell::new(None) };

    /// The view this thread draws pages of, while it draws several.
    static KEPT: RefCell<Option<Option<Kept>>> = const { RefCell::new(None) };
}

/// Runs `work`, which draws pages one after another, and keeps the view they
/// are of laid out in the meantime.
pub(super) fn keeping<R>(work: impl FnOnce() -> R) -> R {
    /// Lets the view go when the work ends or panics.
    struct Ends;
    impl Drop for Ends {
        fn drop(&mut self) {
            KEPT.set(None);
        }
    }
    KEPT.set(Some(None));
    MISSING.set(None);
    let _ends = Ends;
    work()
}

/// The name of a picture that was missing from a page drawn since
/// [`keeping`] began on this thread.
pub(super) fn missing() -> Option<String> {
    MISSING.take()
}

impl View {
    /// The view that `make` builds for the paper it is given.
    /// [`Paper::size`] and [`Paper::printable`] are in the view's own
    /// logical pixels there, 96 to the inch.
    #[must_use]
    pub fn new<E: IntoElement<Static>>(make: impl Fn(&Paper) -> E + Send + 'static) -> View {
        static NUMBERS: AtomicU64 = AtomicU64::new(0);
        View {
            make: Box::new(move |paper| make(paper).into_element()),
            name: Text::data(""),
            number: NUMBERS.fetch_add(1, Ordering::Relaxed),
            pages: RefCell::new(None),
        }
    }

    /// The name the PDF has as its title, in place of the window's title.
    #[must_use]
    pub fn name(mut self, name: impl Into<Text>) -> View {
        self.name = name.into();
        self
    }

    /// The view laid out `width` wide, or as wide as `paper` is.
    fn lay_out(&self, width: Option<f64>, paper: &Paper) -> Rc<Apart> {
        let in_pixels = paper.clone().scaled(paper.scale() * PIXEL);
        let width = width.unwrap_or_else(|| in_pixels.printable().width());
        let kit = paper.kit();
        kit.enter();
        // A page waits for every picture: what is on it does not depend on
        // how fast the computer is.
        let mut env = still_env(&kit, Some(Scheme::Light), None);
        // The scale its pictures are decoded at and its text is set at.
        env.scale = dukui_pdf::SCALE;
        let view = (self.make)(&in_pixels);
        Rc::new(Apart::new(env, &view.node, Constraints::width(width)))
    }

    /// The view and its pages on `paper`.
    fn laid(&self, paper: &Paper) -> (Rc<Apart>, Pages) {
        let room = paper.room();
        let kept = KEPT.with_borrow(|kept| match kept {
            Some(Some((number, of, view))) if (*number, of) == (self.number, &room) => {
                Some(Rc::clone(view))
            }
            _ => None,
        });
        let known = self.pages.borrow().clone().filter(|pages| pages.room == room);
        let (view, pages) = match (kept, known) {
            (Some(view), Some(pages)) => return (view, pages),
            (None, Some(pages)) => (self.lay_out(Some(pages.width), paper), pages),
            (_, None) => self.parted(paper),
        };
        *self.pages.borrow_mut() = Some(pages.clone());
        KEPT.with_borrow_mut(|kept| {
            if let Some(kept) = kept {
                *kept = Some((self.number, room, Rc::clone(&view)));
            }
        });
        (view, pages)
    }

    /// Lays the view out for `paper` and finds its pages.
    fn parted(&self, paper: &Paper) -> (Rc<Apart>, Pages) {
        let area = paper.printable().size;
        let room = area.width / PIXEL;
        let mut view = self.lay_out(None, paper);
        // Laid out wider, it may want more room again: text beside a picture
        // that did not fit wraps in another place.
        let mut width = room;
        for _ in 0..3 {
            let wanted = view.wanted_width().min(room / SMALLEST);
            if wanted <= width + 1.0 {
                break;
            }
            width = wanted.ceil();
            view = self.lay_out(Some(width), paper);
        }
        let shrunk = room / width;
        let scale = PIXEL * shrunk;
        let height = area.height / scale;
        let starts = view.cut(height);
        (view, Pages { room: paper.room(), width, scale, shrunk, starts, height })
    }
}

impl PrintJob for View {
    fn name(&self) -> Text {
        self.name.clone()
    }

    fn pages(&self, paper: &Paper) -> usize {
        self.laid(paper).1.starts.len()
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let (view, pages) = self.laid(paper);
        let Some(start) = pages.starts.get(page).copied() else { return };
        let end = pages.starts.get(page + 1).copied();
        let end = end.unwrap_or(view.size().height).min(start + pages.height);
        let area = paper.printable();
        let onto = Transform::translate(Vector::new(0.0, -start))
            .then(&Transform::scale(pages.scale))
            .then(&Transform::translate(Vector::new(area.left(), area.top())));
        painter.transform(onto, |painter| {
            // What an element draws past its edge, such as its shadow, shows
            // in the margins beside it, and not where another page begins.
            let beside = area.left() / pages.scale;
            let shown = Rect::new(
                Point::new(-beside, start),
                Size::new(pages.width + 2.0 * beside, end - start),
            );
            painter.only(shown, |painter| view.paint(Point::new(0.0, 0.0), painter));
        });
        if let Some(name) = view.missing() {
            MISSING.with_borrow_mut(|missing| {
                missing.get_or_insert(name);
            });
        }
    }

    fn numbered(&self) -> bool {
        true
    }

    fn shrinks_to(&self, paper: &Paper) -> f64 {
        self.laid(paper).1.shrunk
    }
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View").field("name", &self.name).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::iter;
    use std::time::{Duration, Instant};

    use dukui_pdf::read::Pdf;

    use super::View;
    use crate::image::{Alpha, Draw, Drawer};
    use crate::pdf;
    use crate::prelude::*;
    use crate::print::{Next, Printing};
    use crate::render::Static;

    fn read(job: &View, paper: &Paper) -> Pdf {
        Pdf::read(&pdf::write(job, paper).expect("the view is written"))
    }

    fn words(words: String) -> Element<Static> {
        text(words).into_element()
    }

    /// A row with a name and a number as an order has them.
    fn order(number: usize) -> Element<Static> {
        row![text(format!("Order {number}")), spacer(), text((number * 3).to_string())]
            .padding(Space::Related)
            .into_element()
    }

    fn orders(count: usize) -> View {
        View::new(move |_: &Paper| {
            col![text(Text::data("Orders")).heading(), col((1..=count).map(order))]
        })
    }

    #[test]
    fn rows_go_on_over_the_pages_whole_and_each_is_on_one() {
        let job = orders(100);
        let file = read(&job, &Paper::LETTER);
        assert_eq!(file.pages(), job.pages(&Paper::LETTER));
        assert!(file.pages() > 2);
        let mut read = Vec::new();
        for page in 0..file.pages() {
            let mut lines = file.lines(page);
            assert_eq!(lines.pop(), Some((page + 1).to_string()));
            if page == 0 {
                assert_eq!(lines.remove(0), "Orders");
            }
            assert_eq!(lines.len() % 2, 0, "both ends of a row are on one page");
            read.extend(lines);
        }
        let rows: Vec<String> = (1..=100)
            .flat_map(|number: usize| [format!("Order {number}"), (number * 3).to_string()])
            .collect();
        assert_eq!(read, rows);
        assert_eq!(file.headings(), ["Orders"]);
    }

    #[test]
    fn a_paragraph_is_parted_between_lines_and_what_stays_together_is_not() {
        let long = "word ".repeat(400);
        let whole = long.clone();
        let parted = View::new(move |_: &Paper| {
            col((0..4).map(|_| words(long.clone()).padding(Space::Related)))
        });
        let kept = View::new(move |_: &Paper| {
            col((0..4).map(|_| words(whole.clone()).padding(Space::Related).keep_together()))
        });
        let paper = Paper::LETTER.page_numbers(false);
        let (parted, kept) = (read(&parted, &paper), read(&kept, &paper));
        let on = |file: &Pdf| -> Vec<usize> {
            (0..file.pages())
                .map(|page| file.lines(page).join(" ").split_whitespace().count())
                .collect()
        };
        assert_eq!(on(&parted).iter().sum::<usize>(), 1600);
        assert!(on(&parted)[0] % 400 > 0, "{:?}", on(&parted));
        assert!(on(&kept).iter().all(|words| words % 400 == 0), "{:?}", on(&kept));
        assert_eq!(on(&kept).iter().sum::<usize>(), 1600);
    }

    #[test]
    fn a_view_wider_than_the_paper_is_made_smaller_and_says_so() {
        let job = View::new(|paper: &Paper| {
            let narrow = paper.printable().width() < 700.0;
            assert!(narrow, "the printable area is told in logical pixels");
            col![words("Wide".to_owned()).width(Length::Fixed(1248.0)), words("Below".to_owned())]
        });
        let share = job.shrinks_to(&Paper::LETTER);
        assert!((share - 0.5).abs() < 0.01, "{share}");
        assert_eq!(read(&job, &Paper::LETTER).lines(0), ["Wide", "Below", "1"]);
        assert!((orders(3).shrinks_to(&Paper::LETTER) - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_same_view_gives_the_same_file() {
        let paper = Paper::A4;
        assert_eq!(pdf::write(&orders(60), &paper), pdf::write(&orders(60), &paper));
    }

    #[test]
    fn twenty_pages_of_a_view_are_written_quickly() {
        let job = orders(620);
        let began = Instant::now();
        let file = pdf::write(&job, &Paper::LETTER).expect("the view is written");
        let took = began.elapsed();
        assert!(Pdf::read(&file).pages() >= 20, "{}", Pdf::read(&file).pages());
        // The limit is for a release build; a test's own is many times slower.
        let limit = Duration::from_millis(if cfg!(debug_assertions) { 10_000 } else { 500 });
        assert!(took < limit, "{took:?}");
    }

    /// A picture that takes as long to be read as a large photo on a slow
    /// computer.
    #[derive(Debug)]
    struct Slow(&'static str);

    impl Draw for Slow {
        fn key(&self) -> &str {
            self.0
        }

        fn size(&self) -> (u16, u16) {
            (40, 30)
        }

        fn drawer(&self) -> Drawer {
            Box::new(|width, height| {
                std::thread::sleep(Duration::from_millis(2600));
                let pixels = vec![255; usize::from(width) * usize::from(height) * 4];
                Image::new(width, height, pixels, Alpha::Premultiplied).expect("the sides agree")
            })
        }
    }

    #[test]
    fn every_picture_is_on_paper_however_long_it_takes_to_be_read() {
        let job = View::new(|_: &Paper| {
            let shown = |name| image(ImageSource::drawn(Slow(name)), Text::data(name));
            col![shown("one"), shown("two"), shown("three")]
        });
        assert_eq!(read(&job, &Paper::LETTER).drawn(0).1, 3);
    }

    #[test]
    fn a_picture_that_cannot_be_read_is_an_error_that_names_it() {
        let job = View::new(|_: &Paper| {
            col![words("Before".to_owned()), image(ImageSource::asset("lake"), Text::data("Lake"))]
        });
        let error = pdf::write(&job, &Paper::LETTER).expect_err("a page would have a gap");
        assert!(error.to_string().contains("lake"), "{error}");
    }

    #[test]
    fn a_picture_that_cannot_be_read_ends_only_the_pages_that_it_is_missing_from() {
        let lake = || image(ImageSource::asset("lake"), Text::data("Lake"));
        let job = View::new(move |_: &Paper| {
            let orders = col((1..=60).map(order));
            col![orders, lake()]
        });
        let paper = Paper::LETTER;
        assert!(job.pages(&paper) > 1);
        let first = Printing {
            pages: Some(iter::once(1..=1).collect()),
            ..Printing::whole(paper.clone().supplied())
        };
        let written = first.write(&job, "Orders".to_owned(), |_, _| Next::Sheet);
        assert_eq!(Pdf::read(&written.expect("the page is whole").expect("it is made")).pages(), 1);
        assert!(pdf::write(&job, &paper).is_err());

        // A view that has words for it has them on the page.
        let job = View::new(move |_: &Paper| {
            let gone = |_: &crate::image::ImageFailure| words("No picture".to_owned());
            col![words("Before".to_owned()), lake().failed(gone)]
        });
        assert_eq!(read(&job, &paper).lines(0), ["Before", "No picture", "1"]);
    }

    #[test]
    fn a_job_of_pages_goes_from_thread_to_thread() {
        let job: Box<dyn PrintJob> = Box::new(orders(40).name(Text::data("Orders")));
        let pages = std::thread::spawn(move || job.pages(&Paper::A4)).join().expect("it counts");
        assert!(pages > 1);
    }
}
