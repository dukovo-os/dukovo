// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service of the test machine: what takes root at the start of the
//! system and when the machine is taken up from a snapshot.

use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use accounts::request::Answer;
use sysapi::deadline::Deadline;
use sysapi::net::peer_user;
use sysapi::users;

use crate::awake::Awake;
use crate::{DEVELOPER, exchange, patience, setup};

/// The folder of the service's socket. Any program may connect to that,
/// and the service does what `developer` and root ask.
const FOLDER: &str = "/system/live/test-machine";
/// The socket's path, which `machine-awake` connects to.
pub const SOCKET: &str = "/system/live/test-machine/socket";

/// Where sessiond(8) takes requests.
const SESSIOND: &str = "/system/live/sessiond/socket";

/// How long the session has to open, over as many tries as fit, or longer
/// where the start so far took long ([`patience`]): sessiond refuses while
/// the display is not there yet.
const SIGN_IN: Duration = Duration::from_secs(90);

/// How long one try has, and the time between two.
const TRY: Duration = Duration::from_secs(30);
const PAUSE: Duration = Duration::from_millis(500);

/// How long a client has to say its request and take the answer.
const CLIENT: Duration = Duration::from_secs(5);

/// Runs the service: the key, the session, then the requests of
/// `machine-awake` for as long as the system runs.
///
/// # Errors
///
/// If there is no `developer`, or the socket cannot be made. A key or a
/// session that is missing is told in the log and does not end it:
/// `machine-ready` says what the machine lacks.
pub fn run() -> Result<(), String> {
    let developer = users::user_by_name(DEVELOPER)
        .map_err(|err| format!("reading the accounts: {err}"))?
        .ok_or(format!("this system has no {DEVELOPER}"))?;
    let authorized_keys = Path::new(&developer.home).join(".ssh/authorized_keys");
    match setup::install_key(Path::new("/kernel/block"), Path::new("/devices"), &authorized_keys) {
        Ok(done) => println!("{done}"),
        Err(why) => eprintln!("no key for SSH: {why}"),
    }
    let listener = listen().map_err(|err| format!("{SOCKET}: {err}"))?;
    match sign_in(patience::at_least(SIGN_IN), |request| exchange::ask(SESSIOND, request, TRY)) {
        Ok(()) => println!("{DEVELOPER} is signed in at the screen"),
        Err(why) => eprintln!("{DEVELOPER} is not signed in: {why}"),
    }
    loop {
        // The machine's few clients ask one after another.
        let served = listener.accept().and_then(|(stream, _)| serve(&stream, developer.uid));
        if let Err(err) = served {
            eprintln!("a client was not served: {err}");
            // An accept that keeps failing does not keep the CPU busy.
            sleep(PAUSE);
        }
    }
}

/// The socket, listening. sshd(8) starts once it is there, after the key
/// is in place.
fn listen() -> io::Result<UnixListener> {
    fs::create_dir_all(FOLDER)?;
    match fs::remove_file(SOCKET) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(SOCKET)?;
    fs::set_permissions(SOCKET, Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// Opens the session of `developer` at the screen unless it is open, with
/// `ask`, which asks sessiond; tries again while that fails and `limit` has
/// not passed.
fn sign_in(limit: Duration, ask: impl Fn(&str) -> Result<String, String>) -> Result<(), String> {
    let until = Instant::now() + limit;
    loop {
        // It is open when the service starts a second time, or when a try
        // took longer than its time.
        let opened = ask("list").and_then(|list| {
            if has_session(&list) { Ok(()) } else { ask(&format!("start {DEVELOPER}")).map(drop) }
        });
        match opened {
            Err(_) if Instant::now() < until => sleep(PAUSE),
            done => return done,
        }
    }
}

/// Whether `list`, sessiond's (`NUMBER NAME STATE SINCE`, tabs between the
/// sessions), has a session of `developer`.
fn has_session(list: &str) -> bool {
    list.split('\t').any(|session| session.split(' ').nth(1) == Some(DEVELOPER))
}

/// Answers the one request on `stream`, from root or the user `developer`.
fn serve(stream: &UnixStream, developer: u32) -> io::Result<()> {
    let asker = peer_user(stream)?;
    let request = exchange::read_line(Deadline::new(stream, CLIENT)?)?;
    let done = if asker == 0 || asker == developer {
        parse(&request).and_then(|awake| awake.carry_out())
    } else {
        Err(format!("only {DEVELOPER} may ask that"))
    };
    let answer = match done {
        Ok(()) => Answer::Done(String::new()),
        Err(why) => Answer::Refused(why),
    };
    Deadline::new(stream, CLIENT)?.write_all(answer.encode().as_bytes())
}

/// The request in `line`: `awake SECONDS SEED`, the only one there is.
fn parse(line: &str) -> Result<Awake, String> {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["awake", seconds, seed] => Awake::parse(seconds, seed),
        _ => Err("the request is `awake SECONDS SEED`".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use manifest::service::{self, ReadyWhen};

    use super::*;

    /// What a sign-in asks of a sessiond that gives `answers` in turn, and
    /// how it ends.
    fn signing_in(answers: &[Result<&str, &str>]) -> (Result<(), String>, Vec<String>) {
        let asked = RefCell::new(Vec::new());
        let done = sign_in(Duration::from_secs(60), |request| {
            asked.borrow_mut().push(request.to_string());
            let answer = answers[asked.borrow().len() - 1];
            answer.map(str::to_string).map_err(str::to_string)
        });
        (done, asked.into_inner())
    }

    #[test]
    fn a_sign_in_is_tried_until_sessiond_opens_the_session() {
        let (done, asked) =
            signing_in(&[Err("not there"), Ok(""), Err("no screen"), Ok(""), Ok("1")]);
        assert_eq!(done, Ok(()));
        assert_eq!(asked, ["list", "list", "start developer", "list", "start developer"]);
    }

    #[test]
    fn a_session_that_is_open_is_not_opened_again() {
        let (done, asked) = signing_in(&[Ok("1 guest behind 5\t2 developer front -")]);
        assert_eq!(done, Ok(()));
        assert_eq!(asked, ["list"]);
    }

    #[test]
    fn a_sign_in_that_never_works_ends_with_the_reason() {
        let done = sign_in(Duration::ZERO, |_| Err("no screen".into()));
        assert_eq!(done, Err("no screen".into()));
    }

    #[test]
    fn the_one_request_is_awake() {
        let seed = "00".repeat(32);
        assert!(parse(&format!("awake 1790000000 {seed}")).is_ok());
        for wrong in
            ["", "awake", "awake 1", &format!("sleep 1 {seed}"), &format!("awake 1 {seed} 2")]
        {
            assert_eq!(parse(wrong), Err("the request is `awake SECONDS SEED`".into()), "{wrong}");
        }
    }

    #[test]
    fn a_stranger_is_refused_and_a_wrong_request_answered() {
        let me = sysapi::process::uid();
        let answer_to = |request: &str, developer: u32| {
            let (mut ours, theirs) = UnixStream::pair().unwrap();
            ours.write_all(request.as_bytes()).unwrap();
            serve(&theirs, developer).unwrap();
            exchange::read_line(&ours).unwrap()
        };
        assert_eq!(answer_to("sleep\n", me), "no the request is `awake SECONDS SEED`");
        // Root may always ask, so there is no stranger to be as root.
        if me != 0 {
            assert_eq!(answer_to("sleep\n", me + 1), "no only developer may ask that");
        }
    }

    #[test]
    fn spark_waits_for_the_socket_the_service_makes() {
        let service = service::from_toml(include_str!("../service.toml")).unwrap();
        assert_eq!(service.ready.when, ReadyWhen::Socket(SOCKET.into()));
        assert_eq!(Path::new(SOCKET).parent(), Some(Path::new(FOLDER)));
    }
}
