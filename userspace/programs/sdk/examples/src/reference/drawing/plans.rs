// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two pictures compared, by the plan of a garden whose pond grew.

use dukui::access::Role;
use dukui::image::Alpha;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{PictureDifference, picture_compare};

use crate::reference::roles;
use crate::shown;

struct Plans {
    before: Image,
    after: Image,
    difference: PictureDifference,
    view: Transform,
    line: f64,
}

#[derive(Commands)]
enum PlansCommand {
    /// Zooms both plans.
    #[command(view)]
    Zoom(Transform),
    /// Moves the line between the two plans.
    #[command(view)]
    Line(f64),
}

/// A lawn with a pond as wide as `pond`.
fn plan(pond: u32) -> Image {
    let (lawn, water) = ([0x8F, 0xB5, 0x74, 0xFF], [0x7F, 0xB2, 0xCC, 0xFF]);
    let pixels = (0..100_u32).flat_map(|row| {
        (0..160_u32).flat_map(move |column| {
            let in_pond = (30..70).contains(&row) && (40..40 + pond).contains(&column);
            if in_pond { water } else { lawn }
        })
    });
    Image::new(160, 100, pixels.collect(), Alpha::Straight).expect("a color for each pixel")
}

impl Default for Plans {
    fn default() -> Plans {
        let (before, after) = (plan(40), plan(80));
        // ANCHOR: PictureDifference
        // Large pictures are compared in a task.
        let difference = PictureDifference::of(&before, &after);
        // ANCHOR_END: PictureDifference
        Plans { before, after, difference, view: Transform::default(), line: 0.5 }
    }
}

impl Component for Plans {
    type Command = PlansCommand;

    fn view(&self) -> Element<PlansCommand> {
        // ANCHOR: picture_compare
        let (before, after) = (&self.before, &self.after);
        let under_a_line = picture_compare(before, after, &self.view, PlansCommand::Zoom)
            .slider(self.line, PlansCommand::Line);
        let what_differs = picture_compare(before, after, &self.view, PlansCommand::Zoom)
            .difference(Some(&self.difference));
        row![under_a_line, what_differs].spacing(Space::Related)
        // ANCHOR_END: picture_compare
    }

    fn run(&mut self, command: PlansCommand, _cx: &mut Cx<Self>) {
        match command {
            PlansCommand::Zoom(view) => self.view = view,
            PlansCommand::Line(line) => self.line = line,
        }
    }
}

#[dukui::preview]
fn picture_compare_picture() -> App {
    shown(Plans::default, 420.0, 160.0)
}

#[test]
fn the_line_between_two_pictures_is_read_as_a_slider() {
    let mut app = TestApp::new(picture_compare_picture());
    let line = "Line between before and after";
    roles::hold(&mut app, &[("picture_compare", Role::Slider, line)]);
    app.expect(Role::Label, "10% differs");
}
