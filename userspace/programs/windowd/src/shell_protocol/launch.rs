// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps desktopd asks to have started (ADR 1203).
//!
//! windowd starts none itself in a screen session: it holds what is asked
//! for to what there is, and gives it to the session as a [`Start`], which
//! the session has started and answers with the process or with why there
//! is none. desktopd hears that with its own number for the start; the
//! session's is windowd's, so that the answer to one that a desktopd of
//! before asked for is not taken for another's.
//!
//! A command of the person's own (launchers(5)) comes in a sealed file, and
//! is started for the person alone, whose serial it takes. What starts
//! quietly at a sign-in has no serial, and is started only if it is what the
//! person's own launcher file says.
//!
//! The process tells whose the windows are that open ([`super::started`]).
//! What a person's input led to opens in front, and what came without one
//! opens behind ([`crate::activation`]). A program that runs already is
//! handed what the started one was asked for, and with it the token by which
//! its window comes in front. A terminal is given none: it never hands over,
//! and all that is typed in it would have the token. That goes for what runs
//! as the administrator too, which elevate(8) starts in a terminal.
//!
//! An app that an AI client may have opened ([`crate::desktop::for_client`])
//! goes the same way. desktopd hears what came of the client's acts once all
//! of their apps are open.

use std::ffi::CString;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use launchers::run::Command;
use smithay::reexports::wayland_server::backend::Handle;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use sysapi::time::monotonic_ns;
use window_protocols::shell::{Acted, FOLDER_MOST, How, ID_MOST, PRESS_MOST, manager, session};

use super::serials::{STARTS_MOST, Use};
use super::started::{First, TERMINAL};
use super::{Desktopd, Fault, cleaned, text_of};
use crate::shell::Shell;

/// How long a start waits for its answer, which says that the program
/// runs: longer than one takes to come from a slow disk.
const WAITS_NS: u64 = 30_000_000_000;

/// The most bytes of the words that say why an app was not started.
const WORDS_MOST: usize = 1024;

/// A start that the session is to have done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    /// The number it is answered by.
    pub token: u32,
    /// The launcher's ID.
    pub launcher: String,
    /// The task's ID, if one of the launcher's was asked for.
    pub task: Option<String>,
    /// The folder its program starts in, if one was asked for: an absolute
    /// path, which the person may not be let into.
    pub folder: Option<String>,
    /// Whose it is to be.
    pub how: How,
    /// Whether its program runs in a terminal's window.
    pub terminal: bool,
    /// Whether the person's input led to it.
    pub by_person: bool,
    /// The command of the person's own to start in place of what a launcher
    /// names. `launcher` is then the one of theirs it was started for, or
    /// empty.
    pub command: Option<Command>,
    /// The activation token that its program is given, if it is given one.
    pub activation: Option<String>,
}

/// A start that waits for its answer.
#[derive(Debug)]
struct Waiting {
    token: u32,
    /// The number desktopd gave it, until that desktopd is gone.
    asked: Option<u32>,
    /// The serial of the AI client's acts it is one of, if it is.
    for_client: Option<u32>,
    /// The number sessiond answers with, once it is asked.
    serial: Option<u32>,
    /// The launcher its windows belong to, or empty for none.
    launcher: String,
    /// When it was asked for, on the monotonic clock.
    asked_ns: u64,
    /// How its first window opens, until one has come by its token: that may
    /// be before the answer does.
    first: Option<First>,
}

/// Those that are being started.
#[derive(Debug, Default)]
pub struct Launches {
    last: u32,
    /// What the session has not taken yet. Each waits as well.
    queue: Vec<Start>,
    waiting: Vec<Waiting>,
    /// The acts of AI clients that wait for apps to open.
    opening: Vec<Opening>,
}

/// Acts of an AI client that opened apps.
#[derive(Clone, Copy, Debug)]
struct Opening {
    /// Their serial.
    serial: u32,
    /// How many of the apps have not opened yet.
    left: usize,
    /// What came of the acts, once the apps are open.
    outcome: Acted,
}

/// What desktopd asked for with `launch`.
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// desktopd's number for it, which the answer carries.
    pub token: u32,
    /// The launcher's ID.
    pub launcher: &'a CString,
    /// The task's ID, or nothing.
    pub task: &'a CString,
    /// The folder its program is to start in, or nothing.
    pub folder: &'a CString,
    /// The number of whose it is to be.
    pub how: u32,
    /// The serial of the input event that led to it.
    pub serial: u32,
}

/// What desktopd asked for with `run`.
#[derive(Debug)]
pub struct AskedRun<'a> {
    /// desktopd's number for it, which the answer carries.
    pub token: u32,
    /// The file that holds the command.
    pub command: OwnedFd,
    /// The ID of the person's own launcher it is started for, or nothing.
    pub launcher: &'a CString,
    /// Whether it runs in a terminal.
    pub terminal: bool,
    /// The number of whose it is to be.
    pub how: u32,
    /// The serial of the input event that led to it.
    pub serial: u32,
}

impl Launches {
    /// The number of the start of `launcher` that desktopd gave the number
    /// `asked`, which waits from here on.
    fn wait(&mut self, asked: u32, launcher: &str, first: First) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.waiting.push(Waiting {
            token: self.last,
            asked: Some(asked),
            for_client: None,
            serial: None,
            launcher: launcher.to_owned(),
            asked_ns: first.at_ns,
            first: Some(first),
        });
        self.last
    }

    /// What the session is to have started, since this was last asked.
    pub fn take(&mut self) -> Vec<Start> {
        core::mem::take(&mut self.queue)
    }

    /// sessiond was asked for the start `token`, and answers with `serial`.
    pub fn sessiond_has(&mut self, token: u32, serial: u32) {
        if let Some(waiting) = self.waiting.iter_mut().find(|waiting| waiting.token == token) {
            waiting.serial = Some(serial);
        }
    }

    /// The start that sessiond answers with `serial`, if one is.
    pub fn of_serial(&self, serial: u32) -> Option<u32> {
        let its = self.waiting.iter().find(|waiting| waiting.serial == Some(serial));
        its.map(|waiting| waiting.token)
    }

    /// The starts that sessiond was asked for and has not answered.
    pub fn with_sessiond(&self) -> Vec<u32> {
        let asked = self.waiting.iter().filter(|waiting| waiting.serial.is_some());
        asked.map(|waiting| waiting.token).collect()
    }

    /// desktopd is gone: what it asked for is started all the same, and
    /// answered to nobody.
    pub(super) fn let_go(&mut self) {
        for waiting in &mut self.waiting {
            (waiting.asked, waiting.for_client) = (None, None);
        }
        self.opening.clear();
    }

    /// The start `token`, which is answered.
    fn answered(&mut self, token: u32) -> Option<Waiting> {
        let at = self.waiting.iter().position(|waiting| waiting.token == token)?;
        Some(self.waiting.swap_remove(at))
    }

    /// Those that waited for longer than [`WAITS_NS`] at `now_ns`, which
    /// wait no more.
    fn expired(&mut self, now_ns: u64) -> Vec<Waiting> {
        let late = |waiting: &mut Waiting| now_ns.saturating_sub(waiting.asked_ns) > WAITS_NS;
        let late: Vec<Waiting> = self.waiting.extract_if(.., late).collect();
        self.queue.retain(|start| late.iter().all(|late| late.token != start.token));
        late
    }
}

impl Desktopd {
    /// Tells desktopd how what it asked about under `token` opens: by the
    /// token `activation`, in front if the person `pressed` something.
    fn say_opens(&self, token: u32, pressed: bool, activation: String) {
        let activation = CString::new(activation).unwrap_or_default();
        let args = [
            Argument::Uint(token),
            Argument::Uint(u32::from(pressed)),
            Argument::Str(Some(Box::new(activation))),
        ];
        self.tell(manager::OPENS_FOR, args);
    }

    /// Tells desktopd that the start it gave the number `token` was not
    /// done, and `why`, in words for the person.
    fn say_not_launched(&self, token: u32, why: &str) {
        let words = CString::new(&*cleaned(why, WORDS_MOST)).unwrap_or_default();
        let args = [Argument::Uint(token), Argument::Str(Some(Box::new(words)))];
        self.tell(manager::NOT_LAUNCHED, args);
    }

    /// The start `token` was done: its program is the process `process`.
    pub fn launched(&mut self, token: u32, process: u64) {
        let Some(waiting) = self.launches.answered(token) else { return };
        self.owners.started.add(process, &waiting.launcher, waiting.first);
        self.owners_changed();
        if let Some(asked) = waiting.asked {
            self.tell(manager::LAUNCHED, [Argument::Uint(asked)]);
        }
        if let Some(serial) = waiting.for_client {
            self.opened_for_client(serial, true);
        }
    }

    /// A program named `token` for a window of its own, at `now_ns`: `process`,
    /// if it is one of the person's own outside a sandbox. If a start waits
    /// for its window with that token, this is the window. Returns whether
    /// one does.
    pub fn came(&mut self, token: &str, process: Option<u64>, now_ns: u64) -> bool {
        let is_its = |first: &mut First| first.token.as_deref() == Some(token);
        let mut waiting = self.launches.waiting.iter_mut();
        if waiting.any(|waiting| waiting.first.take_if(is_its).is_some()) {
            return true;
        }
        let waits = self.owners.started.waits_for(token);
        if self.owners.started.came(token, process, now_ns) {
            self.owners_changed();
        }
        waits
    }

    /// Whether an AI client may have the app of `launcher` opened: one that
    /// menus list, and not a launcher that the person wrote, which holds any
    /// command and which a client that writes files can make.
    pub fn opens_for_client(&self, launcher: &str) -> bool {
        launchers::check_id(launcher).is_ok()
            && launchers::own::file_of(launcher).is_none()
            && self.owners.launchers.get(launcher).is_some_and(|known| known.listed)
    }

    /// Has the apps of `launchers` started for the AI client's acts under
    /// `serial`, in front only where the person was asked just now. Once all
    /// are, desktopd is told that `outcome` came of the acts, or that an app
    /// did not open.
    pub fn open_for_client(
        &mut self,
        serial: u32,
        launchers: Vec<String>,
        by_person: bool,
        outcome: Acted,
    ) {
        if launchers.is_empty() {
            return self.say_acted(serial, outcome);
        }
        let now_ns = monotonic_ns();
        self.answer_late(now_ns);
        if self.launches.waiting.len() + launchers.len() > STARTS_MOST {
            return self.say_acted(serial, Acted::NotOpened);
        }
        self.launches.opening.push(Opening { serial, left: launchers.len(), outcome });
        for launcher in launchers {
            let terminal = self.owners.launchers.get(&launcher).is_some_and(|known| known.terminal);
            let first = First { by_person, at_ns: now_ns, token: None };
            let token = self.launches.wait(0, &launcher, first);
            if let Some(waiting) = self.launches.waiting.last_mut() {
                (waiting.asked, waiting.for_client) = (None, Some(serial));
            }
            self.launches.queue.push(Start {
                token,
                launcher,
                task: None,
                folder: None,
                how: How::Person,
                terminal,
                by_person,
                command: None,
                activation: None,
            });
        }
    }

    /// One of the apps that the acts under `serial` open runs, or `did` not
    /// start.
    fn opened_for_client(&mut self, serial: u32, did: bool) {
        let opening = &mut self.launches.opening;
        let Some(at) = opening.iter().position(|opening| opening.serial == serial) else { return };
        opening[at].left -= 1;
        if !did {
            opening[at].outcome = Acted::NotOpened;
        }
        if opening[at].left == 0 {
            let Opening { outcome, .. } = opening.swap_remove(at);
            self.say_acted(serial, outcome);
        }
    }

    /// Tells desktopd what came of the acts it named by `serial`.
    pub fn say_acted(&self, serial: u32, outcome: Acted) {
        self.tell(manager::ACTED, [Argument::Uint(serial), Argument::Uint(outcome as u32)]);
    }

    /// The start `token` was not done, and `why`, in words for the person.
    pub fn not_launched(&mut self, token: u32, why: &str) {
        let Some(waiting) = self.launches.answered(token) else { return };
        self.did_not_launch(&waiting, why);
    }

    fn did_not_launch(&mut self, waiting: &Waiting, why: &str) {
        if let Some(asked) = waiting.asked {
            self.say_not_launched(asked, why);
        }
        if let Some(serial) = waiting.for_client {
            self.opened_for_client(serial, false);
        }
    }

    /// Has those that waited too long at `now_ns` wait no more.
    fn answer_late(&mut self, now_ns: u64) {
        for late in self.launches.expired(now_ns) {
            self.did_not_launch(&late, "The app did not start in time.");
        }
    }

    /// Why nothing starts for desktopd now, if nothing does.
    pub fn may_start(&self) -> Result<(), &'static str> {
        if self.session & session::LOCKED != 0 {
            return Err("The screen is locked.");
        }
        if self.session & session::FRONT == 0 {
            return Err("Another screen session shows.");
        }
        Ok(())
    }

    /// The command in `asked`, and whose it is to be; or why it cannot be
    /// asked for.
    fn may_run(
        &self,
        asked: &AskedRun<'_>,
        launcher: &str,
    ) -> Result<(How, Command), &'static str> {
        self.may_start()?;
        if !launcher.is_empty() && launchers::own::file_of(launcher).is_none() {
            return Err("There is no app of that name.");
        }
        let how = How::of(asked.how).ok_or("An app cannot be started that way.")?;
        if self.launches.waiting.len() == STARTS_MOST {
            return Err("Too many apps are being started.");
        }
        Ok((how, Command::unseal(&asked.command)?))
    }

    /// Why the start of `launcher`, with its `task` and in `folder` if they
    /// are not empty, cannot be asked for, if it cannot; or whose it is to
    /// be, and whether it runs in a terminal.
    fn may_launch(
        &self,
        launcher: &str,
        task: &str,
        folder: &str,
        how: u32,
    ) -> Result<(How, bool), &'static str> {
        self.may_start()?;
        let known = launchers::check_id(launcher).ok();
        let known = known.and_then(|()| self.owners.launchers.get(launcher));
        let known = known.ok_or("There is no app of that name.")?;
        // A page of the system's launcher is asked for as a task is.
        let page = || self.owners.launchers.command_of(launcher, Some(task)).is_some();
        // At sign-in the manifest of an app says how it starts, which only
        // its runner reads.
        let by_itself = || launcher.contains('/') && task == launchers::ways::AT_SIGN_IN;
        let is_known = || known.tasks.iter().any(|its| its.id == task) || page() || by_itself();
        if !task.is_empty() && !is_known() {
            return Err("The app has no such task.");
        }
        let how = How::of(how).ok_or("An app cannot be started that way.")?;
        let of_system = self.owners.launchers.of_system(launcher).is_some();
        // An app in its sandbox has no rights but its own.
        if how == How::Administrator && !of_system {
            return Err("Only the system's own programs run as the administrator.");
        }
        // Its sandbox holds none of the person's folders, and a name of one
        // would tell it what they have.
        if !folder.is_empty() && !of_system {
            return Err("Only the system's own programs start in a folder.");
        }
        if self.launches.waiting.len() == STARTS_MOST {
            return Err("Too many apps are being started.");
        }
        Ok((how, known.terminal))
    }
}

/// Has the app `asked` for started.
pub fn ask(shell: &mut Shell, asked: Asked<'_>) -> Result<(), Fault> {
    let id = |text| text_of(text, ID_MOST);
    let (launcher, task) = (id(asked.launcher)?, id(asked.task)?);
    let folder = text_of(asked.folder, FOLDER_MOST)?;
    if !folder.is_empty() && !folder.starts_with('/') {
        return Err(Fault(manager::BAD_TEXT, c"the folder of a launch is no absolute path"));
    }
    let now_ns = monotonic_ns();
    let desktopd = &mut shell.desktopd;
    desktopd.answer_late(now_ns);
    let (how, terminal) = match desktopd.may_launch(launcher, task, folder, asked.how) {
        Ok(may) => may,
        Err(why) => {
            desktopd.say_not_launched(asked.token, why);
            return Ok(());
        }
    };
    // What starts quietly spends nothing of the person's and opens behind.
    let quiet = how == How::Quiet;
    // The administrator's password is asked for once for each act.
    let what = if how == How::Administrator { Use::Request } else { Use::Starting };
    let by_person = !quiet && shell.person_asked(asked.serial, what);
    let how = if quiet { How::Person } else { how };
    if how == How::Administrator && !by_person {
        // The question for a password never comes up by itself.
        let why = "Only the person can start something as the administrator.";
        shell.desktopd.say_not_launched(asked.token, why);
        return Ok(());
    }
    let has_windows = how == How::Person && !terminal && launcher != TERMINAL;
    let at_ns = if by_person { shell.person_asked_at(asked.serial, now_ns) } else { now_ns };
    let activation = (by_person && has_windows).then(|| shell.token_of_start(at_ns));
    let launches = &mut shell.desktopd.launches;
    let first = First { by_person, at_ns, token: activation.clone() };
    let token = launches.wait(asked.token, launcher, first);
    let [task, folder] =
        [task, folder].map(|text| Some(text.to_owned()).filter(|text| !text.is_empty()));
    launches.queue.push(Start {
        token,
        launcher: launcher.to_owned(),
        task,
        folder,
        how,
        terminal,
        by_person,
        command: None,
        activation,
    });
    Ok(())
}

/// What desktopd asks with `open_for`.
#[derive(Clone, Copy, Debug)]
pub struct AskedFor<'a> {
    /// desktopd's number for it, which the answer carries.
    pub token: u32,
    /// The launcher that it is about to start itself.
    pub launcher: &'a CString,
    /// The ID of the bundle that asked for it, or nothing.
    pub app: &'a CString,
    /// The activation token that came with it, or nothing.
    pub press: &'a CString,
}

/// Says how what desktopd starts for another program opens.
pub fn ask_for(shell: &mut Shell, handle: &Handle, asked: AskedFor<'_>) -> Result<(), Fault> {
    let (launcher, app) = (text_of(asked.launcher, ID_MOST)?, text_of(asked.app, ID_MOST)?);
    let press = text_of(asked.press, PRESS_MOST)?;
    let app = Some(app).filter(|app| !app.is_empty());
    let opens = shell.opens_for(handle, launcher, app, press, monotonic_ns());
    shell.desktopd.say_opens(asked.token, opens.pressed, opens.token);
    Ok(())
}

/// Says how `launcher` opens, which desktopd starts itself for the person's
/// input `serial` in the desktop, under desktopd's number `token`.
pub fn ask_here(
    shell: &mut Shell,
    token: u32,
    launcher: &CString,
    serial: u32,
) -> Result<(), Fault> {
    let launcher = text_of(launcher, ID_MOST)?;
    let pressed = shell.person_asked(serial, Use::Starting);
    let at_ns = shell.person_asked_at(serial, monotonic_ns());
    let activation = pressed.then(|| shell.opens_here(launcher, at_ns));
    shell.desktopd.say_opens(token, pressed, activation.unwrap_or_default());
    Ok(())
}

/// Whether `command`, in a terminal or not, is what the file in `folder`
/// of the person's own launcher `launcher` says.
fn is_saved(folder: &Path, launcher: &str, command: &Command, terminal: bool) -> bool {
    let Some(file) = launchers::own::file_of(launcher) else { return false };
    let path = folder.join(format!("{file}.json"));
    let Ok(Some(text)) = settings_file::read_within(&path, launchers::own::FILE_MAX) else {
        return false;
    };
    let saved = launchers::own::Own::parse(file, &text);
    saved.is_ok_and(|(own, _)| own.command == *command && own.terminal == terminal)
}

/// Has the command of the person's own started that `asked` holds. Nothing
/// but what the person did leads to one: a program that got hold of the
/// desktop's connection would run anything with it.
pub fn ask_run(shell: &mut Shell, asked: &AskedRun<'_>) -> Result<(), Fault> {
    let launcher = text_of(asked.launcher, ID_MOST)?;
    let now_ns = monotonic_ns();
    shell.desktopd.answer_late(now_ns);
    let may = shell.desktopd.may_run(asked, launcher).and_then(|(how, command)| {
        let what = if how == How::Administrator { Use::Request } else { Use::Starting };
        let may = if how == How::Quiet {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let folder = home.map(|home| home.join(launchers::own::PERSONAL));
            let folder = shell.desktopd.own_launchers.as_ref().or(folder.as_ref());
            folder.is_some_and(|folder| is_saved(folder, launcher, &command, asked.terminal))
        } else {
            shell.person_asked(asked.serial, what)
        };
        may.then_some((how, command)).ok_or("Only the person can start a command of their own.")
    });
    let (how, command) = match may {
        Ok(may) => may,
        Err(why) => {
            shell.desktopd.say_not_launched(asked.token, why);
            return Ok(());
        }
    };
    // elevate says its answer in a terminal.
    let terminal = asked.terminal || how == How::Administrator;
    let owner = if launcher.is_empty() && terminal { TERMINAL } else { launcher };
    let by_person = how != How::Quiet;
    let how = if by_person { how } else { How::Person };
    let at_ns = if by_person { shell.person_asked_at(asked.serial, now_ns) } else { now_ns };
    let activation = (by_person && !terminal).then(|| shell.token_of_start(at_ns));
    let launches = &mut shell.desktopd.launches;
    let first = First { by_person, at_ns, token: activation.clone() };
    let token = launches.wait(asked.token, owner, first);
    launches.queue.push(Start {
        token,
        launcher: launcher.to_owned(),
        task: None,
        folder: None,
        how,
        terminal,
        by_person,
        command: Some(command),
        activation,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_is_not_answered_in_time_waits_no_more_and_is_not_done_late() {
        let mut launches = Launches::default();
        for (token, at_ns) in [(1, 5), (2, 6)] {
            let launcher = "terminal".to_owned();
            let first = Some(First { by_person: true, at_ns, token: None });
            launches.waiting.push(Waiting {
                token,
                asked: Some(token),
                for_client: None,
                serial: None,
                launcher: launcher.clone(),
                asked_ns: at_ns,
                first,
            });
            launches.queue.push(Start {
                token,
                launcher,
                task: None,
                folder: None,
                how: How::Person,
                terminal: false,
                by_person: true,
                command: None,
                activation: None,
            });
        }
        assert!(launches.expired(5 + WAITS_NS).is_empty());
        let late = launches.expired(6 + WAITS_NS);
        assert_eq!(late.iter().map(|late| late.token).collect::<Vec<_>>(), [1]);
        assert_eq!(launches.take().iter().map(|start| start.token).collect::<Vec<_>>(), [2]);
        assert!(launches.answered(1).is_none() && launches.answered(2).is_some());
    }
}
