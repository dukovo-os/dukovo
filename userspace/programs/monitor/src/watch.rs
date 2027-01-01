// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What runs away from the thread that draws: one reader for all that the
//! window shows, and the signals that pause a program and have it go on.

use std::collections::{HashMap, HashSet};
use std::io;
use std::thread;
use std::time::Duration;

use sysapi::process::kill;

use crate::programs::{Program, ProgramId, Programs};
use crate::read::{self, Reading, Sources};
use crate::second::Second;

/// How long the first reading waits for the second one, so that a window
/// opens with numbers in it.
const FIRST: Duration = Duration::from_millis(120);

/// How often a program's processes are looked for: those that it starts
/// while the first are paused are paused too.
const ROUNDS: usize = 8;

/// What one look found.
#[derive(Clone, Debug)]
pub struct Look {
    /// None when the look before lies too far back.
    pub second: Option<Second>,
    pub programs: Vec<Program>,
    /// How long the computer has been on.
    pub on: Duration,
}

/// Why a program was not paused, or does not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It has ended.
    Gone,
    /// It is not the person's to pause.
    NotOwn,
    /// The kernel did not let it.
    ByKernel,
}

/// The reader.
#[derive(Debug)]
pub struct Watch {
    from: Sources,
    programs: Programs,
    before: Option<Reading>,
}

impl Watch {
    pub fn new(from: Sources) -> Watch {
        Watch { programs: Programs::new(&from), from, before: None }
    }

    /// Reads the computer, and tells what it did since the look before.
    pub fn look(&mut self) -> Look {
        let near = |before: &Reading, now: &Reading| Second::between(before, now, &HashMap::new());
        let mut now = read::read(&self.from);
        if self.before.as_ref().and_then(|before| near(before, &now)).is_none() {
            thread::sleep(FIRST);
            self.before = Some(std::mem::replace(&mut now, read::read(&self.from)));
        }
        let (of, programs) = self.programs.sort(&now.processes);
        let second = self.before.as_ref().and_then(|before| Second::between(before, &now, &of));
        let on = Duration::from_nanos(now.at_ns);
        self.before = Some(now);
        Look { second, programs, on }
    }

    /// Pauses the program `id` of the person's own.
    ///
    /// # Errors
    ///
    /// When it is gone, is not theirs to pause, or the kernel refuses.
    pub fn pause(&mut self, id: ProgramId) -> Result<(), Refused> {
        self.signal(id, libc::SIGSTOP)
    }

    /// Has the program `id` of the person's own go on.
    ///
    /// # Errors
    ///
    /// As [`pause`](Self::pause).
    pub fn go_on(&mut self, id: ProgramId) -> Result<(), Refused> {
        self.signal(id, libc::SIGCONT)
    }

    /// Signals each process of the program. The kernel gives no number twice
    /// while it runs, so a number that was read is of that process or of none.
    fn signal(&mut self, id: ProgramId, signal: libc::c_int) -> Result<(), Refused> {
        let mut told = HashSet::new();
        for _ in 0..ROUNDS {
            let processes = read::processes(&self.from.processes);
            let (_, programs) = self.programs.sort(&processes);
            let Some(program) = programs.into_iter().find(|program| program.id == id) else {
                break;
            };
            if !program.own {
                return Err(Refused::NotOwn);
            }
            let more: Vec<u64> =
                program.processes.into_iter().filter(|number| told.insert(*number)).collect();
            if more.is_empty() {
                break;
            }
            for number in more {
                let Ok(number) = number.try_into() else { continue };
                match kill(number, signal) {
                    Err(why) if why.kind() == io::ErrorKind::PermissionDenied => {
                        eprintln!("monitor: signal {signal} to process {number}: {why}");
                        if signal == libc::SIGSTOP {
                            // Half a program that stands still is broken.
                            go_on_again(&told);
                        }
                        return Err(Refused::ByKernel);
                    }
                    // One that ended by itself needs no signal.
                    _ => {}
                }
            }
        }
        if told.is_empty() { Err(Refused::Gone) } else { Ok(()) }
    }
}

/// Has the processes `told` go on, as the pause of their program failed. One
/// that ended, or that the kernel refuses again, needs nothing.
fn go_on_again(told: &HashSet<u64>) {
    for number in told.iter().filter_map(|&number| number.try_into().ok()) {
        let _ = kill(number, libc::SIGCONT);
    }
}
