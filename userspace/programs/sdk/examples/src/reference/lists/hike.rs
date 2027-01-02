// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Boxes at the rows of a list, by what to pack for a hike.

use std::collections::BTreeSet;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

const THINGS: [&str; 3] = ["Map", "Lamp", "Bread"];

#[derive(Default)]
struct Hike {
    packed: BTreeSet<u32>,
}

#[derive(Commands)]
enum HikeCommand {
    /// Packs things, or takes them out.
    #[command(internal)]
    Pack(Keys<u32>, bool),
}

impl Hike {
    fn things(&self) -> Keys<u32> {
        (0..3).collect()
    }

    fn name(&self, &thing: &u32) -> Text {
        Text::data(THINGS[thing as usize])
    }

    // ANCHOR: TickState
    fn is_packed(&self, thing: &u32) -> TickState {
        if self.packed.contains(thing) { TickState::On } else { TickState::Off }
    }
    // ANCHOR_END: TickState
}

impl Component for Hike {
    type Command = HikeCommand;

    fn view(&self) -> Element<HikeCommand> {
        list(Self::things, |hike: &Hike, thing: &u32| text(hike.name(thing)))
            .ticks(Self::is_packed, HikeCommand::Pack)
            .row_name(Self::name)
            .accessible_name(t!("hike-title"))
            .into_element()
    }

    fn run(&mut self, command: HikeCommand, _cx: &mut Cx<Self>) {
        let HikeCommand::Pack(things, on) = command;
        for thing in things {
            if on {
                self.packed.insert(thing);
            } else {
                self.packed.remove(&thing);
            }
        }
    }
}

#[dukui::preview]
fn tick_state_picture() -> App {
    shown(|| Hike { packed: BTreeSet::from([1]) }, 200.0, 110.0)
}

#[test]
fn space_packs_the_row_with_the_keyboard() {
    let mut app = TestApp::showing(Hike::default());
    app.click(Role::ListItem, "Map");
    app.press("Space");
    assert!(app.find(Role::ListItem, "Map").is_checked());
}
