// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list that the mark of the apps that see the screen opens: what each
//! sees, and Stop. It closes with the last of them.
//!
//! Who shares what is the person's alone to know, so the names stand in this
//! panel, which no app that captures the screen is given, and not on the
//! taskbar, which each of them sees.

use dukui::prelude::*;
use dukui::shell::{self, Panel, ScreenId, ShellCapturing, ShellEvent, ShellRequest, ShellSees};
use dukui::{Attributes, Weight};

use super::lay::{self, Over, ROOM};
use super::{EDGE, over, points};
use crate::desk::Desk;
use crate::look::{Ground, ground};

/// How wide the list is.
const WIDE: f64 = 330.0;

/// What reaches the list.
#[derive(Clone, Debug, PartialEq)]
enum CaptureCommand {
    /// End what the app of this ID sees.
    Stop(String),
    /// The window server told something.
    Told(ShellEvent),
}

impl Commands for CaptureCommand {
    fn id(&self) -> &'static str {
        match self {
            CaptureCommand::Stop(_) => "captures.stop",
            CaptureCommand::Told(_) => "captures.told",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            CaptureCommand::Stop(_) => Some(t!("capture-stop")),
            CaptureCommand::Told(_) => None,
        }
    }
}

/// The list while it is open.
struct Captures {
    apps: Vec<ShellCapturing>,
}

/// Opens the list of `apps`, which see the screen, on `screen`.
pub(super) fn open<T: Component>(
    apps: &[ShellCapturing],
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let place = lay::place(&desk.get(), screen, Over::Area, (points(WIDE), 0), ROOM);
    let panel = Panel { dismiss: true, unshared: true, ..over(screen, "captures", place) };
    let list = Captures { apps: apps.to_vec() };
    cx.open_window(Window::new(list).panel(panel).unique(()));
}

/// What `app` sees, in words. Its name and a window's title are isolated in
/// them, so that a title in another script leaves the rest where it is.
fn says_of(app: &ShellCapturing) -> Text {
    let name = Text::data(&app.name);
    match &app.sees {
        ShellSees::Window(title) if title.is_empty() => t!("capture-untitled", app = name),
        ShellSees::Window(title) => {
            // A mark in the title that ends an isolate would end the message's.
            let title = title.replace(|c| matches!(c, '\u{2066}'..='\u{2069}'), "");
            t!("capture-window", app = name, title = Text::data(&title))
        }
        ShellSees::WholeScreen => t!("capture-whole-screen", app = name),
        ShellSees::Screen(place) => t!("capture-screen", app = name, place = *place),
        ShellSees::Things(count) => t!("capture-things", app = name, count = *count),
    }
}

fn row_of(app: &ShellCapturing) -> Element<CaptureCommand> {
    let says = says_of(app);
    let words = text(says.clone()).style(TextStyle::body().weight(Weight::Semibold)).max_lines(2);
    let stop = button(CaptureCommand::Stop(app.app.clone()))
        .primary()
        .into_element()
        .accessible_name(t!("capture-stop-of", says = says));
    row![words.into_element().width(Length::Fill), stop.width(Length::Fixed(72.0))]
        .spacing(10.0)
        .align(Align::Center)
        .padding(10.0)
        .width(Length::Fill)
}

impl Component for Captures {
    type Command = CaptureCommand;

    fn view(&self) -> Element<CaptureCommand> {
        let rows = self.apps.iter().map(|app| row_of(app).key(app.app.clone()));
        let rows = col(rows.collect::<Vec<_>>()).spacing(0.0).width(Length::Fill);
        let sheet = ground(Ground::Sheet, rows).width(Length::Fill);
        ground(Ground::Frame, dukui::col![sheet].padding(EDGE).width(Length::Fill))
            .width(Length::Fill)
            .window_title(t!("captures-list"))
    }

    fn run(&mut self, command: CaptureCommand, cx: &mut Cx<Captures>) {
        match command {
            CaptureCommand::Stop(app) => cx.ask_shell(ShellRequest::StopCapture(app)),
            CaptureCommand::Told(ShellEvent::Captures(apps)) => {
                if apps.is_empty() {
                    cx.close_window();
                }
                self.apps = apps;
            }
            CaptureCommand::Told(_) => {}
        }
    }

    fn subscriptions(&self) -> Subscriptions<CaptureCommand> {
        subscriptions![shell::events(CaptureCommand::Told)]
    }
}
