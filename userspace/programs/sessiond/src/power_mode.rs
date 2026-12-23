// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The power mode (ADR 1209): `power-mode` on sessiond's socket says the
//! tune(8) profile in use and whether the person may change it; authd(8)
//! sets one.

use supplies::mode::{Mode, Now};

/// Where the profile in use is said.
const STATE: &str = crate::saving::STATE;

/// The profile in use, and whether a person may change it: `allowed` by
/// session.toml, and only while the profile chosen is a mode's, since
/// another is an administrator's choice.
fn now(state: &str, allowed: bool) -> Option<Now> {
    let state: toml::Table = state.parse().ok()?;
    let word = |key| state.get(key).and_then(toml::Value::as_str);
    let chosen = word("chosen")?;
    let profile = word("in_use").unwrap_or(chosen).to_owned();
    let may_change = allowed && Mode::of_profile(chosen).is_some();
    Some(Now { profile, may_change })
}

/// The line that answers `power-mode`, if tune(8) says which profile is
/// in use.
pub fn line(allowed: bool) -> Option<String> {
    let state = std::fs::read_to_string(STATE).ok()?;
    serde_json::to_string(&now(&state, allowed)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_that_is_no_mode_is_not_to_be_changed() {
        let of = |state, allowed| now(state, allowed).map(|now| (now.profile, now.may_change));
        let balanced = Some(("balanced".to_owned(), true));
        assert_eq!(of("chosen = \"balanced\"", true), balanced);
        assert_eq!(of("chosen = \"balanced\"", false).map(|now| now.1), Some(false));
        let low = "chosen = \"balanced\"\nin_use = \"power-saver\"";
        assert_eq!(of(low, true), Some(("power-saver".to_owned(), true)));
        assert_eq!(of("chosen = \"throughput\"", true).map(|now| now.1), Some(false));
        assert_eq!(of("", true), None);
    }
}
