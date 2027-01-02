// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `keyring ssh`: SSH keys kept in the keyring, which
//! ssh-agent-keyring(1) offers. A key is kept without a passphrase of its
//! own, as the keyring is sealed, and with its public line as the detail
//! `public`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;

use accounts::item::Kind;
use accounts::request;
use accounts::wipe;
use ssh_key::private::{Ed25519Keypair, KeypairData};
use ssh_key::{LineEnding, PrivateKey};
use zeroize::Zeroizing;

use super::{Words, checked, items};
use crate::account::Input;
use crate::args::Args;
use crate::util::{self, Fail, fail, usage};

/// How often a passphrase is asked for.
const TRIES: usize = 3;

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let what = args.subcommand();
    match what.as_ref().and_then(|what| what.to_str()) {
        Some("new") => new(Words::read(args, &[], &[])?.name()?),
        Some("add") => add(&Words::read(args, &["name"], &[])?),
        Some("public") => public(Words::read(args, &[], &[])?.name()?),
        _ => Err(usage("which? keyring ssh new NAME, add FILE or public NAME".into())),
    }
}

/// Keeps `key` as the entry `name` and gives its public line.
fn keep(name: &str, key: &PrivateKey) -> Result<String, Fail> {
    let cannot = |err: ssh_key::Error| fail(format!("cannot write the key: {err}"));
    let public = key.public_key().to_openssh().map_err(cannot)?;
    let private = key.to_openssh(LineEnding::LF).map_err(cannot)?;
    if private.len() > request::KEYRING_SECRET_MAX {
        return Err(fail("the key is longer than an entry of the keyring may be".into()));
    }
    let details = BTreeMap::from([("public".to_owned(), public.clone())]);
    items::keep(name, Kind::SshKey, details, private.as_bytes().to_vec())?;
    Ok(public)
}

/// `keyring ssh new NAME`: an Ed25519 key that is never in a file.
fn new(name: &str) -> Result<i32, Fail> {
    items::unused(name)?;
    let mut seed = Zeroizing::new([0u8; 32]);
    sysapi::random::fill(seed.as_mut_slice())
        .map_err(|err| util::failed(&"the kernel's random numbers", err))?;
    let pair = KeypairData::Ed25519(Ed25519Keypair::from_seed(&seed));
    let key =
        PrivateKey::new(pair, name).map_err(|err| fail(format!("cannot make the key: {err}")))?;
    println!("{}", keep(name, &key)?);
    Ok(0)
}

/// `keyring ssh add FILE`.
fn add(words: &Words) -> Result<i32, Fail> {
    let [path] = words.operands("which file?")?;
    let file_name = std::path::Path::new(path).file_name().and_then(|name| name.to_str());
    let name = words.values.get("name").map(String::as_str).or(file_name);
    let name = checked(name.ok_or_else(|| usage("which file?".into()))?)?;
    items::unused(name)?;
    let mut text = Zeroizing::new(String::new());
    let limit = 2 * request::KEYRING_SECRET_MAX as u64;
    File::open(path)
        .and_then(|file| file.take(limit).read_to_string(&mut text))
        .map_err(|err| util::failed(&path, err))?;
    let mut key = PrivateKey::from_openssh(text.as_bytes()).map_err(|_| {
        fail(format!(
            "{path} is not a private key in OpenSSH's form; `ssh-keygen -p -f {path}` writes an \
             older one in that form"
        ))
    })?;
    if key.is_encrypted() {
        key = opened(path, &key)?;
    }
    keep(name, &key)?;
    println!("The key is in your keyring as {name}. To remove the file: rm {path}");
    Ok(0)
}

/// `key` opened with its passphrase, which is asked for.
fn opened(path: &str, key: &PrivateKey) -> Result<PrivateKey, Fail> {
    let mut input = Input::new();
    for _ in 0..TRIES {
        let mut passphrase = input.password(&format!("Passphrase for {path}: "))?;
        let opened = key.decrypt(&passphrase);
        wipe(&mut passphrase);
        match opened {
            Ok(opened) => return Ok(opened),
            Err(_) => eprintln!("That passphrase does not open {path}."),
        }
    }
    Err(fail("the key was not opened; nothing kept".into()))
}

/// `keyring ssh public NAME`.
fn public(name: &str) -> Result<i32, Fail> {
    let (about, mut secret) = items::one(name)?;
    let key = PrivateKey::from_openssh(&secret);
    wipe(&mut secret);
    if about.kind != Kind::SshKey {
        return Err(fail(format!("{name} is not an SSH key")));
    }
    let line = match about.detail("public") {
        "" => key
            .and_then(|key| key.public_key().to_openssh())
            .map_err(|_| fail(format!("the key {name} does not read")))?,
        line => line.trim().replace(char::is_control, " "),
    };
    println!("{line}");
    Ok(0)
}
