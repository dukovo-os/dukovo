// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `storage raid test BAY`: the disk's own self-test, started, stopped,
//! waited for and shown ([`crate::selftest`]); `storage raid test` with no
//! bay shows every disk's. A disk passed through to the
//! system is tested as `diskhealth` and `hardware check` test it, by its
//! `sd` name.

use std::thread;

use serde::Serialize;

use super::{Raid, place};
use crate::diskhealth::{self, SelfTest, outcome_words};
use crate::hardware::drivetest::{self, Ended};
use crate::raid::find::disk_at;
use crate::raid::{Controller, Disk};
use crate::selftest::{self, Logged, Outcome, State, Test};
use crate::util::{Fail, fail, usage};

/// What `test BAY --json` gives.
#[derive(Serialize)]
struct Answer {
    disk: String,
    running: bool,
    percent_left: u8,
    short_minutes: Option<u32>,
    extended_minutes: Option<u32>,
    self_tests: Vec<SelfTest>,
}

/// A disk in the list `test --json` gives with no bay. What a disk that
/// runs no self-test cannot say is `None`.
#[derive(Serialize)]
struct Listed {
    id: u32,
    bay: Option<String>,
    disk: Option<String>,
    running: Option<bool>,
    percent_left: Option<u8>,
    short_minutes: Option<u32>,
    extended_minutes: Option<u32>,
    self_tests: Option<Vec<SelfTest>>,
}

#[derive(Serialize)]
struct List {
    disks: Vec<Listed>,
}

/// A disk's self-tests as its name answers: the state and the log.
type Tests = Option<(State, Vec<Logged>)>;

/// A disk with the name it is asked by and what it said.
type Asked<'a> = (&'a Disk, Option<String>, Tests);

fn asked(name: &str) -> Result<Tests, Fail> {
    let Some(state) = selftest::state(name)? else { return Ok(None) };
    Ok(Some((state, selftest::history(name)?.unwrap_or_default())))
}

/// Every disk of `controllers` with its place, its name and what `ask` says
/// of it. A disk that cannot be asked, such as one that has failed, is
/// listed as running none, unless no disk can be: then the reason is the
/// caller's, most often that it is not root.
fn all_tests<'a>(
    controllers: &'a [Controller],
    ask: &dyn Fn(&str) -> Result<Tests, Fail>,
) -> Result<Vec<Asked<'a>>, Fail> {
    let mut refused = None;
    let mut answered = false;
    let mut all = Vec::new();
    for controller in controllers {
        for disk in &controller.disks {
            let name = disk.os.clone().or_else(|| controller.member_name(disk));
            let tests = match name.as_deref().map(ask) {
                Some(Ok(tests)) => {
                    answered = true;
                    tests
                }
                Some(Err(error)) => {
                    refused.get_or_insert(error);
                    None
                }
                None => None,
            };
            all.push((disk, name, tests));
        }
    }
    match refused {
        Some(error) if !answered => Err(error),
        _ => Ok(all),
    }
}

fn listed(disk: &Disk, name: Option<String>, tests: Tests) -> Listed {
    let state = tests.as_ref().map(|(state, _)| state);
    let minutes = state.and_then(|state| state.minutes);
    Listed {
        id: disk.id,
        bay: disk.bay.clone(),
        disk: name,
        running: state.map(|state| state.running),
        percent_left: state.map(|state| state.percent_left),
        short_minutes: minutes.map(|m| m.0),
        extended_minutes: minutes.map(|m| m.1),
        self_tests: tests.map(|(_, log)| log.iter().filter_map(diskhealth::self_test).collect()),
    }
}

/// The test's state and the log, for a person.
fn text(bay: &str, name: &str, state: &State, log: &[Logged]) -> String {
    let mut text = format!("{bay} ({name}): ");
    if state.running {
        text.push_str(&format!("a self-test runs, {}% left\n", state.percent_left));
    } else {
        text.push_str("no self-test runs\n");
    }
    if let Some((short, extended)) = state.minutes {
        text.push_str(&format!(
            "  The disk says a short test takes {short} min and an extended one {extended} min.\n"
        ));
    }
    if log.is_empty() {
        text.push_str("  Its log holds no test.\n");
    }
    for test in log {
        let at = test.power_on_hours.map_or_else(String::new, |h| format!(", at {h} hours"));
        let how = outcome_words(test.outcome);
        text.push_str(&format!("  {}, {how}{at}\n", test.kind.name()));
    }
    text
}

impl Raid<'_> {
    /// The place in words and the name its test is asked for by.
    fn tested(&mut self, bay: &str) -> Result<(String, String), Fail> {
        let controller = self.controller(Some(bay))?;
        let disk = disk_at(&controller, bay).map_err(fail)?;
        let name = disk.os.clone().or_else(|| controller.member_name(disk));
        let name = name.ok_or_else(|| fail(format!("{} has no name to test", place(disk))))?;
        Ok((place(disk), name))
    }

    /// `test` with no bay: every disk's, of one controller with `-c`.
    pub(super) fn test_list(&mut self) -> Result<(), Fail> {
        let one = self.options.0.iter().any(|(name, _)| *name == "c");
        let controllers =
            if one { vec![self.controller(None)?] } else { crate::raid::read(self.root) };
        self.options.finish()?;
        let all = all_tests(&controllers, &asked)?;
        if self.json {
            let disks =
                all.into_iter().map(|(disk, name, tests)| listed(disk, name, tests)).collect();
            return self.print(&List { disks });
        }
        if all.is_empty() {
            writeln!(self.out, "No disk of a RAID controller was found.")?;
        }
        for (disk, name, tests) in all {
            match (name, tests) {
                (Some(name), Some((state, log))) => {
                    write!(self.out, "{}", text(&place(disk), &name, &state, &log))?;
                }
                _ => writeln!(self.out, "{}: runs no self-test", place(disk))?,
            }
        }
        Ok(())
    }

    pub(super) fn test_show(&mut self, bay: &str) -> Result<(), Fail> {
        let (place, name) = self.tested(bay)?;
        self.options.finish()?;
        let state = selftest::state(&name)?
            .ok_or_else(|| fail(format!("{place}: the disk runs no self-test")))?;
        let log = selftest::history(&name)?.unwrap_or_default();
        if self.json {
            let answer = Answer {
                disk: name,
                running: state.running,
                percent_left: state.percent_left,
                short_minutes: state.minutes.map(|m| m.0),
                extended_minutes: state.minutes.map(|m| m.1),
                self_tests: log.iter().filter_map(diskhealth::self_test).collect(),
            };
            return self.print(&answer);
        }
        write!(self.out, "{}", text(&place, &name, &state, &log))?;
        Ok(())
    }

    pub(super) fn test(&mut self, bay: &str, kind: &str) -> Result<i32, Fail> {
        let test = match kind {
            "short" => Some(Test::Short),
            "extended" => Some(Test::Extended),
            "stop" => None,
            _ => return Err(usage(format!("a test is short, extended or stop, not {kind}"))),
        };
        let wait = test.is_some() && self.options.flag("wait");
        self.options.finish()?;
        let (place, name) = self.tested(bay)?;
        let Some(test) = test else {
            selftest::abort(&name)?;
            writeln!(self.out, "The self-test of {place} is stopped.")?;
            return Ok(0);
        };
        let before = selftest::state(&name)?;
        selftest::start(&name, test)?;
        writeln!(self.out, "The {kind} self-test of {place} has started.")?;
        if !wait {
            writeln!(
                self.out,
                "It runs in the disk while the disk is used: `storage raid test {bay}` shows how \
                 far it is."
            )?;
            return Ok(0);
        }
        self.wait(&place, &name, test, before.as_ref())
    }

    /// Follows the test until it ends; 1 if it failed. Ctrl-C leaves the
    /// disk to finish it.
    fn wait(
        &mut self,
        place: &str,
        name: &str,
        test: Test,
        before: Option<&State>,
    ) -> Result<i32, Fail> {
        let out = &mut *self.out;
        let mut told = None;
        let ended = drivetest::wait(
            before.and_then(|state| state.newest.as_ref()),
            drivetest::bound(before.and_then(|state| state.minutes), test),
            &mut || {
                let state = selftest::state(name)?;
                if let Some(running) = state.filter(|state| state.running)
                    && told != Some(running.percent_left)
                {
                    told = Some(running.percent_left);
                    writeln!(out, "{}% left", running.percent_left)?;
                }
                Ok(state)
            },
            &mut |time| {
                thread::sleep(time);
                true
            },
        );
        let newest = match ended {
            Ended::Newest(newest) => newest,
            Ended::Unreadable(error) => return Err(error),
            Ended::TimedOut | Ended::Stopped => {
                return Err(fail(format!(
                    "{place}: the test has not ended in time; it may still be running"
                )));
            }
        };
        let Some(entry) = newest else {
            return Err(fail(format!("{place}: the disk's log holds no result of the test")));
        };
        writeln!(self.out, "The test of {place} {}.", ended_words(entry.outcome))?;
        Ok(i32::from(matches!(entry.outcome, Outcome::Failed { .. })))
    }
}

fn ended_words(outcome: Outcome) -> String {
    match outcome {
        Outcome::Passed => "passed".to_string(),
        other => format!(
            "did not pass: it {}",
            outcome_words(Some(other)).replace("aborted", "was aborted")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selftest::Kind;

    #[test]
    fn every_disk_is_listed_and_one_that_cannot_be_asked_hides_no_other() {
        let tree = crate::raid::fixture::Tree::new();
        tree.put(
            0,
            "disks",
            "id=4\tenclosure=32\tindex=0\tslot=0\nid=5\tenclosure=32\tindex=0\tslot=1\tos=sdb\n",
        );
        let controllers = crate::raid::read(tree.path());
        let idle = State { running: false, percent_left: 0, newest: None, minutes: Some((2, 90)) };
        let one_fails = |name: &str| match name {
            "sdb" => Err(fail("sdb: gone".into())),
            _ => Ok(Some((idle, Vec::new()))),
        };
        let all = all_tests(&controllers, &one_fails).unwrap();
        let listed: Vec<Listed> =
            all.into_iter().map(|(disk, name, tests)| listed(disk, name, tests)).collect();
        assert_eq!((listed[0].id, listed[0].disk.as_deref()), (4, Some("raid0:bay0")));
        assert_eq!(listed[0].running, Some(false));
        assert_eq!(listed[0].short_minutes, Some(2));
        assert_eq!((listed[1].disk.as_deref(), listed[1].running), (Some("sdb"), None));
        assert!(listed[1].self_tests.is_none());
        let none = |_: &str| -> Result<Tests, Fail> { Err(fail("not allowed".into())) };
        assert!(all_tests(&controllers, &none).is_err());
    }

    #[test]
    fn a_test_that_runs_and_the_log_are_said() {
        let state = State { running: true, percent_left: 40, newest: None, minutes: Some((2, 90)) };
        let log = [
            Logged { kind: Kind::Extended, outcome: None, power_on_hours: None },
            Logged {
                kind: Kind::Short,
                outcome: Some(Outcome::Failed { first_bad_sector: Some(7) }),
                power_on_hours: Some(12),
            },
        ];
        assert_eq!(
            text("Bay 4", "raid0:bay4", &state, &log),
            "Bay 4 (raid0:bay4): a self-test runs, 40% left\n  The disk says a short test takes \
             2 min and an extended one 90 min.\n  extended, running\n  short, failed at block 7, \
             at 12 hours\n"
        );
        let idle = State { running: false, minutes: None, ..state };
        assert_eq!(
            text("Bay 4", "sdb", &idle, &[]),
            "Bay 4 (sdb): no self-test runs\n  Its log holds no test.\n"
        );
    }
}
