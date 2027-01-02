// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A second draft, slow and plain, beside the real one on a long random walk:
//! a list of regions, each with its text, of which every edit makes all anew.
//! It shares no code with the draft. What both sides join to it asks of a fresh
//! merge; every other answer it reads off the three texts.
//!
//! The walk goes on over answers, typing across the edges of regions, accepted
//! rules, places made and opened again, and steps of undo and redo between any
//! of them. A longer one is run by hand:
//!
//! ```text
//! STEPS=100000 cargo test -p dukui --features testing --lib -- a_long_walk
//! ```

use std::ops::Range;

use super::random::Dice;
use super::*;

/// A region of the plain draft.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    /// What of the result is its, with an end that was lent to it.
    text: String,
    /// The end that its last line got because something is below it.
    lent: Option<String>,
    typed: bool,
    /// None where it is no place.
    standing: Option<Standing>,
    /// The person's last answer there.
    answer: Option<Answer>,
    /// What only an untouched rule still does: the region it carried its lines
    /// to.
    carries_to: Option<usize>,
}

/// An earlier state, and the region that the change after it was about.
type Step = (Vec<Held>, Option<usize>);

struct Plain {
    /// The merge as it was at first, which nothing changes.
    merge: Merge,
    regions: Vec<Held>,
    at: Option<usize>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl Plain {
    /// The plain version of a draft that nobody has changed.
    fn of(draft: &MergeDraft, merge: Merge) -> Plain {
        let so_far = merge.text_so_far();
        let count = so_far.regions.len();
        let text = String::from_utf8(so_far.text.clone()).unwrap();
        let ends = so_far.regions.iter().skip(1).map(|range| range.start).chain([text.len()]);
        let mut regions: Vec<Held> = Vec::new();
        for (region, (range, next)) in so_far.regions.iter().zip(ends).enumerate() {
            let standing = match merge.regions()[region].kind {
                Kind::Place(place) => Some(match merge.state(place) {
                    State::Open => Standing::Open,
                    State::Filled { look_over: true, .. } => Standing::LookOver,
                    _ => Standing::Settled,
                }),
                _ => None,
            };
            let carries_to = match merge.regions()[region].kind {
                Kind::Place(place) => merge.moved_to(place),
                _ => None,
            };
            let (text, lent) = (text[range.clone()].to_owned(), None);
            regions.push(Held { text, lent, typed: false, standing, answer: None, carries_to });
            // What lies between two regions is the end of the last line above.
            if range.end < next {
                let end = &so_far.text[range.end..next];
                let end = str::from_utf8(end).unwrap().to_owned();
                let above = regions.iter_mut().rfind(|region| !region.text.is_empty()).unwrap();
                above.text.push_str(&end);
                above.lent = Some(end);
            }
        }
        assert_eq!(regions.len(), count);
        Plain { merge, regions, at: draft.at, undo: Vec::new(), redo: Vec::new() }
    }

    fn text(&self) -> String {
        self.regions.iter().map(|region| &*region.text).collect()
    }

    fn count(&self, standing: Standing) -> usize {
        self.regions.iter().filter(|region| region.standing == Some(standing)).count()
    }

    /// The lines of a side, each with its end.
    fn lines(&self, side: Side, region: usize) -> Vec<String> {
        let lines = self.merge.regions()[region].lines.of(side);
        let text = str::from_utf8(self.merge.text(side)).unwrap();
        let all: Vec<&str> = text.split_inclusive('\n').collect();
        all[lines.start as usize..lines.end as usize].iter().map(|line| (*line).into()).collect()
    }

    fn answered(&self, region: usize, answer: &Answer) -> String {
        match answer {
            Answer::One => self.lines(Side::One, region).concat(),
            Answer::Other => self.lines(Side::Other, region).concat(),
            Answer::Neither => String::new(),
            Answer::Typed(text) => String::from_utf8(text.clone()).unwrap(),
            Answer::Lines(chosen) => {
                let mut text = String::new();
                for (side, line) in chosen {
                    let Some(line) = self.lines(*side, region).get(*line as usize).cloned() else {
                        continue;
                    };
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push_str(str::from_utf8(self.merge.line_end()).unwrap());
                    }
                    text.push_str(&line);
                }
                text
            }
            Answer::Both { .. } => {
                let mut merge = self.merge.clone();
                let place = merge.make_place(region);
                merge.answer(place, answer.clone());
                String::from_utf8(merge.text_of_region(region).into_owned()).unwrap()
            }
        }
    }

    /// Remembers what was there, before a change about `about`.
    fn change(&mut self, before: Vec<Held>, about: Option<usize>) {
        if self.regions != before {
            self.undo.push((before, about));
            self.redo.clear();
            self.at = about.or(self.at);
        }
    }

    /// Puts whole lines into regions, and gives the last line above each and
    /// their own an end where something is below.
    fn put(&mut self, texts: &[(usize, String)]) {
        for (region, text) in texts {
            (self.regions[*region].text, self.regions[*region].lent) = (text.clone(), None);
        }
        let has_text = |regions: &[Held]| regions.iter().rposition(|held| !held.text.is_empty());
        let above = texts.iter().filter_map(|(region, _)| has_text(&self.regions[..*region]));
        let touched: Vec<usize> = above.chain(texts.iter().map(|(region, _)| *region)).collect();
        for region in touched {
            let has_below = has_text(&self.regions[region + 1..]).is_some();
            let Held { text, lent, .. } = &mut self.regions[region];
            if let Some(end) = lent.take() {
                text.truncate(text.len() - end.len());
            }
            if has_below && !text.is_empty() && !text.ends_with('\n') {
                let end = str::from_utf8(self.merge.line_end()).unwrap();
                text.push_str(end);
                *lent = Some(end.to_owned());
            }
        }
    }

    /// Answers a place, or opens it again without an answer.
    fn answer(&mut self, region: usize, answer: Option<&Answer>) {
        let before = self.regions.clone();
        let base = || self.lines(Side::Base, region).concat();
        let mut texts = vec![(region, answer.map_or_else(base, |it| self.answered(region, it)))];
        // The lines that a rule carried away are as their side moved them.
        let carried = self.regions[region].carries_to.take();
        if let Some(to) = carried.filter(|to| !self.regions[*to].typed) {
            let side =
                if self.merge.regions()[to].kind == Kind::Other { Side::Other } else { Side::One };
            texts.push((to, self.lines(side, to).concat()));
        }
        self.put(&texts);
        let held = &mut self.regions[region];
        (held.typed, held.answer) = (false, answer.cloned());
        held.standing = Some(if answer.is_some() { Standing::Settled } else { Standing::Open });
        self.change(before, Some(region));
    }

    fn accept(&mut self, region: usize) {
        let before = self.regions.clone();
        if self.regions[region].standing == Some(Standing::LookOver) {
            self.regions[region].standing = Some(Standing::Settled);
            self.change(before, Some(region));
        }
    }

    /// Who each byte of the text belongs to.
    fn owners(&self) -> Vec<usize> {
        let regions = self.regions.iter().enumerate();
        regions.flat_map(|(at, held)| std::iter::repeat_n(at, held.text.len())).collect()
    }

    /// The place without text at byte `at` that `whole_lines` or any letters
    /// put in there fill in.
    fn empty_place(&self, at: usize, whole_lines: bool) -> Option<usize> {
        let mut start = 0;
        let mut found = None;
        for (region, held) in self.regions.iter().enumerate() {
            if start == at && held.text.is_empty() && held.standing.is_some() {
                let is_here = self.at == Some(region);
                let is_open = held.standing == Some(Standing::Open);
                if is_here {
                    return Some(region);
                }
                if whole_lines && is_open && found.is_none() {
                    found = Some(region);
                }
            }
            start += held.text.len();
        }
        found
    }

    fn typing(&mut self, edits: &[(Range<usize>, String)]) {
        let before = self.regions.clone();
        let (text, mut owners) = (self.text(), self.owners());
        let mut bytes = text.clone().into_bytes();
        let mut typed: Vec<usize> = Vec::new();
        for (range, put) in edits.iter().rev() {
            let (mut at, mut put) = (range.start, put.clone());
            let ends_line = |at: usize| at == 0 || text.as_bytes()[at - 1] == b'\n';
            let owner = if !range.is_empty() {
                owners[range.start]
            } else if let Some((whole, end)) = ["\r\n", "\n"]
                .into_iter()
                .filter(|end| text[at..].starts_with(end) && put.starts_with(end))
                .find_map(|end| Some((self.empty_place(at + end.len(), true)?, end)))
            {
                // A break and a line before a break are the line and a break
                // after it.
                at += end.len();
                put = put[end.len()..].to_owned() + end;
                whole
            } else if let Some(empty) = self.empty_place(at, put.ends_with('\n'))
                && !["\r\n", "\n"]
                    .iter()
                    .any(|end| text[at..].starts_with(end) && put.starts_with(end))
            {
                empty
            } else if at < owners.len() && ends_line(at) {
                owners[at]
            } else if at > 0 {
                owners[at - 1]
            } else {
                self.at.unwrap_or(self.regions.len() - 1)
            };
            typed.extend(&owners[range.clone()]);
            if !put.is_empty() {
                typed.push(owner);
            }
            let removed = at..at + range.len();
            bytes.splice(removed.clone(), put.bytes());
            owners.splice(removed, std::iter::repeat_n(owner, put.len()));
        }
        let text = String::from_utf8(bytes).unwrap();
        let mut start = 0;
        for (region, held) in self.regions.iter_mut().enumerate() {
            let len = owners.iter().filter(|owner| **owner == region).count();
            assert!(owners[start..start + len].iter().all(|owner| *owner == region), "{edits:?}");
            held.text = text[start..start + len].to_owned();
            start += len;
            if typed.contains(&region) {
                (held.typed, held.lent) = (true, None);
                held.standing = held.standing.map(|_| Standing::Settled);
            }
        }
        typed.sort_unstable();
        let about = typed.into_iter().find(|region| self.regions[*region].standing.is_some());
        if edits.iter().any(|(range, put)| !range.is_empty() || !put.is_empty()) {
            self.undo.push((before, about));
            self.redo.clear();
            self.at = about.or(self.at);
        }
    }

    /// Takes the last step back, or makes the next again.
    fn step(&mut self, back: bool) -> bool {
        let (from, to) =
            if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some((held, about)) = from.pop() else { return false };
        to.push((std::mem::replace(&mut self.regions, held), about));
        self.at = about.or(self.at);
        true
    }
}

/// Both, side by side, with what takes each step of the real one back.
struct Walk {
    draft: MergeDraft,
    plain: Plain,
    undo: Vec<MergeEdit>,
    redo: Vec<MergeEdit>,
}

impl Walk {
    fn new(draft: MergeDraft) -> Walk {
        let plain = Plain::of(&draft, (*draft.merge).clone());
        Walk { draft, plain, undo: Vec::new(), redo: Vec::new() }
    }

    fn edit(&mut self, edit: MergeEdit) {
        if let Some(back) = self.draft.apply(edit) {
            self.undo.push(back);
            self.redo.clear();
        }
    }

    fn step(&mut self, back: bool) {
        let (from, to) =
            if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(edit) = from.pop() {
            to.push(self.draft.apply(edit).expect("a step back or again fits"));
        }
        self.plain.step(back);
    }

    /// One thing that a person does.
    fn go(&mut self, dice: &mut Dice) -> String {
        let region = dice.below(self.draft.regions().len());
        let places: Vec<usize> = self.draft.places().map(|place| place.region).collect();
        let place = (!places.is_empty()).then(|| places[dice.below(places.len())]);
        match (dice.below(20), place) {
            (0, Some(place)) => {
                self.edit(MergeEdit::accept(place));
                self.plain.accept(place);
                format!("accept {place}")
            }
            (1 | 2, Some(place)) => {
                self.edit(MergeEdit::reopen(place));
                self.plain.answer(place, None);
                format!("reopen {place}")
            }
            (3..=7, Some(place)) => {
                let answer = dice.answer(&self.draft, place);
                self.edit(MergeEdit::answer(place, answer.clone()));
                self.plain.answer(place, Some(&answer));
                format!("answer {place} with {answer:?}")
            }
            (8, _) => {
                self.draft.apply(MergeEdit::go_to(region));
                if self.draft.regions()[region].kind != Kind::Same {
                    self.plain.at = Some(region);
                }
                format!("go to {region}")
            }
            (9..=11, _) => {
                self.step(true);
                "undo".to_owned()
            }
            (12 | 13, _) => {
                self.step(false);
                "redo".to_owned()
            }
            _ => {
                let mut edits: Vec<(Range<usize>, String)> = Vec::new();
                for _ in 0..=dice.below(3) / 2 {
                    for (range, put) in dice.typed(&self.draft).ranges() {
                        let apart = |(other, _): &(Range<usize>, String)| {
                            range.end < other.start || other.end < range.start
                        };
                        if edits.iter().all(apart) {
                            edits.push((range.clone(), put.clone()));
                        }
                    }
                }
                edits.sort_by_key(|(range, _)| range.start);
                let kind = crate::document::EditKind::Typing;
                self.edit(MergeEdit::typed(Edit::new(edits.clone(), kind, true)));
                self.plain.typing(&edits);
                format!("type {edits:?}")
            }
        }
    }

    fn compare(&self, what: &str) {
        let (draft, plain) = (&self.draft, &self.plain);
        let steps = (plain.undo.len(), plain.redo.len());
        assert_eq!((self.undo.len(), self.redo.len()), steps, "{what}");
        let all = plain.text();
        assert_eq!(text(draft), all, "{what}");
        let mut start = 0;
        for (region, held) in plain.regions.iter().enumerate() {
            let bytes = start..start + held.text.len();
            start = bytes.end;
            let real = (draft.bytes(region), draft.is_typed(region), draft.parts[region].lent);
            assert_eq!(real, (bytes, held.typed, held.lent.is_some()), "{what}, region {region}");
            let standing = draft.place_at(region).map(|place| place.standing());
            assert_eq!(standing, held.standing, "{what}, region {region}");
        }
        let counts = (plain.count(Standing::Open), plain.count(Standing::LookOver));
        assert_eq!((draft.open(), draft.to_look_over()), counts, "{what}");
        assert_eq!(draft.at, plain.at, "{what}");
        match draft.result() {
            Ok(result) => {
                assert_eq!((counts.0, result.to_string()), (0, all.clone()), "{what}");
                let put_away = draft.to_merge();
                assert_eq!(put_away.result().unwrap(), all.as_bytes(), "{what}, put away");
            }
            Err(open) => assert_eq!(open.places, counts.0, "{what}"),
        }
    }
}

#[test]
fn a_long_walk_holds_to_a_plain_list_of_regions() {
    let steps = std::env::var("STEPS").map_or(20_000, |steps| steps.parse().unwrap());
    let mut dice = Dice(0x5EED_5EED_5EED_5EED);
    let mut gone = 0;
    while gone < steps {
        let first = if dice.below(20) == 0 { moved() } else { dice.draft() };
        let mut walk = Walk::new(first.clone());
        walk.compare("at first");
        for _ in 0..50 {
            let what = walk.go(&mut dice);
            walk.compare(&what);
            gone += 1;
        }
        while !walk.undo.is_empty() {
            walk.step(true);
        }
        walk.compare("all of it undone");
        // Where the person is, is no part of what is undone.
        walk.draft.at = first.at;
        assert_eq!(walk.draft, first);
    }
}
