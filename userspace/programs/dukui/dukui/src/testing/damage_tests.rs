// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window draws again after a layout: only the places that look
//! different, whatever was laid out, so that a typed letter costs a line
//! of its field and not a window. The screen then shows what drawing the
//! whole window would show.

use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::render::Frame;
use crate::render::frames::{REFRESH, Rig};
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Keys, SetsValue, Text, col, list, text, text_field,
};

/// The window's size in points, which are pixels here.
const SIZE: (u32, u32) = (600, 400);

#[derive(Clone, Debug, PartialEq)]
struct Rename(String);

impl Commands for Rename {
    fn id(&self) -> &'static str {
        "sign.rename"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl SetsValue<String> for Rename {
    fn with_value(self, value: String) -> Rename {
        Rename(value)
    }
}

/// A name in a field, what the name is long, and lines that say nothing
/// of it. A name of more than three letters moves the lines down.
struct Sign {
    name: String,
}

impl Component for Sign {
    type Command = Rename;

    fn view(&self) -> Element<Rename> {
        let letters = self.name.chars().count();
        let still = |line: u32| text(Text::data(&format!("Line {line} of the sign")));
        let long = (letters > 3).then(|| text(Text::verbatim("A long name")));
        col![
            text_field(&self.name, Rename).accessible_name(Text::verbatim("Name")),
            text(Text::data(&format!("{letters} letters"))),
            long,
            still(1),
            still(2),
            still(3),
            still(4),
        ]
        .into_element()
    }

    fn run(&mut self, Rename(name): Rename, _cx: &mut Cx<Sign>) {
        self.name = name;
    }
}

/// A window, drawn twice: as the app hands it over, and all of
/// it at each frame.
struct Drawn {
    app: TestApp,
    rig: Rig,
    whole: Rig,
    now: u64,
}

impl Drawn {
    fn new() -> Drawn {
        Drawn::of(TestApp::showing(Sign { name: String::new() }))
    }

    fn of(mut app: TestApp) -> Drawn {
        app.settle();
        app.engine_mut().host.shown_mut().keep_frames();
        // The first frame at a new size is all of the window.
        let (width, height) = SIZE;
        app.resize(width, height);
        app.settle();
        let (rig, whole) = (Rig::sized(width, height), Rig::sized(width, height));
        let mut drawn = Drawn { app, rig, whole, now: 0 };
        drawn.draw();
        drawn
    }

    /// Draws what the app handed over since the last call and answers how
    /// many pixels that took. The two windows look the same after it.
    #[track_caller]
    fn draw(&mut self) -> u64 {
        let before = self.rig.records().len();
        for (_, frame) in self.app.engine_mut().host.shown_mut().kept_frames() {
            let base = frame.base.as_ref().map(|(scene, _)| (scene.clone(), None));
            self.whole.window.frame(Frame { base, ..frame.clone() });
            self.rig.window.frame(frame);
            self.rig.step(self.now);
            self.whole.step(self.now);
            self.now += REFRESH;
        }
        let (shown, wanted) = (self.rig.shown(), self.whole.shown());
        let differs = shown.iter().zip(&wanted).position(|(shown, wanted)| shown != wanted);
        assert_eq!(differs, None, "the first pixel, from the top, that is not as it should be");
        self.rig.records()[before..].iter().map(|record| record.damage).sum()
    }
}

#[test]
fn an_app_s_window_says_that_it_covers_all_under_it() {
    let sign = Drawn::new();
    assert!(sign.rig.covers());
    assert!(sign.rig.shown().iter().all(|pixel| pixel >> 24 == 0xff));
}

#[test]
fn a_window_that_ends_amid_a_pixel_covers_all_of_that_pixel() {
    let mut app = TestApp::showing(Sign { name: String::new() });
    app.settle();
    // 402.5 pixels by 252.5, which the window shows as 403 by 253.
    app.resize(322, 202);
    app.engine_mut().host.shown_mut().keep_frames();
    app.set_scale(1.25);
    let mut frames = app.engine_mut().host.shown_mut().kept_frames();
    let (_, frame) = frames.pop().expect("the frame at the new scale");
    assert_eq!((frame.size, frames.len()), ((403, 253), 0));
    let mut rig = Rig::sized(403, 253);
    rig.window.frame(frame);
    rig.step(0);
    assert!(rig.covers());
    assert!(rig.shown().iter().all(|pixel| pixel >> 24 == 0xff));
}

#[test]
fn a_typed_letter_draws_the_places_that_it_changes() {
    let whole = u64::from(SIZE.0) * u64::from(SIZE.1);
    let mut sign = Drawn::new();
    sign.app.click(Role::TextField, "Name");
    sign.draw();
    for letter in ["A", "d", "a"] {
        sign.app.type_text(letter);
        let drawn = sign.draw();
        assert!(drawn > 0 && drawn < whole / 10, "{letter} drew {drawn} of {whole} pixels");
    }
}

#[test]
fn what_a_new_line_moves_is_drawn_and_nothing_beside_it() {
    let whole = u64::from(SIZE.0) * u64::from(SIZE.1);
    let mut sign = Drawn::new();
    sign.app.click(Role::TextField, "Name");
    sign.app.type_text("Ada");
    sign.draw();
    sign.app.type_text("m");
    let drawn = sign.draw();
    assert!(drawn > 0 && drawn < whole / 2, "{drawn} of {whole} pixels");
}

/// A list of which one row says what the name is.
struct Signs(Sign);

impl Component for Signs {
    type Command = Rename;

    fn view(&self) -> Element<Rename> {
        let rows = |_: &Signs| (0..100).collect::<Keys<u32>>();
        list(rows, |signs: &Signs, row| match row {
            5 => text(Text::data(&signs.0.name)),
            row => text(Text::data(&format!("Row {row}"))),
        })
        .accessible_name(Text::verbatim("Signs"))
        .into_element()
    }

    fn run(&mut self, Rename(name): Rename, _cx: &mut Cx<Signs>) {
        self.0.name = name;
    }
}

#[test]
fn a_row_that_changes_is_drawn_and_not_the_list_around_it() {
    let whole = u64::from(SIZE.0) * u64::from(SIZE.1);
    let mut signs = Drawn::of(TestApp::showing(Signs(Sign { name: "Ada".into() })));
    // The list has taken in the rows beside its view after this one.
    signs.app.run(Rename("Bo".into()));
    signs.draw();
    for name in ["Cy", "Di", "Ed"] {
        signs.app.run(Rename(name.into()));
        let drawn = signs.draw();
        assert!(drawn > 0 && drawn < whole / 20, "{name} drew {drawn} of {whole} pixels");
    }
}
