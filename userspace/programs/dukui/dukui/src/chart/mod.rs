// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Charts (section 13.5 of the design): an app says how each item of its
//! data is drawn, as [`chart!`](crate::chart!) of marks, and DukUI chooses
//! the scales, draws the axes and the legend, lets the person read it with
//! the pointer and the keys, and tells it to the screen reader.
//!
//! What an app gives goes through four steps, each a module: a mark's
//! functions fill columns of plain numbers (`lane`), all marks together make
//! the series and what they run over (`model`), those are cut to what the
//! pixels can show (`reduce`), and the widget draws that and answers the
//! person (`widget`). The first three know no window, so a long list goes
//! through them on the CPU pool.
//!
//! When a chart shows old data, the app changed items without
//! `Rows::make_mut` or gave the mark another `Rows` of the same number. When
//! it is empty, look at what the mark's function gives: `None` and a number
//! that is not finite are no reading.

mod axis;
mod element;
mod lane;
mod mark;
mod model;
mod motion;
mod paint;
mod place;
mod plan;
mod readout;
mod reduce;
mod rows;
mod said;
mod scale;
mod table;
mod ticks;
mod widget;
mod window;

pub use axis::{Axis, Legend};
pub use element::Chart;
pub use mark::{
    AnyX, Curve, Mark, Marks, Rule, area_mark, band_x, band_y, bar_mark, line_mark, point_mark,
    rect_mark, rule_x, rule_y, sector_mark,
};
pub use place::{Place, Placing};
pub use rows::{Data, Rows};
pub use scale::Scale;
pub use ticks::Ticks;

/// Draws its marks in one chart, over the same axes: what
/// [`line_mark`](crate::chart::line_mark) and its kin make, and `Option`s
/// and `Vec`s of them. All have the same type of x.
///
/// ```
/// use dukui::chart::Rows;
/// use dukui::prelude::*;
///
/// struct Day {
///     date: Date,
///     downloads: u32,
/// }
///
/// fn downloads<C>(days: &Rows<Day>, goal: Option<u32>) -> Element<C> {
///     chart![
///         line_mark(days, |day| (day.date, day.downloads)).series(Text::verbatim("Downloads")),
///         goal.map(|goal| rule_y(goal).label(Text::verbatim("Goal"))),
///     ]
///     .height(Length::Fixed(240.0))
/// }
/// ```
#[macro_export]
macro_rules! chart {
    ($($mark:expr),* $(,)?) => {{
        let mut chart = $crate::chart::Chart::empty();
        $(chart = chart.with($mark);)*
        chart
    }};
}

#[cfg(test)]
mod golden;
#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod odd_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod use_tests;
