// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check an app's own network code makes before it sends.

use dukui::access::Role;
use dukui::outbound::{OutboundError, outbound};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Weather {
    status: Option<Text>,
}

#[derive(Commands)]
enum WeatherCommand {
    /// Fetches the forecast.
    #[command(uses("network.outbound"))]
    Fetch,
    /// Shows whether the forecast was fetched.
    #[command(internal)]
    Fetched(Result<(), OutboundError>),
}

impl Component for Weather {
    type Command = WeatherCommand;

    fn view(&self) -> Element<WeatherCommand> {
        col![button(WeatherCommand::Fetch), self.status.clone().map(text)]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    // ANCHOR: outbound
    // ANCHOR: OutboundError
    fn run(&mut self, command: WeatherCommand, cx: &mut Cx<Self>) {
        match command {
            WeatherCommand::Fetch => {
                let Ok(server) = Url::parse("https://forecast.example.org/today") else { return };
                cx.spawn(async move { outbound(&server).await }, WeatherCommand::Fetched);
            }
            // The app sends its request only after `outbound` said yes.
            WeatherCommand::Fetched(Ok(())) => self.status = Some(t!("weather-sent")),
            WeatherCommand::Fetched(Err(error)) => self.status = Some(error.reason()),
        }
    }
    // ANCHOR_END: OutboundError
    // ANCHOR_END: outbound
}

#[dukui::preview]
fn outbound_picture() -> App {
    shown(Weather::default, 320.0, 120.0)
}

#[test]
fn a_person_s_fetch_may_send() {
    let mut app = TestApp::showing(Weather::default());
    app.click(Role::Button, "Fetch forecast");
    app.settle();
    app.expect(Role::Label, "The request may be sent");
}
