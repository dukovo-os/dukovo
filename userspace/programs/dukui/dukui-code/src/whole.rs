// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is asked of a text as a whole, and the merge of three that is made
//! with the answers.
//!
//! A merge that leaves a place open though both sides added to a list, or
//! that fills one in though the order counts, goes by the tables of
//! code-parser(8): [`structure`] shows what they say of a text.

use std::future::poll_fn;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use dukui::merging::{
    Defined, List, Merge, Names, Proof, Region, Rules, Side, Structure, Structures, TextSoFar,
};
use dukui::par::compute;
use dukui::{Edit, EditKind, TextDocument};
use dukui_code_protocol::{self as protocol, Answer, Language, Question};

use crate::link::Link;
use crate::{Highlighter, State, locked};

/// The lists of `document` and how many errors it has, in the language of the
/// file `name`, or else the one that its first line names.
///
/// It is a task for `cx.spawn`, as [`colors`](crate::colors()) is, but asks as
/// soon as it is made: several that are made before the first is awaited are
/// one parser's, which forgets each text when its task ends or is dropped.
///
/// The answer is empty where there is none: for a text in no language that has
/// a grammar, one with more than 65,536 items in its lists, one that takes too
/// long to read, and every text where there is no coded(8). To bring texts
/// together use [`merged`], which knows that from a text without lists.
pub fn structure(
    name: &str,
    document: &TextDocument,
) -> impl Future<Output = Structure> + Send + use<> {
    structure_by(&Link::of_app(), name, document)
}

pub(crate) fn structure_by(
    link: &Arc<Link>,
    name: &str,
    document: &TextDocument,
) -> impl Future<Output = Structure> + Send + use<> {
    let asked = asked(link, name, document, Question::Structure);
    async { asked.await.and_then(structure_of).unwrap_or_default() }
}

/// The names that `document` defines and uses, for
/// [`names_after`](dukui::merging::names_after), which finds the ones that two
/// sides of a merge do not agree on. What a grammar alone cannot tell apart,
/// such as the methods of two types, counts as used.
///
/// It is a task as [`structure()`] is, and empty where that is, or with more
/// than 131,072 names.
///
/// ```
/// use dukui::TextDocument;
/// use dukui::merging::{Finding, names_after};
/// use dukui_code::names;
///
/// /// What to look at in `src/main.rs` after a merge.
/// async fn findings(texts: [TextDocument; 4]) -> Vec<Finding> {
///     let [base, one, other, result] = texts.map(|text| names("src/main.rs", &text));
///     names_after(&[base.await], &[one.await], &[other.await], &[result.await])
/// }
/// # drop(findings(["fn a() {}"; 4].map(TextDocument::from)));
/// ```
pub fn names(name: &str, document: &TextDocument) -> impl Future<Output = Names> + Send + use<> {
    names_by(&Link::of_app(), name, document)
}

pub(crate) fn names_by(
    link: &Arc<Link>,
    name: &str,
    document: &TextDocument,
) -> impl Future<Output = Names> + Send + use<> {
    let asked = asked(link, name, document, Question::Names);
    let document = document.clone();
    async move {
        match asked.await {
            Some(Answer::Names(Some(told))) => compute(move || names_of(told, &document)).await,
            _ => Names::default(),
        }
    }
}

/// Brings `[base, one, other]` together, three versions of the file `name`, by
/// all of `rules`, those that need a grammar too. Each place that a rule
/// filled in and that brought an error into the result is open again, so the
/// result has no more of them than with one side in each of these places.
///
/// It is a task for `cx.spawn`. A merge of 5,000 lines takes some tenths of a
/// second at most, and its work is done on the app's CPU pool. Where there is
/// no grammar, or no coded(8), the merge is that of [`Merge::new`], with the
/// rules that need none.
///
/// ```
/// use dukui::merging::{Merge, MergeDraft, Rules};
/// use dukui::prelude::*;
/// use dukui_code::merged;
///
/// # #[derive(Commands)]
/// # enum Command { #[command(internal)] Merged(Carried<Merge>) }
/// struct Page {
///     draft: Option<MergeDraft>,
/// }
///
/// impl Page {
///     fn merge(&self, texts: [&[u8]; 3], cx: &mut Cx<Page>) {
///         cx.spawn(merged("src/main.rs", texts, &Rules::ALL), Command::Merged);
///     }
/// }
/// # impl Component for Page {
/// #     type Command = Command;
/// #     fn view(&self) -> Element<Command> { Element::empty() }
/// #     fn run(&mut self, command: Command, _cx: &mut Cx<Page>) {
/// #         let Command::Merged(merge) = command;
/// #         self.draft = MergeDraft::new(merge.into_inner()).ok();
/// #     }
/// # }
/// ```
pub fn merged(
    name: &str,
    texts: [&[u8]; 3],
    rules: &Rules,
) -> impl Future<Output = Merge> + Send + use<> {
    merged_by(Link::of_app(), name, texts, *rules)
}

pub(crate) fn merged_by(
    link: Arc<Link>,
    name: &str,
    texts: [&[u8]; 3],
    rules: Rules,
) -> impl Future<Output = Merge> + Send + use<> {
    let name = name.to_owned();
    let [base, one, other] = texts.map(<[u8]>::to_vec);
    async move {
        let merge = compute(move || Merge::new(&base, &one, &other, &rules)).await;
        match proof(&link, &name, &merge, rules).await {
            Some((proof, reader)) => finish(proof, reader).await,
            None => merge,
        }
    }
}

/// The merge with what the grammar says of its texts, and the reader of the
/// one side, to read the result with. None if there is nothing to ask or
/// nobody to answer.
async fn proof(
    link: &Arc<Link>,
    name: &str,
    merge: &Merge,
    rules: Rules,
) -> Option<(Proof, Reader)> {
    let needs_lists = merge.open() > 0 && (rules.lists || rules.moved);
    if !needs_lists && merge.to_look_over() == 0 {
        return None;
    }
    let text = |side| str::from_utf8(merge.text(side)).ok();
    let [base, one, other] = [text(Side::Base)?, text(Side::One)?, text(Side::Other)?];
    let language = Language::for_file(name, one.lines().next().unwrap_or_default())?;
    let reader = |text: &str| Reader::new(link, language, TextDocument::from(text));
    let mut of_one = reader(one);
    let structures = if needs_lists {
        let others = [reader(base), reader(other)];
        // All of them are asked before the first answer is waited for.
        for reader in others.iter().chain([&of_one]) {
            reader.ask(Question::Structure);
        }
        let [of_base, of_other] = &others;
        Structures {
            base: structure_of(of_base.answer(Question::Structure).await?)?,
            one: structure_of(of_one.answer(Question::Structure).await?)?,
            other: structure_of(of_other.answer(Question::Structure).await?)?,
        }
    } else {
        Structures::default()
    };
    of_one.regions = regions_of_one(merge);
    let merge = merge.clone();
    let proof = compute(move || merge.into_proof(&structures, &rules)).await;
    Some((proof, of_one))
}

/// Has each text read that `proof` asks for.
async fn finish(mut proof: Proof, mut reader: Reader) -> Merge {
    loop {
        let (asked, text) = compute(move || {
            let text = proof.text();
            (proof, text)
        })
        .await;
        proof = asked;
        let Some(text) = text else { return compute(move || proof.finish()).await };
        proof.tell(reader.errors_in(text).await);
    }
}

/// Where the regions of a merge are in the text of the one side.
fn regions_of_one(merge: &Merge) -> Vec<Range<usize>> {
    let mut end = 0;
    let mut range = |region: &Region| {
        let start = end;
        end += merge.lines(Side::One, region.lines.one.clone()).len();
        start..end
    };
    merge.regions().iter().map(&mut range).collect()
}

/// The answer to `question` about `document`, which is asked at once. None
/// where nobody can answer.
fn asked(
    link: &Arc<Link>,
    name: &str,
    document: &TextDocument,
    question: Question,
) -> impl Future<Output = Option<Answer>> + Send + use<> {
    let first_line = document.line(0).unwrap_or_default();
    let language = Language::for_file(name, &first_line);
    let reader = language.map(|language| Reader::new(link, language, document.clone()));
    if let Some(reader) = &reader {
        reader.ask(question);
    }
    async move { reader?.answer(question).await }
}

/// A text that is asked about as a whole, and changed between two questions.
struct Reader {
    document: TextDocument,
    highlighter: Highlighter,
    /// Who waits for the answer.
    waits: Arc<Mutex<Waker>>,
    /// Where the regions of a merge are in the text, and its errors.
    regions: Vec<Range<usize>>,
    errors: Option<usize>,
}

impl Reader {
    fn new(link: &Arc<Link>, language: Language, document: TextDocument) -> Reader {
        let waits = Arc::new(Mutex::new(Waker::noop().clone()));
        let waiting = Arc::clone(&waits);
        let highlighter = Highlighter::with(Arc::clone(link), language, &document);
        let highlighter = highlighter.on_answer(move || {
            let waits = locked(&waiting).clone();
            waits.wake();
        });
        Reader { document, highlighter, waits, regions: Vec::new(), errors: None }
    }

    /// Has the parser asked, whose answer [`Reader::answer`] waits for.
    fn ask(&self, question: Question) {
        // Nothing is known yet.
        let _ = self.highlighter.ask(question);
    }

    /// Waits for the answer, once for each state of the text. None, if none
    /// will come.
    async fn answer(&self, question: Question) -> Option<Answer> {
        poll_fn(|cx| {
            locked(&self.waits).clone_from(cx.waker());
            match self.highlighter.ask(question) {
                Some(answer) => Poll::Ready(Some(answer)),
                None if matches!(self.highlighter.state(), State::Plain(_)) => Poll::Ready(None),
                None => Poll::Pending,
            }
        })
        .await
    }

    /// Changes the text into `read`, another state of the same merge, and has
    /// its errors counted. Only the regions that differ go to the parser.
    async fn errors_in(&mut self, read: TextSoFar) -> Option<usize> {
        let text = str::from_utf8(&read.text).ok()?;
        let parts = changed_regions(&self.document, &self.regions, text, &read.regions);
        if !parts.is_empty() {
            self.document.apply(Edit::new(parts, EditKind::Replace, true)).ok()?;
            self.highlighter.changed(&self.document);
        } else if self.errors.is_some() {
            return self.errors;
        }
        self.regions = read.regions;
        let Some(Answer::Errors(errors)) = self.answer(Question::Errors).await else { return None };
        self.errors = errors;
        errors
    }
}

/// The regions of `old` that are others in `new`, each with its text there. A
/// line end that one got for what comes below it is a part of it.
fn changed_regions(
    old: &TextDocument,
    old_regions: &[Range<usize>],
    new: &str,
    new_regions: &[Range<usize>],
) -> Vec<(Range<usize>, String)> {
    let whole = |regions: &[Range<usize>], region: usize, length: usize| {
        let start = if region == 0 { 0 } else { regions[region].start };
        start..regions.get(region + 1).map_or(length, |next| next.start)
    };
    let changed = |region: usize| {
        let range = whole(old_regions, region, old.len());
        let text = &new[whole(new_regions, region, new.len())];
        (old.slice(range.clone()) != text).then(|| (range, text.to_owned()))
    };
    (0..old_regions.len()).filter_map(changed).collect()
}

fn structure_of(answer: Answer) -> Option<Structure> {
    let Answer::Structure(told) = answer else { return None };
    let list = |list: protocol::List| {
        let start = list.items.first().map_or(0, |item| item.range.start);
        let end = list.items.last().map_or(0, |item| item.range.end);
        let (items, keys) = list.items.into_iter().map(|item| (item.range, item.key)).unzip();
        let separator = list.separator.map_or_default(String::from);
        List { range: start..end, items, keys, ordered: list.ordered, separator }
    };
    told.map(|told| Structure {
        lists: told.lists.into_iter().map(list).collect(),
        errors: told.errors,
    })
}

fn names_of(told: protocol::Names, document: &TextDocument) -> Names {
    let text = |range: Range<usize>| document.slice(range).into_owned();
    let defined = told.defined.into_iter().map(|name| Defined {
        name: text(name.at.clone()),
        within: name.within.map(text),
        at: name.at,
    });
    let used = told.used.into_iter().map(|at| (text(at.clone()), at));
    Names { defined: defined.collect(), used: used.collect() }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::Context;

    use dukui::merging::Answer as MergeAnswer;

    use super::*;

    #[test]
    fn a_merge_s_next_text_is_made_by_the_regions_that_differ() {
        let texts: [&[u8]; 3] = [b"a\nb\nc\nd\ne", b"a\nB\nc\nd\nE", b"a\n1\nc\nd\ne\nf"];
        let mut merge = Merge::new(texts[0], texts[1], texts[2], &Rules::ALL);
        assert!(merge.places() > 1);
        let mut document = TextDocument::from(str::from_utf8(texts[1]).unwrap());
        let mut regions = regions_of_one(&merge);
        assert_eq!(regions.last().unwrap().end, document.len());
        for answer in [MergeAnswer::Other, MergeAnswer::Neither, MergeAnswer::One] {
            for place in 0..merge.places() {
                merge.answer(place, answer.clone());
                let next = merge.text_so_far();
                let text = str::from_utf8(&next.text).unwrap();
                let parts = changed_regions(&document, &regions, text, &next.regions);
                assert!(parts.len() < 3, "{parts:?}");
                if !parts.is_empty() {
                    document.apply(Edit::new(parts, EditKind::Replace, true)).unwrap();
                }
                assert_eq!(document.to_string(), text);
                regions = next.regions;
            }
        }
    }

    #[test]
    fn a_merge_in_no_language_is_that_of_the_rules_that_need_none() {
        let texts: [&[u8]; 3] = [b"a\nb\n", b"1\nb\n", b"a\n2\n"];
        let merge = Merge::new(texts[0], texts[1], texts[2], &Rules::ALL);
        assert_eq!((merge.open(), merge.to_look_over()), (0, 1));
        let link = Link::of_app();
        let mut asks = pin!(proof(&link, "plan.txt", &merge, Rules::ALL));
        let asked = asks.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(asked, Poll::Ready(None)));
    }
}
