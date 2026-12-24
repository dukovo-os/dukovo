// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `containers follow` (ADR 1156): JSON lines of a container's use every
//! 5 s and of its log as it grows, until the container stops or is
//! removed, when a last line says which, or until the standard output
//! closes.
//!
//! The log comes from `podman logs --follow`, a thread for each of its
//! streams, and the container's end from `podman wait`, as Podman's
//! follow may not end with the container. When a follow ends at once or
//! too soon, look for Podman's last message in the failure it prints.

use std::io;
use std::os::fd::AsFd;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysapi::poll::{PollFd, poll};

use super::logs::{self, Line, Stream};
use super::podman::{Podman, failure};
use super::read::{self, Meter, Usage};
use super::{output, stop};
use crate::util::{self, Fail, fail};

/// The time between two `stats` lines.
const STATS_EVERY: Duration = Duration::from_secs(5);

/// The time between two looks at whether the container has ended.
const STATE_EVERY: Duration = Duration::from_secs(1);

/// How long the last lines of a stopped container's log are waited for.
const LAST_LINES: Duration = Duration::from_secs(2);

/// How many lines of the log wait to be printed. A container that writes
/// faster than its lines are read waits at its pipe once there are as many,
/// so that a follow never holds more of its log than this.
const LINES_WAITING: usize = 1_000;

/// What a follow shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub container: Option<String>,
    pub stats: bool,
    /// The number of old lines the log starts with, `None` for no log.
    pub logs: Option<u32>,
}

/// Why a follow of one container ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Stopped,
    Removed,
}

/// One line of output.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Event<'a> {
    Stats { at: String, rows: &'a [Usage] },
    Line(&'a Line),
    Ended { why: Why },
}

/// Prints `event`; `false` once the standard output is closed, which ends
/// the follow with nothing left to say.
fn emit(event: &Event) -> Result<bool, Fail> {
    Ok(output::line(&output::to_json(event)?).is_ok())
}

/// Whether the reader of the standard output has gone, which a follow of
/// a quiet log would otherwise learn only at its next line.
fn reader_gone() -> bool {
    let out = io::stdout();
    let mut fds = [PollFd::new(out.as_fd(), 0)];
    // A look that fails says nothing of the reader; the next write does.
    poll(&mut fds, Some(Duration::ZERO)).is_ok_and(|_| fds[0].revents() & libc::POLLERR != 0)
}

/// Whether a container in `state` can still say something.
fn goes_on(state: &str) -> bool {
    matches!(state, "running" | "paused" | "stopping" | "restarting")
}

/// Why the follow of `container` ends now, if it does.
fn ended(podman: &Podman, container: &str) -> Option<Why> {
    match read::inspect_one(podman, container) {
        Ok(found) => (!goes_on(&found.state.status)).then_some(Why::Stopped),
        // Any other failure to look is tried again at the next look.
        Err(failure) => failure.message.ends_with("(CTR-103)").then_some(Why::Removed),
    }
}

/// A container watched for its end with one `podman wait`, rather than a
/// Podman for each look.
struct Watch<'a> {
    podman: &'a Podman,
    container: &'a str,
    waiting: Option<Child>,
}

impl Watch<'_> {
    /// Why the follow ends now, if it does. A container that goes on after
    /// its end, as one Podman restarts, is waited for again.
    fn ended(&mut self) -> Result<Option<Why>, Fail> {
        let cannot = |error| fail(format!("cannot run Podman: {error} (CTR-114)"));
        if let Some(child) = &mut self.waiting
            && child.try_wait().map_err(cannot)?.is_none()
        {
            return Ok(None);
        }
        let ends = ended(self.podman, self.container);
        if ends.is_none() {
            let child = self
                .podman
                .command(&["container", "wait", self.container])?
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(cannot)?;
            self.waiting = Some(child);
        }
        Ok(ends)
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        if let Some(child) = &mut self.waiting {
            // It may have ended already, which leaves nothing to stop.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// `podman logs --follow`, its lines on a channel.
struct Tail {
    child: Child,
    lines: Receiver<(Stream, Vec<u8>)>,
    /// The last line with no timestamp: Podman's own word on a failure.
    said: String,
}

impl Tail {
    fn start(podman: &Podman, container: &str, count: u32) -> Result<Tail, Fail> {
        let count = count.to_string();
        let mut child = podman
            .command(&["logs", "--follow", "--timestamps", "--tail", &count, container])?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
        let (sender, lines) = sync_channel(LINES_WAITING);
        if let Some(out) = child.stdout.take() {
            read_into(out, Stream::Out, sender.clone());
        }
        if let Some(err) = child.stderr.take() {
            read_into(err, Stream::Err, sender);
        }
        Ok(Tail { child, lines, said: String::new() })
    }

    /// Prints the lines that come within `wait`, or until a signal: `None`
    /// once Podman closed both streams, else whether the standard output is
    /// still open.
    fn print(&mut self, wait: Duration) -> Result<Option<bool>, Fail> {
        let until = Instant::now() + wait;
        // A container may write faster than its lines are printed, so that
        // there is always one more.
        while let Some(left) = until.checked_duration_since(Instant::now())
            && !stop::asked()
        {
            match self.lines.recv_timeout(left) {
                Ok((stream, raw)) => match logs::line(&raw, stream) {
                    Some(line) => {
                        if !emit(&Event::Line(&line))? {
                            return Ok(Some(false));
                        }
                    }
                    None => self.said = String::from_utf8_lossy(&raw).into_owned(),
                },
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
        Ok(Some(true))
    }
}

impl Drop for Tail {
    fn drop(&mut self) {
        // It may have ended already, which leaves nothing to stop.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads `pipe` on a thread of its own into `sender`, no further than the
/// channel has room.
fn read_into(
    pipe: impl std::io::Read + Send + 'static,
    stream: Stream,
    sender: SyncSender<(Stream, Vec<u8>)>,
) {
    thread::spawn(move || logs::forward(pipe, |raw| sender.send((stream, raw)).is_ok()));
}

/// A `stats` line for `follow`, `false` once the standard output closed.
fn emit_stats(podman: &Podman, container: Option<&str>, meter: &mut Meter) -> Result<bool, Fail> {
    let rows = read::usage(podman, container, meter)?;
    let now = i64::try_from(util::now_ns() / 1_000_000_000).unwrap_or(0);
    let at = util::time_text(now, "%Y-%m-%dT%H:%M:%SZ", true);
    emit(&Event::Stats { at, rows: &rows })
}

/// `containers follow`: until the container ends, the reader of its lines is
/// gone, or a signal asks for its end.
pub fn follow(podman: &Podman, asked: &Follow) -> Result<(), Fail> {
    podman.streams()?;
    // A container that is not there fails before anything is printed.
    let found = asked.container.as_ref().map(|name| read::inspect_one(podman, name)).transpose()?;
    let running = found.as_ref().is_none_or(|found| goes_on(&found.state.status));
    // By its ID, which no other container ever has, whatever is renamed or
    // removed while the follow lasts.
    let container = found.as_ref().map(|found| found.id.as_str());
    // A signal that ended this program would leave its Podmans, of
    // which one waits for as long as the container runs.
    stop::hold()?;
    let mut tail = match (container, asked.logs) {
        (Some(name), Some(count)) => Some(Tail::start(podman, name, count)?),
        _ => None,
    };
    let mut watch = container.map(|container| Watch { podman, container, waiting: None });
    let mut next_stats = Instant::now();
    let mut meter = Meter::default();
    while !reader_gone() && !stop::asked() {
        if asked.stats && running && Instant::now() >= next_stats {
            match emit_stats(podman, container, &mut meter) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                // A container that just stopped has no figures to give;
                // the look below ends the follow.
                Err(_) if container.and_then(|name| ended(podman, name)).is_some() => {}
                Err(failed) => return Err(failed),
            }
            next_stats = Instant::now() + STATS_EVERY;
        }
        let ends = watch.as_mut().map_or(Ok(None), Watch::ended)?;
        let wait = if ends.is_some() { LAST_LINES } else { STATE_EVERY };
        let tail_open = match tail.as_mut().map(|tail| tail.print(wait)) {
            Some(printed) => match printed? {
                Some(false) => return Ok(()),
                open => open.is_some(),
            },
            None => {
                if ends.is_none() {
                    thread::sleep(wait);
                }
                true
            }
        };
        // Ctrl-C ends Podman's follow too, which is no failure of it.
        if stop::asked() {
            break;
        }
        if let Some(why) = ends {
            emit(&Event::Ended { why })?;
            return Ok(());
        }
        // Podman's follow ends with the container; if the container goes
        // on without it, the follow failed.
        if !tail_open {
            if let Some(why) = container.and_then(|name| ended(podman, name)) {
                emit(&Event::Ended { why })?;
                return Ok(());
            }
            let said = tail.as_ref().map_or("", |tail| tail.said.as_str());
            return Err(failure(said));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn a_container_that_never_stops_writing_does_not_hold_the_follow() {
        let (sender, lines) = sync_channel(LINES_WAITING);
        thread::spawn(move || while sender.send((Stream::Out, b"no time".to_vec())).is_ok() {});
        let child = std::process::Command::new("true").spawn().unwrap();
        let mut tail = Tail { child, lines, said: String::new() };
        assert_eq!(tail.print(Duration::from_millis(50)).unwrap(), Some(true));
    }

    /// A log that never ends, which counts what is read of it.
    struct Endless(Arc<AtomicUsize>);

    impl io::Read for Endless {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            into.fill(b'\n');
            self.0.fetch_add(into.len(), Ordering::SeqCst);
            Ok(into.len())
        }
    }

    #[test]
    fn a_log_that_nobody_prints_is_read_no_further_than_the_bound() {
        let read = Arc::new(AtomicUsize::new(0));
        let (sender, lines) = sync_channel(LINES_WAITING);
        read_into(Endless(Arc::clone(&read)), Stream::Out, sender);
        // Until two looks some time apart see the same: the reader waits.
        let mut before = 0;
        let settled = (0..100).find_map(|_| {
            thread::sleep(Duration::from_millis(50));
            let now = read.load(Ordering::SeqCst);
            (std::mem::replace(&mut before, now) == now && now > 0).then_some(now)
        });
        // An empty line is one byte, and the reader's buffer is 8 KiB.
        let most = LINES_WAITING + (16 << 10);
        assert!(settled.is_some_and(|bytes| bytes <= most), "{settled:?} bytes read");
        assert_eq!(lines.try_iter().take(LINES_WAITING).count(), LINES_WAITING);
    }

    #[test]
    fn the_lines_are_shaped_as_the_contract_says() {
        let json = |event: Event| output::to_json(&event).unwrap();
        assert_eq!(json(Event::Ended { why: Why::Stopped }), r#"{"kind":"ended","why":"stopped"}"#);
        assert_eq!(json(Event::Ended { why: Why::Removed }), r#"{"kind":"ended","why":"removed"}"#);
        let line = Line { at: "t".into(), stream: Stream::Err, text: "x".into() };
        assert_eq!(
            json(Event::Line(&line)),
            r#"{"kind":"line","at":"t","stream":"err","text":"x"}"#
        );
        assert_eq!(
            json(Event::Stats { at: "t".into(), rows: &[] }),
            r#"{"kind":"stats","at":"t","rows":[]}"#
        );
    }

    #[test]
    fn a_stopped_container_ends_a_follow_and_a_paused_one_does_not() {
        for state in ["running", "paused", "stopping"] {
            assert!(goes_on(state), "{state}");
        }
        for state in ["exited", "stopped", "created", "removing"] {
            assert!(!goes_on(state), "{state}");
        }
    }
}
