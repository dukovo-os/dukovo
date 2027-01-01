// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! encrypt(8)'s security keys (ADR 0990): has a key make a credential for
//! the system's disks or another LUKS2 volume, and a keyslot that opens with
//! the secret it derives; lists and removes them; and opens a volume with
//! one for unlock(8). The token is `root_encryption::fido`'s, which Linux
//! reads as well; asking at the start is unlock-root(8)'s.
//!
//! keysd(8) speaks to the key, and counts its PIN's tries. Nothing is written
//! before the key gave the same secret twice, and the passphrases stay.
//!
//! When a key that was added does not open a disk, `encrypt status` says
//! whether the disk's header still has it, and `journal keysd` what the key
//! answered.

use std::io::{self, Write as _};

use keysd::client::Client;
use keysd::protocol::{Done, Line, No, Person, PinState, Request, Why};
use luks::{Secret, Store, Volume, VolumeKey};
use root_encryption::fido::{self, Check, Fido, RP, SALT};
use root_encryption::members;
use root_encryption::tokens::Token;
use security_key::Error;
use serde::Serialize;
use zeroize::Zeroizing;

use super::disks::{self, Disks, add_to_all};
use super::key_servers::now;
use super::system::{self, SYSTEM};
use super::{Options, header, name_of, open, opened_by, refuse_in_use};
use crate::prompt::{self, Answer};
use crate::sysupdate::place;
use crate::unlock;
use crate::util::{self, Fail, fail};

/// What a proof would be of: the secret is all that counts here, so this is
/// what systemd has a key sign, too.
const NO_CHALLENGE: [u8; 32] = [0; 32];

const PLUG_IN: &str = "Plug in your security key.";

/// `encrypt security-key add|remove [DEVICE]`.
pub(super) fn run(what: &str, device: &str, options: &Options) -> Result<i32, Fail> {
    match (what, device) {
        ("add", SYSTEM) => add_system(options),
        ("remove", SYSTEM) => remove_system(options),
        (_, device) if system::is_the_systems(device) => Err(fail(format!(
            "{device} is the system's disk: leave the device out, which changes all of its disks"
        ))),
        ("add", device) => add_device(device, options),
        (_, device) => remove_device(device, options),
    }
}

/// Where the person is asked and told: the terminal, or a test's.
trait Desk {
    /// The PIN of the security key.
    fn pin(&mut self) -> Result<Zeroizing<String>, Fail>;
    fn say(&mut self, words: &str);
}

struct Terminal;

impl Desk for Terminal {
    fn pin(&mut self) -> Result<Zeroizing<String>, Fail> {
        let typed = match prompt::ask("Security key PIN: ", false)? {
            Answer::Line(line) => Zeroizing::new(line),
            Answer::Stopped => return Err(fail("no PIN was given".into())),
        };
        let pin = std::str::from_utf8(&typed).map_err(|_| fail("the PIN is not text".into()))?;
        if pin.is_empty() {
            return Err(fail("no PIN was given".into()));
        }
        Ok(Zeroizing::new(pin.to_owned()))
    }

    fn say(&mut self, words: &str) {
        // Whoever closed it does not want to know.
        let _ = writeln!(io::stderr(), "{words}");
    }
}

/// A security key at work for a person at a [`Desk`].
struct Asking<'a> {
    keysd: Client,
    desk: &'a mut dyn Desk,
    /// How the key checks the person, once that is known.
    person: Person,
}

impl<'a> Asking<'a> {
    /// Asks the person for the PIN, unless the fingerprint reader of the key
    /// is to check them.
    fn begin(keysd: Client, desk: &'a mut dyn Desk, finger: bool) -> Result<Asking<'a>, Fail> {
        let person = if finger { Person::Finger } else { Person::Pin(desk.pin()?) };
        Ok(Asking { keysd, desk, person })
    }

    /// Has the key do `request`, and says `touch` when it waits for that. A
    /// wrong PIN is asked for again, which the key's tries limit, and a PIN
    /// after a finger that the key does not take.
    fn ask(&mut self, touch: &str, request: impl Fn(Person) -> Request) -> Result<Done, Fail> {
        loop {
            let desk = &mut *self.desk;
            let done = self.keysd.ask(&request(self.person.clone()), &mut |line| match line {
                Line::Insert => desk.say(PLUG_IN),
                Line::Touch => desk.say(touch),
                _ => {}
            });
            let No { why, words } = match done {
                Ok(done) => return Ok(done),
                Err(no) => no,
            };
            let again = match self.person {
                Person::Pin(_) => why == Why::PinWrong,
                Person::Finger => why == Why::PinNeeded,
            };
            if !again {
                return Err(fail(words));
            }
            self.desk.say(&words);
            self.person = Person::Pin(self.desk.pin()?);
        }
    }

    /// The secret that the key derives from `salt` for one of `allow`.
    fn secret(
        &mut self,
        touch: &str,
        salt: [u8; SALT],
        allow: &[Vec<u8>],
    ) -> Result<Zeroizing<Vec<u8>>, Fail> {
        match self.assert(touch, Some(salt), allow)?.secret {
            Some(secret) if is_secret(&secret) => Ok(secret),
            _ => Err(fail(Error::NoSecrets.to_string())),
        }
    }

    fn assert(
        &mut self,
        touch: &str,
        salt: Option<[u8; SALT]>,
        allow: &[Vec<u8>],
    ) -> Result<Given, Fail> {
        let request = |person| Request::Assert {
            rp: RP.to_owned(),
            hash: NO_CHALLENGE,
            person,
            salt,
            allow: allow.to_vec(),
        };
        match self.ask(touch, request)? {
            Done::Asserted { credential, secret, .. } if allow.contains(&credential) => {
                Ok(Given { credential, secret })
            }
            _ => Err(fail("the security key answered for another one".into())),
        }
    }
}

/// What a key gave for one of its credentials.
struct Given {
    credential: Vec<u8>,
    secret: Option<Zeroizing<Vec<u8>>>,
}

/// Whether `secret` can be what a key derived: a broken key's, all one
/// byte, would open the disk to whoever guesses that.
fn is_secret(secret: &[u8]) -> bool {
    secret.len() == SALT && secret.iter().any(|byte| *byte != secret[0])
}

/// Looks at what is plugged in before anybody types a PIN for it, and has the
/// person plug in a key if none is. Whether the key's fingerprint reader
/// knows a finger.
///
/// # Errors
///
/// If the key that is there cannot do its part.
fn look(keysd: &mut Client, desk: &mut dyn Desk) -> Result<Option<bool>, Fail> {
    let lines = keysd.lines(&Request::List).map_err(|no| fail(no.words))?;
    let mut keys = lines.iter().filter_map(|line| match line {
        Line::Fido { pin, finger, .. } => Some((*pin, *finger)),
        _ => None,
    });
    let first = keys.next();
    if keys.next().is_some() {
        return Err(fail(
            "more than one security key is plugged in: unplug all but the one that you want".into(),
        ));
    }
    match first {
        Some((PinState::Unset, _)) => Err(fail(Error::PinNotSet.to_string())),
        Some((PinState::Blocked, _)) => Err(fail(Error::PinBlocked.to_string())),
        Some((PinState::Never, _)) => Err(fail(Error::Unsupported.to_string())),
        Some((PinState::Set, finger)) => Ok(Some(finger)),
        None => {
            desk.say(PLUG_IN);
            Ok(None)
        }
    }
}

/// A credential that opens a disk, and the passphrase that its secret is.
struct Enrolled {
    fido: Fido,
    secret: Zeroizing<String>,
}

/// Has a security key make a credential for the volumes that have those of
/// `held`, and give its secret twice. `volume` is their name and UUID for
/// the key. Nothing of the volumes is changed here.
fn enroll(
    mut keysd: Client,
    desk: &mut dyn Desk,
    held: &[Fido],
    volume: (&str, &str),
    finger: bool,
) -> Result<Enrolled, Fail> {
    if look(&mut keysd, desk)? == Some(false) && finger {
        return Err(fail(
            "the fingerprint reader of this security key knows no finger, or it has none: leave \
             --finger out, and its PIN is asked for"
                .into(),
        ));
    }
    desk.say(
        "Your security key has to be touched three times: to make a credential, to give its \
         secret, and to show that the secret stays the same. Touch it each time it blinks.",
    );
    let mut asking = Asking::begin(keysd, desk, finger)?;
    let usable: Vec<&Fido> = held.iter().filter(|fido| fido.check().is_some()).collect();
    let made =
        asking.ask("Touch your security key when it blinks (1 of 3).", |person| Request::Make {
            rp: RP.to_owned(),
            user: (volume.1.as_bytes().to_vec(), volume.0.to_owned()),
            hash: NO_CHALLENGE,
            person,
            exclude: usable.iter().map(|fido| fido.credential.clone()).collect(),
        })?;
    let Done::Made { credential, secrets: true, .. } = made else {
        return Err(fail(Error::NoSecrets.to_string()));
    };
    // One salt for all keys, so that one touch serves whichever is there
    // (`open_by_key`). Each credential makes a secret of its own of it.
    let salt = match usable.first() {
        Some(fido) => fido.salt,
        None => sysapi::random::bytes().map_err(|err| fail(format!("no random number: {err}")))?,
    };
    let allow = [credential.clone()];
    let first = asking.secret("Touch your security key when it blinks (2 of 3).", salt, &allow)?;
    let second = asking.secret("Touch your security key when it blinks (3 of 3).", salt, &allow)?;
    if first != second {
        return Err(fail(
            "the security key gave two different secrets: it was not added. Use another key".into(),
        ));
    }
    let added = Some(now());
    let fido = Fido { credential, salt, pin: !finger, touch: true, finger, added };
    let token = Token::SecurityKey(0, Box::new(fido.clone()));
    if Token::read(&token.write()).as_ref() != Some(&token) {
        return Err(fail("the security key gave a credential that no disk can hold".into()));
    }
    Ok(Enrolled { fido, secret: fido::passphrase(&first) })
}

fn connect() -> Result<Client, Fail> {
    Client::connect().map_err(|err| {
        fail(format!(
            "the service for security keys does not answer: {}; `journal keysd` says more",
            util::strip_os_error(&err)
        ))
    })
}

/// How the person is checked, in the sentences that say how to open a disk.
fn and_what(finger: bool) -> &'static str {
    if finger { "a fingerprint or its PIN" } else { "its PIN" }
}

fn add_system(options: &Options) -> Result<i32, Fail> {
    if !disks::is_encrypted(&place::root()?) {
        return Err(fail(
            "the system's disk is not encrypted: `encrypt system` encrypts it first".into(),
        ));
    }
    let keysd = connect()?;
    let (root, mut disks) = system::open_disks(options)?;
    let held = fido::keys(disks.members.iter().map(|member| &member.volume));
    let volume = ("the system's disk", root.uuid.as_str());
    let Enrolled { fido, secret } = enroll(keysd, &mut Terminal, &held, volume, options.finger)?;
    let token = |keyslot| Token::SecurityKey(keyslot, Box::new(fido.clone()));
    add_to_all(&mut disks.members, secret.as_bytes(), token)?;
    writeln!(
        io::stdout(),
        "From the next start on, this security key and {} open the system's disk. The passphrase \
         and the recovery key still open it.",
        and_what(fido.finger)
    )?;
    Ok(0)
}

fn add_device(device: &str, options: &Options) -> Result<i32, Fail> {
    let opened = open(device, true)?;
    refuse_in_use(&opened, true)?;
    let before = header(&opened)?;
    let name = name_of(&opened);
    let keysd = connect()?;
    let file = options.passphrase_file.as_deref();
    let question = format!("Passphrase that opens {name}: ");
    let (key, _) = opened_by(&opened, &before, file, &question)?;
    let held = fido::keys([&before]);
    let volume = (name, before.uuid());
    let Enrolled { fido, secret } = enroll(keysd, &mut Terminal, &held, volume, options.finger)?;
    // Another program may have taken or changed it while the key was asked.
    refuse_in_use(&opened, true)?;
    let mut now = header(&opened)?;
    if now.uuid() != before.uuid() {
        return Err(fail(format!("{name} holds another volume now: nothing was changed")));
    }
    let finger = fido.finger;
    let token = |keyslot| Token::SecurityKey(keyslot, Box::new(fido));
    members::add_with(&mut now, &opened.file, &key, secret.as_bytes(), token)
        .map_err(|err| fail(format!("{name}: {err}")))?;
    writeln!(
        io::stdout(),
        "`unlock {name}` opens it with this security key and {}. Its passphrase still opens it.",
        and_what(finger)
    )?;
    Ok(0)
}

/// The one of `held`, the security keys of `what`, that `--number` names.
fn chosen(held: Vec<Fido>, number: Option<usize>, what: &str) -> Result<Fido, Fail> {
    let count = held.len();
    let at = match (count, number) {
        (0, _) => return Err(fail(format!("no security key opens {what}"))),
        (1, None) => 0,
        (_, None) => {
            return Err(fail(format!(
                "{count} security keys open {what}: say which with --number N, as `encrypt \
                 status` lists them"
            )));
        }
        (_, Some(number)) => number.wrapping_sub(1),
    };
    held.into_iter().nth(at).ok_or_else(|| {
        fail(format!("{what} has {count} security keys: --number is one from 1 to {count}"))
    })
}

fn is_it(fido: &Fido) -> impl Fn(&Token) -> bool + '_ {
    move |token| matches!(token, Token::SecurityKey(_, other) if **other == *fido)
}

fn remove_system(options: &Options) -> Result<i32, Fail> {
    let root = place::root()?;
    if !disks::is_encrypted(&root) {
        return Err(fail("the system's disk is not encrypted".into()));
    }
    let mut disks = Disks::of(&root).map_err(fail)?;
    let held = fido::keys(disks.members.iter().map(|member| &member.volume));
    let fido = chosen(held, options.number, "the system's disk")?;
    for member in &mut disks.members {
        member.remove(is_it(&fido)).map_err(|err| fail(format!("{}: {err}", member.name)))?;
    }
    writeln!(io::stdout(), "That security key does not open the system's disk any more.")?;
    Ok(0)
}

fn remove_device(device: &str, options: &Options) -> Result<i32, Fail> {
    let opened = open(device, true)?;
    refuse_in_use(&opened, true)?;
    let mut volume = header(&opened)?;
    let name = name_of(&opened);
    let fido = chosen(fido::keys([&volume]), options.number, name)?;
    let file = options.passphrase_file.as_deref();
    let question = format!("Passphrase that opens {name}: ");
    // Only somebody who can open it takes a way to open it away.
    opened_by(&opened, &volume, file, &question)?;
    members::remove_with(&mut volume, &opened.file, is_it(&fido))
        .map_err(|err| fail(format!("{name}: {err}")))?;
    writeln!(io::stdout(), "That security key does not open {name} any more.")?;
    Ok(0)
}

/// A security key as `encrypt status` lists it.
#[derive(Serialize)]
pub(super) struct Listed {
    /// What `encrypt security-key remove --number` takes.
    pub number: usize,
    /// When it was added, in seconds since 1970; `null` if Linux added it.
    pub added: Option<u64>,
    /// How it checks the person: `pin` or `finger`. `null` if it checks
    /// nobody, and is not used.
    pub check: Option<&'static str>,
}

/// The security keys in the headers `volumes`.
pub(super) fn listed<'a>(volumes: impl IntoIterator<Item = &'a Volume>) -> Vec<Listed> {
    let keys = fido::keys(volumes).into_iter().enumerate();
    keys.map(|(at, fido)| Listed {
        number: at + 1,
        added: fido.added,
        check: fido.check().map(|check| match check {
            Check::Pin => "pin",
            Check::Finger => "finger",
        }),
    })
    .collect()
}

/// `key` in the line that `encrypt status` has for it.
pub(super) fn line(key: &Listed) -> String {
    let added = match key.added.and_then(|at| i64::try_from(at).ok()) {
        Some(at) => format!("added {}", util::local_time(at, "%Y-%m-%d")),
        None => "added by Linux".to_owned(),
    };
    let check = match key.check {
        Some("finger") => "opens it with a fingerprint or its PIN",
        Some(_) => "opens it with its PIN",
        None => "not used, as it asks for no PIN: remove it and add it again",
    };
    format!("number {}, {added}, {check}", key.number)
}

/// Whether a security key opens `volume`.
pub(crate) fn has_key(volume: &Volume) -> bool {
    fido::keys([volume]).iter().any(|fido| fido.check().is_some())
}

/// Opens `volume` on `device` with a security key that is plugged in, for
/// unlock(8).
///
/// # Errors
///
/// A sentence for the person.
pub(crate) fn open_by_key(volume: &Volume, device: &impl Store) -> Result<VolumeKey, Fail> {
    open_with(connect()?, &mut Terminal, volume, device)
}

fn open_with(
    mut keysd: Client,
    desk: &mut dyn Desk,
    volume: &Volume,
    device: &impl Store,
) -> Result<VolumeKey, Fail> {
    let mut keys = fido::keys([volume]);
    keys.retain(|fido| fido.check().is_some());
    let reads_fingers = look(&mut keysd, desk)? == Some(true);
    let finger = reads_fingers && keys.iter().all(|fido| fido.check() == Some(Check::Finger));
    let mut asking = Asking::begin(keysd, desk, finger)?;
    let allow: Vec<Vec<u8>> = keys.iter().map(|fido| fido.credential.clone()).collect();
    let first = keys.first().ok_or_else(|| fail("no security key opens it".into()))?;
    let secret = if keys.iter().all(|fido| fido.salt == first.salt) {
        asking.secret("Touch your security key when it blinks.", first.salt, &allow)?
    } else {
        // Linux gives each key a salt of its own, so which key this is has
        // to be known before its secret is asked for.
        let Given { credential, .. } =
            asking.assert("Touch your security key when it blinks (1 of 2).", None, &allow)?;
        let salt = keys.iter().find(|fido| fido.credential == credential).map(|fido| fido.salt);
        let salt = salt.unwrap_or(first.salt);
        let touch = "Touch your security key when it blinks (2 of 2).";
        asking.secret(touch, salt, &[credential])?
    };
    let passphrase = fido::passphrase(&secret);
    let opened = volume.open(device, Secret::Random(passphrase.as_bytes()), unlock::memory_kib());
    opened.map(|(key, _)| key).map_err(|err| match err {
        luks::Error::WrongSecret => {
            fail("the secret of this security key does not open it: use the passphrase".into())
        }
        err => fail(err.to_string()),
    })
}

#[cfg(test)]
mod tests;
