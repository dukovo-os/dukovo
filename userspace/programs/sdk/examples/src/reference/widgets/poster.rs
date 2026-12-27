// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture to look at more closely, and pictures that open large, by a
//! museum's posters.

use dukui::access::Role;
use dukui::image::Alpha;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Posters {
    posters: Vec<Image>,
    shown: u32,
    large: bool,
    view: Transform,
}

#[derive(Commands)]
enum ExhibitCommand {
    /// Shows a poster.
    #[command(view)]
    Show(u32),
    /// Shows the poster large.
    #[command(view)]
    Open,
    /// Goes back to the page.
    #[command(view)]
    Close,
    /// Zooms the poster.
    #[command(view)]
    Zoom(Transform),
}

impl Posters {
    fn poster(&self, index: u32) -> Element<ExhibitCommand> {
        let poster = self.posters[index as usize].clone();
        image(ImageSource::held(poster), t!("exhibit-name", number = index + 1)).into_element()
    }

    // ANCHOR: zoomable
    // ANCHOR: Zoomable
    fn large_poster(&self, index: u32) -> Element<ExhibitCommand> {
        zoomable(self.poster(index), &self.view, ExhibitCommand::Zoom)
            .scale_range(1.0..=16.0)
            .into_element()
    }
    // ANCHOR_END: Zoomable
    // ANCHOR_END: zoomable
}

impl Component for Posters {
    type Command = ExhibitCommand;

    fn view(&self) -> Element<ExhibitCommand> {
        // ANCHOR: full_view
        // ANCHOR: FullView
        let count = u32::try_from(self.posters.len()).unwrap_or(u32::MAX);
        let row = pager(self.shown, count, ExhibitCommand::Show, Self::poster)
            .dots(true)
            .opens(ExhibitCommand::Open);
        let page = col![text(t!("exhibit-heading")).heading(), row].padding(Space::Margin);
        let large = self.large.then(|| {
            let posters = pager(self.shown, count, ExhibitCommand::Show, Self::large_poster);
            full_view(posters.dots(true), ExhibitCommand::Close).describe(t!("exhibit-heading"))
        });
        stack![page, large]
        // ANCHOR_END: FullView
        // ANCHOR_END: full_view
    }

    fn run(&mut self, command: ExhibitCommand, _cx: &mut Cx<Self>) {
        match command {
            ExhibitCommand::Show(index) => {
                self.shown = index;
                // Another poster begins as it fits.
                self.view = Transform::default();
            }
            ExhibitCommand::Open => self.large = true,
            ExhibitCommand::Close => {
                self.large = false;
                self.view = Transform::default();
            }
            ExhibitCommand::Zoom(view) => self.view = view,
        }
    }
}

/// A poster of stripes in `color` on paper.
fn printed(color: [u8; 3]) -> Image {
    let pixels = (0..120_u32).flat_map(|row| {
        (0..180_u32).flat_map(move |column| {
            let [red, green, blue] =
                if (row + column) / 20 % 2 == 0 { color } else { [0xF2, 0xEC, 0xDC] };
            [red, green, blue, 0xFF]
        })
    });
    Image::new(180, 120, pixels.collect(), Alpha::Straight).expect("a color for each pixel")
}

fn posters() -> Posters {
    let colors = [[0xC2, 0x4A, 0x3A], [0x2F, 0x6E, 0xA5], [0x3E, 0x7F, 0x52]];
    let posters = colors.map(printed).to_vec();
    Posters { posters, shown: 1, large: false, view: Transform::default() }
}

fn opened() -> Posters {
    let view = Transform { scale: 2.0, ..Transform::default() };
    Posters { large: true, view, ..posters() }
}

#[dukui::preview]
fn full_view_picture() -> App {
    shown(opened, 360.0, 260.0)
}

#[dukui::preview]
fn zoomable_picture() -> App {
    shown(opened, 360.0, 260.0)
}

#[test]
fn a_poster_opens_large_and_is_looked_at_closely() {
    let mut app = TestApp::showing(posters());
    app.click(Role::Image, "Poster 2");
    app.press("Ctrl+=");
    assert_eq!(app.find(Role::Group, "Zoom").value(), "141%");
    app.press("Escape");
    app.expect_none(Role::Group, "Zoom");
}
