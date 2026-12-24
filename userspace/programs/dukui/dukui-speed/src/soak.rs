// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows over and over, in one desktop, for as long as `for=SECONDS`
//! says, to find what grows with use.
//!
//! After each round the window server's private memory is said as the row
//! `soak`'s. At the end the last round is held to the second, as the first
//! round finds caches and files that are still cold: that memory, the
//! wake-ups of the rows that count them, and each row's median and 99th
//! percentile of the time to respond may each be 5 percent more. What grew
//! is named, a line each:
//!
//! ```text
//! SPEED-ROUND 3
//! SPEED soak private 9012 KiB
//! SPEED-SOAK-GREW idle wakes 2 3
//! SPEED-SOAK grew
//! ```

use std::time::{Duration, Instant};

use crate::machine;
use crate::report::{Amount, Report};
use crate::rows::{Row, Way};
use crate::stage::Stage;

/// How many parts of a hundred a number of the last round may be of the
/// second's.
const MOST: u128 = 105;

/// The span that `words` begin with, as `for=SECONDS`, and the words after
/// it.
///
/// # Errors
///
/// When SECONDS is not a number of seconds.
pub fn span<'a, 'w>(words: &'a [&'w str]) -> Result<(Option<Duration>, &'a [&'w str]), String> {
    let Some((value, rest)) =
        words.split_first().and_then(|(word, rest)| Some((word.strip_prefix("for=")?, rest)))
    else {
        return Ok((None, words));
    };
    let seconds = value.parse().map_err(|_| format!("`for={value}` is not a number of seconds"))?;
    Ok((Some(Duration::from_secs(seconds)), rest))
}

/// Plays `rows` round after round on `stage` until `span` has passed, and
/// three rounds at least, then says what grew. Returns whether every row
/// could be measured and nothing grew.
///
/// # Errors
///
/// When the window server's memory cannot be read.
pub fn run(stage: &mut Stage, way: Way, rows: &[&Row], span: Duration) -> Result<bool, String> {
    let began = Instant::now();
    let mut passed = true;
    let (mut second, mut last) = (Vec::new(), Vec::new());
    let mut round = 0;
    while round < 3 || began.elapsed() < span {
        round += 1;
        println!("SPEED-ROUND {round}");
        let (mut lines, measured) = crate::play(stage, way, rows);
        passed &= measured;
        lines.extend(memory(stage)?);
        if round == 2 {
            second.clone_from(&lines);
        }
        last = lines;
    }
    let grew = grown(&second, &last);
    grew.iter().for_each(|line| println!("SPEED-SOAK-GREW {line}"));
    println!("SPEED-SOAK {}", if grew.is_empty() { "kept" } else { "grew" });
    println!("SPEED-DONE {} rows", rows.len());
    Ok(passed && grew.is_empty())
}

/// The line of the window server's private memory now, printed and
/// returned.
fn memory(stage: &Stage) -> Result<Vec<String>, String> {
    let mut kib = 0;
    for &process in stage.window_server() {
        let memory = machine::memory(process)?;
        kib += memory.private + memory.swapped;
    }
    let mut report = Report::new("soak");
    report.say("private", Amount::Kib(kib));
    report.lines().iter().for_each(|line| println!("{line}"));
    Ok(report.lines().to_vec())
}

/// The numbers of `lines` that must not grow, as `(ROW NAME, value)`.
fn held(lines: &[String]) -> impl Iterator<Item = (String, u128)> {
    lines.iter().filter_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["SPEED", row, name, value, _unit] = words[..] else { return None };
        let holds = matches!(name, "private" | "wakes" | "response_median" | "response_p99");
        holds.then_some(())?;
        Some((format!("{row} {name}"), value.parse().ok()?))
    })
}

/// What of the round `second` is more than 5 percent larger in the round
/// `last`, as `ROW NAME WAS IS`.
fn grown(second: &[String], last: &[String]) -> Vec<String> {
    held(last)
        .filter_map(|(key, is)| {
            let (_, was) = held(second).find(|(of, _)| *of == key)?;
            (is * 100 > was * MOST).then(|| format!("{key} {was} {is}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_is_taken_from_the_head_of_the_words() {
        let hour = Some(Duration::from_hours(1));
        assert_eq!(span(&["for=3600", "timed"]), Ok((hour, &["timed"][..])));
        assert_eq!(span(&["timed"]), Ok((None, &["timed"][..])));
        assert!(span(&["for=an hour"]).is_err());
    }

    #[test]
    fn memory_wakes_and_response_times_may_grow_by_5_percent_and_no_more() {
        let round = |private: u64, wakes: u64, response: u64, build: u64| {
            [
                format!("SPEED soak private {private} KiB"),
                format!("SPEED idle wakes {wakes} times"),
                format!("SPEED typing response_median {response} ns"),
                format!("SPEED typing build_median {build} ns"),
                "SPEED-FAILED hover the window is gone".to_owned(),
            ]
        };
        let second = round(1000, 20, 4_000_000, 10);
        assert_eq!(grown(&second, &round(1050, 21, 4_200_000, 99)), Vec::<String>::new());
        assert_eq!(grown(&second, &round(900, 0, 1, 10)), Vec::<String>::new());
        assert_eq!(
            grown(&second, &round(1051, 22, 4_200_001, 10)),
            [
                "soak private 1000 1051",
                "idle wakes 20 22",
                "typing response_median 4000000 4200001"
            ]
        );
    }
}
