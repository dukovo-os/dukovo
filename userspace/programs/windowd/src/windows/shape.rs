// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's aspect ratio (ADR 1055): the size nearest to what is
//! asked that has the content in the ratio and within the least and
//! the greatest. [`super::Framed::fitted`] is where it is used.

/// Which side of what is asked the shape follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lead {
    /// The width, as a drag of a side does.
    Width,
    /// The height, as a drag of the top or the bottom does.
    Height,
    /// The one that asks for the larger window, as a corner does.
    Larger,
    /// Neither: the largest size within what is asked.
    Fit,
}

/// The size of a surface whose content, all of it but `extra` rows,
/// is `ratio` wide to one high, as `lead` takes it from `wanted`.
/// The content stays within `least` and `most`, both of the whole
/// surface; where no size does, `least` wins.
pub fn keep(
    ratio: f64,
    (width, height): (i32, i32),
    lead: Lead,
    least: (i32, i32),
    most: (i32, i32),
    extra: i32,
) -> (i32, i32) {
    let content = |rows: i32| f64::from(rows.saturating_sub(extra).max(1));
    let from_height = content(height) * ratio;
    let asked = f64::from(width.max(1));
    let driver = match lead {
        Lead::Width => asked,
        Lead::Height => from_height,
        Lead::Larger => asked.max(from_height),
        Lead::Fit => asked.min(from_height),
    };
    let lowest = f64::from(least.0).max(content(least.1) * ratio).ceil();
    let highest = f64::from(most.0).min(content(most.1) * ratio).floor();
    let across = driver.min(highest).max(lowest).round().max(1.0);
    let down = (across / ratio).round().max(1.0);
    // Both are within an i32's range by the clamps above or by what was
    // asked.
    (across as i32, (down as i32).saturating_add(extra))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: (i32, i32) = (i32::MAX, i32::MAX);

    #[test]
    fn the_side_that_is_dragged_leads() {
        let keep = |wanted, lead| keep(2.0, wanted, lead, (1, 1), ANY, 0);
        assert_eq!(keep((300, 100), Lead::Width), (300, 150));
        assert_eq!(keep((300, 100), Lead::Height), (200, 100));
        assert_eq!(keep((300, 100), Lead::Larger), (300, 150));
        assert_eq!(keep((100, 300), Lead::Larger), (600, 300));
        assert_eq!(keep((300, 100), Lead::Fit), (200, 100));
        assert_eq!(keep((100, 300), Lead::Fit), (100, 50));
    }

    #[test]
    fn the_least_and_the_greatest_bound_both_sides_in_the_ratio() {
        let keep = |wanted| keep(2.0, wanted, Lead::Width, (100, 80), (400, 150), 0);
        assert_eq!(keep((50, 50)), (160, 80));
        assert_eq!(keep((900, 900)), (300, 150));
    }

    #[test]
    fn a_least_that_no_greatest_allows_wins() {
        assert_eq!(keep(1.0, (10, 10), Lead::Width, (200, 100), (150, 150), 0), (200, 200));
    }

    #[test]
    fn the_rows_of_a_shared_bar_are_not_content() {
        assert_eq!(keep(2.0, (300, 100), Lead::Width, (1, 1), ANY, 30), (300, 180));
        assert_eq!(keep(2.0, (300, 130), Lead::Height, (1, 1), ANY, 30), (200, 130));
    }
}
