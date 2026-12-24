// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table: everything that began in the chosen stretch, a row each. It
//! says in words all that the lanes and the flame graph draw.

use std::cmp::Ordering;

use dukui::Truncate;
use dukui::format;
use dukui::prelude::*;
use trace_model::chosen::Chosen;
use trace_model::{Thing, Trace};

use super::command::TraceCommand;
use super::{Shows, Window, words};
use crate::look::Rows;

/// How many rows are listed at the most: far more than anybody reads, and
/// few enough that they are sorted before the person has looked up.
const LISTED_MOST: usize = 200_000;

/// What a table is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    /// When it began.
    At,
    /// What it is called.
    What,
    /// What it went to.
    To,
    /// How long it took.
    Took,
    /// How much of that it waited.
    Waited,
    /// How much it moved.
    Size,
}

/// The table's rows, and how they are shown.
pub struct Listing {
    /// What is listed.
    rows: Keys<Thing>,
    /// How it is sorted.
    sorts: Sorts<Column>,
    /// The chosen row.
    selection: Selection<Thing>,
}

impl Default for Listing {
    fn default() -> Listing {
        // Whoever opens the table asks what took the time.
        let sorts = Sorts::by(Column::Took).descending();
        Listing { rows: Keys::new(), sorts, selection: Selection::default() }
    }
}

impl Listing {
    /// Lists `rows`.
    pub fn take(&mut self, rows: Keys<Thing>) {
        self.rows = rows;
    }

    /// How they are sorted.
    pub fn sorts(&self) -> Sorts<Column> {
        self.sorts
    }

    /// Sorts what is listed next like this.
    pub fn sort(&mut self, sorts: Sorts<Column>) {
        self.sorts = sorts;
    }

    /// Chooses the row of `thing` alone, or none.
    pub fn select(&mut self, thing: Option<Thing>) {
        if self.selection.only() != thing.as_ref() {
            self.selection.clear();
            if let Some(thing) = thing {
                self.selection.select(thing);
            }
        }
    }
}

/// How many things `rows` have in `chosen`.
pub fn count(rows: &Rows, chosen: &Chosen) -> usize {
    chosen.count(rows.trace(), &rows.lanes().all)
}

/// What `rows` have in `chosen`, sorted by `sorts`: the first
/// [`LISTED_MOST`] of it.
pub fn listed(rows: &Rows, chosen: &Chosen, sorts: Sorts<Column>) -> Keys<Thing> {
    let trace = rows.trace();
    let mut things: Vec<Thing> =
        chosen.things(trace, &rows.lanes().all).take(LISTED_MOST).collect();
    if sorts != Sorts::by(Column::At) {
        things.sort_by(|a, b| sorts.compare(a, b, |column, a, b| compare(trace, *column, *a, *b)));
    }
    Keys::from(things)
}

/// How `a` and `b` are to each other in the column `column`.
fn compare(trace: &Trace, column: Column, a: Thing, b: Thing) -> Ordering {
    let took = |thing| {
        let time = trace.time(thing);
        time.end - time.start
    };
    let name = |thing| {
        let of_call = trace.call(thing).map(|call| call.name);
        trace.text(of_call.or_else(|| trace.span(thing).map(|span| span.name)).unwrap_or(0))
    };
    // What has no name of its own is named by what it is.
    let doing = |thing| trace.span(thing).map(|span| span.doing as u8);
    let subject = |thing| trace.text(trace.call(thing).map_or(0, |call| call.subject));
    let of_call = |of: fn(&trace_model::Call) -> u64| move |thing| trace.call(thing).map_or(0, of);
    match column {
        Column::At => trace.time(a).start.cmp(&trace.time(b).start),
        Column::What => name(a).cmp(name(b)).then_with(|| doing(a).cmp(&doing(b))),
        Column::To => subject(a).cmp(subject(b)),
        Column::Took => took(a).cmp(&took(b)),
        Column::Waited => {
            let waited = of_call(|call| call.waited_ns);
            waited(a).cmp(&waited(b))
        }
        Column::Size => {
            let amount = of_call(|call| call.amount);
            amount(a).cmp(&amount(b))
        }
    }
}

/// How much there is to know of a thing.
type Cell = fn(&Trace, Thing) -> Text;

fn at(trace: &Trace, thing: Thing) -> Text {
    words::moment(trace.time(thing).start, 4)
}

fn to(trace: &Trace, thing: Thing) -> Text {
    let subject = trace.call(thing).map_or(0, |call| call.subject);
    Text::data(&words::data(trace, subject))
}

fn took(trace: &Trace, thing: Thing) -> Text {
    let time = trace.time(thing);
    words::time(time.end - time.start)
}

fn waited(trace: &Trace, thing: Thing) -> Text {
    let waited = trace.call(thing).map_or(0, |call| call.waited_ns);
    if waited == 0 { Text::data("") } else { words::time(waited) }
}

fn size(trace: &Trace, thing: Thing) -> Text {
    let amount = trace.call(thing).map_or(0, |call| call.amount);
    if amount == 0 { Text::data("") } else { format::bytes(amount) }
}

fn from(trace: &Trace, thing: Thing) -> Text {
    words::place_of(trace, thing).map_or_else(|| Text::data(""), |place| words::place(&place))
}

impl Window {
    /// The table of what is chosen in `shows`. Where there is little room
    /// it has only the columns that say the most.
    pub(super) fn table(shows: &Shows, is_wide: bool) -> Element<TraceCommand> {
        let of = |cell: Cell| {
            move |window: &Window, thing: &Thing| {
                let words = window.trace().map(|trace| cell(trace, *thing));
                let words = text(words.unwrap_or_else(|| Text::data(""))).single_line();
                // The end of a path says the most.
                words.truncate(Truncate::Middle)
            }
        };
        // A path is often longer than its column.
        let paths = |window: &Window, thing: &Thing| {
            let path = window.trace().map_or_else(|| Text::data(""), |trace| to(trace, *thing));
            text(path.clone()).single_line().truncate(Truncate::Middle).tooltip(path)
        };
        let column = |title: Text, cell: Cell, wide: f64| {
            table_column(title, of(cell)).width(Length::Fixed(wide))
        };
        let number =
            |title: Text, cell: Cell, wide: f64| column(title, cell, wide).cell_align(Align::End);
        let columns = [
            number(t!("table-at"), at, 82.0).sort_key(Column::At).id("at"),
            table_column(t!("table-what"), of(words::name)).sort_key(Column::What).id("what"),
            table_column(t!("table-to"), paths).sort_key(Column::To).id("to").hidden(!is_wide),
            number(t!("table-took"), took, 74.0).sort_key(Column::Took).id("took"),
            number(t!("table-waited"), waited, 74.0)
                .sort_key(Column::Waited)
                .id("waited")
                .hidden(!is_wide),
            number(t!("table-size"), size, 74.0).sort_key(Column::Size).id("size").hidden(!is_wide),
            column(t!("table-from"), from, 150.0).id("from").hidden(!is_wide),
        ];
        let look = &shows.look;
        let words = if look.filter() == &trace_model::lanes::Filter::default() {
            t!("flame-nothing")
        } else {
            t!("flame-nothing-found")
        };
        let rows = table(Self::listed, columns)
            .sort(shows.listing.sorts, TraceCommand::Sort)
            .selection(&shows.listing.selection, TraceCommand::Select)
            .single()
            .row_name(|window: &Window, thing: &Thing| {
                window.trace().map_or_else(|| Text::data(""), |trace| words::in_full(trace, *thing))
            })
            .empty(text(words).caption())
            .accessible_name(t!("table-name"))
            .context_menu(|_: &Window| Self::call_menu())
            .id("table")
            .height(Length::Fill);
        let all = count(look.rows(), &look.below());
        let cut = (all > LISTED_MOST).then(|| {
            text(t!("table-cut", count = LISTED_MOST, all = all)).caption().padding(Space::Related)
        });
        col![cut, rows].spacing(0.0).into_element()
    }

    fn listed(&self) -> Keys<Thing> {
        self.shows().map_or_else(Keys::new, |shows| shows.listing.rows.clone())
    }
}

#[cfg(test)]
mod tests {
    use trace_model::sample::notes;

    use super::*;

    #[test]
    fn what_took_longest_comes_first_when_the_table_is_sorted_so() {
        let rows = Rows::new(std::sync::Arc::new(notes()));
        let trace = rows.trace();
        let late = trace.late().next().unwrap().0;
        let Thing::Frame(late) = late else { panic!("it is a frame") };
        let chosen = Chosen::Frame(late);
        let by_time = listed(&rows, &chosen, Sorts::by(Column::At));
        assert_eq!(by_time.len(), count(&rows, &chosen));
        let starts: Vec<u64> = by_time.iter().map(|thing| trace.time(*thing).start).collect();
        assert!(starts.is_sorted());

        let slowest = listed(&rows, &chosen, Sorts::by(Column::Took).descending());
        assert_eq!(slowest.len(), by_time.len());
        assert_eq!(slowest.first(), Some(&Thing::Frame(late)));
        let largest = listed(&rows, &chosen, Sorts::by(Column::Size).descending());
        let amount = trace.call(*largest.first().unwrap()).unwrap().amount;
        assert_eq!(amount, 217_088);
    }

    #[test]
    fn what_goes_on_as_a_stretch_begins_is_listed_for_it() {
        let rows = Rows::new(std::sync::Arc::new(notes()));
        let trace = rows.trace();
        let late = trace.time(trace.late().next().unwrap().0);
        let second = Chosen::Time(late.start + 12_000_000..late.end);
        let things = listed(&rows, &second, Sorts::by(Column::Took).descending());
        assert_eq!(things.len(), count(&rows, &second));
        assert_eq!(trace.time(*things.first().unwrap()), late, "the frame it is a part of");
    }
}
