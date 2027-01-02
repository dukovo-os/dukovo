// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of code, for an app that shows some (ADR 1358).
//!
//! A [`Highlighter`] is made of a text and its language. The app tells it of
//! each change, and asks it for the [`Span`]s of what it shows whenever it
//! draws. The answer is what is known at that moment: the code is read by a
//! parser that coded(8) starts for the app, in a process that holds nothing
//! else, and a thread of the app's talks with it, so no question waits.
//! Until the parser has answered, each color stays at its word.
//!
//! ```
//! use dukui::{Edit, TextDocument};
//! use dukui_code::{Highlighter, Language};
//!
//! let mut document = TextDocument::from("fn main() {}\n");
//! let language = Language::for_file("main.rs", "").unwrap();
//! let colors = Highlighter::new(language, &document).on_answer(|| println!("Draw again"));
//! let shown = colors.spans(0..document.len());
//! document.apply(Edit::replace(3..7, "start"))?;
//! colors.changed(&document);
//! # drop(shown);
//! # Ok::<(), dukui::document::EditError>(())
//! ```
//!
//! A text that nobody edits needs none: [`colors`] is a task that ends with
//! the colors of all of it. What a merge has to know of code comes so too:
//! [`structure`] and [`names`] are of one text, and [`merged`] brings three
//! together.
//!
//! A text stays plain where there is no coded, as on another system than
//! Dukovo, and [`Highlighter::state`] says why. A parser that ends takes
//! nothing of the app's with it: the texts are sent to another. Code that
//! stays plain on Dukovo has its reason in coded's log (`log -s coded`).

#![forbid(unsafe_code)]

mod moves;
mod once;
mod reading;
#[cfg_attr(
    not(any(target_os = "linux", target_os = "radix")),
    expect(dead_code, reason = "no parser says anything there")
)]
mod text;
mod whole;

#[cfg(any(target_os = "linux", target_os = "radix"))]
mod link;
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
#[path = "no_link.rs"]
mod link;
#[cfg(any(target_os = "linux", target_os = "radix"))]
mod talk;

use std::ops::Range;
#[cfg(feature = "testing")]
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(feature = "testing")]
use std::time::Duration;

#[cfg(feature = "testing")]
use dukui::Decorations;
use dukui::TextDocument;
#[cfg(feature = "testing")]
use dukui::merging::{Merge, Names, Rules, Structure};
use dukui_code_protocol::{Answer, Question};
pub use dukui_code_protocol::{Around, Language, Span, Token};
pub use once::colors;
pub use reading::CodeColors;
pub use whole::{merged, names, structure};

use crate::link::Link;
use crate::text::Text;

/// From which length on a text is only sent to the parser when the app says
/// so: reading it takes seconds, and its tree hundreds of megabytes.
pub const LARGE: usize = 20 << 20;

/// Whether a text has its colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not yet.
    Waiting,
    /// It has.
    Colored,
    /// It has none, and will not unless something changes.
    Plain(Plain),
}

/// Why a text has no colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Plain {
    /// It is longer than [`LARGE`]. [`Highlighter::color_large`] has it
    /// read all the same.
    Large,
    /// It is longer than a parser takes, or all the app's texts together
    /// are.
    TooLarge,
    /// Reading it took too long.
    TooSlow,
    /// Several parsers ended over it.
    Failing,
    /// There is no coded here, or it has no parser to give. It is asked
    /// again after a minute.
    NoService,
}

/// Where the parsers come from.
#[derive(Clone)]
#[cfg(feature = "testing")]
pub struct Service(Arc<Link>);

#[cfg(feature = "testing")]
impl Service {
    /// The coded that listens at `socket`, for a test. A parser stays for half
    /// a second when no text needs it.
    #[must_use]
    pub fn at(socket: &Path) -> Service {
        Service(Link::to(socket, Duration::from_millis(500)))
    }

    /// As [`Highlighter::new`], with a parser from there.
    #[must_use]
    pub fn highlighter(&self, language: Language, document: &TextDocument) -> Highlighter {
        Highlighter::with(Arc::clone(&self.0), language, document)
    }

    /// As [`colors()`], with a parser from there.
    pub fn colors(
        &self,
        name: &str,
        document: &TextDocument,
    ) -> impl Future<Output = Decorations> + Send + use<> {
        once::Once::new(|| Arc::clone(&self.0), name, document)
    }

    /// As [`structure()`], with a parser from there.
    pub fn structure(
        &self,
        name: &str,
        document: &TextDocument,
    ) -> impl Future<Output = Structure> + Send + use<> {
        whole::structure_by(&self.0, name, document)
    }

    /// As [`names()`], with a parser from there.
    pub fn names(
        &self,
        name: &str,
        document: &TextDocument,
    ) -> impl Future<Output = Names> + Send + use<> {
        whole::names_by(&self.0, name, document)
    }

    /// As [`merged()`], with a parser from there.
    pub fn merged(
        &self,
        name: &str,
        texts: [&[u8]; 3],
        rules: &Rules,
    ) -> impl Future<Output = Merge> + Send + use<> {
        whole::merged_by(Arc::clone(&self.0), name, texts, *rules)
    }
}

/// The colors of one text, and what can be folded in it. It never waits, and
/// what it does to a text on the app's thread takes some microseconds. The
/// parser forgets the text when this is dropped.
pub struct Highlighter {
    link: Arc<Link>,
    number: u32,
    text: Arc<Mutex<Text>>,
}

impl Highlighter {
    /// The colors of `document`, which is in `language`. The parser is sent
    /// the text once something is asked.
    #[must_use]
    pub fn new(language: Language, document: &TextDocument) -> Highlighter {
        Highlighter::with(Link::of_app(), language, document)
    }

    fn with(link: Arc<Link>, language: Language, document: &TextDocument) -> Highlighter {
        let text = Arc::new(Mutex::new(Text::new(language, document)));
        let number = link.add(&text);
        Highlighter { link, number, text }
    }

    /// Calls `draw` whenever the text looks different or its
    /// [`state`](Highlighter::state) is another, on a thread that is not the
    /// app's: it wakes the app, which then draws.
    #[must_use]
    pub fn on_answer(self, draw: impl Fn() + Send + Sync + 'static) -> Highlighter {
        locked(&self.text).on_answer = Arc::new(draw);
        self
    }

    /// The text is `document` now. Only what was edited goes to the parser,
    /// if the document knows it ([`TextDocument::edits_since`]).
    pub fn changed(&self, document: &TextDocument) {
        let mut text = locked(&self.text);
        let is_called = text.change(document) && text.wants_parser();
        drop(text);
        self.call(is_called);
    }

    /// Has the text read although it is [`Plain::Large`].
    pub fn color_large(&self) {
        locked(&self.text).want_large();
        self.call(true);
    }

    /// What the text in `range` is made of, as far as it is known, in order
    /// and apart; the rest is plain. The last range that was asked for is
    /// what the parser colors, and at most a megabyte of it, so it is what
    /// shows.
    #[must_use]
    pub fn spans(&self, range: Range<usize>) -> Vec<Span> {
        let (spans, is_called) = locked(&self.text).spans(&range);
        self.call(is_called);
        spans
    }

    /// What `part` of the text is made of, once that is known for good.
    /// Nothing else is asked of the same text beside it.
    fn part(&self, part: Range<usize>) -> Option<Vec<Span>> {
        let (spans, is_called) = locked(&self.text).part(part);
        self.call(is_called);
        spans
    }

    /// What can be folded, in the order of where it starts, each from its
    /// first byte to its last. It is asked for again once nobody has typed
    /// for a moment.
    #[must_use]
    pub fn folds(&self) -> Vec<Range<usize>> {
        let (folds, is_called) = locked(&self.text).folds();
        self.call(is_called);
        folds
    }

    /// The smallest thing with a name that holds all of `range` and more,
    /// and the brackets around it, for the cursor or the selection there.
    /// None until the parser has said it, and after each change.
    #[must_use]
    pub fn around(&self, range: Range<usize>) -> Option<Around> {
        let (around, is_called) = locked(&self.text).around(range);
        self.call(is_called);
        around
    }

    /// The answer to `question` about the text as it is, once.
    fn ask(&self, question: Question) -> Option<Answer> {
        let (answer, is_called) = locked(&self.text).ask(question);
        self.call(is_called);
        answer
    }

    /// Whether the text has its colors, and why not.
    #[must_use]
    pub fn state(&self) -> State {
        locked(&self.text).state()
    }

    /// Has the thread look at the text if `there_is` something for it.
    fn call(&self, there_is: bool) {
        if there_is {
            self.link.call();
        }
    }
}

impl Drop for Highlighter {
    fn drop(&mut self) {
        self.link.remove(self.number);
    }
}

/// What a thread that panicked left is as good as before: every change of a
/// text is whole or none.
fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
