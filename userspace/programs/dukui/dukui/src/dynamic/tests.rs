// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{Command, DecodeError, EncodeError, SendError};
use crate::testing::{Role, TestApp};
use crate::{CommandArg, CommandState, Commands, Component, Cx, Element, Origin, Text, col, text};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
struct LampId(u64);

#[derive(Commands)]
#[commands(prefix = "lamp", component = Lamps)]
enum LampCommand {
    /// Lights every lamp.
    LightAll,
    /// Lights a lamp, or puts it out.
    SetLit {
        /// The lamp.
        lamp: LampId,
        /// Whether it is lit.
        #[value]
        lit: bool,
    },
    /// Sets how bright the lamps are.
    #[command(range = 0.0..=1.0)]
    SetLevel(f64),
    /// Puts the lamps back as they came.
    #[command(not_scriptable)]
    Reset,
    #[command(internal)]
    Loaded(Vec<u8>),
}

#[derive(Default)]
struct Lamps {
    lit: Vec<u64>,
    level: f64,
}

impl Component for Lamps {
    type Command = LampCommand;

    fn view(&self) -> Element<LampCommand> {
        col![text(format!("{:?} at {}", self.lit, self.level))]
    }

    fn command_state(&self, command: &LampCommand) -> CommandState {
        match command {
            LampCommand::SetLit { lamp: LampId(13), .. } => {
                CommandState::unavailable(Text::verbatim("The lamp is broken"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: LampCommand, _cx: &mut Cx<Self>) {
        match command {
            LampCommand::LightAll => self.lit = vec![1, 2, 3],
            LampCommand::SetLit { lamp, lit } => {
                self.lit.retain(|other| *other != lamp.0);
                if lit {
                    self.lit.push(lamp.0);
                }
            }
            LampCommand::SetLevel(level) => self.level = level,
            LampCommand::Reset => (self.lit, self.level) = (Vec::new(), 0.5),
            LampCommand::Loaded(_) => {}
        }
    }
}

const LIGHT_7: &[u8] = b"\xa2\x63lit\xf5\x64lamp\x07";

#[test]
fn a_command_is_its_id_and_its_arguments_and_reads_back() {
    let light = LampCommand::SetLit { lamp: LampId(7), lit: true };
    let sent = Command::of(&light).unwrap();
    assert_eq!((sent.id(), sent.args()), ("lamp.set-lit", LIGHT_7));
    assert_eq!(sent, Command::new("lamp.set-lit", LIGHT_7));
    assert_ne!(sent, Command::of(&LampCommand::SetLit { lamp: LampId(8), lit: true }).unwrap());
    assert_eq!(sent.read::<LampCommand>(), Some(Ok(light)));
    let all = Command::of(&LampCommand::LightAll).unwrap();
    assert_eq!(all.args(), b"\xa0");
    assert_eq!(all.read::<LampCommand>(), Some(Ok(LampCommand::LightAll)));
}

#[test]
fn equal_commands_are_equal_bytes_whatever_a_client_writes() {
    let of = |id: &str, json: &str| {
        let mut from = serde_json::Deserializer::from_str(json);
        Command::from_args::<LampCommand, _>(id, &mut from)
    };
    let level = Command::of(&LampCommand::SetLevel(1.0)).unwrap();
    for json in [r#"{"value": 1}"#, r#"{"value": 1.0}"#, r#"{"value": 1e0}"#] {
        assert_eq!(of("lamp.set-level", json).unwrap().unwrap(), level);
    }
    let light = Command::new("lamp.set-lit", LIGHT_7);
    for json in [r#"{"lamp": "7", "lit": true}"#, r#"{"lit": true, "lamp": 7}"#] {
        assert_eq!(of("lamp.set-lit", json).unwrap().unwrap(), light);
    }
    assert!(of("lamp.set-lit", r#"{"lit": true}"#).unwrap().is_err());
    assert!(of("lamp.set-level", r#"{"value": "NaN"}"#).unwrap().is_err());
    assert!(of("lamp.loaded", r#"{"value": []}"#).is_none());
}

#[test]
fn an_internal_command_and_nan_do_not_leave_the_app() {
    let why = "`lamp.loaded` is internal, so it has no form outside the app";
    let loaded = Command::of(&LampCommand::Loaded(vec![1]));
    assert_eq!(loaded, Err(EncodeError::Other(why.to_owned())));
    assert_eq!(Command::of(&LampCommand::SetLevel(f64::NAN)), Err(EncodeError::NotANumber));
    assert!(!LampCommand::SetLevel(f64::NAN).in_range());
    assert_eq!(Command::new("lamp.loaded", LIGHT_7).read::<LampCommand>(), None);
    assert_eq!(Command::new("lamp.other", LIGHT_7).read::<LampCommand>(), None);
    assert_eq!(
        Command::new("lamp.light-all", *b"").read::<LampCommand>(),
        Some(Err(DecodeError::CutShort))
    );
}

#[test]
fn a_command_prints_its_arguments_for_a_developer() {
    let light = Command::new("lamp.set-lit", LIGHT_7);
    assert_eq!(format!("{light:?}"), r#"lamp.set-lit {"lit": true, "lamp": 7}"#);
    let level = Command::of(&LampCommand::SetLevel(0.5)).unwrap();
    assert_eq!(format!("{level:?}"), r#"lamp.set-level {"value": 0.5}"#);
    let list = Command::new("a.b", *b"\x83\x80\xf6\x20");
    assert_eq!(format!("{list:?}"), "a.b [[], null, -1]");
    let short = Command::new("a.b", *b"\x82\x01");
    assert_eq!(format!("{short:?}"), "a.b [1,  (the value is cut short)");
}

#[test]
fn an_app_runs_a_command_given_by_its_id_as_command_state_allows() {
    let mut app = TestApp::showing(Lamps::default());
    let light = Command::new("lamp.set-lit", LIGHT_7);
    assert_eq!(app.dynamic_state(&light), Ok(CommandState::available()));
    assert_eq!(app.send_dynamic(&light, Origin::client("Terminal")), Ok(()));
    app.expect(Role::Label, "[7] at 0");
    let broken = Command::of(&LampCommand::SetLit { lamp: LampId(13), lit: true }).unwrap();
    assert!(!app.dynamic_state(&broken).unwrap().is_available());
    let refused = Err(SendError::Refused("The lamp is broken".to_owned()));
    assert_eq!(app.send_dynamic(&broken, Origin::Person), refused);
    let past = Command::of(&LampCommand::SetLevel(1.5)).unwrap();
    assert!(matches!(app.send_dynamic(&past, Origin::Person), Err(SendError::Refused(_))));
    app.expect(Role::Label, "[7] at 0");
}

#[test]
fn a_command_no_part_of_the_app_has_is_not_sent() {
    let mut app = TestApp::showing(Lamps::default());
    for id in ["lamp.loaded", "lamp.nothing", "note.new", ""] {
        let sent = app.send_dynamic(&Command::new(id, *b"\xa0"), Origin::Person);
        assert_eq!(sent, Err(SendError::NoSuchCommand), "{id}");
    }
    let cut = Command::new("lamp.set-lit", &LIGHT_7[..5]);
    let why = SendError::Arguments(DecodeError::CutShort);
    assert_eq!(app.send_dynamic(&cut, Origin::Person), Err(why));
    let long = vec![0; (16 << 20) + 1];
    assert_eq!(Command::new("note.new", &*long).read::<LampCommand>(), None);
    let too_long = Some(Err(DecodeError::TooLong));
    assert_eq!(Command::new("lamp.set-lit", long).read::<LampCommand>(), too_long);
}

#[test]
fn a_client_is_told_that_a_command_is_not_for_it() {
    let mut app = TestApp::showing(Lamps::default());
    let reset = Command::of(&LampCommand::Reset).unwrap();
    let sent = app.send_dynamic(&reset, Origin::client("Terminal"));
    assert!(matches!(sent, Err(SendError::Refused(why)) if !why.is_empty()));
    app.expect(Role::Label, "[] at 0");
    assert_eq!(app.send_dynamic(&reset, Origin::Person), Ok(()));
    app.expect(Role::Label, "[] at 0.5");
}
