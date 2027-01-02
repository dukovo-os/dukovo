// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `asks` mode: an app that asks for what a person allows while it runs,
//! `org.example.asks`, for the boot test `dukui-permissions`. The test puts
//! this program in a bundle whose manifest names all but `fonts`, which is
//! reserved.
//!
//! Ctrl+1 asks for the screen, Ctrl+2 for control of the mouse and keys,
//! Ctrl+3 for the fonts and Ctrl+5 for Terminal in its window. Ctrl+4 has a
//! timer ask for the screen [`LATER`] after the press, which is no longer the
//! person's doing. It says on the
//! standard output, with PERMISSION as a manifest names it and STATE as
//! [`PermissionState`] does:
//!
//! - `opens a window`;
//! - `asks PERMISSION`, before each question;
//! - `answered PERMISSION STATE`, the answer the app gets;
//! - `stands PERMISSION STATE`, when the system says that it changed.

use std::time::Duration;

use dukui::layout::Length;
use dukui::{
    App, Attributes, Commands, Component, Cx, Element, IntoElement, PermissionKind,
    PermissionRequest, PermissionState, Subscriptions, SystemEvent, Text, after, button, col,
    subscriptions, system,
};

use crate::input::{Say, printing};

/// The app ID, which is the bundle's.
pub const ID: &str = "org.example.asks";

/// What the mode is called on the command line.
pub const MODE: &str = "asks";

/// How long after the press the timer asks: longer than a press counts.
const LATER: Duration = Duration::from_secs(3);

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID).window(|| Asks::saying(printing())).launch().map_err(|error| error.to_string())
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum AsksCommand {
    /// Asks for the screen.
    Screen,
    /// Asks for control of the mouse and keys.
    Control,
    /// Asks for the fonts, for which a Dukovo asks nobody yet.
    Fonts,
    /// Asks for Terminal in its window.
    Terminal,
    /// Has a timer ask for the screen.
    Later,
    /// The timer is up.
    TimeUp,
    /// The answer to the question for this permission.
    Answered(PermissionKind, PermissionState),
    /// Something of the system changed.
    Heard(SystemEvent),
}

impl Commands for AsksCommand {
    fn id(&self) -> &'static str {
        match self {
            AsksCommand::Screen => "asks.screen",
            AsksCommand::Control => "asks.control",
            AsksCommand::Fonts => "asks.fonts",
            AsksCommand::Terminal => "asks.terminal",
            AsksCommand::Later => "asks.later",
            AsksCommand::TimeUp => "asks.time-up",
            AsksCommand::Answered(..) => "asks.answered",
            AsksCommand::Heard(_) => "asks.heard",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            AsksCommand::Screen => Attributes::new().shortcuts(&["Ctrl+1"]),
            AsksCommand::Control => Attributes::new().shortcuts(&["Ctrl+2"]),
            AsksCommand::Fonts => Attributes::new().shortcuts(&["Ctrl+3"]),
            AsksCommand::Terminal => Attributes::new().shortcuts(&["Ctrl+5"]),
            AsksCommand::Later => Attributes::new().shortcuts(&["Ctrl+4"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            AsksCommand::Screen => "Screen",
            AsksCommand::Control => "Control",
            AsksCommand::Fonts => "Fonts",
            AsksCommand::Terminal => "Terminal",
            AsksCommand::Later => "Later",
            _ => return None,
        }))
    }
}

/// The permission `kind` as a manifest names it.
fn named(kind: PermissionKind) -> &'static str {
    match kind {
        PermissionKind::ScreenCapture => "screen.capture",
        PermissionKind::InputControl => "input.control",
        PermissionKind::Fonts => "fonts",
        PermissionKind::Terminal => "terminal",
        _ => "another",
    }
}

/// The app's window.
pub struct Asks {
    say: Say,
    /// Whether the timer runs.
    later: bool,
}

impl Asks {
    fn saying(say: Say) -> Asks {
        say("opens a window");
        Asks { say, later: false }
    }

    fn ask(&self, kind: PermissionKind, cx: &mut Cx<Asks>) {
        (self.say)(&format!("asks {}", named(kind)));
        let request = match kind {
            PermissionKind::InputControl => PermissionRequest::input_control(),
            PermissionKind::Fonts => PermissionRequest::fonts(),
            PermissionKind::Terminal => PermissionRequest::terminal(),
            _ => PermissionRequest::screen_capture(),
        };
        let request = request.reason(Text::verbatim("The test looks at what comes of it."));
        cx.request_permission(request, move |state| AsksCommand::Answered(kind, state));
    }
}

impl Component for Asks {
    type Command = AsksCommand;

    fn view(&self) -> Element<AsksCommand> {
        col![
            button(AsksCommand::Screen),
            button(AsksCommand::Control),
            button(AsksCommand::Fonts),
            button(AsksCommand::Terminal),
            button(AsksCommand::Later),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<AsksCommand> {
        subscriptions![
            system::events(AsksCommand::Heard),
            self.later.then(|| after(LATER, |_| AsksCommand::TimeUp)),
        ]
    }

    fn run(&mut self, command: AsksCommand, cx: &mut Cx<Asks>) {
        match command {
            AsksCommand::Screen => self.ask(PermissionKind::ScreenCapture, cx),
            AsksCommand::Control => self.ask(PermissionKind::InputControl, cx),
            AsksCommand::Fonts => self.ask(PermissionKind::Fonts, cx),
            AsksCommand::Terminal => self.ask(PermissionKind::Terminal, cx),
            AsksCommand::Later => self.later = true,
            AsksCommand::TimeUp => {
                self.later = false;
                self.ask(PermissionKind::ScreenCapture, cx);
            }
            AsksCommand::Answered(kind, state) => {
                (self.say)(&format!("answered {} {state:?}", named(kind)));
            }
            AsksCommand::Heard(SystemEvent::Permission(kind)) => {
                (self.say)(&format!("stands {} {:?}", named(kind), system::permission(kind)));
            }
            AsksCommand::Heard(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::testing::TestApp;

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    fn asks() -> (TestApp, Lines) {
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        let app = TestApp::showing(Asks::saying(say));
        assert_eq!(lines.take(), ["opens a window"]);
        (app, lines)
    }

    #[test]
    fn each_key_asks_for_its_permission_and_the_answer_and_the_change_are_said() {
        let (kept, once) = (PermissionState::Granted, PermissionState::GrantedOnce);
        for (key, kind, name, state) in [
            ("Ctrl+1", PermissionKind::ScreenCapture, "screen.capture", once),
            ("Ctrl+2", PermissionKind::InputControl, "input.control", once),
            ("Ctrl+3", PermissionKind::Fonts, "fonts", kept),
        ] {
            let (mut app, lines) = asks();
            app.when_asked(kind, state);
            app.press(key);
            app.settle();
            let mut said = lines.take();
            assert_eq!(said.remove(0), format!("asks {name}"));
            said.sort();
            assert_eq!(
                said,
                [format!("answered {name} {state:?}"), format!("stands {name} {state:?}")]
            );
        }
    }

    #[test]
    fn the_timer_asks_nobody() {
        let (mut app, lines) = asks();
        app.when_asked(PermissionKind::ScreenCapture, PermissionState::Granted);
        app.press("Ctrl+4");
        app.advance(LATER);
        app.settle();
        assert_eq!(lines.take(), ["asks screen.capture", "answered screen.capture NotAsked"]);
        assert_eq!(app.permissions_asked(), []);
    }
}
