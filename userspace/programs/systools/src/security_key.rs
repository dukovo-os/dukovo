// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! security-key(1): the security keys and smart cards that are plugged in,
//! their PINs, and a card's unlocking (ADR 0989). keysd(8) speaks to the
//! devices and decides who may; this asks it, and asks the person for the
//! PIN.
//!
//! - `security-key` and `security-key list` show what is plugged in.
//! - `security-key pin [NAME]` sets or changes a PIN.
//! - `security-key unlock` and `lock` have a card work for this person, or
//!   no longer.
//!
//! A command spends one try of a PIN and no more: after a wrong one it says
//! how many are left and ends, as a card takes three.
//!
//! When something is refused, the words are keysd's, whose log says who
//! asked for what.

use keysd::client::Client;
use keysd::protocol::{CardState, Line, PinState, Request};
use serde::Serialize;
use zeroize::{Zeroize as _, Zeroizing};

use crate::args::{Arg, Args};
use crate::json;
use crate::prompt::{self, Answer};
use crate::util::{self, Fail, fail, usage};

const HELP: &str = "Usage: security-key [list [--json]]
       security-key pin [NAME]
       security-key unlock
       security-key lock

Shows the security keys and smart cards that are plugged in, and sets
their PINs.

  list    what is plugged in, and whether it is ready to use
  pin     sets the PIN of a security key that has none, or changes the PIN
          of a security key or smart card; NAME is needed only if there is
          more than one, and is fido0 or card0 as the list shows it
  unlock  asks for the smart card's PIN, and lets your programs use its
          keys until you take it out, lock it or sign out
  lock    ends that
  --json  prints the list for a script

They work only for the person at this computer, not over SSH.";

const NOTHING: &str = "No security key or smart card is plugged in.";

/// Starts the command.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(arg) = args.next()? else { return list(args, false) };
    let word = match arg {
        Arg::Long(ref long) if long == "help" => {
            println!("{HELP}");
            return Ok(0);
        }
        Arg::Long(ref long) if long == "json" => return list(args, true),
        Arg::Operand(ref word) => word.to_string_lossy().into_owned(),
        other => return Err(args.unknown(&other)),
    };
    match word.as_str() {
        "list" => {
            let json = match args.next()? {
                None => false,
                Some(Arg::Long(long)) if long == "json" => true,
                Some(other) => return Err(args.unknown(&other)),
            };
            list(args, json)
        }
        "pin" => {
            let name = match args.next()? {
                None => None,
                Some(Arg::Operand(name)) => Some(name.to_string_lossy().into_owned()),
                Some(other) => return Err(args.unknown(&other)),
            };
            nothing_more(args)?;
            pin(name.as_deref())
        }
        "unlock" => {
            nothing_more(args)?;
            unlock()
        }
        "lock" => {
            nothing_more(args)?;
            ask(&Request::Lock)?;
            println!("The smart card is locked.");
            Ok(0)
        }
        _ => Err(usage(format!("no such command: {word}\n{HELP}"))),
    }
}

/// Fails if anything is left in `args`.
fn nothing_more(args: &mut Args) -> Result<(), Fail> {
    match args.next()? {
        None => Ok(()),
        Some(other) => Err(args.unknown(&other)),
    }
}

/// Has keysd do `request`, and returns the lines of its answer.
fn ask(request: &Request) -> Result<Vec<Line>, Fail> {
    let mut keysd = Client::connect().map_err(|err| {
        fail(format!(
            "the service for security keys does not answer ({}). Start it with: \
             sudo service keysd start",
            util::strip_os_error(&err)
        ))
    })?;
    keysd.lines(request).map_err(|no| fail(no.words))
}

/// `security-key list`.
fn list(args: &mut Args, json: bool) -> Result<i32, Fail> {
    nothing_more(args)?;
    let devices = ask(&Request::List)?;
    if json {
        json::print(&Listed::of(&devices))?;
        return Ok(0);
    }
    if devices.is_empty() {
        println!("{NOTHING}");
    }
    for line in devices.iter().filter_map(shown) {
        println!("{line}");
    }
    Ok(0)
}

/// What the list says of a device.
fn shown(device: &Line) -> Option<String> {
    Some(match device {
        Line::Fido { name, pin, finger } => {
            let state = match pin {
                PinState::Set if *finger => "PIN and fingerprint set",
                PinState::Set => "PIN set",
                PinState::Unset => "no PIN yet. Set one with: security-key pin",
                PinState::Never => "cannot be used here: it is too old, or does not answer",
                PinState::Blocked => {
                    "blocked after too many wrong PINs. Its maker's program can reset it, which \
                     erases it"
                }
            };
            format!("Security key ({name}): {state}")
        }
        Line::Card { name, state } => match state {
            CardState::Empty => format!("Card reader ({name}): no card in it"),
            CardState::Unknown => format!(
                "Card reader ({name}): its card cannot be used here: it is no PIV card, or does \
                 not answer"
            ),
            CardState::Locked => {
                format!("Smart card ({name}): locked. Unlock it with: security-key unlock")
            }
            CardState::Mine => {
                format!("Smart card ({name}): unlocked for you. Lock it with: security-key lock")
            }
        },
        _ => return None,
    })
}

/// What `list --json` prints.
#[derive(Serialize)]
struct Listed<'a> {
    security_keys: Vec<Key<'a>>,
    card_readers: Vec<Reader<'a>>,
}

#[derive(Serialize)]
struct Key<'a> {
    name: &'a str,
    pin: &'static str,
    fingerprint: bool,
}

#[derive(Serialize)]
struct Reader<'a> {
    name: &'a str,
    card: &'static str,
}

impl Listed<'_> {
    fn of(devices: &[Line]) -> Listed<'_> {
        let mut listed = Listed { security_keys: Vec::new(), card_readers: Vec::new() };
        for device in devices {
            match device {
                Line::Fido { name, pin, finger } => {
                    let pin = match pin {
                        PinState::Set => "set",
                        PinState::Unset => "unset",
                        PinState::Never => "unusable",
                        PinState::Blocked => "blocked",
                    };
                    listed.security_keys.push(Key { name, pin, fingerprint: *finger });
                }
                Line::Card { name, state } => {
                    let card = match state {
                        CardState::Empty => "none",
                        CardState::Unknown => "unusable",
                        CardState::Locked => "locked",
                        CardState::Mine => "unlocked",
                    };
                    listed.card_readers.push(Reader { name, card });
                }
                _ => {}
            }
        }
        listed
    }
}

/// Something whose PIN can be set.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    name: String,
    /// A card, and not a security key.
    is_card: bool,
    /// Whether it has a PIN, which is then asked for.
    has_pin: bool,
}

impl Target {
    /// What `device` is, unless it takes no PIN.
    fn of(device: &Line) -> Option<Target> {
        let (name, is_card, has_pin) = match device {
            Line::Fido { name, pin: PinState::Set | PinState::Blocked, .. } => (name, false, true),
            Line::Fido { name, pin: PinState::Unset, .. } => (name, false, false),
            Line::Card { name, state: CardState::Locked | CardState::Mine } => (name, true, true),
            _ => return None,
        };
        Some(Target { name: name.clone(), is_card, has_pin })
    }

    fn kind(&self) -> &'static str {
        if self.is_card { "smart card" } else { "security key" }
    }

    /// What a PIN of it may be.
    fn shape(&self) -> &'static str {
        if self.is_card { "6 to 8 digits" } else { "4 characters or more" }
    }
}

/// The one of `devices` whose PIN is to be set: the one of `name`, or the
/// only one.
fn target(devices: &[Line], name: Option<&str>) -> Result<Target, Fail> {
    let all: Vec<Target> = devices.iter().filter_map(Target::of).collect();
    if let Some(name) = name {
        return all.into_iter().find(|target| target.name == name).ok_or_else(|| {
            fail(format!("{name} is nothing that takes a PIN. See what does with: security-key"))
        });
    }
    match all.as_slice() {
        [target] => Ok(target.clone()),
        [] if devices.is_empty() => Err(fail(format!("{NOTHING} Plug it in and retry."))),
        [] => {
            Err(fail("nothing that is plugged in takes a PIN. See why with: security-key".into()))
        }
        several => {
            let lines = several
                .iter()
                .map(|one| format!("\n  security-key pin {}   the {}", one.name, one.kind()));
            Err(fail(format!("more than one takes a PIN. Name one:{}", lines.collect::<String>())))
        }
    }
}

/// `security-key pin`.
fn pin(name: Option<&str>) -> Result<i32, Fail> {
    let target = target(&ask(&Request::List)?, name)?;
    let (name, kind) = (target.name.clone(), target.kind());
    let old = if target.has_pin {
        Some(ask_pin(&format!("PIN of the {kind} ({name}) until now: "))?)
    } else {
        eprintln!(
            "Choose a PIN for the {kind} ({name}). If you forget it, the key has to be reset, \
             which erases it."
        );
        None
    };
    let new = ask_pin(&format!("New PIN, {}: ", target.shape()))?;
    if ask_pin("The new PIN again: ")? != new {
        return Err(fail("the two PINs differ; nothing changed".into()));
    }
    let done = if old.is_some() { "changed" } else { "set" };
    ask(&match old {
        Some(old) => Request::ChangePin { name: name.clone(), old, new },
        None => Request::SetPin { name: name.clone(), new },
    })?;
    println!("The PIN of the {kind} ({name}) is {done}.");
    Ok(0)
}

/// A PIN, typed unseen after `question`.
fn ask_pin(question: &str) -> Result<Zeroizing<String>, Fail> {
    let line = match prompt::ask(question, false) {
        Ok(Answer::Line(line)) => line,
        Ok(Answer::Stopped) => return Err(fail("stopped; nothing changed".into())),
        Err(err) => return Err(util::failed(&"the terminal", err)),
    };
    if line.is_empty() {
        return Err(fail("no PIN was typed; nothing changed".into()));
    }
    String::from_utf8(line).map(Zeroizing::new).map_err(|err| {
        err.into_bytes().zeroize();
        fail("the PIN holds characters that cannot be read; nothing changed".into())
    })
}

/// The name of the card to unlock, or what there is to say instead of
/// asking for a PIN that could open nothing.
fn to_unlock(devices: &[Line]) -> Result<String, Fail> {
    let cards = |wanted: CardState| {
        devices.iter().filter_map(move |device| match device {
            Line::Card { name, state } if *state == wanted => Some(name),
            _ => None,
        })
    };
    if let Some(name) = cards(CardState::Locked).next() {
        return Ok(name.clone());
    }
    Err(fail(if let Some(name) = cards(CardState::Mine).next() {
        format!("the smart card ({name}) is unlocked for you already")
    } else if cards(CardState::Unknown).next().is_some() {
        "the card cannot be used here: it is no PIV card, or does not answer. Take it out, put \
         it back and retry"
            .into()
    } else {
        "there is no smart card in this computer. Put your card in and retry".into()
    }))
}

/// `security-key unlock`.
fn unlock() -> Result<i32, Fail> {
    let name = to_unlock(&ask(&Request::List)?)?;
    let pin = ask_pin(&format!("PIN of the smart card ({name}): "))?;
    ask(&Request::Unlock { pin })?;
    println!("The smart card ({name}) is unlocked for you.");
    println!("It locks when you take it out, when you sign out, and with: security-key lock");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fido(name: &str, pin: PinState, finger: bool) -> Line {
        Line::Fido { name: name.into(), pin, finger }
    }

    fn card(name: &str, state: CardState) -> Line {
        Line::Card { name: name.into(), state }
    }

    #[test]
    fn the_list_says_what_to_do_next() {
        let devices = [
            fido("fido0", PinState::Set, false),
            fido("fido1", PinState::Set, true),
            fido("fido2", PinState::Unset, false),
            card("card0", CardState::Locked),
            card("card1", CardState::Empty),
        ];
        let lines: Vec<_> = devices.iter().filter_map(shown).collect();
        assert_eq!(
            lines,
            [
                "Security key (fido0): PIN set",
                "Security key (fido1): PIN and fingerprint set",
                "Security key (fido2): no PIN yet. Set one with: security-key pin",
                "Smart card (card0): locked. Unlock it with: security-key unlock",
                "Card reader (card1): no card in it",
            ]
        );
    }

    #[test]
    fn the_list_for_a_script() {
        let devices = [
            fido("fido0", PinState::Set, true),
            fido("fido1", PinState::Blocked, false),
            fido("fido2", PinState::Never, false),
            fido("fido3", PinState::Unset, false),
            card("card0", CardState::Mine),
            card("card1", CardState::Empty),
            card("card2", CardState::Unknown),
            card("card3", CardState::Locked),
        ];
        let line = json::line(&Listed::of(&devices)).unwrap();
        json::assert_golden(&line, include_str!("../tests/json/security-key.json"));
    }

    #[test]
    fn a_pin_is_set_only_where_it_is_clear_which() {
        let name = |devices: &[Line], named| target(devices, named).map(|target| target.name);
        let refused = |devices: &[Line], named| target(devices, named).unwrap_err().message;
        assert!(refused(&[], None).starts_with(NOTHING));
        let none = [fido("fido0", PinState::Never, false), card("card0", CardState::Empty)];
        assert!(refused(&none, None).starts_with("nothing that is plugged in takes a PIN"));
        assert!(refused(&none, Some("card0")).starts_with("card0 is nothing that takes a PIN"));

        // An empty reader beside the key leaves no question.
        let one = [fido("fido0", PinState::Unset, false), card("card0", CardState::Empty)];
        assert_eq!(name(&one, None).ok().as_deref(), Some("fido0"));
        assert!(!target(&one, None).unwrap().has_pin);

        // A key that is a card as well has two PINs.
        let both = [fido("fido0", PinState::Set, false), card("card0", CardState::Mine)];
        assert_eq!(
            refused(&both, None),
            "more than one takes a PIN. Name one:\n  security-key pin fido0   the security key\n  \
             security-key pin card0   the smart card"
        );
        let named = target(&both, Some("card0")).unwrap();
        assert!(named.is_card && named.has_pin);
    }

    #[test]
    fn no_pin_is_asked_for_that_opens_nothing() {
        let refused = |devices: &[Line]| to_unlock(devices).unwrap_err().message;
        assert!(refused(&[]).starts_with("there is no smart card"));
        assert!(refused(&[card("card0", CardState::Empty)]).starts_with("there is no smart card"));
        assert!(refused(&[card("card0", CardState::Unknown)]).contains("no PIV card"));
        assert!(refused(&[card("card0", CardState::Mine)]).contains("unlocked for you already"));
        let both = [card("card0", CardState::Mine), card("card1", CardState::Locked)];
        assert_eq!(to_unlock(&both).ok().as_deref(), Some("card1"));
    }
}
