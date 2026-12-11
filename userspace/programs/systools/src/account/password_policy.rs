// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `user policy`: shows the password policy, which anyone may read, and
//! turns it on or off, which is an administrator's (ADR 1116). authd(8)
//! alone changes it.

use std::io;

use accounts::policy::{self, Policy};
use accounts::request::Request;
use serde::Serialize;

use super::{ask, done};
use crate::args::{Arg, Args};
use crate::util::{self, Fail, usage};

/// What the policy says when it is off.
const OFF_WORDS: &str = "a new password gets a warning if it is empty, short or common, and its \
                         person decides";

/// What `user policy --json` writes.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Shown {
    /// The shape of this object: 1.
    format: u8,
    /// Whether the policy is on.
    on: bool,
    /// The fields of a policy that is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    least: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    common: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<bool>,
}

impl Shown {
    fn of(policy: Option<Policy>) -> Shown {
        Shown {
            format: 1,
            on: policy.is_some(),
            least: policy.map(|policy| policy.least),
            common: policy.map(|policy| policy.common),
            name: policy.map(|policy| policy.name),
        }
    }
}

/// The policy in words, as `user policy` says it.
fn words(policy: Option<Policy>) -> String {
    match policy {
        Some(policy) => format!("The password policy is on: {}.", policy.words()),
        None => format!("The password policy is off: {OFF_WORDS}."),
    }
}

/// The policy that is set, `None` when it is off.
fn current() -> Result<Option<Policy>, Fail> {
    match std::fs::read_to_string(policy::POLICY) {
        Ok(text) => {
            let (policy, unread) = Policy::parse(&text);
            for line in unread {
                eprintln!(
                    "user: {}: {line:?} is not read, and its rule is the default",
                    policy::POLICY
                );
            }
            Ok(Some(policy))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(util::failed(&policy::POLICY, err)),
    }
}

/// The least length `text` names, from 8 to 64 characters.
fn least_of(text: &str) -> Result<usize, Fail> {
    text.trim().parse().ok().filter(|least| policy::LEAST.contains(least)).ok_or_else(|| {
        usage(format!(
            "--least is a number of characters from {} to {}, not `{text}`",
            policy::LEAST.start(),
            policy::LEAST.end()
        ))
    })
}

/// What `user policy` was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// Show it.
    Show { json: bool },
    /// Turn it on, as this says.
    On(Policy),
    /// Turn it off.
    Off,
}

/// What `args` ask: `[--json]`, `on [--least N] [--allow-common]
/// [--allow-name]` or `off`.
fn asked(args: &mut Args) -> Result<Asked, Fail> {
    let (mut json, mut word) = (false, None::<String>);
    let mut policy = Policy::default();
    let mut options = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "json" => json = true,
            Arg::Long(l) if l == "least" => {
                policy.least = least_of(&args.text()?)?;
                options = true;
            }
            Arg::Long(l) if l == "allow-common" => {
                policy.common = false;
                options = true;
            }
            Arg::Long(l) if l == "allow-name" => {
                policy.name = false;
                options = true;
            }
            Arg::Operand(operand) if word.is_none() => {
                word = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    match word.as_deref() {
        None if options => {
            Err(usage("--least, --allow-common and --allow-name go with `user policy on`".into()))
        }
        None => Ok(Asked::Show { json }),
        Some("on" | "off") if json => {
            Err(usage("--json goes with `user policy`, which shows it".into()))
        }
        Some("on") => Ok(Asked::On(policy)),
        Some("off") if options => {
            Err(usage("--least, --allow-common and --allow-name go with `user policy on`".into()))
        }
        Some("off") => Ok(Asked::Off),
        Some(other) => {
            Err(usage(format!("user policy shows it, or turns it on or off, not `{other}`")))
        }
    }
}

/// `user policy [--json]`, `user policy on [--least N] [--allow-common]
/// [--allow-name]` and `user policy off`.
pub(super) fn policy(args: &mut Args) -> Result<i32, Fail> {
    match asked(args)? {
        Asked::Show { json } => {
            let policy = current()?;
            if json {
                let text = serde_json::to_string(&Shown::of(policy));
                println!("{}", text.map_err(|e| util::fail(e.to_string()))?);
            } else {
                println!("{}", words(policy));
            }
            Ok(0)
        }
        Asked::On(policy) => change(Some(policy)),
        Asked::Off => change(None),
    }
}

/// Asks authd to turn the policy on as `policy` says, or with `None` off,
/// and says what it answers.
fn change(policy: Option<Policy>) -> Result<i32, Fail> {
    let answer = ask(&Request::PasswordPolicy { policy })?;
    done(answer, |said| println!("The password policy is {said}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Result<Asked, Fail> {
        asked(&mut Args::new("user", words.iter().map(Into::into).collect()))
    }

    #[test]
    fn with_no_word_it_shows_the_policy() {
        assert_eq!(read(&[]).unwrap(), Asked::Show { json: false });
        assert_eq!(read(&["--json"]).unwrap(), Asked::Show { json: true });
    }

    #[test]
    fn on_takes_the_policy_it_is_given() {
        assert_eq!(read(&["on"]).unwrap(), Asked::On(Policy::default()));
        let given = read(&["on", "--least", "8", "--allow-common", "--allow-name"]).unwrap();
        assert_eq!(given, Asked::On(Policy { least: 8, common: false, name: false }));
        assert_eq!(
            read(&["--least=64", "on"]).unwrap(),
            Asked::On(Policy { least: 64, common: true, name: true })
        );
        assert_eq!(read(&["off"]).unwrap(), Asked::Off);
    }

    #[test]
    fn the_least_length_is_from_8_to_64() {
        for wrong in ["7", "65", "0", "-1", "many", ""] {
            let err = read(&["on", "--least", wrong]).unwrap_err();
            assert!(err.usage, "{wrong}");
            assert!(err.message.contains("from 8 to 64"), "{}", err.message);
        }
        assert!(read(&["on", "--least"]).unwrap_err().usage);
        assert!(read(&["on", "--least", "15"]).is_ok());
    }

    #[test]
    fn options_and_words_that_do_not_fit_are_usage_errors() {
        for words in [
            &["--least", "10"][..],
            &["off", "--allow-name"],
            &["on", "--json"],
            &["maybe"],
            &["on", "off"],
            &["--allow-common"],
        ] {
            assert!(read(words).unwrap_err().usage, "{words:?}");
        }
    }

    #[test]
    fn it_says_what_it_is_in_words() {
        assert_eq!(
            words(Some(Policy::default())),
            "The password policy is on: a new password has 15 characters at least, and is \
             refused if it is one of the passwords people use most or holds the account's name."
        );
        assert_eq!(
            words(None),
            "The password policy is off: a new password gets a warning if it is empty, short or \
             common, and its person decides."
        );
    }

    #[test]
    fn json_is_the_fields_of_a_policy_that_is_on() {
        let on = serde_json::to_string(&Shown::of(Some(Policy::default()))).unwrap();
        assert_eq!(on, r#"{"format":1,"on":true,"least":15,"common":true,"name":true}"#);
        let off = serde_json::to_string(&Shown::of(None)).unwrap();
        assert_eq!(off, r#"{"format":1,"on":false}"#);
    }
}
