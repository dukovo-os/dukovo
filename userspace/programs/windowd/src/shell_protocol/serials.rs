// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a request of the desktop's came from the person (ADR 1200).
//!
//! What works a window or starts a program names the input event that led
//! to it by its serial. The serial is good when the event was one that
//! the desktop was sent in the last second, as the clipboard's rule counts
//! ([`Inputs`]), and it is good for one [`Use`]: a desktop that goes wrong
//! and repeats a request raises nothing twice, and none of its timers does.
//! Closing windows and starting apps alone may repeat, for one press that
//! asks for several, and the press that ends the marking of a picture may
//! start what it was for, such as Settings.
//!
//! A step of the wheel has no serial. Over a surface of the desktop's it
//! lets one request alone, to go to another desktop of a screen
//! ([`Shell::person_scrolled`](crate::shell::Shell::person_scrolled)):
//! nothing is lost by a desktop too many, and nothing else is reached by it.
//!
//! A drag that the person carries over the desktop began with a press on
//! another program's window, whose serial the desktop never had. Each step of
//! it over the desktop's surfaces lets one request that only shows a window
//! or a desktop to drop on: to raise a window or a group of them, to clear the
//! desk or to go to another desktop.
//!
//! An act of the screen reader's, which it does only for a key of the
//! person's, reaches the desktop as no input event. Its serial is
//! [`ACT`], good once for each act.

use smithay::reexports::wayland_server::backend::ClientId;

use crate::clipboard::input::{Inputs, PASTE_WINDOW_NS};

/// The serial of an act of the screen reader's, which no input event has.
pub const ACT: u32 = 0;

/// What a serial is spent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// One request, whatever it asks for.
    Request,
    /// Closing windows, as many as the person asked to close at once: the
    /// serial stays good for closing more of them, and for nothing else.
    Closing,
    /// Starting programs, [`STARTS_MOST`] at most, as with several icons of
    /// the desktop chosen: the serial stays good for starting more of them,
    /// and for nothing else.
    Starting,
    /// One picture of the screen, or one choice for it: the person's alone,
    /// so that the serial of what a program that drives the desktop pressed
    /// is not good for it.
    Picture,
    /// The person marks no picture any more, and it is theirs alone too. The
    /// serial stays good for starting one program, which could not show while
    /// the screens stand still.
    LeavingPicture,
}

impl Use {
    /// Whether only what the person pressed themselves is good for it.
    fn is_the_person_s_alone(self) -> bool {
        matches!(self, Use::Picture | Use::LeavingPicture)
    }
}

/// The most programs that one act of the person starts, which is also how
/// many starts may wait for their answer at a time.
pub const STARTS_MOST: usize = 16;

/// What a serial was spent on, and how many times.
#[derive(Clone, Copy, Debug)]
struct Spending {
    on: Use,
    times: usize,
}

impl Spending {
    /// Whether the serial is good for `what` once more.
    fn again(&mut self, what: Use) -> bool {
        if self.on == Use::LeavingPicture && what == Use::Starting {
            // As many as there may be, so that this one is the last.
            *self = Spending { on: Use::Starting, times: STARTS_MOST };
            return true;
        }
        self.times += 1;
        self.on == what
            && match what {
                Use::Request | Use::Picture | Use::LeavingPicture => false,
                Use::Closing => true,
                Use::Starting => self.times <= STARTS_MOST,
            }
    }
}

/// The serials that led to something already.
#[derive(Debug, Default)]
pub struct Spent {
    /// Each with when it did and on what it was spent, for as long as it
    /// would be good.
    serials: Vec<(u32, u64, Spending)>,
    /// When the act was that last did, and on what it was spent.
    act: Option<(u64, Spending)>,
}

impl Spent {
    /// Whether `serial` stands for something the person did in the desktop
    /// `program` in the last second before `now_ns`, by what `inputs` says
    /// the programs were sent, and is still good for `what`. It is spent
    /// on that with the answer.
    pub fn take(
        &mut self,
        inputs: &Inputs,
        program: &ClientId,
        serial: u32,
        what: Use,
        now_ns: u64,
    ) -> bool {
        let first = Spending { on: what, times: 1 };
        let event = (serial != ACT).then_some(serial);
        if what.is_the_person_s_alone() && inputs.is_driven(program, event) {
            return false;
        }
        if serial == ACT {
            let Some(act) = inputs.brought_at(program, now_ns) else { return false };
            if let Some((_, was)) = self.act.as_mut().filter(|(at, _)| *at == act) {
                return was.again(what);
            }
            self.act = Some((act, first));
            return true;
        }
        self.serials.retain(|&(_, at, _)| now_ns.saturating_sub(at) <= PASTE_WINDOW_NS);
        if !inputs.carries(program, serial, now_ns) {
            return false;
        }
        if let Some((.., was)) = self.serials.iter_mut().find(|(was, ..)| *was == serial) {
            return was.again(what);
        }
        self.serials.push((serial, now_ns, first));
        true
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use smithay::reexports::wayland_server::Display;
    use smithay::reexports::wayland_server::backend::ClientData;

    use super::*;

    struct Nothing;

    impl ClientData for Nothing {}

    /// The desktop and another program.
    fn two() -> (ClientId, ClientId) {
        let display = Display::<()>::new().unwrap();
        let program = || {
            let (ours, _theirs) = UnixStream::pair().unwrap();
            display.handle().insert_client(ours, Arc::new(Nothing)).unwrap().id()
        };
        (program(), program())
    }

    #[test]
    fn a_serial_is_good_once_within_a_second_and_for_the_program_that_was_sent_it() {
        let (desktop, other) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        inputs.sent(&desktop, 7, true, 1_000);
        inputs.sent(&desktop, 8, false, 1_000);
        inputs.sent(&other, 9, true, 1_000);
        let mut take = |serial, now| spent.take(&inputs, &desktop, serial, Use::Request, now);
        assert!(!take(6, 1_000), "it was never sent");
        assert!(!take(9, 1_000), "another program was sent it");
        assert!(take(7, 1_000));
        assert!(!take(7, 1_001), "it is spent");
        assert!(!take(8, 1_001 + PASTE_WINDOW_NS), "it is late");
        assert!(take(8, 1_000 + PASTE_WINDOW_NS));
    }

    #[test]
    fn one_act_starts_as_many_programs_as_it_asks_for_and_does_nothing_else() {
        let (desktop, _other) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        inputs.sent(&desktop, 7, true, 1_000);
        let mut take = |what, now| spent.take(&inputs, &desktop, 7, what, now);
        assert!(take(Use::Starting, 1_000));
        assert!(take(Use::Starting, 1_001));
        assert!(!take(Use::Request, 1_001));
        assert!(!take(Use::Closing, 1_001));
        assert!(!take(Use::Starting, 1_001 + PASTE_WINDOW_NS), "it is late");
        inputs.sent(&desktop, 8, true, 2_000);
        let starts = (0..2 * STARTS_MOST)
            .filter(|_| spent.take(&inputs, &desktop, 8, Use::Starting, 2_000))
            .count();
        assert_eq!(starts, STARTS_MOST);
    }

    #[test]
    fn one_act_closes_as_many_windows_as_it_asks_for_and_does_nothing_else() {
        let (desktop, _other) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        inputs.sent(&desktop, 7, true, 1_000);
        inputs.sent(&desktop, 8, true, 1_000);
        inputs.brought(&desktop, 1_000);
        for serial in [7, ACT] {
            let mut take = |what, now| spent.take(&inputs, &desktop, serial, what, now);
            assert!(take(Use::Closing, 1_000), "{serial}");
            assert!(take(Use::Closing, 1_001), "{serial}");
            assert!(!take(Use::Request, 1_001), "{serial}");
            assert!(take(Use::Closing, 1_002), "{serial}");
            assert!(!take(Use::Closing, 1_001 + PASTE_WINDOW_NS), "{serial}: it is late");
        }
        let mut take = |what| spent.take(&inputs, &desktop, 8, what, 1_000);
        assert!(take(Use::Request));
        assert!(!take(Use::Closing), "what raised a window closes none");
    }

    #[test]
    fn an_act_of_the_screen_readers_is_good_once_with_the_serial_nothing_has() {
        let (desktop, other) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        let mut take = |inputs: &Inputs, now| spent.take(inputs, &desktop, ACT, Use::Request, now);
        assert!(!take(&inputs, 1_000));
        inputs.brought(&other, 1_000);
        assert!(!take(&inputs, 1_000));
        inputs.brought(&desktop, 1_000);
        assert!(take(&inputs, 1_001));
        assert!(!take(&inputs, 1_002), "one act does one thing");
        inputs.brought(&desktop, 2_000);
        assert!(take(&inputs, 2_000));
        inputs.brought(&desktop, 3_000);
        assert!(!take(&inputs, 3_001 + PASTE_WINDOW_NS));
    }

    #[test]
    fn the_press_that_ends_the_marking_starts_one_program_and_nothing_else() {
        let (desktop, _) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        inputs.sent(&desktop, 7, true, 1_000);
        let mut take = |what| spent.take(&inputs, &desktop, 7, what, 1_000);
        assert!(take(Use::LeavingPicture));
        assert!(!take(Use::Picture) && !take(Use::Request) && !take(Use::LeavingPicture));
        assert!(take(Use::Starting));
        assert!(!take(Use::Starting), "one is what the press was for");
        inputs.driven = true;
        inputs.sent(&desktop, 8, true, 1_000);
        let mut take = |what| spent.take(&inputs, &desktop, 8, what, 1_000);
        assert!(!take(Use::LeavingPicture), "a program pressed that");
    }

    #[test]
    fn what_a_program_that_drives_the_desktop_pressed_is_good_for_all_but_a_picture() {
        let (desktop, _) = two();
        let (mut inputs, mut spent) = (Inputs::default(), Spent::default());
        inputs.driven = true;
        inputs.sent(&desktop, 7, true, 1_000);
        inputs.brought(&desktop, 1_000);
        inputs.driven = false;
        inputs.sent(&desktop, 8, true, 1_000);
        for (serial, good) in [(7, false), (ACT, false), (8, true)] {
            assert_eq!(
                spent.take(&inputs, &desktop, serial, Use::Picture, 1_000),
                good,
                "{serial}"
            );
        }
        assert!(spent.take(&inputs, &desktop, 7, Use::Request, 1_000));
        inputs.brought(&desktop, 2_000);
        assert!(spent.take(&inputs, &desktop, ACT, Use::Picture, 2_000));
    }
}
