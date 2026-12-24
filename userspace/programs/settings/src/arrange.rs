// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens as the page Display has them, without drawing: what each
//! shows by the settings and by what `hardware screens` says of it, where
//! each is on the desktop, where one that is dragged comes to stand, and
//! what is written into windowd.json(5) for a change.
//!
//! What a layout is and which of one is good is not said here but by
//! `settings_file::screens`, which the window server goes by too.

use serde_json::{Map, Value, json};
use settings_file::screens::{self, Area, ModeSet, Places, Shown, Turn, lay_layout};

use crate::host::{Mode, Screen};

/// The most layouts kept in the person's file: more sets of screens than a
/// person plugs together, and few enough to look one up among.
const LAYOUTS_MOST: usize = 64;

/// The scales a screen can be set to, in percent: from one pixel a point to
/// four, in quarters.
pub(crate) const SCALES: (u32, u32, u32) = (100, 400, 25);

/// What is set of one screen; none for what neither entry says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Set {
    mode: Option<ModeSet>,
    scale: Option<f64>,
    turn: Option<Turn>,
    used: Option<bool>,
}

/// What `entries`, the value of `screens`, says of `screen`: the entry by
/// its name laid over the one by its monitor, key by key, and a value that
/// the window server would not take passed over, as it does.
fn set_of(entries: &Value, screen: &Screen) -> Set {
    let names = || [&screen.key, &screen.known_as].into_iter().filter(|name| !name.is_empty());
    let has = |key: &'static str| names().map(move |name| &entries[name][key]);
    let scale = |value: &Value| {
        let quarters = value.as_f64()? * 4.0;
        ((4.0..=16.0).contains(&quarters) && quarters.fract() == 0.0).then_some(quarters / 4.0)
    };
    let mode = |value: &Value| value.as_str().and_then(ModeSet::of);
    let turn = |value: &Value| value.as_u64().and_then(Turn::of_degrees);
    Set {
        mode: has("mode").find_map(mode),
        scale: has("scale").find_map(scale),
        turn: has("turn").find_map(turn),
        used: has("use").find_map(Value::as_bool),
    }
}

/// A screen as it is by the settings.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    /// What the machine says of it.
    pub(crate) screen: Screen,
    /// The mode it has, if it says any.
    pub(crate) mode: Option<Mode>,
    /// Its scale.
    pub(crate) scale: f64,
    /// Its turn.
    pub(crate) turn: Turn,
    /// Whether the desktop shows on it.
    pub(crate) used: bool,
    /// Its area of the desktop. One that is not in use has the size it
    /// would have, right of those that are.
    pub(crate) area: Area,
}

/// The mode of `screen` by `set`: the one that is set if the screen has it,
/// else the one it shows, else the one its monitor prefers.
fn mode_of(screen: &Screen, set: Set) -> Option<Mode> {
    let listed = screen.modes.iter().map(|mode| (mode.width, mode.height, mode.refresh_mhz));
    let chosen = set.mode.and_then(|wanted| wanted.among(listed));
    let preferred = || screen.modes.iter().find(|mode| mode.preferred);
    chosen
        .map(|at| screen.modes[at])
        .or(screen.mode)
        .or_else(|| preferred().or(screen.modes.first()).copied())
}

/// The layouts of `values`, each a value of `layouts`, laid over each other
/// in their order, as the window server lays its files.
pub(crate) fn layouts_of<'a>(values: impl IntoIterator<Item = &'a Value>) -> Vec<Places> {
    let mut layouts = Vec::new();
    for value in values {
        for layout in value.as_array().into_iter().flatten() {
            if let Some(places) = places_of(layout) {
                lay_layout(&mut layouts, places);
            }
        }
    }
    layouts
}

/// The places of one layout, if it is one.
fn places_of(layout: &Value) -> Option<Places> {
    let screens = layout["screens"].as_object()?;
    let place = |(screen, at): (&String, &Value)| {
        let whole = |at: &Value| at.as_i64().and_then(|at| i32::try_from(at).ok());
        match at.as_array()?.as_slice() {
            [x, y] => Some((screen.clone(), (whole(x)?, whole(y)?))),
            _ => None,
        }
    };
    let places: Option<Places> = screens.iter().map(place).collect();
    places.filter(|places| !places.is_empty())
}

/// What a layout looks at of each of the screens in use.
fn shown(placed: &[Placed]) -> Vec<Shown<'_>> {
    let used = placed.iter().filter(|placed| placed.used);
    used.map(|placed| Shown {
        name: &placed.screen.key,
        monitor: &placed.screen.known_as,
        size: (placed.area.width, placed.area.height),
    })
    .collect()
}

/// Each of `screens` as `entries`, the value of `screens`, and `layouts`
/// have it. A screen without a mode shows nothing and is left out.
pub(crate) fn placed(screens: &[Screen], entries: &Value, layouts: &[Places]) -> Vec<Placed> {
    let mut placed: Vec<Placed> = screens
        .iter()
        .filter_map(|screen| {
            let set = set_of(entries, screen);
            let mode = mode_of(screen, set)?;
            let (scale, turn) = (set.scale.unwrap_or(1.0), set.turn.unwrap_or_default());
            let (width, height) = screens::area((mode.width, mode.height), turn, scale);
            Some(Placed {
                screen: screen.clone(),
                mode: Some(mode),
                scale,
                turn,
                used: set.used != Some(false),
                area: Area { x: 0, y: 0, width, height },
            })
        })
        .collect();
    // With no screen set to be in use, the desktop shows on every one.
    if placed.iter().all(|placed| !placed.used) {
        placed.iter_mut().for_each(|placed| placed.used = true);
    }
    let (areas, _) = screens::places(&shown(&placed), layouts);
    let mut right = areas.iter().map(|area| area.right()).max().unwrap_or(0);
    let top = areas.iter().map(|area| area.y).min().unwrap_or(0);
    let mut areas = areas.into_iter();
    for one in &mut placed {
        if one.used {
            one.area = areas.next().unwrap_or(one.area);
        } else {
            // A gap tells it from those of the desktop.
            let x = right.saturating_add(one.area.width / 4);
            (one.area.x, one.area.y) = (x, top);
            right = one.area.right();
        }
    }
    placed
}

/// Which of `placed` the desktop takes for the main screen: the one that
/// `chosen`, the value of `main_screen`, names, or the largest, the first
/// of two as large. desktopd(8) knows a screen there by its name.
pub(crate) fn main_screen(placed: &[Placed], chosen: &Value) -> Option<usize> {
    let used = || placed.iter().enumerate().filter(|(_, placed)| placed.used);
    let pixels = |placed: &Placed| {
        placed.mode.map_or(0, |mode| u64::from(mode.width) * u64::from(mode.height))
    };
    let named = used().find(|(_, placed)| chosen.as_str() == Some(&placed.screen.key));
    let largest = || used().rev().max_by_key(|(_, placed)| pixels(placed));
    named.or_else(largest).map(|(at, _)| at)
}

/// Whether another of `placed` has a monitor of the same maker and model,
/// which then says nothing of which of the two is meant.
fn twin(placed: &[Placed], at: usize) -> bool {
    let its = &placed[at].screen.known_as;
    let same = placed.iter().filter(|other| &other.screen.known_as == its);
    same.count() > 1
}

/// `entries`, the value of `screens`, with `value` for `key` of the screen
/// `at` of `placed`, in the entry that the window server would write.
pub(crate) fn with_entry(
    mut entries: Value,
    placed: &[Placed],
    at: usize,
    key: &str,
    value: &Value,
) -> Value {
    let screen = &placed[at].screen;
    if !entries.is_object() {
        entries = Value::Object(Map::new());
    }
    let monitor = if twin(placed, at) { "" } else { screen.known_as.as_str() };
    let name_sets = !entries[&screen.key][key].is_null();
    let entry = screens::entry_key(&screen.key, monitor, name_sets);
    if !entries[entry].is_object() {
        entries[entry] = json!({});
    }
    entries[entry][key] = value.clone();
    entries
}

/// `layouts`, the value of the person's `layouts`, with one layout for the
/// screens in use of `placed`, which puts each at its place in `areas`, in
/// the order of the screens in use. `built` is the system's layouts.
pub(crate) fn with_layout(
    layouts: &Value,
    built: &Value,
    placed: &[Placed],
    areas: &[Area],
) -> Value {
    let shown = shown(placed);
    // A layout of the system's for these screens is passed over only by
    // one with the same keys.
    let theirs = layouts_of([built]);
    let theirs = theirs.iter().find(|layout| screens::by_layout(&shown, layout).is_some());
    let used = placed.iter().enumerate().filter(|(_, placed)| placed.used);
    let keys = used.map(|(at, one)| {
        let name = one.screen.key.as_str();
        match theirs {
            Some(layout) if layout.contains_key(name) => name,
            Some(_) => &one.screen.known_as,
            None if twin(placed, at) => name,
            None => screens::entry_key(name, &one.screen.known_as, false),
        }
    });
    // The corner of the whole desktop is at 0, 0, as it is side by side.
    let left = areas.iter().map(|area| area.x).min().unwrap_or(0);
    let top = areas.iter().map(|area| area.y).min().unwrap_or(0);
    let places: Places = keys
        .zip(areas)
        .map(|(key, area)| (key.to_owned(), (area.x - left, area.y - top)))
        .collect();
    // Every layout that would place these screens gives way to this one, as
    // the window server takes the first that does.
    let mut kept: Vec<Value> = layouts.as_array().cloned().unwrap_or_default();
    kept.retain(|layout| {
        places_of(layout).is_none_or(|layout| screens::by_layout(&shown, &layout).is_none())
    });
    let spare = kept.len().saturating_sub(LAYOUTS_MOST - 1);
    kept.drain(..spare);
    let corners: Map<String, Value> =
        places.into_iter().map(|(key, (x, y))| (key, json!([x, y]))).collect();
    kept.push(json!({ "screens": corners }));
    Value::Array(kept)
}

/// A side of a screen, or a way an arrow key moves one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Above,
    Below,
}

/// Where `moving` comes to stand when it is let go of where it is, among
/// `others`, which stay: the nearest place at which no two screens overlap
/// and all are in one piece, with an edge within `near` of another's in
/// line with it. None if there is no such place.
pub(crate) fn snapped(others: &[Area], moving: Area, near: i32) -> Option<Area> {
    let mut places = Vec::new();
    for other in others {
        // The rows at which it shares some of the other's side edge, and
        // the columns at which it shares some of its top or bottom.
        let rows = (other.y - moving.height + 1, other.bottom() - 1);
        let columns = (other.x - moving.width + 1, other.right() - 1);
        let row_lines = others
            .iter()
            .flat_map(|o| [o.y, o.bottom() - moving.height, o.y - moving.height, o.bottom()]);
        let column_lines = others
            .iter()
            .flat_map(|o| [o.x, o.right() - moving.width, o.x - moving.width, o.right()]);
        let along = |wanted: i32, (first, last): (i32, i32), lines: Vec<i32>| {
            let wanted = wanted.clamp(first, last);
            let within = lines.into_iter().filter(move |line| (first..=last).contains(line));
            let lines: Vec<i32> = within.collect();
            let snapped = lines.iter().copied().filter(|line| line.abs_diff(wanted) <= near as u32);
            let snapped = snapped.min_by_key(|line| line.abs_diff(wanted));
            std::iter::once(snapped.unwrap_or(wanted)).chain(lines)
        };
        for y in along(moving.y, rows, row_lines.collect()) {
            places.push(Area { x: other.x - moving.width, y, ..moving });
            places.push(Area { x: other.right(), y, ..moving });
        }
        for x in along(moving.x, columns, column_lines.collect()) {
            places.push(Area { x, y: other.y - moving.height, ..moving });
            places.push(Area { x, y: other.bottom(), ..moving });
        }
    }
    let good = |place: &Area| {
        let all: Vec<Area> = others.iter().copied().chain([*place]).collect();
        screens::check(&all).is_ok()
    };
    let far = |place: &Area| {
        let (x, y) = (i64::from(place.x - moving.x), i64::from(place.y - moving.y));
        x * x + y * y
    };
    places.into_iter().filter(good).min_by_key(far)
}

/// Where an arrow key to `way` puts `moving` among `others`: at that side
/// of the screen that reaches furthest there, their tops or their left
/// edges level. None where it is on that side of all already.
pub(crate) fn moved(others: &[Area], moving: Area, way: Side) -> Option<Area> {
    let there = others.iter().all(|other| match way {
        Side::Left => moving.right() <= other.x,
        Side::Right => moving.x >= other.right(),
        Side::Above => moving.bottom() <= other.y,
        Side::Below => moving.y >= other.bottom(),
    });
    if there {
        return None;
    }
    let others_of = others.iter();
    let other = match way {
        Side::Left => others_of.min_by_key(|other| other.x),
        Side::Right => others_of.max_by_key(|other| other.right()),
        Side::Above => others_of.min_by_key(|other| other.y),
        Side::Below => others_of.max_by_key(|other| other.bottom()),
    }?;
    let (x, y) = match way {
        Side::Left => (other.x - moving.width, other.y),
        Side::Right => (other.right(), other.y),
        Side::Above => (other.x, other.y - moving.height),
        Side::Below => (other.x, other.bottom()),
    };
    snapped(others, Area { x, y, ..moving }, 0)
}

/// Where the screen `at` of `placed` stands: at which side of which other,
/// the first in the order of the numbers that it touches.
pub(crate) fn beside(placed: &[Placed], at: usize) -> Option<(Side, usize)> {
    let its = placed.get(at).filter(|placed| placed.used)?.area;
    let touched = placed
        .iter()
        .enumerate()
        .find(|(other, one)| *other != at && one.used && its.touches(one.area));
    touched.map(|(other, one)| {
        let side = if its.x == one.area.right() {
            Side::Right
        } else if its.right() == one.area.x {
            Side::Left
        } else if its.bottom() == one.area.y {
            Side::Above
        } else {
            Side::Below
        };
        (side, other)
    })
}

#[cfg(test)]
mod tests;
