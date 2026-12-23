// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `update apply --tonight`: the system update that is staged now starts
//! at the end of tonight's window, the hour the apps update in too
//! (ADR 0565), when updated(8) restarts the machine.
//!
//! What was asked is a file of this start's, [`FILE`]: a restart before
//! then starts the update, and the file is gone with it. When to restart
//! is a plain function of when it was asked, the window and the time
//! ([`due`]): at the window's end, and never in the day after a night the
//! machine slept through.

use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use super::last::keep_in;
use crate::bundles::tonight::{LAST, NAP_MOST, Window};
use crate::util::{self, Fail};

/// When `--tonight` was asked, in seconds since 1970, 0644, replaced
/// whole.
const FILE: &str = "/system/live/sysupdate/restart-tonight";

/// How many seconds a day takes.
const DAY: u64 = 86_400;

/// When to restart, seen from now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Due {
    /// Now: the window just ended.
    Now,
    /// Not before this long; to be looked at again then.
    In(Duration),
}

/// When a restart asked at `asked` is due at `now`, both in seconds since
/// 1970, for `window`; `sod` says the seconds after local midnight of a
/// time.
///
/// One asked in the last minutes of the window is for the next, since no
/// app updates then any more. The wait is an hour at most, so that a
/// changed restart time is seen.
fn due(asked: u64, window: Window, now: u64, sod: &dyn Fn(u64) -> u32) -> Due {
    let next = window.ends_in(sod(now));
    let since_end = DAY - next;
    // Asked later than now is asked before the clock was set back.
    let in_time = asked > now || asked + LAST < now.saturating_sub(since_end);
    if since_end < LAST && in_time {
        return Due::Now;
    }
    Due::In(Duration::from_secs(next).min(NAP_MOST))
}

fn now() -> u64 {
    util::now_ns() / 1_000_000_000
}

/// Keeps that a restart is wanted tonight. Asked again, it is the night of
/// the first time, which the person was told.
///
/// # Errors
///
/// If the file cannot be written.
pub(super) fn want() -> Result<(), Fail> {
    if is_wanted() {
        return Ok(());
    }
    let file = Path::new(FILE);
    file.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| keep_in(file, &format!("{}\n", now())))
        .map_err(|why| util::failed(&FILE, why))
}

/// When a restart was asked for, if one was.
fn wanted() -> Option<u64> {
    let mut text = String::new();
    std::fs::File::open(FILE).ok()?.take(64).read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

/// Whether a restart is wanted tonight.
pub(super) fn is_wanted() -> bool {
    wanted().is_some()
}

/// When the restart that is wanted is due, for the restart time `restart`
/// of the settings.
pub(super) fn next(restart: Option<&str>) -> Option<Due> {
    let sod = crate::bundles::tonight::local_second_of_day;
    Some(due(wanted()?, Window::of(restart), now(), &sod))
}

/// Forgets it: it is done, or is off.
pub(super) fn forget() {
    match std::fs::remove_file(FILE) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => {
            println!("updated: cannot remove {FILE}: {}", util::strip_os_error(&why));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(seconds: u64) -> u32 {
        u32::try_from(seconds % DAY).unwrap()
    }

    /// `hours`:`minutes` on the day `day`.
    fn at(day: u64, hours: u64, minutes: u64) -> u64 {
        day * DAY + hours * 3600 + minutes * 60
    }

    fn mins(minutes: u64) -> Due {
        Due::In(Duration::from_mins(minutes))
    }

    #[test]
    fn the_restart_is_at_the_end_of_the_window_and_not_before() {
        let window = Window::of(None);
        let asked = at(9, 20, 0);
        assert_eq!(due(asked, window, asked, &utc), mins(60));
        assert_eq!(due(asked, window, at(10, 2, 30), &utc), mins(30));
        assert_eq!(due(asked, window, at(10, 3, 0), &utc), Due::Now);
        assert_eq!(due(asked, window, at(10, 3, 4), &utc), Due::Now);
    }

    #[test]
    fn a_night_the_machine_slept_through_is_no_restart_in_the_day() {
        let window = Window::of(None);
        let asked = at(9, 20, 0);
        assert_eq!(due(asked, window, at(10, 3, 5), &utc), mins(60));
        assert_eq!(due(asked, window, at(10, 9, 0), &utc), mins(60));
        assert_eq!(due(asked, window, at(11, 3, 0), &utc), Due::Now);
    }

    #[test]
    fn one_asked_as_the_window_ends_is_for_the_next_night() {
        let window = Window::of(None);
        let asked = at(9, 2, 57);
        assert_eq!(due(asked, window, at(9, 3, 0), &utc), mins(60));
        assert_eq!(due(asked, window, at(10, 3, 0), &utc), Due::Now);
        // One asked just after the end too.
        let asked = at(9, 3, 1);
        assert_eq!(due(asked, window, asked, &utc), mins(60));
    }

    #[test]
    fn a_clock_that_is_set_puts_no_restart_off() {
        let window = Window::of(None);
        // Set back by a day after it was asked.
        let asked = at(9, 20, 0);
        assert_eq!(due(asked, window, at(9, 2, 30), &utc), mins(30));
        assert_eq!(due(asked, window, at(9, 3, 0), &utc), Due::Now);
        // Summer time began in the night: 02:00 was 03:00.
        let summer = |seconds| utc(if seconds < at(10, 2, 0) { seconds } else { seconds + 3600 });
        assert_eq!(due(asked, window, at(10, 1, 59), &summer), mins(60));
        assert_eq!(due(asked, window, at(10, 2, 0), &summer), Due::Now);
    }

    #[test]
    fn the_restart_time_of_the_settings_ends_the_window() {
        let window = Window::of(Some("00:30"));
        let asked = at(9, 20, 0);
        assert_eq!(due(asked, window, at(10, 0, 10), &utc), mins(20));
        assert_eq!(due(asked, window, at(10, 0, 30), &utc), Due::Now);
    }
}
