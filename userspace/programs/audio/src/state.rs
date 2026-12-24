// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sound as it is now (ADR 1209): what audiod(8) writes to [`PATH`] at
//! each change of the volume, of the output and of the outputs there are,
//! in place of what was there, for the desktop, which watches the file.
//!
//! It says what audio.toml(5) cannot: which outputs there are, what each is
//! called, and which one plays while the person chose none. The file is
//! gone while audiod does not run.

use serde::{Deserialize, Serialize};

/// The file that has the state.
pub const PATH: &str = "/system/live/audio/state.json";

/// The most outputs listed, far more than a machine has.
pub const OUTPUTS_MOST: usize = 32;

/// The sound as it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The volume, 0 to 100, kept while the sound is muted.
    pub percent: u8,
    /// Whether the sound is muted.
    pub muted: bool,
    /// The outputs, in the order `audio list` has them.
    pub outputs: Vec<Output>,
}

/// An output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// Its name in `/devices/audio`, by which it is chosen.
    pub name: String,
    /// What it is, for people, such as "Speakers" or a headset's model.
    pub label: String,
    /// It is the one that plays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plays: bool,
}

impl State {
    /// The output that plays, if there is one.
    #[must_use]
    pub fn plays(&self) -> Option<&Output> {
        self.outputs.iter().find(|output| output.plays)
    }

    /// The state in `text`, the file's.
    ///
    /// # Errors
    ///
    /// When it is no state, in words.
    pub fn read(text: &str) -> Result<State, String> {
        let mut state: State =
            serde_json::from_str(text).map_err(|error| format!("{PATH}: {error}"))?;
        state.percent = state.percent.min(100);
        state.outputs.truncate(OUTPUTS_MOST);
        Ok(state)
    }

    /// The file's text.
    #[must_use]
    pub fn write(&self) -> String {
        // Names, numbers and flags always have a JSON form.
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_back_as_it_was_written() {
        let output = |name: &str, label: &str, plays| Output {
            name: name.into(),
            label: label.into(),
            plays,
        };
        let state = State {
            percent: 60,
            muted: false,
            outputs: vec![
                output("hda-0", "Speakers", true),
                output("usb-1", "Jabra \"Evolve\"", false),
            ],
        };
        let text = state.write();
        assert_eq!(State::read(&text).unwrap(), state);
        assert_eq!(state.plays().unwrap().name, "hda-0");
        assert!(text.contains(r#"{"name":"hda-0","label":"Speakers","plays":true}"#), "{text}");
        let loud = State::read(r#"{"percent":200,"muted":true,"outputs":[]}"#).unwrap();
        assert_eq!((loud.percent, loud.plays()), (100, None));
        assert!(State::read("").is_err());
    }
}
