// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A change to a draft as a recording of the app keeps it.

use super::edit::{Asks, Held, Swap};
use super::{Answer, MergeEdit, Rule, Side, State};
use crate::recording::kept::{Own, Unkept, own_lists, own_record, own_variants};

own_variants!(Side { Base, One, Other });
own_variants!(Rule { SameChange, OnlySpaces, Neighbors, Words, List, Moved });
own_variants!(Answer { One, Other, Neither; Both { one_first }, Lines(lines), Typed(text) });
own_variants!(State { Open; Filled { by, look_over }, Answered(answer) });
own_lists!((Side, u32), (usize, Held));
own_record!(Held { place, typed, lent, len });
own_record!(Swap { about, text, regions });
own_variants!(Asks {
    ;
    Type(edit),
    Answer(region, answer),
    Accept(region),
    AcceptAll(rule),
    Reopen(region),
    MakePlace(region),
    GoTo(region),
    ShowBefore(shown),
    Swap(swap),
});

impl Own for MergeEdit {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        self.0.keep()
    }

    fn back(from: &serde_json::Value) -> Option<MergeEdit> {
        Asks::back(from).map(MergeEdit)
    }
}
