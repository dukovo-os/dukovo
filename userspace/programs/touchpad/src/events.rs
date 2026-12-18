// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A touchpad's frames, from the events of its file (radix-input(2)).
//!
//! A touchpad reports its fingers as Linux's type B multi-touch
//! protocol does: ABS_MT_SLOT names the slot the ABS_MT_* events after
//! it are about, and stays named from one report to the next; a finger
//! that lands gets a new ABS_MT_TRACKING_ID, and -1 when it lifts; each
//! report says only what changed. BTN_TOOL_FINGER to BTN_TOOL_QUINTTAP
//! say how many fingers touch, which may be more than the slots hold.
//! [`Frames`] keeps what every slot holds and gives a [`Frame`] of all
//! of them at each SYN_REPORT.
//!
//! After SYN_DROPPED or SYN_RESUMED the reader has missed events, and
//! asks the device what it holds now: [`Frames::resync`] takes that.

use radix_abi::input::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOOL_TYPE, ABS_MT_TRACKING_ID,
    BTN_TOOL_DOUBLETAP, BTN_TOOL_FINGER, BTN_TOOL_QUADTAP, BTN_TOOL_QUINTTAP, BTN_TOOL_TRIPLETAP,
    EV_ABS, EV_KEY, EV_SYN, MT_TOOL_PALM, SYN_DROPPED, SYN_REPORT,
};

use crate::{BUTTON_CODES, Contact, Frame, SLOTS};

/// The keys that count the fingers that touch, and how many each says.
const TOOLS: [(u16, usize); 5] = [
    (BTN_TOOL_FINGER, 1),
    (BTN_TOOL_DOUBLETAP, 2),
    (BTN_TOOL_TRIPLETAP, 3),
    (BTN_TOOL_QUADTAP, 4),
    (BTN_TOOL_QUINTTAP, 5),
];

/// What one slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    /// The finger's number, or -1 for none.
    id: i32,
    x: i32,
    y: i32,
    /// Whether the device calls it a palm.
    palm: bool,
}

/// No finger.
const EMPTY: Slot = Slot { id: -1, x: 0, y: 0, palm: false };

/// What a touchpad says it holds, read after events were missed: one
/// value for each slot of each ABS_MT_* axis (INPUT_SLOTS), the slot
/// named last (INPUT_AXIS of ABS_MT_SLOT), and its keys that are down
/// (INPUT_STATE of EV_KEY).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// ABS_MT_TRACKING_ID of each slot.
    pub ids: Vec<i32>,
    /// ABS_MT_POSITION_X of each slot.
    pub x: Vec<i32>,
    /// ABS_MT_POSITION_Y of each slot.
    pub y: Vec<i32>,
    /// ABS_MT_TOOL_TYPE of each slot; none where the device has no such
    /// axis.
    pub tools: Vec<i32>,
    /// The slot named last.
    pub slot: i32,
    /// A bit for each key code that is down, as INPUT_STATE gives them.
    pub keys: Vec<u8>,
}

/// What a touchpad's file has said so far.
#[derive(Debug)]
pub struct Frames {
    slots: [Slot; SLOTS],
    /// The slot the ABS_MT_* events are about.
    slot: usize,
    /// Which of [`TOOLS`] are down, by bit.
    tools: u8,
    /// Which buttons are down, as [`Frame::buttons`] has them.
    buttons: u8,
    frame: Frame,
}

impl Default for Frames {
    fn default() -> Frames {
        Frames { slots: [EMPTY; SLOTS], slot: 0, tools: 0, buttons: 0, frame: Frame::default() }
    }
}

impl Frames {
    /// Takes the file's next event, of `kind` and `code` with `value`,
    /// at `time_ns`: at the end of a report, the frame of everything the
    /// touchpad holds.
    pub fn take(&mut self, time_ns: u64, kind: u16, code: u16, value: i32) -> Option<&Frame> {
        let slot = &mut self.slots[self.slot];
        match (kind, code) {
            (EV_SYN, SYN_REPORT) => return Some(self.report(time_ns)),
            // The rest of the report is lost; the reader asks what the
            // device holds ([`Frames::resync`]).
            (EV_SYN, SYN_DROPPED) => {}
            (EV_ABS, ABS_MT_SLOT) => {
                // A slot past the kernel's most is no slot: its events
                // go to the last one, which they cannot harm more.
                self.slot = usize::try_from(value).map_or(0, |slot| slot.min(SLOTS - 1));
            }
            // A slot keeps its place and tool when its finger lifts, as
            // the device does: it says again only what changes, so the
            // next finger in the slot may land where the last lifted.
            (EV_ABS, ABS_MT_TRACKING_ID) => slot.id = value.max(-1),
            (EV_ABS, ABS_MT_POSITION_X) => slot.x = value,
            (EV_ABS, ABS_MT_POSITION_Y) => slot.y = value,
            (EV_ABS, ABS_MT_TOOL_TYPE) => slot.palm = value == MT_TOOL_PALM,
            (EV_KEY, code) => self.key(code, value != 0),
            _ => {}
        }
        None
    }

    /// The device holds what `held` says, after events were missed.
    pub fn resync(&mut self, held: &Held) {
        let at = |values: &[i32], slot: usize| values.get(slot).copied().unwrap_or(0);
        for (slot, kept) in self.slots.iter_mut().enumerate() {
            let id = held.ids.get(slot).copied().unwrap_or(-1);
            *kept = if id < 0 {
                EMPTY
            } else {
                Slot {
                    id,
                    x: at(&held.x, slot),
                    y: at(&held.y, slot),
                    palm: at(&held.tools, slot) == MT_TOOL_PALM,
                }
            };
        }
        self.slot = usize::try_from(held.slot).map_or(0, |slot| slot.min(SLOTS - 1));
        let down = |code: u16| {
            let byte = held.keys.get(usize::from(code / 8)).copied().unwrap_or(0);
            byte & (1 << (code % 8)) != 0
        };
        (self.tools, self.buttons) = (0, 0);
        for (bit, (code, _)) in TOOLS.into_iter().enumerate() {
            self.tools |= u8::from(down(code)) << bit;
        }
        for (bit, code) in BUTTON_CODES.into_iter().enumerate() {
            self.buttons |= u8::from(down(code)) << bit;
        }
    }

    /// A key of the device's went down or up: a count of fingers or a
    /// button.
    fn key(&mut self, code: u16, down: bool) {
        let tool = TOOLS.iter().position(|(tool, _)| *tool == code);
        let button = BUTTON_CODES.iter().position(|button| *button == code);
        let (bits, bit) = match (tool, button) {
            (Some(bit), _) => (&mut self.tools, bit),
            (None, Some(bit)) => (&mut self.buttons, bit),
            // BTN_TOUCH says no more than the slots do.
            (None, None) => return,
        };
        if down {
            *bits |= 1 << bit;
        } else {
            *bits &= !(1 << bit);
        }
    }

    /// The frame of everything the touchpad holds at `time_ns`.
    fn report(&mut self, time_ns: u64) -> &Frame {
        let frame = &mut self.frame;
        frame.time_ns = time_ns;
        frame.contacts.clear();
        for (slot, held) in self.slots.iter().enumerate() {
            if held.id >= 0 {
                let Slot { id, x, y, palm } = *held;
                frame.contacts.push(Contact { slot, id, x, y, palm });
            }
        }
        // The most fingers any of the tools says: a device changing
        // from one count to the next may say both for a moment.
        frame.fingers = TOOLS
            .iter()
            .enumerate()
            .filter(|(bit, _)| self.tools & (1 << bit) != 0)
            .map(|(_, (_, count))| *count)
            .max()
            .unwrap_or(0);
        frame.buttons = self.buttons;
        frame
    }
}
