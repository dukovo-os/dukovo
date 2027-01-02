// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app says of a chart's axes and legend, where what DukUI chooses
//! does not suit.

use std::any::TypeId;
use std::rc::Rc;

use super::place::Place;
use super::ticks::Ticks;
use crate::Text;

/// What writes a tick's label.
#[derive(Clone)]
pub(super) struct Write {
    pub(super) write: Rc<dyn Fn(f64) -> Option<Text>>,
    /// The type of the function, which tells it from another.
    of: TypeId,
}

/// Describes an axis as it is drawn: its title, its ticks and their labels.
#[derive(Clone, Default)]
#[must_use]
pub struct Axis {
    pub(super) title: Option<Text>,
    pub(super) write: Option<Write>,
    pub(super) ticks: Option<Ticks>,
    /// Whether lines go across the chart at its ticks; none for as it is
    /// best, which is at the values and not at the places along.
    pub(super) grid: Option<bool>,
    pub(super) hidden: bool,
}

impl PartialEq for Axis {
    fn eq(&self, other: &Axis) -> bool {
        self.title == other.title
            && self.write.as_ref().map(|write| write.of)
                == other.write.as_ref().map(|write| write.of)
            && self.ticks == other.ticks
            && self.grid == other.grid
            && self.hidden == other.hidden
    }
}

impl Axis {
    /// The axis across the chart.
    pub fn x() -> Axis {
        Axis::default()
    }

    /// The axis up the chart.
    pub fn y() -> Axis {
        Axis::default()
    }

    /// No axis: neither ticks, nor labels, nor lines.
    pub fn hidden() -> Axis {
        Axis { hidden: true, ..Axis::default() }
    }

    /// Says over the axis what it counts.
    pub fn title(mut self, title: impl Into<Text>) -> Axis {
        self.title = Some(title.into());
        self
    }

    /// Writes each value with `write`, on the ticks, in the readout and for
    /// the screen reader: `|degrees: f64| t!("degrees", degrees)`. It must
    /// capture nothing.
    pub fn format<P: Place, F: Fn(P) -> Text + 'static>(mut self, write: F) -> Axis {
        const {
            assert!(
                size_of::<F>() == 0,
                "a function that writes an axis's labels must capture nothing: a chart tells it \
                 from another by its type"
            );
        }
        let of = TypeId::of::<F>();
        let write = move |number| P::of_number(number).map(&write);
        self.write = Some(Write { write: Rc::new(write), of });
        self
    }

    /// Puts the ticks where `ticks` says.
    pub fn ticks(mut self, ticks: Ticks) -> Axis {
        self.ticks = Some(ticks);
        self
    }

    /// Draws a line across the chart at each tick, or none.
    pub fn grid(mut self, grid: bool) -> Axis {
        self.grid = Some(grid);
        self
    }
}

/// Says whether a chart's legend shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Legend {
    /// When there are two series or more, a pie, or squares shaded from
    /// little to much.
    #[default]
    Automatic,
    /// Never.
    Hidden,
}
