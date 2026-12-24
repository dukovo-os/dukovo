// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window whose every pixel changes at a press of Space: a canvas filled
//! with one gradient, then with another. What a whole frame costs to draw
//! is read from it (`rows/redraw.rs`).

use dukui::CanvasCx;
use dukui::layout::{Point, Rect};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Gradient;

/// The window's size, as the counter's.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The key that changes every pixel.
pub const FLIP_KEYS: &str = "Space";

/// The picture's name while it shows the first gradient.
pub const COOL: &str = "Cool gradient";

/// Its name while it shows the second.
pub const WARM: &str = "Warm gradient";

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id).window(|| Window::new(Redraw::default()).size(SIZE.0, SIZE.1))
}

/// Which gradient shows.
#[derive(Debug, Default)]
pub struct Redraw {
    warm: bool,
}

/// What a person can do to the picture.
#[derive(Commands)]
pub enum RedrawCommand {
    /// Changes every pixel.
    #[command(shortcut = "Space")]
    Flip,
}

/// Fills the canvas from corner to corner. The two gradients differ in every
/// channel at every place.
fn paint(painter: &mut Painter<'_>, canvas: &CanvasCx<'_, '_>, warm: bool) {
    let size = canvas.size();
    let [from, to] = if warm {
        [Color::rgb8(240, 160, 40), Color::rgb8(220, 60, 140)]
    } else {
        [Color::rgb8(20, 40, 90), Color::rgb8(40, 120, 110)]
    };
    let gradient = Gradient::linear(
        Point::new(0.0, 0.0),
        Point::new(size.width, size.height),
        [(0.0, from), (1.0, to)],
    );
    painter.fill(&Rect::new(Point::new(0.0, 0.0), size), gradient);
}

impl Component for Redraw {
    type Command = RedrawCommand;

    fn view(&self) -> Element<RedrawCommand> {
        let warm = self.warm;
        let name = if warm { t!("redraw-warm") } else { t!("redraw-cool") };
        col![
            canvas(move |painter, canvas| paint(painter, canvas, warm))
                .describe(name)
                .width(Length::Fill)
                .height(Length::Fill)
        ]
    }

    fn run(&mut self, command: RedrawCommand, _cx: &mut Cx<Self>) {
        match command {
            RedrawCommand::Flip => self.warm = !self.warm,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    #[test]
    fn space_changes_the_picture_and_changes_it_back() {
        let mut app = TestApp::new(app("org.dukovo.speed.redraw"));
        app.expect(Role::Image, COOL);
        app.press(FLIP_KEYS);
        app.expect(Role::Image, WARM);
        app.press(FLIP_KEYS);
        app.expect(Role::Image, COOL);
    }
}
