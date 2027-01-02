// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that adds launchers to the menus (`dukovo_launchers_v1`, ADR
//! 1408), for the boot test of them. Its bundle's manifest has the program
//! as the one that `entries.added_launchers` starts, with `library open
//! {id}` in the end.
//!
//! - `library` says which launchers the app has, and which are gone, which
//!   it then lets go of.
//! - `library open ID`, as the launcher ID starts it, says so first.
//! - `library add ID NAME` then adds one, and says what came of it.
//!
//! Each ends with that. A sandbox has no way to the system's log, so the
//! app says its lines as the one of [`actions`](super::actions) does, in a
//! file of its own data.

use window_protocols::client::{LauncherPicture as Picture, LauncherTold as Told, Launchers};
use window_test::{Client, Outcome};

use crate::actions::say_in_own_data;
use crate::{TURN, write};

/// How many pixels the picture of a launcher has on a side.
const SIDE: u32 = 64;

/// A pixel of it: blue, green, red and how much it covers.
const PIXEL: [u8; 4] = [0xC0, 0x60, 0x20, 0xFF];

/// Does what `asked` says, as this file describes it.
pub fn run(asked: &[&str]) -> Outcome {
    say_in_own_data()?;
    if let ["open", id] = asked {
        write(&format!("is started for {id}"));
    }
    let mut client = Client::of_environment()?;
    let launchers = client.adds_launchers()?;
    says_until(&mut client, &launchers, |told| *told == Told::Ready)?;
    if let ["add", id, name] = asked {
        let pixels = PIXEL.repeat((SIDE * SIDE) as usize);
        let picture = Picture { side: SIDE, pixels: &pixels };
        launchers.add(id, (name, "example.org"), picture).map_err(|err| err.to_string())?;
        // The window server has it once it answers what came after.
        client.caught_up()?;
        write(&format!("asks for {id}"));
        let answered = |told: &Told| matches!(told, Told::Added(_) | Told::Refused { .. });
        says_until(&mut client, &launchers, answered)?;
    }
    Ok(())
}

/// Says what the window server tells of `launchers`, up to what is `last`.
fn says_until(client: &mut Client, launchers: &Launchers, last: fn(&Told) -> bool) -> Outcome {
    loop {
        for told in launchers.told() {
            write(&match &told {
                Told::Listed(id) => format!("has {id}"),
                Told::Ready => "knows its launchers".to_owned(),
                Told::Added(id) => format!("has added {id}"),
                Told::Refused { id, reason } => format!("is refused {id}: {reason:?}"),
                Told::Removed(id) => format!("is told that {id} is gone"),
            });
            if let Told::Removed(id) = &told {
                launchers.let_go(id).map_err(|err| err.to_string())?;
                // The program may end next, and the window server is to have it.
                client.caught_up()?;
            }
            if last(&told) {
                return Ok(());
            }
        }
        client.listen(TURN)?;
    }
}
