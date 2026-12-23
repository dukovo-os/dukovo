// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle key`: the person's own developer key, which signs the apps they
//! build. Its files are [`dkv::developer`]'s, in `$XDG_DATA_HOME/bundle`,
//! where `dukovo key` keeps the same one.
//!
//! The key is never printed: what leaves its file is its public half, and a
//! copy that a password locks.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use accounts::wipe;
use dkv::developer::{self, Key, NotTaken};
use dkv::minisign::{PublicKey, SecretKey};
use serde::Serialize;

use super::{RANDOM, tell_bundled};
use crate::account::Input;
use crate::json;
use crate::util::{self, Fail, fail};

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
        }
    }
}

/// `bundle key --json`, which makes no key.
pub(super) fn show_json() -> Result<i32, Fail> {
    let key = Key::read(&folder()?).map_err(fail)?;
    json::print(&key.as_ref().map(Said::of).unwrap_or_default())?;
    Ok(0)
}

/// `bundle key copy FILE`: writes a copy of the key, locked with a password.
pub(super) fn copy(file: &str) -> Result<i32, Fail> {
    let key = Key::read(&folder()?).map_err(fail)?;
    let key = key.ok_or_else(|| fail("you have no developer key: `bundle key` makes it".into()))?;
    let mut input = Input::new();
    let mut password = input.password("Password for the copy: ")?;
    let same = match input {
        Input::Terminal => {
            let mut again = input.password("The same again: ")?;
            let same = again == password;
            wipe(&mut again);
            same
        }
        // A program that hands it over types nothing wrong.
        Input::Lines(_) => true,
    };
    let done = if !same {
        Err("the two were not the same; nothing was written".to_string())
    } else if password.is_empty() {
        Err("a copy needs a password; nothing was written".to_string())
    } else {
        random()
            .and_then(|salt| key.copy(Path::new(file), &password, &salt).map_err(fail))
            .map_err(|why| why.message)
    };
    wipe(&mut password);
    done.map_err(fail)?;
    println!("wrote a copy of your developer key to {file}, locked with the password");
    Ok(0)
}

/// `bundle key use FILE`: takes the key in a file as the person's, in place
/// of the one they have only with `replace`.
pub(super) fn take(file: &str, replace: bool) -> Result<i32, Fail> {
    let text = developer::text_of(Path::new(file)).map_err(fail)?;
    let text = text.ok_or_else(|| fail(format!("{file} is not there")))?;
    let read = if SecretKey::is_locked(&text) {
        let mut password = Input::new().password("Password of the key: ")?;
        let read = SecretKey::read_locked(&text, &password);
        wipe(&mut password);
        read
    } else {
        SecretKey::read(&text)
    };
    let secret = read.map_err(|why| fail(format!("{file}: {why}")))?;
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
        };
        let golden = include_str!("../../tests/json/bundle-key.json");
        json::assert_golden(&json::line(&said).unwrap(), golden);
        // Of somebody who has none, the members are there.
        let none = json::line(&Said::default()).unwrap();
        for member in ["key", "path", "since", "copied"] {
            assert!(none.contains(&format!("\"{member}\":null")), "{none}");
        }
    }
}
