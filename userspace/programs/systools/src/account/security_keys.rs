// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `user key add --security-key` and `--card`, `user key list`, and `user key
//! remove` by a number: the security keys and smart cards that stand in for
//! an account's password at the computer itself (ADR 0990). authd(8) keeps
//! them and checks what they prove; the SSH keys beside them are in
//! [`keys`](super::keys).

use std::fmt::Write as _;

use accounts::User;
use accounts::request::{Answer, Request};
use accounts::security_keys::{
    KeyKind, KeyUse, KeysShown, LABEL_MAX, label_ok, words as key_proof,
};
use keysd::client::Client;
use keysd::protocol::{Line, Request as Asked};
use serde::Serialize;

use super::{Input, ask, done, read};
use crate::sshkeys;
use crate::util::{self, Fail, fail, usage};

/// The slots of a card whose keys sign in, the one that is for it first.
const SLOTS: [&str; 2] = ["9a", "9c"];

/// What `user key add` was told of a security key or card.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Adding {
    pub(super) kind: Option<KeyKind>,
    label: Option<String>,
    uses: Option<Vec<KeyUse>>,
}

impl Adding {
    /// Takes the option `--name`, whose value `value` gives, if it is one of
    /// these.
    pub(super) fn take(
        &mut self,
        name: &str,
        value: impl FnOnce() -> Result<String, Fail>,
    ) -> Result<bool, Fail> {
        let kind = match name {
            "security-key" | "card" => KeyKind::of(name),
            "label" => {
                let label = value()?;
                if !label_ok(&label) {
                    return Err(usage(format!(
                        "a label is one line of 1 to {LABEL_MAX} characters"
                    )));
                }
                self.label = Some(label);
                return Ok(true);
            }
            "for" => {
                let words = value()?;
                let uses = KeyUse::list(&words).ok_or_else(|| {
                    usage(format!("`{words}` is not what a key is for: sign-in, elevate or both, with a comma between"))
                })?;
                self.uses = Some(uses);
                return Ok(true);
            }
            _ => return Ok(false),
        };
        if self.kind.is_some() && self.kind != kind {
            return Err(usage("--security-key or --card, not both".into()));
        }
        self.kind = kind;
        Ok(true)
    }

    /// Whether an option was given that an SSH key has no use for.
    pub(super) fn is_for_a_key(&self) -> bool {
        self.label.is_some() || self.uses.is_some()
    }
}

/// The public half of the key that the card in the reader signs in with.
fn card_key() -> Result<Vec<u8>, Fail> {
    let said = |no: keysd::protocol::No| fail(no.words);
    let mut keysd = Client::connect().map_err(|err| {
        fail(format!("smart cards are not ready: {}. Try again", util::strip_os_error(&err)))
    })?;
    chosen(keysd.lines(&Asked::CardKeys).map_err(said)?).map_err(fail)
}

/// The key to sign in with among `lines`, those of every card that is in.
fn chosen(lines: Vec<Line>) -> Result<Vec<u8>, String> {
    let keys: Vec<(String, String, Vec<u8>)> = lines
        .into_iter()
        .filter_map(|line| match line {
            Line::Key { reader, slot, public, .. } => Some((reader, slot, public)),
            _ => None,
        })
        .collect();
    if keys.iter().any(|(reader, ..)| *reader != keys[0].0) {
        return Err("more than one card is in: take out all but the one to add".into());
    }
    let of = |slot: &str| keys.iter().find(|(_, its, _)| its == slot);
    let key = SLOTS.into_iter().find_map(of).map(|(.., public)| public.clone());
    key.ok_or_else(|| {
        "no card with a key to sign in with is in the reader: put it in and try again. Its key and \
         certificate are made with its maker's tool"
            .into()
    })
}

/// `user key add --security-key` and `--card`, for `user`.
pub(super) fn add(user: &User, kind: KeyKind, adding: Adding, json: bool) -> Result<i32, Fail> {
    let (label, prompt, next) = match kind {
        KeyKind::SecurityKey => ("Security key", key_proof::PIN, key_proof::TOUCH),
        KeyKind::Card => ("Card", "PIN of the card: ", "Leave the card in the reader."),
    };
    let label = adding.label.unwrap_or_else(|| label.into());
    let uses = adding.uses.unwrap_or_else(|| KeyUse::ALL.to_vec());
    let card_key = if kind == KeyKind::Card { card_key()? } else { Vec::new() };
    let mut input = Input::new();
    let password = if util::own_user() == 0 {
        Vec::new()
    } else {
        input.password(&format!("Password of {}: ", user.name))?
    };
    let pin = input.password(prompt)?;
    eprintln!("{next}");
    let mut request = Request::SecurityKeyAdd {
        name: user.name.clone(),
        password,
        kind,
        label: label.clone(),
        uses: uses.clone(),
        pin,
        card_key,
    };
    let answer = ask(&request);
    request.wipe();
    done(answer?, |number| {
        if json {
            println!("{{\"format\":1,\"number\":{number}}}");
        } else {
            println!("{}", added_words(&user.name, number, &label, &uses));
        }
    })
}

/// What `user key add` says of a key that was added.
fn added_words(name: &str, number: &str, label: &str, uses: &[KeyUse]) -> String {
    let uses = match uses {
        [KeyUse::SignIn] => "sign in and unlock the screen",
        [KeyUse::Elevate] => "elevate",
        _ => "sign in, unlock the screen and elevate",
    };
    format!(
        "Added \u{201c}{label}\u{201d} as key {number} of {name}: with it they can {uses}.\n\
         Their password goes on working. Add a second key too, in case this one is lost."
    )
}

/// `user key remove` by a key's number.
pub(super) fn remove(name: &str, number: u32) -> Result<i32, Fail> {
    done(ask(&Request::SecurityKeyRemove { name: name.into(), number })?, |label| {
        println!("Removed \u{201c}{label}\u{201d}, key {number}, from {name}'s keys.");
    })
}

/// Every key of an account.
#[derive(Serialize)]
struct Keys {
    format: u32,
    /// The SSH keys; null where they are not read.
    ssh: Option<Vec<read::Key>>,
    /// The security keys and cards; null where authd does not say.
    security_keys: Option<Vec<Shown>>,
}

/// A security key or card as `user key list --json` and `user show --json`
/// give it.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Shown {
    number: u32,
    kind: &'static str,
    label: String,
    #[serde(rename = "for")]
    uses: Vec<&'static str>,
    added_ms: i64,
    used_ms: Option<i64>,
}

impl Shown {
    /// The key on a line for a person to read, with each time as `day` gives
    /// it.
    pub(super) fn line(&self, day: impl Fn(i64) -> String) -> String {
        let used = self.used_ms.map_or("never used".into(), |ms| format!("last used {}", day(ms)));
        let kind = if self.kind == KeyKind::Card.word() { "card" } else { "security key" };
        let (number, label, uses) = (self.number, &self.label, self.uses.join(" and "));
        let added = day(self.added_ms);
        format!("{number}  {label} ({kind}), for {uses}; added {added}, {used}")
    }
}

pub(super) fn shown(keys: KeysShown) -> Vec<Shown> {
    let keys = keys.keys.into_iter().map(|key| Shown {
        number: key.number,
        kind: key.kind.word(),
        label: key.label,
        uses: key.uses.iter().map(|one| one.word()).collect(),
        added_ms: key.added.saturating_mul(1000),
        used_ms: key.used.map(|used| used.saturating_mul(1000)),
    });
    keys.collect()
}

/// The security keys and cards of the account `name`, as authd tells them to
/// root and to the account itself. None, and why on standard error, where it
/// does not.
pub(super) fn given(name: &str) -> Option<Vec<Shown>> {
    let answer = match ask(&Request::SecurityKeys { name: name.into() }) {
        Ok(Answer::Done(words)) => {
            KeysShown::from_words(&words).ok_or_else(|| "authd's answer does not read".to_string())
        }
        Ok(Answer::Refused(why)) => Err(why),
        Err(fail) => Err(fail.message),
    };
    answer
        .map(shown)
        .map_err(|why| eprintln!("user: the security keys of {name} are not given: {why}"))
        .ok()
}

/// `user key list`.
pub(super) fn list(user: &User, json: bool) -> Result<i32, Fail> {
    let ssh = sshkeys::read_authorized(user);
    let ssh = ssh.map(|text| read::keys_of(text.as_deref().unwrap_or_default()));
    let ssh =
        ssh.map_err(|why| eprintln!("user: the SSH keys of {} are not read: {why}", user.name));
    let security_keys = given(&user.name);
    let whole = ssh.is_ok() && security_keys.is_some();
    let keys = Keys { format: 1, ssh: ssh.ok(), security_keys };
    if json {
        println!("{}", serde_json::to_string(&keys).map_err(|err| fail(err.to_string()))?);
    } else {
        print!("{}", words(&user.name, &keys, |ms| util::local_time(ms / 1000, "%Y-%m-%d")));
    }
    Ok(i32::from(!whole))
}

/// The keys for a person to read, with each time as `day` gives it.
fn words(name: &str, keys: &Keys, day: impl Fn(i64) -> String) -> String {
    let mut text = String::new();
    if let Some(keys) = &keys.security_keys {
        if keys.is_empty() {
            let _ = writeln!(text, "{name} has no security keys or cards.");
        }
        for key in keys {
            let _ = writeln!(text, "{}", key.line(&day));
        }
    }
    if let Some(keys) = &keys.ssh {
        if keys.is_empty() {
            let _ = writeln!(text, "{name} has no SSH keys.");
        }
        for key in keys {
            let comment = if key.comment.is_empty() { "" } else { "  " };
            let (print, kind) = (&key.fingerprint, &key.algorithm);
            let _ = writeln!(text, "{print}  {kind}{comment}{}", key.comment);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(reader: &str, slot: &str, public: u8) -> Line {
        Line::Key {
            reader: reader.into(),
            slot: slot.into(),
            algorithm: "p256".into(),
            public: vec![public],
            certificate: None,
        }
    }

    #[test]
    fn the_key_for_signing_in_is_chosen_and_two_cards_are_not() {
        let card = vec![key("card0", "9d", 1), key("card0", "9c", 2), key("card0", "9a", 3)];
        assert_eq!(chosen(card.clone()), Ok(vec![3]));
        assert_eq!(chosen(card[..2].to_vec()), Ok(vec![2]));
        assert!(chosen(card[..1].to_vec()).unwrap_err().contains("no card with a key"));
        assert!(chosen(Vec::new()).unwrap_err().contains("no card with a key"));
        let two = vec![key("card0", "9a", 1), key("card1", "9a", 2)];
        assert!(chosen(two).unwrap_err().contains("more than one card"));
    }

    #[test]
    fn the_options_say_one_kind_and_uses_there_are() {
        let take = |options: &[(&str, &str)]| {
            let mut adding = Adding::default();
            for (name, value) in options {
                assert!(adding.take(name, || Ok((*value).to_string()))?);
            }
            Ok::<_, Fail>(adding)
        };
        let adding = take(&[("card", ""), ("for", "elevate"), ("label", "Work")]);
        let uses = Some(vec![KeyUse::Elevate]);
        let wanted = Adding { kind: Some(KeyKind::Card), label: Some("Work".into()), uses };
        assert_eq!(adding.ok(), Some(wanted));
        for bad in [
            &[("card", ""), ("security-key", "")][..],
            &[("for", "ssh")],
            &[("for", "")],
            &[("label", " ")],
            &[("label", "a\nb")],
        ] {
            assert!(take(bad).is_err(), "{bad:?}");
        }
        assert!(!Adding::default().take("json", || Ok(String::new())).ok().unwrap());
    }

    #[test]
    fn a_person_reads_every_key() {
        let keys = "here\t1 security-key sign-in,elevate 86400 172800 Blue key\t4 card elevate 86400 0 Work";
        let security_keys = Some(shown(KeysShown::from_words(keys).unwrap()));
        let ssh = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f laptop";
        let keys = Keys { format: 1, ssh: Some(read::keys_of(ssh)), security_keys };
        assert_eq!(
            words("ana", &keys, |ms| format!("day {}", ms / 86_400_000)),
            "1  Blue key (security key), for sign-in and elevate; added day 1, last used day 2\n\
             4  Work (card), for elevate; added day 1, never used\n\
             SHA256:ZkAslGjFiUHdGf/WUL8rQvkib4PTvQatUV0OUQSncCA  ssh-ed25519  laptop\n"
        );
        let json = serde_json::to_value(&keys).unwrap();
        assert_eq!(json["security_keys"][1]["used_ms"], serde_json::Value::Null);
        assert_eq!(json["security_keys"][0]["for"][1], "elevate");
        let none = Keys { format: 1, ssh: Some(Vec::new()), security_keys: Some(Vec::new()) };
        let said = words("ana", &none, |_| String::new());
        assert_eq!(said, "ana has no security keys or cards.\nana has no SSH keys.\n");
    }
}
