// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window server from its start to its end: what windowd waits on,
//! and what it does when each speaks.
//!
//! windowd is one thread that waits in poll(2) for the display layer,
//! consoled, inputd, notifyd, each device, each program and the next
//! frame's time. Nothing it does between two waits waits itself: what the
//! person's settings file is to hold is written on a thread of its own.
//!
//! It goes on without consoled, inputd and notifyd, and asks each
//! again when it is away (ADRs 0845 and 0849).
//!
//! A screen session's window server (`--serve --screen`) has no
//! consoled loan: its holder is lent the front by sessiond, which it
//! hears on the link (`screen_link`). It returns the front when
//! sessiond asks, tells sessiond what the person set of locking and how
//! their desktop looks, and sends the keys that ask for a console or for
//! the lock. While sessiond says the session is locked, the toplevels
//! are suspended and no banner shows. A link that hung up is made again
//! at sessiond's `screens` socket, as sessiond starts again
//! (sessiond(8)).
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

mod desktopd;
pub mod kept;

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use std::os::unix::fs::FileExt;

use display::abi::DisplayEvent;
use display::loan::reader::Speech;
use display::loan::{Asked, Told};
use display::screen_link::Look;
use radix_abi::file::socket_peer;
use screen_loan::{Borrowed, Retry, lendable};
use sysapi::poll::{PollFd, poll_until};
use sysapi::signal::Caught;
use sysapi::{fd, kernel, net, process, time};
use window_frame::theme::Size;
use window_protocols::power::State;
use window_protocols::shell::How;

use crate::app_list::AppList;
use crate::apps;
use crate::by_time::{ByTime, ClockSet};
use crate::clients::{App, Serves, Who};
use crate::consent::service::Service;
use crate::desktop::Desktop;
use crate::desktop_program::Program;
use crate::devices::{self, Devices};
use crate::keeper;
use crate::keys::Chord;
use crate::link::Card;
use crate::log;
use crate::look::Places;
use crate::notices::{News, Notice, Notices};
use crate::permissions::link::Link;
use crate::pointer::Pointers;
use crate::presses;
use crate::reader::child::Child;
use crate::screen_link::{Said, Says, ScreenLink, Step, VolumeKey};
use crate::screen_picture::saving::Saver;
use crate::settings::{Files, Locking, Looks, OwnScreens, SignIn};
use crate::shell_protocol::launch::Start;
use crate::socket::Listening;
use crate::stuck;
use crate::terminal;

pub use desktopd::Up;

/// The number of the login session windowd runs in, which is its screen
/// session's.
///
/// # Errors
///
/// What the kernel refuses to say it with.
pub fn login() -> io::Result<u64> {
    // What it says of who made a pair of sockets, as of any connection.
    let (_other, ours) = UnixStream::pair()?;
    let peer = socket_peer(&kernel::SYS, kernel::slot_of(&ours)).map_err(kernel::io_error)?;
    Ok(peer.login)
}

/// SIGTERM, SIGHUP or SIGINT came: the desktop is to end.
pub static END: Caught = Caught::new();

/// SIGUSR2 came: the window server is to end so that `desktop` starts
/// it again, as after an update.
pub static AGAIN: Caught = Caught::new();

/// SIGUSR1 came: the settings files changed, and are to be read again
/// (windowd.json(5)).
pub static RELOAD: Caught = Caught::new();

/// SIGCHLD came: a program the window server started, as the screen reader
/// or desktopd, may have ended.
pub static CHILD: Caught = Caught::new();

/// What the person is told when the screen reader had ended and runs
/// again.
const READER_AGAIN: &str = "The screen reader started again";

/// How long sessiond has to say which programs that run were started for a
/// launcher. It answers in its next turn: one that does not, as it is started
/// again itself, is not to keep the desktop from coming up.
const LAUNCHERS_WITHIN_NS: u64 = 500_000_000;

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
    /// An AI client waits for its service.
    client_waits: bool,
    /// A settings file may have changed.
    settings: bool,
    /// bundled wrote.
    app_list: bool,
    /// bundled wrote of what apps may.
    permissions: bool,
    presses: bool,
    /// The clock was set.
    clock: bool,
    inputd: bool,
    program_came: bool,
    notifyd: bool,
    /// A picture of the screen is ready for the clipboard.
    pictured: bool,
    /// Something came of the launchers that apps add.
    added: bool,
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
    /// The settings files, the system's and the person's.
    pub files: Files,
    /// Where themes and fonts are read from.
    pub places: Places,
    /// The theme, for one that goes by the time of day.
    pub theme: ByTime,
    /// What rings when the clock is set, if the system has such a timer.
    pub clock: Option<ClockSet>,
    /// The connection to notifyd.
    pub notices: Notices,
    /// The desktop's screen reader.
    pub reading: Child,
    /// The service that answers AI clients, in a screen session.
    pub service: Option<Service>,
    /// desktopd's process, in a screen session.
    pub desktopd: Option<Program>,
    /// The launchers of the person's bundles, once desktopd was started.
    pub app_list: Option<AppList>,
    /// The link to bundled for what apps may, in a screen session.
    pub permissions: Option<Link>,
    /// The link to authd for what the person did, in a screen session.
    pub presses: Option<presses::Link>,
    /// The word to sessiond that the desktop is up, until it is said.
    pub up: Option<Up>,
    /// The pipe to the `desktop` that keeps this window server, until
    /// it was told that the desktop shows.
    pub says_shown: Option<OwnedFd>,
    /// The link to sessiond, for a window server of a screen session.
    pub screen: Option<Screen>,
    /// What saves the pictures of the screen, once one was taken.
    pub saver: Option<Saver>,
}

/// Where the window server of a screen session connects when sessiond
/// started again, to be its link again (sessiond(8)).
pub const SCREENS: &str = "/system/live/sessiond/screens";

/// A screen session's link to sessiond, and what was last said on it.
#[derive(Debug)]
pub struct Screen {
    /// The link.
    pub link: ScreenLink,
    /// Where sessiond's `screens` socket is.
    socket: PathBuf,
    /// When sessiond is next connected to, while the link is gone.
    retry: Retry,
    /// What the person set of locking, and what sessiond was last told
    /// of it.
    locking: Option<Locking>,
    told_locking: Option<Locking>,
    /// How the person's desktop looks, and what sessiond was last told
    /// of it.
    look: Option<Look>,
    told_look: Option<Look>,
    /// Whether sessiond said that the session is locked.
    locked: bool,
    /// By when sessiond is to have said which programs that run were started
    /// for a launcher, while that is waited for.
    launchers_by: Option<u64>,
    /// What was on at the sign-in, until it is laid over the settings;
    /// only for the first window server of the session.
    sign_in: Option<SignIn>,
}

impl Screen {
    /// A screen session whose link is `link`, which has been told
    /// nothing yet. `first` for the session's first window server,
    /// which turns on what was on at the sign-in.
    pub fn new(link: ScreenLink, first: bool) -> Screen {
        Screen::at(link, Path::new(SCREENS), first)
    }

    /// As [`Screen::new`], with sessiond's `screens` socket at
    /// `socket`.
    pub fn at(link: ScreenLink, socket: &Path, first: bool) -> Screen {
        Screen {
            link,
            socket: socket.to_owned(),
            retry: Retry::none(),
            locking: None,
            told_locking: None,
            look: None,
            told_look: None,
            locked: false,
            launchers_by: None,
            sign_in: first.then(SignIn::default),
        }
    }

    /// Asks sessiond at `now_ns` which programs that run were started for a
    /// launcher, for a window server that takes another's place and started
    /// none of them itself.
    pub fn ask_launchers(&mut self, now_ns: u64) {
        self.link.say(&Says::Launchers);
        self.launchers_by = Some(now_ns.saturating_add(LAUNCHERS_WITHIN_NS));
    }

    /// Whether sessiond's answer to that is still waited for at `now_ns`.
    fn awaits_launchers(&mut self, now_ns: u64) -> bool {
        self.launchers_by = self.launchers_by.filter(|by| now_ns < *by);
        self.launchers_by.is_some()
    }

    /// Tells sessiond `locking` and `look`, each unless it was told
    /// that.
    fn tell(&mut self, locking: Locking, look: Look) {
        (self.locking, self.look) = (Some(locking), Some(look));
        self.tell_news();
    }

    /// Tells sessiond that the desktop looks as `look` says from now on.
    fn tell_look(&mut self, look: Look) {
        self.look = Some(look);
        self.tell_news();
    }

    /// Tells sessiond what it was not told of what the person set.
    fn tell_news(&mut self) {
        if let Some(locking) = self.locking.filter(|&locking| self.told_locking != Some(locking)) {
            self.told_locking = Some(locking);
            let Locking { lock_after, lock_on_lid } = locking;
            self.link.say(&Says::Settings { lock_after, lock_on_lid });
        }
        if let Some(look) = self.look.clone().filter(|look| self.told_look.as_ref() != Some(look)) {
            self.told_look = Some(look.clone());
            self.link.say(&Says::Look(look));
        }
    }

    /// When sessiond is next connected to, on the monotonic clock,
    /// while its link is gone.
    pub fn due(&self) -> Option<u64> {
        self.retry.due()
    }

    /// Makes the link again at sessiond's `screens` socket if it is
    /// gone and that is due at `now_ns`: says `up` with what `lendable`
    /// makes of the window server's display holder, narrowed to what
    /// lending it the front needs, and the connection is the link from
    /// then on. What the person set is told again, as sessiond started
    /// with none of it.
    pub fn keep_up(&mut self, now_ns: u64, lendable: impl FnOnce() -> io::Result<OwnedFd>) {
        if !self.link.is_gone() {
            return;
        }
        if self.retry.due().is_none() {
            self.retry = Retry::away(now_ns);
        }
        if !self.retry.is_due(now_ns) {
            return;
        }
        match lendable().and_then(|holder| self.connect(&holder)) {
            Ok(link) => {
                eprintln!("desktop: sessiond is back: its link is made again");
                self.link = link;
                self.retry = Retry::none();
                (self.told_locking, self.told_look) = (None, None);
                self.tell_news();
            }
            // Not there yet.
            Err(_) => self.retry.failed(now_ns),
        }
    }

    /// The link to the sessiond at the socket, which has heard `up` and
    /// has `holder`.
    fn connect(&self, holder: &OwnedFd) -> io::Result<ScreenLink> {
        let stream = net::connect_now(&self.socket)?;
        let up = Says::Up { terminal: false }.line();
        net::send_with_fds(&stream, up.as_bytes(), &[holder.as_fd()])?;
        ScreenLink::new(OwnedFd::from(stream))
    }
}

/// The moment `due_ns` on the monotonic clock, or now if it has passed.
fn instant(due_ns: u64) -> Instant {
    // The clock is read before the instant is taken: a wait may end some
    // nanoseconds late, and one that ends early is waited for again.
    let left = Duration::from_nanos(due_ns.saturating_sub(time::monotonic_ns()));
    Instant::now() + left
}

/// How the person's desktop looks, in the words of the link.
fn look_of(looks: &Looks) -> Look {
    let size = Size::WORDS.iter().find(|(_, size)| *size == looks.size);
    Look {
        scheme: looks.scheme.name().to_owned(),
        color: looks.colour.clone(),
        intensity: looks.intensity,
        size: size.map_or("normal", |(word, _)| word).to_owned(),
    }
}

impl Session {
    /// Runs the window server to its end. Returns how it ended.
    ///
    /// # Errors
    ///
    /// Why the desktop cannot go on, for the person to read.
    pub fn run(&mut self) -> Result<Ended, String> {
        kept::put_left_trial_back(&mut self.desktop, &mut self.files);
        self.lay_settings(None)?;
        loop {
            for said in self.desktop.said() {
                eprintln!("desktop: {said}");
            }
            if let Some(lights) = self.desktop.lights() {
                self.devices.light(lights);
            }
            kept::keep(&mut self.desktop, &mut self.files);
            self.save_pictures();
            self.read_out();
            for chord in self.desktop.asked() {
                match chord {
                    Chord::End => return Ok(Ended::ByPerson),
                    Chord::Console(console) => self.leave_for(console)?,
                    Chord::Lock => self.ask_to_lock(),
                    Chord::Terminal => self.start_terminal(),
                    Chord::Brightness(step) => self.ask_brightness(step),
                    Chord::Volume(key) => self.ask_volume(key),
                    Chord::Sleep => self.ask_to_sleep(),
                    Chord::Reader => self.ask_for_reader(),
                }
            }
            let now = time::monotonic_ns();
            if self.theme.due().is_some_and(|due| due <= now) {
                self.follow_time(now);
            }
            self.start_apps();
            self.end_programs(now);
            self.go_on_programs(now);
            self.pass_on(now);
            if self.desktop.due(now).is_some_and(|due| due <= now) {
                self.desktop.draw(now).map_err(|err| err.to_string())?;
                continue;
            }
            self.notices.tick(now);
            self.ask_again(now);
            self.devices.tick(now, &mut self.desktop);
            if self.look_after_reader(now) || self.look_after_desktopd(now) {
                continue;
            }
            self.say_up(now);
            self.bring_notifications();
            if let Some(link) = &mut self.permissions {
                link.tick(now, self.desktop.permissions());
            }
            let (ended, work) = (self.desktop.take_ended(), self.desktop.take_clients_work());
            if let Some(link) = &mut self.presses {
                link.tell(now, &ended);
                link.tick(now);
                link.tell_work(&work);
            }
            if let Some(service) = &mut self.service {
                service.look_after();
            }
            let due = [
                self.desktop.due(now),
                self.notices.due(),
                self.borrowed.due(),
                self.devices.due(),
                self.reading.due(),
                self.service.as_ref().and_then(Service::due),
                self.desktopd_due(),
                self.app_list.as_ref().and_then(AppList::due),
                self.permissions.as_ref().and_then(Link::due),
                self.presses.as_ref().and_then(presses::Link::due),
                self.up.as_ref().and_then(Up::due),
                self.screen.as_ref().and_then(Screen::due),
                self.desktop.sign_out_due(),
                self.files.due(),
                self.theme.due(),
            ];
            let due = due.into_iter().flatten().min();
            let woke = self.wait(now, due).map_err(|err| format!("poll: {err}"))?;
            if let Some(ended) = self.hear(woke)? {
                return Ok(ended);
            }
        }
    }

    /// Reads the settings files and has the desktop be as they say.
    /// What is wrong in them is said on the standard error, once.
    ///
    /// `before` is what the person's file had of the screens, for files
    /// that changed while the desktop runs: a change of the screens is
    /// then tried.
    fn lay_settings(&mut self, before: Option<OwnScreens>) -> Result<(), String> {
        let sign_in = self.screen.as_ref().and_then(|screen| screen.sign_in);
        let (settings, mut wrong) = self.files.read(sign_in, &|name| std::env::var(name).ok());
        let looks = self.theme.set(&settings, time::monotonic_ns());
        let (dress, more) = self.desktop.dress().as_set(looks, &self.places);
        let look = look_of(looks);
        wrong.extend(more);
        let (pointers, more) =
            Pointers::as_set(&settings.pointer, settings.look.still, &self.places.pointers);
        wrong.extend(more);
        for wrong in self.files.news(wrong) {
            eprintln!("desktop: {wrong}");
        }
        self.desktop.dress_in(dress);
        self.desktop.point_with(pointers);
        if let Some(screen) = &mut self.screen {
            screen.tell(settings.session, look);
        }
        self.want_desktopd(settings.shell);
        self.devices.set(settings.pads, time::monotonic_ns(), &mut self.desktop);
        let laid = match before {
            Some(before) => {
                let now = time::monotonic_ns();
                kept::lay_changed(&mut self.desktop, &self.files, &settings, before, now)
            }
            None => self.desktop.set(&settings),
        };
        laid.map_err(|err| err.to_string())
    }

    /// Has the pictures of the screen that were taken saved, on a thread
    /// that is started for the first.
    fn save_pictures(&mut self) {
        for taken in self.desktop.take_pictures() {
            if self.saver.is_none() {
                let home = std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
                match Saver::start(home, notifications::SOCKET.into(), process::euid() == 0) {
                    Ok(saver) => self.saver = Some(saver),
                    Err(why) => eprintln!("desktop: pictures cannot be saved: {why}"),
                }
            }
            if !self.saver.as_mut().is_some_and(|saver| saver.save(taken)) {
                self.desktop.pictures_wait();
            }
        }
        for number in self.desktop.take_pictures_to_write() {
            if let Some(saver) = &mut self.saver {
                saver.write(number);
            }
        }
    }

    /// Asks consoled and inputd again, whichever is away and due to be
    /// asked at `now_ns`: consoled to let the desktop stand in its
    /// console again, inputd for the keyboards and pointers.
    fn ask_again(&mut self, now_ns: u64) {
        let Session { desktop, borrowed, devices, screen, .. } = self;
        let holder = || desktop.holder().file().as_fd();
        borrowed.stand_again(now_ns, || lendable(holder()));
        devices.ask_again(now_ns, || devices::named(holder()));
        if let Some(screen) = screen {
            screen.keep_up(now_ns, || lendable(holder()));
        }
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
            .and_then(|who| self.desktop.take_in_started(started.connection, who, Serves::Reader));
        if let Err(error) = taken {
            eprintln!("desktop: the screen reader was not taken in: {error}");
            return false;
        }
        if started.again {
            // For a person who hears it, and for one who reads it.
            self.borrowed.say(Speech::Say(READER_AGAIN.to_owned()));
            let notice = Notice {
                id: None,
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

    /// An AI client waits for its service, or an app does: sessiond is asked
    /// for what that needs.
    fn ask_for_service(&mut self) {
        if let (Some(service), Some(screen)) = (&mut self.service, &mut self.screen) {
            service.ask(time::monotonic_ns());
            screen.link.say(&Says::AiService);
        }
    }

    /// sessiond answered what the service that answers AI clients needs,
    /// which `comes` with its line or does not: the service is started,
    /// and taken in as itself.
    fn start_service(&mut self, comes: bool) {
        let (Some(service), Some(screen)) = (&mut self.service, &mut self.screen) else { return };
        let needs =
            if comes { (screen.link.take_fd(), screen.link.take_fd()) } else { (None, None) };
        let needs = needs.0.zip(needs.1).map(|(store, apps)| [store, apps]);
        let Some(connection) = service.answered(needs, &self.desktop.languages()) else {
            return;
        };
        let taken = Who::connected(&connection, process::euid(), None)
            .and_then(|who| self.desktop.take_in_started(connection, who, Serves::Actions));
        if let Err(error) = taken {
            log::say(&format!("the service for AI clients was not taken in: {error}"));
        }
    }

    /// Settles what the programs and the person have done at `now_ns`
    /// that sessiond is to hear of: whether a sign-out is held back,
    /// and what the programs ask of sessiond. The programs' requests
    /// to confirm the person are answered `unavailable` while there is
    /// no sessiond.
    fn pass_on(&mut self, now_ns: u64) {
        let linked = self.screen.as_ref().is_some_and(|screen| !screen.link.is_gone());
        if let Some(service) = self.service.as_mut().filter(|_| !linked) {
            service.unlinked();
        }
        self.desktop.sessiond_is_there(linked);
        self.desktop.sign_out_step(now_ns);
        let says = self.desktop.take_says();
        let Some(screen) = &mut self.screen else { return };
        let mut unsaid = Vec::new();
        for says in says {
            let Says::Run { serial, .. } = says else {
                screen.link.say(&says);
                continue;
            };
            let command = self.desktop.take_command(serial);
            if !command.is_some_and(|command| screen.link.say_with(&says, &[command.as_fd()])) {
                unsaid.push(serial);
            }
        }
        for serial in unsaid {
            self.desktop.app_started(serial, Err("The session is busy. Try again."));
        }
    }

    /// Ctrl+Alt+T: starts a terminal in this desktop, unless a screen
    /// session is locked. A screen session's window server runs in the
    /// screen domain, where a program it started would be out of the
    /// person's limits and could signal it: it asks sessiond, and authd
    /// starts the terminal as it starts the person's first program.
    fn start_terminal(&mut self) {
        if let Some(screen) = &mut self.screen {
            if !screen.locked {
                screen.link.say(&Says::Terminal);
                eprintln!("desktop: Ctrl+Alt+T asks for a terminal");
            }
            return;
        }
        let socket = self.listening.listener.local_addr().ok();
        let started = match socket.as_ref().and_then(|socket| socket.as_pathname()) {
            Some(path) => terminal::start(path),
            None => {
                Err(io::Error::new(io::ErrorKind::NotFound, "the desktop's socket has no path"))
            }
        };
        match started {
            Ok(()) => eprintln!("desktop: Ctrl+Alt+T starts a terminal"),
            Err(error) => eprintln!("desktop: Ctrl+Alt+T could not start a terminal: {error}"),
        }
    }

    /// Has the apps started that desktopd asked for, by sessiond: what
    /// windowd starts itself in a screen session is out of the person's
    /// limits, as a terminal would be. In a desktop with no sessiond a
    /// program of the system's is started as a terminal is.
    fn start_apps(&mut self) {
        if self.screen.is_some() {
            self.desktop.launch_by_sessiond();
            return;
        }
        for start in self.desktop.take_launches() {
            let started = self.start_program(&start);
            self.desktop.launched(start.token, started.as_ref().copied().map_err(|why| &**why));
        }
    }

    /// Has the programs ended that the person chose to end because they do
    /// not answer: by sessiond, or, in a desktop that never had one, by
    /// windowd itself. Without the one that is away nothing ends, as windowd
    /// may signal none of the person's programs in a screen session.
    fn end_programs(&mut self, now_ns: u64) {
        for program in self.desktop.take_ends() {
            let ended = match &mut self.screen {
                Some(screen) if !screen.link.is_gone() => {
                    screen.link.say(&Says::EndProgram(program.process));
                    Ok(())
                }
                Some(_) => Err("the session's service does not answer".to_owned()),
                None => stuck::end(program),
            };
            if let Err(why) = ended {
                self.desktop.not_ended(now_ns, program.process, &why);
            }
        }
    }

    /// Has the paused programs go on that the person chose so, as
    /// [`Self::end_programs`] ends them.
    fn go_on_programs(&mut self, now_ns: u64) {
        for program in self.desktop.take_go_ons() {
            let told = match &mut self.screen {
                Some(screen) if !screen.link.is_gone() => {
                    screen.link.say(&Says::GoOnProgram(program.process));
                    Ok(())
                }
                Some(_) => Err("the session's service does not answer".to_owned()),
                None => stuck::go_on(program),
            };
            if let Err(why) = told {
                self.desktop.not_gone_on(now_ns, program.process, &why);
            }
        }
    }

    /// Starts the program of the system's that `start` asks for in this
    /// desktop. Returns its process, or why there is none, in words for the
    /// person.
    fn start_program(&self, start: &Start) -> Result<u64, String> {
        if start.how == How::Administrator {
            return Err("This desktop starts nothing as the administrator.".to_owned());
        }
        let (command, folder) = match &start.command {
            Some(own) => {
                let terminal = [terminal::PROGRAM, "--stay", "--"].map(str::to_owned);
                let terminal = terminal.into_iter().filter(|_| start.terminal);
                // No folder is the person's home, and one that cannot be
                // entered is said to them, as they wrote it.
                let folder = Path::new(&own.folder);
                let named = !own.folder.is_empty();
                let folder =
                    if named { folder.to_owned() } else { terminal::folder_or_home(folder) };
                (terminal.chain(own.words.iter().cloned()).collect(), Some(folder))
            }
            None => {
                let command = self.desktop.command_of(&start.launcher, start.task.as_deref());
                let only = "This desktop starts only the system's own programs.";
                let folder = start.folder.as_deref().map(Path::new);
                (command.ok_or(only)?, folder.map(terminal::folder_or_home))
            }
        };
        let socket = self.listening.listener.local_addr().ok();
        let path = socket.as_ref().and_then(|socket| socket.as_pathname());
        let path = path.ok_or("The desktop's socket has no path.")?;
        let activation = start.activation.as_deref();
        let started = terminal::start_program(&command, folder.as_deref(), path, activation);
        started.map(u64::from).map_err(|why| format!("The app could not be started: {why}"))
    }

    /// Draws sessiond's picture under its prompt: the first screen's
    /// last frame, scaled to `width` by `height`, in the memory file
    /// that came with the line, and says so. With no frame of windowd's
    /// own to draw from (none yet, or a window that fills the screen is
    /// shown from its program's buffer) nothing is said, and sessiond
    /// draws its prompt over its plain ground.
    fn draw_picture(&mut self, width: u32, height: u32) {
        let Some(screen) = &mut self.screen else { return };
        let Some(file) = screen.link.take_fd() else {
            eprintln!("desktop: sessiond asked for a picture and sent no memory file");
            return;
        };
        let Some(pixels) = self.desktop.picture(width, height) else { return };
        // The file is written and never mapped: sessiond's, which it
        // may map as it likes.
        if let Err(error) = File::from(file).write_all_at(&pixels, 0) {
            eprintln!("desktop: the picture for sessiond's prompt could not be written: {error}");
            return;
        }
        screen.link.say(&Says::Picture);
    }

    /// Asks sessiond to lock the screen. A desktop that is not a screen
    /// session's has nothing to lock.
    fn ask_to_lock(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(&Says::Lock);
        }
    }

    /// Asks sessiond, which owns the brightness, for `step`; it answers
    /// the level to show. A desktop with no sessiond has no brightness.
    fn ask_brightness(&mut self, step: Step) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(&Says::Brightness(step));
        }
    }

    /// Asks sessiond for the change of the volume of `key`; it answers
    /// the level to show. In a desktop with no sessiond audiod(8) has the
    /// keys.
    fn ask_volume(&mut self, key: VolumeKey) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(&Says::Volume(key));
        }
    }

    /// Asks sessiond to put the machine to sleep. In a desktop with no
    /// sessiond the key does nothing.
    fn ask_to_sleep(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(&Says::Sleep);
        }
    }

    /// Asks sessiond to turn the screen reader on, or off if it is on. In a
    /// desktop with no sessiond the keys do nothing: reader(1) turns it on
    /// for the whole computer.
    fn ask_for_reader(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.link.say(&Says::Reader);
        }
    }

    /// Has `console` show. A screen session asks sessiond, which has
    /// the front returned and shows the console; sessiond lends the
    /// text consoles 1 to 6, and a key for another asks for nothing.
    /// Otherwise the screens are given back to consoled.
    fn leave_for(&mut self, console: u32) -> Result<(), String> {
        if let Some(screen) = &mut self.screen {
            if (1..=CONSOLES_MOST).contains(&console) {
                screen.link.say(&Says::Console(console));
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

    /// The socket of the AI clients, to wait on at `now_ns` while no
    /// service runs for them and sessiond is there to be asked for one.
    fn clients_waited_on(&self, now_ns: u64) -> Option<BorrowedFd<'_>> {
        self.link_waited_on()?;
        self.service.as_ref()?.waited_on(now_ns)
    }

    /// Waits at `now_ns` until something windowd waits on speaks, or it
    /// is `due_ns`, to less than a millisecond: a frame drawn that much
    /// after it was due misses its beat ([`crate::screens`]).
    fn wait(&self, now_ns: u64, due_ns: Option<u64>) -> io::Result<Woke> {
        let heard = libc::POLLIN;
        // consoled is waited for to take more while speech or a text
        // screen waits to be written to it.
        let consoled = if self.borrowed.writes() { heard | libc::POLLOUT } else { heard };
        // What consoled told with its answer is there to hear already.
        let told = self.borrowed.told_early();
        let due_ns = if told { Some(0) } else { due_ns };
        // sessiond is waited for to take more while lines wait.
        let link_events = match &self.screen {
            Some(screen) if screen.link.writes() => heard | libc::POLLOUT,
            _ => heard,
        };
        let mut fds = Vec::new();
        // Each place is known as it is given, so that none is another's.
        let mut add = |fd| {
            fds.push(fd);
            fds.len() - 1
        };
        let signal = add(PollFd::new(self.woken.as_fd(), heard));
        let layer = add(PollFd::new(self.desktop.holder().file().as_fd(), heard));
        let console = add(PollFd::optional(self.borrowed.consoled(), consoled));
        let inputd = add(PollFd::optional(self.devices.inputd(), heard));
        let listener = add(PollFd::new(self.listening.listener.as_fd(), heard));
        let notifyd = add(PollFd::optional(self.notices.waited_on(), heard));
        let link = add(PollFd::optional(self.link_waited_on(), link_events));
        let clients = add(PollFd::optional(self.clients_waited_on(now_ns), heard));
        let settings = add(PollFd::optional(self.files.waited_on(), heard));
        let app_list = self.app_list.as_ref().and_then(AppList::waited_on);
        let app_list = add(PollFd::optional(app_list, heard));
        let clock = add(PollFd::optional(self.clock.as_ref().map(ClockSet::waited_on), heard));
        let saver = add(PollFd::optional(self.saver.as_ref().map(Saver::waited_on), heard));
        let added = add(PollFd::optional(self.desktop.added_waited_on(), heard));
        let permissions = self.permissions.as_ref().and_then(Link::waited_on);
        let permissions = add(PollFd::optional(permissions, heard));
        let presses = self.presses.as_ref().and_then(presses::Link::waited_on);
        let presses = add(PollFd::optional(presses, heard));
        // The next turn of the loop settles what was written or found.
        add(PollFd::optional(self.files.writer_waited_on(), heard));
        add(PollFd::optional(self.desktop.after_waited_on(), heard));
        add(PollFd::optional(self.desktop.picture_waited_on(), heard));
        let fixed = fds.len();
        fds.extend(self.devices.waited_on().map(|fd| PollFd::new(fd, heard)));
        let devices = fds.len() - fixed;
        fds.extend(self.desktop.waited_on().map(|fd| PollFd::new(fd, heard)));
        let programs = fds.len() - fixed - devices;
        fds.extend(self.listening.apps.waited_on().map(|fd| PollFd::new(fd, heard)));
        match poll_until(&mut fds, due_ns.map(instant)) {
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
            signal: spoke(&fds[signal]),
            layer: spoke(&fds[layer]),
            consoled: told || spoke(&fds[console]),
            inputd: spoke(&fds[inputd]),
            program_came: spoke(&fds[listener]),
            notifyd: spoke(&fds[notifyd]),
            link: spoke(&fds[link]),
            client_waits: spoke(&fds[clients]),
            settings: spoke(&fds[settings]),
            app_list: spoke(&fds[app_list]),
            permissions: spoke(&fds[permissions]),
            presses: spoke(&fds[presses]),
            clock: spoke(&fds[clock]),
            pictured: spoke(&fds[saver]),
            added: spoke(&fds[added]),
            devices: places(&fds[fixed..fixed + devices]),
            programs: places(&fds[fixed + devices..fixed + devices + programs]),
            apps: places(&fds[fixed + devices + programs..]),
        })
    }

    /// The wall clock came to read another time than it was thought to: the
    /// hours of the tint and of the theme are looked at again.
    fn clock_moved(&mut self) {
        self.desktop.clock_moved();
        self.follow_time(time::monotonic_ns());
    }

    /// Has the desktop show in the other theme if that holds at `now_ns`,
    /// for a theme that goes by the time of day.
    fn follow_time(&mut self, now_ns: u64) {
        let Some(looks) = self.theme.look_again(now_ns) else { return };
        let (dress, wrong) = self.desktop.dress().as_set(looks, &self.places);
        if let Some(screen) = &mut self.screen {
            screen.tell_look(look_of(looks));
        }
        self.desktop.dress_in(dress);
        for wrong in self.files.news_beside(wrong) {
            eprintln!("desktop: {wrong}");
        }
    }

    /// The link to sessiond, to wait on, if there is one that is not
    /// hung up.
    fn link_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.screen.as_ref().and_then(|screen| screen.link.waited_on())
    }

    /// Hears sessiond, and does what it says.
    ///
    /// # Errors
    ///
    /// Why a settings file could not be laid anew, for what the sign-in
    /// had on.
    fn hear_link(&mut self) -> Result<(), String> {
        let Some(screen) = &mut self.screen else { return Ok(()) };
        screen.link.write();
        for said in screen.link.hear() {
            match said {
                // A desktop that is not in front has nothing to give
                // back.
                Said::GiveBack(_) => drop(self.desktop.holder().give_back()),
                Said::Locked => self.lock(true),
                Said::Unlocked => self.lock(false),
                Said::SignOut { forced } => {
                    let how = if forced { "forced" } else { "asked" };
                    eprintln!("desktop: sessiond has the session sign out ({how})");
                    self.desktop.sign_out(time::monotonic_ns(), forced);
                }
                Said::Access { aid, on } => self.sign_in_had(&aid, on)?,
                Said::Reader => self.is_read(),
                Said::PromptWaiting => {
                    self.desktop.asks(time::monotonic_ns(), Some(Asked::Password));
                }
                Said::PromptNone => self.desktop.asks(time::monotonic_ns(), None),
                Said::Verified { id, verdict, words } => {
                    self.desktop.verified(time::monotonic_ns(), id, verdict, &words);
                }
                Said::Updated { app, version } => self.desktop.updated(&app, &version),
                Said::Picture { width, height } => self.draw_picture(width, height),
                Said::Level { kind, percent } => {
                    self.desktop.level_said(time::monotonic_ns(), kind, percent);
                }
                Said::Battery(words) => self.desktop.battery(words),
                Said::BatteryLow { percent, seconds } => {
                    self.desktop.battery_low(time::monotonic_ns(), percent, seconds);
                }
                Said::BatteryCritical { percent, rest, seconds } => {
                    self.desktop.battery_critical(time::monotonic_ns(), percent, rest, seconds);
                }
                Said::Power { on_battery, saving } => {
                    self.desktop.power(State { on_battery, saving });
                }
                Said::Sleep => self.desktop.sleeps(),
                Said::Wake(seconds) => {
                    self.desktop.wakes(seconds);
                    self.clock_moved();
                }
                // Only the built-in panel dark while another screen
                // shows waits on a display driver that knows which is
                // the panel (section 4.19).
                Said::Lid { closed } => {
                    eprintln!("desktop: the lid {}", if closed { "closed" } else { "opened" });
                }
                Said::Terminal(process) => self.desktop.terminal_started(process),
                Said::Launcher { process, launcher } => {
                    self.desktop.was_started_for(process, &launcher);
                }
                Said::LaunchersDone => {
                    self.screen.iter_mut().for_each(|screen| screen.launchers_by = None);
                    self.desktop.launchers_said();
                }
                Said::Started { serial, process } => {
                    self.desktop
                        .app_started(serial, process.as_ref().copied().map_err(|why| &**why));
                }
                Said::NotEnded { process, why } => {
                    self.desktop.not_ended(time::monotonic_ns(), process, &why);
                }
                Said::NotGoneOn { process, why } => {
                    self.desktop.not_gone_on(time::monotonic_ns(), process, &why);
                }
                Said::AiActions { serial, rule } => self.desktop.ai_rule(serial, rule),
                Said::WhoAsks { serial, app } => self.desktop.who_asks(serial, &app),
                Said::AiService { comes } => self.start_service(comes),
                Said::Notifications { comes } => {
                    if let Some(screen) = &mut self.screen {
                        self.desktop.notifications_said(&mut screen.link, comes);
                    }
                }
                // The layer says when the front is here.
                Said::Front | Said::ConsoleDone => {}
            }
        }
        Ok(())
    }

    /// The session is locked or unlocked, as sessiond says.
    fn lock(&mut self, locked: bool) {
        let Some(screen) = &mut self.screen else { return };
        if std::mem::replace(&mut screen.locked, locked) != locked {
            self.desktop.lock(locked, time::monotonic_ns());
        }
    }

    /// Something reads the session's screens: sessiond handed over the
    /// connection on which it tells who, and hears what the desktop's screen
    /// reader has said.
    fn is_read(&mut self) {
        let end = self.screen.as_mut().and_then(|screen| screen.link.take_fd());
        let taken = end.ok_or_else(|| io::Error::other("no descriptor came"));
        if let Err(error) = taken.and_then(|end| self.borrowed.read_over(end)) {
            eprintln!("desktop: the screen reader has no way to speak: {error}");
        }
    }

    /// The aid `aid` of the sign-in's accessibility menu was `on` at the
    /// sign-in. What was on is on in the first start of the window
    /// server, as far as the person's own settings do not say
    /// otherwise.
    fn sign_in_had(&mut self, aid: &str, on: bool) -> Result<(), String> {
        let Some(sign_in) = self.screen.as_mut().and_then(|screen| screen.sign_in.as_mut()) else {
            return Ok(());
        };
        if !on {
            return Ok(());
        }
        match aid {
            "sticky-keys" => sign_in.sticky_keys = true,
            "magnifier" => sign_in.magnifier = true,
            "high-contrast" => sign_in.high_contrast = true,
            "larger-text" => sign_in.larger_text = true,
            other => {
                eprintln!("desktop: `{other}` was on at the sign-in, and has no switch here");
                return Ok(());
            }
        }
        self.lay_settings(None)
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
            self.files.read_again();
        }
        if self.files.changed(woke.settings, time::monotonic_ns()) {
            self.lay_settings(Some(self.files.own_screens()))?;
        }
        if woke.clock {
            match self.clock.as_ref().map(ClockSet::heard) {
                Some(Ok(true)) => self.clock_moved(),
                Some(Err(err)) => {
                    eprintln!("desktop: the clock's setting is not heard of: {err}");
                    self.clock = None;
                }
                Some(Ok(false)) | None => {}
            }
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
            self.hear_link()?;
        }
        if woke.app_list {
            self.hear_launchers(time::monotonic_ns());
        }
        if let Some(link) = self.permissions.as_mut().filter(|_| woke.permissions) {
            let now = time::monotonic_ns();
            link.hear(now, self.desktop.permissions());
            self.desktop.hear_makers(now);
            self.desktop.press_buttons(now);
        }
        if let Some(link) = self.presses.as_mut().filter(|_| woke.presses) {
            let now = time::monotonic_ns();
            link.hear(now, |asked| self.desktop.person_did(asked, now));
            if let Some(jobs) = link.take_waits() {
                self.desktop.work_waits(jobs);
            }
        }
        if woke.client_waits {
            self.ask_for_service();
        }
        if woke.inputd {
            self.devices.inputd_wrote(time::monotonic_ns(), &mut self.desktop);
        }
        if woke.program_came {
            self.take_in();
        }
        if woke.notifyd {
            let now = time::monotonic_ns();
            for news in self.notices.read(now) {
                match news {
                    News::Came(notice) => self.desktop.notified(now, notice),
                    News::Gone(ids) => self.desktop.notices_gone(now, &ids),
                }
            }
        }
        if woke.pictured
            && let Some(saver) = &mut self.saver
        {
            let now = time::monotonic_ns();
            for heard in saver.heard() {
                self.desktop.picture_heard(now, heard);
            }
        }
        if woke.added {
            self.desktop.hear_added(time::monotonic_ns());
        }
        self.hear_apps(woke.apps);
        self.devices.devices_wrote(woke.devices, &mut self.desktop);
        self.desktop.programs_wrote(woke.programs);
        // An app that asks for the service has it started as a client that
        // connects does.
        let now = time::monotonic_ns();
        if self.desktop.wants_actionsd(now) && self.clients_waited_on(now).is_some() {
            self.ask_for_service();
        }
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
        let (user, in_session) = (process::euid(), self.screen.is_some());
        let may_bring = |runner: &UnixStream| {
            Who::connected(runner, user, None).is_ok_and(|who| apps::may_bring(&who, in_session))
        };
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
        self.desktop.hang_up(Serves::Actions);
        self.desktop.hang_up(Serves::Desktop);
        self.desktop.write_places();
        for said in self.desktop.said() {
            eprintln!("desktop: {said}");
        }
        if ended != Some(Ended::ToStartAgain) {
            // In the back there is nothing to give back.
            let _ = self.desktop.holder().give_back();
        }
        // Last, as each may take a moment.
        if let Some(service) = &mut self.service {
            service.end();
        }
        if let Some(desktopd) = &mut self.desktopd {
            desktopd.end();
        }
        kept::finish(&mut self.desktop, &mut self.files);
        // After what the person chose, as it may take longest: a picture of
        // the screen taken just before is saved as well.
        self.save_pictures();
        if self.saver.take().is_some_and(|saver| !saver.finish()) {
            eprintln!("desktop: the last picture of the screen may not be saved: it takes long");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    use super::*;

    const SECOND: u64 = 1_000_000_000;

    /// A link to a sessiond that is the stream returned with it.
    fn linked() -> (ScreenLink, UnixStream) {
        let (ours, sessiond) = UnixStream::pair().unwrap();
        (ScreenLink::new(OwnedFd::from(ours)).unwrap(), sessiond)
    }

    /// A folder of the test's own, with no socket in it yet.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("windowd-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn locking() -> Locking {
        Locking { lock_after: 300, lock_on_lid: true }
    }

    #[test]
    fn a_time_on_the_monotonic_clock_is_that_moment_and_never_sooner() {
        let before = Instant::now();
        let moment = instant(time::monotonic_ns() + 5 * SECOND);
        let after = Instant::now();
        let away = Duration::from_secs(5);
        assert!((before + away..=after + away).contains(&moment));
        assert!(instant(0) <= Instant::now(), "what is past is due now");
    }

    #[test]
    fn the_look_line_is_what_the_settings_say_of_the_look() {
        let plain = look_of(&Looks::default());
        assert_eq!(Says::Look(plain).line(), "look dark - - normal\n");
        let set = Looks {
            scheme: window_frame::theme::Scheme::HighContrast,
            colour: Some("#1a2b3c".into()),
            intensity: Some(60),
            size: Size::Largest,
            ..Looks::default()
        };
        assert_eq!(Says::Look(look_of(&set)).line(), "look high-contrast #1a2b3c 60 largest\n");
    }

    #[test]
    fn locking_and_look_are_told_once_and_told_again_when_they_change() {
        let (link, mut sessiond) = linked();
        let mut screen = Screen::new(link, true);
        let look = look_of(&Looks::default());
        screen.tell(locking(), look.clone());
        screen.tell(locking(), look.clone());
        let larger = Look { size: "larger".into(), ..look };
        screen.tell(locking(), larger.clone());
        let mut got = [0u8; 256];
        let read = sessiond.read(&mut got).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&got[..read]),
            "settings lock_after=300 lock_on_lid=yes\nlook dark - - normal\nlook dark - - larger\n"
        );
    }

    #[test]
    fn the_launchers_are_asked_for_once_and_waited_for_only_a_moment() {
        let (link, mut sessiond) = linked();
        let mut screen = Screen::new(link, false);
        assert!(!screen.awaits_launchers(10));
        screen.ask_launchers(10);
        let mut got = [0u8; 64];
        let read = sessiond.read(&mut got).unwrap();
        assert_eq!(String::from_utf8_lossy(&got[..read]), "launchers\n");
        assert!(screen.awaits_launchers(9 + LAUNCHERS_WITHIN_NS));
        assert_eq!(screen.launchers_by, Some(10 + LAUNCHERS_WITHIN_NS));
        // One that never answers holds nothing up, nor wakes anyone again.
        assert!(!screen.awaits_launchers(10 + LAUNCHERS_WITHIN_NS));
        assert_eq!(screen.launchers_by, None);
    }

    #[test]
    fn a_link_that_hung_up_is_made_again_with_up_and_one_descriptor_and_what_is_set_is_told() {
        let socket = folder("screens").join("screens");
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (link, sessiond) = linked();
        let mut screen = Screen::at(link, &socket, false);
        screen.tell(locking(), look_of(&Looks::default()));
        // The holder is any descriptor here: a pipe's end.
        let (holder, _other) = fd::pipe().unwrap();
        // The link is not found gone until it is read.
        drop(sessiond);
        screen.keep_up(0, || holder.try_clone());
        assert_eq!(screen.due(), None);
        assert!(screen.link.hear().is_empty());
        assert!(screen.link.is_gone());
        // The first try is a second after the hang-up is found.
        screen.keep_up(10, || holder.try_clone());
        assert_eq!(screen.due(), Some(10 + SECOND));
        screen.keep_up(10 + SECOND - 1, || holder.try_clone());
        assert!(screen.link.is_gone());
        screen.keep_up(10 + SECOND, || holder.try_clone());
        assert!(!screen.link.is_gone());
        assert_eq!(screen.due(), None);
        let (stream, _) = listener.accept().unwrap();
        let mut first = [0u8; 3];
        let mut fds = Vec::new();
        let read = net::receive_with_fds(&stream, &mut first, &mut fds, 4).unwrap();
        assert_eq!((&first[..read], fds.len()), (&b"up\n"[..], 1));
        drop(screen);
        let mut rest = String::new();
        (&stream).read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "settings lock_after=300 lock_on_lid=yes\nlook dark - - normal\n");
    }

    #[test]
    fn a_link_that_cannot_be_made_is_tried_again_ever_more_slowly() {
        let socket = folder("away").join("no-such-socket");
        let (link, sessiond) = linked();
        let mut screen = Screen::at(link, &socket, true);
        drop(sessiond);
        let (holder, _other) = fd::pipe().unwrap();
        assert!(screen.link.hear().is_empty());
        screen.keep_up(0, || holder.try_clone());
        screen.keep_up(SECOND, || holder.try_clone());
        assert_eq!(screen.due(), Some(SECOND + 2 * SECOND));
        screen.keep_up(3 * SECOND, || holder.try_clone());
        assert_eq!(screen.due(), Some(3 * SECOND + 4 * SECOND));
        assert!(screen.link.is_gone());
    }
}
