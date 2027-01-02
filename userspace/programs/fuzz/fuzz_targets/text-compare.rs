// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two versions of a file a stranger wrote compared, and three merged (the
//! `text-compare` crate): nothing panics or runs on, every change is within
//! its text, the lines between the changes are the same in both, a merge with
//! an answer at every place has a result, and one that a grammar proves has no
//! more errors than its sides.
//!
//! The input's first byte picks what counts as a change, the second the
//! answer. The three texts follow, with a zero byte between them: what was
//! there before, one side and the other.

#![forbid(unsafe_code)]
#![no_main]

use std::ops::Range;

use libfuzzer_sys::fuzz_target;
use text_compare::{
    Answer, Change, ChangedWords, Defined, Finding, Lines, List, Merge, Names, Options, Rules,
    Spaces, State, Structure, Structures, carry, changed_words, compare, moved, names_after, pairs,
};

fn without(text: &str, ranges: &[Range<usize>]) -> String {
    let mut rest = text.to_string();
    for range in ranges.iter().rev() {
        rest.replace_range(range.clone(), "");
    }
    rest
}

fn compared(before: &[u8], after: &[u8], options: &Options) {
    let (old, new) = (Lines::new(before), Lines::new(after));
    let mut at = (0, 0);
    for change in compare(before, after, options) {
        assert!(at.0 <= change.old.start && change.old.end <= old.len());
        assert!(at.1 <= change.new.start && change.new.end <= new.len());
        for (from, to) in pairs(&change, &old, &new) {
            assert!(change.old.contains(&from) && change.new.contains(&to));
        }
        at = (change.old.end, change.new.end);
    }

    let exact = compare(before, after, &Options::default());
    let mut at = (0, 0);
    let end = Change { old: old.len()..old.len(), new: new.len()..new.len() };
    for change in exact.iter().chain([&end]) {
        assert_eq!(old.text(at.0..change.old.start), new.text(at.1..change.new.start));
        at = (change.old.end, change.new.end);
    }
    for block in moved(&exact, &old, &new) {
        assert_eq!(block.old.len(), block.new.len());
    }
}

fn merged(texts: [&[u8]; 3], rules: Rules, answer: &Answer) {
    let [base, one, other] = texts;
    let mut merge = Merge::new(base, one, other, &rules);
    let untouched = merge.clone();
    for place in 0..merge.places() {
        assert!(merge.warning(place).is_none() || *merge.state(place) == State::Open);
        merge.answer(place, answer.clone());
    }
    let result = merge.result().expect("every place has an answer");
    let mut again = untouched;
    assert_eq!(carry(&merge, &mut again), 0);
    assert_eq!(again.result().expect("every answer came along"), result);
}

/// What a grammar says for which each line is an item of one list, and a
/// bracket without its other half is an error.
fn structure(text: &[u8], separator: &str) -> Structure {
    let mut items = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let item = line.trim_ascii_end();
        let item = item.strip_suffix(separator.as_bytes()).unwrap_or(item);
        let start = at + item.len() - item.trim_ascii_start().len();
        items.extend((start < at + item.len()).then_some(start..at + item.len()));
        at += line.len();
    }
    let range = items.first().zip(items.last()).map(|(first, last)| first.start..last.end);
    let list = |range| List { range, items, separator: separator.into(), ..List::default() };
    Structure { lists: range.map(list).into_iter().collect(), errors: errors_in(text) }
}

fn errors_in(text: &[u8]) -> usize {
    let count = |sign| text.iter().filter(|byte| **byte == sign).count();
    count(b'(').abs_diff(count(b')'))
}

fn proven(texts: [&[u8]; 3], separator: &str) {
    let [base, one, other] = texts.map(|text| structure(text, separator));
    let merge = Merge::new(texts[0], texts[1], texts[2], &Rules::ALL);
    let mut proof = merge.into_proof(&Structures { base, one, other }, &Rules::ALL);
    let mut read = Vec::new();
    while let Some(text) = proof.text() {
        read.push(errors_in(&text.text));
        proof.tell(read.last().copied());
    }
    assert!(read.len() <= 64, "a text is read a bounded number of times");
    let mut merge = proof.finish();
    for place in 0..merge.places() {
        if *merge.state(place) == State::Open {
            merge.answer(place, Answer::One);
        }
    }
    let result = merge.result().expect("every place has an answer");
    if read.first() == Some(&0) {
        assert_eq!(errors_in(&result), 0, "what broke the text is open again");
    }
    named([texts[0], texts[1], texts[2], &result]);
}

/// Each line defines its first word and uses the others.
fn named(texts: [&[u8]; 4]) {
    let names = texts.map(|text| {
        let mut names = Names::default();
        let mut at = 0;
        for word in text.split_inclusive(|byte| byte.is_ascii_whitespace()) {
            let is_first = at == 0 || text[at - 1] == b'\n';
            let (name, place) = (String::from_utf8_lossy(word).into_owned(), at..at + word.len());
            at = place.end;
            if is_first {
                names.defined.push(Defined { name, within: Some(String::new()), at: place });
            } else {
                names.used.push((name, place));
            }
        }
        [names]
    });
    let [base, one, other, result] = &names;
    for finding in names_after(base, one, other, result) {
        let places = match finding {
            Finding::Gone { uses, .. } => uses,
            Finding::DefinedTwice { at, .. } => at.to_vec(),
        };
        assert!(places.iter().all(|place| place.end <= texts[3].len()));
    }
}

fuzz_target!(|data: &[u8]| {
    let [pick, answer, texts @ ..] = data else {
        return;
    };
    let options = Options {
        spaces: [Spaces::Count, Spaces::EndIgnored, Spaces::AmountIgnored, Spaces::Ignored]
            [usize::from(pick % 4)],
        line_ends_ignored: pick & 4 != 0,
        blank_lines_ignored: pick & 8 != 0,
    };
    let answer = match answer % 6 {
        0 => Answer::One,
        1 => Answer::Other,
        2 => Answer::Both { one_first: true },
        3 => Answer::Both { one_first: false },
        4 => Answer::Neither,
        _ => Answer::Typed(b"typed\n".to_vec()),
    };
    let mut texts = texts.splitn(3, |&byte| byte == 0);
    let [base, one, other] = [(); 3].map(|()| texts.next().unwrap_or_default());

    compared(base, one, &options);
    for rules in [Rules::NONE, Rules::ALL] {
        merged([base, one, other], rules, &answer);
    }
    proven([base, one, other], if pick & 16 == 0 { "" } else { "," });
    if let (Ok(old), Ok(new)) = (std::str::from_utf8(base), std::str::from_utf8(one))
        && let ChangedWords::Some { old: from, new: to } = changed_words(old, new)
    {
        assert_eq!(without(old, &from), without(new, &to));
    }
});
