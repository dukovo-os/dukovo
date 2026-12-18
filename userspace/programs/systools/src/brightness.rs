// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! brightness(1): the laptop panel's brightness, which sessiond(8) keeps.
//! It writes one request line to sessiond's socket (`brightness`,
//! `brightness up`, `brightness down` or `brightness 60`) and reads one
//! answer line, `ok PERCENT NAME TYPE` or `no` with the reason, as
//! session(1) does.
//!
//! When it fails, `service status sessiond` says whether sessiond runs
//! and what its log says; a machine whose kernel shows no backlight in
//! `/kernel/class/backlight` has none to set, and sessiond says so.

use serde::Serialize;

use crate::args::{Arg, Args};
use crate::session;
use crate::util::{Fail, fail, usage};

/// What the usage line says.
const USAGE: &str = "usage: brightness [up | down | PERCENT] [--json]";

/// What a person asked of the brightness.
#[derive(Debug, PartialEq, Eq)]
enum Change {
    /// Say the level, and change nothing.
    Read,
    /// One step brighter.
    Up,
    /// One step dimmer.
    Down,
    /// This percent, 0 to 100.
    To(u8),
}

impl Change {
    /// The change `word` asks for: `up`, `down`, or a percent with or
    /// without its `%`.
    fn parse(word: &str) -> Result<Change, String> {
        match word {
            "up" => Ok(Change::Up),
            "down" => Ok(Change::Down),
            _ => {
                let digits = word.strip_suffix('%').unwrap_or(word);
                // Plain digits only: `+3` parses as a number but is no
                // percent a person means.
                let plain = !digits.is_empty()
                    && digits.len() <= 3
                    && digits.bytes().all(|byte| byte.is_ascii_digit());
                match digits.parse::<u8>() {
                    Ok(percent) if plain && percent <= 100 => Ok(Change::To(percent)),
                    _ => Err(format!("not up, down or a percent from 0 to 100: {word}")),
                }
            }
        }
    }

    /// The line it sends sessiond.
    fn request(&self) -> String {
        match self {
            Change::Read => "brightness".to_string(),
            Change::Up => "brightness up".to_string(),
            Change::Down => "brightness down".to_string(),
            Change::To(percent) => format!("brightness {percent}"),
        }
    }
}

/// The brightness sessiond answers with, and what it comes from.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Level {
    /// The version of this document: 1.
    format: u32,
    /// How bright the panel is, in percent.
    percent: u8,
    /// The backlight's name in `/kernel/class/backlight`.
    backlight: String,
    /// `firmware` or `raw`, as the backlight's `type` file says.
    #[serde(rename = "type")]
    kind: String,
}

impl Level {
    /// The level in the text of an `ok` answer: `PERCENT NAME TYPE`.
    fn parse(text: &str) -> Result<Level, String> {
        let malformed = || format!("sessiond answered `{text}`, which is no brightness");
        let mut words = text.split(' ');
        let (Some(percent), Some(backlight), Some(kind), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Err(malformed());
        };
        let digits = !percent.is_empty() && percent.bytes().all(|byte| byte.is_ascii_digit());
        let percent = percent.parse::<u8>().ok().filter(|percent| digits && *percent <= 100);
        Ok(Level {
            format: 1,
            percent: percent.ok_or_else(malformed)?,
            backlight: backlight.to_string(),
            kind: kind.to_string(),
        })
    }
}

/// brightness(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (mut change, mut json) = (None, false);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            Arg::Long(name) if name == "help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            Arg::Operand(word) if change.is_none() => {
                let word = word.to_string_lossy();
                change =
                    Some(Change::parse(&word).map_err(|why| usage(format!("{why}\n{USAGE}")))?);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let request = change.unwrap_or(Change::Read).request();
    let level = Level::parse(&session::ask(&request)?).map_err(fail)?;
    if json {
        let text = serde_json::to_string(&level)
            .map_err(|why| fail(format!("cannot write JSON: {why}")))?;
        println!("{text}");
    } else {
        println!("{}%", level.percent);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_up_down_or_a_percent() {
        assert_eq!(Change::parse("up"), Ok(Change::Up));
        assert_eq!(Change::parse("down"), Ok(Change::Down));
        assert_eq!(Change::parse("60"), Ok(Change::To(60)));
        assert_eq!(Change::parse("60%"), Ok(Change::To(60)));
        assert_eq!(Change::parse("0"), Ok(Change::To(0)));
        assert_eq!(Change::parse("100%"), Ok(Change::To(100)));
        for wrong in ["", "%", "101", "-1", "+3", "6.5", "sixty", "60%%", "UP", "1000", "300"] {
            assert!(Change::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_requests_sessiond_reads() {
        assert_eq!(Change::Read.request(), "brightness");
        assert_eq!(Change::Up.request(), "brightness up");
        assert_eq!(Change::Down.request(), "brightness down");
        assert_eq!(Change::parse("60%").unwrap().request(), "brightness 60");
    }

    #[test]
    fn an_answer_is_a_percent_a_backlight_and_its_type() {
        let level = Level::parse("60 acpi_video0 firmware").unwrap();
        assert_eq!(
            level,
            Level {
                format: 1,
                percent: 60,
                backlight: "acpi_video0".into(),
                kind: "firmware".into()
            }
        );
        assert_eq!(
            serde_json::to_string(&level).unwrap(),
            r#"{"format":1,"percent":60,"backlight":"acpi_video0","type":"firmware"}"#
        );
        for wrong in [
            "",
            "60",
            "60 acpi_video0",
            "101 a raw",
            "x a raw",
            "60 a raw more",
            "-1 a raw",
            "+5 a raw",
        ] {
            assert!(Level::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_arguments_are_read_before_sessiond_is_asked() {
        let run = |words: &[&str]| {
            main(&mut Args::new("brightness", words.iter().map(Into::into).collect()))
        };
        for wrong in [&["up", "down"][..], &["--fast"], &["150"], &["-x"]] {
            let why = run(wrong).unwrap_err();
            assert!(why.usage, "{wrong:?}");
        }
        assert_eq!(run(&["--help"]).unwrap(), 0);
    }
}
