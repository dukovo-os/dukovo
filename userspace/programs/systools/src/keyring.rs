// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! keyring(1): your keyring, which authd keeps (ADR 0393): its entries
//! set, shown, listed and removed, and the keyring unlocked or locked.
//!
//! authd opens the keyring when you sign in with your password and holds
//! it open while you are signed in. A session that started without the
//! password, as one over SSH with a key, opens it with `keyring unlock`.
//! A secret is typed unseen at a terminal, or comes whole on the standard
//! input, as from a pipe, without its last newline. `keyring get` writes
//! the secret alone, with a newline only when the output is a terminal,
//! so that a script gets it as it was kept.
//!
//! Each error is authd's answer, which says what to do. authd's own log
//! says when a keyring opens and closes, and why one did not open.
//!
//! What an entry is (its kind and details, ADR 0986) is in [`items`], the
//! codes that change in [`code`], SSH keys in [`ssh`], and the forms that
//! Python's `keyring` command has, which pip and twine call, in
//! [`python`].

mod code;
mod items;
mod python;
mod ssh;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};

use accounts::request::{self, Answer, Request};
use accounts::wipe;

use crate::account::ask;
use crate::args::{Arg, Args};
use crate::prompt;
use crate::util::{self, Fail, fail, usage};

/// How it is used.
const HELP: &str = "Usage: keyring set NAME
       keyring add KIND NAME [--user USER] [--site SITE]
       keyring get NAME
       keyring list [--kind KIND] [--json]
       keyring show NAME [--secret]
       keyring history NAME [--secret]
       keyring code NAME
       keyring remove NAME
       keyring ssh new NAME
       keyring ssh add FILE [--name NAME]
       keyring ssh public NAME
       keyring get SERVICE USER
       keyring set SERVICE USER
       keyring del SERVICE USER
       keyring unlock
       keyring lock

A secret is typed unseen at a terminal, or read from standard input.
The kinds: secret, password, passkey, ssh-key, openpgp-key, wifi,
certificate, note and one-time-code.";

/// What one subcommand's words were.
#[derive(Default)]
struct Words {
    operands: Vec<String>,
    /// The options with a value, by their names.
    values: BTreeMap<String, String>,
    /// The options without one.
    given: BTreeSet<String>,
}

impl Words {
    /// The rest of `args`: operands, the options `valued`, which take a
    /// value, and `plain`, which take none.
    fn read(args: &mut Args, valued: &[&str], plain: &[&str]) -> Result<Words, Fail> {
        let mut words = Words::default();
        while let Some(arg) = args.next()? {
            match arg {
                Arg::Long(long) if valued.contains(&long.as_str()) => {
                    let value = text(args.value()?)?;
                    words.values.insert(long, value);
                }
                Arg::Long(long) if plain.contains(&long.as_str()) => {
                    words.given.insert(long);
                }
                Arg::Operand(operand) => words.operands.push(text(operand)?),
                other => return Err(args.unknown(&other)),
            }
        }
        Ok(words)
    }

    /// Exactly `N` operands, `what` being what is asked for if not.
    fn operands<const N: usize>(&self, what: &str) -> Result<[&str; N], Fail> {
        let operands: Vec<&str> = self.operands.iter().map(String::as_str).collect();
        operands.try_into().map_err(|_| usage(format!("{what}\n{HELP}")))
    }

    /// One operand, an entry's name.
    fn name(&self) -> Result<&str, Fail> {
        let [name] = self.operands("which entry?")?;
        checked(name)
    }
}

fn text(word: OsString) -> Result<String, Fail> {
    word.into_string().map_err(|_| fail("a name or an option's value is not text".into()))
}

/// `name`, if it may be an entry's.
fn checked(name: &str) -> Result<&str, Fail> {
    if request::keyring_name(name) {
        return Ok(name);
    }
    Err(fail(format!(
        "an entry's name is 1 to {} bytes of text, with no control characters",
        request::KEYRING_NAME_MAX
    )))
}

/// keyring(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(subcommand) = args.subcommand() else {
        return match args.next()? {
            Some(Arg::Long(long)) if long == "help" => {
                println!("{HELP}");
                Ok(0)
            }
            Some(other) => Err(args.unknown(&other)),
            None => Err(usage(format!("which command?\n{HELP}"))),
        };
    };
    match subcommand.to_str() {
        Some("set") => {
            let words = Words::read(args, &[], &[])?;
            match words.operands.len() {
                2 => python::set(&words),
                _ => set(words.name()?),
            }
        }
        Some("get") => {
            let words = Words::read(args, &[], &[])?;
            match words.operands.len() {
                2 => python::get(&words),
                _ => get(words.name()?),
            }
        }
        Some("del") => python::del(&Words::read(args, &[], &[])?),
        Some("add") => items::add(&Words::read(args, &["user", "site"], &[])?),
        Some("list") => items::list(&Words::read(args, &["kind"], &["json"])?),
        Some("show") => items::show(&Words::read(args, &[], &["secret"])?),
        Some("history") => items::history(&Words::read(args, &[], &["secret"])?),
        Some("code") => code::main(Words::read(args, &[], &[])?.name()?),
        Some("ssh") => ssh::main(args),
        Some("remove") => remove(Words::read(args, &[], &[])?.name()?),
        Some("unlock") => none(args).and_then(|()| unlock()),
        Some("lock") => none(args).and_then(|()| lock()),
        _ => Err(usage(format!("no such command: {}\n{HELP}", subcommand.to_string_lossy()))),
    }
}

/// No operands.
fn none(args: &mut Args) -> Result<(), Fail> {
    match args.next()? {
        Some(other) => Err(args.unknown(&other)),
        None => Ok(()),
    }
}

/// What authd said, or its refusal as the failure.
fn answered(answer: Answer) -> Result<String, Fail> {
    match answer {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// `keyring set NAME`: keeps a secret, typed or from the standard input.
fn set(name: &str) -> Result<i32, Fail> {
    let secret = new_secret(&format!("Secret for {name}: "))?;
    let answer = ask(&Request::KeyringSet { name: name.into(), secret });
    answered(answer?)?;
    Ok(0)
}

/// A secret to keep: typed unseen after `question` at a terminal, or whole
/// from the standard input.
fn new_secret(question: &str) -> Result<Vec<u8>, Fail> {
    let mut secret = if prompt::interactive() {
        match prompt::ask(question, false) {
            Ok(prompt::Answer::Line(line)) => line,
            Ok(prompt::Answer::Stopped) => return Err(fail("stopped; nothing kept".into())),
            Err(err) => return Err(util::failed(&"the terminal", err)),
        }
    } else {
        read_secret()?
    };
    if secret.len() > request::KEYRING_SECRET_MAX {
        wipe(&mut secret);
        return Err(fail(format!(
            "a secret is at most {} bytes; nothing kept",
            request::KEYRING_SECRET_MAX
        )));
    }
    Ok(secret)
}

/// The secret on the standard input, whole, without its last newline.
fn read_secret() -> Result<Vec<u8>, Fail> {
    let mut secret = Vec::new();
    // One byte past the most, to tell a secret too long.
    let limit = request::KEYRING_SECRET_MAX as u64 + 1;
    if let Err(err) = io::stdin().lock().take(limit).read_to_end(&mut secret) {
        wipe(&mut secret);
        return Err(util::failed(&"standard input", err));
    }
    if secret.ends_with(b"\n") {
        secret.pop();
    }
    Ok(secret)
}

/// `keyring get NAME`: writes the secret.
fn get(name: &str) -> Result<i32, Fail> {
    let hexed = answered(ask(&Request::KeyringGet { name: name.into() })?)?;
    let mut secret =
        request::unhex(&hexed).ok_or_else(|| fail(format!("authd answered `{hexed}`")))?;
    let mut out = io::stdout().lock();
    if out.is_terminal() {
        secret.push(b'\n');
    }
    let written = out.write_all(&secret).and_then(|()| out.flush());
    wipe(&mut secret);
    written.map_err(|err| util::failed(&"standard output", err))?;
    Ok(0)
}

/// `keyring remove NAME`.
fn remove(name: &str) -> Result<i32, Fail> {
    answered(ask(&Request::KeyringRemove { name: name.into() })?)?;
    Ok(0)
}

/// `keyring unlock`: opens the keyring with your password, typed unseen,
/// or as a line of the standard input.
fn unlock() -> Result<i32, Fail> {
    let password = crate::account::Input::new().password("Password: ")?;
    answered(ask(&Request::KeyringUnlock { password })?)?;
    Ok(0)
}

/// `keyring lock`: closes the keyring until you unlock it or sign in
/// with your password again.
fn lock() -> Result<i32, Fail> {
    answered(ask(&Request::KeyringLock)?)?;
    Ok(0)
}

/// The secret of your entry `name`, for a helper that keeps its secrets
/// in the keyring, as ssh-askpass-keyring does: `None` when there is no
/// such entry, or authd's refusal, as when the keyring is locked.
pub fn entry(name: &str) -> Result<Option<Vec<u8>>, String> {
    let asked = |request: &Request| match ask(request).map_err(|fail| fail.message)? {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(why),
    };
    // Listed first, so that a missing entry is told from a refusal by
    // what authd lists rather than by the words of its answer.
    if !asked(&Request::KeyringList)?.split('\t').any(|listed| listed == name) {
        return Ok(None);
    }
    let hexed = asked(&Request::KeyringGet { name: name.into() })?;
    request::unhex(&hexed).map(Some).ok_or_else(|| format!("authd answered `{hexed}`"))
}

/// Removes your entry `name`, if there is one; or authd's refusal.
pub fn forget(name: &str) -> Result<(), String> {
    if entry(name)?.map(|mut secret| wipe(&mut secret)).is_none() {
        return Ok(());
    }
    match ask(&Request::KeyringRemove { name: name.into() }).map_err(|fail| fail.message)? {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => Err(why),
    }
}

/// Keeps `secret` as your entry `name`, in place of what it held; or
/// authd's refusal.
pub fn keep(name: &str, secret: &[u8]) -> Result<(), String> {
    let set = Request::KeyringSet { name: name.into(), secret: secret.to_vec() };
    match ask(&set).map_err(|fail| fail.message)? {
        Answer::Done(_) => Ok(()),
        Answer::Refused(why) => Err(why),
    }
}
