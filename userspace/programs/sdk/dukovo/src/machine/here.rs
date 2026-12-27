// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! This computer as a machine, which `dukovo run --here` uses, and
//! `dukovo run` by itself on Dukovo: the same app's folder and the same
//! command as on any other machine, without SSH.
//!
//! What is sent is a copy below the person's home. A command runs there as
//! a child of `dukovo`, in a process group of its own, so that it is ended
//! as on any other machine: with TERM, when `dukovo` is told to, and at the
//! second time, or after [`STOP_TIME`], with KILL.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use app_build::{Context, Error, Result};

use crate::machine::list::{self, Entry};
use crate::machine::{Machine, Stop, Stream, ssh};

/// How long a command has to end once Ctrl+C was pressed.
const STOP_TIME: Duration = Duration::from_secs(10);
/// How often a command that runs is looked at.
const LOOKS: Duration = Duration::from_millis(50);
/// How many pieces of a command's output wait to be heard at the most.
const PIECES: usize = 64;

/// This computer.
pub struct Here {
    /// The person's home, which a relative path is below.
    home: PathBuf,
    /// Whether the last command was told to end.
    stopped: AtomicBool,
}

impl Here {
    pub fn new(home: PathBuf) -> Here {
        Here { home, stopped: AtomicBool::new(false) }
    }

    /// The folder `to` below the home.
    fn below(&self, to: &str) -> PathBuf {
        to.split('/').fold(self.home.clone(), |path, part| path.join(part))
    }
}

/// Removes what is at `path`, whatever it is, if anything is.
fn take_away(path: &Path) -> Result<()> {
    let removed = match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(why) => Err(why),
    };
    match removed {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => {
            Err(why).context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Copies the file `from` to `to` by writing beside it and moving it into
/// place, so that a program that runs from there keeps the whole file it
/// opened.
fn copy(from: &Path, to: &Path) -> Result<()> {
    let mut beside = to.as_os_str().to_owned();
    beside.push(".dukovo-new");
    let beside = PathBuf::from(beside);
    take_away(&beside)?;
    std::fs::copy(from, &beside).context(|| format!("writing {}", to.display()))?;
    if to.is_dir() {
        take_away(to)?;
    }
    std::fs::rename(&beside, to).context(|| format!("writing {}", to.display()))
}

/// Reads `from` in a thread of its own and hands each piece to `heard`.
fn pipe(
    stream: Stream,
    mut from: impl Read + Send + 'static,
    heard: mpsc::SyncSender<(Stream, Vec<u8>)>,
) {
    std::thread::spawn(move || {
        let mut piece = [0; 8192];
        while let Ok(count @ 1..) = from.read(&mut piece) {
            if heard.send((stream, piece[..count].to_vec())).is_err() {
                return;
            }
        }
    });
}

impl Machine for Here {
    fn name(&self) -> &str {
        "this computer"
    }

    fn is_test_machine(&self) -> bool {
        false
    }

    /// The folder `to` is `dukovo`'s alone, so it is made to hold exactly
    /// what `from` holds.
    fn send(&self, from: &Path, to: &str) -> Result<u64> {
        let to = self.below(to);
        std::fs::create_dir_all(&to).context(|| format!("making {}", to.display()))?;
        let wanted = list::scan(from)?;
        // A folder that cannot be read so, such as one a cut off copy left a
        // file in, is made anew.
        let there = match list::scan(&to) {
            Ok(there) => there,
            Err(_) => {
                take_away(&to)?;
                std::fs::create_dir_all(&to).context(|| format!("making {}", to.display()))?;
                list::Entries::new()
            }
        };
        // Backwards, so that a folder is empty before it goes.
        for name in there.keys().rev().filter(|name| !wanted.contains_key(*name)) {
            take_away(&to.join(name))?;
        }
        let mut sent = 0;
        for (name, entry) in &wanted {
            if there.get(name) == Some(entry) {
                continue;
            }
            let path = to.join(name);
            match entry {
                Entry::Folder => {
                    if path.is_file() {
                        take_away(&path)?;
                    }
                    std::fs::create_dir_all(&path)
                        .context(|| format!("making {}", path.display()))?;
                }
                Entry::File { size, .. } => {
                    copy(&from.join(name), &path)?;
                    sent += size;
                }
                Entry::Unknown => {}
            }
        }
        Ok(sent)
    }

    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        let Some((program, arguments)) = words.split_first() else { return Ok(0) };
        self.stopped.store(false, Ordering::Relaxed);
        let mut cmd = Command::new(program);
        cmd.args(arguments)
            .current_dir(&self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn().context(|| format!("running {program}"))?;
        let (sender, heard) = mpsc::sync_channel(PIECES);
        if let Some(out) = child.stdout.take() {
            pipe(Stream::Out, out, sender.clone());
        }
        if let Some(err) = child.stderr.take() {
            pipe(Stream::Err, err, sender.clone());
        }
        drop(sender);
        let mut told: Option<Instant> = None;
        // The output ends when the command and what it started have closed
        // it.
        loop {
            match heard.recv_timeout(LOOKS) {
                Ok((stream, piece)) => hear(stream, &piece),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let mut again = false;
            while stop.try_recv().is_ok() {
                again = told.is_some();
                if !again {
                    told = Some(Instant::now());
                    self.stopped.store(true, Ordering::Relaxed);
                    end(&mut child, false);
                }
            }
            if again || told.is_some_and(|told| told.elapsed() > STOP_TIME) {
                end(&mut child, true);
                break;
            }
        }
        let ended = child.wait().context(|| format!("waiting for {program}"))?;
        Ok(exit_code(ended))
    }

    fn interrupted(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    fn terminal(&self, words: &[String]) -> Result<i32> {
        let Some((program, arguments)) = words.split_first() else { return Ok(0) };
        // Held while the program runs, so that the terminal's Ctrl+C is the
        // program's to take and does not end this one before it.
        let _heard = ssh::ctrl_c();
        let ended = Command::new(program)
            .args(arguments)
            .current_dir(&self.home)
            .status()
            .context(|| format!("running {program}"))?;
        Ok(exit_code(ended))
    }

    fn read(&self, path: &str, most: u64) -> Result<Vec<u8>> {
        let path = self.below(path);
        let context = || format!("reading {}", path.display());
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .context(context)?
            .take(most + 1)
            .read_to_end(&mut bytes)
            .context(context)?;
        if bytes.len() as u64 > most {
            return Err(Error::new(format!("{} is over {most} bytes", path.display())));
        }
        Ok(bytes)
    }
}

/// Asks `child` and what it started to end, or with `at_once` ends them. They
/// may have ended by themselves by now.
fn end(child: &mut Child, at_once: bool) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        let signal = if at_once { Signal::KILL } else { Signal::TERM };
        let _ = kill_process_group(Pid::from_child(child), signal);
    }
    // There is no Dukovo that is not a unix, and no gentler way elsewhere.
    #[cfg(not(unix))]
    {
        let _ = at_once;
        let _ = child.kill();
    }
}

/// The code a command ended with, 128 and the signal's number for one a
/// signal ended.
fn exit_code(ended: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&ended) {
        return 128 + signal;
    }
    ended.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn the_folder_there_holds_what_is_sent_and_nothing_else() {
        let folder = Scratch::new("here-send");
        folder.write("from/bin/app", "one");
        folder.write("from/a", "a");
        let here = Here::new(folder.0.join("home"));
        let from = folder.0.join("from");
        assert_eq!(here.send(&from, "apps/x").unwrap(), 4);
        assert_eq!(folder.text("home/apps/x/bin/app"), "one");
        assert_eq!(here.send(&from, "apps/x").unwrap(), 0);
        std::fs::remove_dir_all(from.join("bin")).unwrap();
        std::fs::remove_file(from.join("a")).unwrap();
        folder.write("from/a/b", "inner");
        folder.write("home/apps/x/stray", "gone");
        assert_eq!(here.send(&from, "apps/x").unwrap(), 5);
        assert!(!folder.0.join("home/apps/x/bin").exists());
        assert!(!folder.0.join("home/apps/x/stray").exists());
        assert_eq!(here.read("apps/x/a/b", 5).unwrap(), b"inner");
        assert!(here.read("apps/x/a/b", 4).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_command_is_heard_on_both_outputs_and_gives_its_code() {
        let folder = Scratch::new("here-run");
        let here = Here::new(folder.0.clone());
        let words =
            ["sh", "-c", "printf out; printf err >&2; pwd >where; exit 3"].map(String::from);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = here
            .run(
                &words,
                &mut |stream, bytes| match stream {
                    Stream::Out => out.extend_from_slice(bytes),
                    Stream::Err => err.extend_from_slice(bytes),
                },
                &mut never(),
            )
            .unwrap();
        assert_eq!((code, out.as_slice(), err.as_slice()), (3, &b"out"[..], &b"err"[..]));
        assert!(!here.interrupted());
        assert!(folder.0.join("where").is_file(), "it runs in the home folder");
        let killed = ["sh", "-c", "kill -9 $$"].map(String::from);
        assert_eq!(here.run(&killed, &mut |_, _| {}, &mut never()).unwrap(), 137);
    }

    /// Nobody asks for the end.
    #[cfg(unix)]
    fn never() -> Stop {
        tokio::sync::mpsc::channel(1).1
    }

    #[cfg(unix)]
    #[test]
    fn a_command_is_asked_to_end_with_what_it_started_and_then_made_to() {
        let folder = Scratch::new("here-stop");
        let here = Here::new(folder.0.clone());
        let ends = "sleep 600 & trap 'echo asked; exit 7' TERM; echo on; wait";
        let stays = "trap '' TERM; echo on; while :; do sleep 0.05; done";
        for (script, times, code) in [(ends, 1, 7), (stays, 2, 137)] {
            let words = ["sh", "-c", script].map(String::from);
            let (sender, mut stop) = tokio::sync::mpsc::channel(2);
            let mut heard = Vec::new();
            let mut hear = |_, bytes: &[u8]| {
                if heard.is_empty() {
                    (0..times).for_each(|_| sender.try_send(()).unwrap());
                }
                heard.extend_from_slice(bytes);
            };
            let began = Instant::now();
            assert_eq!(here.run(&words, &mut hear, &mut stop).unwrap(), code, "{script}");
            assert!(began.elapsed() < STOP_TIME, "{script}");
            assert!(here.interrupted());
        }
    }
}
