// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of a whole text that nobody edits, as one answer: for a text
//! that an app compares, prints or shows for a moment, which needs no
//! [`Highlighter`] of its own to keep.

use std::mem;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use dukui::{Decoration, Decorations, TextDocument};
use dukui_code_protocol::{Language, SPANS_MAX, Span};

use crate::link::Link;
use crate::reading::color;
use crate::{Highlighter, State, locked};

/// The colors of all of `document`, in the language of the file `name`, or
/// else the one that its first line names. It is a task for `cx.spawn`,
/// whose end is what an editor or a side of a
/// [`diff_editor`](dukui::diff_editor) takes:
///
/// ```
/// use dukui::prelude::*;
/// use dukui::TextDocument;
/// use dukui_code::colors;
///
/// # #[derive(Commands)]
/// # enum Command { #[command(internal)] Colored(Carried<Decorations>) }
/// struct Page {
///     text: TextDocument,
///     colors: Decorations,
/// }
///
/// impl Page {
///     fn color(&self, cx: &mut Cx<Page>) {
///         cx.spawn(colors("src/main.rs", &self.text), Command::Colored);
///     }
/// }
/// # impl Component for Page {
/// #     type Command = Command;
/// #     fn view(&self) -> Element<Command> { Element::empty() }
/// #     fn run(&mut self, command: Command, _cx: &mut Cx<Page>) {
/// #         let Command::Colored(colors) = command;
/// #         self.colors = colors.into_inner();
/// #     }
/// # }
/// ```
///
/// Nothing is asked before the task runs, and the parser forgets the text
/// when the task ends or is canceled, as it is with the component that began
/// it. All texts that an app has at a time are one parser's.
///
/// What has no colors is plain in the answer, which always comes: a text in
/// no language that has a parser, one longer than [`LARGE`](crate::LARGE),
/// one that takes too long to read, and every text where there is no
/// coded(8). Whether the same text would have colors another time is not
/// said; a [`Highlighter`] says why one is plain.
pub fn colors(
    name: &str,
    document: &TextDocument,
) -> impl Future<Output = Decorations> + Send + use<> {
    Once::new(Link::of_app, name, document)
}

/// How much is asked for at a time. A parser works on each answer for some
/// tenths of a second and does not say what it did not come to, so this is
/// little enough for a slow machine in that time. It has no more spans than
/// fit in an answer either.
const PART: usize = 32 << 10;
const _: () = assert!(PART <= SPANS_MAX);

pub(crate) struct Once {
    document: TextDocument,
    /// None once nothing more is to be asked.
    reader: Option<Highlighter>,
    /// Who waits for the answer.
    waits: Arc<Mutex<Waker>>,
    /// How far the colors are known.
    known: usize,
    spans: Vec<Span>,
}

impl Once {
    pub(crate) fn new(
        link: impl FnOnce() -> Arc<Link>,
        name: &str,
        document: &TextDocument,
    ) -> Once {
        let waits = Arc::new(Mutex::new(Waker::noop().clone()));
        let first_line = document.line(0).unwrap_or_default();
        let language = Language::for_file(name, &first_line).filter(|_| !document.is_empty());
        let reader = language.map(|language| {
            let waits = Arc::clone(&waits);
            Highlighter::with(link(), language, document).on_answer(move || {
                let waits = locked(&waits).clone();
                waits.wake();
            })
        });
        let document = document.clone();
        Once { document, reader, waits, known: 0, spans: Vec::new() }
    }

    /// Takes in what is known, part after part, and says whether that is all.
    fn look(&mut self) -> bool {
        let Some(reader) = &self.reader else { return true };
        while self.known < self.document.len() {
            let end = self.document.len().min(self.known + PART);
            let part = reader.part(self.known..end);
            if matches!(reader.state(), State::Plain(_)) {
                return true;
            }
            let Some(spans) = part else { return false };
            let mut spans = spans.into_iter().peekable();
            // A comment or a string may go on from part to part.
            if let (Some(last), Some(next)) = (self.spans.last_mut(), spans.peek())
                && last.range.end == next.range.start
                && last.token == next.token
            {
                last.range.end = next.range.end;
                spans.next();
            }
            self.spans.extend(spans);
            self.known = end;
        }
        true
    }
}

impl Future for Once {
    type Output = Decorations;

    fn poll(mut self: Pin<&mut Once>, cx: &mut Context<'_>) -> Poll<Decorations> {
        locked(&self.waits).clone_from(cx.waker());
        if !self.look() {
            return Poll::Pending;
        }
        self.reader = None;
        let spans = mem::take(&mut self.spans).into_iter();
        let colored =
            spans.filter_map(|span| Some(Decoration::new(span.range).color(color(span.token)?)));
        Poll::Ready(Decorations::new(&self.document, colored))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_in_no_language_is_plain_at_once_and_asks_nobody() {
        let asked = || -> Arc<Link> { panic!("it has nothing to ask") };
        for (name, text) in [("plan.txt", "Dear Ada,"), ("main.rs", "")] {
            let document = TextDocument::from(text);
            let once = Once::new(asked, name, &document);
            let mut once = std::pin::pin!(once);
            let polled = once.as_mut().poll(&mut Context::from_waker(Waker::noop()));
            assert_eq!(polled, Poll::Ready(Decorations::new(&document, [])), "{name}");
        }
    }
}
