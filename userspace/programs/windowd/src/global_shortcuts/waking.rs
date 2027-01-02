// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps that are being started for a shortcut whose key the person
//! pressed while they did not run (ADR 1087), or for a button of theirs in
//! Settings (ADR 1273). Each is sent the press of a key once it has proposed
//! the command again, and a button's command as soon as it hears.

/// How long after the press an app may still be sent it, in nanoseconds.
/// One that takes longer would act on a press the person has forgotten.
const WAKES_MOST_NS: u64 = 30_000_000_000;

/// An app that is being started.
#[derive(Debug)]
struct Woken {
    bundle: String,
    /// The commands whose keys were pressed, in their order.
    commands: Vec<String>,
    /// The commands of the buttons that were pressed, in their order.
    runs: Vec<String>,
    /// The number of the request to start it, once it is made.
    serial: Option<u32>,
    /// Until when it is waited for.
    until: u64,
}

/// The apps that are being started.
#[derive(Debug, Default)]
pub struct Waking(Vec<Woken>);

impl Waking {
    /// The key of `command` of the app of `bundle`, which does not run, was
    /// pressed at `now_ns`.
    pub fn wake(&mut self, bundle: &str, command: &str, now_ns: u64) {
        add(&mut self.woken(bundle, now_ns).commands, command);
    }

    /// The button of `command` of the app of `bundle`, which does not run,
    /// was pressed at `now_ns`.
    pub fn wake_to_run(&mut self, bundle: &str, command: &str, now_ns: u64) {
        add(&mut self.woken(bundle, now_ns).runs, command);
    }

    /// The app of `bundle`, which is being started from `now_ns` on if it is
    /// not already.
    fn woken(&mut self, bundle: &str, now_ns: u64) -> &mut Woken {
        self.0.retain(|woken| now_ns < woken.until);
        let at = self.0.iter().position(|woken| woken.bundle == bundle).unwrap_or_else(|| {
            let until = now_ns.saturating_add(WAKES_MOST_NS);
            let (commands, runs) = (Vec::new(), Vec::new());
            let bundle = bundle.to_owned();
            self.0.push(Woken { bundle, commands, runs, serial: None, until });
            self.0.len() - 1
        });
        &mut self.0[at]
    }

    /// Has `start` start each app that nothing was asked for yet, which
    /// returns the request's number.
    pub fn start(&mut self, mut start: impl FnMut(&str) -> Option<u32>) {
        self.0.retain_mut(|woken| {
            woken.serial = woken.serial.or_else(|| start(&woken.bundle));
            woken.serial.is_some()
        });
    }

    /// The request `serial` started no app.
    pub fn failed(&mut self, serial: u32) {
        self.0.retain(|woken| woken.serial != Some(serial));
    }

    /// The app of `bundle` ended: a key pressed from now on starts it anew.
    pub fn ended(&mut self, bundle: &str) {
        self.0.retain(|woken| woken.bundle != bundle);
    }

    /// Whether the key of `command` of the app of `bundle` was pressed
    /// while it did not run, which is told of once.
    pub fn take(&mut self, bundle: &str, command: &str, now_ns: u64) -> bool {
        self.0.retain(|woken| now_ns < woken.until);
        let mut waited = false;
        self.0.retain_mut(|woken| {
            if woken.bundle == bundle {
                let before = woken.commands.len();
                woken.commands.retain(|waits| waits != command);
                waited = woken.commands.len() < before;
            }
            woken.waits()
        });
        waited
    }

    /// The commands of the buttons that the app of `bundle` was started for,
    /// which are told of once.
    pub fn take_runs(&mut self, bundle: &str, now_ns: u64) -> Vec<String> {
        self.0.retain(|woken| now_ns < woken.until);
        let mut runs = Vec::new();
        self.0.retain_mut(|woken| {
            if woken.bundle == bundle {
                runs.append(&mut woken.runs);
            }
            woken.waits()
        });
        runs
    }
}

impl Woken {
    /// Whether the app has yet to hear of something.
    fn waits(&self) -> bool {
        !self.commands.is_empty() || !self.runs.is_empty()
    }
}

/// Adds `command` to `pressed`. Pressed again while its app starts, it is one
/// press.
fn add(pressed: &mut Vec<String>, command: &str) {
    if !pressed.iter().any(|had| had == command) {
        pressed.push(command.to_owned());
    }
}
