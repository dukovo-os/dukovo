// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's input as the clipboard asks for it: what a program may
//! paste and copy only in a moment after its own window had real input
//! (section 16.5, section 45.4).
//!
//! The desktop notes each key and pointer button event it sends a
//! program ([`Inputs::sent`]), with the serial the event carried and
//! the time it was sent. A paste is served only to the program whose
//! window has the keyboard, and only if that program had a key or button
//! press in the last [`PASTE_WINDOW`]; a copy is taken only after such a
//! press, with the serial of an event the program was sent in that time.
//! The primary selection is taken with the serial of a press or a
//! release of that time alone, as a drag ends long after its press
//! ([`super::primary`]). Input is counted per program, not per window: a
//! program's windows share it. Input a test asks for through
//! `dukovo_test_input_v1` goes through the same calls as a device's, so
//! it counts as real input in a test image.
//!
//! A step of the wheel is no such input: a program pastes nothing for it.
//! The one thing it lets is noted apart ([`Inputs::scrolled`]), and has no
//! serial, since the protocol gives a wheel's event none. So is a step of a
//! drag that the person carries over a program's surface
//! ([`Inputs::carried`]): the press it began with went to another.
//!
//! What only the person may ask for, a picture of the screen, asks
//! [`Inputs::is_driven`] too: input of a program that drives the desktop goes
//! the same way as a device's and is as good for everything else.
//!
//! The clipboard's kinds are told as before, without their bytes.
//! Watchers ([`super::control`]) and elevated programs are the
//! person's own and are not held to this rule.
//!
//! A refused paste or copy is one line on the desktop's standard error
//! and in the system's log, which names the program and why.

use std::time::Duration;

use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::backend::ClientId;

use crate::clients::{Kind, Peer};

/// How long after a program's window had real input the program may
/// paste or copy. A paste that comes from a timer or from a script
/// long after the person's key is how a program in the background
/// reads what the person copied for another; a second is longer than
/// any program takes to answer a key and shorter than the person's
/// next thought (section 16.5).
pub const PASTE_WINDOW: Duration = Duration::from_secs(1);

/// [`PASTE_WINDOW`] in nanoseconds, as the monotonic clock counts.
pub const PASTE_WINDOW_NS: u64 = PASTE_WINDOW.as_secs() * 1_000_000_000;

/// For how long it is known where the person was at work: as long as a token
/// may bring a window forward, which their work elsewhere ends.
const WORK_NS: u64 = crate::activation::LASTS_NS;

/// How many steps of the wheel are remembered: a hand that spins a wheel
/// turns it by fewer notches in [`PASTE_WINDOW`], and one step each is all
/// that fingers on a touchpad come to in that time. The oldest go first.
const SCROLLS_MOST: usize = 64;

/// What one program was sent.
#[derive(Debug)]
struct Sent {
    program: ClientId,
    /// When a key or a button went down for the program last.
    pressed_at: Option<u64>,
    /// When the press was last that led to work outside the program
    /// ([`Inputs::take_press`]).
    led_at: Option<u64>,
    /// The serials of the key and button events the program was sent in
    /// the last [`PASTE_WINDOW`], with the time of each.
    serials: Vec<(u32, u64)>,
    /// Those of them that a program's input led to.
    driven: Vec<u32>,
}

/// The hand that the person has on a mouse or a touchpad.
#[derive(Debug, Default)]
pub struct Hand {
    /// Whether it holds a button down, whoever heard of the press.
    pub holds: bool,
    /// When it last moved the pointer, pressed, let go or scrolled.
    pub last: Option<u64>,
}

/// The key and button events the programs were sent.
#[derive(Debug, Default)]
pub struct Inputs {
    pub hand: Hand,
    /// Whether the input that is being dealt with is that of a program that
    /// drives the desktop, and not of a device in the person's hands.
    pub driven: bool,
    programs: Vec<Sent>,
    /// The programs that were sent a press, or brought an act, with the time
    /// of the last of each: the latest at the end, and before it those of the
    /// last [`WORK_NS`].
    worked_in: Vec<(ClientId, u64)>,
    /// When a key or a button went down last, whoever heard of it: a program,
    /// a card, a marking or nobody.
    last_down: Option<u64>,
    /// The programs that were brought an act of the person's in the last
    /// [`PASTE_WINDOW`], with the time of the last.
    acts: Vec<(ClientId, u64)>,
    /// The programs whose last act a program's input led to.
    driven_acts: Vec<ClientId>,
    /// The programs whose last act led to work outside them
    /// ([`Inputs::take_act`]).
    led_acts: Vec<ClientId>,
    /// The programs that the wheel was turned over in the last
    /// [`PASTE_WINDOW`], with the time of each step that has led to nothing
    /// yet: no more than [`SCROLLS_MOST`].
    scrolls: Vec<(ClientId, u64)>,
    /// The program that a drag was carried over last, and when, while that
    /// step has led to nothing yet.
    carried: Option<(ClientId, u64)>,
}

impl Inputs {
    /// A key or a button event with `serial` was sent to `program` at
    /// `now_ns` on the monotonic clock. A press is real input; a
    /// release only gives a serial a program may copy with.
    pub fn sent(&mut self, program: &ClientId, serial: u32, pressed: bool, now_ns: u64) {
        self.notes(program, serial, pressed, now_ns);
        if pressed {
            self.works_in(program, now_ns);
        }
    }

    /// As [`Inputs::sent`], for a key that changes what others do, such as
    /// Super. To press it is no work in `program` yet: the shortcut it begins
    /// may be the desktop's, which is sent the key that ends it.
    pub fn sent_modifier(&mut self, program: &ClientId, serial: u32, pressed: bool, now_ns: u64) {
        self.notes(program, serial, pressed, now_ns);
    }

    /// Notes the event `serial` that `program` was sent at `now_ns`.
    fn notes(&mut self, program: &ClientId, serial: u32, pressed: bool, now_ns: u64) {
        let at =
            self.programs.iter().position(|sent| sent.program == *program).unwrap_or_else(|| {
                let sent = Sent {
                    program: program.clone(),
                    pressed_at: None,
                    led_at: None,
                    serials: Vec::new(),
                    driven: Vec::new(),
                };
                self.programs.push(sent);
                self.programs.len() - 1
            });
        let sent = &mut self.programs[at];
        if pressed {
            sent.pressed_at = Some(now_ns);
        }
        sent.serials.retain(|(_, at)| within(*at, now_ns));
        sent.serials.push((serial, now_ns));
        sent.driven.retain(|driven| sent.serials.iter().any(|(serial, _)| serial == driven));
        if self.driven {
            sent.driven.push(serial);
        }
        // A program that has been quiet for longer than the window has
        // nothing the record could say.
        self.programs.retain(|other| {
            other.serials.iter().any(|(_, at)| within(*at, now_ns))
                || other.pressed_at.is_some_and(|at| within(at, now_ns))
        });
    }

    /// The person pressed or did something in `program` at `now_ns`.
    fn works_in(&mut self, program: &ClientId, now_ns: u64) {
        let lately = |at: u64| now_ns.saturating_sub(at) <= WORK_NS;
        self.worked_in.retain(|(other, at)| other != program && lately(*at));
        self.worked_in.push((program.clone(), now_ns));
    }

    /// Whether `program` was sent a key or button press in the last
    /// [`PASTE_WINDOW`] before `now_ns`.
    pub fn pressed_lately(&self, program: &ClientId, now_ns: u64) -> bool {
        self.programs
            .iter()
            .find(|sent| sent.program == *program)
            .and_then(|sent| sent.pressed_at)
            .is_some_and(|at| within(at, now_ns))
    }

    /// At `now_ns` the person did something for `program` that reaches it
    /// as no key or button event: they pressed its global shortcut,
    /// dropped something on its window, asked for the window to close, or
    /// had their screen reader do something in it. A window of the
    /// program may come forward for it ([`crate::activation`]); it is no
    /// reason to give the program the clipboard.
    pub fn brought(&mut self, program: &ClientId, now_ns: u64) {
        self.acts.retain(|(other, at)| other != program && within(*at, now_ns));
        self.acts.push((program.clone(), now_ns));
        self.driven_acts.retain(|other| other != program);
        self.led_acts.retain(|other| other != program);
        if self.driven {
            self.driven_acts.push(program.clone());
        }
        self.works_in(program, now_ns);
    }

    /// At `now_ns` the person went to a window of `program` with no event
    /// that it is sent: they chose it from the list of windows or pressed
    /// its frame. They are at work there, and what the program they left
    /// was sent before is no reason for a window of its to come forward.
    pub fn went_to(&mut self, program: &ClientId, now_ns: u64) {
        self.works_in(program, now_ns);
    }

    /// When `program` was last brought an act of the person's, if that was
    /// in the last [`PASTE_WINDOW`] before `now_ns`.
    pub fn brought_at(&self, program: &ClientId, now_ns: u64) -> Option<u64> {
        let act = self.acts.iter().find(|(other, _)| other == program);
        act.map(|&(_, at)| at).filter(|&at| within(at, now_ns))
    }

    /// Whether a program's input led to the event `serial` that `program` was
    /// sent, or without a serial to the last act it was brought.
    pub fn is_driven(&self, program: &ClientId, serial: Option<u32>) -> bool {
        let Some(serial) = serial else { return self.driven_acts.contains(program) };
        let sent = self.programs.iter().find(|sent| sent.program == *program);
        sent.is_some_and(|sent| sent.driven.contains(&serial))
    }

    /// Whether `program` was sent the key or button event `serial` in the
    /// last [`PASTE_WINDOW`] before `now_ns`, and the press it belongs to led
    /// to no work outside the program yet: an administrator's, or that of a
    /// Terminal in its window. The press is spent with the answer: a
    /// press and its release have a serial each, and are one act.
    pub fn take_press(&mut self, program: &ClientId, serial: u32, now_ns: u64) -> bool {
        let sent = self.programs.iter_mut().find(|sent| sent.program == *program);
        let Some(sent) = sent else { return false };
        let carried = sent.serials.iter().any(|(was, at)| *was == serial && within(*at, now_ns));
        if !carried || sent.pressed_at.is_none() || sent.pressed_at == sent.led_at {
            return false;
        }
        sent.led_at = sent.pressed_at;
        true
    }

    /// As [`Inputs::take_press`], for what the person did in `program` that
    /// reached it as no key or button event, such as their screen reader's act.
    pub fn take_act(&mut self, program: &ClientId, now_ns: u64) -> bool {
        if self.brought_at(program, now_ns).is_none() || self.led_acts.contains(program) {
            return false;
        }
        self.led_acts.push(program.clone());
        true
    }

    /// The wheel, or fingers that scroll, went a step on over a surface of
    /// `program` at `now_ns`.
    pub fn scrolled(&mut self, program: &ClientId, now_ns: u64) {
        self.scrolls.retain(|(_, at)| within(*at, now_ns));
        if self.scrolls.len() == SCROLLS_MOST {
            self.scrolls.remove(0);
        }
        self.scrolls.push((program.clone(), now_ns));
    }

    /// Whether that was so in the last [`PASTE_WINDOW`] before `now_ns`. The
    /// step is spent with the answer, as each lets one thing.
    pub fn take_scroll(&mut self, program: &ClientId, now_ns: u64) -> bool {
        let good = |(over, at): &(ClientId, u64)| over == program && within(*at, now_ns);
        let step = self.scrolls.iter().position(good);
        step.map(|at| self.scrolls.remove(at)).is_some()
    }

    /// The person carried a drag over a surface of `program` at `now_ns`,
    /// onto it or on.
    pub fn carried(&mut self, program: &ClientId, now_ns: u64) {
        self.carried = Some((program.clone(), now_ns));
    }

    /// Whether that was so in the last [`PASTE_WINDOW`] before `now_ns`. The
    /// step is spent with the answer, as each lets one thing.
    pub fn take_carried(&mut self, program: &ClientId, now_ns: u64) -> bool {
        self.carried.take_if(|(over, at)| over == program && within(*at, now_ns)).is_some()
    }

    /// The program that was sent the last press, or brought the last act,
    /// if that was after `at_ns`.
    pub fn pressed_since(&self, at_ns: u64) -> Option<&ClientId> {
        self.worked_in.last().filter(|(_, at)| *at > at_ns).map(|(program, _)| program)
    }

    /// Whether a program but those that `counts_not` was sent a press, or
    /// brought an act, after `at_ns`, whatever the person did since. What is
    /// older than [`WORK_NS`] is not known any more.
    pub fn worked_elsewhere(&self, at_ns: u64, counts_not: impl Fn(&ClientId) -> bool) -> bool {
        self.worked_in.iter().any(|(program, at)| *at > at_ns && !counts_not(program))
    }

    /// A key or a button went down at `now_ns`.
    pub fn went_down(&mut self, now_ns: u64) {
        self.last_down = Some(now_ns);
    }

    /// When a key or a button went down last, which tells one press from
    /// every other.
    pub fn last_down(&self) -> Option<u64> {
        self.last_down
    }

    /// Whether the person pressed or did anything after `at_ns`, whoever it
    /// was for.
    pub fn is_at_work_since(&self, at_ns: u64) -> bool {
        self.last_down.is_some_and(|at| at > at_ns) || self.pressed_since(at_ns).is_some()
    }

    /// Whether `serial` is that of a key or button event `program` was
    /// sent in the last [`PASTE_WINDOW`] before `now_ns`.
    pub fn carries(&self, program: &ClientId, serial: u32, now_ns: u64) -> bool {
        self.carried_at(program, serial, now_ns).is_some()
    }

    /// When `program` was sent the key or button event `serial`, if that was
    /// in the last [`PASTE_WINDOW`] before `now_ns`.
    pub fn carried_at(&self, program: &ClientId, serial: u32, now_ns: u64) -> Option<u64> {
        let sent = self.programs.iter().find(|sent| sent.program == *program)?;
        let event = sent.serials.iter().find(|(was, at)| *was == serial && within(*at, now_ns));
        event.map(|&(_, at)| at)
    }
}

/// Whether `at` is no more than [`PASTE_WINDOW`] before `now_ns`.
fn within(at: u64, now_ns: u64) -> bool {
    now_ns.saturating_sub(at) <= PASTE_WINDOW_NS
}

/// Why a program may not paste or copy now.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No window of the program has the keyboard.
    NoKeyboard,
    /// The program's window had no key or button press in the last
    /// [`PASTE_WINDOW`].
    NoInput,
    /// The serial is not that of an event the program was sent in the
    /// last [`PASTE_WINDOW`].
    WrongSerial,
}

impl Refused {
    /// The reason, as the log says it.
    fn said(&self) -> &'static str {
        match self {
            Refused::NoKeyboard => "its window does not have the keyboard",
            Refused::NoInput => "its window had no key or button press in the last second",
            Refused::WrongSerial => {
                "the serial is not that of an event sent to it in the last second"
            }
        }
    }
}

/// Names `program` for the log.
pub fn named(program: &Client) -> String {
    let who = &Peer::of(program).who;
    match &who.kind {
        Kind::App(app) => format!("{} (process {})", app.id, who.process),
        _ => format!("process {}", who.process),
    }
}

/// Says that `program`'s `what` was refused, and why.
pub fn say_refused(program: &Client, what: &str, why: &Refused) {
    crate::log::say(&format!("clipboard: {} may not {what}: {}", named(program), why.said()));
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;

    use smithay::reexports::wayland_server::Display;
    use smithay::reexports::wayland_server::backend::{ClientData, ClientId};

    use super::{Inputs, PASTE_WINDOW_NS, SCROLLS_MOST, WORK_NS};

    struct Nothing;

    impl ClientData for Nothing {}

    /// The IDs of two programs of one display.
    fn two() -> (ClientId, ClientId) {
        let display = Display::<()>::new().unwrap();
        let program = || {
            let (ours, _theirs) = UnixStream::pair().unwrap();
            display.handle().insert_client(ours, Arc::new(Nothing)).unwrap().id()
        };
        (program(), program())
    }

    #[test]
    fn a_press_counts_until_the_window_has_passed() {
        let mut inputs = Inputs::default();
        let program = two().0;
        assert!(!inputs.pressed_lately(&program, 5));
        inputs.sent(&program, 7, true, 1_000);
        assert!(inputs.pressed_lately(&program, 1_000));
        assert!(inputs.pressed_lately(&program, 1_000 + PASTE_WINDOW_NS));
        assert!(!inputs.pressed_lately(&program, 1_001 + PASTE_WINDOW_NS));
    }

    #[test]
    fn a_release_is_a_serial_to_copy_with_and_no_input_to_paste_with() {
        let mut inputs = Inputs::default();
        let program = two().0;
        inputs.sent(&program, 7, false, 1_000);
        assert!(!inputs.pressed_lately(&program, 1_000));
        assert!(inputs.carries(&program, 7, 1_000));
    }

    #[test]
    fn a_serial_is_the_one_sent_and_only_in_time() {
        let mut inputs = Inputs::default();
        let program = two().0;
        inputs.sent(&program, 7, true, 1_000);
        inputs.sent(&program, 9, false, 2_000);
        assert!(inputs.carries(&program, 7, 2_000));
        assert!(inputs.carries(&program, 9, 2_000));
        assert!(!inputs.carries(&program, 8, 2_000));
        assert!(inputs.carries(&program, 9, 2_000 + PASTE_WINDOW_NS));
        assert!(!inputs.carries(&program, 7, 1_001 + PASTE_WINDOW_NS));
    }

    #[test]
    fn an_act_that_is_no_event_gives_a_program_no_clipboard() {
        let mut inputs = Inputs::default();
        let (first, second) = two();
        inputs.brought(&first, 1_000);
        assert_eq!(inputs.brought_at(&first, 1_000 + PASTE_WINDOW_NS), Some(1_000));
        assert_eq!(inputs.brought_at(&first, 1_001 + PASTE_WINDOW_NS), None);
        assert_eq!(inputs.brought_at(&second, 1_000), None);
        assert!(!inputs.pressed_lately(&first, 1_000));
        // The person is at work in that program.
        assert_eq!(inputs.pressed_since(999), Some(&first));
        assert_eq!(inputs.pressed_since(1_000), None);
    }

    #[test]
    fn an_act_that_is_no_event_lets_one_thing_in_time() {
        let (mut inputs, (first, second)) = (Inputs::default(), two());
        assert!(!inputs.take_act(&first, 1_000), "nobody did anything");
        inputs.brought(&first, 1_000);
        assert!(!inputs.take_act(&second, 1_000));
        assert!(inputs.take_act(&first, 1_000 + PASTE_WINDOW_NS));
        assert!(!inputs.take_act(&first, 1_000 + PASTE_WINDOW_NS));
        inputs.brought(&first, 2_000);
        assert!(!inputs.take_act(&first, 2_001 + PASTE_WINDOW_NS));
    }

    #[test]
    fn work_in_a_program_is_known_after_the_person_left_it_for_another() {
        let mut inputs = Inputs::default();
        let (first, second) = two();
        inputs.sent(&first, 7, true, 1_000);
        inputs.went_to(&second, 2_000);
        assert_eq!(inputs.pressed_since(999), Some(&second));
        assert!(inputs.worked_elsewhere(999, |program| *program == second));
        assert!(!inputs.worked_elsewhere(1_000, |program| *program == second));
        assert!(!inputs.worked_elsewhere(999, |program| [&first, &second].contains(&program)));
        // A release is no work, nor is a key such as Super, and one program is
        // in the list once.
        inputs.sent(&first, 8, false, 3_000);
        inputs.sent_modifier(&first, 9, true, 3_000);
        assert!(inputs.carries(&first, 9, 3_000) && inputs.pressed_lately(&first, 3_000));
        assert!(!inputs.worked_elsewhere(2_000, |_| false));
        inputs.brought(&second, 1_001 + WORK_NS);
        assert!(!inputs.worked_elsewhere(0, |program| *program == second));
        assert_eq!(inputs.worked_in.len(), 1);
    }

    #[test]
    fn a_step_of_the_wheel_lets_one_thing_in_time_and_is_no_press() {
        let mut inputs = Inputs::default();
        let (over, beside) = two();
        inputs.scrolled(&over, 1_000);
        assert!(!inputs.take_scroll(&beside, 1_000));
        assert!(inputs.take_scroll(&over, 1_000 + PASTE_WINDOW_NS));
        assert!(!inputs.take_scroll(&over, 1_000 + PASTE_WINDOW_NS), "it is spent");
        inputs.scrolled(&over, 5_000);
        assert!(!inputs.take_scroll(&over, 5_001 + PASTE_WINDOW_NS), "it is late");
        inputs.scrolled(&over, 9_000);
        assert!(!inputs.pressed_lately(&over, 9_000) && inputs.brought_at(&over, 9_000).is_none());
        assert_eq!(inputs.pressed_since(0), None);
    }

    #[test]
    fn a_step_of_a_drag_lets_one_thing_in_time_and_is_no_press() {
        let mut inputs = Inputs::default();
        let (over, beside) = two();
        inputs.carried(&over, 1_000);
        inputs.carried(&over, 1_001);
        assert!(!inputs.take_carried(&beside, 1_001));
        assert!(inputs.take_carried(&over, 1_001 + PASTE_WINDOW_NS));
        assert!(!inputs.take_carried(&over, 1_001 + PASTE_WINDOW_NS), "it is spent");
        inputs.carried(&over, 5_000);
        assert!(!inputs.take_carried(&over, 5_001 + PASTE_WINDOW_NS), "it is late");
        assert!(!inputs.pressed_lately(&over, 5_000) && inputs.brought_at(&over, 5_000).is_none());
        assert_eq!(inputs.pressed_since(0), None);
    }

    #[test]
    fn no_more_steps_are_kept_than_a_hand_turns_in_a_second() {
        let mut inputs = Inputs::default();
        let program = two().0;
        (0..1_000).for_each(|at| inputs.scrolled(&program, at));
        let kept = (0..1_000).filter(|_| inputs.take_scroll(&program, 1_000)).count();
        assert_eq!(kept, SCROLLS_MOST);
    }

    #[test]
    fn one_program_s_input_is_not_another_s() {
        let mut inputs = Inputs::default();
        let (first, second) = two();
        inputs.sent(&first, 7, true, 1_000);
        assert!(!inputs.pressed_lately(&second, 1_000));
        assert!(!inputs.carries(&second, 7, 1_000));
    }

    #[test]
    fn serials_that_are_too_old_are_forgotten_as_the_next_arrives() {
        let mut inputs = Inputs::default();
        let program = two().0;
        inputs.sent(&program, 7, true, 1_000);
        inputs.sent(&program, 9, true, 2 * PASTE_WINDOW_NS);
        assert!(!inputs.carries(&program, 7, 2 * PASTE_WINDOW_NS));
        assert!(inputs.carries(&program, 9, 2 * PASTE_WINDOW_NS));
    }
}
