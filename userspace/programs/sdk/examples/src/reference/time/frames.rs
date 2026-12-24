// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A step of each frame, by a globe that turns while a route loads.

use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::time::{Frame, FrameTime};

use crate::shown;

#[derive(Default)]
struct Globe {
    turned: f64,
    started: Option<FrameTime>,
}

#[derive(Commands)]
enum GlobeCommand {
    #[command(internal)]
    Turn(Frame),
}

impl Component for Globe {
    type Command = GlobeCommand;

    fn view(&self) -> Element<GlobeCommand> {
        col![text(t!("globe-degrees", degrees = self.turned.round()))]
            .padding(Space::Margin)
            .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<GlobeCommand> {
        subscriptions![(self.turned < 90.0).then(|| frames(GlobeCommand::Turn))]
    }

    fn run(&mut self, command: GlobeCommand, _cx: &mut Cx<Self>) {
        // ANCHOR: Frame
        // A quarter turn each second, at any refresh rate.
        let GlobeCommand::Turn(frame) = command;
        self.turned += frame.since_last().as_secs_f64() * 90.0;
        // ANCHOR: FrameTime
        let started: FrameTime = *self.started.get_or_insert(frame.shown_at());
        // ANCHOR_END: FrameTime
        if frame.shown_at() - started > Duration::from_secs(1) {
            self.turned = 90.0;
        }
        // ANCHOR_END: Frame
    }
}

#[dukui::preview]
fn frame_picture() -> App {
    shown(Globe::default, 240.0, 120.0)
}

#[test]
fn a_globe_stops_after_a_quarter_turn() {
    let mut app = TestApp::showing(Globe::default());
    app.expect(Role::Label, "0 degrees");
    app.advance(Duration::from_secs(2));
    app.expect(Role::Label, "90 degrees");
}
