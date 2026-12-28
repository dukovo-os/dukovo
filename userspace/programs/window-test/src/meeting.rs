// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that shares the screen or a window in a call: the guest's side of
//! the boot test `screen-capture` (ADR 1274).
//!
//! Its window is all of one color. Pressed there, 1 has the person pick a
//! window, 2 a screen, and 3 goes on with what the app was given last. The
//! app asks for *screen.capture* first where it may not capture, and asks
//! for the picker as soon as the person allowed it. Twice it asks with no
//! press at all: when its window opens, and when the person has stopped it.
//!
//! It says in the file `said` of its own data what it is told, as a sandbox
//! has no way to the log, and [`relays`](crate::actions::relays) passes that
//! on. Of the frames it says that its window's color is in one, for which it
//! draws the window in another color, and that this one is in a later frame.

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

use window_protocols::capture::{Asks, How, Kind, Pointer, Reason};
use window_protocols::client::{
    Capture, CaptureFrame, CaptureTold, Captures, PermissionTold, Permissions,
};
use window_protocols::permissions::State;
use window_test::{Client, Heard, Outcome};

use crate::{PATIENCE, TURN, WINDOW, say_in, write};

/// What it asks for, and why.
const PERMISSION: &str = "screen.capture";
const WHY: &str = "Meeting shows the others what you pick.";

/// The Linux codes of the keys 1, 2 and 3.
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_3: u32 = 4;

/// The two colors of its window, as red, green, blue and cover. Nothing else
/// on the desktop has either.
const COLORS: [[u8; 4]; 2] = [[200, 30, 120, 255], [20, 140, 90, 255]];

/// How many pixels of a frame have the window's color at least where the
/// window is in it: round corners take some, and a bar of the desktop's may.
const ENOUGH: usize = (WINDOW.0 * WINDOW.1 / 2) as usize;

/// How many frames a second it has at the most.
const RATE: u32 = 30;

/// What a capture has shown so far.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Nothing,
    TheWindow,
    TheChange,
}

/// A capture that runs.
struct Runs {
    capture: Capture,
    /// The memory its frames are in.
    memory: Option<File>,
    seen: Seen,
}

struct App {
    client: Client,
    permissions: Permissions,
    captures: Captures,
    /// Whether it may capture.
    may: bool,
    /// What the person is to pick once they allowed it.
    wants: Option<Kind>,
    runs: Option<Runs>,
    /// What has the last capture go on.
    token: String,
    /// Which of the colors its window has.
    color: usize,
}

/// The app, until its desktop ends.
pub fn app() -> Outcome {
    let its_data = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let said = File::options().append(true).create(true).open(Path::new(&its_data).join("said"));
    say_in(said.map_err(|err| format!("said: {err}"))?)?;
    let mut client = Client::of_environment()?;
    let permissions = client.asks_for_permissions()?;
    let captures = client.captures()?;
    client.show_color(WINDOW, COLORS[0])?;
    client.title("Meeting")?;
    client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
    write("has its window");
    let mut app = App {
        client,
        permissions,
        captures,
        may: false,
        wants: None,
        runs: None,
        token: String::new(),
        color: 0,
    };
    app.asks_by_itself()?;
    while app.client.listen(TURN).is_ok() {
        app.turn()?;
    }
    Ok(())
}

impl App {
    /// Takes in what the app was told, once.
    fn turn(&mut self) -> Outcome {
        for heard in self.client.take_heard() {
            if let Heard::Key { code, pressed: true } = heard {
                self.pressed(code)?;
            }
        }
        for told in self.permissions.told() {
            match told {
                PermissionTold::State { permission, state } if permission == PERMISSION => {
                    self.may = matches!(state, State::Granted | State::GrantedOnce);
                }
                PermissionTold::Answered { .. } if self.may => {
                    write("may capture");
                    // The person's yes is what the picker answers to.
                    if let Some(kind) = self.wants.take() {
                        self.picks(kind, 0)?;
                    }
                }
                PermissionTold::Answered { outcome, .. } => {
                    write(&format!("may not capture: {outcome:?}"));
                }
                PermissionTold::State { .. } => {}
            }
        }
        let told = self.runs.as_ref().map(|runs| runs.capture.told());
        for told in told.into_iter().flatten() {
            self.takes(told)?;
        }
        Ok(())
    }

    fn pressed(&mut self, code: u32) -> Outcome {
        let serial = self.client.input_serial().unwrap_or_default();
        let kind = match code {
            KEY_1 => Kind::Window,
            KEY_2 => Kind::Screen,
            KEY_3 => {
                write("goes on");
                let runs = self.captures.restore(&self.token, Pointer::Hidden, RATE, serial)?;
                return self.runs(runs);
            }
            _ => return Ok(()),
        };
        if self.may {
            return self.picks(kind, serial);
        }
        self.wants = Some(kind);
        write(&format!("asks for {PERMISSION}"));
        Ok(self.permissions.ask(PERMISSION, WHY, serial)?)
    }

    /// Asks for a picker after no press of the person's.
    fn asks_by_itself(&mut self) -> Outcome {
        write("asks by itself");
        self.picks(Kind::Screen, 0)
    }

    fn picks(&mut self, kind: Kind, serial: u32) -> Outcome {
        write(&format!("has {kind:?} picked"));
        let asks = Asks {
            sources: vec![kind],
            how: How::Stream,
            pointer: Pointer::Hidden,
            max_rate: RATE,
        };
        let runs = self.captures.pick(&asks, serial)?;
        self.runs(runs)
    }

    /// `capture` is the one that runs from now on, in the place of the one
    /// before.
    fn runs(&mut self, capture: Capture) -> Outcome {
        let runs = Runs { capture, memory: None, seen: Seen::Nothing };
        match self.runs.replace(runs) {
            Some(before) => Ok(before.capture.stop()?),
            None => Ok(()),
        }
    }

    fn takes(&mut self, told: CaptureTold) -> Outcome {
        let Some(runs) = &mut self.runs else { return Ok(()) };
        match told {
            CaptureTold::Chosen { source, token } => {
                self.token = token;
                write(&format!("is given a {source:?}"));
            }
            CaptureTold::Memory { memory, .. } => runs.memory = Some(memory.into()),
            CaptureTold::Changed(_) | CaptureTold::Pointer(_) => {}
            CaptureTold::Frame(frame) => {
                let memory = runs.memory.as_ref().ok_or("a frame came before its memory")?;
                let shows = has(memory, frame, COLORS[self.color])? >= ENOUGH;
                runs.capture.release(frame.number)?;
                match runs.seen {
                    Seen::Nothing if shows => {
                        runs.seen = Seen::TheWindow;
                        write("sees its window");
                        self.color = 1 - self.color;
                        self.client.show_color(WINDOW, COLORS[self.color])?;
                    }
                    Seen::TheWindow if shows => {
                        runs.seen = Seen::TheChange;
                        write("sees its window change");
                    }
                    _ => {}
                }
            }
            CaptureTold::Ended(reason) => {
                self.runs = None;
                write(&format!("is told {reason:?}"));
                if reason == Reason::Stopped {
                    return self.asks_by_itself();
                }
            }
        }
        Ok(())
    }
}

/// How many pixels of `frame` in `memory` have `color`.
fn has(memory: &File, frame: CaptureFrame, color: [u8; 4]) -> Outcome<usize> {
    let stride = frame.stride as usize;
    let mut bytes = vec![0; stride * frame.size.1 as usize];
    let read = memory.read_exact_at(&mut bytes, frame.offset.into());
    read.map_err(|err| format!("the frame's memory: {err}"))?;
    let [red, green, blue, cover] = color;
    let row = frame.size.0 as usize * 4;
    let rows = bytes.chunks_exact(stride).filter_map(|bytes| bytes.get(..row));
    let pixels = rows.flat_map(|row| row.as_chunks().0);
    Ok(pixels.filter(|pixel| **pixel == [blue, green, red, cover]).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_s_color_is_counted_in_the_frame_and_not_beside_it() {
        let [red, green, blue, cover] = COLORS[0];
        let path = std::env::temp_dir().join(format!("window-test-frame-{}", std::process::id()));
        // One pixel before the frame, then two rows of two pixels, each with
        // one more that is not the frame's.
        let its = [blue, green, red, cover];
        let bytes = [its, its, [0; 4], its, [0; 4], its, its].concat();
        std::fs::write(&path, bytes).unwrap();
        let memory = File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let frame = CaptureFrame { number: 0, offset: 4, size: (2, 2), stride: 12, time_ns: 0 };
        assert_eq!(has(&memory, frame, COLORS[0]), Ok(2));
        assert_eq!(has(&memory, frame, COLORS[1]), Ok(0));
        let past = CaptureFrame { offset: 8, ..frame };
        assert!(has(&memory, past, COLORS[0]).is_err());
    }
}
