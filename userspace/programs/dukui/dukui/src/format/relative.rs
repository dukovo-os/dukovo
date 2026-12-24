// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long ago or from now an instant is (`format::relative`).
//!
//! The words are messages with the IDs `dukui-format-relative-*`, one for
//! each unit and each direction, whose plural forms a language's translation
//! sets: ICU4X's relative time formatter is still experimental, so the CLDR
//! phrases come with the translations.

use crate::Text;
use crate::time::DateTime;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;
const MONTH: u64 = 30 * DAY;
const YEAR: u64 = 365 * DAY;

/// Writes `when` as a distance from `now`: "3 minutes ago", "in 2 hours", or
/// "now" within the minute. The unit is the largest that fits whole, and
/// the count is rounded down: 89 minutes is "1 hour ago".
#[must_use]
pub fn relative(when: DateTime, now: DateTime) -> Text {
    let past = when <= now;
    let apart = if past { now - when } else { when - now }.as_secs();
    let (unit, count) = match apart {
        0..MINUTE => return Text::message("dukui-format-relative-now"),
        MINUTE..HOUR => ("minutes", apart / MINUTE),
        HOUR..DAY => ("hours", apart / HOUR),
        DAY..WEEK => ("days", apart / DAY),
        WEEK..MONTH => ("weeks", apart / WEEK),
        MONTH..YEAR => ("months", apart / MONTH),
        _ => ("years", apart / YEAR),
    };
    let direction = if past { "ago" } else { "in" };
    Text::message(format!("dukui-format-relative-{unit}-{direction}")).arg("count", count)
}
