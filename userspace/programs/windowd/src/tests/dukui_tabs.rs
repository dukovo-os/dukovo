// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's windows as tabs of one frame, with the platform every DukUI app
//! runs on at the other end of the connection (`dukui.rs`): what the app
//! says of a window's group reaches the desktop, and where each window is
//! among its tabs comes back.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;

use dukui_platform::{
    Event, Frame, Platform, Size, TabAct, TabGroup, TabPlace, Tabbing, WindowId, WindowOptions,
};

use super::dukui::{Pump, ask, on};
use super::{PERSON, World};
use crate::clients::{Kind, Who};

const SIZE: Size = Size { width: 320, height: 200 };

/// What the app has heard of its windows, up to what it waited for last.
#[derive(Default)]
struct Heard {
    configured: HashMap<WindowId, Option<Size>>,
    places: HashMap<WindowId, (u32, u32, u32)>,
    focus: Option<WindowId>,
}

impl Heard {
    /// Takes in what the desktop says until `holds` does.
    fn until(&mut self, pump: &mut Pump, holds: impl Fn(&Heard) -> bool) {
        if holds(self) {
            return;
        }
        pump.until(|event| {
            match event {
                Event::Configure { window, size, .. } => {
                    self.configured.insert(*window, *size);
                }
                Event::Tabs { window, place: TabPlace { place, count, others } } => {
                    self.places.insert(*window, (*place, *count, *others));
                }
                Event::Focus { window, focused: true } => self.focus = Some(*window),
                _ => {}
            }
            holds(self)
        });
    }

    /// Opens a window that prefers to be a tab of the group `group`, and
    /// shows its first frame.
    fn open(&mut self, pump: &mut Pump, group: &str) -> WindowId {
        let tabs = TabGroup {
            tabbing: Tabbing::Preferred,
            name: group.to_owned(),
            makes: true,
            always: false,
            beside: None,
        };
        let options = WindowOptions {
            app_id: "org.example.book".to_owned(),
            size: SIZE,
            tabs: Some(tabs),
            ..WindowOptions::default()
        };
        let window = pump.platform.open(&options).unwrap();
        self.until(pump, |heard| heard.configured.contains_key(&window));
        let Size { width, height } = self.configured[&window].unwrap_or(SIZE);
        let pixels = vec![0xff20_4060; (width * height) as usize];
        let frame = Frame { number: 1, width, height, pixels: &pixels, damage: &[] };
        assert!(pump.platform.present(window, &frame).unwrap());
        self.until(pump, |heard| heard.focus == Some(window));
        window
    }
}

#[test]
fn an_apps_windows_share_a_frame_and_turn_part_and_merge_as_it_asks() {
    let mut world = World::one_screen();
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in(ours, who).unwrap();
    let app = on(theirs);
    ask(&mut world, &app, |pump| {
        let mut heard = Heard::default();
        let first = heard.open(pump, "pages");
        let second = heard.open(pump, "pages");
        // Its place, how many tabs are there and how many windows are not.
        heard.until(pump, |heard| heard.places.get(&second) == Some(&(1, 2, 0)));
        pump.platform.act_on_tabs(second, TabAct::ShowNext).unwrap();
        heard.until(pump, |heard| heard.focus == Some(first));
        pump.platform.act_on_tabs(first, TabAct::MoveOut).unwrap();
        heard.until(pump, |heard| heard.places.get(&first) == Some(&(0, 1, 1)));
        pump.platform.act_on_tabs(first, TabAct::MergeAll).unwrap();
        heard.until(pump, |heard| heard.places.get(&first) == Some(&(0, 2, 0)));
        let other = heard.open(pump, "notes");
        assert_eq!(heard.places.get(&other).unwrap_or(&(0, 1, 0)), &(0, 1, 0));
    });
}
