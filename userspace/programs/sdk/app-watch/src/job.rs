// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that is read while it runs, and that another thread can stop
//! with every program it started.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read as _};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// The longest line that is read of a program. A message of the compiler's
/// is far below it, but for one about code that a macro wrote.
const LINE_MOST: usize = 1 << 20;
/// How many of the last lines of a program's standard error are kept: what
/// Cargo says when it fails is at their end.
const SAID_MOST: usize = 100;
/// How many pieces of a program's output wait to be read, and how large one
/// is, which is what a pipe holds.
const PIECES_MOST: usize = 4;
const PIECE: usize = 64 << 10;
/// How soon a stop is seen by who waits for output.
const LOOKS_EVERY: Duration = Duration::from_millis(50);
/// How long the programs that a stop ended may take to be gone, which closes
/// their pipes: the next one may write the same files.
const GOING_MOST: Duration = Duration::from_secs(1);

/// Stops the programs that are run with it, from any thread.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stop(Arc<Mutex<Running>>);

#[derive(Debug, Default)]
struct Running {
    stopped: bool,
    child: Option<Child>,
}

impl Stop {
    /// Ends the program that runs, and lets none start.
    pub(crate) fn stop(&self) {
        let mut running = self.lock();
        running.stopped = true;
        if let Some(child) = &mut running.child {
            end(child);
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    fn lock(&self) -> MutexGuard<'_, Running> {
        // What it guards is whole at every step.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a program writes to one of its pipes, up to its end or until the
/// program is stopped. One that it started may have left its group and hold
/// the pipe open for as long as it runs, so a thread of its own reads the
/// pipe, which nobody waits for after a stop.
struct Output {
    pieces: mpsc::Receiver<io::Result<Vec<u8>>>,
    piece: io::Cursor<Vec<u8>>,
    stop: Stop,
    /// When it was seen to be stopped.
    stopped: Option<Instant>,
}

impl Output {
    fn of(mut pipe: impl io::Read + Send + 'static, stop: &Stop) -> Output {
        let (sender, pieces) = mpsc::sync_channel(PIECES_MOST);
        thread::spawn(move || {
            let mut piece = vec![0; PIECE];
            loop {
                let read = match pipe.read(&mut piece) {
                    Ok(0) => return,
                    Ok(read) => Ok(piece[..read].to_vec()),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => Err(error),
                };
                let is_last = read.is_err();
                if sender.send(read).is_err() || is_last {
                    return;
                }
            }
        });
        Output { pieces, piece: io::Cursor::default(), stop: stop.clone(), stopped: None }
    }
}

impl io::Read for Output {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.piece.read(into)?;
            if read > 0 || into.is_empty() {
                return Ok(read);
            }
            if self.stop.is_stopped()
                && self.stopped.get_or_insert_with(Instant::now).elapsed() > GOING_MOST
            {
                return Ok(0);
            }
            match self.pieces.recv_timeout(LOOKS_EVERY) {
                Ok(piece) => self.piece = io::Cursor::new(piece?),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
    }
}

/// What a program gave.
#[derive(Debug)]
pub(crate) struct Ran<T> {
    /// Whether it ended well.
    pub(crate) good: bool,
    /// What was read of its standard output.
    pub(crate) gave: T,
    /// The end of its standard error.
    pub(crate) said: String,
}

/// Runs `cmd` to its end, with `read` on its standard output and `heard` on
/// each line of its standard error. None if it was stopped.
///
/// # Errors
///
/// If it does not start.
pub(crate) fn run<T>(
    mut cmd: Command,
    stop: &Stop,
    mut heard: impl FnMut(&str) + Send,
    read: impl FnOnce(&mut dyn BufRead) -> T,
) -> io::Result<Option<Ran<T>>> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    in_a_group(&mut cmd);
    let (output, errors) = {
        let mut running = stop.lock();
        if running.stopped {
            return Ok(None);
        }
        let mut child = cmd.spawn()?;
        let ends = child.stdout.take().zip(child.stderr.take());
        running.child = Some(child);
        ends.ok_or_else(|| io::Error::other("a program without its output"))?
    };
    let (output, errors) = (Output::of(output, stop), Output::of(errors, stop));
    let (gave, said) = thread::scope(|scope| {
        let said = scope.spawn(move || {
            let mut said = VecDeque::new();
            // What cannot be read is as what was not said.
            let _ = lines(&mut BufReader::new(errors), |line| {
                let line = String::from_utf8_lossy(line);
                heard(&line);
                if said.len() == SAID_MOST {
                    said.pop_front();
                }
                said.push_back(line.into_owned());
            });
            Vec::from(said).join("\n")
        });
        let mut output = BufReader::new(output);
        let gave = read(&mut output);
        // A pipe that nobody empties would hold the program.
        let _ = io::copy(&mut output, &mut io::sink());
        (gave, said.join().unwrap_or_default())
    });
    let child = stop.lock().child.take();
    let good = child.map_or(Ok(false), |mut child| child.wait().map(|status| status.success()))?;
    Ok((!stop.is_stopped()).then_some(Ran { good, gave, said }))
}

/// Calls `heard` with each line of `from`, without its end. One longer than
/// [`LINE_MOST`] is passed over.
pub(crate) fn lines(from: &mut dyn BufRead, mut heard: impl FnMut(&[u8])) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = from.take(LINE_MOST as u64).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        if read == LINE_MOST && !line.ends_with(b"\n") {
            from.skip_until(b'\n')?;
            continue;
        }
        heard(line.trim_ascii_end());
    }
}

/// Has `cmd` run in a process group of its own, with the programs it starts:
/// Ctrl+C is for this one, which then ends them.
pub fn in_a_group(cmd: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    #[cfg(windows)]
    {
        /// `CREATE_NEW_PROCESS_GROUP`.
        const NEW_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(cmd, NEW_GROUP);
    }
}

/// Ends `child`, which [`in_a_group`] started, and on Unix the programs it
/// started.
pub fn end(child: &mut Child) {
    #[cfg(unix)]
    {
        let group = rustix::process::Pid::from_child(child);
        // One that has ended is not there to be ended.
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    // On Windows this ends `child` alone. Cargo has the programs it starts end
    // with it; what an app or a program of tests started runs on.
    #[cfg(not(unix))]
    let _ = child.kill();
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn a_line_that_is_too_long_is_passed_over_and_the_next_is_heard() {
        let text = format!("one\r\n{}\ntwo\nthree", "x".repeat(LINE_MOST + 5));
        let mut heard = Vec::new();
        lines(&mut Cursor::new(text), |line| heard.push(line.to_vec())).unwrap();
        assert_eq!(heard, [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_read_and_the_end_of_what_it_said_is_kept() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo out; for n in $(seq 200); do echo $n >&2; done; exit 3"]);
        let mut heard = 0;
        let read = |from: &mut dyn BufRead| {
            let mut text = String::new();
            from.read_to_string(&mut text).unwrap();
            text
        };
        let ran = run(cmd, &Stop::default(), |_| heard += 1, read).unwrap().unwrap();
        assert_eq!((ran.good, ran.gave.as_str(), heard), (false, "out\n", 200));
        assert_eq!(ran.said.lines().next(), Some("101"));
        assert_eq!(ran.said.lines().last(), Some("200"));
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_ends_the_program_with_those_it_started_and_lets_none_start() {
        let script = || {
            let mut cmd = Command::new("sh");
            // The one it starts holds the output open as long as it runs.
            cmd.args(["-c", "sleep 600 & echo started; wait"]);
            cmd
        };
        let stop = Stop::default();
        let stops = stop.clone();
        let ran = run(
            script(),
            &stop,
            |_| (),
            |from| {
                let mut line = String::new();
                from.read_line(&mut line).unwrap();
                stops.stop();
                line
            },
        );
        assert!(ran.unwrap().is_none());
        assert!(run(script(), &stop, |_| (), |_| panic!("it started")).unwrap().is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stop_does_not_wait_for_a_program_that_left_the_group() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "setsid sleep 60 & echo started; wait"]);
        let stop = Stop::default();
        let stops = stop.clone();
        let began = Instant::now();
        let ran = run(
            cmd,
            &stop,
            |_| (),
            |from| {
                let mut line = String::new();
                from.read_line(&mut line).unwrap();
                stops.stop();
                line
            },
        );
        assert!(ran.unwrap().is_none());
        assert!(began.elapsed() < Duration::from_secs(30), "{:?}", began.elapsed());
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        let ran = run(Command::new("no-such-program"), &Stop::default(), |_| (), |_| ());
        assert_eq!(ran.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
