// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window server from its start to its end: what windowd waits on,
//! and what it does when each speaks.
//!
//! windowd is one thread that waits in poll(2) for the display layer,
//! consoled, inputd, notifyd, each device, each program and the next
//! frame's time. Nothing it does between two waits waits itself.
//!
//! It goes on without consoled, inputd and notifyd, and asks each
//! again when it is away (ADRs 0845 and 0849).
//!
//! A screen session's window server (`--serve --screen`) has no
//! consoled loan: its holder is lent the front by sessiond, which it
//! hears on the link (`screen_link`). It returns the front when
//! sessiond asks, tells sessiond what the person set of locking, and
//! sends the keys that ask for a console or for the lock.
//!
//! While consoled says that something reads the screens to the person,
//! it keeps the desktop's screen reader running, and passes what the
//! reader has said and shown in braille to consoled (ADRs 0881 and
//! 0882).
//!
//! It ends when the person ends the desktop, with Ctrl+Alt+Backspace or
//! a signal, or when it is asked to be started again, with SIGUSR2:
//! `desktop`, which started it, then starts another in its place
//! (ADR 0847).

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use display::abi::DisplayEvent;
use display::loan::Told;
use display::loan::reader::Speech;
use sysapi::poll::{PollFd, poll};
use sysapi::signal::Caught;
use sysapi::{fd, process, time};

use crate::borrowed::{self, Borrowed};
use crate::clients::{App, Who};
use crate::desktop::Desktop;
use crate::devices::{self, Devices};
use crate::keeper;
use crate::keys::Chord;
use crate::link::Card;
use crate::look::Places;
use crate::notices::{Notice, Notices};
use crate::pointer::Pointers;
use crate::reader::child::Child;
use crate::screen_link::{Said, Says, ScreenLink};
use crate::settings::{self, Locking, Settings};
use crate::socket::Listening;

/// SIGTERM, SIGHUP or SIGINT came: the desktop is to end.
pub static END: Caught = Caught::new();

/// SIGUSR2 came: the window server is to end so that `desktop` starts
/// it again, as after an update.
pub static AGAIN: Caught = Caught::new();

/// SIGUSR1 came: the settings files changed, and are to be read again
/// (windowd.json(5)).
pub static RELOAD: Caught = Caught::new();

/// SIGCHLD came: the screen reader, the one program the window server
/// starts, may have ended.
pub static CHILD: Caught = Caught::new();

/// What the person is told when the screen reader had ended and runs
/// again.
const READER_AGAIN: &str = "The screen reader started again";

/// The last text console that Ctrl+Alt+F1 to F6 ask sessiond for.
const CONSOLES_MOST: u32 = 6;

/// How many of the layer's events are read at once.
const EVENTS: usize = 32;

/// How a window server that ran ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The person ended the desktop.
    ByPerson,
    /// It was asked to be started again.
    ToStartAgain,
}

/// What a wait ended for.
#[derive(Debug, Default)]
struct Woke {
    signal: bool,
    layer: bool,
    consoled: bool,
    link: bool,
    inputd: bool,
    program_came: bool,
    notifyd: bool,
    /// The devices that wrote, as places in [`Devices::waited_on`].
    devices: Vec<usize>,
    /// The programs that wrote, as places in [`Desktop::waited_on`].
    programs: Vec<usize>,
    /// The runners' and the apps' sockets that spoke, as places in
    /// [`Apps::waited_on`](crate::apps::Apps::waited_on).
    apps: Vec<usize>,
}

/// A window server that runs.
pub struct Session {
    /// The desktop.
    pub desktop: Desktop<Card>,
    /// The keyboards and pointers.
    pub devices: Devices,
    /// The loan of the screens.
    pub borrowed: Borrowed,
    /// The sockets the programs and the runners of apps connect to.
    pub listening: Listening,
    /// The read end of the pipe the signals wake the wait through.
    pub woken: File,
    /// The person's settings file, if their home folder is known.
    pub personal: Option<PathBuf>,
    /// Where themes and fonts are read from.
    pub places: Places,
    /// The connection to notifyd.
    pub notices: Notices,
    /// The desktop's screen reader.
    pub reading: Child,
    /// The pipe to the `desktop` that keeps this window server, until
    /// it was told that the desktop shows.
    pub says_shown: Option<OwnedFd>,
    /// The link to sessiond, for a window server of a screen session.
    pub screen: Option<Screen>,
}

/// A screen session's link to sessiond, and what was last said on it
/// of locking.
#[derive(Debug)]
pub struct Screen {
    /// The link.
    pub link: ScreenLink,
    /// What sessiond was last told of locking.
    told: Option<Locking>,
}

impl Screen {
    /// A screen session whose link is `link`, which has been told
    /// nothing yet.
    pub fn new(link: ScreenLink) -> Screen {
        Screen { link, told: None }
    }

    /// Tells sessiond `locking` unless it was told that.
    fn tell(&mut self, locking: Locking) {
        if self.told != Some(locking) {
            self.told = Some(locking);
            self.link.say(Says::Settings(locking));
        }
    }
}

impl Session {
    /// Runs the window server to its end. Returns how it ended.
    ///
    /// # Errors
    ///
    /// Why the desktop cannot go on, for the person to read.
    pub fn run(&mut self) -> Result<Ended, String> {
        self.lay_settings()?;
        loop {
            for said in self.desktop.said() {
                eprintln!("desktop: {said}");
            }
            if let Some(lights) = self.desktop.lights() {
                self.devices.light(lights);
            }
            self.keep_choices();
            self.read_out();
            match self.desktop.asked() {
                Some(Chord::End) => return Ok(Ended::ByPerson),
                Some(Chord::Console(console)) => self.leave_for(console)?,
                Some(Chord::Lock) => self.ask_to_lock(),
                None => {}
            }
            let now = time::monotonic_ns();
            if self.desktop.due(now).is_some_and(|due| due <= now) {
                self.desktop.draw(now).map_err(|err| err.to_string())?;
                continue;
            }
            self.notices.tick(now);
            self.ask_again(now);
            if self.look_after_reader(now) {
                continue;
            }
            let due = [
                self.desktop.due(now),
                self.notices.due(),
                self.borrowed.due(),
                self.devices.due(),
                self.reading.due(),
            ];
            let due = due.into_iter().flatten().min();
            let until = due.map(|due| Duration::from_nanos(due.saturating_sub(now)));
            let woke = self.wait(until).map_err(|err| format!("poll: {err}"))?;
            if let Some(ended) = self.hear(woke)? {
                return Ok(ended);
            }
        }
    }

    /// Reads the settings files and has the desktop be as they say.
    /// What is wrong in them is said on the standard error.
    fn lay_settings(&mut self) -> Result<(), String> {
        let files = [Some(Path::new(settings::SYSTEM)), self.personal.as_deref()];
        let (mut settings, mut wrong) = Settings::read(files.into_iter().flatten());
        settings.locale = settings.locale.following(&|name| std::env::var(name).ok());
        let (dress, more) = self.desktop.dress().as_set(&settings.look, &self.places);
        wrong.extend(more);
        let (pointers, more) =
            Pointers::as_set(&settings.pointer, settings.look.still, &self.places.pointers);
        wrong.extend(more);
        for wrong in wrong {
            eprintln!("desktop: {wrong}");
        }
        self.desktop.dress_in(dress);
        self.desktop.point_with(pointers);
        if let Some(screen) = &mut self.screen {
            screen.tell(settings.session);
        }
        self.desktop.set(&settings).map_err(|err| err.to_string())
    }

    /// Keeps what the person chose, from a window's menu or by a key
    /// of the desktop's, in their settings file. A choice that cannot
    /// be kept holds until the settings are next read.
    fn keep_choices(&mut self) {
        for (app, lets) in self.desktop.chosen() {
            let kept = match &self.personal {
                Some(file) => settings::keep_app(file, &app, lets),
                None => Err("HOME is not set".to_owned()),
            };
            if let Err(why) = kept {
                eprintln!("desktop: the choice for {app} is not kept: {why}");
            }
        }
        for choice in self.desktop.chose() {
            let kept = match &self.personal {
                Some(file) => settings::keep_choice(file, &choice),
                None => Err("HOME is not set".to_owned()),
            };
            if let Err(why) = kept {
                eprintln!("desktop: `{}` is not kept: {why}", choice.name());
            }
        }
    }

    /// Asks consoled and inputd again, whichever is away and due to be
    /// asked at `now_ns`: consoled to let the desktop stand in its
    /// console again, inputd for the keyboards and pointers.
    fn ask_again(&mut self, now_ns: u64) {
        let Session { desktop, borrowed, devices, .. } = self;
        let holder = || desktop.holder().file().as_fd();
        borrowed.stand_again(now_ns, || borrowed::lendable(holder()));
        devices.ask_again(now_ns, || devices::named(holder()));
    }

    /// Passes what the screen reader has said, and the text screen it
    /// shows in braille, to consoled. What it said while the desktop
    /// is not in front is dropped: another has the screens, and speaks.
    /// Its text screen is passed on all the same, since the reader
    /// sends it once and consoled shows it only while the desktop has
    /// the screens.
    fn read_out(&mut self) {
        let (speech, screen) = self.desktop.read_out();
        if self.desktop.front() {
            for speech in speech {
                self.borrowed.say(speech);
            }
        }
        if let Some(screen) = screen {
            self.borrowed.show(&screen);
        }
    }

    /// Looks after the screen reader's process at `now_ns`: one that
    /// was just started is taken in as the reader. Returns whether one
    /// was, and the desktop has something to tell it.
    fn look_after_reader(&mut self, now_ns: u64) -> bool {
        let Some(started) = self.reading.look_after(now_ns) else { return false };
        let taken = Who::connected(&started.connection, process::euid(), None)
            .and_then(|who| self.desktop.take_in_reader(started.connection, who));
        if let Err(error) = taken {
            eprintln!("desktop: the screen reader was not taken in: {error}");
            return false;
        }
        if started.again {
            // For a person who hears it, and for one who reads it.
            self.borrowed.say(Speech::Say(READER_AGAIN.to_owned()));
            let notice = Notice {
                from: "Desktop".to_owned(),
                title: READER_AGAIN.to_owned(),
                body: String::new(),
                critical: false,
                seconds: None,
            };
            self.desktop.notified(now_ns, notice);
        }
        true
    }

    /// Asks sessiond to lock the screen. A desktop that is not a screen
    /// session's has nothing to lock.
    fn ask_to_lock(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(Says::Lock);
        }
    }

    /// Has `console` show. A screen session asks sessiond, which has
    /// the front returned and shows the console; sessiond lends the
    /// text consoles 1 to 6, and a key for another asks for nothing.
    /// Otherwise the screens are given back to consoled.
    fn leave_for(&mut self, console: u32) -> Result<(), String> {
        if let Some(screen) = &mut self.screen {
            if (1..=CONSOLES_MOST).contains(&console) {
                screen.link.say(Says::Console(console));
            }
            return Ok(());
        }
        let leaves = self.borrowed.leaves_for(console);
        if leaves.map_err(|err| format!("consoled: {err}"))? {
            // A desktop that is not in front has nothing to give back.
            let _ = self.desktop.holder().give_back();
        }
        Ok(())
    }

    /// Waits until something windowd waits on speaks, or `until` passes.
    fn wait(&self, until: Option<Duration>) -> io::Result<Woke> {
        let heard = libc::POLLIN;
        // consoled is waited for to take more while speech or a text
        // screen waits to be written to it.
        let consoled = if self.borrowed.writes() { heard | libc::POLLOUT } else { heard };
        // What consoled told with its answer is there to hear already.
        let told = self.borrowed.told_early();
        let until = if told { Some(Duration::ZERO) } else { until };
        // sessiond is waited for to take more while lines wait.
        let link_events = match &self.screen {
            Some(screen) if screen.link.writes() => heard | libc::POLLOUT,
            _ => heard,
        };
        let mut fds = vec![
            PollFd::new(self.woken.as_fd(), heard),
            PollFd::new(self.desktop.holder().file().as_fd(), heard),
            PollFd::optional(self.borrowed.consoled(), consoled),
            PollFd::optional(self.devices.inputd(), heard),
            PollFd::new(self.listening.listener.as_fd(), heard),
            PollFd::optional(self.notices.waited_on(), heard),
            PollFd::optional(self.link_waited_on(), link_events),
        ];
        let fixed = fds.len();
        fds.extend(self.devices.waited_on().map(|fd| PollFd::new(fd, heard)));
        let devices = fds.len() - fixed;
        fds.extend(self.desktop.waited_on().map(|fd| PollFd::new(fd, heard)));
        let programs = fds.len() - fixed - devices;
        fds.extend(self.listening.apps.waited_on().map(|fd| PollFd::new(fd, heard)));
        match poll(&mut fds, until) {
            // A signal's byte is in the pipe, which the next wait finds.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(Woke::default()),
            polled => polled?,
        };
        // A closed end and an error are found by reading, as bytes are.
        let spoke = |fd: &PollFd<'_>| fd.revents() != 0;
        let places = |fds: &[PollFd<'_>]| {
            let spoke = fds.iter().enumerate().filter(|(_, fd)| spoke(fd));
            spoke.map(|(at, _)| at).collect::<Vec<usize>>()
        };
        Ok(Woke {
            signal: spoke(&fds[0]),
            layer: spoke(&fds[1]),
            consoled: told || spoke(&fds[2]),
            inputd: spoke(&fds[3]),
            program_came: spoke(&fds[4]),
            notifyd: spoke(&fds[5]),
            link: spoke(&fds[6]),
            devices: places(&fds[fixed..fixed + devices]),
            programs: places(&fds[fixed + devices..fixed + devices + programs]),
            apps: places(&fds[fixed + devices + programs..]),
        })
    }

    /// The link to sessiond, to wait on, if there is one that is not
    /// hung up.
    fn link_waited_on(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        self.screen.as_ref().and_then(|screen| screen.link.waited_on())
    }

    /// Hears sessiond, and returns the front when it asks.
    fn hear_link(&mut self) {
        let Some(screen) = &mut self.screen else { return };
        screen.link.write();
        for said in screen.link.hear() {
            // `front`, `locked`, `unlocked` and `console-done` are kept
            // as the link's state; the layer says when the front is
            // here.
            if let Said::GiveBack(_) = said {
                // A desktop that is not in front has nothing to give
                // back.
                let _ = self.desktop.holder().give_back();
            }
        }
    }

    /// Hears what `woke` says spoke. Returns how the window server is
    /// to end, if it is.
    fn hear(&mut self, woke: Woke) -> Result<Option<Ended>, String> {
        if woke.signal {
            // The bytes only woke the wait: the flags say which came.
            let _ = (&self.woken).read(&mut [0u8; 64]);
        }
        // A person who ends the desktop is not answered with another.
        if END.take() {
            return Ok(Some(Ended::ByPerson));
        }
        if AGAIN.take() {
            return Ok(Some(Ended::ToStartAgain));
        }
        if RELOAD.take() {
            self.lay_settings()?;
        }
        // A reader that ended is found by the next turn of the loop.
        CHILD.take();
        if woke.layer {
            self.hear_layer()?;
        }
        if woke.consoled {
            let now = time::monotonic_ns();
            self.borrowed.write();
            for told in self.borrowed.hear(now) {
                match told {
                    Told::Prompt(asked) => self.desktop.asks(now, asked),
                    Told::Reader(readers) => self.reading.want(readers.any()),
                    Told::Key(typed) => self.desktop.typed(now, typed),
                    // A braille display's key asked for a console.
                    Told::Console(console) => self.leave_for(console)?,
                }
            }
        }
        if woke.link {
            self.hear_link();
        }
        if woke.inputd {
            self.devices.inputd_wrote(time::monotonic_ns(), &mut self.desktop);
        }
        if woke.program_came {
            self.take_in();
        }
        if woke.notifyd {
            let now = time::monotonic_ns();
            for notice in self.notices.read(now) {
                self.desktop.notified(now, notice);
            }
        }
        self.hear_apps(woke.apps);
        self.devices.devices_wrote(woke.devices, &mut self.desktop);
        self.desktop.programs_wrote(woke.programs);
        Ok(None)
    }

    /// Tells the desktop the events of the display layer that wait.
    fn hear_layer(&mut self) -> Result<(), String> {
        let mut bytes = [0u8; EVENTS * DisplayEvent::SIZE];
        loop {
            let read = self.desktop.holder().file().events(&mut bytes);
            let read = read.map_err(|err| format!("the display layer: {err}"))?;
            for event in display::wire::events(&bytes[..read]) {
                self.desktop.layer_said(&event).map_err(|err| err.to_string())?;
            }
            if read < bytes.len() {
                break;
            }
        }
        // The first frame on a screen: the desktop came up (ADR 0891).
        // A `desktop` that is gone is not there to be told.
        if self.desktop.showed()
            && let Some(says_shown) = self.says_shown.take()
        {
            let _ = fd::write(&says_shown, keeper::SHOWN);
        }
        Ok(())
    }

    /// Takes in the programs that connected to the desktop's socket.
    fn take_in(&mut self) {
        while let Ok((stream, _)) = self.listening.listener.accept() {
            self.take_in_from(stream, None);
        }
    }

    /// Hears the runners and the apps' sockets that spoke, and takes in
    /// the programs that came through an app's socket.
    fn hear_apps(&mut self, spoke: Vec<usize>) {
        // A runner is a program that could show windows itself.
        let user = process::euid();
        let may_bring = |runner: &UnixStream| Who::connected(runner, user, None).is_ok();
        for (stream, app) in self.listening.apps.hear(spoke, may_bring) {
            self.take_in_from(stream, Some(app));
        }
    }

    /// Takes in the program at the other end of `stream`, which came
    /// through the socket of `app` if that is one.
    fn take_in_from(&mut self, stream: UnixStream, app: Option<Arc<App>>) {
        let taken = Who::connected(&stream, process::euid(), app)
            .and_then(|who| self.desktop.take_in(stream, who));
        if let Err(error) = taken {
            eprintln!("desktop: a program that connected was not taken in: {error}");
        }
    }

    /// Ends the window server, which ended as `ended` says, or with an
    /// error if it says nothing. The screens are given back, but not
    /// by a server that is started again: its last picture stays on
    /// them until the next one's first (consoled(8)), with no console
    /// between.
    pub fn end(&mut self, ended: Option<Ended>) {
        self.reading.end();
        self.desktop.write_places();
        for said in self.desktop.said() {
            eprintln!("desktop: {said}");
        }
        if ended != Some(Ended::ToStartAgain) {
            // In the back there is nothing to give back.
            let _ = self.desktop.holder().give_back();
        }
    }
}
