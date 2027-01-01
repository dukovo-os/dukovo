// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way of a text's numbers from what it showed to what it is to show
//! (`text(..).rolling()`).
//!
//! The window wakes for it once a refresh, and lays the text out again
//! where a number on the way differs from the last. No command runs and no
//! view is built. When a text does not count, look at whether it is the
//! same message with other numbers ([`Count::new`]).

use std::time::Duration;

use crate::text::{Arg, Parts, Text};

/// The longest a count takes: long enough to see how much came, and over
/// before the person waits for it.
const LONGEST: Duration = Duration::from_millis(600);

/// How long each number on the way shows, for a count of so few that it is
/// over sooner.
const EACH: Duration = Duration::from_millis(50);

/// The time from one step to the next, a refresh of most displays.
const STEP: Duration = Duration::from_millis(16);

/// The digits a number is shown with after its point at the most.
const FRACTION_MOST: i32 = 3;

/// The numbers of a text on their way.
#[derive(Clone, Debug)]
pub(super) struct Count {
    from: Text,
    to: Text,
    lasts: Duration,
    /// When it began on the window's clock: none until that first reached it.
    since: Option<Duration>,
    ran: Duration,
}

impl Count {
    /// The way from the numbers of `from` to those of `to`: none unless both
    /// are the same words round numbers, of which one differs.
    pub(super) fn new(from: Text, to: &Text) -> Option<Count> {
        let steps = steps(&from, to).filter(|steps| *steps > 0.0)?;
        let most = LONGEST.div_duration_f64(EACH);
        let lasts = EACH.mul_f64(steps.min(most));
        Some(Count { from, to: to.clone(), lasts, since: None, ran: Duration::ZERO })
    }

    /// The text it began from.
    pub(super) fn from(&self) -> &Text {
        &self.from
    }

    /// The text with its numbers where they are now.
    pub(super) fn shown(&self) -> Text {
        let left = 1.0 - self.ran.div_duration_f64(self.lasts);
        // Fast at first, and slower toward its end, where the eye reads it.
        toward(&self.from, &self.to, 1.0 - left.powi(3)).unwrap_or_else(|| self.to.clone())
    }

    pub(super) fn is_over(&self) -> bool {
        self.ran >= self.lasts
    }

    /// When the window's clock is next to reach it.
    pub(super) fn due(&self) -> Duration {
        self.since.map_or(Duration::ZERO, |since| since + self.ran + STEP)
    }

    /// The window's clock reached `now`. Returns whether it shows another
    /// text.
    pub(super) fn tick(&mut self, now: Duration) -> bool {
        let shown = self.shown();
        let since = *self.since.get_or_insert(now);
        self.ran = now.saturating_sub(since).min(self.lasts);
        self.is_over() || self.shown() != shown
    }
}

/// `text` with each number in it at `number`.
pub(super) fn with_numbers(text: &Text, number: f64) -> Text {
    let at_number = filled(text, |_, value| {
        Some(match value {
            Arg::Text(text) => Arg::Text(with_numbers(text, number)),
            Arg::Integer(_) => Arg::Integer(number.round() as i64),
            Arg::Number(_) => Arg::Number(number),
        })
    });
    at_number.unwrap_or_else(|| text.clone())
}

/// The message `text` with each argument as `value` has it, or none if that
/// has none for one. Words that are no message are as they are.
fn filled(text: &Text, value: impl Fn(&str, &Arg) -> Option<Arg>) -> Option<Text> {
    let Parts::Message { id, english, args } = text.parts() else { return Some(text.clone()) };
    let message = match english {
        Some(english) => Text::message_in(id.to_owned(), english),
        None => Text::message(id.to_owned()),
    };
    args.iter().try_fold(message, |message, (name, arg)| {
        Some(message.arg(name.clone(), value(name, arg)?))
    })
}

/// The argument `name` of `text`, if it is the same message as `other`.
fn argument<'a>(text: &'a Text, other: &Text, name: &str) -> Option<&'a Arg> {
    let Parts::Message { id, args, .. } = text.parts() else { return None };
    let Parts::Message { id: same, .. } = other.parts() else { return None };
    let mut args = args.iter().filter(|_| id == same);
    args.find(|(called, _)| called == name).map(|(_, arg)| arg)
}

/// The text `share` of the way from `from` to `to`, if they are the same but
/// for their numbers.
fn toward(from: &Text, to: &Text, share: f64) -> Option<Text> {
    if from == to {
        return Some(to.clone());
    }
    if !matches!(to.parts(), Parts::Message { .. }) {
        return None;
    }
    filled(to, |name, end| match (argument(from, to, name)?, end) {
        (Arg::Text(start), Arg::Text(end)) => Some(Arg::Text(toward(start, end, share)?)),
        (start, end) => {
            let (first, last) = (value(start)?, value(end)?);
            let unit = 10_f64.powi(fraction(last));
            let now = ((first + (last - first) * share) * unit).round() / unit;
            Some(match end {
                Arg::Integer(_) => Arg::Integer(now as i64),
                _ => Arg::Number(now),
            })
        }
    })
}

/// How many steps of the last digit shown the number farthest from its end
/// has to go, if `from` and `to` are the same but for their numbers.
fn steps(from: &Text, to: &Text) -> Option<f64> {
    // Whether the words are the same is what the way itself says.
    toward(from, to, 0.0)?;
    let Parts::Message { args, .. } = to.parts() else { return Some(0.0) };
    let each = args.iter().filter_map(|(name, end)| match (argument(from, to, name)?, end) {
        (Arg::Text(start), Arg::Text(end)) => steps(start, end),
        (start, end) => {
            let (first, last) = (value(start)?, value(end)?);
            Some((last - first).abs() * 10_f64.powi(fraction(last)))
        }
    });
    Some(each.fold(0.0, f64::max))
}

/// The number `arg` is, if it is a finite one.
fn value(arg: &Arg) -> Option<f64> {
    match arg {
        Arg::Text(_) => None,
        Arg::Integer(whole) => Some(*whole as f64),
        Arg::Number(number) => Some(*number).filter(|number| number.is_finite()),
    }
}

/// The digits `number` has after its point, so that the numbers on the way
/// to it have no more.
fn fraction(number: f64) -> i32 {
    let is_whole = |digits: &i32| {
        let moved = number * 10_f64.powi(*digits);
        (moved - moved.round()).abs() < 1e-6 * moved.abs().max(1.0)
    };
    (0..FRACTION_MOST).find(is_whole).unwrap_or(FRACTION_MOST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::number;

    const SECOND: Duration = Duration::from_secs(1);

    fn points(player: &str, points: i64) -> Text {
        Text::message("points").arg("player", player).arg("points", points)
    }

    /// What `count` shows at `after` its beginning.
    fn at(count: &Count, after: Duration) -> Text {
        let mut count = count.clone();
        count.tick(SECOND);
        count.tick(SECOND + after);
        count.shown()
    }

    #[test]
    fn a_number_goes_from_one_value_to_the_other_and_slower_toward_its_end() {
        let count = Count::new(points("Ada", 100), &points("Ada", 1_100)).unwrap();
        assert_eq!(at(&count, Duration::ZERO), points("Ada", 100));
        assert_eq!(at(&count, LONGEST / 2), points("Ada", 975));
        assert_eq!(at(&count, LONGEST), points("Ada", 1_100));
        let down = Count::new(points("Ada", 1_100), &points("Ada", 100)).unwrap();
        assert_eq!(at(&down, LONGEST / 2), points("Ada", 225));
    }

    #[test]
    fn it_wakes_the_window_once_a_refresh_until_it_is_there() {
        let mut count = Count::new(number(0), &number(1_000)).unwrap();
        let (mut now, mut wakes) = (SECOND, 0);
        while !count.is_over() {
            now = now.max(count.due());
            count.tick(now);
            wakes += 1;
        }
        assert_eq!(now, SECOND + STEP * 38, "the first refresh past its end");
        assert_eq!(wakes, 39);
    }

    #[test]
    fn a_small_change_takes_less_long() {
        let lasts = |to: f64| Count::new(number(10), &number(to)).unwrap().lasts;
        assert_eq!(lasts(11.0), EACH);
        assert_eq!(lasts(10.5), 5 * EACH);
        assert_eq!(lasts(1e12), LONGEST);
    }

    #[test]
    fn a_text_whose_words_change_or_whose_numbers_do_not_has_no_way() {
        assert!(Count::new(points("Ada", 5), &points("Ben", 9)).is_none());
        assert!(Count::new(points("Ada", 5), &points("Ada", 5)).is_none());
        assert!(Count::new(number(5), &points("Ada", 9)).is_none());
        assert!(Count::new(Text::data("5"), &Text::data("9")).is_none());
        assert!(Count::new(number(5), &number(f64::NAN)).is_none());
        assert!(Count::new(number(f64::INFINITY), &number(5)).is_none());
    }

    #[test]
    fn a_number_in_a_text_within_the_text_counts_with_the_digits_it_ends_with() {
        let share = |share: f64| Text::message("share").arg("part", number(share));
        let count = Count::new(share(0.0), &share(12.5)).unwrap();
        assert_eq!(at(&count, LONGEST / 2), share(10.9));
        assert_eq!(with_numbers(&share(12.5), 0.0), share(0.0));
        assert_eq!(with_numbers(&points("Ada", 7), 0.0), points("Ada", 0));
    }
}
