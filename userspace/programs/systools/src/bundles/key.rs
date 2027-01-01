// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle key`: the person's own developer key, which signs the apps they
//! build. Its files are [`dkv::developer`]'s, in `$XDG_DATA_HOME/bundle`,
//! where `dukovo key` keeps the same one.
//!
//! The key is never printed: what leaves its file is its public half, and a
//! copy that a password locks. A password on the key itself is the person's
//! choice (`bundle key password`), typed at each use unless their keyring
//! holds it.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use accounts::wipe;
use dkv::developer::{self, Key, NotTaken};
use dkv::minisign::{PublicKey, SecretKey};
use serde::Serialize;
use zeroize::Zeroizing;

use super::{RANDOM, tell_bundled};
use crate::account::Input;
use crate::util::{self, Fail, fail};
use crate::{json, keyring, prompt};

/// The folder the developer key is in: `$XDG_DATA_HOME/bundle`, or
/// `~/.local/share/bundle`.
fn folder() -> Result<PathBuf, Fail> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|d| Path::new(d).is_absolute())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))
        .ok_or_else(|| {
            fail("HOME is not set, so there is no folder for the developer key".into())
        })?;
    Ok(data.join("bundle"))
}

/// `count` random bytes.
fn random<const N: usize>() -> Result<[u8; N], Fail> {
    let mut bytes = [0u8; N];
    File::open(RANDOM)
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| util::failed(&RANDOM, e))?;
    Ok(bytes)
}

/// The developer key, which the first use of it makes, and whether it was
/// made now.
pub(super) fn own() -> Result<(Key, bool), Fail> {
    let folder = folder()?;
    if let Some(key) = Key::read(&folder).map_err(fail)? {
        return Ok((key, false));
    }
    let key = Key::make(&folder, &random()?, &random()?).map_err(fail)?;
    Ok((key, true))
}

/// How often a password is typed before it is given up.
const TRIES: usize = 3;

/// The keyring's entry for the password of the key `public`, which minisign
/// names by its ID.
fn entry(public: &PublicKey) -> String {
    format!("minisign {}", public.id)
}

/// Types the password of `what` into `input` until it opens it: once when a
/// program hands it over.
fn typed<T>(
    input: &mut Input,
    what: &str,
    open: impl Fn(&[u8]) -> Result<T, String>,
) -> Result<T, Fail> {
    let mut left = if matches!(input, Input::Terminal) { TRIES } else { 1 };
    loop {
        let mut password = input.password(&format!("Password of {what}: "))?;
        let opened = open(&password);
        wipe(&mut password);
        left -= 1;
        match opened {
            Ok(opened) => return Ok(opened),
            Err(why) if left == 0 => return Err(fail(format!("{what}: {why}"))),
            Err(why) => eprintln!("bundle: {why}"),
        }
    }
}

/// The secret half of `key`, with the password from the keyring, or typed.
pub(super) fn secret_of(key: &Key) -> Result<SecretKey, Fail> {
    secret_with(key, &mut Input::new())
}

fn secret_with(key: &Key, input: &mut Input) -> Result<SecretKey, Fail> {
    if !key.is_locked() {
        return key.secret(&[]).map_err(fail);
    }
    let name = entry(&key.public);
    // A keyring that is locked, or has none, only means that it is typed.
    if let Ok(Some(mut kept)) = keyring::entry(&name) {
        let opened = key.secret(&kept);
        wipe(&mut kept);
        match opened {
            Ok(secret) => return Ok(secret),
            Err(why) => eprintln!("bundle: with the entry {name} of your keyring: {why}"),
        }
    }
    typed(input, "your developer key", |password| key.secret(password))
}

/// The secret key in the file `path`, whose password is typed if it has one.
pub(super) fn of_file(path: &str) -> Result<SecretKey, Fail> {
    let text = developer::text_of(Path::new(path)).map_err(fail)?;
    let text = text.ok_or_else(|| fail(format!("{path} is not there")))?;
    if SecretKey::is_locked(&text) {
        return typed(&mut Input::new(), path, |password| SecretKey::read_locked(&text, password));
    }
    SecretKey::read(&text).map_err(|why| fail(format!("{path}: {why}")))
}

/// The person's key, which there must be.
fn had() -> Result<Key, Fail> {
    let key = Key::read(&folder()?).map_err(fail)?;
    key.ok_or_else(|| fail("you have no developer key: `bundle key` makes it".into()))
}

/// The public developer key, if this account has one.
pub(super) fn own_public() -> Option<PublicKey> {
    let text = fs::read_to_string(folder().ok()?.join(developer::PUBLIC)).ok()?;
    PublicKey::read(&text).ok()
}

/// How a key is named to people: the key, and whose it is if it is yours.
pub(super) fn words(key: &PublicKey) -> String {
    if own_public().as_ref() == Some(key) {
        format!("your developer key {}", key.encoded())
    } else {
        format!("key {}", key.encoded())
    }
}

/// `bundle key`: shows the public developer key and tells it to
/// bundled(8), so that this computer trusts what it signs for its
/// person.
pub(super) fn show() -> Result<i32, Fail> {
    let (key, made) = own()?;
    if made {
        println!("made your developer key: {}", key.path.display());
    }
    println!("{}", key.public.encoded());
    println!(
        "it signs your own builds; its public half is in {}",
        key.path.with_file_name(developer::PUBLIC).display()
    );
    if key.is_locked() {
        println!("a password locks it");
    }
    if !key.copied {
        println!("there is no copy of it: `bundle key copy FILE` writes one");
    }
    if let Err(why) = tell(&key.public) {
        eprintln!("bundle: {why}");
    }
    Ok(0)
}

/// Tells bundled the public key, and the person that it knows it.
fn tell(public: &PublicKey) -> Result<(), String> {
    tell_bundled(public)?;
    println!("this computer installs what it signs for you with no warning");
    Ok(())
}

/// What `bundle key --json` says. Of a person who has no key every member
/// is `null`.
#[derive(Default, Serialize)]
struct Said {
    key: Option<String>,
    path: Option<String>,
    /// When the key came to this computer.
    since: Option<String>,
    /// When a copy of it was last written.
    copied: Option<String>,
    /// Whether a password locks it.
    locked: Option<bool>,
}

impl Said {
    fn of(key: &Key) -> Said {
        let time = |when: Option<SystemTime>| {
            let since = when?.duration_since(UNIX_EPOCH).ok()?;
            Some(json::time(i64::try_from(since.as_secs()).ok()?))
        };
        Said {
            key: Some(key.public.encoded()),
            path: Some(key.path.display().to_string()),
            since: time(key.made),
            copied: time(key.copied_on()),
            locked: Some(key.is_locked()),
        }
    }
}

/// `bundle key --json`, which makes no key.
pub(super) fn show_json() -> Result<i32, Fail> {
    let key = Key::read(&folder()?).map_err(fail)?;
    json::print(&key.as_ref().map_or_default(Said::of))?;
    Ok(0)
}

/// `bundle key copy FILE`: writes a copy of the key, locked with a password.
pub(super) fn copy(file: &str) -> Result<i32, Fail> {
    let key = had()?;
    let mut input = Input::new();
    let secret = secret_with(&key, &mut input)?;
    let password = new_password(&mut input, "Password for the copy: ")?;
    key.copy(&secret, Path::new(file), &password, &random()?).map_err(fail)?;
    println!("wrote a copy of your developer key to {file}, locked with the password");
    Ok(0)
}

/// A password that is to lock a key: twice at a terminal, and not empty.
fn new_password(input: &mut Input, question: &str) -> Result<Zeroizing<Vec<u8>>, Fail> {
    let password = Zeroizing::new(input.password(question)?);
    // A program that hands it over types nothing wrong.
    if let Input::Terminal = input
        && *Zeroizing::new(input.password("The same again: ")?) != *password
    {
        return Err(fail("the two were not the same; nothing was written".into()));
    }
    if password.is_empty() {
        return Err(fail("the password is empty; nothing was written".into()));
    }
    Ok(password)
}

/// `bundle key password`: locks the key with a new password, or with
/// `remove` has it without one. With `kept` the keyring holds the password,
/// so that signing does not ask; at a terminal that is asked.
pub(super) fn password(remove: bool, kept: bool) -> Result<i32, Fail> {
    let key = had()?;
    let name = entry(&key.public);
    if remove && !key.is_locked() {
        println!("your developer key has no password");
        return Ok(0);
    }
    let mut input = Input::new();
    let secret = secret_with(&key, &mut input)?;
    let password = if remove {
        None
    } else {
        Some(new_password(&mut input, "New password of your developer key: ")?)
    };
    let locked = password.as_ref().map(|password| password.as_slice());
    key.lock(&secret, locked, &random()?).map_err(fail)?;
    let Some(password) = password else {
        println!("your developer key has no password any more");
        // One that stays there opens nothing.
        let _ = keyring::forget(&name);
        return Ok(0);
    };
    println!("the password locks your developer key; copies of it keep the one they have");
    let kept = kept
        || (matches!(input, Input::Terminal)
            && prompt::confirm("Keep it in your keyring, so that signing does not ask?"));
    let done = if kept { keyring::keep(&name, &password) } else { keyring::forget(&name) };
    match done {
        Ok(()) if kept => println!("your keyring has it as {name}"),
        Err(why) if kept => {
            return Err(fail(format!(
                "the key is locked, but your keyring has no password: {why}"
            )));
        }
        // The one of before, if there is one, is said to be wrong when it
        // is tried.
        _ => {}
    }
    Ok(0)
}

/// `bundle key use FILE`: takes the key in a file as the person's, in place
/// of the one they have only with `replace`.
pub(super) fn take(file: &str, replace: bool) -> Result<i32, Fail> {
    let secret = of_file(file)?;
    let kept = developer::take(&folder()?, &secret, &random()?, replace);
    let kept = kept.map_err(|why| {
        let how = match why {
            NotTaken::Another(_) => {
                ": apps you published are updated only with the key that signed them; \
                 --replace takes this one and keeps the other beside it"
            }
            NotTaken::Failed(_) => "",
        };
        fail(format!("{why}{how}"))
    })?;
    if let Some(kept) = kept {
        println!("the key you had is kept in {}", kept.display());
    }
    println!("{}", secret.public().encoded());
    tell(&secret.public()).map_err(|why| {
        fail(format!(
            "the key is yours now, but this computer does not know it yet, which `bundle key` \
             tells it: {why}"
        ))
    })?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_document_holds_its_fields_and_none_of_the_secret() {
        let said = Said {
            key: Some("RWQAAAA".into()),
            path: Some("/users/alex/.local/share/bundle/developer.key".into()),
            since: Some(json::time(1_797_768_000)),
            copied: None,
            locked: Some(false),
        };
        let golden = include_str!("../../tests/json/bundle-key.json");
        json::assert_golden(&json::line(&said).unwrap(), golden);
        // Of somebody who has none, the members are there.
        let none = json::line(&Said::default()).unwrap();
        for member in ["key", "path", "since", "copied", "locked"] {
            assert!(none.contains(&format!("\"{member}\":null")), "{none}");
        }
    }
}
