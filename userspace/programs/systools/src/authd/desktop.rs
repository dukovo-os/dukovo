// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd does for the desktop, asked by sessiond(8) for the person in
//! front (ADR 1209): the power mode, by `tune set`, and a volume made
//! safe to pull out.
//!
//! Each takes a while, a disk that still writes a long one, so a thread
//! does it and writes the answer, and authd goes on with its other
//! requests. Such a thread waits for no child itself: authd takes in the
//! end of each of its children ([`Authd::reap`]), so the thread would find
//! none, and sends it this one's.

use std::collections::HashMap;
use std::io::{self, Read, Write as _};
use std::net::Shutdown;
use std::path::Path;
use std::process::{ChildStderr, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use accounts::request::Answer;
use launchers::System;
use notifications::{Action, Does, Send as Notice};
use supplies::mode::Mode;

use super::{Authd, Files, Peer, run_notes, screens};
use crate::eject::{self, Unpulled};
use crate::{bundled, notifyd, proc, tune};

/// How long one has before authd answers in its place; sessiond waits
/// longer.
const WITHIN: Duration = Duration::from_secs(25);

/// How long a disk may write before the person is told to leave it plugged
/// in: a stick with little to write is done sooner.
const WRITES_LONG: Duration = Duration::from_secs(3);

/// How many run at a time. The person in front can ask again and again,
/// and the thread of a disk that does not answer stays after authd has
/// answered in its place; eight are more than anyone pulls out at once.
const WORKING_MOST: usize = 8;

/// The answer to one more than that.
const TOO_MUCH: &str = "too much of this is still at work";

/// How many run.
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// What authd keeps of its work for the desktop.
#[derive(Default)]
pub(super) struct Desktop {
    /// The tunes that run, by their process numbers, with whom to send how
    /// each ended.
    tunes: HashMap<i32, Sender<ExitStatus>>,
}

/// A place among [`WORKING_MOST`], free again when dropped.
struct Turn(&'static AtomicUsize);

impl Turn {
    fn take(working: &'static AtomicUsize) -> Option<Self> {
        let more = |count| (count < WORKING_MOST).then_some(count + 1);
        working.try_update(Ordering::Relaxed, Ordering::Relaxed, more).ok().map(|_| Self(working))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Why `profile` may not be set while an administrator's choice is
/// `chosen`.
fn refusal(profile: &str, chosen: Option<&str>) -> Option<String> {
    if Mode::of_profile(profile).is_none() {
        return Some(format!("{profile} is no power mode's profile"));
    }
    let chosen = chosen.filter(|chosen| Mode::of_profile(chosen).is_none())?;
    Some(format!("an administrator chose the profile {chosen}, which stays"))
}

/// Starts `tune set` with `profile`: its process number, and what it says
/// of a failure.
fn start_tune(profile: &str) -> io::Result<(i32, ChildStderr)> {
    let mut child = Command::new("/system/commands/tune")
        .args(["set", profile])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let said = child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok((i32::try_from(child.id()).map_err(io::Error::other)?, said))
}

/// What came of the tune that writes `said`, once `ended` has its end.
fn tuned(mut said: impl Read, ended: &Receiver<ExitStatus>) -> Result<String, String> {
    let mut words = Vec::new();
    let read = said.read_to_end(&mut words);
    if ended.recv().is_ok_and(|status| status.success()) {
        return Ok(String::new());
    }
    read.map_err(|err| format!("tune failed, and what it said cannot be read: {err}"))?;
    let words = String::from_utf8_lossy(&words);
    Err(words.lines().next().unwrap_or("tune failed").to_string())
}

/// The name of the app that process `process` of the account `uid` is of:
/// that of the bundle whose run it is in, by authd's own notes, which no
/// program can claim, else that of the nearest system launcher's program it
/// is or was started by, as a shell is by the terminal.
pub(super) fn app_of(process: u64, uid: u32) -> Option<String> {
    let read = |at| proc::process(at).ok().map(|p| (p.name, p.parent));
    let ran = |at| run_notes::read(Path::new(run_notes::FOLDER), at, uid).map(|note| note.id);
    match bundle_of(process, read, ran) {
        Ok(id) => bundled::app_name(uid, &id),
        Err(programs) => {
            let (launchers, _) = launchers::system(Path::new(launchers::DIR));
            programs.iter().find_map(|program| launcher_of(&launchers, program))
        }
    }
}

/// The bundle in whose run `process` is, the nearest of its ancestors that
/// `ran` knows as a runner; else the names of the process and of its
/// ancestors, the nearest first. `read` gives a process's name and parent.
fn bundle_of(
    process: u64,
    read: impl Fn(u64) -> Option<(String, u64)>,
    ran: impl Fn(u64) -> Option<String>,
) -> Result<String, Vec<String>> {
    // At most as deep as any chain of programs goes.
    const DEEPEST: usize = 64;
    let mut programs = Vec::new();
    let mut at = process;
    for _ in 0..DEEPEST {
        if let Some(id) = ran(at) {
            return Ok(id);
        }
        let Some((name, parent)) = read(at) else { break };
        programs.push(name);
        if parent == 0 || parent == at {
            break;
        }
        at = parent;
    }
    Err(programs)
}

/// The name of the one launcher that starts the system's `program`; none
/// for a program that several start.
fn launcher_of(launchers: &[System], program: &str) -> Option<String> {
    let path = format!("/system/commands/{program}");
    let mut starting = launchers.iter().filter(|system| system.program == path);
    let one = starting.next()?;
    starting.next().is_none().then(|| one.launcher.name.clone())
}

/// The key of the notice of the eject of the volume `name`.
fn key(name: &str) -> String {
    format!("eject/{name}")
}

/// What the account `uid` alone is told, `title` and `body`, of the eject of
/// the volume `name`.
fn told(name: &str, title: String, body: String, uid: u32) -> Notice {
    Notice {
        title,
        body,
        app: Some("USB".to_string()),
        key: Some(key(name)),
        to: vec![uid],
        ..Notice::default()
    }
}

/// That the volume `name` is still written to.
fn writes(name: &str, uid: u32) -> Notice {
    let body = "Leave it plugged in until this says that it can be pulled out.";
    told(name, format!("{name} is still being written"), body.to_string(), uid)
}

/// What came of the eject of `name`, which a person asked for: nothing where
/// it failed for another reason than that a volume is in use, which the
/// desktop shows itself, unless it `took_long`.
fn notice(
    name: &str,
    pulled: &Result<Vec<String>, Unpulled>,
    took_long: bool,
    uid: u32,
) -> Option<Notice> {
    match pulled {
        Ok(along) => {
            let written = "Everything is written.";
            let body = match along.as_slice() {
                [] => written.to_string(),
                [one] => format!("{written} {one} on the same disk was ejected too."),
                [most @ .., last] => {
                    let most = most.join(", ");
                    format!("{written} {most} and {last} on the same disk were ejected too.")
                }
            };
            Some(told(name, format!("{name} can be pulled out"), body, uid))
        }
        Err(Unpulled::Busy { volume, users }) => {
            let title = eject::still_use(users, volume);
            let mut body = "Close it there, then eject it again.".to_string();
            if volume != name {
                body = format!("It is on the same disk as {name}. {body}");
            }
            let again = Action {
                id: "eject".to_string(),
                label: "Eject again".to_string(),
                does: Some(Does::Eject(volume.clone())),
            };
            let title = title.trim_end_matches('.').to_string();
            Some(Notice { actions: vec![again], ..told(volume, title, body, uid) })
        }
        Err(Unpulled::Other(why)) => {
            took_long.then(|| told(name, format!("{name} is not ejected"), why.clone(), uid))
        }
    }
}

/// Has `eject` take out the volume `name` for the account `uid`, whom notices
/// tell of a disk that writes long and of what came of it: what `eject`
/// returned. A program that asked and shows by itself why it was not done
/// `says_why`, so a notice does only where that took long.
pub(super) fn ejected(
    name: &str,
    uid: u32,
    says_why: bool,
    eject: impl FnOnce() -> Result<Vec<String>, Unpulled>,
) -> Result<Vec<String>, Unpulled> {
    let (pulled, took_long) = said_if_long(WRITES_LONG, || tell(writes(name, uid)), eject);
    // What was said before and is not so any more: that a volume that went
    // along is in use, from an eject before, and that this one is written to,
    // where what came of it is said of another.
    let mut settled = pulled.as_ref().map_or_default(Clone::clone);
    let is_told = pulled.is_ok() || took_long || !says_why;
    if let Some(notice) = notice(name, &pulled, took_long, uid).filter(|_| is_told) {
        if took_long && notice.key != Some(key(name)) {
            settled.push(name.to_string());
        }
        tell(notice);
    }
    for name in settled {
        if let Err(fail) = notifyd::withdraw(&key(&name)) {
            eprintln!("authd: cannot take back a notice of an eject: {}", fail.message);
        }
    }
    pulled
}

/// Does `work`, and `says` so where it takes longer than `most`: what came of
/// it, and whether it was said.
fn said_if_long<T>(
    most: Duration,
    says: impl FnOnce() + Send,
    work: impl FnOnce() -> T,
) -> (T, bool) {
    let (done, waits) = mpsc::channel::<()>();
    std::thread::scope(|threads| {
        let watch = move || {
            let long = waits.recv_timeout(most) == Err(RecvTimeoutError::Timeout);
            if long {
                says();
            }
            long
        };
        // Where no thread can be made, it is done without a word.
        let watches = std::thread::Builder::new().spawn_scoped(threads, watch);
        let made = work();
        drop(done);
        (made, watches.is_ok_and(|watches| watches.join().unwrap_or(false)))
    })
}

fn tell(notice: Notice) {
    if let Err(err) = notifications::send(notice, &[]) {
        eprintln!("authd: cannot tell of the eject of a volume: {err}");
    }
}

impl Authd {
    pub(super) fn power_mode(
        &mut self,
        i: usize,
        files: &Files,
        profile: &str,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        if !screens::is_sessiond(files, peer) {
            return (Answer::Refused("only sessiond asks for a power mode".into()), now);
        }
        if let Some(why) = refusal(profile, tune::chosen_profile().as_deref()) {
            return (Answer::Refused(why), now);
        }
        let Some(turn) = Turn::take(&WORKING) else {
            return (Answer::Refused(TOO_MUCH.into()), now);
        };
        audit!("sessiond has the performance profile set to {profile} for the person in front");
        let (process, said) = match start_tune(profile) {
            Ok(started) => started,
            Err(err) => return (Answer::Refused(format!("cannot run tune: {err}")), now),
        };
        let (tell, ended) = mpsc::channel();
        self.desktop.tunes.insert(process, tell);
        let late = Answer::Refused("it takes too long".into());
        self.later(i, now, turn, late, move || tuned(said, &ended))
    }

    /// Takes in the end of `process`, which ended `ended`: a tune that
    /// [`Authd::power_mode`] started, or not.
    pub(super) fn tune_ended(&mut self, process: i32, ended: ExitStatus) -> bool {
        let Some(tell) = self.desktop.tunes.remove(&process) else { return false };
        // Its thread is there until it has this, but for one that could
        // not start, whose client has its answer.
        let _ = tell.send(ended);
        true
    }

    pub(super) fn eject_volume(
        &mut self,
        i: usize,
        files: &Files,
        name: &str,
        account: &str,
        peer: Peer,
        now: Instant,
    ) -> (Answer, Instant) {
        if !screens::is_sessiond(files, peer) {
            return (Answer::Refused("only sessiond asks to eject a volume".into()), now);
        }
        let Some(uid) = files.users.entries().find(|user| user.name == account).map(|u| u.uid)
        else {
            return (Answer::Refused("there is no such account to eject for".into()), now);
        };
        let Some(turn) = Turn::take(&WORKING) else {
            return (Answer::Refused(TOO_MUCH.into()), now);
        };
        let name = name.to_string();
        // The person has a notice that says so by then.
        let late = Answer::Done(format!("{name} is still being written."));
        self.later(i, now, turn, late, move || {
            let eject = || eject::for_desktop(&name, |process| app_of(process, uid));
            let pulled = ejected(&name, uid, false, eject);
            pulled.map(|_| format!("{name} can be pulled out.")).map_err(Unpulled::words)
        })
    }

    /// Does `work`, whose place among the others `turn` is, on a thread of
    /// its own, which answers client `i` and ends the connection. The
    /// answer returned here, `late`, is authd's own, for work that does not
    /// end in time.
    fn later(
        &mut self,
        i: usize,
        now: Instant,
        turn: Turn,
        late: Answer,
        work: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) -> (Answer, Instant) {
        let started = self.clients[i].stream.try_clone().and_then(|stream| {
            std::thread::Builder::new().spawn(move || {
                let _turn = turn;
                let answer = match work() {
                    Ok(words) => Answer::Done(words),
                    Err(why) => Answer::Refused(why),
                };
                // sessiond may be gone; there is nobody else to tell.
                let _ = (&stream).write_all(answer.encode().as_bytes());
                let _ = stream.shutdown(Shutdown::Both);
            })
        });
        match started {
            Ok(_) => (late, now + WITHIN),
            Err(err) => (Answer::Refused(format!("cannot start it: {err}")), now),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use file_work::drives::User;

    use super::*;

    #[test]
    fn work_that_never_ends_takes_a_bounded_number_of_threads() {
        static AT_WORK: AtomicUsize = AtomicUsize::new(0);
        let mut turns: Vec<_> = (0..WORKING_MOST).map(|_| Turn::take(&AT_WORK).unwrap()).collect();
        assert!(Turn::take(&AT_WORK).is_none());
        turns.pop();
        assert!(Turn::take(&AT_WORK).is_some());
    }

    #[test]
    fn what_came_of_a_tune_is_its_status_with_the_first_line_it_said() {
        let after = |status: i32, said: &str| {
            let (tell, ended) = mpsc::channel();
            tell.send(ExitStatus::from_raw(status << 8)).unwrap();
            tuned(said.as_bytes(), &ended)
        };
        assert_eq!(after(0, "tune: a warning\n"), Ok(String::new()));
        assert_eq!(after(1, "tune: no such knob\nmore\n"), Err("tune: no such knob".into()));
        assert_eq!(after(1, ""), Err("tune failed".into()));
        let (tell, ended) = mpsc::channel();
        drop(tell);
        assert_eq!(tuned(io::empty(), &ended), Err("tune failed".into()));
    }

    #[test]
    fn only_work_that_takes_long_is_said_to() {
        let (says, said) = mpsc::channel();
        let long =
            said_if_long(Duration::ZERO, move || says.send(()).unwrap(), || said.recv().is_ok());
        assert_eq!(long, (true, true));
        assert_eq!(said_if_long(Duration::MAX, || panic!("it was said"), || 7), (7, false));
    }

    #[test]
    fn the_person_alone_is_told_what_came_of_an_eject_they_asked_for() {
        let done = notice("HOLIDAY", &Ok(vec![]), false, 1000).unwrap();
        assert_eq!(done.title, "HOLIDAY can be pulled out");
        assert_eq!(done.body, "Everything is written.");
        assert_eq!(
            (done.app.as_deref(), done.key.as_deref()),
            (Some("USB"), Some("eject/HOLIDAY"))
        );
        assert_eq!((done.to, done.actions), (vec![1000], vec![]));
        let terminal = || vec![User { name: "terminal".into(), process: 1 }];
        let busy =
            |volume: &str| Err(Unpulled::Busy { volume: volume.to_string(), users: terminal() });
        let still = notice("HOLIDAY", &busy("HOLIDAY"), false, 1000).unwrap();
        assert_eq!(still.title, "Terminal still uses HOLIDAY");
        assert_eq!(still.body, "Close it there, then eject it again.");
        assert_eq!(still.actions[0].label, "Eject again");
        assert_eq!(still.actions[0].does, Some(Does::Eject("HOLIDAY".to_string())));
        // The desktop itself says why it was not, while it still waits.
        let other = Err(Unpulled::Other("It is gone.".into()));
        assert!(notice("HOLIDAY", &other, false, 1000).is_none());
        let late = notice("HOLIDAY", &other, true, 1000).unwrap();
        let long = writes("HOLIDAY", 1000);
        assert_eq!((late.key, late.to), (long.key, long.to), "it takes the first's place");
        assert_eq!((&*late.title, &*late.body), ("HOLIDAY is not ejected", "It is gone."));
    }

    #[test]
    fn the_person_hears_of_the_other_volumes_of_the_disk() {
        let body = |along: &[&str]| {
            let along = Ok(along.iter().map(ToString::to_string).collect());
            notice("BACKUP", &along, false, 1000).unwrap().body
        };
        let written = "Everything is written.";
        assert_eq!(body(&["MEDIA"]), format!("{written} MEDIA on the same disk was ejected too."));
        let more = format!("{written} A, B and C on the same disk were ejected too.");
        assert_eq!(body(&["A", "B", "C"]), more);
        let users = vec![User { name: "terminal".into(), process: 1 }];
        let busy = Err(Unpulled::Busy { volume: "MEDIA".to_string(), users });
        let still = notice("BACKUP", &busy, false, 1000).unwrap();
        assert_eq!(still.title, "Terminal still uses MEDIA");
        let same = "It is on the same disk as BACKUP. Close it there, then eject it again.";
        assert_eq!(still.body, same);
        // BACKUP is ejected by then, so MEDIA is what is left to eject.
        assert_eq!(still.key.as_deref(), Some("eject/MEDIA"));
        assert_eq!(still.actions[0].does, Some(Does::Eject("MEDIA".to_string())));
    }

    #[test]
    fn a_program_is_named_after_the_run_it_is_in_or_its_launcher() {
        let tree = |at| match at {
            30 => Some(("sh".to_string(), 20)),
            20 => Some(("terminal".to_string(), 1)),
            _ => None,
        };
        let ran = |at| (at == 20).then(|| "org.dukovo.mosaic".to_string());
        assert_eq!(bundle_of(30, tree, ran), Ok("org.dukovo.mosaic".to_string()));
        assert_eq!(
            bundle_of(30, tree, |_| None),
            Err(vec!["sh".to_string(), "terminal".to_string()])
        );
        assert_eq!(bundle_of(99, tree, |_| None), Err(Vec::new()));
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
        let (launchers, _) = launchers::system(&folder);
        assert_eq!(launcher_of(&launchers, "help"), Some("Help".to_string()));
        // Two launchers start watch.
        assert_eq!(launcher_of(&launchers, "watch"), None);
    }

    #[test]
    fn a_profile_an_administrator_chose_that_is_no_mode_stays() {
        assert_eq!(refusal("balanced", None), None);
        assert_eq!(refusal("performance", Some("power-saver")), None);
        let why = refusal("balanced", Some("throughput")).unwrap();
        assert!(why.contains("throughput"), "{why}");
        assert!(refusal("throughput", None).is_some());
    }
}
