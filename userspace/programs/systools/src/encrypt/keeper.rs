// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service `encryption` (encrypt(8)), which alone holds the system's
//! disks and the TPM for what goes on without a person: it encrypts a root
//! in place (ADR 0982), and seals the TPM's secrets anew when an update or
//! Secure Boot's keys change what starts the computer (ADR 0979), which
//! the programs that change it ask for on its socket.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use luks::Volume;
use root_encryption::members::{Member, UNLOCKED};
use root_encryption::tokens::Token;
use root_encryption::{Lock, convert};
use serde::{Deserialize, Serialize};
use sysapi::deadline::Deadline;

use super::disks::{self, Disks};
use super::key_servers;
use crate::sysupdate::place::{self, Root};
use crate::util::{self, Fail, failed};
use crate::{diskhealth, notifyd, probe};

/// The socket the service is asked on, in a folder for the system alone: `follow` and a line's end, answered with
/// [`DONE`] or why not.
const SOCKET: &str = "/system/live/encryption/control";
/// How far an encryption in place is ([`Progress`]).
pub(super) const PROGRESS: &str = "/system/live/encryption/progress";

const FOLLOW: &str = "follow";
const DONE: &str = "done";

/// How long an answer is waited for: a seal takes a slow TPM seconds, and a
/// start has up to six.
const ANSWERS: Duration = Duration::from_secs(120);
/// How long the service waits for a request on an open connection.
const ASKS: Duration = Duration::from_secs(5);

/// When the key servers are first asked after a start, and then.
const SOON: Duration = Duration::from_secs(20);
const DAY: Duration = Duration::from_hours(24);

/// How long the system has its disk to itself after a start.
const AFTER_START: Duration = Duration::from_secs(60);
/// How often the progress is written.
const TELLS: Duration = Duration::from_secs(2);
/// What a step encrypts, on a solid-state disk and on one that spins,
/// whose head a longer step moves less often.
const STEP: u64 = 4 << 20;
const SPINNING_STEP: u64 = 16 << 20;

/// How far the encryption of the root in place is.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Progress {
    /// The bytes still to encrypt, of all the root's disks.
    pub left: u64,
    /// All there were.
    pub all: u64,
    /// About how many seconds are left, once that can be said.
    pub seconds_left: Option<u64>,
    /// Why it stopped until the next start, if it did.
    pub stopped: Option<String>,
}

/// Has the TPM's secrets sealed to what starts the computer from now on;
/// for the programs that changed it. Gives what to tell the person if that
/// failed, and nothing on a system whose disk is not encrypted.
pub(crate) fn follow(root: &Root) -> Option<String> {
    if !disks::is_encrypted(root) {
        return None;
    }
    let said = ask(Path::new(SOCKET), FOLLOW);
    let why = match said {
        Ok(said) if said == DONE => return None,
        Ok(why) => why,
        Err(err) => {
            format!("the service encryption does not answer: {}", util::strip_os_error(&err))
        }
    };
    Some(format!("the next start asks for the disk's passphrase, and not the TPM: {why}"))
}

fn ask(socket: &Path, what: &str) -> io::Result<String> {
    let stream = UnixStream::connect(socket)?;
    let mut stream = Deadline::new(&stream, ANSWERS)?;
    stream.write_all(format!("{what}\n").as_bytes())?;
    let mut said = String::new();
    stream.take(4096).read_to_string(&mut said)?;
    Ok(said.trim_end().to_owned())
}

/// The service's program.
pub(super) fn serve() -> Result<i32, Fail> {
    let root = match place::root() {
        Ok(root) if disks::is_encrypted(&root) => root,
        _ => {
            println!("encrypt: the system's disk is not encrypted: there is nothing to keep");
            return Ok(0);
        }
    };
    let listener = listen(Path::new(SOCKET)).map_err(|err| failed(&SOCKET, err))?;
    finish_mirror(&root);
    std::thread::scope(|scope| {
        scope.spawn(|| encrypt_rest(&root));
        scope.spawn(|| watch_servers(&root));
        loop {
            let (stream, _) = listener.accept().map_err(|err| failed(&SOCKET, err))?;
            let answered = answer(&stream, |what| match what {
                FOLLOW => disks::follow(&root),
                _ => Err(format!("the service does not know {what:?}")),
            });
            if let Err(err) = answered {
                println!("encrypt: a program that asked went away: {err}");
            }
        }
    })
}

/// Asks the key servers for newer keys once a day, and after the start as
/// soon as the network is up.
fn watch_servers(root: &Root) {
    let mut wait = SOON;
    loop {
        std::thread::sleep(wait);
        wait = if key_servers::check(root) { DAY } else { (wait * 2).min(DAY) };
    }
}

/// The socket at `path`, made anew, which root alone may use.
fn listen(path: &Path) -> io::Result<UnixListener> {
    if let Some(folder) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Reads what is asked on `stream`, has `act` do it, and says how it went.
fn answer(stream: &UnixStream, act: impl FnOnce(&str) -> Result<(), String>) -> io::Result<()> {
    let mut stream = Deadline::each(stream, ASKS)?;
    let mut line = String::new();
    BufReader::new((&mut stream).take(64)).read_line(&mut line)?;
    let said = match act(line.trim_end()) {
        Ok(()) => DONE.to_owned(),
        Err(why) => {
            println!("encrypt: {why}");
            why
        }
    };
    writeln!(stream, "{said}")
}

/// Has the next start open a disk of the root that `encrypt system`
/// prepared, and whose header a power cut kept from saying which root it
/// holds: the disks of a mirror are told one after the other.
fn finish_mirror(root: &Root) {
    let plain = root.partitions.iter().filter(|name| !name.ends_with(UNLOCKED));
    for name in plain {
        let done = Lock::take().map_err(root_encryption::Error::from).and_then(|_alone| {
            let path = format!("/devices/{name}");
            let store = OpenOptions::new().read(true).write(true).open(path)?;
            let mut volume = Volume::read_any(&store)?;
            if volume.is_converting() && !volume.tokens().iter().any(|(_, t)| is_root(t)) {
                let token = Token::Root(disks::asking(&root.uuid)).write();
                volume.set_token(&store, None, token)?;
                println!("encrypt: {name} is encrypted too from the next start on");
            }
            Ok(())
        });
        match done {
            Ok(()) => {}
            Err(root_encryption::Error::Luks(luks::Error::NotLuks)) => {
                println!("encrypt: {name} holds a part of the root and is not encrypted");
            }
            Err(err) => println!("encrypt: {name}: {err}"),
        }
    }
}

fn is_root(token: &serde_json::Value) -> bool {
    matches!(Token::read(token), Some(Token::Root(_)))
}

/// Encrypts what is still plain of the root's disks, one after the other,
/// while the system is used.
fn encrypt_rest(root: &Root) {
    let members = match Disks::of(root) {
        Ok(disks) => disks.members,
        Err(why) => {
            println!("encrypt: {why}");
            return;
        }
    };
    let converting = members.into_iter().filter(|member| member.volume.is_converting());
    let names: Vec<String> = converting.map(|member| member.name).collect();
    if names.is_empty() {
        return;
    }
    println!("encrypt: {} is encrypted in the background", names.join(" and "));
    std::thread::sleep(AFTER_START);
    let mut teller = Teller::default();
    let done = encrypt_each(root, &names, &mut teller);
    match done {
        Ok(()) => {
            println!("encrypt: all of the system's disk is encrypted");
            let told = notifyd::send(
                "encrypt",
                "The system's disk is encrypted",
                "All of it, free space too. encrypt status system says what opens it.",
                notifyd::Urgency::Normal,
            );
            if let Err(why) = told {
                println!("encrypt: cannot tell the consoles: {}", why.message);
            }
        }
        Err(why) => {
            println!("encrypt: the encryption stopped until the next start: {why}");
            teller.now.stopped = Some(why);
            teller.write();
        }
    }
}

fn encrypt_each(root: &Root, names: &[String], teller: &mut Teller) -> Result<(), String> {
    let mut devices = Vec::new();
    for name in names {
        let path = format!("/devices/{name}{UNLOCKED}");
        let device = OpenOptions::new().read(true).write(true).open(&path);
        let device = device.map_err(|err| format!("{path}: {}", util::strip_os_error(&err)))?;
        let at = step(&device, 0, name)?;
        teller.now.left += at.left;
        teller.now.all += at.all;
        devices.push((name, device));
    }
    teller.begin();
    for (name, device) in &devices {
        encrypt_one(name, device, teller)?;
        let mut disks = Disks::of(root)?;
        let member = disks.members.iter_mut().find(|member| member.name == **name);
        let member = member.ok_or_else(|| format!("{name} is gone"))?;
        let Member { volume, store, .. } = member;
        volume.converted(store).map_err(|err| format!("{name}: {err}"))?;
    }
    teller.write();
    Ok(())
}

fn step(device: &File, most: u64, name: &str) -> Result<convert::Progress, String> {
    convert::step(device, most).map_err(|status| {
        format!("{name}: {}", util::strip_os_error(&crate::sys::io_error(status)))
    })
}

/// Encrypts the rest of one disk, giving way to what else uses it.
fn encrypt_one(name: &str, device: &File, teller: &mut Teller) -> Result<(), String> {
    let disk = probe::disk_of(name);
    let most = if diskhealth::rotational(disk) == Some(true) { SPINNING_STEP } else { STEP };
    let mut left = step(device, 0, name)?.left;
    let mut rest = LEAST;
    while left > 0 {
        let begun = Instant::now();
        let now = step(device, most, name)?.left;
        let took = begun.elapsed();
        teller.did(left.saturating_sub(now));
        left = now;
        let before = used(disk);
        std::thread::sleep(rest);
        rest = next_rest(rest, took, is_used(before, used(disk)));
    }
    Ok(())
}

/// The shortest rest between two steps, in which another program's request
/// shows.
const LEAST: Duration = Duration::from_millis(5);

/// The rest after the next step, if the last one `took` that long: longer
/// and longer while something else uses the disk, up to four times the
/// step, and shorter again once nothing does.
fn next_rest(rest: Duration, took: Duration, used: bool) -> Duration {
    let next = if used { (rest * 2).min(took * 4) } else { rest / 2 };
    next.max(LEAST)
}

/// The requests the disk has had, and how many it has now.
type Use = (u64, u64);

/// What the kernel counts of the requests to `disk`, as Linux's
/// `/sys/block/<disk>/stat` has it.
fn used(disk: &str) -> Option<Use> {
    let text = probe::block_text(disk, "stat")?;
    let fields: Vec<u64> = text.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let requests = [0, 4, 11, 15].iter().filter_map(|&at| fields.get(at)).sum();
    Some((requests, *fields.get(8)?))
}

/// Whether something else uses the disk, as what was counted before and
/// after a rest says; a disk that is not counted may be.
fn is_used(before: Option<Use>, after: Option<Use>) -> bool {
    let (Some(before), Some(after)) = (before, after) else { return true };
    before.1 > 0 || after != before
}

/// Keeps [`PROGRESS`].
#[derive(Default)]
struct Teller {
    now: Progress,
    /// When the steps began, and when it was last written.
    times: Option<(Instant, Instant)>,
    done: u64,
}

impl Teller {
    fn begin(&mut self) {
        self.times = Some((Instant::now(), Instant::now()));
        self.write();
    }

    fn did(&mut self, bytes: u64) {
        self.now.left = self.now.left.saturating_sub(bytes);
        self.done += bytes;
        if let Some((begun, last)) = &mut self.times
            && last.elapsed() >= TELLS
        {
            *last = Instant::now();
            self.now.seconds_left = seconds_left(begun.elapsed(), self.done, self.now.left);
            self.write();
        }
    }

    fn write(&self) {
        let written = serde_json::to_string(&self.now)
            .map_err(io::Error::other)
            .and_then(|text| util::replace_whole(Path::new(PROGRESS), &text, 0o600));
        if let Err(err) = written {
            println!("encrypt: {PROGRESS}: {err}");
        }
    }
}

/// How long `left` bytes take if `done` took `so_far`; nothing before a
/// minute's work, which says too little.
fn seconds_left(so_far: Duration, done: u64, left: u64) -> Option<u64> {
    if so_far < Duration::from_secs(60) || done == 0 {
        return None;
    }
    let seconds = u128::from(so_far.as_secs()) * u128::from(left) / u128::from(done);
    u64::try_from(seconds).ok()
}

/// What [`PROGRESS`] says, if an encryption goes on.
pub(super) fn progress() -> Option<Progress> {
    serde_json::from_slice(&fs::read(PROGRESS).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_disk_gets_longer_rests_and_a_free_one_short_ones() {
        let took = Duration::from_millis(20);
        let mut rest = LEAST;
        for _ in 0..10 {
            rest = next_rest(rest, took, true);
        }
        assert_eq!(rest, took * 4);
        for _ in 0..10 {
            rest = next_rest(rest, took, false);
        }
        assert_eq!(rest, LEAST);
        assert!(!is_used(Some((7, 0)), Some((7, 0))));
        assert!(is_used(Some((7, 0)), Some((8, 0))), "a request came and went");
        assert!(is_used(Some((7, 1)), Some((7, 1))), "one waits since before");
        assert!(is_used(None, None));
    }

    #[test]
    fn the_time_left_is_told_after_a_minute() {
        assert_eq!(seconds_left(Duration::from_secs(59), 100, 100), None);
        assert_eq!(seconds_left(Duration::from_secs(120), 100, 300), Some(360));
    }

    #[test]
    fn the_service_answers_what_it_did_or_why_not() {
        let folder = std::env::temp_dir().join(format!("encryption-{}", std::process::id()));
        let socket = folder.join("control");
        for _ in 0..2 {
            // Twice: a socket left by one that ended is no hindrance.
            let listener = listen(&socket).unwrap();
            let served = std::thread::spawn(move || {
                for _ in 0..2 {
                    let (stream, _) = listener.accept().unwrap();
                    let act = |what: &str| if what == FOLLOW { Ok(()) } else { Err("no".into()) };
                    answer(&stream, act).unwrap();
                }
            });
            assert_eq!(ask(&socket, FOLLOW).unwrap(), DONE);
            assert_eq!(ask(&socket, "swim").unwrap(), "no");
            served.join().unwrap();
        }
        assert!(ask(&folder.join("none"), FOLLOW).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
