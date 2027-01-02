// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting apps (ADR 1098): every app that runs in its sandbox for a
//! person is started by authd, whether they type its command or their
//! desktop opens it.
//!
//! An app is known by who started it, never by the file that runs, as any
//! program of a person's can run any file, with an environment that has it
//! load what they like. So no program of theirs makes an app's runner:
//! `bundle run` asks authd (`run-app`), which starts the runner as the
//! person, from the system's own files, in a view it builds itself
//! ([`signin::start_runner`]). authd opens a connection to bundled for
//! each run, says on it as root whose app it is and how it was started,
//! and gives it to the runner; bundled takes the word of that connection
//! for what the runner does next, and tells the service that serves AI
//! clients which processes are apps. With what it says goes the tree as
//! the person sees it ([`signin::open_tree`]), through which bundled opens
//! the folder of the app's data for the run (ADR 1099).
//!
//! authd has no part in a run once it started it. The program that asked
//! holds one end of a link to the runner, on which it says what to run and
//! hears how it ended (`bundles::started`), so apps outlive authd's end,
//! and as many run as their person's limits let.
//!
//! An app shows its windows on the desktop of the login session it was
//! asked for in, whatever socket the asker names ([`shows`]): a person's
//! program that passed for their desktop would see what the app draws, and
//! type in it. Nor is any program an app to that desktop for its word.
//! authd notes each runner it starts for a screen session ([`run_notes`]),
//! and makes the runner's connection to the window server itself when the
//! runner asks (`app-desktop`), at the start and after each window server
//! that ended (ADR 0866). It writes on it which app the runner is of, as
//! root, whose word alone the window server takes.
//!
//! One command of a person's that finds an app's data (`run-data`, ADR 1099)
//! has a runner of authd's as an app has, on a connection that says so. It
//! runs the person's own program, in their own view of the tree, but nothing
//! of theirs makes the runner or the command, so nothing of theirs has the
//! rights over them that whoever makes a process keeps, and the folder in
//! the command's view is reached by no other.
//!
//! An app that was updated while it ran ends to be started again (ADR
//! 1093). Its runner does that, and asks authd for the proof of another run
//! (`app-again`), as bundled has one for each.

use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use accounts::User;
use accounts::request::{Answer, Launched, Opens, StartedFor};
use display::apps::Noted;
use manifest::bundle::launchers::check_added_id;
use manifest::bundle::ways::check_way;
use radix_abi::process::LoginKind;

use super::run_notes::{self, Note};
use super::screens::Within;
use super::{Authd, Files, Peer, ai_store, guest, people, screens};
use crate::bundles::protocol::{self, Started};
use crate::signin::{self, Runner, Shows};
use crate::{elevate, proc, util};

/// What a program outside a person's desktop is told when it names one.
const NOT_YOUR_DESKTOP: &str = "it was not started on a desktop you are signed in to";

/// What a program of a console's sign-in is told when it names a desktop
/// other than that of its person's screen session.
const SIGNED_IN_AT_SCREEN: &str = "you are signed in at the screen, and until you sign out \
                                   there an app shows its windows on that desktop alone";

/// Where an app shows its windows that a program of login session `login`,
/// of the kind `kind`, asks for on the desktop that listens at `asked`, a
/// path, empty for none; `screens` are its person's screen sessions.
///
/// It shows on the desktop of its own login session, and from another on
/// any the person is signed in to. A console's session has no desktop but
/// the one its person starts there with desktop(1), whose socket is theirs
/// as a program that passed for it would have, and nothing tells the two
/// apart. So it may be named only while the person has no screen session:
/// what they do there is never shown to a program that waits at a console.
///
/// # Errors
///
/// Why the app is not started, when the program runs on one desktop and
/// names another.
fn shows(
    login: u64,
    kind: Option<LoginKind>,
    screens: &[u64],
    asked: &str,
) -> Result<Shows, String> {
    if asked.is_empty() {
        return Ok(Shows::Nowhere);
    }
    let named = screens.iter().find(|&&screen| signin::wayland_display(screen) == asked);
    if screens.contains(&login) && named != Some(&login) {
        return Err(format!(
            "an app shows its windows on the desktop you signed in to, not on {}: unset \
             WAYLAND_DISPLAY to run it with none",
            accounts::shown(asked)
        ));
    }
    Ok(match named {
        Some(&screen) => Shows::Screen(screen),
        None if kind != Some(LoginKind::Console) => Shows::Refused(NOT_YOUR_DESKTOP.into()),
        None if !screens.is_empty() => Shows::Refused(SIGNED_IN_AT_SCREEN.into()),
        None => Shows::At(asked.into()),
    })
}

impl Authd {
    /// `run-app`: runs the app `id` for `peer`, client `i`, with the
    /// descriptors it sent: the app's three, and its runner's end of the
    /// link. The answer is the runner's process number.
    pub(super) fn run_app(
        &mut self,
        i: usize,
        files: &Files,
        id: &str,
        display: &[u8],
        peer: Peer,
    ) -> Answer {
        let shows = |authd: &Authd| authd.shows(peer, display);
        let runs = Runs::App(Started::Asked);
        let started = self.run_beside(i, files, (id, runs), shows, peer);
        started.map_or_else(Answer::Refused, |process| Answer::Done(process.to_string()))
    }

    /// `run-data`: runs a command that finds the data of the app `id` for
    /// `peer`, client `i`, with the descriptors it sent, as [`Authd::run_app`]
    /// runs an app: once the person said yes, which the runner waits for.
    /// The answer is the runner's process number.
    pub(super) fn run_data(&mut self, i: usize, files: &Files, id: &str, peer: Peer) -> Answer {
        let shows = |_: &Authd| Ok(Shows::Nowhere);
        let started = self.run_beside(i, files, (id, Runs::Command), shows, peer);
        started.map_or_else(Answer::Refused, |process| Answer::Done(process.to_string()))
    }

    /// Starts a runner for what `runs` of the app `id`, beside `peer`,
    /// client `i`, which waits for it: its process number.
    fn run_beside(
        &mut self,
        i: usize,
        files: &Files,
        (id, runs): (&str, Runs),
        shows: impl FnOnce(&Authd) -> Result<Shows, String>,
        peer: Peer,
    ) -> Result<u64, String> {
        let descriptors = std::mem::take(&mut self.clients[i].descriptors);
        let [input, output, error, link] = <[OwnedFd; 4]>::try_from(descriptors)
            .map_err(|_| "the request comes with the program's three descriptors and a link")?;
        let user = files.users.entries().find(|user| user.uid == peer.user).cloned();
        let user = user.filter(|user| user.is_person() || files.is_guest(user));
        let user = user.ok_or("authd starts apps for people alone")?;
        // In a help screen, in its domain, which the session's end stops
        // (ADR 0540).
        let help = self.help_domain(peer)?;
        // What is started beside a process is of its POSIX session, whose
        // processes may signal each other. The desktop has its apps started
        // by sessiond (`screen-app`).
        let asker = proc::process(peer.process).map_err(|err| util::strip_os_error(&err))?;
        if people::is_of_screen(&asker.domain_path) {
            return Err("no app is started beside the window server and the desktop".into());
        }
        if people::is_apart(&asker.domain_path) {
            return Err("no app is started beside a program that may have an administrator's \
                        work done"
                .into());
        }
        let shows = shows(self)?;
        let app = App {
            id,
            runs,
            descriptors: [&input, &output, &error],
            link: Some(&link),
            shows: if help.is_none() { shows } else { Shows::Nowhere },
            opens: Opens::InFront,
            // One that waits for the app has said by the link what it is given.
            activation: None,
            launched: None,
            beside: Some(peer.process),
            login: peer.login,
            domain: help.or_else(|| self.people.of(&user)),
        };
        self.start_app(files, &user, app)
    }

    /// `screen-app`: the desktop of screen session `number` starts the app
    /// `id` in it, as [`Authd::screen_terminal`] starts a terminal: what
    /// `launched` names of it, if the person chose a launcher.
    pub(super) fn screen_app(
        &mut self,
        files: &Files,
        number: u64,
        (id, launched): (&str, Option<&Launched>),
        (opens, activation): (Opens, Option<&str>),
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        if let Some(Err(why)) = launched.map(check_launched) {
            return screens::failed(&why);
        }
        if opens == Opens::InTerminal {
            return self.app_in_terminal(files, number, &user, (id, launched));
        }
        let null = match std::fs::File::open("/devices/null") {
            Ok(null) => OwnedFd::from(null),
            Err(err) => return screens::failed(&format!("cannot open /devices/null: {err}")),
        };
        let domain = self.people.of(&user);
        let app = App {
            id,
            runs: Runs::App(Started::Launched),
            descriptors: [&null; 3],
            link: None,
            shows: Shows::Screen(number),
            opens,
            activation: activation.filter(|_| opens == Opens::InFront),
            launched,
            beside: None,
            login: number,
            domain,
        };
        match self.start_app(files, &user, app) {
            Ok(process) => {
                audit!("{} started {id} in screen session {number}: process {process}", user.name);
                Answer::Done(process.to_string())
            }
            Err(why) => screens::failed(&why),
        }
    }

    /// Starts the app `id` in a terminal of `user`'s screen session
    /// `number`, for a program that has no window: what `launched` names of
    /// it. The terminal runs `bundle run`, as the person would there, which
    /// has authd start the app at that terminal.
    fn app_in_terminal(
        &mut self,
        files: &Files,
        number: u64,
        user: &User,
        (id, launched): (&str, Option<&Launched>),
    ) -> Answer {
        if let Err(why) = manifest::bundle::check_full_id(id) {
            return screens::failed(&format!("{}: {why}", accounts::shown(id)));
        }
        let mut command = vec![signin::TERMINAL, signin::RUNNER, "run"];
        if let Some(Launched { launcher, task }) = launched {
            command.extend(["--launcher", launcher]);
            command.extend(task.iter().flat_map(|task| ["--task", task]));
        }
        command.push(id);
        let command = (&*command, StartedFor::Person, None);
        match self.start_in_screen(files, number, user, command, Within::OwnDomain) {
            Ok(process) => {
                audit!(
                    "{} started {id} in a terminal in screen session {number}: process {process}",
                    user.name
                );
                Answer::Done(format!("{process} terminal"))
            }
            Err(why) => screens::failed(&why),
        }
    }

    /// Starts `app`'s runner as `user`: its process number.
    fn start_app(&self, files: &Files, user: &User, app: App<'_>) -> Result<u64, String> {
        manifest::bundle::check_full_id(app.id).map_err(|why| format!("{:?}: {why}", app.id))?;
        let names = self.names.ok_or("authd holds no names capability to start apps with")?;
        let groups = guest::other_groups(files, user);
        let line = app.line(user.uid)?;
        let proof = proof(&line, names, (user, &groups))?;
        let screen = match app.shows {
            Shows::Screen(screen) => Some(Some(screen)),
            Shows::At(_) => Some(None),
            Shows::Nowhere | Shows::Refused(_) => None,
        };
        let noted = match app.runs {
            Runs::App(how) => {
                screen.map(|screen| Note { uid: user.uid, screen, how, id: app.id.into() })
            }
            Runs::Command => None,
        };
        let runner = Runner {
            id: app.id,
            lends: app.runs == Runs::Command,
            descriptors: app.descriptors.map(AsFd::as_fd),
            link: app.link.map(AsFd::as_fd),
            proof: proof.as_fd(),
            shows: app.shows,
            opens: app.opens,
            activation: app.activation,
            launched: app.launched,
            beside: app.beside,
            login: app.login,
            domain: app.domain,
        };
        let folder = Path::new(run_notes::FOLDER);
        let mut process = None;
        let started = signin::start_runner(names, user, &groups, &runner, |number| {
            process = Some(number);
            let Some(note) = &noted else { return Ok(()) };
            run_notes::write(folder, number, note)
                .map_err(|err| format!("its note: {}", util::strip_os_error(&err)))
        });
        if started.is_err()
            && let Some(process) = process
        {
            run_notes::forget(folder, process);
        }
        started
    }

    /// [`shows`], for `peer`, which says it is on the desktop at `asked`. A
    /// console's desktop is taken for one only if its socket is the
    /// person's, in a folder that is theirs alone.
    fn shows(&self, peer: Peer, asked: &[u8]) -> Result<Shows, String> {
        let kind = proc::process(peer.process).ok().and_then(|process| process.login_kind);
        let screens: Vec<u64> = self.screens.numbers_of(peer.user).collect();
        Ok(match shows(peer.login, kind, &screens, &String::from_utf8_lossy(asked))? {
            Shows::At(_) if elevate::display(asked, peer.user).is_none() => {
                Shows::Refused(NOT_YOUR_DESKTOP.into())
            }
            shows => shows,
        })
    }

    /// `app-desktop`: a connection for the runner that is client `i` to the
    /// window server of the screen session its app shows on, with which app
    /// it is of written on it. Any other program is refused.
    pub(super) fn app_desktop(&mut self, i: usize, peer: Peer) -> Answer {
        let folder = Path::new(run_notes::FOLDER);
        let note = run_notes::read(folder, peer.process, peer.user);
        let Some((id, screen)) = note.and_then(|note| Some((note.id, note.screen?))) else {
            return refused("authd started no app on a desktop as this program");
        };
        self.hand(i, to_window_server(&screens::runners_socket(screen), &id))
    }

    /// `app-again`: the proof of another run of its app, for the runner that
    /// is client `i`, whose app was updated while it showed windows and asks
    /// to be started again. Any other program is refused.
    pub(super) fn app_again(&mut self, i: usize, files: &Files, peer: Peer) -> Answer {
        let folder = Path::new(run_notes::FOLDER);
        let Some(note) = run_notes::read(folder, peer.process, peer.user) else {
            return refused("authd started no app on a desktop as this program");
        };
        let user = files.users.entries().find(|user| user.uid == note.uid);
        let (Some(user), Some(names)) = (user, self.names) else {
            return refused("the account the app ran for is gone");
        };
        let groups = guest::other_groups(files, user);
        // Nobody asked for this run, so nobody is asked of its arguments:
        // it has none but the options of the run before it.
        let (id, uid, how) = (note.id, user.uid, note.how);
        let line = protocol::Request::Started { id, uid, how, by: None }.line();
        self.hand(i, proof(&line, names, (user, &groups)))
    }

    /// Answers client `i` with `connection`, or why there is none.
    fn hand(&mut self, i: usize, connection: Result<OwnedFd, String>) -> Answer {
        match connection {
            Ok(connection) => {
                self.clients[i].answer_fds = vec![connection];
                Answer::Done(String::new())
            }
            Err(why) => Answer::Refused(why),
        }
    }
}

/// A connection to the window server that takes runners at `socket`, on
/// which the app `id` was noted.
fn to_window_server(socket: &Path, id: &str) -> Result<OwnedFd, String> {
    let line = Noted(id.to_owned()).line().ok_or("no desktop takes that app's ID")?;
    connected(socket, &line, None)
        .map_err(|err| format!("the desktop is not reached: {}", util::strip_os_error(&err)))
}

impl Authd {
    /// `screen-ai-service`: what actionsd(8) needs in screen session
    /// `number`, whose window server starts it: with the answer to client
    /// `i` go the folder in which it keeps what it knows of the person,
    /// and a connection to bundled that speaks for their account. It is a
    /// connection for this start alone, so that no answer to an actionsd
    /// that ended reaches the next, and one that lost bundled starts again
    /// with another.
    pub(super) fn screen_ai_service(
        &mut self,
        i: usize,
        files: &Files,
        number: u64,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        let Some(names) = self.names else {
            return screens::failed("authd holds no names capability to open folders with");
        };
        let groups = guest::other_groups(files, &user);
        let store = ai_store::open(names, &user, &groups);
        match store.and_then(|store| Ok([store, to_bundled_for(user.uid)?])) {
            Ok(descriptors) => {
                self.clients[i].answer_fds = descriptors.into();
                Answer::Done(String::new())
            }
            Err(why) => screens::failed(&why),
        }
    }

    /// `screen-notifications`: a connection to notifyd that shows and
    /// answers what is told the person of screen session `number`, for the
    /// session's desktop. It has said whose it is, which notifyd takes from
    /// root alone, and so the desktop needs no right of its own.
    pub(super) fn screen_notifications(
        &mut self,
        i: usize,
        files: &Files,
        number: u64,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        match to_notifyd(Path::new(notifications::SOCKET), user.uid, number) {
            Ok(connection) => {
                self.clients[i].answer_fds = vec![connection];
                Answer::Done(String::new())
            }
            Err(why) => screens::failed(&why),
        }
    }
}

/// A connection to the notifyd at `socket` that is the desktop's of session
/// `session` of the account `account`.
fn to_notifyd(socket: &Path, account: u32, session: u64) -> Result<OwnedFd, String> {
    let request = notifications::Request::Desktop { account, session };
    let line = serde_json::to_string(&request).map_err(|err| err.to_string())? + "\n";
    connected(socket, &line, None).map_err(|err| {
        format!(
            "notifyd, which keeps the notifications, does not answer: {}",
            util::strip_os_error(&err)
        )
    })
}

/// Checks the IDs of `launched`, which become arguments of a program. The app
/// may have added the launcher itself, whose ID can be longer.
fn check_launched(launched: &Launched) -> Result<(), String> {
    check_added_id(&launched.launcher)?;
    launched.task.as_deref().map_or(Ok(()), check_way)
}

/// What a runner runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runs {
    /// The app, started so.
    App(Started),
    /// One command of the person's, which finds the app's data.
    Command,
}

/// An app to start, or a command that finds the data of one.
struct App<'a> {
    id: &'a str,
    runs: Runs,
    descriptors: [&'a OwnedFd; 3],
    link: Option<&'a OwnedFd>,
    shows: Shows,
    opens: Opens,
    activation: Option<&'a str>,
    launched: Option<&'a Launched>,
    beside: Option<u64>,
    login: u64,
    domain: Option<u32>,
}

impl App<'_> {
    /// What bundled is told of its run for the account `uid`.
    fn line(&self, uid: u32) -> Result<String, String> {
        let (id, by) = (self.id.to_owned(), self.beside);
        let request = match self.runs {
            Runs::App(how) => protocol::Request::Started { id, uid, how, by },
            Runs::Command => {
                protocol::Request::Lend { id, uid, by: by.ok_or("nobody asked for the command")? }
            }
        };
        Ok(request.line())
    }
}

/// A connection to bundled that says `line` as root, which is of a run for
/// `user`, with the tree as they and the groups `groups` see it, opened by
/// the names capability in slot `names`.
fn proof(line: &str, names: u32, (user, groups): (&User, &[u32])) -> Result<OwnedFd, String> {
    let tree = signin::open_tree(names, user, groups)?;
    tell_bundled(line, Some(tree.as_fd()))
}

/// Tells bundled that the home of the account `uid` is there, as its
/// person signs in and before a program of theirs runs: it moves what apps
/// kept in it before to where that is kept (ADR 1099). The sign-in waits
/// for none of it, and goes on whatever comes of it.
pub(super) fn tell_home(uid: u32) {
    if let Err(why) = tell_bundled(&protocol::Request::Home { uid }.line(), None) {
        eprintln!("authd: the apps' data in the home of user {uid} is not looked for: {why}");
    }
}

/// A connection to bundled that speaks for the account `uid`.
pub(super) fn to_bundled_for(uid: u32) -> Result<OwnedFd, String> {
    tell_bundled(&protocol::Request::Account { uid }.line(), None)
}

/// A connection to bundled that has said `line`, as root, with the
/// descriptor `fd` if there is one.
fn tell_bundled(line: &str, fd: Option<BorrowedFd<'_>>) -> Result<OwnedFd, String> {
    connected(Path::new(protocol::SOCKET), line, fd).map_err(|err| {
        format!("bundled, which keeps the apps, does not answer: {}", util::strip_os_error(&err))
    })
}

/// A connection to `socket` that has said `line`, with the descriptor `fd`
/// if there is one. This never waits: the server may be busy, and authd is
/// not to stop for it. The line is far shorter than what a new connection
/// takes at once. Whoever is handed the connection waits for its answers,
/// as on any other.
fn connected(socket: &Path, line: &str, fd: Option<BorrowedFd<'_>>) -> io::Result<OwnedFd> {
    let mut stream = sysapi::net::connect_now(socket)?;
    let said = match fd {
        Some(fd) => sysapi::net::send_once_with_fds(&stream, line.as_bytes(), &[fd])?,
        None => stream.write(line.as_bytes())?,
    };
    if said != line.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    stream.set_nonblocking(false)?;
    Ok(stream.into())
}

fn refused(why: &str) -> Answer {
    Answer::Refused(why.into())
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::{UnixListener, UnixStream};

    use super::*;

    /// A desktop a program may name that is no screen session's.
    const OWN: &str = "/tmp/runtime-1000/wayland-0";

    fn desktop(screen: u64) -> String {
        signin::wayland_display(screen)
    }

    /// Where the app of a program shows that is told why on the desktop
    /// alone.
    fn told(why: &str) -> Result<Shows, String> {
        Ok(Shows::Refused(why.into()))
    }

    #[test]
    fn an_app_asked_for_with_no_desktop_shows_nowhere() {
        for (login, kind) in
            [(412, LoginKind::Screen), (9, LoginKind::Console), (0, LoginKind::Job)]
        {
            assert_eq!(shows(login, Some(kind), &[412], ""), Ok(Shows::Nowhere));
        }
    }

    #[test]
    fn an_app_asked_for_in_a_screen_session_shows_there_and_nowhere_else() {
        let screen = Some(LoginKind::Screen);
        assert_eq!(shows(412, screen, &[412, 530], &desktop(412)), Ok(Shows::Screen(412)));
        // Neither a program's own desktop, nor another session's, the
        // person's own or not.
        for other in [OWN.to_string(), desktop(530), desktop(600), format!("{}/", desktop(412))] {
            let why = shows(412, screen, &[412, 530], &other).unwrap_err();
            assert!(why.contains(&other), "{why}");
        }
        // Nor in the session of another person, as from a program they left
        // there: the desktop is not its person's.
        assert_eq!(shows(412, screen, &[], &desktop(412)), told(NOT_YOUR_DESKTOP));
        assert_eq!(shows(412, screen, &[], OWN), told(NOT_YOUR_DESKTOP));
    }

    #[test]
    fn from_another_sign_in_any_desktop_the_person_is_signed_in_to_may_be_named() {
        for kind in [Some(LoginKind::Ssh), Some(LoginKind::Job), Some(LoginKind::Console), None] {
            assert_eq!(shows(9, kind, &[412], &desktop(412)), Ok(Shows::Screen(412)), "{kind:?}");
        }
        for kind in [Some(LoginKind::Ssh), Some(LoginKind::Job), Some(LoginKind::Web), None] {
            for (screens, asked) in [
                (&[412][..], OWN.to_string()),
                (&[412], desktop(600)),
                (&[], OWN.to_string()),
                (&[], desktop(600)),
            ] {
                assert_eq!(shows(9, kind, screens, &asked), told(NOT_YOUR_DESKTOP), "{kind:?}");
            }
        }
    }

    #[test]
    fn a_console_s_desktop_is_named_only_with_no_screen_session() {
        let console = Some(LoginKind::Console);
        assert_eq!(shows(9, console, &[], OWN), Ok(Shows::At(OWN.into())));
        assert_eq!(shows(9, console, &[412], OWN), told(SIGNED_IN_AT_SCREEN));
        assert_eq!(shows(9, console, &[412], &desktop(600)), told(SIGNED_IN_AT_SCREEN));
    }

    #[test]
    fn bundled_hears_which_program_asked_for_a_run() {
        let null = OwnedFd::from(std::fs::File::open("/dev/null").unwrap());
        let line = |runs, beside| {
            let app = App {
                id: "org.example.mail",
                runs,
                descriptors: [&null; 3],
                link: None,
                shows: Shows::Nowhere,
                opens: Opens::InFront,
                activation: None,
                launched: None,
                beside,
                login: 9,
                domain: None,
            };
            app.line(1000)
        };
        let asked = line(Runs::App(Started::Asked), Some(310)).unwrap();
        assert_eq!(asked, "started\torg.example.mail\t1000\tasked\t310\n");
        let launched = line(Runs::App(Started::Launched), None).unwrap();
        assert_eq!(launched, "started\torg.example.mail\t1000\tlaunched\t-\n");
        assert_eq!(line(Runs::Command, Some(310)).unwrap(), "lend\torg.example.mail\t1000\t310\n");
        assert!(line(Runs::Command, None).is_err());
    }

    #[test]
    fn only_an_id_of_a_launcher_or_a_task_becomes_an_argument() {
        let launched = |launcher: &str, task: Option<&str>| {
            check_launched(&Launched { launcher: launcher.into(), task: task.map(str::to_owned) })
        };
        assert_eq!(launched("list", None), Ok(()));
        assert_eq!(launched("list", Some("new-2")), Ok(()));
        // The ways that a manifest adds beside the tasks.
        assert_eq!(launched("list", Some("@sign-in")), Ok(()));
        let wrong = [("--help", None), ("", None), ("@sign-in", None), ("list", Some("a b"))];
        for (launcher, task) in wrong.into_iter().chain([("list", Some("@file-../x"))]) {
            assert!(launched(launcher, task).is_err(), "{launcher:?} {task:?}");
        }
    }

    #[test]
    fn a_window_server_reads_the_note_before_anything_of_the_runners() {
        let folder = std::env::temp_dir().join(format!("authd-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let socket = folder.join("wayland-0.apps");
        let id = "org.example.mail";
        assert!(to_window_server(&socket, id).is_err(), "nothing listens");
        let listener = UnixListener::bind(&socket).unwrap();
        let mut runner = UnixStream::from(to_window_server(&socket, id).unwrap());
        runner.write_all(b"app org.example.notes\n").unwrap();
        drop(runner);
        let mut said = String::new();
        listener.accept().unwrap().0.read_to_string(&mut said).unwrap();
        assert_eq!(said, "noted org.example.mail\napp org.example.notes\n");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn who_is_handed_a_connection_waits_for_its_answers() {
        let folder = std::env::temp_dir().join(format!("authd-connected-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let handed = connected(&socket, "ask\n", None).unwrap();
        let answers = std::thread::spawn(move || {
            let mut server = listener.accept().unwrap().0;
            let mut asked = [0; 4];
            server.read_exact(&mut asked).unwrap();
            assert_eq!(&asked, b"ask\n");
            std::thread::sleep(std::time::Duration::from_millis(50));
            server.write_all(b"ok\n").unwrap();
        });
        let mut answer = String::new();
        UnixStream::from(handed).read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "ok\n");
        answers.join().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_desktops_connection_says_first_whose_it_is() {
        let folder = std::env::temp_dir().join(format!("authd-notifyd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let socket = folder.join("socket");
        let refused = to_notifyd(&socket, 1000, 41).unwrap_err();
        assert!(refused.starts_with("notifyd, which keeps the notifications,"), "{refused}");
        let listener = UnixListener::bind(&socket).unwrap();
        let handed = to_notifyd(&socket, 1000, 41).unwrap();
        // What the desktop asks comes after it.
        UnixStream::from(handed).write_all(b"later\n").unwrap();
        let mut said = String::new();
        listener.accept().unwrap().0.read_to_string(&mut said).unwrap();
        let (first, rest) = said.split_once('\n').unwrap();
        let desktop = notifications::Request::Desktop { account: 1000, session: 41 };
        assert_eq!(serde_json::from_str::<notifications::Request>(first).unwrap(), desktop);
        assert_eq!(rest, "later\n");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_descriptor_goes_with_the_line_it_is_of() {
        let folder = std::env::temp_dir().join(format!("authd-with-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let tree = std::fs::File::open(&folder).unwrap();
        let _handed = connected(&socket, "ask\n", Some(tree.as_fd())).unwrap();
        let server = listener.accept().unwrap().0;
        let (mut asked, mut fds) = ([0; 16], Vec::new());
        let read = signin::receive(&server, &mut asked, &mut fds).unwrap();
        assert_eq!((&asked[..read], fds.len()), (&b"ask\n"[..], 1));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
