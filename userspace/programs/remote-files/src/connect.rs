// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Connecting to a place on another computer: finding the computer, signing
//! in to it, and the files it then has.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use file_work::network::{Address, Kind, Secret, Share, Why};
use folder_server::{ANSWER_MAX, FileType, Files, KEEPS, ROOT, is_name};
use sftp::SftpFs;
use smb::{Account, Fault, Shown, SmbFs};

use crate::keys::Keys;
use crate::secrets::{Secrets, passphrase_of, password_of};
use crate::ssh::{self, LetIn, SshStream};
use crate::trouble::{Again, Trouble};

/// How long one address of a computer is tried, and how many are.
const TRY: Duration = Duration::from_secs(5);
const ADDRESSES_MAX: usize = 4;

/// How long a computer that did not take a name is asked whether it lets
/// guests in.
const GUESTS_WITHIN: Duration = Duration::from_secs(5);

/// How long the name that a computer was found by is the first that is looked
/// for: longer than somebody takes to type a password.
const FOUND_FOR: Duration = Duration::from_secs(60);

/// The way to a place, for the first time and each time after it was lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// The place ([`Address::place`]), with the name to sign in with if one
    /// is known.
    pub address: Address,
    /// Where the computer said it is.
    pub at: Option<IpAddr>,
    /// Whether to come as a guest: as nobody, or by the name that the address
    /// has, for which the computer has a guest's session.
    pub is_guest: bool,
}

/// What the person said for this one time.
#[derive(Clone, Debug, Default)]
pub struct Given<'a> {
    /// The password, which is not known otherwise yet.
    pub password: Option<&'a Secret>,
    /// The passphrase of the SSH key in this file.
    pub passphrase: Option<(&'a str, &'a Secret)>,
    /// The fingerprint of the key that is the computer's.
    pub host_key: Option<&'a str>,
    /// Whether the password or the passphrase let the person in. It is known
    /// to be right only then: a computer may ask for neither.
    pub is_right: Cell<bool>,
}

/// A place that was connected to.
pub struct Opened {
    /// Its files.
    pub files: Box<dyn Files>,
    /// How it is reached: `SMB 3.1.1`.
    pub protocol: String,
    /// Whether what is sent is encrypted.
    pub is_encrypted: bool,
    /// The names of the folder there that is the person's home, where an
    /// address without a folder leads.
    pub home: Vec<String>,
    /// What keeps the files from connecting again, once they tried.
    pub again: Again,
    /// Whether the computer took the person for a guest.
    pub is_guest: bool,
}

/// What connecting takes: whom for, and what they know.
#[derive(Clone)]
pub struct Connector {
    /// Whom the files are shown as belonging to.
    pub owner: folder_server::Who,
    /// Their passwords and keys.
    pub secrets: Secrets,
    /// The names that computers were found by.
    pub found: Found,
}

/// The name or address by which each computer was found last, and when. A
/// name server that does not answer takes seconds each time that it is asked,
/// and a computer that asks who comes is connected to a few times in a row.
#[derive(Clone, Default)]
pub struct Found(Arc<Mutex<BTreeMap<String, (String, Instant)>>>);

impl Found {
    /// The name that `host` was found by, not long before `now`.
    fn of(&self, host: &str, now: Instant) -> Option<String> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, (_, since)| now.saturating_duration_since(*since) < FOUND_FOR);
        all.get(host).map(|(name, _)| name.clone())
    }

    fn note(&self, host: &str, name: &str, now: Instant) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(host.to_owned(), (name.to_owned(), now));
    }
}

/// The names and addresses at which the computer `host` is looked for, in
/// order: the one that it was just `found` by, then its name, which may be
/// one that only the computer itself answers to if it has no domain, then
/// where it was once `seen`, which may be another's by now.
fn names(host: &str, seen: Option<IpAddr>, found: Option<&str>) -> Vec<String> {
    let mut names = vec![host.to_owned()];
    if !host.contains(['.', ':']) {
        names.push(format!("{host}.local"));
    }
    names.extend(seen.map(|at| at.to_string()));
    if let Some(at) = names.iter().position(|name| Some(name.as_str()) == found) {
        names[..=at].rotate_right(1);
    }
    names
}

/// The first addresses of `name`, if the name servers give them by `until`.
/// They have no time limit of their own to be set here, so a thread waits for
/// them, and ends with their answer.
fn addresses(name: &str, port: u16, until: Instant) -> Vec<SocketAddr> {
    let (told, heard) = channel();
    let name = name.to_owned();
    thread::spawn(move || {
        let found = (name.as_str(), port).to_socket_addrs();
        let found: Vec<_> = found.into_iter().flatten().take(ADDRESSES_MAX).collect();
        // Nobody waits for it any more if it comes too late.
        let _ = told.send(found);
    });
    heard.recv_timeout(left(until)).unwrap_or_default()
}

fn left(until: Instant) -> Duration {
    until.saturating_duration_since(Instant::now())
}

/// A name to sign in to Windows with, and the domain it is of, from
/// `DOMAIN\name`. A name with an `@` has its domain in itself.
fn split_domain(user: &str) -> (&str, &str) {
    user.split_once('\\').map_or(("", user), |(domain, user)| (domain, user))
}

/// Whether a share of this name can be a folder beside the others: the name
/// is what another computer says.
fn can_be_shown(share: &str) -> bool {
    is_name(OsStr::new(share)) && !share.chars().any(char::is_control)
}

/// What the trouble with a server of SMB is.
fn smb_trouble(fault: &Fault, is_guest: bool) -> Trouble {
    use smb::ErrorKind;
    // A guest that is not let in may be somebody.
    if fault.is_refused() {
        return Trouble::SignIn { is_wrong: !is_guest };
    }
    match (fault, fault.kind()) {
        (Fault::SignIn { .. }, Some(ErrorKind::AccessDenied)) => {
            Trouble::SignIn { is_wrong: !is_guest }
        }
        (_, Some(ErrorKind::AccessDenied)) if is_guest => Trouble::SignIn { is_wrong: false },
        (_, Some(ErrorKind::AccessDenied)) => Trouble::Failed(Why::Refused),
        (_, Some(ErrorKind::NotFound)) => Trouble::Failed(Why::NoFolder),
        // It was just reached, and hung up at the first word: it is asked for
        // version 2 or later.
        (Fault::SignIn { .. }, Some(ErrorKind::ConnectionLost)) => Trouble::Failed(Why::TooOld),
        _ if fault.is_lost() => Trouble::Failed(Why::NoAnswer),
        _ => Trouble::other(fault),
    }
}

impl Connector {
    /// Finds the computer that `way` leads to and connects to it, by `until`.
    /// Gives the name or address by which it was found.
    fn reach(&self, way: &Way, until: Instant) -> Result<(TcpStream, String), Why> {
        let address = &way.address;
        let port = address.port.unwrap_or(address.kind.port());
        let before = self.found.of(&address.host, Instant::now());
        let mut why = Why::NoComputer;
        for name in names(&address.host, way.at, before.as_deref()) {
            let found = addresses(&name, port, until);
            if left(until).is_zero() {
                return Err(Why::NoAnswer);
            }
            for at in found {
                let within = left(until).min(TRY);
                if within.is_zero() {
                    return Err(Why::NoAnswer);
                }
                match TcpStream::connect_timeout(&at, within) {
                    Ok(stream) => {
                        self.found.note(&address.host, &name, Instant::now());
                        return Ok((stream, name));
                    }
                    Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                        why = Why::NotOffered;
                    }
                    Err(_) if why == Why::NoComputer => why = Why::NoAnswer,
                    Err(_) => {}
                }
            }
        }
        Err(why)
    }

    /// Connects to the place that `way` leads to, in [`ANSWER_MAX`].
    ///
    /// # Errors
    ///
    /// What the computer or the person has to say first, or why it fails.
    pub fn open(&self, way: &Way, given: &Given<'_>) -> Result<Opened, Trouble> {
        let until = Instant::now() + ANSWER_MAX;
        let seen_at = way.address.path().map(PathBuf::from);
        match way.address.kind {
            Kind::Smb => {
                let account = self.account(way, given, until)?;
                let share = way.address.folder.first().ok_or(Trouble::Failed(Why::NoFolder))?;
                let share = smb::Share::connect(&account, share, left(until))
                    .map_err(|fault| smb_trouble(&fault, way.is_guest))?;
                let is_guest = share.is_guest();
                given.is_right.set(!is_guest);
                let (protocol, is_encrypted) = (share.protocol(), share.is_encrypted());
                let (uid, gid) = (self.owner.uid, self.owner.gid);
                let shown = Shown { uid, gid, file_mode: 0o600, dir_mode: 0o700 };
                let files = SmbFs::new(share, "", shown, false, KEEPS);
                let files = files.seen_at(seen_at.unwrap_or_default());
                let (files, again) = (Box::new(files), Again::default());
                Ok(Opened { files, protocol, is_encrypted, home: Vec::new(), again, is_guest })
            }
            Kind::Nfs => {
                let (stream, _) = self.reach(way, until).map_err(Trouble::Failed)?;
                let addr = stream.peer_addr().map(|at| at.ip()).ok();
                drop(stream);
                let host = way.address.host.clone();
                let target = nfs::Target { host, port: way.address.port, names: Vec::new() };
                let options = nfs::Options {
                    addr,
                    within: Some(ANSWER_MAX),
                    begins_within: Some(left(until)),
                    hard: false,
                    ..Default::default()
                };
                let connected = nfs::connect(&target, &options, &nfs::caller());
                let (client, root) = connected.map_err(|error| {
                    Trouble::Failed(match error {
                        nfs::ConnectError::Unreachable(_) => Why::NoAnswer,
                        nfs::ConnectError::Refused(_) => Why::OnlyAdministrators,
                        nfs::ConnectError::Failed(why) => Why::Other(why),
                    })
                })?;
                let protocol = format!("NFS 4.{}", client.minor());
                let files = nfs::NfsFs::new(client, &root, false, KEEPS);
                let files = files.seen_at(seen_at.unwrap_or_default(), &target);
                let (files, again) = (Box::new(files), Again::default());
                let (is_encrypted, home, is_guest) = (false, Vec::new(), false);
                Ok(Opened { files, protocol, is_encrypted, home, again, is_guest })
            }
            Kind::Sftp => {
                let first = Some(self.ssh(way, given, until)?);
                let again = Again::default();
                let (connector, way) = (self.clone(), way.clone());
                let way = Ssh { connector, way, first, again: again.clone() };
                let files = SftpFs::new(way, "/".into(), self.owner, KEEPS, until);
                let files = files.map_err(Trouble::of)?.seen_at(seen_at.unwrap_or_default());
                let home = files.home().iter().filter(|name| *name != OsStr::new("/"));
                let home = home.map(|name| name.to_str().map(str::to_owned));
                // A home whose name is no text is reached from the top.
                let home = home.collect::<Option<_>>().unwrap_or_default();
                let protocol = "SFTP".into();
                let files = Box::new(files);
                Ok(Opened { files, protocol, is_encrypted: true, home, again, is_guest: false })
            }
        }
    }

    /// Who signs in to a server of SMB, and where it is.
    fn account(&self, way: &Way, given: &Given<'_>, until: Instant) -> Result<Account, Trouble> {
        let (_, name) = self.reach(way, until).map_err(Trouble::Failed)?;
        let host = if name.contains(':') { format!("[{name}]") } else { name };
        let addr = format!("{host}:{}", way.address.port.unwrap_or(Kind::Smb.port()));
        if way.is_guest {
            let user = way.address.user.clone().unwrap_or_default();
            let password = self.password(way, given).filter(|_| !user.is_empty());
            let password = password.map_or_default(|password| password.0);
            return Ok(Account { addr, user, password, domain: String::new() });
        }
        let user = way.address.user.as_deref().ok_or(Trouble::SignIn { is_wrong: false })?;
        let password = self.password(way, given).ok_or(Trouble::SignIn { is_wrong: false })?;
        let (domain, user) = split_domain(user);
        Ok(Account { addr, user: user.into(), password: password.0, domain: domain.into() })
    }

    fn password(&self, way: &Way, given: &Given<'_>) -> Option<Secret> {
        given.password.cloned().or_else(|| self.secrets.get(&password_of(&way.address)))
    }

    /// Connects to the computer's SFTP server.
    fn ssh(&self, way: &Way, given: &Given<'_>, until: Instant) -> Result<SshStream, Trouble> {
        let address = &way.address;
        let user = address.user.as_deref().ok_or(Trouble::SignIn { is_wrong: false })?;
        let (stream, _) = self.reach(way, until).map_err(Trouble::Failed)?;
        let mut keys = self.secrets.authd().keys(until).map_err(Trouble::other)?;
        let passphrase = |file: &str| match given.passphrase {
            Some((given, passphrase)) if given == file => Some(passphrase.clone()),
            _ => self.secrets.get(&passphrase_of(file)),
        };
        let password = self.password(way, given);
        let who = ssh::Who {
            user,
            password: password.as_ref(),
            has_typed: given.password.is_some(),
            passphrase: &passphrase,
            trusted: given.host_key,
        };
        let (stream, by) = ssh::connect(stream, &address.known_name(), &who, &mut keys, until)?;
        given.is_right.set(match by {
            LetIn::Freely => false,
            LetIn::ByPassword => given.password.is_some(),
            LetIn::ByPassphrase(file) => given.passphrase.is_some_and(|(given, _)| given == file),
        });
        Ok(stream)
    }

    /// What the computer that `way` leads to shares. All that one of NFS or
    /// SFTP has is one place.
    ///
    /// # Errors
    ///
    /// As [`Connector::open`]'s.
    pub fn shares(&self, way: &Way, given: &Given<'_>) -> Result<Vec<Share>, Trouble> {
        let until = Instant::now() + ANSWER_MAX;
        if way.address.kind != Kind::Smb {
            let (name, note) = (way.address.server(), String::new());
            self.reach(way, until).map_err(Trouble::Failed)?;
            return Ok(vec![Share { address: way.address.clone(), name, note }]);
        }
        let account = self.account(way, given, until)?;
        let shares = smb::shares(&account, left(until))
            .map_err(|fault| smb_trouble(&fault, way.is_guest))?;
        given.is_right.set(true);
        let share = |share: smb::ShareInfo| {
            let address = Address { folder: vec![share.name.clone()], ..way.address.clone() };
            Share { address, name: share.name, note: share.comment }
        };
        Ok(shares.into_iter().filter(|share| can_be_shown(&share.name)).map(share).collect())
    }

    /// Whether the computer lets guests in. Only SMB has them.
    #[must_use]
    pub fn takes_guests(&self, way: &Way) -> bool {
        if way.address.kind != Kind::Smb {
            return false;
        }
        let mut way = Way { is_guest: true, ..way.clone() };
        // As nobody: the name may have a password.
        way.address.user = None;
        let until = Instant::now() + GUESTS_WITHIN;
        let Ok(account) = self.account(&way, &Given::default(), until) else { return false };
        match way.address.folder.first() {
            Some(share) => smb::Share::connect(&account, share, left(until)).is_ok(),
            None => smb::shares(&account, left(until)).is_ok(),
        }
    }
}

/// The way to an SFTP server, whose first connection is made already.
struct Ssh {
    connector: Connector,
    way: Way,
    first: Option<SshStream>,
    again: Again,
}

impl sftp::Server for Ssh {
    type Stream = SshStream;

    fn connect(&mut self, until: Instant) -> Result<SshStream, folder_server::Errno> {
        if let Some(first) = self.first.take() {
            return Ok(first);
        }
        let connected = self.connector.ssh(&self.way, &Given::default(), until);
        self.again.note(connected.as_ref().err().cloned());
        connected.map_err(|trouble| trouble.errno())
    }
}

impl Keys for Box<dyn Keys + Send> {
    fn ask(&mut self, ask: crate::keys::Ask) -> Result<crate::keys::Say, String> {
        (**self).ask(ask)
    }
}

/// Looks whether the folder at `names` is there and lets the person in.
///
/// # Errors
///
/// Why it is not, or does not.
pub fn look_for(
    opened: &mut Opened,
    who: folder_server::Who,
    kind: Kind,
    names: &[String],
) -> Result<(), Trouble> {
    let files = &mut *opened.files;
    let mut held = Vec::new();
    let mut looked = Ok(());
    let mut at = ROOT;
    for name in names {
        match files.look_up(who, at, OsStr::new(name)) {
            Ok(found) => {
                held.push(found.ino);
                at = found.ino;
                // A link leads elsewhere, which opening it finds out.
                if found.kind == FileType::Symlink {
                    break;
                }
                if found.kind != FileType::Directory {
                    looked = Err(libc::ENOTDIR);
                }
            }
            Err(error) => looked = Err(error),
        }
        if looked.is_err() {
            break;
        }
    }
    if names.is_empty() || looked.is_ok() {
        looked = files.attributes(who, at).map(drop);
    }
    held.into_iter().for_each(|node| files.forget(node, 1));
    looked.map_err(|error| match error {
        // An export that only ports below 1024 are let into.
        libc::EPERM if kind == Kind::Nfs => Trouble::Failed(Why::OnlyAdministrators),
        error => Trouble::of(error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_is_looked_for_by_each_name_and_first_by_the_one_that_found_it() {
        let seen = Some(IpAddr::from([10, 0, 0, 7]));
        assert_eq!(names("nas", seen, None), ["nas", "nas.local", "10.0.0.7"]);
        assert_eq!(names("nas", seen, Some("nas")), ["nas", "nas.local", "10.0.0.7"]);
        assert_eq!(names("nas", seen, Some("nas.local")), ["nas.local", "nas", "10.0.0.7"]);
        assert_eq!(names("nas", seen, Some("10.0.0.7")), ["10.0.0.7", "nas", "nas.local"]);
        // It is elsewhere now: an address that is no longer its own is not tried.
        assert_eq!(names("nas", None, Some("10.0.0.7")), ["nas", "nas.local"]);
        assert_eq!(names("nas.example.org", None, None), ["nas.example.org"]);
        assert_eq!(names("fe80::1", None, None), ["fe80::1"]);
    }

    #[test]
    fn a_share_is_a_folder_only_by_a_name_that_is_one() {
        assert!(["media", "Dana's files", "C$", "..."].into_iter().all(can_be_shown));
        assert!(!["", "..", "a/b", "a\0", "a\x1b[2J"].into_iter().any(can_be_shown));
    }

    #[test]
    fn a_name_that_no_server_answers_for_is_waited_for_in_time() {
        let local = addresses("127.0.0.1", 445, Instant::now() + ANSWER_MAX);
        assert_eq!(local, [SocketAddr::from(([127, 0, 0, 1], 445))]);
        assert!(addresses("127.0.0.1", 445, Instant::now()).len() <= 1, "it does not wait");
    }

    #[test]
    fn the_name_that_found_a_computer_is_known_for_a_minute() {
        let found = Found::default();
        let now = Instant::now();
        found.note("nas", "nas.local", now);
        found.note("box", "box", now + FOUND_FOR / 2);
        assert_eq!(found.of("nas", now + FOUND_FOR / 2).as_deref(), Some("nas.local"));
        assert_eq!(found.of("nas", now + FOUND_FOR), None);
        assert_eq!(found.of("box", now + FOUND_FOR).as_deref(), Some("box"));
        assert_eq!(found.0.lock().unwrap().len(), 1, "what is old is not kept");
    }
}
