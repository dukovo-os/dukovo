// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program that reads a file says of a text before that is the file
//! (ADR 1351).
//!
//! An app names one of the [`Check`]s, and each is a command of the system's
//! that is written here. It gets the text on its standard input, no variable
//! of the person's, and nothing else. It reads none of the text before it has
//! let go of all but its answer ([`sysapi::alone`]), so a text that gets the
//! better of it has the person's rights over nothing.
//!
//! When a check fails with "it did not end", run the same command by hand:
//! `service check --input NAME < FILE` has to say `checked` last.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use file_work::apps::Refused;
use file_work::said::Why;
use file_work::write::{Check, Mistake};
use manifest::unseen::shown_as_is;
use sysapi::alone::{DONE, SAID_MAX};

/// How long a check has.
const WITHIN: Duration = Duration::from_secs(5);

/// How many run at once at the most: each has a text of an app's and a
/// processor for a while.
const AT_ONCE: usize = 4;

/// The longest name of a service, in bytes, that is passed on. Which names
/// there can be is Spark's to say.
const NAME_MAX: usize = 255;

/// The checks that run. Every thread that needs it has it.
#[derive(Clone, Debug, Default)]
pub struct Checks {
    /// The number of the app's run that asked for each. An app has one at a
    /// time.
    running: Arc<Mutex<BTreeSet<u64>>>,
}

/// One that runs, which ends with it.
struct Turn<'a> {
    checks: &'a Checks,
    run: u64,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.checks.running().remove(&self.run);
    }
}

/// The command of `check`.
fn command(check: &Check) -> Result<Command, Refused> {
    let mut command = match check {
        Check::Service(name) => {
            // It is no option, whatever Spark makes of it.
            if name.starts_with('-') || name.len() > NAME_MAX || name.contains('\0') {
                return Err(Refused::Failed(Why::Name));
            }
            let mut command = Command::new("/system/commands/service");
            command.args(["check", "--input", name]);
            command
        }
        Check::Sshd => {
            let mut command = Command::new("/system/commands/sshd");
            command.args(["-t", "-f", "-"]);
            command
        }
    };
    command.env_clear().current_dir("/");
    Ok(command)
}

impl Checks {
    fn running(&self) -> MutexGuard<'_, BTreeSet<u64>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the app that runs as `run` have one, if there is room.
    fn turn(&self, run: u64) -> Result<Turn<'_>, Refused> {
        let mut running = self.running();
        if running.len() >= AT_ONCE || !running.insert(run) {
            return Err(Refused::Busy);
        }
        Ok(Turn { checks: self, run })
    }

    /// What `check` finds in the text that `text` gives, for the app that
    /// runs as `run`.
    ///
    /// # Errors
    ///
    /// [`Refused::Busy`], or why the text was not checked.
    pub fn check(
        &self,
        run: u64,
        check: &Check,
        text: impl FnOnce() -> Result<Vec<u8>, Refused>,
    ) -> Result<Vec<Mistake>, Refused> {
        let _turn = self.turn(run)?;
        let command = command(check)?;
        let said = say(command, text()?, WITHIN);
        let said = said.map_err(|error| failed(format!("the check: {error}")))?;
        mistakes(&said).ok_or_else(|| failed("the check did not end".into()))
    }
}

fn failed(why: String) -> Refused {
    Refused::Failed(Why::Other(why))
}

/// What `command` says of `text`, at most [`SAID_MAX`] bytes, once it ended
/// or `within` is over.
fn say(mut command: Command, text: Vec<u8>, within: Duration) -> io::Result<Vec<u8>> {
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    let ends = (child.stdin.take(), child.stdout.take());
    let said = ends.0.zip(ends.1).ok_or(io::ErrorKind::BrokenPipe.into());
    let said = said.and_then(|(mut to, from)| {
        // One that does not read its text to the end says all the same what
        // it said, and the pipe breaks once it is gone.
        thread::Builder::new().name("text".into()).spawn(move || to.write_all(&text))?;
        let (tell, told) = mpsc::channel();
        thread::Builder::new().name("said".into()).spawn(move || {
            let mut said = Vec::new();
            let read = from.take(SAID_MAX as u64).read_to_end(&mut said);
            tell.send(read.map(|_| said))
        })?;
        told.recv_timeout(within).map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    });
    end(&mut child);
    said
}

/// Ends `child` if it has not, and waits for that.
fn end(child: &mut Child) {
    // It fails for one that has ended, which is what is wanted.
    let _ = child.kill();
    let _ = child.wait();
}

/// The mistakes in what a check said; none if it did not say all of it.
fn mistakes(said: &[u8]) -> Option<Vec<Mistake>> {
    let said = String::from_utf8_lossy(said);
    let mut lines: Vec<&str> = said.strip_suffix('\n')?.lines().collect();
    (lines.pop()? == DONE).then(|| lines.into_iter().map(mistake).collect())
}

/// The mistake that a line tells of: `FILE:LINE:COLUMN: WORDS`, where the
/// numbers may be missing. The words may quote the text, so what hides in
/// them or turns them around stands as its escape.
fn mistake(line: &str) -> Mistake {
    let mut seen = String::new();
    for c in line.chars() {
        match c {
            c if c.is_control() => seen.push(' '),
            c if shown_as_is(c) => seen.push(c),
            c => seen.extend(c.escape_unicode()),
        }
    }
    let line = seen;
    let (at, words) = line.split_once(": ").unwrap_or(("", &line));
    let mut numbers = at.split(':').skip(1).map(str::parse);
    let mut number = || numbers.next().and_then(Result::ok);
    Mistake { line: number(), column: number(), words: words.to_owned() }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn at(line: Option<u32>, column: Option<u32>, words: &str) -> Mistake {
        Mistake { line, column, words: words.into() }
    }

    fn shell(does: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", does]);
        command
    }

    #[test]
    fn a_mistake_is_at_its_line_and_character_where_the_program_says_them() {
        let said = "web.toml:3:7: no `foo`: did you mean `for`?\nsshd_config:9: bad\n\
                    web.toml: it is not text\nchecked\n";
        let found = [
            at(Some(3), Some(7), "no `foo`: did you mean `for`?"),
            at(Some(9), None, "bad"),
            at(None, None, "it is not text"),
        ];
        assert_eq!(mistakes(said.as_bytes()).unwrap(), found);
        assert_eq!(mistakes(b"checked\n"), Some(Vec::new()));
        let clean = mistakes(b"a:1: \x1b[2Jx\nchecked\n").unwrap();
        assert_eq!(clean, [at(Some(1), None, " [2Jx")]);
        let turned = mistakes("a:1: no `\u{202e}kcab`\nchecked\n".as_bytes()).unwrap();
        assert_eq!(turned, [at(Some(1), None, "no `\\u{202e}kcab`")]);
    }

    #[test]
    fn a_check_that_did_not_end_has_found_nothing_out() {
        for said in ["", "web.toml:3:7: bad\n", "checked", "checked\nmore\n"] {
            assert_eq!(mistakes(said.as_bytes()), None, "{said:?}");
        }
    }

    #[test]
    fn a_check_gets_the_text_and_five_seconds_and_says_no_more_than_fits() {
        let text = b"a text\n".repeat(100_000);
        let said = say(shell("wc -c; echo checked"), text.clone(), WITHIN).unwrap();
        assert_eq!(String::from_utf8(said).unwrap().trim(), "700000\nchecked");
        let said = say(shell("echo checked"), text.clone(), WITHIN).unwrap();
        assert_eq!(said, b"checked\n", "the text need not be read");
        let said = say(shell("yes"), text.clone(), WITHIN).unwrap();
        assert_eq!(said.len(), SAID_MAX);
        let began = Instant::now();
        let late = say(shell("exec sleep 60"), text, Duration::from_millis(50));
        assert_eq!(late.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(began.elapsed() < Duration::from_secs(30), "it is ended");
    }

    #[test]
    fn an_app_names_a_check_and_never_a_command() {
        let command = |name: &str| command(&Check::Service(name.into()));
        for name in ["--input", "-", "a\0b", &"a".repeat(256)] {
            assert_eq!(command(name).map(drop), Err(Refused::Failed(Why::Name)), "{name:?}");
        }
        let odd = command("a; rm -r /").unwrap();
        let args: Vec<_> = odd.get_args().collect();
        assert_eq!(args, ["check", "--input", "a; rm -r /"], "it is one word");
        assert_eq!(odd.get_envs().count(), 0);
    }

    #[test]
    fn an_app_has_one_check_at_a_time_and_all_together_have_four() {
        let checks = Checks::default();
        let mut turns: Vec<Turn<'_>> = (0..4).map(|run| checks.turn(run).ok().unwrap()).collect();
        assert_eq!(checks.turn(9).map(drop), Err(Refused::Busy));
        turns.pop();
        assert_eq!(checks.turn(0).map(drop), Err(Refused::Busy), "it has one");
        assert!(checks.turn(9).is_ok());
    }
}
