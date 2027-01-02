// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A search through a text, a window of it at a time.
//!
//! A document is a rope, whose pieces a match may lie across, so the
//! search copies [`WINDOW`] bytes of it and what comes after them into one
//! buffer it uses again, and takes the matches that start in the window. It
//! goes through a text in one piece in the same way ([`Searched`]).
//! What comes after is as long as the longest match can be. Where a pattern
//! has no longest one, it is [`AFTER`] bytes, and grows while a match that
//! began in the window is not over at the buffer's end, up to
//! [`MOST_AFTER`]; past that the search says that it may have missed one.
//! The letters beside a window are in the buffer too, and outside what is
//! searched, for what a pattern says of a word's or a line's edge.
//!
//! [`Search::run`] can stop after any match and go on later, so a search
//! starts on the UI thread and a long one goes on in [`Looking`], on the
//! pool. When a match near a window's edge is missing, look at
//! `Search::window`.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use regex_automata::meta::{Cache, Regex};
use regex_automata::util::interpolate;
use regex_automata::{Anchored, Input};
use ropey::Rope;

use super::query::{Longest, Pattern};
use crate::Priority;
use crate::pool::{self, JobId};

/// How long the UI thread searches before the pool goes on.
const SOON: Duration = Duration::from_millis(4);

/// The size of a text, in bytes, that is searched to its first [`FEW`]
/// matches whatever the clock says: that much is quick with any pattern, so
/// a small text gives the same answer on a busy computer, and in a test.
const SMALL: usize = 64 << 10;
const FEW: usize = 100;

/// How much of the document is searched at once, in bytes: enough that the
/// copy and the start of a search count for little, and little enough to
/// stop soon.
const WINDOW: usize = 1 << 20;

/// How far past its window a match of any length is looked for at first.
const AFTER: usize = 64 << 10;

/// How long a match of any length can be, which bounds what is copied for
/// one. The find bar says this number (`dukui-find-missed`).
const MOST_AFTER: usize = 16 << 20;

/// How many matches are kept: more than anyone goes through, and few enough
/// to hold and to mark.
const MOST: usize = 1_000_000;

/// How many matches are handed over at once at most.
const HANDED: usize = 1000;

/// The bytes beside a match that a pattern may ask about: one letter.
const BESIDE: usize = 4;

/// A text that a search goes through.
pub(in crate::controls) trait Searched: Send + 'static {
    /// The last character boundary at or before the byte `at`.
    fn floor(&self, at: usize) -> usize;

    /// Puts the bytes `range` in `into`, in place of what is there.
    fn copy(&self, range: Range<usize>, into: &mut Vec<u8>);
}

impl Searched for Rope {
    fn floor(&self, at: usize) -> usize {
        self.char_to_byte(self.byte_to_char(at.min(self.len_bytes())))
    }

    fn copy(&self, range: Range<usize>, into: &mut Vec<u8>) {
        into.clear();
        self.byte_slice(range).chunks().for_each(|chunk| into.extend_from_slice(chunk.as_bytes()));
    }
}

/// A search on its way through a text.
pub(in crate::controls) struct Search<T> {
    text: T,
    pattern: Pattern,
    cache: Cache,
    /// The cache of the pattern for a part of a text, when there is one.
    cut_cache: Option<Cache>,
    /// Where it still has to look.
    left: Range<usize>,
    /// Where the last match ended: an empty one does not follow there.
    last: Option<usize>,
    /// How many matches it found.
    count: usize,
    /// Whether a match may have been missed, as it is too long.
    missed: bool,
    buffer: Vec<u8>,
}

/// What a search that is through leaves out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::controls) struct LeftOut {
    /// The matches past the most it keeps.
    pub(in crate::controls) many: bool,
    /// Matches longer than it looks for.
    pub(in crate::controls) long: bool,
}

impl<T: Searched> Search<T> {
    pub(in crate::controls) fn new(text: T, pattern: Pattern, within: Range<usize>) -> Search<T> {
        let left = text.floor(within.start)..text.floor(within.end);
        let cache = pattern.regex.create_cache();
        let cut_cache = match &pattern.longest {
            Longest::Bytes(_) => None,
            Longest::Any(cut) => Some(cut.create_cache()),
        };
        let buffer = Vec::new();
        Search {
            text,
            pattern,
            cache,
            cut_cache,
            left,
            last: None,
            count: 0,
            missed: false,
            buffer,
        }
    }

    /// Looks on while `goes_on`, and puts what it finds in `found`. Returns
    /// whether it is through.
    pub(in crate::controls) fn run(
        &mut self,
        found: &mut Vec<Range<usize>>,
        goes_on: &mut dyn FnMut(&mut Vec<Range<usize>>) -> bool,
    ) -> bool {
        while !self.is_through() {
            if !goes_on(found) {
                return false;
            }
            self.window(found, goes_on);
        }
        true
    }

    fn is_through(&self) -> bool {
        self.left.start > self.left.end || self.count >= MOST
    }

    pub(in crate::controls) fn left_out(&self) -> LeftOut {
        LeftOut { many: self.count >= MOST, long: self.missed }
    }

    /// The next match in the bytes `span` of the buffer. Where the document
    /// goes on after them, `is_cut`, one that is not over at their end is
    /// found up to there.
    fn next(&mut self, span: Range<usize>, is_cut: bool) -> Option<Range<usize>> {
        let found = match (&self.pattern.longest, &mut self.cut_cache) {
            (Longest::Any(cut), Some(cache)) if is_cut => {
                // The pattern asks for the end of what it is given.
                let input = Input::new(&self.buffer[..span.end]).span(span);
                cut.search_with(cache, &input)
            }
            _ => {
                let input = Input::new(&self.buffer).span(span);
                self.pattern.regex.search_with(&mut self.cache, &input)
            }
        };
        found.map(|found| found.range())
    }

    /// Looks in the next window, until it is through with it or no longer
    /// `goes_on`.
    fn window(
        &mut self,
        found: &mut Vec<Range<usize>>,
        goes_on: &mut dyn FnMut(&mut Vec<Range<usize>>) -> bool,
    ) {
        let limit = self.left.end;
        let mut end = self.text.floor(self.left.start.saturating_add(WINDOW).min(limit));
        let mut after = match self.pattern.longest {
            Longest::Bytes(bytes) => bytes,
            Longest::Any(_) => AFTER,
        };
        let mut gave_up = false;
        'grown: loop {
            let from = self.text.floor(self.left.start.saturating_sub(BESIDE));
            let until = self.text.floor(end.saturating_add(after).min(limit));
            self.text.copy(from..self.text.floor(until + BESIDE), &mut self.buffer);
            let is_cut = until < limit && !gave_up;
            loop {
                let next = self.next(self.left.start - from..until - from, is_cut);
                let next = next.map(|next| next.start + from..next.end + from);
                let next = next.filter(|next| next.start < end || end >= limit);
                let Some(next) = next else { break };
                if is_cut && next.end == until && matches!(self.pattern.longest, Longest::Any(_)) {
                    if after < MOST_AFTER {
                        after *= 4;
                        if !goes_on(found) {
                            return;
                        }
                    } else {
                        // All of what was copied for it is searched for what
                        // else is there, so that a document of such matches
                        // is copied little more than once.
                        self.missed = true;
                        gave_up = true;
                        end = self.text.floor(until - AFTER);
                        after = AFTER;
                    }
                    continue 'grown;
                }
                self.left.start = next.end;
                if next.is_empty() {
                    let into = next.start - from;
                    let letter = self.buffer[into..]
                        .iter()
                        .skip(1)
                        .take_while(|byte| (0x80..0xC0).contains(*byte));
                    let wide = 1 + letter.count();
                    self.left.start = next.start + wide;
                    let parts = &self.buffer[into.saturating_sub(1)..];
                    if self.last == Some(next.start) || (into > 0 && parts.starts_with(b"\r\n")) {
                        if self.is_through() {
                            return;
                        }
                        continue;
                    }
                }
                self.last = Some(next.end);
                self.count += 1;
                found.push(next);
                if self.is_through() || !goes_on(found) {
                    return;
                }
            }
            break;
        }
        // The end of the document is looked at once.
        self.left.start = if end >= limit { limit + 1 } else { end.max(self.left.start) };
    }
}

/// Whether `find` is a match in `rope`.
pub(in crate::controls::field) fn matches(rope: &Rope, regex: &Regex, find: &Range<usize>) -> bool {
    let from = rope.floor(find.start.saturating_sub(BESIDE));
    let mut buffer = Vec::new();
    rope.copy(from..rope.floor(find.end + BESIDE), &mut buffer);
    let span = find.start - from..find.end - from;
    let input = Input::new(&buffer).span(span.clone()).anchored(Anchored::Yes);
    regex.search(&input).is_some_and(|found| found.range() == span)
}

/// What `with` says to put in place of `find`: `$1` and `$name` are what
/// the groups of the pattern found there.
pub(in crate::controls::field) fn replacement(
    rope: &Rope,
    regex: &Regex,
    find: &Range<usize>,
    with: &str,
) -> String {
    let from = rope.floor(find.start.saturating_sub(BESIDE));
    let mut buffer = Vec::new();
    rope.copy(from..rope.floor(find.end + BESIDE), &mut buffer);
    let input =
        Input::new(&buffer).span(find.start - from..find.end - from).anchored(Anchored::Yes);
    let mut groups = regex.create_captures();
    regex.search_captures(&input, &mut groups);
    let mut text = String::new();
    interpolate::string(
        with,
        |group, text| {
            let bytes = groups.get_group(group).and_then(|span| buffer.get(span.range()));
            text.push_str(bytes.and_then(|bytes| std::str::from_utf8(bytes).ok()).unwrap_or(""));
        },
        |name| groups.group_info().to_index(groups.pattern()?, name),
        &mut text,
    );
    text
}

/// Says whether the UI thread searches a text of `len` bytes on, for the
/// little while that it does.
pub(in crate::controls) fn for_a_moment(len: usize) -> impl FnMut(&mut Vec<Range<usize>>) -> bool {
    let (is_small, until) = (len <= SMALL, Instant::now() + SOON);
    move |found| (is_small && found.len() < FEW) || Instant::now() < until
}

/// What a search on the pool found and has not handed over.
pub(in crate::controls) struct News<F> {
    pub(in crate::controls) found: Vec<F>,
    /// What it left out, once it is through.
    pub(in crate::controls) through: Option<LeftOut>,
}

impl<F> Default for News<F> {
    fn default() -> News<F> {
        News { found: Vec::new(), through: None }
    }
}

/// Where a search on the pool tells of what it found, and hears whether anyone
/// still wants it.
pub(in crate::controls) struct Told<F> {
    stop: Arc<AtomicBool>,
    news: Arc<Mutex<News<F>>>,
}

impl<F> Told<F> {
    /// Hands over what was `found`, and with `through` that it was the last.
    pub(in crate::controls) fn hand_over(&self, found: &mut Vec<F>, through: Option<LeftOut>) {
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        news.found.append(found);
        news.through = through;
    }

    pub(in crate::controls) fn is_wanted(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }
}

/// A search on the pool, which ends when this is dropped.
pub(in crate::controls) struct Looking<F> {
    stop: Arc<AtomicBool>,
    news: Arc<Mutex<News<F>>>,
    job: JobId,
}

impl Looking<Range<usize>> {
    /// Has the pool go on with `search`.
    pub(in crate::controls::field) fn start(mut search: Search<Rope>) -> Looking<Range<usize>> {
        Looking::on_pool(move |told| {
            let mut found = Vec::new();
            let mut count = 0_usize;
            let through = search.run(&mut found, &mut |found| {
                // A window's start finds nothing new, and is when to hand
                // over.
                if found.len() >= HANDED || found.len() == count {
                    told.hand_over(found, None);
                }
                count = found.len();
                told.is_wanted()
            });
            if through {
                told.hand_over(&mut found, Some(search.left_out()));
            }
        })
    }
}

impl<F: Send + 'static> Looking<F> {
    /// Has the pool do `search`.
    pub(in crate::controls) fn on_pool(
        search: impl FnOnce(&Told<F>) + Send + 'static,
    ) -> Looking<F> {
        let (stop, news) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::default()));
        let told = Told { stop: Arc::clone(&stop), news: Arc::clone(&news) };
        let job = pool::pools().cpu.push(
            Priority::UserInitiated,
            (),
            false,
            Box::new(move || search(&told)),
        );
        Looking { stop, news, job }
    }

    /// What it found since it was last asked.
    pub(in crate::controls) fn news(&self) -> News<F> {
        std::mem::take(&mut *self.news.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl<F> Drop for Looking<F> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        pool::pools().cpu.withdraw(&[self.job]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::query::Query;
    use super::*;

    fn regex(pattern: &str) -> Pattern {
        let query = Query { words: pattern.to_owned(), pattern: true, ..Query::default() };
        query.compile().expect("the pattern is right")
    }

    /// The one match of `pattern`.
    fn only(text: &str, pattern: &str, within: Range<usize>) -> Range<usize> {
        let found = all(text, pattern, within);
        assert_eq!(found.len(), 1);
        found[0].clone()
    }

    fn all(text: &str, pattern: &str, within: Range<usize>) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut search = Search::new(Rope::from_str(text), regex(pattern), within);
        assert!(search.run(&mut found, &mut |_| true));
        found
    }

    #[test]
    fn windows_find_what_the_whole_text_has() {
        let mut text = String::new();
        let mut seed = 7_u32;
        while text.len() < 2 * WINDOW + WINDOW / 2 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let words = ["one ", "zwölf ", "\n", "three_4 ", "\r\n", "a", "=", "日本 ", "\n\n"];
            text.push_str(words[(seed >> 16) as usize % words.len()]);
        }
        for pattern in [r"\bone\b", r"zwölf\s+three", r"^\w+", r"[^=]+=", "=$", r"\n+", "^|_4"] {
            let whole = regex(pattern).regex;
            let expected: Vec<Range<usize>> = whole
                .find_iter(&text)
                .map(|found| found.range())
                // An empty match does not come between the two of a line break.
                .filter(|at| {
                    let cut = at.start > 0 && text.as_bytes()[at.start - 1..].starts_with(b"\r\n");
                    !at.is_empty() || !cut
                })
                .collect();
            assert!(!expected.is_empty());
            let found = all(&text, pattern, 0..text.len());
            assert_eq!(found.len(), expected.len(), "{pattern}");
            assert!(found == expected, "{pattern}");
        }
    }

    #[test]
    fn a_match_longer_than_what_is_copied_is_found_whole() {
        let text = format!("x{}y", "a".repeat(WINDOW + 3 * AFTER));
        assert_eq!(only(&text, "a+", 0..text.len()), 1..text.len() - 1);
    }

    /// Quoted text of `long` bytes that starts in one window, and a short
    /// one after it.
    fn quoted(long: usize) -> (String, [Range<usize>; 2]) {
        let text = format!("a \"{}\" b \"c\"", "x y".repeat(long / 3));
        let end = 2 + text[3..].find('"').expect("it is closed") + 2;
        (text, [2..end, end + 3..end + 6])
    }

    #[test]
    fn a_match_that_is_none_until_its_far_end_is_found() {
        let (text, finds) = quoted(3 * WINDOW);
        assert_eq!(all(&text, "\"[^\"]*\"", 0..text.len()), finds);
        // A quote alone is a match only where no other closes it.
        assert_eq!(all(&text, "\"[^\"]*\"|\"", 0..text.len()), finds);
    }

    #[test]
    fn a_match_that_is_too_long_is_said_to_be_missed() {
        let (text, finds) = quoted(MOST_AFTER + 2 * WINDOW);
        let mut found = Vec::new();
        let mut search = Search::new(Rope::from_str(&text), regex("\"x[^\"]*\"| b"), 0..text.len());
        assert!(search.run(&mut found, &mut |_| true));
        let b = finds[0].end;
        assert_eq!((found.len(), &found[0]), (1, &(b..b + 2)));
        assert_eq!(search.left_out(), LeftOut { many: false, long: true });
    }

    #[test]
    fn only_the_part_asked_for_is_searched_and_what_is_beside_it_counts() {
        let text = "cat concat cat";
        assert_eq!(all(text, "cat", 1..14), [7..10, 11..14]);
        assert_eq!(only(text, r"\bcat", 7..14), 11..14, "the letter before the part counts");
        assert!(all(text, "cat$", 0..10).is_empty(), "the part's end is not the line's");
        assert_eq!(only(text, "$", 0..14), 14..14);
        assert_eq!(only("", "^", 0..0), 0..0);
    }

    #[test]
    fn a_stopped_search_goes_on_where_it_stopped() {
        let text = "ab ".repeat(100);
        let mut search = Search::new(Rope::from_str(&text), regex("ab"), 0..text.len());
        let mut found = Vec::new();
        assert!(!search.run(&mut found, &mut |found| found.len() < 10));
        assert_eq!(found.len(), 10);
        assert!(search.run(&mut found, &mut |_| true));
        assert_eq!(found.len(), 100);
        assert!(found.windows(2).all(|pair| pair[0].end < pair[1].start));
    }

    #[test]
    fn the_pool_finds_the_rest() {
        let text = "ab ".repeat(200_000);
        let search = Search::new(Rope::from_str(&text), regex("ab"), 0..text.len());
        let looking = Looking::start(search);
        let mut found = Vec::new();
        loop {
            let news = looking.news();
            found.extend(news.found);
            if let Some(left_out) = news.through {
                assert_eq!(left_out, LeftOut::default());
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(found.len(), 200_000);
    }

    #[test]
    fn a_replacement_takes_what_the_groups_found() {
        let rope = Rope::from_str("size = 12;");
        let regex = regex(r"(?P<name>\w+) = (\d+)\b");
        assert_eq!(replacement(&rope, &regex.regex, &(0..9), "$2: ${name}_$$ $9"), "12: size_$ ");
    }
}
