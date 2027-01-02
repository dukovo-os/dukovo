// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mouse, the touchpad and the pointing stick. The last two are there
//! only on a machine that has one ([`crate::machine`]).

use dukui::prelude::*;

use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::Windows;
use crate::rows::{Row, choice, heading, named_swatches, slider, ticks};
use crate::store::Store;

pub(super) const PAGE: Page = Page {
    id: "mouse",
    group: Group::Devices,
    title: || t!("mouse"),
    words: || t!("mouse-words"),
    rows,
    ..Page::PLAIN
};

fn has_touchpad(store: &Store) -> bool {
    store.machine().touchpad
}

fn has_stick(store: &Store) -> bool {
    store.machine().stick
}

fn rows() -> Vec<Row> {
    let pointer = vec![
        heading(t!("pointer")),
        slider(Windows("pointer.speed"), t!("speed"))
            .ends(t!("slow"), t!("fast"))
            .also(t!("also-pointer-speed"))
            .ai(Ai::Change),
        slider(Windows("pointer.double_click_ms"), t!("double-press"))
            .seconds()
            .backwards()
            .ends(t!("slow"), t!("fast"))
            .also(t!("also-double-press"))
            .ai(Ai::Change),
        slider(Windows("pointer.size"), t!("pointer-size"))
            .ends(t!("small"), t!("large"))
            .also(t!("also-pointer-size"))
            .ai(Ai::Change),
        named_swatches(
            Windows("pointer.color"),
            t!("pointer-color"),
            [
                ("white", t!("color-white"), "#ffffff"),
                ("black", t!("color-black"), "#000000"),
                ("yellow", t!("color-yellow"), "#ffd83b"),
            ],
            "white",
        )
        .with_names()
        .ai(Ai::Change),
        choice(
            Windows("pointer.main_button"),
            t!("main-button"),
            [("left", t!("button-left")), ("right", t!("button-right"))],
        )
        .across()
        .ai(Ai::Change),
        ticks([
            (Windows("pointer.locate"), t!("locate-pointer")),
            (Windows("pointer.middle_click_paste"), t!("middle-paste")),
        ])
        .ai(Ai::Change),
    ];
    let touchpad = [
        heading(t!("touchpad")),
        choice(
            Windows("touchpad.enabled"),
            t!("touchpad-use"),
            [
                ("on", t!("touchpad-on")),
                ("off-with-mouse", t!("touchpad-off-with-mouse")),
                ("off", t!("touchpad-off")),
            ],
        )
        .ai(Ai::Change),
        // The sliders of the page are told apart by their names; the column
        // of the labels says "Speed" under each heading.
        slider(Windows("touchpad.speed"), t!("touchpad-speed"))
            .label(t!("speed"))
            .ends(t!("slow"), t!("fast"))
            .ai(Ai::Change),
        slider(Windows("touchpad.scroll_speed"), t!("scrolling"))
            .ends(t!("slow"), t!("fast"))
            .ai(Ai::Change),
        ticks([
            (Windows("touchpad.tap"), t!("tap-to-press")),
            (Windows("touchpad.natural_scroll"), t!("natural-scroll")),
            (Windows("touchpad.gestures"), t!("swipes")),
        ])
        .ai(Ai::Change),
        choice(
            Windows("touchpad.palm"),
            t!("palm"),
            [("normal", t!("palm-normal")), ("strict", t!("palm-strict")), ("off", t!("palm-off"))],
        )
        .ai(Ai::Change),
        choice(
            Windows("touchpad.click"),
            t!("pressing"),
            [
                ("both", t!("press-both")),
                ("fingers", t!("press-fingers")),
                ("areas", t!("press-areas")),
            ],
        )
        .ai(Ai::Change),
    ];
    let stick = [
        heading(t!("pointing-stick")),
        slider(Windows("trackpoint.speed"), t!("stick-speed"))
            .label(t!("speed"))
            .ends(t!("slow"), t!("fast"))
            .ai(Ai::Change),
        ticks([(Windows("trackpoint.middle_scroll"), t!("middle-scroll"))]).ai(Ai::Change),
    ];
    let touchpad = touchpad.map(|row| row.only_with(has_touchpad));
    let stick = stick.map(|row| row.only_with(has_stick));
    pointer.into_iter().chain(touchpad).chain(stick).collect()
}
