// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Global shortcuts in a whole test app: a command proposed with its key,
//! the key the window server gives, a press that arrives as the person's,
//! a key that is held, and a key that is refused.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::access::Role;
use crate::element::Element;
use crate::{Attributes, Commands, Component, Cx, Origin, Text, col, text};

#[derive(Clone, Debug, PartialEq)]
enum MicCommand {
    /// Mutes, from anywhere.
    Mute,
    /// Talks while its key is down.
    Talk(bool),
    /// Is proposed, but names no global shortcut.
    Keyless,
}

impl Commands for MicCommand {
    fn id(&self) -> &'static str {
        match self {
            MicCommand::Mute => "mic.mute",
            MicCommand::Talk(_) => "mic.talk",
            MicCommand::Keyless => "mic.keyless",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            MicCommand::Mute => Attributes::new().global_shortcut("Ctrl+Alt+M"),
            MicCommand::Talk(_) => Attributes::new().global_shortcut("Ctrl+Alt+Space"),
            MicCommand::Keyless => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            MicCommand::Mute => "Mute the microphone",
            MicCommand::Talk(_) => "Push to talk",
            MicCommand::Keyless => "Keyless",
        }))
    }
}

#[derive(Default)]
struct Mic {
    mutes: u32,
    talking: bool,
    /// Whether the last command came from the person.
    from_person: bool,
}

impl Component for Mic {
    type Command = MicCommand;

    fn start(&self, cx: &mut Cx<Mic>) {
        cx.global_shortcut(MicCommand::Mute);
        cx.global_shortcut_held(MicCommand::Talk);
    }

    fn view(&self) -> Element<MicCommand> {
        col![
            text(format!("Mutes: {}", self.mutes)).heading(),
            text(format!("Talking: {}", self.talking)).heading(),
            text(format!("Person: {}", self.from_person)).heading(),
        ]
    }

    fn run(&mut self, command: MicCommand, cx: &mut Cx<Mic>) {
        self.from_person = matches!(cx.origin(), Origin::Person);
        match command {
            MicCommand::Mute => self.mutes += 1,
            MicCommand::Talk(down) => self.talking = down,
            MicCommand::Keyless => {}
        }
    }
}

fn app() -> TestApp {
    TestApp::showing(Mic::default())
}

#[test]
fn a_proposed_key_is_given_and_its_press_runs_the_command_as_the_persons() {
    let mut app = app();
    assert_eq!(app.global_shortcut_key("mic.mute").as_deref(), Some("Ctrl+Alt+M"));
    app.press_global("Ctrl+Alt+M");
    app.expect(Role::Heading, "Mutes: 1");
    app.expect(Role::Heading, "Person: true");
    app.press_global("Ctrl+Alt+M");
    app.expect(Role::Heading, "Mutes: 2");
}

#[test]
fn the_window_server_is_given_the_commands_label_to_show_the_person() {
    let mut app = app();
    app.settle();
    let platform = app.engine().host.platform();
    assert_eq!(platform.shortcut_label("mic.mute"), Some("Mute the microphone"));
    assert_eq!(platform.shortcut_label("mic.talk"), Some("Push to talk"));
}

#[test]
fn a_key_that_is_held_sends_the_command_down_and_then_up() {
    let mut app = app();
    app.hold_global("Ctrl+Alt+Space");
    app.expect(Role::Heading, "Talking: true");
    app.let_go_global("Ctrl+Alt+Space");
    app.expect(Role::Heading, "Talking: false");
}

#[test]
fn a_key_that_is_not_held_ignores_its_release() {
    let mut app = app();
    app.hold_global("Ctrl+Alt+M");
    app.let_go_global("Ctrl+Alt+M");
    app.expect(Role::Heading, "Mutes: 1");
}

#[test]
fn a_key_the_window_server_keeps_is_refused_and_the_command_has_none() {
    let mut app = app();
    app.keep_global_key("Ctrl+Alt+M");
    assert_eq!(app.global_shortcut_key("mic.mute"), None);
    let pressed = catch_unwind(AssertUnwindSafe(|| app.press_global("Ctrl+Alt+M")));
    assert!(pressed.is_err(), "a key nobody has cannot be pressed");
    app.expect(Role::Heading, "Mutes: 0");
    assert_eq!(app.global_shortcut_key("mic.talk").as_deref(), Some("Ctrl+Alt+Space"));
}

#[test]
fn the_key_the_person_chose_replaces_the_proposed_one() {
    let mut app = app();
    app.choose_global_key("mic.mute", "Ctrl+Alt+K");
    assert_eq!(app.global_shortcut_key("mic.mute").as_deref(), Some("Ctrl+Alt+K"));
    assert!(catch_unwind(AssertUnwindSafe(|| app.press_global("Ctrl+Alt+M"))).is_err());
    app.press_global("Ctrl+Alt+K");
    app.expect(Role::Heading, "Mutes: 1");
}

#[test]
#[should_panic(expected = "mic.keyless is proposed as a global shortcut, but names none")]
fn a_command_that_names_no_global_shortcut_is_a_bug_of_the_app() {
    struct Keyless;
    impl Component for Keyless {
        type Command = MicCommand;

        fn start(&self, cx: &mut Cx<Keyless>) {
            cx.global_shortcut(MicCommand::Keyless);
        }

        fn view(&self) -> Element<MicCommand> {
            col![text(Text::verbatim("Keyless")).heading()]
        }

        fn run(&mut self, _command: MicCommand, _cx: &mut Cx<Keyless>) {}
    }
    TestApp::showing(Keyless).settle();
}

#[test]
fn a_command_that_cannot_run_is_not_run_by_its_key() {
    struct Muted;
    impl Component for Muted {
        type Command = MicCommand;

        fn start(&self, cx: &mut Cx<Muted>) {
            cx.global_shortcut(MicCommand::Mute);
        }

        fn view(&self) -> Element<MicCommand> {
            col![text(Text::verbatim("Muted")).heading()]
        }

        fn run(&mut self, _command: MicCommand, _cx: &mut Cx<Muted>) {
            panic!("a dimmed command ran");
        }

        fn command_state(&self, _command: &MicCommand) -> crate::CommandState {
            crate::CommandState::unavailable(Text::verbatim("Nothing to mute"))
        }
    }
    let mut app = TestApp::showing(Muted);
    app.press_global("Ctrl+Alt+M");
}

/// A window that reads something before it is ready.
#[derive(Default)]
struct Account {
    ready: bool,
    signs: u32,
    from_person: bool,
    locked: bool,
}

#[derive(Commands)]
enum AccountCommand {
    /// Signs in.
    #[command(not_scriptable)]
    SignIn,
    /// Takes an account.
    Take(String),
    /// What it waits for is there.
    #[command(internal)]
    Read,
}

impl Component for Account {
    type Command = AccountCommand;

    fn view(&self) -> Element<AccountCommand> {
        col![
            text(format!("Signs: {}", self.signs)).heading(),
            text(format!("Person: {}", self.from_person)).heading(),
        ]
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn command_state(&self, _command: &AccountCommand) -> crate::CommandState {
        if self.locked {
            return crate::CommandState::unavailable(Text::verbatim("Locked"));
        }
        crate::CommandState::available()
    }

    fn run(&mut self, command: AccountCommand, cx: &mut Cx<Account>) {
        self.from_person = matches!(cx.origin(), Origin::Person);
        match command {
            AccountCommand::SignIn => self.signs += 1,
            AccountCommand::Take(_) | AccountCommand::Read => {}
        }
    }
}

#[test]
fn a_button_in_settings_runs_its_command_as_the_persons_with_no_proposal() {
    let mut app = TestApp::showing(Account { ready: true, ..Account::default() });
    app.press_in_settings("account.sign-in");
    app.expect(Role::Heading, "Signs: 1");
    app.expect(Role::Heading, "Person: true");
}

#[test]
fn a_command_from_settings_that_cannot_run_is_not_run() {
    let mut app = TestApp::showing(Account { ready: true, locked: true, ..Account::default() });
    app.press_in_settings("account.sign-in");
    app.expect(Role::Heading, "Signs: 0");
}

#[test]
fn a_command_that_no_part_takes_waits_and_runs_no_more_once_that_is_long() {
    let mut app = TestApp::showing(Account::default());
    let press = |app: &mut TestApp, command: &str| {
        catch_unwind(AssertUnwindSafe(|| app.press_in_settings(command))).is_ok()
    };
    for command in ["account.sign-in", "account.read", "account.other", ""] {
        assert!(!press(&mut app, command), "{command}");
    }
    app.expect(Role::Heading, "Signs: 0");
    app.advance(std::time::Duration::from_secs(11));
    app.settle();
    for command in ["account.sign-in", "account.read", "account.other", ""] {
        assert!(!app.engine().host.is_wanted(command), "{command}");
    }
    app.expect(Role::Heading, "Signs: 0");
}

#[test]
#[should_panic(expected = "account.take is a button's on the app's page in Settings")]
fn a_button_whose_command_needs_a_value_is_a_bug_of_the_app() {
    let mut app = TestApp::showing(Account { ready: true, ..Account::default() });
    app.press_in_settings("account.take");
}
