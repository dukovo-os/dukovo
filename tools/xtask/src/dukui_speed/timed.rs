// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench --dukui --timed`: what a person waits for, by the clock, in a
//! virtual machine under KVM on 4 CPUs, with a screen of 1920 by 1080 and
//! with one of 3840 by 2160 whose windows are drawn at scale 2.
//!
//! It reports and holds nothing to a budget: the clock's times differ from
//! one host to the next.

use std::fmt::Write as _;

use super::said::{Number, Said, Unit};
use super::{Guest, Speed, cmdline, screen_devices};
use crate::config::Profile;
use crate::process::step;
use crate::{Context, Ctx, Result, qemu};

/// How many CPUs the machine has.
const CPUS: u32 = 4;

/// A screen the rows are timed on.
struct Screen {
    /// Names the machine's files.
    name: &'static str,
    /// Heads its column.
    title: &'static str,
    width: u32,
    height: u32,
    /// How many pixels a point is across, where it is not 1.
    scale: Option<u32>,
}

const SCREENS: [Screen; 2] = [
    Screen {
        name: "dukui-timed-1080",
        title: "1920 by 1080",
        width: 1920,
        height: 1080,
        scale: None,
    },
    Screen {
        name: "dukui-timed-2160",
        title: "3840 by 2160 at scale 2",
        width: 3840,
        height: 2160,
        scale: Some(2),
    },
];

impl Screen {
    /// The words for `dukui-speed desktop` that time `rows`.
    fn words(&self, rows: &[String]) -> Vec<String> {
        let scale = self.scale.map(|scale| format!("scale={scale}"));
        let words = scale.into_iter().chain(["timed".to_owned()]);
        words.chain(rows.iter().cloned()).collect()
    }
}

/// Times `rows`, or every timed row for none, and writes
/// `out/bench/dukui-timed.md`, which also goes to `summary`.
///
/// # Errors
///
/// Without KVM, if the programs do not build, or a machine does not finish.
pub fn command(ctx: &Ctx, profile: Profile, rows: &[String], summary: Option<&str>) -> Result<()> {
    if !qemu::load_kvm(ctx)? {
        crate::bail!("--timed needs KVM, as an emulator's times say nothing: {}", qemu::kvm_fix());
    }
    let speed = Speed::build(ctx, profile)?;
    let mut said = Vec::new();
    for screen in &SCREENS {
        step(&format!("Timing DukUI's rows at {} (minutes)", screen.title));
        let guest = |rows: &[String]| Guest {
            name: screen.name,
            cmdline: cmdline(&screen.words(rows)),
            cpus: CPUS,
            kvm: true,
            devices: screen_devices(screen.width, screen.height).into(),
        };
        said.push((screen.title, Said::read(&speed.boot(ctx, rows, &guest)?)));
    }
    let report = report(&said);
    let path = speed.dir.join("dukui-timed.md");
    std::fs::write(&path, &report).context(|| format!("writing {}", path.display()))?;
    if let Some(summary) = summary {
        crate::bench::append(summary, &report)?;
    }
    eprintln!("\n{report}");
    Ok(())
}

/// The report, in Markdown: a line for each number of each row, with a
/// column for each screen of `said`, its title and what was said there.
fn report(said: &[(&str, Said)]) -> String {
    let mut out = String::from("## What DukUI's apps take, by the clock\n\n");
    let _ = writeln!(out, "Under KVM on {CPUS} CPUs. Nothing is held to these times.\n");
    let titles: Vec<&str> = said.iter().map(|(title, _)| *title).collect();
    let _ = writeln!(out, "| Row | Number | {} |", titles.join(" | "));
    let _ = writeln!(out, "| --- | --- |{}", " ---: |".repeat(said.len()));
    let mut numbers: Vec<(&str, &str)> = Vec::new();
    for number in said.iter().flat_map(|(_, said)| &said.numbers) {
        let key = (number.row.as_str(), number.name.as_str());
        if !numbers.contains(&key) {
            // A number that only a later screen has goes to the end of
            // its row, not of the table.
            let after = numbers.iter().rposition(|(row, _)| *row == key.0);
            numbers.insert(after.map_or(numbers.len(), |last| last + 1), key);
        }
    }
    for (row, name) in numbers {
        let cells: Vec<String> = said
            .iter()
            .map(|(_, said)| {
                let same = |number: &&Number| number.row == row && number.name == name;
                said.numbers
                    .iter()
                    .find(same)
                    .map_or_else(|| "-".into(), |number| amount(number.value, number.unit))
            })
            .collect();
        let _ = writeln!(out, "| {row} | {name} | {} |", cells.join(" | "));
    }
    for (title, said) in said {
        for failure in &said.failures {
            let _ = writeln!(
                out,
                "\n**{} could not be measured at {title}:** {}",
                failure.row, failure.why
            );
        }
    }
    out
}

/// A time in ms with two decimals, and a count as it is, with its unit.
pub(super) fn amount(value: u64, unit: Unit) -> String {
    match unit {
        Unit::Nanoseconds => {
            let hundredths = value.saturating_add(5_000) / 10_000;
            format!("{}.{:02} ms", hundredths / 100, hundredths % 100)
        }
        Unit::Kib => format!("{value} KiB"),
        Unit::Bytes => format!("{value} bytes"),
        Unit::Times => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_read_from_the_logs_with_the_screens_beside_each_other() {
        let low = "[ 9.0] spark[1]: SPEED typing frames 200 times\n\
                   [ 9.1] spark[1]: SPEED typing response_median 4125000 ns\n\
                   [ 9.2] spark[1]: SPEED memory private 9012 KiB\n";
        let high = "[ 9.0] spark[1]: SPEED typing frames 199 times\n\
                    [ 9.1] spark[1]: SPEED typing response_median 12004999 ns\n\
                    [ 9.2] spark[1]: SPEED typing seen_median 9000 ns\n\
                    [ 9.3] spark[1]: SPEED-FAILED memory the app is gone\n";
        let report = report(&[("small", Said::read(low)), ("large", Said::read(high))]);
        let table = "| Row | Number | small | large |\n\
                     | --- | --- | ---: | ---: |\n\
                     | typing | frames | 200 | 199 |\n\
                     | typing | response_median | 4.13 ms | 12.00 ms |\n\
                     | typing | seen_median | - | 0.01 ms |\n\
                     | memory | private | 9012 KiB | - |\n\
                     \n**memory could not be measured at large:** the app is gone\n";
        assert!(report.ends_with(table), "{report}");
    }

    #[test]
    fn the_large_screen_is_drawn_at_scale_2() {
        let rows = ["typing".to_owned()];
        assert_eq!(SCREENS[0].words(&rows), ["timed", "typing"]);
        assert_eq!(SCREENS[1].words(&rows), ["scale=2", "timed", "typing"]);
    }
}
