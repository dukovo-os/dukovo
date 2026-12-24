// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far an app played the recording it began with, as it says itself on
//! its standard error (`dukui`'s `app::past`): for `dukovo replay`, and for
//! `dukovo run --watch`, whose next version goes on where the last one
//! stood (design 8.3 and 8.4).

use app_build::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::say::{Say, Tone, printable};

/// The start of a line in which an app says it. JSON follows.
const SAYS: &str = "dukovo-played: ";
/// The longest reason that is shown.
const WHY_MOST: usize = 400;

/// How far an app played its recording.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Played {
    /// It could not be read, or kept.
    Not {
        /// Why.
        error: String,
    },
    /// It was played.
    To {
        /// How many commands were.
        steps: usize,
        /// How many it has.
        of: usize,
        /// Why the next one was not.
        why: Option<String>,
        /// The step from which the app was not as it was when it was
        /// recorded.
        differs: Option<usize>,
    },
}

impl Played {
    /// What `line` of an app's standard error says of it, if it does.
    #[must_use]
    pub fn read(line: &str) -> Option<Played> {
        let mut played = serde_json::from_str(line.strip_prefix(SAYS)?).ok()?;
        if let Played::Not { error: why } | Played::To { why: Some(why), .. } = &mut played {
            *why = printable(why, WHY_MOST);
        }
        Some(played)
    }

    /// What of the app is not as it was, and why. None if all of it is.
    #[must_use]
    pub fn misfit(&self) -> Option<(String, String)> {
        match self {
            Played::Not { error } => Some(("begun anew".into(), error.clone())),
            Played::To { steps, of, why: Some(why), .. } => {
                Some((format!("kept up to step {steps} of {of}"), why.clone()))
            }
            Played::To { differs: Some(step), .. } => Some((
                format!("not as it was from step {step} on"),
                "it may ask the clock or chance by itself, and not `cx`: see `dukovo check`".into(),
            )),
            Played::To { .. } => None,
        }
    }

    /// Says how far the recording was played, which was asked for.
    pub fn say(&self, say: Say) {
        let steps = match self {
            Played::Not { .. } => String::new(),
            Played::To { steps: 1, of: 1, .. } => "1 step".to_owned(),
            Played::To { steps, of, .. } if steps == of => format!("{steps} steps"),
            Played::To { steps, of, .. } => format!("{steps} of {of} steps"),
        };
        let (tone, text) = match (self, self.misfit()) {
            (Played::Not { error }, _) => (Tone::Bad, format!("nothing: {error}")),
            (_, None) => (Tone::Good, steps),
            (Played::To { why: Some(why), .. }, _) => (Tone::Notice, format!("{steps}: {why}")),
            (_, Some((what, why))) => (Tone::Notice, format!("{steps}, {what}: {why}")),
        };
        let fields = self.object();
        let fields: Vec<(&str, Value)> =
            fields.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
        say.news(tone, "played", &text, &fields);
    }

    /// What a program is told of it.
    #[must_use]
    pub fn object(&self) -> serde_json::Map<String, Value> {
        let value = match self {
            Played::Not { error } => json!({ "error": error }),
            Played::To { steps, of, why, differs } => {
                json!({ "steps": steps, "of": of, "why": why, "differs": differs })
            }
        };
        match value {
            Value::Object(object) => object,
            _ => serde_json::Map::new(),
        }
    }
}

/// Why the next version cannot go on where the app stands that wrote `line`
/// as it ended, if it says that.
#[must_use]
pub fn unkept(line: &str) -> Option<String> {
    let said: Value = serde_json::from_str(line.strip_prefix(SAYS)?).ok()?;
    Some(printable(said.get("unkept")?.as_str()?, WHY_MOST))
}

/// Checks that an app which was to begin with a recording, and has ended,
/// did so.
///
/// # Errors
///
/// If it did not. Why was said already, if it said so.
pub fn check(played: Option<&Played>) -> Result<()> {
    match played {
        Some(Played::To { .. }) => Ok(()),
        Some(Played::Not { .. }) => Err(Error::new("the recording was not played")),
        None => Err(Error::new("the app ended and played no recording")
            .hint("An app plays one as `App::launch` of DukUI starts it.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{Form, hold};

    fn read(json: &str) -> Played {
        Played::read(&format!("dukovo-played: {json}")).unwrap()
    }

    fn said(json: &str) -> String {
        hold(|| read(json).say(Say::uncolored(Form::Lines))).1.remove(0)
    }

    #[test]
    fn what_an_app_says_of_its_recording_is_told_from_what_it_writes() {
        assert_eq!(
            read(r#"{"steps":214,"of":230,"why":"no\u001bcommand"}"#),
            Played::To { steps: 214, of: 230, why: Some("no command".into()), differs: None }
        );
        for other in ["played: {}", "dukovo-played: soon", " dukovo-played: {\"error\":\"x\"}"] {
            assert_eq!(Played::read(other), None);
        }
        let ends = r#"dukovo-played: {"unkept":"the disk is full"}"#;
        assert_eq!((Played::read(ends), unkept(ends).as_deref()), (None, Some("the disk is full")));
        assert_eq!(unkept(r#"dukovo-played: {"error":"x"}"#), None);
    }

    #[test]
    fn it_is_said_how_many_steps_were_played_and_why_no_more() {
        assert_eq!(said(r#"{"steps":230,"of":230}"#), "played   230 steps");
        assert_eq!(said(r#"{"steps":1,"of":1}"#), "played   1 step");
        assert_eq!(
            said(r#"{"steps":214,"of":230,"why":"`AddNote` takes one thing more"}"#),
            "played   214 of 230 steps: `AddNote` takes one thing more"
        );
        assert!(
            said(r#"{"steps":230,"of":230,"differs":200}"#)
                .starts_with("played   230 steps, not as it was from step 200 on: it may ask")
        );
        assert_eq!(
            said(r#"{"error":"it is of another app"}"#),
            "played   nothing: it is of another app"
        );
    }

    #[test]
    fn an_app_that_goes_on_is_whole_or_says_what_is_lost() {
        let lost = |json: &str| read(json).misfit().map(|(what, _)| what);
        assert_eq!(lost(r#"{"steps":3,"of":3}"#), None);
        assert_eq!(lost(r#"{"steps":3,"of":9,"why":"x"}"#).unwrap(), "kept up to step 3 of 9");
        assert_eq!(lost(r#"{"error":"x"}"#).unwrap(), "begun anew");
        let differs = lost(r#"{"steps":3,"of":3,"differs":2}"#);
        assert_eq!(differs.unwrap(), "not as it was from step 2 on");
    }
}
