// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said of a place, in the same words over its lines, above the result
//! and by the screen reader: where it stands, how its lines came, and which rule
//! filled it in.

use crate::Text;
use crate::merging::{Answer, Kind, MergeDraft, MergePlace, Rule, Side, Standing};

/// What the sides are called, and who settled what needed no person.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::controls) struct Names {
    pub(super) one: Text,
    pub(super) other: Text,
    /// As "Settled already"; nothing is said before the rest without it.
    pub(super) settled_by: Option<Text>,
}

/// Where a place of `count` stands: "Place 2 of 9, needs you".
pub(super) fn place_in_words(place: &MergePlace<'_>, count: usize) -> Text {
    let message = match place.standing() {
        Standing::Open => "dukui-merge-place-open",
        Standing::LookOver => "dukui-merge-place-look-over",
        Standing::Settled => "dukui-merge-place-settled",
    };
    Text::message(message).arg("number", place.number).arg("count", count)
}

/// A rule in one sentence.
pub(super) fn rule_in_words(rule: Rule) -> Text {
    Text::message(match rule {
        Rule::SameChange => "dukui-merge-rule-same-change",
        Rule::OnlySpaces => "dukui-merge-rule-only-spaces",
        Rule::Neighbors => "dukui-merge-rule-neighbors",
        Rule::Words => "dukui-merge-rule-words",
        Rule::List => "dukui-merge-rule-list",
        Rule::Moved => "dukui-merge-rule-moved",
    })
}

impl Names {
    pub(super) fn of(&self, side: Side) -> &Text {
        if side == Side::Other { &self.other } else { &self.one }
    }

    /// How the lines of a region came: "both, and you typed". None for a place
    /// that is open.
    pub(super) fn how(&self, draft: &MergeDraft, region: usize) -> Option<Text> {
        let typed = draft.is_typed(region);
        let place = draft.place_at(region);
        let came = match (draft.regions()[region].kind, &place) {
            (Kind::One, _) => Some(self.only(Side::One)),
            (Kind::Other, _) => Some(self.only(Side::Other)),
            (Kind::Alike, _) => Some(rule_in_words(Rule::SameChange)),
            (Kind::Same, _) => None,
            (_, Some(place)) => match (place.answer(), place.rule()) {
                (Some(Answer::Typed(_)), _) => return Some(Text::message("dukui-merge-you-typed")),
                (Some(answer), _) => Some(self.answer(answer)),
                (None, rule) => rule.map(rule_in_words),
            },
            (_, None) => None,
        };
        match (came, typed) {
            (Some(came), true) => Some(Text::message("dukui-merge-and-typed").arg("how", came)),
            (None, true) => Some(Text::message("dukui-merge-you-typed")),
            (came, false) => came,
        }
    }

    /// What stands over a region's lines in the result.
    pub(in crate::controls) fn over(&self, draft: &MergeDraft, region: usize) -> Text {
        let how = self.how(draft, region);
        let Some(place) = draft.place_at(region) else {
            return self.settled(draft, region, how);
        };
        let stands = place_in_words(&place, draft.places().count());
        match how {
            Some(how) => {
                Text::message("dukui-merge-place-how").arg("place", stands).arg("how", how)
            }
            None => stands,
        }
    }

    /// What stands over lines that needed no person, which came as `how` says.
    fn settled(&self, draft: &MergeDraft, region: usize, how: Option<Text>) -> Text {
        let typed = draft.is_typed(region);
        if let (Some(how), Some(by), false) = (&how, &self.settled_by, typed) {
            return Text::message("dukui-merge-settled-by")
                .arg("who", by.clone())
                .arg("how", how.clone());
        }
        let side = match draft.regions()[region].kind {
            Kind::One => Side::One,
            Kind::Other => Side::Other,
            _ => return how.unwrap_or_else(|| Text::verbatim("")),
        };
        // It begins the sentence here.
        let only = Text::message("dukui-merge-only-alone").arg("side", self.of(side).clone());
        if typed { Text::message("dukui-merge-and-typed").arg("how", only) } else { only }
    }

    fn only(&self, side: Side) -> Text {
        Text::message("dukui-merge-only").arg("side", self.of(side).clone())
    }

    fn answer(&self, answer: &Answer) -> Text {
        match answer {
            Answer::One => Text::message("dukui-merge-took").arg("side", self.one.clone()),
            Answer::Other => Text::message("dukui-merge-took").arg("side", self.other.clone()),
            Answer::Both { one_first: true } => Text::message("dukui-merge-took-both"),
            Answer::Both { one_first: false } => {
                Text::message("dukui-merge-took-both-from").arg("side", self.other.clone())
            }
            Answer::Neither => Text::message("dukui-merge-took-neither"),
            Answer::Lines(lines) => {
                Text::message("dukui-merge-took-lines").arg("count", lines.len())
            }
            Answer::Typed(_) => Text::message("dukui-merge-you-typed"),
        }
    }
}
