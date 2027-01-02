// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chart says: a value and a place in the person's formats, the item
//! that the keys are on, and the summary that a chart without `.describe`
//! writes of its data (section 13.5 of the design).

use super::axis::Axis;
use super::element::ChartKind;
use super::mark::Shape;
use super::model::{Model, Series, Way};
use super::place::Counts;
use super::place::sealed::Placed;
use super::ticks::{Wall, length, number};
use crate::Text;
use crate::format::{self, DateStyle};
use crate::time::{Date, DateTime};

/// How many series a summary tells of; the table has the others.
const MOST_SAID: usize = 4;

/// The axis along, and the axis up, or the one at the end.
pub(super) fn axes(kind: &ChartKind, flat: bool, on_end: bool) -> (&Axis, &Axis) {
    let up = if on_end { &kind.y_axis_end } else { &kind.y_axis };
    if flat { (up, &kind.x_axis) } else { (&kind.x_axis, up) }
}

/// `value` of `way` in the person's formats, or as `axis` writes it.
pub(super) fn words(value: f64, way: &Way, axis: &Axis, wall: Wall) -> Text {
    if let Some(written) = axis.write.as_ref().and_then(|write| (write.write)(value)) {
        return written;
    }
    match way.counts {
        Counts::Numbers | Counts::Whole => number(value),
        // A place among the categories of the chart.
        Counts::Categories => match way.categories.get(value.max(0.0) as usize) {
            Some(category) => category.words.clone(),
            None => number(value),
        },
        Counts::Lengths => length(value, way.reach.map_or(0.0, |(_, high)| high)),
        Counts::Days => match Date::of_number(value) {
            Some(date) => format::date(date, DateStyle::Medium),
            None => number(value),
        },
        Counts::Moments => match DateTime::of_number(value) {
            Some(moment) => {
                let time = moment.time_in(wall.zone);
                let clock = if time.second() == 0 {
                    format::time(time)
                } else {
                    format::time_with_seconds(time)
                };
                let days = way.reach.map_or(0.0, |(low, high)| high - low) / 86_400.0;
                if days <= 1.0 {
                    return clock;
                }
                let date = format::date(moment.date_in(wall.zone), DateStyle::Medium);
                Text::message("dukui-chart-moment").arg("date", date).arg("time", clock)
            }
            None => number(value),
        },
    }
}

/// The value of `series` at `step`, or that there is no reading.
pub(super) fn value(
    model: &Model,
    kind: &ChartKind,
    series: &Series,
    step: Option<usize>,
    wall: Wall,
) -> Text {
    let axis = axes(kind, model.flat, series.on_end).1;
    let way = model.up_of(series.on_end);
    match step.filter(|step| series.reads(*step)) {
        None => Text::message("dukui-chart-no-reading"),
        Some(step) => {
            let shaded = series.shades.as_ref().map(|shades| shades.0[series.item(step)]);
            let one = match shaded {
                Some(shade) => number(shade),
                None => words(series.value(step), way, axis, wall),
            };
            match series.value_end(step) {
                Some(end) if shaded.is_none() => Text::message("dukui-chart-span")
                    .arg("from", one)
                    .arg("to", words(end, way, axis, wall)),
                _ => one,
            }
        }
    }
}

/// What the item of `series` at `step` is called: its own name, or where it
/// is.
pub(super) fn place(
    model: &Model,
    kind: &ChartKind,
    series: &Series,
    step: usize,
    wall: Wall,
) -> Text {
    let named = series.layer.and_then(|layer| kind.layers[layer].item_name.as_ref());
    let own = named.and_then(|names| names.at(series.item(step)));
    let axis = axes(kind, model.flat, false).0;
    own.unwrap_or_else(|| words(series.along(step), &model.along, axis, wall))
}

/// The same, and for a square what stands on both its sides.
pub(super) fn title(
    model: &Model,
    kind: &ChartKind,
    series: &Series,
    step: usize,
    wall: Wall,
) -> Text {
    let place = place(model, kind, series, step, wall);
    if series.shape != Shape::Rect || series.shades.is_none() || !series.reads(step) {
        return place;
    }
    let axis = axes(kind, model.flat, series.on_end).1;
    let up = words(series.value(step), model.up_of(series.on_end), axis, wall);
    Text::message("dukui-chart-item").arg("place", place).arg("value", up)
}

/// The item the keys are on, the one at the step of `series` or none at the
/// place along: "9:38, Read, 64".
pub(super) fn item(
    model: &Model,
    kind: &ChartKind,
    series: &Series,
    (step, along): (Option<usize>, f64),
    wall: Wall,
) -> Option<Text> {
    let place = match step {
        Some(step) => title(model, kind, series, step, wall),
        None => words(along, &model.along, axes(kind, model.flat, false).0, wall),
    };
    let value = value(model, kind, series, step, wall);
    let said = match &series.name {
        Some(name) => Text::message("dukui-chart-item-of").arg("series", name.clone()),
        None => Text::message("dukui-chart-item"),
    };
    Some(said.arg("place", place).arg("value", value))
}

/// A slice: "Photos, 42 GB, 38 percent".
pub(super) fn slice(model: &Model, kind: &ChartKind, slice: usize, wall: Wall) -> Option<Text> {
    let slice = model.slices.get(slice)?;
    let value = words(slice.value, &Way::default(), &kind.y_axis, wall);
    Some(
        Text::message("dukui-chart-slice")
            .arg("name", slice.name.clone())
            .arg("value", value)
            .arg("share", format::percent(slice.sweep)),
    )
}

/// The summary: what kind of chart it is, what it runs over, and for each
/// series how low and how high it goes and where it is highest.
pub(super) fn summary(model: &Model, kind: &ChartKind, wall: Wall) -> Text {
    let shape = kind.layers.first().map_or("line", |layer| match layer.shape {
        Shape::Area => "area",
        Shape::Bar => "bar",
        Shape::Point => "point",
        Shape::Rect => "square",
        Shape::Sector if layer.inner > 0.0 => "ring",
        Shape::Sector => "pie",
        _ => "line",
    });
    let mut said = Text::message("dukui-chart-kind").arg("kind", shape);
    let join = |before: Text, next: Text| {
        Text::message("dukui-chart-join").arg("before", before).arg("next", next)
    };
    if model.is_empty() {
        return join(said, Text::message("dukui-chart-empty"));
    }
    if !model.slices.is_empty() {
        for index in 0..model.slices.len().min(MOST_SAID) {
            if let Some(slice) = slice(model, kind, index, wall) {
                said = join(said, slice);
            }
        }
        return said;
    }
    if let Some((first, last)) = model.ends() {
        let axis = axes(kind, model.flat, false).0;
        let reach = Text::message("dukui-chart-reach")
            .arg("from", words(first, &model.along, axis, wall))
            .arg("to", words(last, &model.along, axis, wall));
        said = join(said, reach);
    }
    for series in model.series.iter().take(MOST_SAID) {
        if model.up_of(series.on_end).counts == Counts::Categories {
            continue;
        }
        let Some((low, high)) = series.ends else { continue };
        let axis = axes(kind, model.flat, series.on_end).1;
        let way = model.up_of(series.on_end);
        let message = match &series.name {
            Some(name) => Text::message("dukui-chart-series").arg("series", name.clone()),
            None => Text::message("dukui-chart-values"),
        };
        let line = message
            .arg("low", words(series.value(low), way, axis, wall))
            .arg("high", words(series.value(high), way, axis, wall))
            .arg("where", place(model, kind, series, high, wall));
        said = join(said, line);
    }
    for rule in model.rules.iter().take(MOST_SAID) {
        let Some(written) = &rule.words else { continue };
        let (along, up) = axes(kind, model.flat, rule.on_end);
        let (way, axis) = if rule.across == model.flat {
            (model.up_of(rule.on_end), up)
        } else {
            (&model.along, along)
        };
        let at = words(rule.at, way, axis, wall);
        let line = match rule.end {
            Some(end) => Text::message("dukui-chart-shaded")
                .arg("from", at)
                .arg("to", words(end, way, axis, wall)),
            None => Text::message("dukui-chart-line").arg("at", at),
        };
        said = join(said, line.arg("words", written.clone()));
    }
    said
}
