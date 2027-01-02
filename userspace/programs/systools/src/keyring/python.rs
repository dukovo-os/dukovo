// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `keyring get|set|del SERVICE USER`, as the command of Python's keyring
//! package does them, which pip's `subprocess` provider and twine call:
//! `get` writes the password and a newline, and for none exits 1 without a
//! word; `set` takes it from standard input without its last newline. The
//! entry is `SERVICE USER`, a password with those details.

use std::collections::BTreeMap;
use std::io::{self, Write};

use accounts::item::Kind;
use accounts::request::Request;
use accounts::wipe;

use super::{Words, answered, checked, entry, items, new_secret};
use crate::account::ask;
use crate::util::{self, Fail, fail};

/// The entry's name for `service` and `user`.
fn name(service: &str, user: &str) -> Result<String, Fail> {
    let name = format!("{service} {user}");
    checked(&name)?;
    Ok(name)
}

pub fn get(words: &Words) -> Result<i32, Fail> {
    let [service, user] = words.operands("which service and user?")?;
    let Some(mut secret) = entry(&name(service, user)?).map_err(fail)? else {
        return Ok(1);
    };
    secret.push(b'\n');
    let mut out = io::stdout().lock();
    let written = out.write_all(&secret).and_then(|()| out.flush());
    wipe(&mut secret);
    written.map_err(|err| util::failed(&"standard output", err))?;
    Ok(0)
}

pub fn set(words: &Words) -> Result<i32, Fail> {
    let [service, user] = words.operands("which service and user?")?;
    let name = name(service, user)?;
    let secret = new_secret(&format!("Password for '{user}' in '{service}': "))?;
    let had = items::all()?.into_iter().find(|(had, _)| *had == name);
    let mut details = had.map_or_else(BTreeMap::new, |(_, about)| about.details);
    details.insert("site".into(), service.into());
    details.insert("user".into(), user.into());
    items::keep(&name, Kind::Password, details, secret)?;
    Ok(0)
}

pub fn del(words: &Words) -> Result<i32, Fail> {
    let [service, user] = words.operands("which service and user?")?;
    let name = name(service, user)?;
    answered(ask(&Request::KeyringRemove { name })?)?;
    Ok(0)
}
