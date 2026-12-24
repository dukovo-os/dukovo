// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the taskbar would lie if the person let go of it: its outline at
//! that edge of the screen.

use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::shell::{Panel, PanelKeyboard, ScreenId};
use dukui::{Attributes, Commands, WindowId};

use super::super::{lay, over};
use super::Taskbar;
use crate::taskbar::measure::Measures;

/// The outline.
struct Outline;

/// The person let go of the bar, or took it elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Close;

impl Commands for Close {
    fn id(&self) -> &'static str {
        "taskbar-outline.close"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().standard("app.close")
    }
}

/// Shows the outline of a taskbar of `measures` on `screen`.
pub(super) fn open(screen: ScreenId, measures: Measures, cx: &mut Cx<Taskbar>) -> WindowId {
    let place = lay::along(measures.edge, measures.thick(), 0);
    // It takes no keyboard from what the person is on.
    let panel = Panel { keyboard: PanelKeyboard::None, ..over(screen, "taskbar-outline", place) };
    cx.open_window(Window::new(Outline).panel(panel))
}

impl Component for Outline {
    type Command = Close;

    fn view(&self) -> Element<Close> {
        let drawn = canvas(|painter, cx| {
            let whole = Rect::new(Point::new(0.0, 0.0), cx.size());
            painter.fill(&whole, Color::rgb8(150, 200, 255).with_alpha(0.25));
            let line = StrokeStyle::new(2.0);
            painter.stroke(&whole.inset(1.0), Color::rgb8(4, 10, 20), &line);
            // Light within dark is seen over any picture.
            painter.stroke(&whole.inset(3.0), Color::rgb8(255, 255, 255), &line);
        });
        drawn.into_element().width(Length::Fill).height(Length::Fill).offer(Close)
    }

    fn run(&mut self, Close: Close, cx: &mut Cx<Outline>) {
        cx.close_window();
    }
}
