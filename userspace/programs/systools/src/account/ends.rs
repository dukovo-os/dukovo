// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The options of `user add` and `user set` that give an account an end
//! date, or have its password changed at its next sign-in (ADR 1115).

use accounts::lifecycle::{Day, Expiry, LifecycleChange};

use crate::args::{Arg, Args};
use crate::util::{self, Fail, usage};

/// What `--expires`, `--change-password` and `--no-change-password` ask
/// for, as they were given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Wanted {
    expires: Option<Expiry>,
    change_password: Option<bool>,
}

impl Wanted {
    /// Takes `arg` if it is one of the options, reading its value from
    /// `args`: whether it was one. `never` is a word for `user set`
    /// only, as `lasting` says: a new account has no end date to take
    /// away.
    pub(super) fn take(&mut self, args: &mut Args, arg: &Arg, lasting: bool) -> Result<bool, Fail> {
        match arg {
            Arg::Long(l) if l == "expires" => {
                let word = args.text()?;
                self.expires = Some(expiry_of(&word, lasting)?);
            }
            Arg::Long(l) if l == "change-password" => self.mark(true)?,
            Arg::Long(l) if l == "no-change-password" && lasting => self.mark(false)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Records that the mark is to be `change`, unless the other was
    /// asked for.
    fn mark(&mut self, change: bool) -> Result<(), Fail> {
        if self.change_password.is_some_and(|asked| asked != change) {
            return Err(usage(
                "--change-password and --no-change-password do not go together".into(),
            ));
        }
        self.change_password = Some(change);
        Ok(())
    }

    /// Whether nothing was asked for.
    pub(super) fn is_empty(self) -> bool {
        self.expires.is_none() && self.change_password.is_none()
    }

    /// The day the account is asked to end on, if it is.
    pub(super) fn day(self) -> Option<Day> {
        self.expires.and_then(Expiry::day)
    }

    /// What it sends.
    pub(super) fn change(self) -> LifecycleChange {
        LifecycleChange { expires: self.expires, change_password: self.change_password }
    }
}

/// The end date `word` names: a day, or for `user set` (`lasting`) the
/// word `never`.
fn expiry_of(word: &str, lasting: bool) -> Result<Expiry, Fail> {
    let expiry = if lasting { Expiry::parse(word) } else { Day::parse(word).map(Expiry::After) };
    expiry.map_err(|why| usage(format!("--expires {why}")))
}

/// Today's day, on the machine's clock in its time zone.
pub(super) fn today() -> Day {
    let now = i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(0);
    // The local time of a real moment is a real day.
    Day::parse(&util::local_time(now, "%Y-%m-%d")).unwrap_or(Day { year: 2000, month: 1, day: 1 })
}

/// Whether ending an account after `day` ends it at once, because `day`
/// is before `today`.
pub(super) fn is_past(day: Day, today: Day) -> bool {
    day < today
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The options `words` give, as `user set` (`lasting`) or `user add`
    /// reads them.
    fn read(words: &[&str], lasting: bool) -> Result<Wanted, Fail> {
        let mut args = Args::new("user", words.iter().map(Into::into).collect());
        let mut wanted = Wanted::default();
        while let Some(arg) = args.next()? {
            if !wanted.take(&mut args, &arg, lasting)? {
                return Err(args.unknown(&arg));
            }
        }
        Ok(wanted)
    }

    fn day(year: u16, month: u8, day: u8) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn a_day_and_the_mark_are_taken() {
        let wanted = read(&["--expires", "2027-06-30", "--change-password"], true).unwrap();
        assert_eq!(wanted.day(), Some(day(2027, 6, 30)));
        assert_eq!(
            wanted.change(),
            LifecycleChange {
                expires: Some(Expiry::After(day(2027, 6, 30))),
                change_password: Some(true)
            }
        );
        assert!(!wanted.is_empty());
        assert!(read(&[], true).unwrap().is_empty());
        let joined = read(&["--expires=2027-06-30"], false).unwrap();
        assert_eq!(joined.day(), Some(day(2027, 6, 30)));
    }

    #[test]
    fn never_takes_the_end_date_away_for_user_set_only() {
        let never = read(&["--expires", "never"], true).unwrap();
        assert_eq!(never.change().expires, Some(Expiry::Never));
        assert_eq!(never.day(), None);
        assert!(!never.is_empty());
        let err = read(&["--expires", "never"], false).unwrap_err();
        assert!(err.usage);
        assert!(err.message.contains("no day"), "{}", err.message);
    }

    #[test]
    fn a_wrong_day_is_a_usage_error_that_says_how_to_write_it() {
        for wrong in ["2027-02-30", "tomorrow", "30-06-2027", "1999-01-01"] {
            let err = read(&["--expires", wrong], true).unwrap_err();
            assert!(err.usage, "{wrong}");
            assert!(err.message.starts_with("--expires "), "{}", err.message);
        }
        assert!(read(&["--expires"], true).unwrap_err().usage);
    }

    #[test]
    fn the_mark_and_its_undoing_do_not_go_together() {
        let err = read(&["--change-password", "--no-change-password"], true).unwrap_err();
        assert!(err.usage);
        assert!(err.message.contains("do not go together"), "{}", err.message);
        assert!(read(&["--no-change-password", "--change-password"], true).is_err());
        let twice = read(&["--no-change-password", "--no-change-password"], true).unwrap();
        assert_eq!(twice.change().change_password, Some(false));
        // A new account has no mark to take away.
        assert!(read(&["--no-change-password"], false).unwrap_err().usage);
    }

    #[test]
    fn only_a_day_before_today_ends_an_account_at_once() {
        let today = day(2027, 6, 30);
        assert!(is_past(day(2027, 6, 29), today));
        assert!(is_past(day(2026, 12, 31), today));
        assert!(!is_past(today, today));
        assert!(!is_past(day(2027, 7, 1), today));
    }
}
