// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `devbox create`: the container a devbox is, and the wait for its init to
//! say it is ready.

use std::io::{self, BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::{MARK, devbox_called, print_json};
use crate::containers::podman::{Podman, Store};
use crate::containers::rules::Caller;
use crate::timedatectl;
use crate::util::{self, Fail, fail};

/// The init's program on this machine, and where the devbox has it.
const INIT: &str = "/system/resources/devbox/init";
const INIT_INSIDE: &str = "/devbox/init";

/// The line the init prints once the devbox may be entered.
const READY: &str = "devbox: ready";

/// How many lines of the init's log wait to be looked at.
const LINES_WAITING: usize = 1_000;

/// How long a first start may take, which installs sudo from the
/// distribution's mirrors.
const READY_WAIT: Duration = Duration::from_secs(600);

/// The person a devbox is made for.
struct Person {
    login: String,
    home: String,
    /// Their time zone's name, if it has one.
    zone: Option<String>,
}

impl Person {
    fn current() -> Result<Person, Fail> {
        let caller = Caller::current();
        if caller.is_root() {
            return Err(fail(
                "a devbox is a rootless container of your own: run devbox without elevate \
                 (CTR-114)"
                    .into(),
            ));
        }
        let Some(home) = caller.home else {
            return Err(fail("this account has no Linux id (CTR-114)".into()));
        };
        let zone = std::env::var("TZ").unwrap_or_else(|_| timedatectl::timezone());
        Ok(Person { login: util::user_name(caller.uid), home, zone: zone_name(zone) })
    }
}

/// `zone` if it names a time zone: `timedatectl` also describes a
/// `/etc/localtime` that is a file of its own.
fn zone_name(zone: String) -> Option<String> {
    let named = !zone.is_empty()
        && zone.len() <= 64
        && zone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-:,.".contains(c));
    named.then_some(zone)
}

/// Podman's `create` for the devbox `name` of `person`. It has no
/// `--privileged`, `--ipc host` or `--pid host`: its processes are its own.
fn create_words(person: &Person, name: &str, image: &str) -> Vec<String> {
    let Person { login, home, zone } = person;
    let entrypoint = format!(r#"["/bin/sh","{INIT_INSIDE}"]"#);
    let mut words: Vec<String> = [
        "create",
        "--name",
        name,
        "--hostname",
        name,
        "--annotation",
        MARK,
        "--label",
        MARK,
        "--userns",
        "keep-id",
        // keep-id alone would run the init as the person, who cannot
        // install sudo.
        "--user",
        "root:root",
        "--network",
        "host",
        "--volume",
        &format!("{home}:{home}"),
        "--volume",
        &format!("{INIT}:{INIT_INSIDE}:ro"),
        "--env",
        &format!("HOME={home}"),
        "--env",
        &format!("USER={login}"),
        "--env",
        "TERM",
        "--env",
        "LANG",
    ]
    .map(String::from)
    .into();
    if let Some(zone) = zone {
        words.extend(["--env".into(), format!("TZ={zone}")]);
    }
    words.extend(
        [
            "--workdir",
            home,
            "--entrypoint",
            &entrypoint,
            "--stop-signal",
            "TERM",
            "--stop-timeout",
            "5",
            image,
        ]
        .map(String::from),
    );
    words
}

/// Makes the devbox `name` from `image`, starts it and waits for its init.
pub(super) fn create(name: &str, image: &str, json: bool) -> Result<i32, Fail> {
    let podman = Podman::ready(Store::Own)?;
    let person = Person::current()?;
    // A pull takes minutes, during which Podman's progress is not shown.
    let _ = writeln!(io::stderr(), "devbox: making {name} from {image}");
    podman.output(&create_words(&person, name, image))?;
    podman.output(&["start", name]).map_err(|failed| not_started(name, &failed))?;
    wait_until_ready(&podman, name)?;
    if json {
        print_json(&devbox_called(&podman, name)?)?;
    } else {
        writeln!(io::stdout(), "{name} is ready: devbox enter {name}")?;
    }
    Ok(0)
}

/// The failure for the devbox `name` that was made and whose start failed
/// with `failed`: the devbox stays, so that its log and `podman inspect` can
/// be asked why.
fn not_started(name: &str, failed: &Fail) -> Fail {
    fail(format!(
        "{name} is made but does not start, and `devbox remove {name}` removes it: {}",
        failed.message
    ))
}

/// How the wait for the init ended.
#[derive(Debug, PartialEq, Eq)]
enum Waited {
    Ready,
    /// The log ended, so the devbox stopped.
    Stopped,
    TimedOut,
}

/// Reads the devbox's log from `lines` until the init is ready or `limit`
/// passes, giving `say` the init's other lines, such as the one for an
/// image with no sudo.
fn wait_for_ready(lines: &Receiver<String>, limit: Duration, mut say: impl FnMut(&str)) -> Waited {
    let deadline = Instant::now() + limit;
    loop {
        match lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) if line == READY => return Waited::Ready,
            Ok(line) if line.starts_with("devbox: ") => say(&line),
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => return Waited::Stopped,
            Err(RecvTimeoutError::Timeout) => return Waited::TimedOut,
        }
    }
}

/// Follows the devbox's log until its init is ready.
fn wait_until_ready(podman: &Podman, name: &str) -> Result<(), Fail> {
    let mut follow = podman
        .command(&["logs", "--follow", name])?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        // The package manager's complaints, which `podman logs` keeps.
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
    let (sender, lines) = mpsc::sync_channel(LINES_WAITING);
    if let Some(log) = follow.stdout.take() {
        thread::spawn(move || {
            for line in BufReader::new(log).split(b'\n').map_while(Result::ok) {
                if sender.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() {
                    break;
                }
            }
        });
    }
    let waited = wait_for_ready(&lines, READY_WAIT, |line| {
        let _ = writeln!(io::stderr(), "{line}");
    });
    // The follow ends by itself only when the devbox stops; either way it
    // is waited for, and its status says nothing about the devbox.
    let _ = follow.kill();
    let _ = follow.wait();
    match waited {
        Waited::Ready => Ok(()),
        Waited::Stopped => Err(fail(format!(
            "{name} stopped before it was ready: `podman logs {name}` shows why, and `devbox \
             remove {name}` removes it (CTR-114)"
        ))),
        Waited::TimedOut => Err(fail(format!(
            "{name} was not ready after {} s: `podman logs {name}` shows what it is doing, and \
             `devbox remove {name} --force` removes it (CTR-114)",
            READY_WAIT.as_secs()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice(zone: Option<&str>) -> Person {
        Person { login: "alice".into(), home: "/users/alice".into(), zone: zone.map(String::from) }
    }

    #[test]
    fn a_devbox_is_the_persons_own_container_with_their_home() {
        let words =
            create_words(&alice(Some("Europe/Paris")), "cdev", "docker.io/library/alpine:3.22");
        let expected = [
            "create",
            "--name",
            "cdev",
            "--hostname",
            "cdev",
            "--annotation",
            "io.dukovo.devbox=1",
            "--label",
            "io.dukovo.devbox=1",
            "--userns",
            "keep-id",
            "--user",
            "root:root",
            "--network",
            "host",
            "--volume",
            "/users/alice:/users/alice",
            "--volume",
            "/system/resources/devbox/init:/devbox/init:ro",
            "--env",
            "HOME=/users/alice",
            "--env",
            "USER=alice",
            "--env",
            "TERM",
            "--env",
            "LANG",
            "--env",
            "TZ=Europe/Paris",
            "--workdir",
            "/users/alice",
            "--entrypoint",
            r#"["/bin/sh","/devbox/init"]"#,
            "--stop-signal",
            "TERM",
            "--stop-timeout",
            "5",
            "docker.io/library/alpine:3.22",
        ];
        assert_eq!(words, expected);
        for never in ["--privileged", "--ipc", "--pid"] {
            assert!(!words.iter().any(|word| word == never), "{never}");
        }
    }

    #[test]
    fn a_zone_with_no_name_is_not_passed_on() {
        assert_eq!(zone_name("UTC".into()).as_deref(), Some("UTC"));
        assert_eq!(zone_name("a file of its own".into()), None);
        assert_eq!(zone_name(String::new()), None);
        let words = create_words(&alice(None), "a", "localhost/a");
        assert!(!words.iter().any(|word| word.starts_with("TZ=")));
    }

    #[test]
    fn a_devbox_that_does_not_start_says_how_it_goes() {
        let failed = not_started("cdev", &fail("the port is taken (CTR-107)".into())).message;
        assert!(failed.contains("`devbox remove cdev` removes it"), "{failed}");
        assert!(failed.ends_with(": the port is taken (CTR-107)"), "{failed}");
    }

    fn log(lines: &[&str]) -> Receiver<String> {
        let (sender, receiver) = mpsc::channel();
        for line in lines {
            sender.send((*line).to_string()).unwrap();
        }
        receiver
    }

    #[test]
    fn the_wait_ends_at_the_ready_line_and_passes_on_the_inits_others() {
        let no_sudo = "devbox: no sudo in this image; use devbox enter --root to install packages";
        let mut said = Vec::new();
        let lines = log(&["fetch", no_sudo, "devbox: ready"]);
        let waited = wait_for_ready(&lines, READY_WAIT, |line| said.push(line.to_string()));
        assert_eq!(waited, Waited::Ready);
        assert_eq!(said, [no_sudo]);
    }

    #[test]
    fn a_log_that_ends_or_stays_silent_is_no_ready_devbox() {
        assert_eq!(wait_for_ready(&log(&["x"]), READY_WAIT, |_| {}), Waited::Stopped);
        let (_sender, silent) = mpsc::channel();
        let waited = wait_for_ready(&silent, Duration::from_millis(1), |_| {});
        assert_eq!(waited, Waited::TimedOut);
    }
}
