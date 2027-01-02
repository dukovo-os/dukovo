// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The power mode (ADR 1209): `power-mode` on sessiond's socket says the
//! tune(8) profile in use and whether the person may change it; authd(8)
//! sets one. Who set it last is kept in memory, for the person who did and
//! until another mode is chosen: Settings shows it, to be put back.

use supplies::mode::{Asker, Changed, Mode, Now};

/// Where the profile in use is said.
const STATE: &str = crate::saving::STATE;

/// A change of the mode that a person, or an AI client of theirs, asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted {
    /// The name of their account: no one else is told.
    account: String,
    changed: Changed,
}

impl Noted {
    /// The change to `to` that `account` asks for at `at`, in seconds since
    /// 1970, after the change `last`. None if it is that mode already, or was
    /// no mode before, since nothing could be put back.
    pub fn begun(
        account: &str,
        to: Mode,
        client: Option<Asker>,
        at: u64,
        last: Option<&Noted>,
    ) -> Option<Noted> {
        let from = chosen(&std::fs::read_to_string(STATE).ok()?)?;
        Noted::between(account, (from, to), client, at, last)
    }

    /// The change from `now` to `to`. One that an AI client makes in steps is
    /// from the mode before the first: the others were never the person's.
    fn between(
        account: &str,
        (now, to): (Mode, Mode),
        client: Option<Asker>,
        at: u64,
        last: Option<&Noted>,
    ) -> Option<Noted> {
        let step = last.filter(|last| {
            let its = &last.changed;
            client.is_some() && its.client == client && its.to == now && last.account == account
        });
        let from = step.map_or(now, |first| first.changed.from);
        let changed = Changed { at, from, to, client };
        (now != to && from != to).then(|| Noted { account: account.to_owned(), changed })
    }
}

/// The mode that was chosen, if a mode was: one in use for as long as the
/// battery is low is not it.
fn chosen(state: &str) -> Option<Mode> {
    let state: toml::Table = state.parse().ok()?;
    Mode::of_profile(state.get("chosen")?.as_str()?)
}

/// The profile in use, and whether a person may change it: `allowed` by
/// session.toml, and only while the profile chosen is a mode's, since
/// another is an administrator's choice. With the change `noted`, if
/// `account` made it and it still holds.
fn now(state: &str, allowed: bool, account: Option<&str>, noted: Option<&Noted>) -> Option<Now> {
    let mode = chosen(state);
    let state: toml::Table = state.parse().ok()?;
    let word = |key| state.get(key).and_then(toml::Value::as_str);
    let profile = word("in_use").or(word("chosen"))?.to_owned();
    word("chosen")?;
    let changed = noted.filter(|its| mode == Some(its.changed.to) && account == Some(&its.account));
    let changed = changed.map(|its| its.changed.clone());
    Some(Now { profile, may_change: allowed && mode.is_some(), changed })
}

/// The line that answers `power-mode` to `account`, if tune(8) says which
/// profile is in use.
pub fn line(allowed: bool, account: Option<&str>, noted: Option<&Noted>) -> Option<String> {
    let state = std::fs::read_to_string(STATE).ok()?;
    serde_json::to_string(&now(&state, allowed, account, noted)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_that_is_no_mode_is_not_to_be_changed() {
        let of = |state, allowed| {
            now(state, allowed, None, None).map(|now| (now.profile, now.may_change))
        };
        let balanced = Some(("balanced".to_owned(), true));
        assert_eq!(of("chosen = \"balanced\"", true), balanced);
        assert_eq!(of("chosen = \"balanced\"", false).map(|now| now.1), Some(false));
        let low = "chosen = \"balanced\"\nin_use = \"power-saver\"";
        assert_eq!(of(low, true), Some(("power-saver".to_owned(), true)));
        assert_eq!(of("chosen = \"throughput\"", true).map(|now| now.1), Some(false));
        assert_eq!(of("", true), None);
    }

    #[test]
    fn who_changed_the_mode_is_told_to_that_person_while_the_change_holds() {
        let client = Asker::new("0f", "Helper");
        let modes = (Mode::Balanced, Mode::Saver);
        let noted = Noted::between("ann", modes, Some(client.clone()), 7, None).unwrap();
        let told = |state, account| now(state, true, Some(account), Some(&noted)).unwrap().changed;
        let saver = "chosen = \"power-saver\"";
        let changed =
            Changed { at: 7, from: Mode::Balanced, to: Mode::Saver, client: Some(client) };
        assert_eq!(told(saver, "ann"), Some(changed));
        assert_eq!(told(saver, "bob"), None);
        assert_eq!(told("chosen = \"performance\"", "ann"), None);
        // A low battery saves for a while, which no one chose.
        let low = "chosen = \"balanced\"\nin_use = \"power-saver\"";
        assert_eq!(told(low, "ann"), None);
        assert_eq!(chosen(low), Some(Mode::Balanced));
        assert_eq!(Noted::between("ann", (Mode::Full, Mode::Full), None, 7, None), None);
    }

    #[test]
    fn what_a_client_changed_in_steps_goes_back_to_the_person_s_own_mode() {
        let helper = || Some(Asker::new("0f", "Helper"));
        let step =
            |modes, client, last: &Noted| Noted::between("ann", modes, client, 8, Some(last));
        let from = |noted: Option<Noted>| noted.map(|noted| noted.changed.from);
        let first = Noted::between("ann", (Mode::Balanced, Mode::Saver), helper(), 7, None);
        let first = first.unwrap();
        let second = (Mode::Saver, Mode::Full);
        assert_eq!(from(step(second, helper(), &first)), Some(Mode::Balanced));
        // Back where the person had it, nothing is left to be put back.
        assert_eq!(step((Mode::Saver, Mode::Balanced), helper(), &first), None);
        assert_eq!(step((Mode::Saver, Mode::Saver), helper(), &first), None);
        // Another client's, and the person's own, is from what it found.
        for other in [Some(Asker::new("1e", "Helper")), None] {
            assert_eq!(from(step(second, other, &first)), Some(Mode::Saver));
        }
        // Somebody else chose another mode since.
        assert_eq!(from(step((Mode::Full, Mode::Saver), helper(), &first)), Some(Mode::Full));
    }
}
