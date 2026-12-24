// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! power(8): puts the machine to sleep, keeps it awake while a command
//! runs, and says who keeps it awake and how it last slept. All of that is
//! asked of Spark at its power socket (spark(8), ADR 1182), whose words are
//! [`spark_api::power`]'s. What uses power, [`crate::power_usage`] says.
//!
//! `power sleep` returns once the machine is awake again, as the kernel
//! stops this program with every other meanwhile. When it fails, Spark's
//! lines in the log, `log --service spark`, say why. The `power-sleep` boot
//! test covers this file.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use spark_api::power::{Last, Request, SOCKET, Sleep, Status, WHO_MOST, WHY_MOST, woken};
use supplies::words;
use sysapi::numbered;

use crate::args::{Arg, Args};
use crate::power_usage;
use crate::priority::exec;
use crate::util::{self, Fail, fail, fail_with, usage};

const HELP: &str = "\
power [status] [--json]          who keeps the machine awake, and its last sleep
power sleep [--once] [--for TIME]
                                 put the machine to sleep, for TIME at the most
power awake [--why WHY] COMMAND  keep it from going to sleep by itself while
                                 COMMAND runs
power usage [--for TIME] [--all] [--json]
                                 what uses power, counted for TIME (10s)

TIME is a number of seconds, or numbers with units: 90s, 15m, 8h, 1h30m, 2d";

/// How long after the machine woke `--once` leaves it awake. A browser that
/// lost the connection to a machine that sleeps asks again as soon as it
/// answers; nobody has read that it is awake and wants it asleep so soon.
const ONCE_SECONDS: u64 = 10;

/// power(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    args.stop_at_operand();
    let verb = args.subcommand();
    match verb.as_ref().map(|verb| verb.to_string_lossy()).as_deref() {
        None | Some("status") => status(args),
        Some("sleep") => sleep(args),
        Some("awake") => awake(args),
        Some("usage") => uses(args),
        Some(other) => Err(usage(format!("no '{other}' here: status, sleep, awake or usage"))),
    }
}

/// `power status`.
fn status(args: &mut Args) -> Result<i32, Fail> {
    let mut json = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            Arg::Long(name) if name == "help" => {
                println!("{HELP}");
                return Ok(0);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let (answer, _) = ask(&Request::Status)?;
    if json {
        print!("{answer}");
        return Ok(0);
    }
    let status = Status::read(&answer).map_err(fail)?;
    for line in shown(&status, |seconds| util::local_time(seconds, "%a %b %e %H:%M")) {
        println!("{line}");
    }
    Ok(0)
}

/// `status` as lines to read, with `at` writing a time.
fn shown(status: &Status, at: impl Fn(i64) -> String) -> Vec<String> {
    let mut lines: Vec<String> = status
        .awake
        .iter()
        .map(|hold| {
            let user = util::user_name(hold.user);
            format!(
                "{} keeps the machine awake: {} (process {}, {user})",
                hold.who, hold.why, hold.pid
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push("Nothing keeps the machine awake.".to_string());
    }
    lines.push(match &status.last {
        None => "It has not slept since it started.".to_string(),
        Some(last) => format!(
            "It last slept for {}, until {}, and was woken by {}.",
            time(last.seconds),
            at(i64::try_from(last.woke_at).unwrap_or(i64::MAX)),
            last.woken_by.words()
        ),
    });
    if let Some(percent) = status.last.as_ref().and_then(rest) {
        lines.push(format!("Its processors rested for {percent}% of that sleep."));
    }
    lines
}

/// How much of `last` the processors rested, in percent, when the sleep was
/// long enough to say.
fn rest(last: &Last) -> Option<u64> {
    (last.seconds >= 60).then(|| last.at_rest.min(last.seconds) * 100 / last.seconds)
}

/// `power sleep [--once] [--for TIME]`.
fn sleep(args: &mut Args) -> Result<i32, Fail> {
    let (mut asked, mut once) = (Sleep::default(), false);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "for" => asked.for_seconds = Some(for_seconds(args)?),
            Arg::Long(name) if name == "once" => once = true,
            other => return Err(args.unknown(&other)),
        }
    }
    if once {
        let status = Status::read(&ask(&Request::Status)?.0).map_err(fail)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if just_awake(status.last.as_ref(), now) {
            println!("The machine has just slept, and stays awake.");
            return Ok(0);
        }
    }
    let (answer, _) = ask(&Request::Sleep(asked))?;
    let (reason, seconds) = woken(&answer).map_err(|why| {
        let code = if why.starts_with("only root") { 4 } else { 1 };
        fail_with(code, format!("the machine did not sleep: {why}"))
    })?;
    println!("Woken by {} after {}.", reason.words(), time(seconds));
    Ok(0)
}

/// Whether a sleep that ended as `last` says is what a request that comes
/// at `now`, in seconds since 1970, asked for already.
fn just_awake(last: Option<&Last>, now: u64) -> bool {
    last.is_some_and(|last| now.abs_diff(last.woke_at) < ONCE_SECONDS)
}

/// The value of `--for`.
fn for_seconds(args: &mut Args) -> Result<u64, Fail> {
    let text = args.text()?;
    seconds(&text)
        .ok_or_else(|| usage(format!("--for takes a time as 90s, 15m or 1h30m, not '{text}'")))
}

/// `power usage [--for TIME] [--all] [--json]`.
fn uses(args: &mut Args) -> Result<i32, Fail> {
    let (mut time, mut all, mut json) = (power_usage::SECONDS, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "for" => time = for_seconds(args)?,
            Arg::Long(name) if name == "all" => all = true,
            Arg::Long(name) if name == "json" => json = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let usage = power_usage::measure(time)?;
    if json {
        println!("{}", serde_json::to_string(&usage).map_err(|err| fail(err.to_string()))?);
        return Ok(0);
    }
    for line in power_usage::shown(&usage, all) {
        println!("{line}");
    }
    Ok(0)
}

/// `power awake [--why WHY] COMMAND [ARGUMENT...]`: becomes COMMAND, which
/// inherits the connection that keeps the machine awake, so that it ends
/// with it.
fn awake(args: &mut Args) -> Result<i32, Fail> {
    let mut why = None;
    let mut command: Vec<OsString> = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "why" => why = Some(args.text()?),
            Arg::Operand(word) => {
                command.push(word);
                command.extend(args.rest());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let Some(program) = command.first() else {
        return Err(usage("awake takes the command to run".into()));
    };
    let who = Path::new(program).file_name().unwrap_or(program);
    let words: Vec<_> = command.iter().map(|word| word.to_string_lossy()).collect();
    let request = Request::Awake {
        who: line(&who.to_string_lossy().replace(':', "-"), WHO_MOST),
        why: line(&why.unwrap_or_else(|| words.join(" ")), WHY_MOST),
    };
    let (answer, stream) = ask(&request)?;
    if let Some(why) = answer.strip_prefix("error: ") {
        return Err(fail(why.trim_end().to_string()));
    }
    let held = numbered::keep(stream.into());
    numbered::set_close_on_exec(held, false)?;
    Err(exec(&command))
}

/// `text` as `awake` takes it: without control characters, and at most
/// `most` bytes of it.
fn line(text: &str, most: usize) -> String {
    let mut line: String =
        text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    line.truncate(line.floor_char_boundary(most));
    line
}

/// Writes `request` to the power socket and reads the first line of the
/// answer; the connection stays open.
fn ask(request: &Request) -> Result<(String, UnixStream), Fail> {
    let mut stream = UnixStream::connect(SOCKET).map_err(|err| util::failed(&SOCKET, err))?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(&stream).read_line(&mut answer)?;
    Ok((answer, stream))
}

/// The seconds `text` says: a number of them, or numbers with units, as in
/// `1h30m`.
fn seconds(text: &str) -> Option<u64> {
    if let Ok(seconds) = text.parse::<u64>() {
        return (seconds > 0).then_some(seconds);
    }
    let mut total = 0u64;
    let mut rest = text;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let number: u64 = rest[..digits].parse().ok()?;
        let unit = match rest.as_bytes()[digits] {
            b's' => 1,
            b'm' => 60,
            b'h' => 3600,
            b'd' => 86400,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        rest = &rest[digits + 1..];
    }
    (total > 0).then_some(total)
}

/// `seconds` in words: `12 seconds`, `2 h 13 min`.
fn time(seconds: u64) -> String {
    match seconds {
        1 => "1 second".to_string(),
        0..60 => format!("{seconds} seconds"),
        _ => words::about(seconds).trim_start_matches("about ").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use spark_api::power::{Hold, Woken};

    use super::*;

    #[test]
    fn a_sleep_asked_for_twice_is_one() {
        let slept = |woke_at| Last { woke_at, woken_by: Woken::Timer, seconds: 60, at_rest: 59 };
        assert!(!just_awake(None, 1_000));
        assert!(just_awake(Some(&slept(1_000)), 1_000));
        assert!(just_awake(Some(&slept(1_000)), 1_009));
        assert!(!just_awake(Some(&slept(1_000)), 1_010));
        // The clock may be set back a little when the machine wakes.
        assert!(just_awake(Some(&slept(1_000)), 998));
    }

    #[test]
    fn a_time_is_seconds_or_numbers_with_units() {
        assert_eq!(seconds("90"), Some(90));
        assert_eq!(seconds("90s"), Some(90));
        assert_eq!(seconds("15m"), Some(900));
        assert_eq!(seconds("1h30m"), Some(5400));
        assert_eq!(seconds("2d"), Some(172_800));
        for wrong in ["", "0", "0m", "h", "1h30", "1w", "-5", "1.5h", "99999999999999999999d"] {
            assert_eq!(seconds(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_status_says_who_keeps_the_machine_awake_and_how_it_slept() {
        let mut status = Status::default();
        let at = |_| "Tue Dec 22 08:41".to_string();
        assert_eq!(
            shown(&status, at),
            ["Nothing keeps the machine awake.", "It has not slept since it started."]
        );
        status.awake.push(Hold { who: "make".into(), why: "make all".into(), pid: 41, user: 0 });
        status.last = Some(Last { woke_at: 1, woken_by: Woken::Lid, seconds: 7980, at_rest: 7979 });
        assert_eq!(
            shown(&status, at),
            [
                "make keeps the machine awake: make all (process 41, root)",
                "It last slept for 2 h 13 min, until Tue Dec 22 08:41, and was woken by the lid.",
                "Its processors rested for 99% of that sleep.",
            ]
        );
    }

    #[test]
    fn what_awake_says_is_one_line_that_fits() {
        assert_eq!(line("make\n\tall", 200), "make  all");
        assert_eq!(line("éé", 3), "é");
    }
}
