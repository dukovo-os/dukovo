// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures from the web (section 22.5): what DukUI does of the fetch for
//! [`ImageSource::url`](super::ImageSource::url).
//!
//! The app holds no code for TLS and reads nothing a server sends but the
//! picture. web-picture(8), a small program of the system's, checks the
//! address, resolves it, connects to addresses on the internet alone and
//! follows redirects (its crate's `//!` says each rule); the app starts it
//! with nothing but two pipes, so it has the app's own sandbox and the
//! kernel holds it to the app's `network.outbound`. What it writes is taken
//! for hostile: one line and a bounded number of bytes, within a deadline.
//! The bytes are decoded in file-worker(8), a process without rights. A
//! developer's computer has no web-picture: `dukovo preview` names a program
//! in its place in the variable `DUKUI_WEB_PICTURE`. A picture that does not
//! show says why in the log. A server learns the address of the person's
//! network and when the picture was fetched, and by an address made for one
//! reader who that is: an app that shows what others wrote asks the person
//! first ([`RemotePictures::Ask`](crate::RemotePictures::Ask)).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::pictures::{Failure, Reader};
use super::{Alpha, Image, ImageError};
use crate::log;
use file_work::inside::Nothing;
use sysapi::memory::MemoryFile;

/// The longest address that is asked for.
const ADDRESS_MAX: usize = 2048;

/// The largest file of a picture from the web, in bytes, as web-picture(8)
/// bounds it.
const BYTES_MAX: u64 = 8 << 20;

/// The longest side a picture from the web is decoded at, in pixels, which
/// bounds what it takes of the cache.
pub(super) const SIDE: u16 = 2048;

/// How long web-picture(8) may take: a little over the minute it gives its
/// own fetch, whose name lookup it cannot bound.
const PATIENCE: Duration = Duration::from_secs(70);

/// How often a fetch looks whether anyone still waits for it.
const LOOKS: Duration = Duration::from_millis(100);

/// The most bytes of an answer that are read: the line and the picture.
const ANSWER_MAX: u64 = BYTES_MAX + 32;

/// Why there are no bytes of a picture from the web.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WebFailure {
    /// The address, or one it redirects to, is not an `https` address.
    Address,
    /// The address leads to this computer or the network it is on.
    Local,
    /// The app's manifest asks for no `network.outbound`.
    Permission,
    /// No connection, or the server gave no picture.
    Unreachable,
}

/// What stands in for the network.
#[derive(Debug, Default)]
pub(crate) struct Given {
    /// The bytes a test gives for addresses.
    pub(super) pictures: HashMap<String, Vec<u8>>,
    /// The addresses that were asked for.
    #[cfg(any(test, feature = "testing"))]
    pub(super) asked: Vec<String>,
}

/// Where pictures from the web come from.
#[derive(Clone, Debug)]
pub(crate) enum Web {
    /// The bytes a test gave. Nothing reaches a network.
    Given(Arc<Mutex<Given>>),
    /// The network, with the rights of the app in `bundle`.
    Network { bundle: Option<PathBuf> },
}

impl Default for Web {
    fn default() -> Web {
        Web::Given(Arc::default())
    }
}

impl Web {
    /// Reads the bytes of the picture at `address`, on a blocking thread,
    /// and gives up as soon as `stop` says that nobody waits any more.
    pub(super) fn reader(&self, address: Arc<str>, stop: Arc<AtomicBool>) -> Reader {
        let web = self.clone();
        Box::new(move || {
            let got = match web {
                Web::Given(given) => checked(&address).and_then(|()| {
                    #[cfg_attr(not(any(test, feature = "testing")), expect(unused_mut))]
                    let mut given = given.lock().unwrap_or_else(PoisonError::into_inner);
                    #[cfg(any(test, feature = "testing"))]
                    given.asked.push(address.to_string());
                    let bytes = given.pictures.get(&*address).cloned();
                    bytes.ok_or(Failure::Web(WebFailure::Unreachable))
                }),
                Web::Network { bundle } => {
                    if may_reach(bundle.as_deref()) {
                        sent_for(program(), &address, &stop, PATIENCE)
                    } else {
                        Err(Failure::Web(WebFailure::Permission))
                    }
                }
            };
            if let Err(failure) = &got
                && !stop.load(Ordering::Relaxed)
            {
                told(&address, *failure);
            }
            got
        })
    }
}

/// Says in the log why a picture does not show, for whoever writes the app.
fn told(address: &str, failure: Failure) {
    let why = match failure {
        Failure::Web(WebFailure::Address) => "only https addresses are fetched",
        Failure::Web(WebFailure::Local) => "only addresses on the internet are fetched",
        Failure::Web(WebFailure::Permission) => {
            "the app's manifest asks for no network.outbound permission"
        }
        _ => "no picture came",
    };
    log::info(format_args!("picture {:?}: {why}", in_the_log(address)));
}

/// As much of `address` as the log says: what follows a `?` or a `#` often
/// names the reader or lets one in.
fn in_the_log(address: &str) -> String {
    let place = address.split(['?', '#']).next().unwrap_or_default();
    place.chars().take(200).collect()
}

/// Whether the app in `bundle` may connect. A program in no bundle is the
/// system's own, which the kernel holds to its own rights.
fn may_reach(bundle: Option<&Path>) -> bool {
    let Some(bundle) = bundle else { return true };
    std::fs::read_to_string(bundle.join("manifest.json"))
        .ok()
        .and_then(|text| manifest::bundle::from_json(&text).ok())
        .is_some_and(|manifest| manifest.permissions.get("network.outbound").is_some())
}

/// Whether `address` can be one that is fetched: web-picture(8) looks
/// closer.
fn plausible(address: &str) -> Result<(), Failure> {
    if address.len() > ADDRESS_MAX || !address.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Failure::Web(WebFailure::Address));
    }
    Ok(())
}

/// What the stand-in for the network refuses, as web-picture(8) does.
fn checked(address: &str) -> Result<(), Failure> {
    plausible(address)?;
    let rest =
        address.split_at_checked(8).filter(|(scheme, _)| scheme.eq_ignore_ascii_case("https://"));
    let host = rest.and_then(|(_, rest)| rest.split(['/', '?', '#']).next());
    match host {
        Some(host) if !host.is_empty() && !host.contains('@') => Ok(()),
        _ => Err(Failure::Web(WebFailure::Address)),
    }
}

/// The command that fetches: the system's web-picture(8).
#[cfg(target_os = "radix")]
fn program() -> Option<Command> {
    let mut command = Command::new("/system/commands/web-picture");
    command.env_clear().current_dir("/");
    Some(command)
}

/// The command that `dukovo preview` names on a developer's computer, which
/// keeps its environment: the computer's certificates may be named there.
#[cfg(all(not(target_os = "radix"), feature = "preview"))]
fn program() -> Option<Command> {
    let mut command = Command::new(std::env::var_os(dukui_host::report::WEB_PICTURE)?);
    command.arg("web-picture");
    Some(command)
}

#[cfg(all(not(target_os = "radix"), not(feature = "preview")))]
fn program() -> Option<Command> {
    None
}

/// The program as a running fetch: it ends with the value.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // One that is gone already is waited for all the same.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The bytes of the picture at `address`, as `command` answers within
/// `patience`, while `stop` does not say otherwise.
fn sent_for(
    command: Option<Command>,
    address: &str,
    stop: &AtomicBool,
    patience: Duration,
) -> Result<Vec<u8>, Failure> {
    plausible(address)?;
    let unreachable = Failure::Web(WebFailure::Unreachable);
    let Some(mut command) = command else {
        log::info(format_args!(
            "this computer has no web-picture: `dukovo preview` shows pictures from the web"
        ));
        return Err(unreachable);
    };
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut process = Running(command.spawn().map_err(|why| {
        log::info(format_args!("web-picture does not start: {why}"));
        unreachable
    })?);
    let (Some(mut to), Some(from)) = (process.0.stdin.take(), process.0.stdout.take()) else {
        return Err(unreachable);
    };
    // The line is shorter than a pipe holds, so this waits for nobody.
    to.write_all(format!("{address}\n").as_bytes()).map_err(|_| unreachable)?;
    drop(to);
    let (sender, answers) = mpsc::channel();
    let listen = move || {
        let mut answer = Vec::new();
        let read = from.take(ANSWER_MAX + 1).read_to_end(&mut answer);
        // A fetch that was given up hears nothing.
        let _ = sender.send(read.map(|_| answer));
    };
    thread::Builder::new().name("web-picture".into()).spawn(listen).map_err(|_| unreachable)?;
    let until = Instant::now() + patience;
    loop {
        match answers.recv_timeout(LOOKS) {
            Ok(answer) => return heard(answer.map_err(|_| unreachable)?),
            Err(mpsc::RecvTimeoutError::Timeout)
                if Instant::now() < until && !stop.load(Ordering::Relaxed) => {}
            Err(_) => return Err(unreachable),
        }
    }
}

/// What an answer of web-picture(8) says: `ok LENGTH` and so many bytes, or
/// why there are none. Anything else is no picture.
fn heard(mut answer: Vec<u8>) -> Result<Vec<u8>, Failure> {
    let unreachable = Failure::Web(WebFailure::Unreachable);
    let end = answer.iter().take(32).position(|&byte| byte == b'\n').ok_or(unreachable)?;
    let bytes = answer.split_off(end + 1);
    let word = &answer[..end];
    if let Some(length) = word.strip_prefix(b"ok ") {
        let length = std::str::from_utf8(length).ok().and_then(|text| text.parse::<u64>().ok());
        return match length {
            Some(length) if length > BYTES_MAX => Err(Failure::Image(ImageError::TooLarge)),
            Some(length) if length == bytes.len() as u64 => Ok(bytes),
            _ => Err(unreachable),
        };
    }
    Err(match word {
        b"address" => Failure::Web(WebFailure::Address),
        b"local" => Failure::Web(WebFailure::Local),
        b"too-large" => Failure::Image(ImageError::TooLarge),
        _ => unreachable,
    })
}

/// Whether `bytes` begin as a kind of picture that is taken from the web:
/// PNG, JPEG, GIF or WebP. A drawing that names other files is not.
pub(super) fn is_a_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// The picture whose file `bytes` are, decoded by file-worker(8), which
/// can reach nothing but the way back.
pub(super) fn decoded_apart(bytes: &[u8]) -> Result<Image, Failure> {
    static WORKERS: OnceLock<file_inside::Workers> = OnceLock::new();
    let file = File::from(MemoryFile::sealed_with([bytes]).map_err(|_| Failure::Unreadable)?);
    let pixels = WORKERS
        .get_or_init(file_inside::Workers::new)
        .picture(&file, "picture", u32::from(SIDE))
        .map_err(undecoded)?;
    let side = |side: u32| u16::try_from(side).map_err(|_| Failure::Image(ImageError::TooLarge));
    let (width, height) = (side(pixels.picture.width)?, side(pixels.picture.height)?);
    Image::new(width, height, pixels.bytes, Alpha::Premultiplied).map_err(Failure::Image)
}

/// Why file-worker(8) gave no picture. That none could be started, or none
/// answered in time, is no fault of the file, and may pass.
fn undecoded(why: Nothing) -> Failure {
    match why {
        Nothing::TooLarge => Failure::Image(ImageError::TooLarge),
        Nothing::Unknown => Failure::Image(ImageError::Unknown),
        Nothing::Busy | Nothing::Unread => {
            log::info(format_args!("a picture from the web waits for file-worker(8): {why:?}"));
            Failure::Unreadable
        }
        _ => Failure::Image(ImageError::Damaged),
    }
}

#[cfg(test)]
mod tests;
