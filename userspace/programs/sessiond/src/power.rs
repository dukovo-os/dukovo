// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shutting down and restarting from the power button of sessiond's
//! screens (section 4.10 of the design, ADR 1129): what is asked first,
//! by who is signed in and the machine's `power-at-sign-in`.
//!
//! From the secure screen of an unlocked session with no other, that
//! session signs out and the machine goes. From a lock screen or the
//! tiles, one locked session is ended forced once the person standing
//! there has seen whose it is. Other people's sessions are ended only
//! with an administrator's password. At the sign-in with nobody signed
//! in, anyone may, unless `power-at-sign-in = "administrators"`, which
//! asks an administrator's password there too, and the locked person's
//! own for one locked session. Sleep, in the same menu, ends nothing and
//! asks nothing.
//!
//! Here too is what the machine is set to do when its lid closes, its power
//! button is pressed, and its battery is almost empty (ADR 1183).

use display::screen_link::Rest;
use session_screens::view::PowerItem;

/// Who may shut down and restart at the sign-in (session.toml(5)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AtSignIn {
    /// Anyone at the screen.
    #[default]
    Anyone,
    /// An administrator, with their password.
    Administrators,
}

/// What closing the lid does (session.toml(5)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LidClose {
    /// The machine sleeps, unless another screen shows.
    #[default]
    Sleep,
    /// The session locks, if its person has it so, and the screens turn off.
    Lock,
    /// Nothing.
    Nothing,
}

impl LidClose {
    /// The one session.toml calls `word`.
    pub fn of(word: &str) -> Option<LidClose> {
        match word {
            "sleep" => Some(LidClose::Sleep),
            "lock" => Some(LidClose::Lock),
            "nothing" => Some(LidClose::Nothing),
            _ => None,
        }
    }
}

/// What the machine's power button does (session.toml(5)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerButton {
    /// The machine shuts down, as it does without sessiond.
    #[default]
    ShutDown,
    /// It sleeps.
    Sleep,
    /// Nothing.
    Nothing,
}

impl PowerButton {
    /// The one session.toml calls `word`.
    pub fn of(word: &str) -> Option<PowerButton> {
        match word {
            "shut-down" => Some(PowerButton::ShutDown),
            "sleep" => Some(PowerButton::Sleep),
            "nothing" => Some(PowerButton::Nothing),
            _ => None,
        }
    }
}

/// What the machine does about its lid, its power button and an almost
/// empty battery (session.toml(5)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// When the lid closes on mains.
    pub lid_close: LidClose,
    /// When it closes on battery.
    pub lid_close_on_battery: LidClose,
    /// When the power button is pressed.
    pub button: PowerButton,
    /// How many percent are almost empty; 0 for none.
    pub critical: u8,
    /// What the machine does then, a minute after it said so.
    pub at_critical: Rest,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy {
            lid_close: LidClose::Sleep,
            lid_close_on_battery: LidClose::Sleep,
            button: PowerButton::ShutDown,
            critical: 3,
            at_critical: Rest::ShutDown,
        }
    }
}

/// A screen session, as the power button sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The account's name.
    pub name: String,
    /// What its tile says: the full name, or the account's.
    pub shown: String,
}

/// What is asked before the machine goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nothing: it goes now, signing out the session at the secure
    /// screen first, if one is.
    Now,
    /// That the person saw whose session ends.
    Seen {
        /// The heading.
        heading: String,
        /// What follows from it.
        words: String,
    },
    /// A password: an administrator's, or the locked person's own.
    Password {
        /// The heading.
        heading: String,
        /// What follows from it.
        words: String,
        /// The name the field starts with.
        name: Option<String>,
        /// Whether it must be an administrator's; otherwise it is
        /// `name`'s own.
        administrator: bool,
    },
}

/// What is asked before `item`, with `open` signed in: `at_secure` is
/// the account whose secure screen shows, unlocked, if one does, and
/// `administrator` whether that account is an administrator's.
pub fn asked(
    item: PowerItem,
    policy: AtSignIn,
    open: &[Open],
    at_secure: Option<&str>,
    administrator: bool,
) -> Asked {
    let verb = match item {
        PowerItem::ShutDown => "shut down",
        PowerItem::Restart => "restart",
    };
    let others: Vec<&Open> =
        open.iter().filter(|open| Some(open.name.as_str()) != at_secure).collect();
    let heading = match &others[..] {
        [] => String::new(),
        [one] => format!("{} is signed in.", one.shown),
        many => format!("{} other people are signed in.", many.len()),
    };
    match (&others[..], at_secure) {
        ([], Some(_)) => Asked::Now,
        ([], None) if policy == AtSignIn::Anyone => Asked::Now,
        ([], None) => Asked::Password {
            heading: format!("An administrator's password is needed to {verb}."),
            words: String::new(),
            name: None,
            administrator: true,
        },
        // One locked session, at its lock screen or the tiles: the
        // person there sees whose it is, as no sheet of its windows may
        // show.
        ([one], None) => {
            let words = "Open programs will close, and work that is not saved may be lost.";
            match policy {
                AtSignIn::Anyone => Asked::Seen { heading, words: words.to_owned() },
                AtSignIn::Administrators => Asked::Password {
                    heading,
                    words: words.to_owned(),
                    name: Some(one.name.clone()),
                    administrator: false,
                },
            }
        }
        (_, at_secure) => Asked::Password {
            heading,
            words: "They may lose work that is not saved.".to_owned(),
            name: at_secure.filter(|_| administrator).map(str::to_owned),
            administrator: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(names: &[&str]) -> Vec<Open> {
        let shown = |name: &str| format!("{}{}", name[..1].to_uppercase(), &name[1..]);
        names.iter().map(|name| Open { name: (*name).into(), shown: shown(name) }).collect()
    }

    #[test]
    fn nobody_signed_in_goes_now_unless_administrators_are_asked() {
        let ask = |policy| asked(PowerItem::ShutDown, policy, &[], None, false);
        assert_eq!(ask(AtSignIn::Anyone), Asked::Now);
        let Asked::Password { heading, administrator: true, name: None, .. } =
            ask(AtSignIn::Administrators)
        else {
            panic!()
        };
        assert_eq!(heading, "An administrator's password is needed to shut down.");
    }

    #[test]
    fn the_only_session_at_its_secure_screen_signs_out_and_goes() {
        let ana = open(&["ana"]);
        let ask = |policy| asked(PowerItem::Restart, policy, &ana, Some("ana"), false);
        assert_eq!(ask(AtSignIn::Anyone), Asked::Now);
        assert_eq!(ask(AtSignIn::Administrators), Asked::Now);
    }

    #[test]
    fn one_locked_session_is_seen_or_its_person_s_password_typed() {
        let ana = open(&["ana"]);
        let Asked::Seen { heading, words } =
            asked(PowerItem::ShutDown, AtSignIn::Anyone, &ana, None, false)
        else {
            panic!()
        };
        assert_eq!(heading, "Ana is signed in.");
        assert!(words.starts_with("Open programs will close"));
        let Asked::Password { name, administrator, .. } =
            asked(PowerItem::ShutDown, AtSignIn::Administrators, &ana, None, false)
        else {
            panic!()
        };
        assert_eq!((name.as_deref(), administrator), (Some("ana"), false));
    }

    #[test]
    fn other_people_signed_in_take_an_administrator_s_password() {
        let three = open(&["ana", "ben", "cy"]);
        let Asked::Password { heading, name, administrator: true, .. } =
            asked(PowerItem::ShutDown, AtSignIn::Anyone, &three, Some("ana"), true)
        else {
            panic!()
        };
        assert_eq!(heading, "2 other people are signed in.");
        // An administrator at their own secure screen types their own.
        assert_eq!(name.as_deref(), Some("ana"));
        let Asked::Password { heading, name: None, .. } =
            asked(PowerItem::ShutDown, AtSignIn::Anyone, &three[..2], Some("ana"), false)
        else {
            panic!()
        };
        assert_eq!(heading, "Ben is signed in.");
        // Two locked sessions at the tiles.
        let Asked::Password { heading, administrator: true, .. } =
            asked(PowerItem::Restart, AtSignIn::Anyone, &three[..2], None, false)
        else {
            panic!()
        };
        assert_eq!(heading, "2 other people are signed in.");
    }
}
