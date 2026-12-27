// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A chart's data as a table of words, for who reads it better so: Ctrl+T
//! shows it on a surface of its own, and the screen reader has it as an
//! action.
//!
//! A table of more than [`MOST_ROWS`] places along would be no easier to
//! read than the chart, so it takes them together by a round step, each row
//! with the lowest and the highest of its values.

use std::rc::Rc;

use super::element::ChartKind;
use super::model::{Model, Series, Way};
use super::place::Counts;
use super::said;
use super::scale::round_step;
use super::ticks::Wall;

use crate::element::{Element, IntoElement, Node};
use crate::layout::scroll;
use crate::popover::{Ground, bubble};
use crate::{Text, TextTable, format};

/// The most rows a table has.
const MOST_ROWS: usize = 200;

/// The most squares a table lists, the first of them: a map of shades has a
/// few hundred, and no rows of one go together.
const MOST_SQUARES: usize = 2_000;

/// The largest a table is before it scrolls.
const MOST_WIDE: f64 = 480.0;
const MOST_HIGH: f64 = 320.0;

/// The table of `model` as a surface's content.
pub(super) fn content(model: &Model, kind: &ChartKind, wall: Wall) -> Rc<Node> {
    let table = TextTable::of_lines(lines(model, kind, wall));
    let shown: Element<()> = scroll(table.into_element().padding(8.0))
        .into_element()
        .max_width(MOST_WIDE)
        .max_height(MOST_HIGH);
    bubble(Ground::Sheet, shown.node)
}

/// The titles and the rows.
pub(super) fn lines(model: &Model, kind: &ChartKind, wall: Wall) -> Vec<Vec<Text>> {
    if !model.slices.is_empty() {
        return slices(model, kind, wall);
    }
    let (along, _) = said::axes(kind, model.flat, false);
    if let Some(shaded) = model.series.iter().find(|series| series.shades.is_some()) {
        return squares(model, kind, shaded, wall);
    }
    let title = along.title.clone().unwrap_or_else(|| Text::message("dukui-chart-place"));
    let value = |series: &Series| {
        let axis = said::axes(kind, model.flat, series.on_end).1;
        let named = series.name.clone().or_else(|| axis.title.clone());
        named.unwrap_or_else(|| Text::message("dukui-chart-value"))
    };
    let titles = std::iter::once(title).chain(model.series.iter().map(value)).collect();
    let mut lines = vec![titles];
    let places = places(model);
    if places.len() <= MOST_ROWS {
        lines.extend(places.into_iter().map(|along| {
            let named = model.series.iter().find_map(|series| Some((series, series.at(along)?)));
            let place = match named {
                Some((series, step)) => said::place(model, kind, series, step, wall),
                None => {
                    said::words(along, &model.along, said::axes(kind, model.flat, false).0, wall)
                }
            };
            let values = model
                .series
                .iter()
                .map(|series| said::value(model, kind, series, series.at(along), wall));
            std::iter::once(place).chain(values).collect()
        }));
    } else {
        lines.extend(spans(model).into_iter().map(|span| row(model, kind, span, wall)));
    }
    lines
}

/// A row for each slice: its name, its value and its share.
fn slices(model: &Model, kind: &ChartKind, wall: Wall) -> Vec<Vec<Text>> {
    let title = kind.x_axis.title.clone().unwrap_or_else(|| Text::message("dukui-chart-place"));
    let value = kind.y_axis.title.clone().unwrap_or_else(|| Text::message("dukui-chart-value"));
    let mut lines = vec![vec![title, value, Text::message("dukui-chart-share")]];
    lines.extend(model.slices.iter().take(MOST_ROWS).map(|slice| {
        let value = said::words(slice.value, &Way::default(), &kind.y_axis, wall);
        vec![slice.name.clone(), value, format::percent(slice.sweep)]
    }));
    lines
}

/// A row for each square: where it is along and up, and its amount.
fn squares(model: &Model, kind: &ChartKind, series: &Series, wall: Wall) -> Vec<Vec<Text>> {
    let (along, up) = said::axes(kind, model.flat, series.on_end);
    let title =
        |title: &Option<Text>| title.clone().unwrap_or_else(|| Text::message("dukui-chart-place"));
    let amount = series.name.clone().unwrap_or_else(|| Text::message("dukui-chart-value"));
    let mut lines = vec![vec![title(&along.title), title(&up.title), amount]];
    let way = model.up_of(series.on_end);
    lines.extend((0..series.len().min(MOST_SQUARES)).map(|step| {
        vec![
            said::words(series.along(step), &model.along, along, wall),
            said::words(series.value(step), way, up, wall),
            said::value(model, kind, series, Some(step), wall),
        ]
    }));
    lines
}

/// Each place along that an item is at, once, in order; one more than a
/// table has rows for says that there are too many.
fn places(model: &Model) -> Vec<f64> {
    let mut places = Vec::new();
    let mut next = model.ends().map(|(first, _)| first);
    while let Some(along) = next.filter(|_| places.len() <= MOST_ROWS) {
        places.push(along);
        next = model.next(along, true);
    }
    places
}

/// The spans that the places are taken together in, from a round number to
/// the next.
fn spans(model: &Model) -> Vec<(f64, f64)> {
    let Some((first, last)) = model.ends() else { return Vec::new() };
    let mut step = round_step((last - first) / MOST_ROWS as f64);
    if model.along.counts == Counts::Categories {
        step = step.ceil().max(1.0);
    }
    let begin = (first / step).floor() * step;
    let count = (((last - begin) / step).floor() as usize + 1).min(MOST_ROWS + 1);
    let from = |index: usize| begin + index as f64 * step;
    (0..count).map(|index| (from(index), from(index + 1))).collect()
}

/// The row of the places from `from` to before `to`.
fn row(model: &Model, kind: &ChartKind, (from, to): (f64, f64), wall: Wall) -> Vec<Text> {
    let along = said::axes(kind, model.flat, false).0;
    let ends =
        |from: Text, to: Text| Text::message("dukui-chart-span").arg("from", from).arg("to", to);
    let place = |value: f64| said::words(value, &model.along, along, wall);
    let values = model.series.iter().map(|series| {
        let steps = series.first_from(from)..series.first_from(to);
        let reads = steps.filter(|step| series.reads(*step));
        let highs = reads.map(|step| (step, series.value(step)));
        let most = highs.clone().max_by(|one, other| one.1.total_cmp(&other.1));
        let least = highs.min_by(|one, other| one.1.total_cmp(&other.1));
        let said = |step: usize| said::value(model, kind, series, Some(step), wall);
        match least.zip(most) {
            Some((least, most)) if least.1 != most.1 => ends(said(least.0), said(most.0)),
            Some((one, _)) => said(one.0),
            None => said::value(model, kind, series, None, wall),
        }
    });
    // Of categories, which are counted, the last one is among them.
    let last = if model.along.counts == Counts::Categories {
        (to - 1.0).min(model.along.categories.len() as f64 - 1.0)
    } else {
        to
    };
    let along = if last == from { place(from) } else { ends(place(from), place(last)) };
    std::iter::once(along).chain(values).collect()
}
