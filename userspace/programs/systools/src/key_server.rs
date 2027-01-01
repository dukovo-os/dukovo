// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! key-server(8): the server that lets other computers on the network open
//! their encrypted disks by themselves (ADR 0983). The protocol, the keys'
//! form and what is answered are the crate `key-server`'s; this is the
//! command, and `--serve` ([`serve`]), which the service of the same name
//! runs.
//!
//! - `key-server` and `key-server status` show whether it runs, the
//!   addresses to give, and the keys ([`view`]).
//! - `key-server on [--port N]` and `off`, as root, turn the service on or
//!   off.
//! - `key-server rotate` and `forget` change the keys, which the running
//!   server reads again by itself.
//!
//! The keys are in `/system/state/key-server`, root's alone. The server
//! logs a line for each computer it helps, as `key-server: gave ...`.
//! `key-server` in the boot tests covers it.

mod serve;
mod view;

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use key_server::{Keys, Use};
use manifest::service;

use crate::args::{Arg, Args};
use crate::servicefiles;
use crate::settings_edit;
use crate::util::{self, Fail, fail, usage};

/// The service's name.
const SERVICE: &str = "key-server";
/// Where the keys are.
const FOLDER: &str = "/system/state/key-server";
/// The port it listens on unless another is asked for.
const PORT: u16 = 7500;

const HELP: &str = "Usage: key-server [status [--json]]
       key-server on [--port N]
       key-server off
       key-server rotate
       key-server forget THUMBPRINT
       key-server forget --unused

Lets other computers on your network open their encrypted disks by
themselves, while this computer answers them. It speaks the protocol of
Tang, so Linux computers with Clevis can use it too.

  status    whether it runs, the addresses to give, and the keys
  on        starts it now and at each start, on port 7500 or on N
  off       stops it; other computers ask for their passphrase again
  rotate    makes new keys; the old ones still answer for computers that
            were set up with them
  forget    removes an old key; a computer that still uses it asks for
            its passphrase
  --unused  removes every old key that no computer has asked for since it
            was replaced

Only an administrator can change it: run it with sudo.";

/// Starts the command.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(arg) = args.next()? else { return status(args, false) };
    let word = match arg {
        Arg::Long(ref long) if long == "help" => {
            println!("{HELP}");
            return Ok(0);
        }
        Arg::Long(ref long) if long == "serve" => return serve::run(args),
        Arg::Long(ref long) if long == "json" => return status(args, true),
        Arg::Operand(ref word) => word.to_string_lossy().into_owned(),
        other => return Err(args.unknown(&other)),
    };
    match word.as_str() {
        "status" => {
            let json = match args.next()? {
                None => false,
                Some(Arg::Long(long)) if long == "json" => true,
                Some(other) => return Err(args.unknown(&other)),
            };
            status(args, json)
        }
        "on" => on(args),
        "off" => off(args),
        "rotate" => rotate(args),
        "forget" => forget(args),
        _ => Err(usage(format!("no such command: {word}\n{HELP}"))),
    }
}

/// Fails if anything is left in `args`.
fn nothing_more(args: &mut Args) -> Result<(), Fail> {
    match args.next()? {
        None => Ok(()),
        Some(other) => Err(args.unknown(&other)),
    }
}

/// Fails unless the program runs as root, who alone changes the server.
fn root_only() -> Result<(), Fail> {
    if util::own_user() == 0 {
        Ok(())
    } else {
        Err(fail("only an administrator can change the key server: run it with sudo".into()))
    }
}

/// `key-server status`.
fn status(args: &mut Args, json: bool) -> Result<i32, Fail> {
    nothing_more(args)?;
    view::show(json)
}

/// The port that `--port` names, if it is there.
fn port_asked(args: &mut Args) -> Result<Option<u16>, Fail> {
    let mut port = None;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "port" => {
                let word = args.value()?.to_string_lossy().into_owned();
                let number = word.parse().ok().filter(|&number: &u16| number != 0);
                port = Some(number.ok_or_else(|| {
                    usage(format!("--port takes a number from 1 to 65535, not {word}"))
                })?);
            }
            other => return Err(args.unknown(&other)),
        }
    }
    Ok(port)
}

/// The port the service file has the server listen on.
fn port_of(file: &str) -> u16 {
    service::from_toml(file)
        .ok()
        .and_then(|file| file.permissions.network.listen.first().map(|ports| ports.first))
        .unwrap_or(PORT)
}

/// The service file `text` with the server on `port`, which is both what it
/// is told and what it may listen on, so that the firewall follows.
fn with_port(text: &str, port: u16) -> Result<String, Fail> {
    let changed = settings_edit::edited(text, |document| {
        let words = ["--serve", "--port", &port.to_string()].map(String::from);
        settings_edit::set_strings(document.as_table_mut(), "arguments", &words);
        let mut listen = toml_edit::Array::new();
        listen.push(i64::from(port));
        let network = settings_edit::table(document, "permissions")
            .and_then(|permissions| permissions.get_mut("network"))
            .and_then(|network| network.as_table_like_mut())
            .ok_or("no network.listen")?;
        let mut listen = toml_edit::Array::new();
        listen.push(i64::from(port));
        network.insert("listen", toml_edit::value(listen));
        Ok::<(), &str>(())
    })
    .map_err(|_| fail("the key server's service file cannot be read".into()))?;
    let text = changed.unwrap_or_else(|| text.to_owned());
    service::from_toml(&text).map_err(|why| fail(format!("{SERVICE}: {why}")))?;
    Ok(text)
}

/// Makes the keys' folder, root's alone, and the keys if there are none.
fn prepare(folder: &Path) -> Result<Keys, Fail> {
    let made = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .and_then(|()| fs::set_permissions(folder, fs::Permissions::from_mode(0o700)));
    let mut keys = made
        .and_then(|()| Keys::open(folder))
        .map_err(|why| util::failed(&folder.display(), why))?;
    keys.make().map_err(|why| util::failed(&folder.display(), why))?;
    Ok(keys)
}

/// `key-server on`.
fn on(args: &mut Args) -> Result<i32, Fail> {
    let asked = port_asked(args)?;
    root_only()?;
    prepare(Path::new(FOLDER))?;
    let before = servicefiles::text(SERVICE)?;
    let port = asked.unwrap_or_else(|| port_of(&before));
    if port != port_of(&before) {
        // A server that runs keeps its port until it starts again.
        servicefiles::turn(SERVICE, false)?;
        let path = PathBuf::from(servicefiles::path(SERVICE));
        let text = with_port(&before, port)?;
        settings_edit::write(&path, text.as_bytes(), 0o644)
            .map_err(|why| util::failed(&path.display(), why))?;
    }
    servicefiles::turn(SERVICE, true)?;
    println!("The key server is on, now and at each start.");
    println!("See the address and the keys with: sudo key-server status");
    Ok(0)
}

/// `key-server off`.
fn off(args: &mut Args) -> Result<i32, Fail> {
    nothing_more(args)?;
    root_only()?;
    servicefiles::turn(SERVICE, false)?;
    println!(
        "The key server is off. Other computers ask for their passphrase at their next start."
    );
    Ok(0)
}

/// `key-server rotate`.
fn rotate(args: &mut Args) -> Result<i32, Fail> {
    nothing_more(args)?;
    root_only()?;
    let mut keys = prepare(Path::new(FOLDER))?;
    keys.rotate().map_err(|why| util::failed(&FOLDER, why))?;
    println!("Made new keys. The old ones still answer for computers that were set up with them.");
    for name in keys.advertised(Use::Signing).map(key_server::Jwk::thumbprint) {
        println!("New key: {name}");
    }
    println!("Compare it with what another computer shows when you set it up.");
    Ok(0)
}

/// `key-server forget`.
fn forget(args: &mut Args) -> Result<i32, Fail> {
    let mut named = None;
    let mut unused = false;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(long) if long == "unused" => unused = true,
            Arg::Operand(word) if named.is_none() => {
                named = Some(word.to_string_lossy().into_owned());
            }
            // A thumbprint may begin with a dash.
            other => return Err(args.unknown(&other)),
        }
    }
    if unused == named.is_some() {
        return Err(usage("key-server forget takes a thumbprint, or --unused".into()));
    }
    root_only()?;
    let folder = Path::new(FOLDER);
    let uses = serve::read_uses(folder);
    let mut keys = Keys::open(folder).map_err(|why| util::failed(&FOLDER, why))?;
    let names = match &named {
        Some(name) => view::forgettable(&keys, name).map_err(fail)?,
        None => view::unused(&keys, &uses),
    };
    for name in &names {
        keys.forget(name).map_err(|why| util::failed(&FOLDER, why))?;
    }
    if names.is_empty() {
        println!("There is no old key that no computer has asked for.");
    } else {
        let word = if names.len() == 1 { "key" } else { "keys" };
        println!(
            "Removed {} {word}. A computer that used one asks for its passphrase.",
            names.len()
        );
    }
    Ok(0)
}

/// Writes `text` whole to `path`, root's alone.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    settings_edit::write(path, text.as_bytes(), 0o600).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../../defaults/spark/services/key-server.toml");

    #[test]
    fn the_service_ships_off_on_its_port_and_takes_another() {
        let file = service::from_toml(FILE).unwrap();
        assert!(!file.enabled);
        assert_eq!(port_of(FILE), PORT);
        let other = with_port(FILE, 8123).unwrap();
        assert_eq!(port_of(&other), 8123);
        let read = service::from_toml(&other).unwrap();
        assert_eq!(read.arguments, ["--serve", "--port", "8123"]);
        assert_eq!(read.permissions.network.listen.len(), 1);
        assert!(other.contains("# SPDX-"), "the comments stay");
    }
}
