// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds for every merge and every comparison, on made-up texts and on
//! bytes that are no text at all.

#![forbid(unsafe_code)]

mod common;

use common::{Chance, Triple, triple};
use text_compare::{
    Answer, Change, ChangedWords, Kind, Lines, List, Merge, Options, Rule, Rules, Side, Spaces,
    State, Structure, Structures, carry, changed_words, compare, moved, pairs,
};

const SEEDS: std::ops::Range<u64> = 10_000..12_000;

fn merged(texts: [&[u8]; 3], rules: Rules) -> Merge {
    Merge::new(texts[0], texts[1], texts[2], &rules)
}

fn answered(mut merge: Merge, answer: &Answer) -> Merge {
    for place in 0..merge.places() {
        merge.answer(place, answer.clone());
    }
    merge
}

fn lines_of(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|byte| *byte == b'\n').collect()
}

#[test]
fn a_side_that_changed_nothing_leaves_the_other_as_it_is() {
    for rules in [Rules::NONE, Rules::ALL] {
        for Triple { base, one, .. } in SEEDS.map(triple) {
            for texts in [[&base, &one, &base], [&base, &base, &one], [&base, &one, &one]] {
                let merge = merged(texts.map(|text| &text[..]), rules);
                assert_eq!(merge.result().as_ref(), Ok(&one));
            }
        }
    }
}

#[test]
fn the_regions_cover_every_text_from_start_to_end() {
    for Triple { base, one, other } in SEEDS.map(triple) {
        let merge = merged([&base, &one, &other], Rules::ALL);
        for side in [Side::Base, Side::One, Side::Other] {
            let mut end = 0;
            for region in merge.regions() {
                assert_eq!(region.lines.of(side).start, end);
                end = region.lines.of(side).end;
            }
            assert_eq!(end, Lines::new(merge.text(side)).len());
        }
    }
}

#[test]
fn with_the_sides_swapped_the_answer_is_swapped() {
    let triples = SEEDS.map(triple).chain((0..20_000).map(odd_triple));
    for (number, Triple { base, one, other }) in triples.enumerate() {
        let merge = merged([&base, &one, &other], Rules::ALL);
        let swapped = merged([&base, &other, &one], Rules::ALL);
        assert_eq!(merge.text_so_far(), swapped.text_so_far(), "{number}");
        for (answer, mirrored) in [
            (Answer::One, Answer::Other),
            (Answer::Neither, Answer::Neither),
            (Answer::Both { one_first: true }, Answer::Both { one_first: false }),
        ] {
            let (merge, swapped) =
                (answered(merge.clone(), &answer), answered(swapped.clone(), &mirrored));
            let (text, mirrored) = (merge.text_so_far().text, swapped.text_so_far().text);
            assert_eq!(
                String::from_utf8_lossy(&text),
                String::from_utf8_lossy(&mirrored),
                "{number} {answer:?}"
            );
        }
    }
}

#[test]
fn every_line_of_the_result_comes_from_a_side_or_was_typed() {
    let typed = b"typed by a person\n".to_vec();
    for (seed, Triple { base, one, other }) in SEEDS.zip(SEEDS.map(triple)) {
        let mut chance = Chance::new(seed);
        let mut merge = merged([&base, &one, &other], Rules::NONE);
        for place in 0..merge.places() {
            let choices = [
                Answer::One,
                Answer::Other,
                Answer::Neither,
                Answer::Lines(vec![(Side::Other, 1), (Side::One, 0), (Side::Base, 0)]),
                Answer::Typed(typed.clone()),
            ];
            merge.answer(place, choices[chance.below(choices.len())].clone());
        }
        let result = merge.result().expect("all is answered");
        let known = [&base, &one, &other, &typed].map(|text| lines_of(text));
        for line in lines_of(&result) {
            let plain = line.trim_ascii_end();
            let from_a_text = known.iter().flatten().any(|known| {
                *known == line || known.trim_ascii_end() == plain && !known.ends_with(b"\n")
            });
            assert!(from_a_text, "{:?}", String::from_utf8_lossy(line));
        }
    }
}

#[test]
fn all_answered_with_one_side_gives_its_lines_in_the_places() {
    for Triple { base, one, other } in SEEDS.map(triple) {
        let merge = answered(merged([&base, &one, &other], Rules::NONE), &Answer::One);
        let expected: Vec<u8> = merge
            .regions()
            .iter()
            .flat_map(|region| {
                let side = if region.kind == Kind::Other { Side::Other } else { Side::One };
                merge.lines(side, region.lines.of(side)).to_vec()
            })
            .collect();
        assert_eq!(merge.result(), Ok(expected));
    }
}

#[test]
fn carried_onto_itself_every_answer_goes_along() {
    for (seed, Triple { base, one, other }) in SEEDS.zip(SEEDS.map(triple)) {
        let mut chance = Chance::new(seed);
        let fresh = merged([&base, &one, &other], Rules::ALL);
        let mut settled = fresh.clone();
        for place in 0..settled.places() {
            match chance.below(3) {
                0 => settled.answer(place, Answer::Both { one_first: chance.one_in(2) }),
                1 => settled.accept(place),
                _ => {}
            }
        }
        let mut again = fresh;
        assert_eq!(carry(&settled, &mut again), 0);
        assert_eq!(again.text_so_far(), settled.text_so_far());
        assert_eq!(again.to_look_over(), settled.to_look_over());
    }
}

#[test]
fn what_a_rule_took_without_a_look_has_the_words_of_a_side() {
    let words = |text: &[u8]| -> Vec<u8> {
        text.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect()
    };
    let rules = Rules { leading_space_matters: false, ..Rules::ALL };
    for Triple { base, one, other } in SEEDS.map(triple).chain((0..50_000).map(odd_triple)) {
        let merge = merged([&base, &one, &other], rules);
        let so_far = merge.text_so_far();
        for place in 0..merge.places() {
            let State::Filled { by, look_over: false } = merge.state(place) else { continue };
            assert!(matches!(by, Rule::SameChange | Rule::OnlySpaces));
            let number = merge.region_of(place);
            let lines = &merge.regions()[number].lines;
            let text = words(&so_far.text[so_far.regions[number].clone()]);
            let of = |side: Side| words(merge.lines(side, lines.of(side)));
            // The side whose words are not there changed none.
            let taken = |side: Side, left: Side| {
                text == of(side) && [of(side), of(Side::Base)].contains(&of(left))
            };
            assert!(taken(Side::One, Side::Other) || taken(Side::Other, Side::One));
        }
    }
}

/// Parts of a text that is none, with lines that come again.
const PARTS: &[&[u8]] = &[
    b"\n",
    b"\n",
    b"\r\n",
    b"\r",
    b"\0",
    b"\xff\xfe",
    b"a",
    b"b||c",
    b" ",
    b"\t",
    b"(",
    b")",
    b"_A1b",
    "é".as_bytes(),
    "\u{0301}".as_bytes(),
    "漢字".as_bytes(),
    b"&&",
    b"\xe2\x82",
    b"\xef\xbb\xbf",
    b"caf\xe9",
    b"caf\xe8",
];

fn bytes(chance: &mut Chance) -> Vec<u8> {
    (0..chance.below(60)).flat_map(|_| PARTS[chance.below(PARTS.len())].to_vec()).collect()
}

/// Bytes that are no text, and what two sides made of them.
fn odd_triple(seed: u64) -> Triple {
    let mut chance = Chance::new(seed);
    let base = bytes(&mut chance);
    let [one, other] = [(); 2].map(|()| edited(&mut chance, &base));
    Triple { base, one, other }
}

/// Bytes with one of them in another way, or two.
fn edited(chance: &mut Chance, bytes: &[u8]) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    for _ in 0..=chance.below(2) {
        let at = chance.below(bytes.len() + 1);
        let end = bytes.len().min(at + chance.below(3));
        bytes.splice(at..end, PARTS[chance.below(PARTS.len())].iter().copied());
    }
    bytes
}

#[test]
fn no_bytes_are_too_odd_to_compare_or_merge() {
    for seed in 0..20_000 {
        let mut chance = Chance::new(seed);
        let [base, one, other] = [(); 3].map(|()| bytes(&mut chance));
        let spaces = [Spaces::Count, Spaces::EndIgnored, Spaces::AmountIgnored, Spaces::Ignored];
        let options = Options {
            spaces: spaces[chance.below(4)],
            line_ends_ignored: chance.one_in(2),
            blank_lines_ignored: chance.one_in(2),
        };
        let changes = compare(&base, &one, &options);
        let (old, new) = (Lines::new(&base), Lines::new(&one));
        for Change { old: from, new: to } in &changes {
            assert!(from.end <= old.len() && to.end <= new.len());
        }
        for change in &changes {
            let pairs = pairs(change, &old, &new);
            assert!(pairs.is_sorted_by(|a, b| a.0 < b.0 && a.1 < b.1));
            assert!(pairs.iter().all(|(a, b)| change.old.contains(a) && change.new.contains(b)));
        }
        for block in moved(&changes, &old, &new) {
            assert_eq!(block.old.len(), block.new.len());
        }
        for rules in [Rules::NONE, Rules::ALL] {
            let merge = merged([&base, &one, &other], rules);
            for place in 0..merge.places() {
                assert_eq!(merge.key(place), merge.clone().key(place));
                assert!(merge.warning(place).is_none() || *merge.state(place) == State::Open);
            }
            for one_first in [true, false] {
                let both = answered(merge.clone(), &Answer::Both { one_first });
                assert!(both.result().is_ok());
            }
        }
        let [old, new] = [&base, &one].map(|text| String::from_utf8_lossy(text).into_owned());
        if let ChangedWords::Some { old: from, new: to } = changed_words(&old, &new) {
            assert_eq!(without(&old, &from), without(&new, &to), "the rest is the same");
        }
    }
}

/// A line before, in each side and as it has to become. At most one side
/// takes it out, sets it further in or puts a line below it, and both change
/// at most one word, not the same.
fn line_of_four(chance: &mut Chance, number: usize) -> [String; 4] {
    if chance.one_in(4) {
        return [(); 4].map(|()| "    }\n".to_string());
    }
    let words = [(); 4].map(|()| format!("w{}", chance.below(500)));
    let text = |indent: &str, words: &[String; 4]| {
        let [name, first, second, third] = words;
        format!("{indent}{name}{number}({first}, {second}, {third});\n")
    };
    let mut result = words.clone();
    let mut sides = [words.clone(), words.clone()];
    let mut indents = ["    "; 2];
    let first = chance.below(4);
    for (side, word) in [first, (first + 1 + chance.below(3)) % 4].into_iter().enumerate() {
        if chance.one_in(4) {
            sides[side][word] = format!("new{side}");
            result[word].clone_from(&sides[side][word]);
        }
    }
    let (before, by) = (text("    ", &words), chance.below(2));
    match chance.below(12) {
        0 if sides[1 - by] == words => {
            let mut all = [&before; 4].map(Clone::clone);
            (all[1 + by], all[3]) = (String::new(), String::new());
            return all;
        }
        1 | 2 => indents[by] = "        ",
        3 | 4 => {
            let below = format!("    put_in_{number};\n");
            let [mut one, mut other] = sides.map(|words| text("    ", &words));
            [&mut one, &mut other][by].push_str(&below);
            return [before, one, other, text("    ", &result) + &below];
        }
        _ => {}
    }
    let indent = if indents == ["    "; 2] { "    " } else { "        " };
    let [one, other] = [0, 1].map(|side| text(indents[side], &sides[side]));
    [before, one, other, text(indent, &result)]
}

#[test]
fn what_the_rules_fill_in_is_what_both_sides_meant() {
    let mut filled = 0;
    for seed in 0..20_000 {
        let mut chance = Chance::new(seed);
        let mut texts = [(); 4].map(|()| String::new());
        for number in 0..chance.below(12) + 2 {
            for (text, line) in texts.iter_mut().zip(line_of_four(&mut chance, number)) {
                text.push_str(&line);
            }
        }
        let [base, one, other, meant] = texts;
        let merge = merged([base.as_bytes(), one.as_bytes(), other.as_bytes()], Rules::ALL);
        if let Ok(result) = merge.result() {
            let result = String::from_utf8(result).expect("the sides are text");
            // A line put in beside one that was set further in goes along.
            let result = result.replace("        put_in", "    put_in");
            assert_eq!(result, meant, "seed {seed}\n{base}\n--\n{one}\n--\n{other}");
            filled += usize::from(merge.places() > 0);
        }
    }
    assert!(filled > 5_000, "{filled} merges with places, none open");
}

/// Lists as no grammar should give them: beyond the text, backward, one over
/// the other.
fn odd_structure(chance: &mut Chance) -> Structure {
    let range = |chance: &mut Chance| chance.below(90)..chance.below(90);
    let lists = (0..chance.below(5)).map(|_| List {
        range: 0..chance.below(120),
        items: (0..chance.below(6)).map(|_| range(chance)).collect(),
        keys: (0..chance.below(6)).map(|_| range(chance)).collect(),
        ordered: chance.one_in(8),
        separator: [",", ""][chance.below(2)].to_string(),
    });
    Structure { lists: lists.collect(), errors: 0 }
}

#[test]
fn no_grammar_is_too_odd_to_merge_by() {
    for seed in 0..20_000 {
        let mut chance = Chance::new(seed);
        let [base, one, other] = [(); 3].map(|()| bytes(&mut chance));
        let [of_base, of_one, of_other] = [(); 3].map(|()| odd_structure(&mut chance));
        let structures = Structures { base: of_base, one: of_one, other: of_other };
        let mut merge = merged([&base, &one, &other], Rules::ALL);
        merge.use_structure(&structures, &Rules::ALL, |_| chance.below(3));
        let so_far = merge.text_so_far();
        assert_eq!(so_far.regions.len(), merge.regions().len());
        assert!(answered(merge, &Answer::Other).result().is_ok());
    }
}

#[test]
fn a_joined_list_holds_what_either_side_added_and_nothing_twice() {
    let list = |text: &[u8]| {
        let mut at = 0;
        let item = |line: &[u8]| {
            at += line.len();
            at - line.len()..at - 1
        };
        let items: Vec<_> = text.split_inclusive(|byte| *byte == b'\n').map(item).collect();
        let range = 0..text.len().saturating_sub(1);
        Structure { lists: vec![List { range, items, ..List::default() }], errors: 0 }
    };
    let mut joined = 0;
    for seed in 0..5_000 {
        let mut chance = Chance::new(seed);
        let base: Vec<usize> = (0..=chance.below(6)).map(|item| item * 10).collect();
        let mut adds = || {
            let mut items = base.clone();
            for _ in 0..chance.below(4) {
                let item = chance.below(base.len() * 10);
                if !items.contains(&item) {
                    items.insert(chance.below(items.len() + 1), item);
                }
            }
            items
        };
        let (one, other) = (adds(), adds());
        let text = |items: &[usize]| {
            items
                .iter()
                .flat_map(|item| format!("use {item:02};\n").into_bytes())
                .collect::<Vec<_>>()
        };
        let texts = [&base, &one, &other].map(|items| text(items));
        let [of_base, of_one, of_other] = texts.each_ref().map(|text| list(text));
        let structures = Structures { base: of_base, one: of_one, other: of_other };
        let rules = Rules { lists: true, ..Rules::NONE };
        let mut merge = merged([&texts[0], &texts[1], &texts[2]], rules);
        merge.use_structure(&structures, &rules, |_| 0);
        let by_list = State::Filled { by: Rule::List, look_over: true };
        if merge.places() == 0 || (0..merge.places()).any(|place| *merge.state(place) != by_list) {
            continue;
        }
        // An item that the sides added far apart is there twice in Git's
        // merge, so only those that the rule put there have to be alone.
        let so_far = merge.text_so_far();
        let mut lines = lines_of(&so_far.text);
        for place in 0..merge.places() {
            for line in lines_of(&so_far.text[so_far.regions[merge.region_of(place)].clone()]) {
                let times = lines.iter().filter(|other| **other == line).count();
                assert_eq!(times, 1, "{}", String::from_utf8_lossy(&so_far.text));
            }
        }
        lines.sort_unstable();
        lines.dedup();
        let mut all = [one, other].concat();
        all.sort_unstable();
        all.dedup();
        assert_eq!(lines.concat(), text(&all));
        joined += 1;
    }
    assert!(joined > 1_000, "{joined} merges by the rule");
}

fn without(text: &str, ranges: &[std::ops::Range<usize>]) -> String {
    let mut rest = text.to_string();
    for range in ranges.iter().rev() {
        rest.replace_range(range.clone(), "");
    }
    rest
}
