// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ten thousand drafts, each answered, typed in and undone at random, beside a
//! slow plain version: a string that every edit is made to as it stands, and a
//! merge that is asked for its whole text each time.

use super::*;

/// Numbers that look random and are the same in every run (xorshift).
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }

    /// A few lines of few letters, so that the same ones come again and again.
    fn lines(&mut self, most: usize) -> Vec<String> {
        let words = ["a", "b", "c", "a b", "b || c", "ä", ""];
        (0..self.below(most + 1)).map(|_| words[self.below(words.len())].to_owned()).collect()
    }

    /// `lines` with some of them changed.
    fn changed(&mut self, lines: &[String]) -> Vec<String> {
        let mut changed = lines.to_vec();
        for _ in 0..self.below(4) {
            let from = self.below(changed.len() + 1);
            let to = (from + self.below(3)).min(changed.len());
            let fresh = self.lines(2);
            changed.splice(from..to, fresh);
        }
        changed
    }

    pub(super) fn draft(&mut self) -> MergeDraft {
        let base = self.lines(9);
        let (one, other) = (self.changed(&base), self.changed(&base));
        let end = if self.below(5) == 0 { "\r\n" } else { "\n" };
        let texts = [base, one, other].map(|lines| {
            let last = if self.below(4) == 0 || lines.is_empty() { "" } else { end };
            lines.join(end) + last
        });
        let rules = if self.below(2) == 0 { Rules::NONE } else { Rules::ALL };
        draft_by(&texts[0], &texts[1], &texts[2], rules)
    }

    pub(super) fn answer(&mut self, draft: &MergeDraft, region: usize) -> Answer {
        match self.below(7) {
            0 => Answer::One,
            1 => Answer::Other,
            2 => Answer::Both { one_first: true },
            3 => Answer::Both { one_first: false },
            4 => Answer::Neither,
            5 => Answer::Typed(self.lines(2).join("\n").into_bytes()),
            _ => {
                let lines = &draft.regions()[region].lines;
                let side = [Side::One, Side::Other][self.below(2)];
                let line = self.below(lines.of(side).len() + 1) as u32;
                draft.answer_with(region, &[(side, line)], self.below(3) > 0)
            }
        }
    }

    /// Something a person does to the result's text.
    pub(super) fn typed(&mut self, draft: &MergeDraft) -> Edit {
        let text = text(draft);
        let places: Vec<usize> = (0..=text.len()).filter(|at| text.is_char_boundary(*at)).collect();
        let (one, two) = (self.below(places.len()), self.below(places.len()));
        let to = if self.below(3) == 0 { two } else { one };
        let put = ["x", "\n", "y\n", "\nz", "", "two\nlines\n"][self.below(6)];
        Edit::replace(places[one.min(to)]..places[one.max(to)], put)
    }
}

/// What a person sees of a draft, and what it knows of each region.
type Seen = (String, Vec<(usize, State, bool)>, Vec<(std::ops::Range<usize>, bool, bool)>);

fn seen(draft: &MergeDraft) -> Seen {
    let parts = draft.parts.iter().enumerate();
    let parts = parts.map(|(region, part)| (draft.bytes(region), part.typed, part.lent));
    (text(draft), states(draft), parts.collect())
}

/// Each region's text without an end that was lent to it.
fn own_texts(draft: &MergeDraft) -> Vec<String> {
    let text = text(draft);
    let parts = draft.parts.iter().enumerate();
    parts
        .map(|(region, part)| {
            let own = &text[draft.bytes(region)];
            let end = String::from_utf8_lossy(draft.merge.line_end()).into_owned();
            if part.lent { own.strip_suffix(&*end).unwrap() } else { own }.to_owned()
        })
        .collect()
}

/// Holds the draft to the merge's whole text, while nothing was typed.
fn is_the_merges(draft: &MergeDraft) {
    if draft.parts.iter().any(|part| part.typed) {
        return;
    }
    let plain = draft.to_merge().text_so_far();
    assert_eq!(text(draft).as_bytes(), plain.text);
    for (region, range) in plain.regions.iter().enumerate() {
        assert_eq!(own_texts(draft)[region].as_bytes(), &plain.text[range.clone()]);
    }
}

fn run(seed: u64) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut draft = dice.draft();
    is_the_merges(&draft);
    let mut back: Vec<(Seen, MergeEdit)> = Vec::new();
    for _ in 0..dice.below(10) {
        let before = draft.clone();
        let region = dice.below(draft.regions().len());
        let place = draft.places().nth(dice.below(draft.places().count().max(1)));
        let place = place.map(|place| place.region);
        let what = dice.below(10);
        let edit = match (what, place) {
            (0, _) => MergeEdit::make_place(region),
            (1, Some(place)) => MergeEdit::reopen(place),
            (2, Some(place)) => MergeEdit::accept(place),
            (3..=6, Some(place)) => MergeEdit::answer(place, dice.answer(&draft, place)),
            (7, _) => {
                draft.apply(MergeEdit::go_to(region));
                continue;
            }
            _ => {
                let edit = dice.typed(&draft);
                let mut plain = text(&draft);
                for (range, put) in edit.ranges() {
                    plain.replace_range(range.clone(), put);
                }
                let undo = draft.apply(MergeEdit::typed(edit.clone()));
                assert_eq!(text(&draft), plain, "{edit:?}");
                back.extend(undo.map(|undo| (seen(&before), undo)));
                continue;
            }
        };
        let Some(undo) = draft.apply(edit.clone()) else {
            assert_eq!(seen(&draft), seen(&before), "{edit:?}");
            continue;
        };
        back.push((seen(&before), undo));
        let (was, is) = (own_texts(&before), own_texts(&draft));
        let carried = place.and_then(|place| before.merge.moved_to(before.place_at(place)?.index));
        for at in (0..is.len()).filter(|at| Some(*at) != place && Some(*at) != carried) {
            assert_eq!(was[at], is[at], "{edit:?} changed region {at}");
        }
        if let (1 | 3..=6, Some(place)) = (what, place) {
            assert_eq!(is[place].as_bytes(), &*draft.merge.text_of_region(place));
            assert!(!draft.is_typed(place));
        }
        is_the_merges(&draft);
    }
    // All of it back, and made again.
    let (last, mut again) = (seen(&draft), Vec::new());
    while let Some((before, undo)) = back.pop() {
        let after = seen(&draft);
        again.push((after, draft.apply(undo).expect("an undo fits")));
        assert_eq!(seen(&draft), before);
    }
    while let Some((after, redo)) = again.pop() {
        draft.apply(redo).expect("a redo fits");
        assert_eq!(seen(&draft), after);
    }
    assert_eq!(seen(&draft), last);
    // What was kept of the lines is what is found afresh.
    for line in 0..draft.text_so_far().lines().len() {
        let _ = draft.line(line);
    }
}

#[test]
fn ten_thousand_drafts_hold_to_a_slow_plain_version() {
    for seed in 1..=10_000 {
        let ran = std::panic::catch_unwind(|| run(seed));
        assert!(ran.is_ok(), "the draft of seed {seed}");
    }
}

#[test]
fn a_line_has_the_tick_and_the_number_that_the_list_of_ticked_lines_gives_it() {
    let mut draft = draft("a\nb\nc\n", "a\n1\n2\nc\n", "a\n3\n4\nc\n");
    let place = draft.here().unwrap().region;
    let all: Vec<(Side, u32)> =
        [Side::One, Side::Other].iter().flat_map(|side| [(*side, 0), (*side, 1)]).collect();
    for answer in [
        Answer::Neither,
        Answer::One,
        Answer::Other,
        Answer::Both { one_first: true },
        Answer::Both { one_first: false },
        Answer::Lines(vec![(Side::One, 1), (Side::Other, 0)]),
        Answer::Lines(vec![(Side::Other, 1), (Side::One, 0)]),
    ] {
        draft.apply(MergeEdit::answer(place, answer.clone()));
        let ticked = draft.ticked(place);
        let sorted = ticked.is_sorted_by_key(|line| all.iter().position(|of| of == line));
        for line in &all {
            let at = ticked.iter().position(|ticked| ticked == line);
            let told = at.map(|at| (!sorted).then_some(at + 1));
            assert_eq!(draft.tick_of(place, *line), told, "{answer:?} {line:?}");
        }
    }
}
