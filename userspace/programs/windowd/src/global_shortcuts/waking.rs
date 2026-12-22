// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps that are being started for a shortcut whose key the person
//! pressed while they did not run (ADR 1087): each is sent the press once
//! it has proposed the command again.

/// How long after the press an app may still be sent it, in nanoseconds.
/// One that takes longer would act on a press the person has forgotten.
const WAKES_MOST_NS: u64 = 30_000_000_000;

/// An app that is being started.
#[derive(Debug)]
struct Woken {
    bundle: String,
    /// The commands whose keys were pressed, in their order.
    commands: Vec<String>,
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
        let until = now_ns.saturating_add(WAKES_MOST_NS);
        self.0.retain(|woken| now_ns < woken.until);
        let command = command.to_owned();
        match self.0.iter_mut().find(|woken| woken.bundle == bundle) {
            // Pressed again while it starts, it is one press.
            Some(woken) if woken.commands.contains(&command) => {}
            Some(woken) => woken.commands.push(command),
            None => {
                let (bundle, commands) = (bundle.to_owned(), vec![command]);
                self.0.push(Woken { bundle, commands, serial: None, until });
            }
        }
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
            !woken.commands.is_empty()
        });
        waited
    }
}
