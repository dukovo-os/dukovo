// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond(8): the graphical sign-in (ADR 1120).
//!
//! consoled lends sessiond the graphical console. sessiond draws the
//! sign-in, lock and secure screens on it, opens and unlocks each
//! person's screen session through authd(8), and lends the front to the
//! window server of the session the person works in (ADR 1125).
//!
//! The parts decide alone, and are tested on the host: who is lent the
//! front ([`sessions`]), what the screens show and what the person asks
//! ([`ui`]), when idle locks or turns the screens off ([`idle`]), what
//! shutting down asks first ([`power`]), the settings ([`settings`]),
//! the panel's brightness ([`brightness`]), the battery ([`battery`]) and
//! the machine's sleep ([`sleep`]).
//! This file waits on every descriptor, hands each part what came, and
//! takes the steps the parts answer.
//!
//! A password lives in the screens' [`session_screens::Secret`] while it
//! is typed and in the request's bytes while it is sent, which are
//! wiped; it is never written to the log, spoken or shown.

#![forbid(unsafe_code)]

mod access;
mod authd;
mod battery;
mod brightness;
mod by_key;
mod decode;
mod display;
mod drive_key;
mod eject;
mod follow;
mod front;
mod idle;
mod input;
mod launch;
mod link;
mod pictures;
mod power;
mod power_mode;
mod prompts;
mod read_out;
mod saving;
mod sessions;
mod settings;
mod sleep;
mod socket;
mod spark;
#[cfg(test)]
mod testing;
mod ui;
mod unfinished;
mod volume;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ::display::loan::reader::{Screen, Speech};
use ::display::loan::{Ask, Power, Told};
use ::display::screen_link::{
    self, AiRule, LevelKind, Look, Opens, PICTURE_SIDE_MOST, Said, Says, Verdict, WITHIN_MOST_MS,
    Why,
};
use accounts::request::{self, Answer, Prompted, Request, TerminalShows};
use accounts::screens::{Ended, KeptScreen, ScreenEvent, ScreenRefusal, Tile};
use accounts::security_keys::{KeyUse, TICKET};
use file_work::allow::Running;
use launchers::run::Command;
use radix_abi::process::LoginKind;
use screen_loan::Borrowed;
use session_screens::backdrop::Backdrop;
use session_screens::view::{Aid, Control, Leaving, PowerItem};
use session_screens::{draw, magnify, spoken};
use settings_file::region::LOCALTIME;
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};
use sysapi::{fd, time};
use window_frame::Zoom;
use window_frame::canvas::Rect;
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::level::{Icon, Level, Shows};
use window_frame::theme::{Scheme, Size, Source, Theme};

use crate::authd::{Authd, For};
use crate::battery::Battery;
use crate::brightness::Backlight;
use crate::by_key::KeyFor;
use crate::display::Display;
use crate::follow::Followers;
use crate::front::Front;
use crate::idle::{Screens, Showing, Step};
use crate::input::{Heard as Input, Input as Devices};
use crate::link::Link;
use crate::pictures::Pictures;
use crate::power::{Asked, Going, Open};
use crate::prompts::{Asked as Prompt, Key, Named, Naming, Prompts, Step as NamingStep, What};
use crate::read_out::{ReadOut, Whose};
use crate::saving::Saving;
use crate::sessions::{Do, Layer, Locks, Number, Phase, Session, Sessions};
use crate::settings::Settings;
use crate::sleep::Sleeping;
use crate::socket::{Arrived, Brighten, Listening, Peer, Request as Asking};
use crate::ui::{Answer as Given, Checking, Intent, Password, Speak, Ui, WRONG_PASSWORD};
use crate::unfinished::{Then, Unfinished};
use crate::volume::{Asker, Audiod};

/// A second, in nanoseconds.
const SECOND: u64 = 1_000_000_000;

/// The display layer's control file, opened once for each session's
/// holder of the screens.
const CONTROL: &str = "/devices/display/control";

/// The input layer's control file, asked when input last came.
const INPUT_CONTROL: &str = "/devices/input/control";

/// The accounts, read for the name of a window server's user and for
/// whether an account is an administrator's.
const PASSWD: &str = accounts::PASSWD;
const GROUP: &str = accounts::GROUP;

/// The side of the pointer's picture, in pixels.
const POINTER_SIDE: u32 = 32;

/// The words of the screens that are sessiond's alone.
const STARTING_AGAIN: &str = "The desktop is starting again.";
const DID_NOT_START: &str =
    "Your desktop did not start. Try again, or use a text console with Ctrl+Alt+F2.";
/// How many minutes Ask for more time asks for at the time-up lock: as
/// many as `user ask time` suggests.
const ASK_MINUTES: u32 = 30;

const STOPPED: &str = "Your desktop stopped and could not start again. Sign in again, or use a \
                       text console with Ctrl+Alt+F2.";

/// The file that says whether sessiond lived through drawing names with the
/// fonts of bundles (`window_frame::letters::tried`).
const FONTS_TRIED: &str = "/system/state/sessiond/fonts-tried";

/// What a request that needs consoled answers while it is away.
const CONSOLED_AWAY: &str = "consoled is not reachable now";
/// No command came with a `run` line.
const NO_COMMAND: Result<Command, &str> = Err("The command could not be read.");
const NOT_ADMINISTRATOR: &str = "That account is not an administrator's.";
const BUSY: &str = "Another sign-in is being checked. Try again in a moment.";
/// Made at sessiond's first start since the boot, in its live folder.
const BOOTED: &str = "/system/live/sessiond/booted";
const NOT_STARTED: &str = "The sign-in could not start. The log says why.";

/// SIGTERM, SIGINT or SIGHUP: sessiond ends.
static END: Caught = Caught::new();

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some_and(|argument| argument == "--decode") {
        return decode::child();
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sessiond: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Borrows the graphical console and serves it until sessiond is asked
/// to end.
fn run() -> Result<(), String> {
    let woken = catch_signals().map_err(|err| format!("its signals: {err}"))?;
    let (settings, wrong) = Settings::read();
    for line in wrong {
        eprintln!("sessiond: {line}");
    }
    let (borrowed, holder) = Borrowed::ask("sessiond").map_err(|why| why.words())?;
    let display = Display::new(holder).map_err(|err| format!("the screens: {err}"))?;
    // Spark made sessiond's live folder, its own: session(1) and the
    // window servers reach the sockets in it.
    let folder = Path::new(socket::SOCKET).parent().unwrap_or(Path::new("/"));
    if let Err(err) = fs::set_permissions(folder, fs::Permissions::from_mode(0o755)) {
        eprintln!("sessiond: {}: {err}", folder.display());
    }
    let bind = |path: &str, by_byte| {
        Listening::bind(path, by_byte).map_err(|err| format!("cannot listen at {path}: {err}"))
    };
    let requests = bind(socket::SOCKET, false)?;
    let screens = bind(socket::SCREENS, true)?;
    let mut sessiond = Sessiond::new(borrowed, display, settings, requests, screens);
    sessiond.start(time::monotonic_ns());
    sessiond.serve(&woken)
}

/// Has the signals that end sessiond write to a pipe it waits on, and
/// returns the pipe's end to read.
fn catch_signals() -> io::Result<File> {
    let (woken, wakes) = fd::pipe()?;
    fd::set_nonblocking(&woken, true)?;
    fd::set_nonblocking(&wakes, true)?;
    END.wake_through(wakes)?;
    for ends in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        signal::catch(ends, &END, libc::SA_RESTART)?;
    }
    // A window server or a client that went must not end sessiond: the
    // write to it fails instead.
    signal::ignore(libc::SIGPIPE)?;
    Ok(File::from(woken))
}

/// A sign-in authd is checking: the descriptors it was sent with, which
/// become the session's link and holder when authd opens the session.
#[derive(Debug)]
struct Opening {
    /// The account's name.
    name: String,
    /// sessiond's end of the link to the session's window server.
    link: OwnedFd,
    /// The session's holder of the screens.
    holder: OwnedFd,
}

/// A window server that connected to the screens socket after sessiond
/// started again, while authd is asked whether it keeps its session.
#[derive(Debug)]
struct Adopting {
    /// The account's name.
    name: String,
    /// The connection, which becomes the link.
    stream: UnixStream,
    /// Its holder of the screens.
    holder: OwnedFd,
}

/// What a password on the power check must be.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Needs {
    /// None: the person saw whose sessions end.
    Nothing,
    /// That account's own.
    Own(String),
    /// An administrator's.
    Administrator,
}

/// Which descriptors poll(2) found ready.
#[derive(Debug, Default)]
struct Ready {
    signal: bool,
    display: bool,
    consoled: bool,
    authd: bool,
    requests: bool,
    audiod: bool,
    screens: bool,
    /// The count of the supplies' changes moved.
    battery: bool,
    /// What the machine's performance profile comes to changed.
    saving: bool,
    spark: bool,
    /// The sessions whose links are ready.
    links: Vec<Number>,
    /// The sessions whose screen readers wrote.
    aloud: Vec<Number>,
    /// The places of the ready ones among the devices' descriptors.
    input: Vec<usize>,
}

/// sessiond.
struct Sessiond {
    borrowed: Borrowed,
    display: Display,
    devices: Devices,
    /// The input layer's control file, while it opens.
    input_control: Option<File>,
    authd: Authd,
    audiod: Audiod,
    sessions: Sessions,
    /// Each session's link and holder.
    links: BTreeMap<Number, Link>,
    /// When each session opened, in Unix seconds, for `session list`.
    opened: BTreeMap<Number, i64>,
    opening: Option<Opening>,
    adopting: BTreeMap<Number, Adopting>,
    ui: Ui,
    /// The tiles authd last answered.
    tiles: Vec<Tile>,
    requests: Listening,
    screens: Listening,
    settings: Settings,
    aids: access::Aids,
    /// The screen reader's service, which consoled starts and stops.
    voice: access::Voice,
    /// Whether the reader reads here, and whose screens.
    read_out: ReadOut,
    letters: Box<dyn Letters>,
    pointer: window_pointers::Picture,
    /// The controls on the screen with the panel, as last drawn, and the
    /// screen's left edge.
    controls: Vec<(Control, Rect)>,
    panel_left: i32,
    /// The magnifier's focus on the panel's screen, as last drawn.
    magnified: Option<(i32, i32)>,
    /// Whether the screens are to be drawn again.
    dirty: bool,
    /// What the screens showed when they were last drawn, as the log
    /// said it. Empty while sessiond is not in front.
    shown: String,
    /// The minute the clock last showed.
    minute: i64,
    /// When the graphical console left the front for a text console.
    away_since: Option<u64>,
    /// When the person last used an input device, as the kernel says
    /// or, without the input layer's control file, as sessiond hears:
    /// no input before sessiond started counts.
    last_input: u64,
    /// The last input when idle dimmed the backlight: input after it
    /// undoes the dim.
    dimmed_at: u64,
    power_check: Option<(PowerItem, Needs)>,
    /// The last change of the power mode by a person here.
    power_mode: Option<power_mode::Noted>,
    going: Option<Going>,
    /// The passwords and answers programs of the sessions ask for.
    prompts: Prompts,
    /// The work on files that runs in the sessions, and who waits for it.
    unfinished: Unfinished,
    /// The wait of the prompt about to show for its app's name.
    naming: Naming,
    /// The command that came with the `run` line being acted on, or why
    /// there is none.
    command: Result<Command, &'static str>,
    /// The sessions told that a prompt waits for them, whose window
    /// servers show the banner of `secure-key = "required"`.
    told_waiting: BTreeSet<Number>,
    /// The softened picture of the session whose prompt shows, from its
    /// window server, drawn under the prompt.
    backdrop: Option<(Number, Backdrop)>,
    /// When each person last confirmed to each app, by account name and
    /// bundle ID: a yes the app may take again within the time it gives.
    confirmed: BTreeMap<(String, String), u64>,
    /// The sessions whose people's hours are over, each with the Unix
    /// second their hours start again, 0 for none today (ADR 1111).
    frozen: BTreeMap<Number, u64>,
    /// The sessions whose programs were told that they pause, and when.
    pausing: BTreeMap<Number, u64>,
    /// The password typed at a frozen session's lock, kept while its
    /// time-up lock shows, for Ask for more time; wiped when it goes.
    kept: Option<(Number, Password)>,
    /// The people's pictures, decoded at the sides drawn.
    pictures: Pictures,
    /// The services that follow the sessions.
    followers: Followers,
    /// The file that says who is at the screen.
    front: Front,
    /// The panel's backlight, on a machine that has one.
    backlight: Option<Backlight>,
    battery: Battery,
    saving: Saving,
    /// The battery's words the window servers were last told.
    battery_told: String,
    sleeping: Sleeping,
}

impl Sessiond {
    fn new(
        borrowed: Borrowed,
        display: Display,
        settings: Settings,
        requests: Listening,
        screens: Listening,
    ) -> Sessiond {
        let devices = Devices::new();
        let ui =
            Ui::new(settings.show_people, settings.secure_key_required, devices.layout_short());
        let source = Source::built_in();
        let folders = font_index::folders::folders();
        let letters: Box<dyn Letters> = match Fonts::load(&folders, &source.fonts()) {
            Ok(fonts) => Box::new(fonts.minding(Path::new(FONTS_TRIED), &folders)),
            Err(why) => {
                eprintln!("sessiond: {why}; words are written in the consoles' letters");
                Box::new(Fixed::new())
            }
        };
        let pointer = window_pointers::Set::built_in().drawn(
            window_pointers::Shape::Default,
            POINTER_SIDE,
            window_pointers::Colour::White,
            0,
        );
        let input_control = File::open(INPUT_CONTROL)
            .inspect_err(|err| {
                eprintln!("sessiond: {INPUT_CONTROL}: {err}; idle counts from what sessiond hears");
            })
            .ok();
        let sleeping = Sleeping::watch(settings.power.button, time::monotonic_ns());
        Sessiond {
            borrowed,
            display,
            devices,
            input_control,
            authd: Authd::new(),
            audiod: volume::Audiod::new(),
            sessions: Sessions::default(),
            links: BTreeMap::new(),
            opened: BTreeMap::new(),
            opening: None,
            adopting: BTreeMap::new(),
            ui,
            tiles: Vec::new(),
            requests,
            screens,
            settings,
            aids: [false; 5],
            voice: access::Voice::default(),
            read_out: ReadOut::default(),
            letters,
            pointer,
            controls: Vec::new(),
            panel_left: 0,
            magnified: None,
            dirty: true,
            shown: String::new(),
            minute: 0,
            away_since: None,
            last_input: 0,
            dimmed_at: 0,
            power_check: None,
            power_mode: None,
            going: None,
            prompts: Prompts::default(),
            unfinished: Unfinished::default(),
            naming: Naming::default(),
            command: NO_COMMAND,
            told_waiting: BTreeSet::new(),
            backdrop: None,
            confirmed: BTreeMap::new(),
            frozen: BTreeMap::new(),
            pausing: BTreeMap::new(),
            kept: None,
            pictures: Pictures::new(),
            followers: Followers::default(),
            front: Front::new(Path::new(front::FILE)),
            backlight: backlight(),
            saving: Saving::open(Path::new(saving::STATE)),
            battery: Battery::open(
                Path::new(supplies::POWER_SUPPLY),
                Path::new(supplies::CHANGES),
                time::monotonic_ns(),
            ),
            battery_told: String::new(),
            sleeping,
        }
    }

    /// Lays out the screens, turns on the aids the state file has on,
    /// and asks inputd for the devices, at `now`.
    fn start(&mut self, now: u64) {
        self.last_input = now;
        // Nobody is there yet, whoever was when an earlier sessiond ended.
        self.say_who_is_there();
        self.arrange();
        let kept = access::read(Path::new(access::FILE));
        for aid in Aid::ALL.into_iter().filter(|aid| kept[aid.index()]) {
            self.turn(aid, true, false);
        }
        self.devices.connect(self.display.waited_on(), now);
        self.ui.set_battery(self.battery.corner(now));
        self.battery_told = self.battery.words(now);
        self.tell_power();
        self.watch_critical(now);
        // consoled lends the front when the graphical console shows,
        // which the layer says (EVENT_FRONT).
        if first_since_boot() {
            if let Some(backlight) = &mut self.backlight {
                backlight.restore(Path::new(brightness::STATE), now);
            }
            self.sign_in_by_itself(now);
        }
    }

    /// Serves until sessiond is asked to end, with the signals' pipe
    /// `woken`.
    fn serve(&mut self, woken: &File) -> Result<(), String> {
        loop {
            let now = time::monotonic_ns();
            let timeout = self.due(now).map(|at| Duration::from_nanos(at.saturating_sub(now)));
            let ready = self.wait(woken, timeout).map_err(|err| format!("poll: {err}"))?;
            let now = time::monotonic_ns();
            if ready.signal {
                let mut bytes = [0u8; 64];
                while matches!((&*woken).read(&mut bytes), Ok(read) if read > 0) {}
                if END.take() {
                    eprintln!("sessiond: asked to end");
                    if let Some(backlight) = &mut self.backlight {
                        backlight.save_pending(Path::new(brightness::STATE));
                    }
                    // Nothing says who comes to the screen from here on.
                    if self.front.is_behind(None) {
                        self.write_front(None, None);
                    }
                    return Ok(());
                }
            }
            if ready.display {
                self.heard_display(now);
            }
            if ready.consoled || self.borrowed.told_early() {
                self.heard_consoled(now);
            }
            if ready.authd || self.authd.due().is_some_and(|at| at <= now) {
                self.heard_authd(now);
            }
            if ready.requests || self.requests.due().is_some_and(|at| at <= now) {
                self.heard_requests(now);
            }
            if ready.audiod || self.audiod.due().is_some_and(|at| at <= now) {
                self.heard_audiod(now);
            }
            if ready.screens || self.screens.due().is_some_and(|at| at <= now) {
                self.heard_screens(now);
            }
            if ready.battery || self.battery.due().is_some_and(|at| at <= now) {
                self.heard_battery(now);
            }
            if ready.saving {
                self.saving.read();
                self.tell_power();
            }
            if ready.spark || self.sleeping.spark.due().is_some_and(|at| at <= now) {
                self.heard_spark(now);
            }
            for number in ready.links {
                self.heard_link(number, now);
            }
            for number in ready.aloud {
                self.heard_aloud(number);
            }
            if !ready.input.is_empty() {
                let heard = self.devices.heard(&ready.input, now);
                self.heard_input(heard, now);
            }
            self.tick(now);
            // The volume keys are sessiond's while a session's window
            // server has them, and audiod's on every other screen.
            let front = self.sessions.front();
            let served = front.and_then(|n| self.links.get(&n)).is_some_and(|l| !l.is_gone());
            self.audiod.hold_keys(served, now);
            self.offer_prompts(now);
            self.borrowed.write();
            let readers = self.borrowed.readers();
            for link in self.links.values_mut() {
                link.write();
                link.read_by(readers);
            }
            self.ready_to_sleep(now);
            self.ready_to_shut_down(now);
            self.say_who_is_there();
            self.speak(now);
            self.draw(now);
        }
    }

    /// Writes who is at the screen to its file, when that is somebody else
    /// than it says.
    fn say_who_is_there(&mut self) {
        let session = self.sessions.present();
        if self.front.is_behind(session) {
            let account = session.and_then(|number| self.account_of(number));
            self.write_front(session, account);
        }
    }

    /// Writes the file of who is at the screen, or says why it cannot.
    fn write_front(&mut self, session: Option<Number>, account: Option<u32>) {
        if let Err(err) = self.front.write(session, account) {
            eprintln!("sessiond: {}: {err}; no service learns who is there", front::FILE);
        }
    }

    /// When the loop has something to do of itself.
    fn due(&self, now: u64) -> Option<u64> {
        let clock = (self.sessions.shows_own() && !self.sessions.dark()).then(|| {
            let into = unix_seconds().rem_euclid(60).unsigned_abs();
            now + (60 - into) * SECOND
        });
        [
            self.sessions.due(),
            self.authd.due(),
            self.audiod.due(),
            self.requests.due(),
            self.screens.due(),
            self.devices.due(),
            self.battery.due(),
            self.sleeping.due(now),
            self.backlight.as_ref().and_then(Backlight::due),
            self.borrowed.due(),
            self.ui.due(),
            self.naming.due(),
            self.idle(now).map(|(at, _)| at),
            self.dimmed_watch(now),
            self.going.and_then(|going| going.due()),
            // Only a picture left for the next draw leaves it dirty.
            (self.dirty && !self.sessions.dark()).then_some(now),
            clock,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Waits for a descriptor, or until `timeout` ends.
    fn wait(&self, woken: &File, timeout: Option<Duration>) -> io::Result<Ready> {
        let (read, write) = (libc::POLLIN, libc::POLLIN | libc::POLLOUT);
        let wanted = |writes: bool| if writes { write } else { read };
        let mut fds = vec![
            PollFd::new(woken.as_fd(), read),
            PollFd::new(self.display.waited_on(), read),
            PollFd::optional(self.borrowed.consoled(), wanted(self.borrowed.writes())),
        ];
        let authd = added(&mut fds, reading(self.authd.waited_on()));
        let requests = added(&mut fds, reading(self.requests.waited_on()));
        let audiod = added(&mut fds, reading(self.audiod.waited_on()));
        let screens = added(&mut fds, reading(self.screens.waited_on()));
        let battery = added(&mut fds, reading(self.battery.waited_on().into_iter().collect()));
        let saving = added(&mut fds, reading(self.saving.waited_on().into_iter().collect()));
        let spark = added(&mut fds, reading(self.sleeping.spark.waited_on()));
        let numbers: Vec<Number> = self.links.keys().copied().collect();
        let links = added(
            &mut fds,
            self.links
                .values()
                .map(|link| PollFd::optional(link.waited_on(), wanted(link.writes()))),
        );
        let aloud = added(
            &mut fds,
            self.links.values().map(|link| PollFd::optional(link.aloud_waited_on(), read)),
        );
        let input = added(&mut fds, reading(self.devices.waited_on()));
        match poll::poll(&mut fds, timeout) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Ok(Ready::default()),
            Err(err) => return Err(err),
        }
        let hit = |at: usize| fds[at].revents() != 0;
        // The sessions whose places in `range` are ready.
        let of = |range: std::ops::Range<usize>| {
            range.zip(&numbers).filter(|&(at, _)| hit(at)).map(|(_, &number)| number).collect()
        };
        let any = |range: std::ops::Range<usize>| range.into_iter().any(hit);
        Ok(Ready {
            signal: hit(0),
            display: hit(1),
            consoled: hit(2),
            authd: any(authd),
            requests: any(requests),
            audiod: any(audiod),
            screens: any(screens),
            battery: any(battery),
            saving: any(saving),
            spark: any(spark),
            links: of(links),
            aloud: of(aloud),
            input: input.clone().filter(|&at| hit(at)).map(|at| at - input.start).collect(),
        })
    }

    /// Takes each step in `done`, at `now`.
    fn perform(&mut self, done: Vec<Do>, now: u64) {
        for step in done {
            match step {
                Do::Lend(number) => {
                    let lent = self.links.get(&number).map(|link| self.display.lend(link.holder()));
                    match lent {
                        Some(Ok(())) => {
                            eprintln!("sessiond: session {number} is in front");
                            self.followers.tell(&format!("front {number}"));
                            // The secure key counts while sessiond's own
                            // screens show, and is pressed again after.
                            self.ui.secure_key_forgotten();
                            // Not seen until the front comes back, when
                            // the page is set again.
                            self.ui.people_screen();
                            self.dirty = true;
                        }
                        Some(Err(err)) => {
                            eprintln!("sessiond: cannot lend the front to session {number}: {err}");
                            self.sessions.lend_failed(number);
                        }
                        None => {
                            eprintln!("sessiond: session {number} has no link to lend to");
                            self.sessions.lend_failed(number);
                        }
                    }
                }
                Do::Say(number, said) => {
                    match said {
                        Said::Locked => {
                            eprintln!("sessiond: session {number} is locked");
                            self.followers.tell(&format!("locked {number}"));
                            self.verify_ends(number, "The session is locked.");
                            self.shows_locked(number, now);
                        }
                        Said::Unlocked => {
                            eprintln!("sessiond: session {number} is unlocked");
                            self.followers.tell(&format!("unlocked {number}"));
                        }
                        Said::SignOut { .. } => {
                            self.verify_ends(number, "The session is signing out.");
                        }
                        _ => {}
                    }
                    let picture = picture_size(&self.display.screens());
                    if let Some(link) = self.links.get_mut(&number) {
                        // The picture under the prompt is asked for just
                        // before the front, and drawn before it comes.
                        if said == Said::GiveBack(Why::Prompt) {
                            self.backdrop = None;
                            if let Some(size) = picture {
                                link.ask_picture(size);
                            }
                        }
                        link.say(&said);
                    }
                }
                Do::Recall => {
                    if let Some(number) = self.sessions.lent() {
                        eprintln!("sessiond: took the front back from session {number}");
                    }
                    if let Err(err) = self.display.recall() {
                        eprintln!("sessiond: cannot take the front back: {err}");
                    }
                }
                Do::AttentionEnd => {
                    if let Err(err) = self.display.attention_end() {
                        eprintln!("sessiond: cannot end the secure key's raise: {err}");
                    }
                }
                Do::Ready(number, terminal) => {
                    let request = Request::ScreenReady { number, terminal };
                    self.authd.ask(request, &[], For::Ready(number), now);
                    // What was on at the sign-in turns on in the session,
                    // but for the reader, which `read_by` tells of.
                    let on = |aid: &Aid| self.aids[aid.index()] && *aid != Aid::ScreenReader;
                    if let Some(link) = self.links.get_mut(&number) {
                        for aid in Aid::ALL.into_iter().filter(on) {
                            link.say(&Said::Access { aid: aid.word().to_owned(), on: true });
                        }
                    }
                }
                Do::End(number, forced) => {
                    let request = Request::EndScreenSession { number, forced };
                    self.authd.ask(request, &[], For::End(number), now);
                }
                Do::LeaveFor(console) => self.leave_for(console, now),
                Do::Terminal(number) => {
                    let request = Request::ScreenTerminal { number, shows: TerminalShows::Shell };
                    self.authd.ask(request, &[], For::Terminal(number), now);
                }
                // Answered as any terminal is, so that the window server
                // hears that the system started it.
                Do::ActionsLog(number, client) => {
                    let shows = client.map_or(TerminalShows::Log, TerminalShows::LogOf);
                    let request = Request::ScreenTerminal { number, shows };
                    self.authd.ask(request, &[], For::Terminal(number), now);
                }
                Do::App { number, serial, id, opens } => {
                    let opens = match opens {
                        Opens::InFront => request::Opens::InFront,
                        Opens::Behind => request::Opens::Behind,
                        Opens::Nothing => request::Opens::Nothing,
                    };
                    let request =
                        Request::ScreenApp { number, id, opens, launched: None, activation: None };
                    self.authd.ask(request, &[], For::App(number, serial, None), now);
                }
                Do::Launch { number, serial, launcher, task, folder, how, activation } => {
                    match launch::request(number, &launcher, task, folder, how, activation) {
                        Ok(request) => {
                            let asked = For::App(number, serial, Some(launcher));
                            self.authd.ask(request, &[], asked, now);
                        }
                        Err(why) => self.app_started(number, serial, Err(why.to_owned())),
                    }
                }
                Do::Run { number, serial, terminal, administrator, launcher, activation } => {
                    match std::mem::replace(&mut self.command, NO_COMMAND) {
                        Ok(command) => {
                            let how = (terminal, administrator);
                            let request = launch::run(number, command, how, activation);
                            let asked = For::App(number, serial, launcher);
                            self.authd.ask(request, &[], asked, now);
                        }
                        Err(why) => self.app_started(number, serial, Err(why.to_owned())),
                    }
                }
                Do::EndProgram(number, process) => {
                    let request = Request::EndProgram { number, process };
                    self.authd.ask(request, &[], For::EndProgram(number, process), now);
                }
                Do::GoOnProgram(number, process) => {
                    let request = Request::GoOnProgram { number, process };
                    self.authd.ask(request, &[], For::GoOnProgram(number, process), now);
                }
                Do::AiService(number) => {
                    let request = Request::ScreenAiService { number };
                    self.authd.ask(request, &[], For::AiService(number), now);
                }
                Do::Notifications(number) => {
                    let request = Request::ScreenNotifications { number };
                    self.authd.ask(request, &[], For::Notifications(number), now);
                }
                Do::AiActions(number, serial, client) => match self.account_of(number) {
                    Some(account) => {
                        let request = Request::AiActions { number: account, client };
                        self.authd.ask(request, &[], For::AiActions(number, serial), now);
                    }
                    None => self.ai_actions(number, serial, AiRule::Unknown),
                },
                Do::AskManager(number, client) => {
                    if let Some(account) = self.account_of(number) {
                        let request = Request::AskAiActions { number: account, client };
                        self.authd.ask(request, &[], For::AskManager(number), now);
                    }
                }
            }
        }
    }

    /// The number of the account of session `number`'s person.
    fn account_of(&self, number: Number) -> Option<u32> {
        let name = &self.sessions.get(number)?.name;
        let users = accounts::users(&fs::read_to_string(PASSWD).unwrap_or_default());
        users.entries().find(|user| user.name == *name).map(|user| user.uid)
    }

    /// authd started a terminal in session `number`, at `now`, and
    /// answered `answer`.
    fn has_terminal(&mut self, number: Number, answer: &str, now: u64) {
        let Some((process, _)) = launch::started(answer) else {
            eprintln!("sessiond: authd answered `{answer}` for a terminal's process");
            return;
        };
        eprintln!("sessiond: session {number} has a new terminal: process {process}");
        let done = self.sessions.terminal(number, process);
        self.perform(done, now);
    }

    /// Tells the window server of session `number` what became of the
    /// app it asked for in `serial`.
    fn app_started(&mut self, number: Number, serial: u32, process: Result<u64, String>) {
        match &process {
            Ok(process) => eprintln!("sessiond: session {number} has a new app: process {process}"),
            Err(why) => eprintln!("sessiond: session {number}'s app did not start: {why}"),
        }
        if let Some(link) = self.links.get_mut(&number) {
            link.say(&Said::Started { serial, process });
        }
    }

    /// Hands the window server of session `number` what authd gave for
    /// `asked`, with the line `said` makes, or says that nothing came.
    fn hand(&mut self, asked: &For, number: Number, said: impl Fn(bool) -> Said) {
        let given = self.authd.given(asked);
        let Some(link) = self.links.get_mut(&number) else { return };
        let handed = given.is_some_and(|given| {
            let fds: Vec<BorrowedFd<'_>> = given.iter().map(AsFd::as_fd).collect();
            link.say_with(&said(true), &fds)
        });
        if !handed {
            link.say(&said(false));
        }
    }

    /// Answers the question `serial` of session `number`'s window server
    /// with `rule`.
    fn ai_actions(&mut self, number: Number, serial: u32, rule: AiRule) {
        if let Some(link) = self.links.get_mut(&number) {
            link.say(&Said::AiActions { serial, rule });
        }
    }

    /// Session `number` locked, at `now`: its lock screen shows if the
    /// person works in it, and the people if it was in front and the
    /// person switches. A secure screen that showed over it ends.
    fn shows_locked(&mut self, number: Number, now: u64) {
        let Some(name) = self.sessions.get(number).map(|session| session.name.clone()) else {
            return;
        };
        if self.sessions.chosen() == Some(number) {
            self.ui.lock_screen(number, &name);
            // Whether they have a security key may have changed since.
            self.ask_tiles(now);
        } else if self.sessions.lent() == Some(number) {
            self.ui.people_screen();
        } else {
            return;
        }
        if self.sessions.raised() {
            // A program of the session or idle locked it under the
            // secure screen, which gives way to the lock screen.
            let done = self.sessions.secure_done(true, false);
            self.perform(done, now);
        }
        // Drawn now, before the front is asked back: the person never
        // sees the desktop after it locked.
        self.dirty = true;
        self.draw(now);
    }

    /// Has consoled show the text console `console`, and gives it the
    /// front, at `now`.
    fn leave_for(&mut self, console: u32, now: u64) {
        match self.borrowed.leaves_for(console) {
            Ok(true) => match self.display.give_back() {
                Ok(()) => {
                    self.sessions.left();
                    self.away_since = Some(now);
                    self.ui.secure_key_forgotten();
                }
                Err(err) => {
                    eprintln!("sessiond: cannot give the front back to consoled: {err}");
                    let done = self.sessions.layer(Layer::Front, now);
                    self.perform(done, now);
                }
            },
            Ok(false) | Err(_) => {
                eprintln!("sessiond: consoled cannot show console {console} now");
                // Still in front, and nothing more to leave for.
                let done = self.sessions.layer(Layer::Front, now);
                self.perform(done, now);
            }
        }
    }

    /// Lays out the screens as they are now.
    fn arrange(&mut self) {
        if let Err(why) = self.display.arrange() {
            eprintln!("sessiond: cannot show on the screens: {why}");
        }
        let screens = self.display.screens();
        let width = screens.iter().map(|(left, size)| left + to_i32(size.0)).max().unwrap_or(0);
        let height = screens.iter().map(|(_, size)| to_i32(size.1)).max().unwrap_or(0);
        self.devices.set_area(width, height);
        self.dirty = true;
    }

    /// What the layer said of sessiond's holder.
    fn heard_display(&mut self, now: u64) {
        for heard in self.display.heard() {
            let layer = match heard {
                display::Heard::Screens => {
                    self.arrange();
                    continue;
                }
                display::Heard::Front => Layer::Front,
                display::Heard::Back => Layer::Back,
                display::Heard::Recalled => Layer::Recalled,
                display::Heard::Raised => Layer::Raised,
                display::Heard::BorrowerEnded => Layer::BorrowerEnded,
            };
            let lent = self.sessions.lent();
            let back = layer == Layer::Front && !self.sessions.stacked();
            if back {
                eprintln!("sessiond: the graphical console is in front");
            }
            let done = self.sessions.layer(layer, now);
            self.perform(done, now);
            match layer {
                Layer::Front | Layer::BorrowerEnded => {
                    // The text console the person went to was left: the
                    // session they went from hears so (section 7.5). The
                    // time it left is kept otherwise: a front that came
                    // back only to be given to consoled set it just now,
                    // in leave_for, and the lock clock at the console
                    // runs from it.
                    if back
                        && self.away_since.take().is_some()
                        && let Some(number) = self.sessions.chosen()
                        && let Some(link) = self.links.get_mut(&number)
                    {
                        link.say(&Said::ConsoleDone);
                    }
                    // Returned unasked: its window server ended, and the
                    // keeper starts another.
                    if let Some(number) = lent
                        && self.sessions.chosen() == Some(number)
                        && self.sessions.get(number).is_some_and(|s| s.phase == Phase::Restarting)
                    {
                        self.ui.note_screen(STARTING_AGAIN, None);
                    }
                }
                Layer::Raised => self.raised(now),
                Layer::Back | Layer::Recalled => self.ui.secure_key_forgotten(),
            }
            self.dirty = true;
        }
    }

    /// The secure key's raise was passed to sessiond, at `now`.
    fn raised(&mut self, now: u64) {
        match self.sessions.lent().and_then(|number| self.sessions.get(number)) {
            Some(session) => {
                let (number, name) = (session.number, session.name.clone());
                // A prompt that waits for the session shows in place of
                // the choices: the key proves it is the system asking.
                if let Some(asked) = self.prompts.first_for(number).cloned() {
                    let (shows, done) = self.sessions.prompt(number, now);
                    if shows {
                        // The window server keeps the front under the
                        // raise: its picture is asked for now.
                        self.backdrop = None;
                        let picture = picture_size(&self.display.screens());
                        if let (Some(size), Some(link)) = (picture, self.links.get_mut(&number)) {
                            link.ask_picture(size);
                        }
                        match self.prompt_as_shown(&asked, now) {
                            Some(asked) => {
                                eprintln!("sessiond: {} of session {number} shows", asked.id);
                                self.ui.prompt_screen(&asked, true);
                            }
                            None => self.ui.wait_screen(true),
                        }
                        self.perform(done, now);
                        return;
                    }
                }
                self.ui.secure_screen(&name);
            }
            None => {
                // sessiond's own screens showed: they are the system's
                // already, and stay.
                self.ui.secure_key(now);
                let done = self.sessions.secure_done(false, false);
                self.perform(done, now);
            }
        }
    }

    /// What consoled told.
    fn heard_consoled(&mut self, now: u64) {
        for told in self.borrowed.hear(now) {
            match (told, Whose::of(&self.sessions)) {
                (Told::Reader(readers), _) => {
                    self.read_out.told(readers, now);
                    self.ui.set_aid(Aid::ScreenReader, self.read_out.is_on());
                    self.dirty = true;
                }
                // As with the keyboard, the key that turns the screens on
                // does nothing else.
                (Told::Key(_) | Told::Console(_), _) if self.sessions.dark() => {
                    eprintln!("sessiond: a braille display turns the screens on");
                    self.last_input = self.last_input.max(now);
                    self.screens_on(now);
                }
                (told @ (Told::Key(_) | Told::Console(_)), Whose::Session(number)) => {
                    // The kernel counts no input for them.
                    self.last_input = self.last_input.max(now);
                    self.undim(now);
                    if let Some(link) = self.links.get_mut(&number) {
                        link.pass(told);
                    }
                }
                (Told::Console(console), Whose::Own) if !self.sessions.raised() => {
                    self.leave_for(console, now);
                }
                // A braille display types on these screens as a keyboard
                // does.
                (Told::Key(typed), Whose::Own) => {
                    let press = input::of_braille(typed).map(Input::Press);
                    self.heard_input(press.into_iter().collect(), now);
                }
                // consoled's own prompts are answered at its own console.
                (Told::Console(_) | Told::Prompt(_) | Told::Key(_), _) => {}
            }
        }
    }

    /// What the screen reader of session `number` has said and shown in
    /// braille, which the person hears while the session is in front.
    fn heard_aloud(&mut self, number: Number) {
        let Some(link) = self.links.get_mut(&number) else { return };
        let heard = link.hear_aloud(number);
        self.read_the_front();
        if !self.read_out.hears(number) {
            return;
        }
        for speech in heard.speech {
            self.borrowed.say(speech);
        }
        if heard.shows
            && let Some(screen) = self.links.get(&number).and_then(Link::text_screen)
        {
            self.borrowed.show(screen);
        }
    }

    /// Has what is read follow the front. What was still to be said of these
    /// screens, or of a session, ends when another comes to the front. A
    /// session that comes has its text screen shown again, and an empty one
    /// until it has any, so that nothing of who was there before stays.
    fn read_the_front(&mut self) {
        let whose = Whose::of(&self.sessions);
        if !self.read_out.is_for(whose) {
            return;
        }
        self.borrowed.say(Speech::Stop);
        if let Whose::Session(number) = whose {
            let empty = Screen::of(&[String::new()], 0, 0);
            let kept = self.links.get(&number).and_then(Link::text_screen);
            self.borrowed.show(kept.unwrap_or(&empty));
        }
    }

    /// What authd answered and told.
    fn heard_authd(&mut self, now: u64) {
        for heard in self.authd.heard(now) {
            match heard {
                authd::Heard::Connected => {
                    self.forget_work();
                    // Nothing is named when sessiond knows no session:
                    // authd would sweep the folders of sessions whose
                    // window servers have yet to connect again.
                    let numbers = self.known(None);
                    if !numbers.is_empty() {
                        let request = Request::ScreenSessions { numbers: numbers.clone() };
                        self.authd.ask(request, &[], For::Sessions(numbers), now);
                    }
                    self.ask_tiles(now);
                }
                authd::Heard::Event(ScreenEvent::Ended { number, how }) => {
                    self.ended(number, how, now);
                }
                authd::Heard::Event(ScreenEvent::Frozen { number, until }) => {
                    self.frozen_at(number, until, now);
                }
                // To a program its pause is a sleep of the machine's: it saves
                // what it holds before, and looks at the clock again after.
                authd::Heard::Event(ScreenEvent::Pausing { number }) => {
                    self.pausing.insert(number, now);
                    if let Some(link) = self.links.get_mut(&number) {
                        link.say(&Said::Sleep);
                    }
                }
                authd::Heard::Event(ScreenEvent::Thawed { number }) => {
                    // One paused before sessiond started again has no time.
                    let since = self.pausing.remove(&number).unwrap_or(now);
                    let seconds = u32::try_from((now - since) / SECOND).unwrap_or(u32::MAX);
                    if let Some(link) = self.links.get_mut(&number) {
                        link.say(&Said::Wake(seconds));
                    }
                    if self.frozen.remove(&number).is_some() {
                        eprintln!("sessiond: session {number} has time again");
                    }
                    self.kept = self.kept.take().filter(|(of, _)| *of != number);
                    self.ui.thawed(number);
                }
                authd::Heard::Event(ScreenEvent::Working { number, work }) => {
                    self.work_runs(number, work.as_deref(), now);
                }
                authd::Heard::Event(ScreenEvent::GuestWiping) => self.ui.set_guest_busy(true),
                authd::Heard::Event(ScreenEvent::GuestReady) => {
                    self.ui.set_guest_busy(false);
                    self.ask_tiles(now);
                }
                authd::Heard::Answer(asked, answer) => self.answered(asked, answer, now),
                authd::Heard::Prompt(prompt) => {
                    if let Some((id, typed)) = self.prompts.heard(prompt) {
                        self.prompted(id, typed, now);
                    }
                }
                // authd tells again the prompts that still wait.
                authd::Heard::PromptsConnected => self.prompts.clear(),
            }
            self.dirty = true;
        }
    }

    /// Asks authd for the tiles.
    fn ask_tiles(&mut self, now: u64) {
        self.authd.ask(Request::Tiles, &[], For::Tiles, now);
    }

    /// authd answered `answer` to what was `asked`.
    fn answered(&mut self, asked: For, answer: Answer, now: u64) {
        match (asked, answer) {
            (For::Tiles, Answer::Done(text)) => match Tile::decode_all(&text) {
                Some(tiles) => {
                    self.tiles.clone_from(&tiles);
                    self.ui.set_tiles(tiles);
                }
                None => eprintln!("sessiond: authd's tiles are not tiles"),
            },
            (For::SignIn(name) | For::NewPassword(name), answer) => {
                let opening = self.opening.take_if(|opening| opening.name == name);
                match (answer, opening) {
                    (Answer::Done(text), Some(opening)) => {
                        self.opened(&text, opening, now);
                    }
                    (Answer::Done(_), None) => {
                        eprintln!("sessiond: authd opened a session sessiond did not ask for");
                    }
                    // A refusal belongs to the page that asked: one the
                    // person left since says nothing of it.
                    (Answer::Refused(words), _) => {
                        if self.ui.checking() == Some(Checking::SignIn(&name)) {
                            self.ui.refused(ScreenRefusal::decode(&words), now);
                        }
                    }
                }
            }
            (For::Start { name, client }, answer) => {
                let opening = self.opening.take_if(|opening| opening.name == name);
                let answer = match (answer, opening) {
                    (Answer::Done(text), Some(opening)) => match self.opened(&text, opening, now) {
                        Some(number) => Answer::Done(number.to_string()),
                        None => {
                            Answer::Refused("the session's window server is not reached".into())
                        }
                    },
                    (Answer::Done(_), None) => {
                        Answer::Refused("sessiond did not ask for the session authd opened".into())
                    }
                    (Answer::Refused(words), _) => Answer::Refused(refusal_words(&words)),
                };
                if let Answer::Refused(why) = &answer {
                    eprintln!("sessiond: {name}'s session did not start: {why}");
                }
                if let Some(client) = client {
                    self.requests.answer(client, &answer);
                }
            }
            (For::Unlock(number, generation), Answer::Done(_)) => {
                let done = self.sessions.unlocked(number, generation, now);
                self.perform(done, now);
            }
            (For::Unlock(number, _), Answer::Refused(words)) => {
                if self.ui.checking() != Some(Checking::Unlock(number)) {
                    return;
                }
                match (ScreenRefusal::decode(&words), self.frozen.get(&number)) {
                    // The right password, past the hours.
                    (ScreenRefusal::NotNow(_), Some(&until)) => {
                        self.ui.time_up(number, again_words(until, unix_seconds()));
                    }
                    (refusal, _) => {
                        self.kept = None;
                        self.ui.refused(refusal, now);
                    }
                }
            }
            (For::Key(what), Answer::Done(ticket)) => {
                for intent in self.ui.key_proved(&what, Password::from(ticket.into_bytes())) {
                    self.intent(intent, now);
                }
            }
            (For::Key(what), Answer::Refused(words)) => self.ui.key_refused(&what, &words),
            (For::Terminal(number), Answer::Done(answer)) => {
                self.has_terminal(number, &answer, now);
            }
            (For::Terminal(number), Answer::Refused(words)) => {
                eprintln!("sessiond: session {number}'s terminal did not start: {words}");
            }
            (For::App(number, serial, launcher), Answer::Done(answer)) => {
                let started = launch::started(&answer);
                if matches!(started, Some((_, true))) {
                    self.has_terminal(number, &answer, now);
                }
                let process = started.map(|(process, _)| process);
                if let Some((process, launcher)) = process.zip(launcher) {
                    self.sessions.forget_ended(number, runs);
                    self.sessions.launched(number, process, &launcher);
                }
                let process = process.ok_or_else(|| "authd did not say its process".to_owned());
                self.app_started(number, serial, process);
            }
            (For::App(number, serial, _), Answer::Refused(words)) => {
                self.app_started(number, serial, Err(refusal_words(&words)));
            }
            (For::EndProgram(number, process), Answer::Done(_)) => {
                eprintln!("sessiond: session {number} ended the program of process {process}");
            }
            (For::EndProgram(number, process), Answer::Refused(words)) => {
                let why = refusal_words(&words);
                eprintln!("sessiond: session {number}: {why}");
                if let Some(link) = self.links.get_mut(&number) {
                    link.say(&Said::NotEnded { process, why });
                }
            }
            (For::GoOnProgram(number, process), Answer::Done(_)) => {
                eprintln!("sessiond: session {number} has the program of process {process} go on");
            }
            (For::GoOnProgram(number, process), Answer::Refused(words)) => {
                let why = refusal_words(&words);
                eprintln!("sessiond: session {number}: {why}");
                if let Some(link) = self.links.get_mut(&number) {
                    link.say(&Said::NotGoneOn { process, why });
                }
            }
            (For::AiService(number), answer) => {
                if let Answer::Refused(why) = answer {
                    eprintln!("sessiond: session {number} starts no service for AI clients: {why}");
                }
                self.hand(&For::AiService(number), number, |comes| Said::AiService { comes });
            }
            (For::Notifications(number), answer) => {
                if let Answer::Refused(why) = answer {
                    eprintln!("sessiond: session {number}'s desktop has no notifications: {why}");
                }
                self.hand(&For::Notifications(number), number, |comes| Said::Notifications {
                    comes,
                });
            }
            (For::AiActions(number, serial), Answer::Done(rule)) => {
                let rule = AiRule::of(rule.trim()).unwrap_or(AiRule::Unknown);
                self.ai_actions(number, serial, rule);
            }
            (For::AiActions(number, serial), Answer::Refused(words)) => {
                eprintln!("sessiond: no rule on AI clients for session {number}: {words}");
                self.ai_actions(number, serial, AiRule::Unknown);
            }
            (For::AskManager(_), Answer::Done(_)) => {}
            (For::AskManager(number), Answer::Refused(words)) => {
                eprintln!("sessiond: session {number}'s ask did not reach a manager: {words}");
            }
            (For::AskTime(number), answer) => {
                if self.ui.checking() != Some(Checking::AskTime(number)) {
                    return;
                }
                match answer {
                    Answer::Done(_) => {
                        eprintln!("sessiond: session {number} asked for more time");
                        self.ui.time_asked(number);
                    }
                    Answer::Refused(words) => self.ui.failed(&words),
                }
            }
            (For::Sessions(numbers), Answer::Done(text)) => {
                self.kept(&numbers, &KeptScreen::decode_all(&text), now);
            }
            (For::Sessions(numbers), Answer::Refused(words)) => {
                eprintln!("sessiond: authd does not say which sessions it keeps: {words}");
                for number in numbers {
                    self.adopting.remove(&number);
                }
            }
            (For::Check(name), answer) => self.checked(&name, &answer, now),
            (For::Desktop(client), answer) => self.requests.answer(client, &answer),
            (For::PowerMode(client, noted), answer) => {
                if let (Answer::Done(_), Some(noted)) = (&answer, noted) {
                    self.power_mode = Some(noted);
                }
                self.requests.answer(client, &answer);
            }
            (For::Passwd(name), answer) => {
                if self.ui.checking() != Some(Checking::ChangePassword(&name)) {
                    return;
                }
                match answer {
                    Answer::Done(_) => self.ui.password_changed(),
                    Answer::Refused(words) => self.ui.failed(&words),
                }
            }
            (For::Tiles | For::Ready(_) | For::End(_), Answer::Refused(words)) => {
                eprintln!("sessiond: authd refused: {words}");
            }
            (For::Prompted(id), Answer::Refused(words)) => {
                eprintln!("sessiond: authd refused the answer to prompt {id}: {words}");
            }
            // authd wrote down the sign-in just before it answered, and
            // the one who signed in last is the first tile: the tiles
            // asked for when the session opened came before that.
            (For::Ready(number), Answer::Done(terminal)) => {
                if !terminal.is_empty() {
                    self.has_terminal(number, &terminal, now);
                }
                self.ask_tiles(now);
            }
            (For::End(_) | For::Prompted(_), Answer::Done(_)) => {}
            (For::Verify(number, id), Answer::Done(_)) => {
                self.verified(number, id, Verdict::Yes, "", now);
            }
            (For::Verify(number, id), Answer::Refused(_)) => {
                if self.ui.checking() == Some(Checking::Verify(Key::Verify(number, id))) {
                    self.ui.failed(WRONG_PASSWORD);
                }
            }
        }
    }

    /// authd opened the session of `opening`, and answered `text`, its
    /// number, at `now`.
    fn opened(&mut self, text: &str, opening: Opening, now: u64) -> Option<Number> {
        let Ok(number) = text.trim().parse::<Number>() else {
            eprintln!("sessiond: authd answered `{text}` for a session's number");
            return None;
        };
        let linked = match Link::new(number, opening.link, opening.holder) {
            Ok(link) => {
                eprintln!("sessiond: session {number} of {} opened", opening.name);
                self.links.insert(number, link);
                self.opened.insert(number, unix_seconds());
                let done = self.sessions.opened(number, &opening.name, now);
                self.perform(done, now);
                Some(number)
            }
            Err(err) => {
                // A session sessiond cannot reach is of no use to the
                // person: authd ends it, and the sign-in says it failed.
                eprintln!("sessiond: session {number}'s link: {err}");
                let request = Request::EndScreenSession { number, forced: true };
                self.authd.ask(request, &[], For::End(number), now);
                self.ui.failed(DID_NOT_START);
                None
            }
        };
        self.ask_tiles(now);
        linked
    }

    /// authd keeps the sessions `kept` of those `asked` about: the others
    /// are gone, and the window servers of kept ones that connected
    /// again are taken back.
    fn kept(&mut self, asked: &[Number], kept: &[KeptScreen], now: u64) {
        for &number in asked {
            let adopting = self.adopting.remove(&number);
            let Some(kept) = kept.iter().find(|kept| kept.number == number) else {
                if self.sessions.get(number).is_some() {
                    eprintln!("sessiond: authd no longer keeps session {number}");
                    self.ended(number, Ended::Forced, now);
                }
                continue;
            };
            let Some(adopting) = adopting else { continue };
            match Link::new(number, OwnedFd::from(adopting.stream), adopting.holder) {
                Ok(mut link) => {
                    eprintln!("sessiond: took back session {number} of {}, locked", adopting.name);
                    // It said that it serves as it connected.
                    link.served();
                    self.links.insert(number, link);
                    let done = self.sessions.adopted(number, &adopting.name, &kept.terminals, now);
                    self.perform(done, now);
                    self.ask_tiles(now);
                }
                Err(err) => eprintln!("sessiond: session {number}'s link: {err}"),
            }
        }
    }

    /// Session `number` ended `how`, at `now`.
    fn ended(&mut self, number: Number, how: Ended, now: u64) {
        let session = self.sessions.get(number);
        let name = session.map(|session| session.name.clone());
        // authd only hears that its programs were hung up, as they are for
        // a person who signs out.
        let forced = how == Ended::SignedOut && session.is_some_and(|s| s.ends_at.is_some());
        let how = if forced { Ended::Forced } else { how };
        if name.is_some() {
            eprintln!("sessiond: session {number} ended: {}", how.word());
            self.followers.tell(&format!("ended {number}"));
        }
        let chosen = self.sessions.chosen() == Some(number);
        self.links.remove(&number);
        self.opened.remove(&number);
        self.adopting.remove(&number);
        self.prompts.ended(number);
        self.unfinished.ended(number);
        self.told_waiting.remove(&number);
        self.backdrop = self.backdrop.take().filter(|(of, _)| *of != number);
        self.frozen.remove(&number);
        self.pausing.remove(&number);
        self.kept = self.kept.take().filter(|(of, _)| *of != number);
        let done = self.sessions.ended(number, now);
        self.perform(done, now);
        if let Some(name) = name {
            if how == Ended::Keeper && chosen {
                self.ui.note_screen(STOPPED, Some(name));
            } else if chosen || self.ui.person() == Some(name.as_str()) {
                self.ui.people_screen();
            }
        }
        self.ask_tiles(now);
    }

    /// Session `number`'s person is past their hours until `until`
    /// (ADR 1111): authd paused their programs, and the session locks at
    /// once, showing nothing of it. Its lock looks like any other until
    /// their right password.
    fn frozen_at(&mut self, number: Number, until: u64, now: u64) {
        let Some(session) = self.sessions.get(number) else { return };
        if self.frozen.insert(number, until).is_none() {
            eprintln!("sessiond: session {number} of {} is past its hours, locked", session.name);
        }
        let done = self.sessions.lock(number, Locks::AtOnce, now);
        self.perform(done, now);
    }

    /// authd answered whether the power check's password was right.
    fn checked(&mut self, name: &str, answer: &Answer, now: u64) {
        let Some((item, needs)) = self.power_check.clone() else { return };
        // The person left the power check since it was asked: nothing
        // powers off on a page that no longer shows.
        if self.ui.checking() != Some(Checking::Power) {
            return;
        }
        match answer {
            Answer::Refused(_) => self.ui.failed(WRONG_PASSWORD),
            Answer::Done(_) if needs == Needs::Administrator && !is_administrator(name) => {
                self.ui.failed(NOT_ADMINISTRATOR);
            }
            Answer::Done(_) => {
                self.power_check = None;
                self.power(item, None, now);
            }
        }
    }

    /// The requests that came to sessiond's socket.
    fn heard_requests(&mut self, now: u64) {
        for heard in self.requests.requests(self.sessions.front(), now) {
            let answer = match heard.request {
                Ok(request) => self.request(request, heard.peer, heard.id, now),
                Err(why) => Some(Answer::Refused(why)),
            };
            let Some(answer) = answer else { continue };
            if let Answer::Refused(why) = &answer {
                eprintln!("sessiond: refused process {}: {why}", heard.peer.process);
            }
            self.requests.answer(heard.id, &answer);
        }
    }

    /// The answer to `request` of `peer` on connection `id`, at `now`;
    /// none when it comes later, or the connection is kept.
    fn request(&mut self, request: Asking, peer: Peer, id: u64, now: u64) -> Option<Answer> {
        let own = peer.screen().filter(|&number| self.sessions.get(number).is_some());
        let refused = |words: &str| Answer::Refused(words.to_owned());
        let answer = match request {
            Asking::State => match own {
                Some(number) => Answer::Done(format!("screen {number} {}", self.state_of(number))),
                None => Answer::Done("not a screen session".to_owned()),
            },
            Asking::Lock | Asking::Switch | Asking::SignOut if own.is_none() => {
                refused("only a program in a screen session may ask that of its session")
            }
            Asking::Lock => {
                let done = own.map_or_default(|n| self.sessions.lock(n, Locks::Asked, now));
                self.perform(done, now);
                Answer::Done(String::new())
            }
            Asking::Switch if own != self.sessions.front() => {
                refused("the session is not the one in front")
            }
            Asking::Switch => {
                let done = self.sessions.switch(now);
                self.perform(done, now);
                Answer::Done(String::new())
            }
            Asking::SignOut => {
                if let Some(number) = own {
                    self.leave(number, Leaving::SignOut, now);
                }
                Answer::Done(String::new())
            }
            Asking::Sleep | Asking::Power(_) if own.is_none() || own != self.sessions.front() => {
                refused("only the person in front may ask that")
            }
            Asking::Sleep => {
                self.sleep("the desktop", now);
                Answer::Done(String::new())
            }
            Asking::Power(item) => match own {
                Some(number) => self.power_from_desktop(item, number, now),
                None => refused("only the person in front may ask that"),
            },
            Asking::Brightness(_)
                if !peer.is_root() && (own.is_none() || own != self.sessions.front()) =>
            {
                refused("only root and the person in front may ask that")
            }
            Asking::Brightness(change) => self.brightness(change, now),
            Asking::Reader(_)
                if !peer.is_root() && (own.is_none() || own != self.sessions.front()) =>
            {
                refused("only root and the person in front may ask that")
            }
            Asking::Reader(change) => {
                if let Some(on) = change {
                    eprintln!("sessiond: the screen reader is turned {}", on_or_off(on));
                    self.turn(Aid::ScreenReader, on, true);
                }
                Answer::Done(on_or_off(self.read_out.is_on()).to_owned())
            }
            // Anyone in a session may read the power mode.
            Asking::PowerMode(None) if own.is_some() || peer.is_root() => self.power_mode_line(own),
            Asking::Volume(_) | Asking::PowerMode(_)
                if !self.is_front_or_administrator(&peer, own) =>
            {
                refused("only the person in front may ask that")
            }
            Asking::Volume(None) => volume::answer(),
            Asking::Volume(Some(line)) => {
                self.audiod.ask(&line, Asker::Client(id), now);
                return None;
            }
            Asking::PowerMode(Some((mode, client))) => {
                if !self.may_change_power_mode(own) {
                    return Some(refused("only an administrator may change the power mode"));
                }
                let request = Request::PowerMode { profile: mode.profile().to_owned() };
                let noted = self.account(own).and_then(|account| {
                    let at = u64::try_from(unix_seconds()).unwrap_or(0);
                    power_mode::Noted::begun(account, mode, client, at, self.power_mode.as_ref())
                });
                self.authd.ask(request, &[], For::PowerMode(id, noted), now);
                return None;
            }
            Asking::PowerMode(None) => refused("only a program in a screen session may ask that"),
            Asking::Eject(_) if own.is_none() || own != self.sessions.front() => {
                refused("only the person in front may ask that")
            }
            Asking::Eject(name) if !eject::is_listed(&name) => {
                refused("there is no such volume to pull out")
            }
            Asking::Eject(name) => {
                let session = own.and_then(|number| self.sessions.get(number));
                let account = session.map_or_default(|session| session.name.clone());
                let request = Request::EjectVolume { name, account };
                self.authd.ask(request, &[], For::Desktop(id), now);
                return None;
            }
            Asking::List
            | Asking::End(_)
            | Asking::Start { .. }
            | Asking::Follow
            | Asking::Updated { .. }
            | Asking::Settings
                if !peer.is_root() =>
            {
                refused("only root may ask that")
            }
            Asking::Start { name, command } => {
                return self.start_session(name, command, Some(id), now);
            }
            Asking::Follow => match self.followers.refusal() {
                Some(why) => Answer::Refused(why),
                None => {
                    if let Some(stream) = self.requests.take_stream(id) {
                        let lines = self.standing();
                        self.followers.add(stream, &lines);
                    }
                    return None;
                }
            },
            Asking::Updated { app, version } => {
                eprintln!("sessiond: {app} is updated to {version}");
                for link in self.links.values_mut() {
                    link.say(&Said::Updated { app: app.clone(), version: version.clone() });
                }
                Answer::Done(String::new())
            }
            Asking::Settings => {
                self.set_again(now);
                Answer::Done(String::new())
            }
            Asking::List => Answer::Done(self.list()),
            Asking::End(number) if self.sessions.get(number).is_none() => {
                Answer::Refused(format!("there is no screen session {number}"))
            }
            Asking::End(number) => {
                self.end_session(number, now);
                Answer::Done(String::new())
            }
            Asking::Show if peer.kind != Some(LoginKind::Console) => {
                refused("only a program at a text console may ask for the graphical sign-in")
            }
            Asking::Show => {
                if !self.borrowed.tell(&Ask::Show) {
                    return Some(refused(CONSOLED_AWAY));
                }
                // The person who typed it finds their own tile chosen
                // (section 4.4).
                if let Some(chosen) =
                    name_of(peer.user).and_then(|name| self.ui.person_panel(&name))
                {
                    let done = self.sessions.choose(chosen, now);
                    self.perform(done, now);
                    self.dirty = true;
                }
                Answer::Done(String::new())
            }
        };
        Some(answer)
    }

    /// Whether `peer`, in screen session `own`, may change what is the
    /// machine's from the desktop: the person in front, and an
    /// administrator in a screen session or as root.
    fn is_front_or_administrator(&self, peer: &Peer, own: Option<Number>) -> bool {
        peer.is_root() || (own.is_some() && own == self.sessions.front())
    }

    /// Whether session.toml lets the person of session `own` change the
    /// power mode.
    fn may_change_power_mode(&self, own: Option<Number>) -> bool {
        !self.settings.power_mode_for_administrators
            || own
                .and_then(|number| self.sessions.get(number))
                .is_none_or(|session| is_administrator(&session.name))
    }

    /// The name of the account that the session `own` is of.
    fn account(&self, own: Option<Number>) -> Option<&str> {
        own.and_then(|number| self.sessions.get(number)).map(|session| &*session.name)
    }

    /// Answers `power-mode`.
    fn power_mode_line(&self, own: Option<Number>) -> Answer {
        let may = self.may_change_power_mode(own);
        match power_mode::line(may, self.account(own), self.power_mode.as_ref()) {
            Some(line) => Answer::Done(line),
            None => Answer::Refused("tune(8) says no profile".to_owned()),
        }
    }

    /// Reads the settings again at `now` and takes those that a change of
    /// takes nothing from anyone: the idle times, what the lid, the power
    /// button and the battery do, and who may shut down. How the screens
    /// look and what they ask for stay as they were at the start.
    fn set_again(&mut self, now: u64) {
        let (settings, problems) = Settings::read();
        for problem in problems {
            eprintln!("sessiond: {problem}");
        }
        eprintln!("sessiond: the settings were read again");
        self.settings.power_at_sign_in = settings.power_at_sign_in;
        self.settings.power_mode_for_administrators = settings.power_mode_for_administrators;
        self.settings.idle = settings.idle;
        self.settings.power = settings.power;
        self.sleeping.set_button(settings.power.button, now);
        self.watch_critical(now);
    }

    /// The sessions sessiond knows, with `new` if one is: each is named
    /// whenever authd is asked which it keeps, since authd sweeps the
    /// folders of those it does not.
    fn known(&self, new: Option<Number>) -> Vec<Number> {
        let mut numbers: Vec<Number> =
            self.links.keys().chain(self.adopting.keys()).copied().chain(new).collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// Session `number`'s state as `session` and `session list` say it.
    fn state_of(&self, number: Number) -> &'static str {
        if self.sessions.front() == Some(number) {
            "front"
        } else if self.sessions.get(number).is_some_and(|session| session.locked) {
            "locked"
        } else {
            "behind"
        }
    }

    /// `session list`'s answer: each session, separated by tabs.
    fn list(&self) -> String {
        let entry = |session: &sessions::Session| {
            let since = self.opened.get(&session.number).map_or("-".to_owned(), i64::to_string);
            let state = self.state_of(session.number);
            format!("{} {} {state} {since}", session.number, session.name)
        };
        self.sessions.all().map(entry).collect::<Vec<_>>().join("\t")
    }

    /// The window servers that came to the screens socket.
    fn heard_screens(&mut self, now: u64) {
        for arrived in self.screens.arrivals(self.sessions.front(), now) {
            let process = arrived.peer.process;
            match self.arrival(&arrived) {
                Ok((number, name)) => {
                    let Arrived { stream, holder, .. } = arrived;
                    self.adopting.insert(number, Adopting { name, stream, holder });
                    let numbers = self.known(Some(number));
                    let request = Request::ScreenSessions { numbers: numbers.clone() };
                    self.authd.ask(request, &[], For::Sessions(numbers), now);
                }
                Err(why) => eprintln!("sessiond: process {process} at the screens socket: {why}"),
            }
        }
    }

    /// The session and the account of a window server that connected to
    /// the screens socket, if it is a session's window server: in the
    /// session's screen login, a child of its keeper, in the keeper's
    /// screen domain, as the keeper's user.
    fn arrival(&self, arrived: &Arrived) -> Result<(Number, String), String> {
        let peer = arrived.peer;
        let number = peer.screen().ok_or("it is not in a screen session")?;
        if self.links.get(&number).is_some_and(|link| !link.is_gone())
            || self.adopting.contains_key(&number)
        {
            return Err(format!("session {number} has a window server already"));
        }
        let server = Status::of(peer.process).ok_or("its status cannot be read")?;
        let keeper = Status::of(number).ok_or("its keeper's status cannot be read")?;
        let fits = server.parent == number
            && server.login == number
            && server.user == u64::from(peer.user)
            && server.domain.starts_with("people/=screen-")
            && keeper.login == number
            && keeper.user == server.user
            && keeper.domain == server.domain;
        if !fits {
            return Err(format!("it is not session {number}'s window server"));
        }
        let users = accounts::users(&fs::read_to_string(PASSWD).unwrap_or_default());
        let name = users
            .entries()
            .find(|user| u64::from(user.uid) == server.user)
            .map(|user| user.name.clone())
            .ok_or("its user has no account")?;
        Ok((number, name))
    }

    /// What session `number`'s window server said.
    fn heard_link(&mut self, number: Number, now: u64) {
        let Some(link) = self.links.get_mut(&number) else { return };
        let heard = link.hear(number);
        let gone = link.is_gone();
        // The reader's keys turn it over each time, once for all of them.
        if heard.iter().filter(|says| matches!(says, Says::Reader)).count() % 2 == 1 {
            self.reader_key(number);
        }
        for says in heard {
            match says {
                Says::Picture => self.picture_drawn(number),
                Says::Brightness(step) => self.brighten(number, step, now),
                Says::Volume(key) => self.volume_key(number, key, now),
                Says::Sleep => self.sleep_key(number, now),
                Says::Reader => {}
                Says::WhoAsked { serial, app, client } => {
                    let said = Named { app, client };
                    if !self.naming.answer(number, serial, said, now) {
                        eprintln!(
                            "sessiond: session {number} named an app no prompt waits for any more"
                        );
                    }
                }
                Says::Verify { id, bundle, within_ms, app, words } => {
                    let what = What::Verify { name: String::new(), app, words, bundle, within_ms };
                    self.verify(number, id, what, now);
                }
                says => {
                    if matches!(says, Says::Run { .. }) {
                        // Taken whether or not it is to run, so that the next
                        // such line has its own.
                        let link = self.links.get_mut(&number);
                        self.command = link.map_or(NO_COMMAND, Link::take_command);
                    }
                    if says == Says::Launchers {
                        self.sessions.forget_ended(number, runs);
                    }
                    self.going = self.going.and_then(|going| going.heard(number, &says, now));
                    let serves = matches!(says, Says::Up { .. });
                    match self.sessions.said(number, says, now) {
                        Ok(done) => {
                            if serves {
                                if let Some(link) = self.links.get_mut(&number) {
                                    link.served();
                                }
                                self.tell_battery(number, now);
                            }
                            self.perform(done, now);
                        }
                        Err(why) => {
                            eprintln!(
                                "sessiond: session {number} said a line out of turn: {}",
                                why.0
                            );
                        }
                    }
                }
            }
        }
        if gone {
            // Its keeper ends next, and authd says so; or the window
            // server connects again.
            self.links.remove(&number);
        }
        self.dirty = true;
    }

    /// What the keyboards, the pointers and the lid said, at `now`.
    fn heard_input(&mut self, heard: Vec<Input>, now: u64) {
        // Whether the input so far woke the screens: what came with it
        // does nothing else.
        let mut woke = false;
        for input in heard {
            if let Input::Lid(closed) = input {
                // The lid is a switch, no input of the person's (section
                // 4.5); what came after it is heard as the lid left the
                // screens.
                self.lid(closed, now);
                woke = false;
                continue;
            }
            if woke {
                continue;
            }
            self.last_input = self.last_input.max(now);
            if self.sessions.dark() {
                eprintln!("sessiond: input turns the screens on");
                self.screens_on(now);
                woke = true;
                continue;
            }
            self.undim(now);
            let intents = match input {
                Input::Press(press) => self.ui.press(press, now),
                Input::Click { x, y } => self.clicked(x, y),
                Input::Console(console) if self.sessions.shows_own() && !self.sessions.raised() => {
                    self.leave_for(console, now);
                    Vec::new()
                }
                Input::Reader => {
                    self.turn(Aid::ScreenReader, !self.read_out.is_on(), true);
                    Vec::new()
                }
                Input::CapsLock(on) => {
                    self.ui.set_caps_lock(on);
                    Vec::new()
                }
                // sessiond hears the brightness keys while its own
                // screens are in front; a window server, while its
                // session is.
                Input::Brightness(step) => {
                    if let Some(percent) = self.step_backlight(step, now) {
                        let level =
                            Level { icon: Icon::Brightness, shows: Shows::Percent(percent) };
                        self.show_level(level, window_frame::level::spoken(&level), now);
                    }
                    Vec::new()
                }
                Input::Sleep => {
                    self.sleep("the sleep key", now);
                    Vec::new()
                }
                Input::Pointer { x, y } => {
                    if self.sessions.shows_own() {
                        self.display.point((x, y), &self.pointer);
                    }
                    if self.aids[Aid::Magnifier.index()] {
                        self.dirty = true;
                    }
                    continue;
                }
                Input::Console(_) | Input::Woke | Input::Lid(_) => continue,
            };
            for intent in intents {
                self.intent(intent, now);
            }
            // A page the person left the secure screen's pages for, as
            // the power check's Cancel does, ends the raise: the session
            // is in front again, as Cancel on the secure screen does.
            if self.sessions.raised() && !self.ui.on_secure() {
                let done = self.sessions.secure_done(false, false);
                self.perform(done, now);
            }
            self.dirty = true;
        }
    }

    /// The control under a click at `x`, `y`, if any, clicked.
    fn clicked(&mut self, x: i32, y: i32) -> Vec<Intent> {
        let mut at = (x - self.panel_left, y);
        if let Some(focus) = self.magnified {
            let size =
                self.display.screens().into_iter().find(|(left, _)| *left == self.panel_left);
            if let Some((_, size)) = size {
                at = magnify::unmagnified(size, focus, at);
            }
        }
        let control = self.controls.iter().find(|(_, rect)| rect.contains(at.0, at.1));
        match control {
            Some(&(control, _)) => self.ui.click(control),
            None => Vec::new(),
        }
    }

    /// Does what the person asked on the screens, at `now`.
    fn intent(&mut self, intent: Intent, now: u64) {
        match intent {
            Intent::SignIn { name, password } => {
                let request =
                    Request::ScreenSession { name: name.clone(), password: password.take() };
                if let Err(words) = self.open(name.clone(), request, For::SignIn(name), now) {
                    self.ui.failed(words);
                }
            }
            Intent::AskKey { name, what, pin } => {
                let purpose = match what {
                    KeyFor::SignIn(_) | KeyFor::Unlock(_) => KeyUse::SignIn,
                    KeyFor::Prompt(_) => KeyUse::Elevate,
                };
                let request = Request::KeyProof { name, purpose, pin: pin.take() };
                self.authd.ask(request, &[], For::Key(what), now);
            }
            Intent::NewPassword { name, ticket, new } => {
                let request = Request::ScreenNewPassword { ticket, new: new.take() };
                if let Err(words) = self.open(name.clone(), request, For::NewPassword(name), now) {
                    self.ui.failed(words);
                }
            }
            Intent::Unlock { number, password } => match self.sessions.generation(number) {
                Some(generation) => {
                    let password = password.take();
                    // Its person's hours are over: a right password shows
                    // the time-up lock, whose Ask for more time sends it.
                    // What a security key proved was good for this once.
                    self.kept = (self.frozen.contains_key(&number)
                        && !password.starts_with(TICKET.as_bytes()))
                    .then(|| (number, Password::from(password.clone())));
                    let request = Request::ScreenUnlock { number, password };
                    self.authd.ask(request, &[], For::Unlock(number, generation), now);
                }
                None => self.ui.people_screen(),
            },
            Intent::AskTime { number } => {
                let kept = self.kept.take_if(|(of, _)| *of == number);
                match (kept, self.sessions.get(number)) {
                    (Some((_, password)), Some(session)) => {
                        let request = Request::AskTimeFor {
                            name: session.name.clone(),
                            password: password.take(),
                            minutes: ASK_MINUTES,
                        };
                        self.authd.ask(request, &[], For::AskTime(number), now);
                    }
                    // The password went with the page that showed it.
                    _ => self.ui.failed("Type your password again to ask for more time."),
                }
            }
            Intent::Choose(number) => {
                let done = self.sessions.choose(number, now);
                self.perform(done, now);
            }
            Intent::Lock => {
                let done = self.sessions.secure_done(true, false);
                self.perform(done, now);
            }
            Intent::Switch => {
                let done = self.sessions.secure_done(false, true);
                self.perform(done, now);
                self.ui.people_screen();
            }
            Intent::SignOut => {
                let lent = self.sessions.lent();
                let done = self.sessions.secure_done(false, false);
                self.perform(done, now);
                if let Some(number) = lent {
                    self.leave(number, Leaving::SignOut, now);
                }
                self.ui.people_screen();
            }
            Intent::Cancel => {
                let done = self.sessions.secure_done(false, false);
                self.perform(done, now);
                self.ui.people_screen();
            }
            Intent::ChangePassword { name, current, new } => {
                let request = Request::Passwd {
                    name: name.clone(),
                    current: current.take(),
                    new: new.take(),
                };
                self.authd.ask(request, &[], For::Passwd(name), now);
            }
            Intent::Power(item) => self.ask_power(item, now),
            Intent::Sleep => self.sleep("the power menu", now),
            Intent::PowerConfirmed { item, administrator } => {
                self.power_confirmed(item, administrator, now);
            }
            Intent::Aid(aid, on) => self.turn(aid, on, true),
            Intent::Prompted { id: Key::Verify(number, id), answer } => {
                self.confirm(number, id, answer, now);
            }
            Intent::Prompted { id: Key::Unfinished(number), answer } => {
                self.prompts.take(Key::Unfinished(number));
                let then = match answer {
                    Given::Unfinished(then) => then,
                    // Escape is Stay, and nothing else has an answer here.
                    Given::Password(_)
                    | Given::DriveKey { .. }
                    | Given::Chose(_)
                    | Given::Canceled => Then::Stay,
                };
                if let Some(leaving) = self.unfinished.answered(number, then) {
                    self.leave_now(number, leaving, now);
                }
                self.offer_prompts(now);
            }
            Intent::Prompted { id: Key::Authd(id), answer } => {
                // Never what was given: only that it was. A password for a
                // prompt that is gone is wiped as it is dropped.
                if let Some(asked) = self.prompts.take(Key::Authd(id)) {
                    eprintln!("sessiond: prompt {id} of session {} answered", asked.session);
                    let typed = match answer {
                        Given::Password(password) => Prompted::Password(password.take()),
                        Given::DriveKey { key, keep } => {
                            Prompted::DriveKey { key: key.take(), keep }
                        }
                        Given::Chose(choice) => Prompted::Chose(choice),
                        Given::Canceled | Given::Unfinished(_) => Prompted::Cancelled,
                    };
                    self.prompted(id, typed, now);
                }
                // The session's next prompt shows, or the session again.
                self.offer_prompts(now);
            }
        }
    }

    /// An app of session `number` asks, as `what`, to confirm that the
    /// person is at the screens (section 4.9), after its window server
    /// checked that the person pressed a key or a button in its window
    /// just now. `what` comes without the person's name, which is the
    /// session's.
    fn verify(&mut self, number: Number, id: u32, mut what: What, now: u64) {
        let Some(session) = self.sessions.get(number) else { return };
        let tile = self.tiles.iter().find(|tile| tile.name == session.name);
        let busy = self.prompts.verify_of(number).is_some();
        if let Some(words) = unavailable(session, tile, busy) {
            eprintln!("sessiond: confirmation {id} of session {number} is unavailable: {words}");
            return self.answer_verify(number, id, Verdict::Unavailable, words);
        }
        let name = session.name.clone();
        let What::Verify { name: whose, bundle, within_ms, .. } = &mut what else { return };
        whose.clone_from(&name);
        // A yes this person gave the app within the time it gives now;
        // a program outside a bundle chose its own name, so it keeps
        // none.
        let within = u64::from((*within_ms).min(WITHIN_MOST_MS)) * 1_000_000;
        let kept = bundle.as_ref().and_then(|bundle| self.confirmed.get(&(name, bundle.clone())));
        if kept.is_some_and(|&at| now.saturating_sub(at) <= within) {
            eprintln!("sessiond: confirmation {id} of session {number}: yes, given before");
            return self.answer_verify(number, id, Verdict::Yes, "");
        }
        let asked = Prompt { id: Key::Verify(number, id), session: number, what };
        if !self.prompts.verify(asked) {
            let words = "Too many prompts wait.";
            eprintln!("sessiond: confirmation {id} of session {number} is unavailable: {words}");
            return self.answer_verify(number, id, Verdict::Unavailable, words);
        }
        eprintln!("sessiond: confirmation {id} of session {number} waits");
        self.offer_prompts(now);
    }

    /// The person gave `answer` at confirming `id` of session `number`,
    /// at `now`: a password, which authd checks, or a cancel.
    fn confirm(&mut self, number: Number, id: u32, answer: Given, now: u64) {
        let asked =
            self.prompts.verify_of(number).filter(|asked| asked.id == Key::Verify(number, id));
        let Some(What::Verify { name, .. }) = asked.map(|asked| &asked.what) else { return };
        match answer {
            Given::Password(password) => {
                let request = Request::Check { name: name.clone(), password: password.take() };
                self.authd.ask(request, &[], For::Verify(number, id), now);
            }
            Given::DriveKey { .. } | Given::Chose(_) | Given::Unfinished(_) | Given::Canceled => {
                self.verified(number, id, Verdict::Canceled, "", now);
            }
        }
    }

    /// Confirming `id` of session `number` is answered `verdict`, at
    /// `now`: the app is told, a yes is kept for its bundle, and the
    /// session's next prompt shows, or the session again.
    fn verified(&mut self, number: Number, id: u32, verdict: Verdict, words: &str, now: u64) {
        let Some(asked) = self.prompts.take(Key::Verify(number, id)) else { return };
        eprintln!("sessiond: confirmation {id} of session {number}: {}", verdict.word());
        if let (Verdict::Yes, What::Verify { name, bundle: Some(bundle), .. }) =
            (verdict, asked.what)
        {
            let most = u64::from(WITHIN_MOST_MS) * 1_000_000;
            self.confirmed.retain(|_, at| now.saturating_sub(*at) <= most);
            self.confirmed.insert((name, bundle), now);
        }
        self.answer_verify(number, id, verdict, words);
        self.offer_prompts(now);
    }

    /// The confirming that waits for session `number`, if one does, is
    /// answered unavailable, for `words`: the session locked or signs
    /// out.
    fn verify_ends(&mut self, number: Number, words: &str) {
        let Some(Key::Verify(_, id)) = self.prompts.verify_of(number).map(|asked| asked.id) else {
            return;
        };
        self.prompts.take(Key::Verify(number, id));
        eprintln!("sessiond: confirmation {id} of session {number} is unavailable: {words}");
        self.answer_verify(number, id, Verdict::Unavailable, words);
    }

    /// Tells session `number`'s window server the answer to its `verify`
    /// `id`.
    fn answer_verify(&mut self, number: Number, id: u32, verdict: Verdict, words: &str) {
        if let Some(link) = self.links.get_mut(&number) {
            link.say(&Said::Verified { id, verdict, words: words.to_owned() });
        }
    }

    /// Session `number`'s window server drew the picture asked of it
    /// under the prompt: it is softened and dimmed, and shown under the
    /// prompt while the session's prompts show.
    fn picture_drawn(&mut self, number: Number) {
        if self.sessions.prompting() != Some(number) {
            eprintln!("sessiond: session {number} said a line out of turn: no prompt shows for it");
            return;
        }
        let picture = self.links.get(&number).and_then(Link::picture);
        match picture.and_then(|(pixels, size)| Backdrop::soften(pixels, size)) {
            Some(backdrop) => {
                self.backdrop = Some((number, backdrop));
                self.dirty = true;
            }
            None => eprintln!("sessiond: the picture of session {number} cannot be read"),
        }
    }

    /// Tells authd what was given at prompt `id`.
    fn prompted(&mut self, id: u64, typed: Prompted, now: u64) {
        let request = Request::Prompted { id, typed };
        self.authd.ask(request, &[], For::Prompted(id), now);
    }

    /// Shows the first prompt that waits for the person's session, when
    /// it may show (section 4.8), and leaves the prompt's page once none
    /// waits. A prompt opens by itself over the session in front; with
    /// `secure-key = "required"` it opens only on the secure screen the
    /// key brings, and the session's window server shows a banner
    /// meanwhile. A secure screen the person opened with the key stays:
    /// the prompt waits until it is closed. Also tells each session's
    /// window server whether a prompt waits for it.
    fn offer_prompts(&mut self, now: u64) {
        let required = self.settings.secure_key_required;
        if required {
            let waiting: BTreeSet<Number> = self.prompts.sessions().collect();
            for (number, said) in waiting
                .difference(&self.told_waiting)
                .map(|&number| (number, Said::PromptWaiting))
                .chain(self.told_waiting.difference(&waiting).map(|&n| (n, Said::PromptNone)))
            {
                if let Some(link) = self.links.get_mut(&number) {
                    link.say(&said);
                }
            }
            self.told_waiting = waiting;
        }
        let first = self.sessions.chosen().and_then(|number| self.prompts.first_for(number));
        let Some(asked) = first.cloned() else {
            self.naming.forget();
            if self.ui.prompt_shown().is_some() || self.sessions.prompting().is_some() {
                self.leave_prompt(now);
            }
            return;
        };
        let raised = self.sessions.raised();
        let opens = self.sessions.prompting() != Some(asked.session);
        let needs_key = required && asked.is_trusted();
        if (opens && (raised || needs_key)) || !self.sessions.may_prompt(asked.session) {
            // Asked about again when it is about to show.
            self.naming.forget();
            return;
        }
        let asked = if self.ui.prompt_shown() == Some(asked.id) {
            self.naming.forget();
            asked
        } else if let Some(asked) = self.prompt_as_shown(&asked, now) {
            asked
        } else {
            // In front already, for the prompt before: its page goes.
            if self.sessions.prompting().is_some() {
                self.ui.wait_screen(false);
                self.dirty = true;
            }
            return;
        };
        let (shows, done) = self.sessions.prompt(asked.session, now);
        if shows && self.ui.prompt_shown() != Some(asked.id) {
            eprintln!("sessiond: {} of session {} shows", asked.id, asked.session);
            self.ui.prompt_screen(&asked, raised);
            self.dirty = true;
        }
        self.perform(done, now);
    }

    /// The prompt `asked`, which is about to show, as it is to show, or
    /// nothing while it waits for its session's window server to name its
    /// app, which it is asked to.
    fn prompt_as_shown(&mut self, asked: &Prompt, now: u64) -> Option<Prompt> {
        let bundle = match (&asked.id, &asked.what) {
            (Key::Authd(id), What::Password { bundle, .. }) if !bundle.is_empty() => {
                Some((*id, bundle.clone()))
            }
            _ => None,
        };
        let link = self.links.get_mut(&asked.session);
        let (Some((id, app)), Some(link)) = (bundle, link) else {
            self.naming.forget();
            return Some(asked.clone());
        };
        match self.naming.step(id, asked.session, now) {
            NamingStep::Ask(serial) => {
                link.say(&Said::WhoAsks { serial, app });
                None
            }
            NamingStep::Wait => None,
            NamingStep::Show(said) => {
                let mut asked = asked.clone();
                if let What::Password { named, .. } = &mut asked.what {
                    *named = said;
                }
                Some(asked)
            }
        }
    }

    /// No prompt waits for the session sessiond showed prompts for, at
    /// `now`: it is in front again, as it was, and a secure screen the
    /// key brought for them ends.
    fn leave_prompt(&mut self, now: u64) {
        self.backdrop = None;
        let raised = self.sessions.raised();
        let mut done = self.sessions.prompt_done(now);
        if raised {
            done.extend(self.sessions.secure_done(false, false));
        }
        if self.ui.prompt_shown().is_some() {
            self.ui.people_screen();
        }
        self.perform(done, now);
        self.dirty = true;
    }

    /// Asks authd to open the session of `name` with `request`, sent with
    /// a new holder of the screens and the window server's end of a new
    /// link, at `now`.
    fn open(
        &mut self,
        name: String,
        request: Request,
        asked: For,
        now: u64,
    ) -> Result<(), &'static str> {
        if self.opening.is_some() {
            return Err(BUSY);
        }
        let made = File::options()
            .read(true)
            .write(true)
            .open(CONTROL)
            .and_then(|holder| Ok((OwnedFd::from(holder), UnixStream::pair()?)));
        match made {
            Ok((holder, (ours, theirs))) => {
                self.authd.ask(request, &[holder.as_fd(), theirs.as_fd()], asked, now);
                self.opening = Some(Opening { name, link: OwnedFd::from(ours), holder });
                Ok(())
            }
            Err(err) => {
                drop(request);
                eprintln!("sessiond: cannot start a sign-in: {err}");
                Err(NOT_STARTED)
            }
        }
    }

    /// Opens `name`'s screen session with no password, its first program
    /// `command` (the account's own when it is empty), for root's `session
    /// start` on connection `client`, or by itself at the boot when there
    /// is none. The answer when it cannot be asked; authd's comes later.
    fn start_session(
        &mut self,
        name: String,
        command: Vec<String>,
        client: Option<u64>,
        now: u64,
    ) -> Option<Answer> {
        let request = Request::ScreenStart { name: name.clone(), auto: client.is_none(), command };
        let asked = For::Start { name: name.clone(), client };
        match self.open(name, request, asked, now) {
            Ok(()) => None,
            Err(BUSY) => Some(Answer::Refused("another session is being opened: try again".into())),
            Err(_) => Some(Answer::Refused("the session could not start: the log says why".into())),
        }
    }

    /// Opens the session that session.toml's `auto-sign-in` names, if it
    /// does: at the first start since the boot alone, as the person may
    /// have signed out since.
    fn sign_in_by_itself(&mut self, now: u64) {
        let Some(name) = self.settings.auto_sign_in.clone() else { return };
        eprintln!("sessiond: signs {name} in by itself");
        if let Some(Answer::Refused(why)) = self.start_session(name.clone(), Vec::new(), None, now)
        {
            eprintln!("sessiond: cannot sign {name} in by itself: {why}");
        }
    }

    /// How the sessions stand, as a new follower is told: `unlocked N` or
    /// `locked N` for each, then `front N` for the one in front.
    fn standing(&self) -> Vec<String> {
        let each =
            self.sessions.all().filter(|session| session.phase != Phase::Ending).map(|session| {
                let state = if session.locked { "locked" } else { "unlocked" };
                format!("{state} {}", session.number)
            });
        let front = self.sessions.front().map(|number| format!("front {number}"));
        each.chain(front).collect()
    }

    /// Everyone who is signed in at the screen.
    fn signed_in(&self) -> Vec<Open> {
        let shown = |name: &str| {
            self.tiles
                .iter()
                .find(|tile| tile.name == name && !tile.full_name.is_empty())
                .map_or_else(|| name.to_owned(), |tile| tile.full_name.clone())
        };
        self.sessions
            .all()
            .filter(|session| session.phase != Phase::Ending)
            .map(|session| Open { name: session.name.clone(), shown: shown(&session.name) })
            .collect()
    }

    /// The person chose `item` on the desktop of session `number`, which is
    /// in front, at `now`: their session signs out first, and its sheet may
    /// hold the machine. With other people signed in the answer says where
    /// an administrator does it.
    fn power_from_desktop(&mut self, item: PowerItem, number: Number, now: u64) -> Answer {
        let name = self.sessions.get(number).map(|session| session.name.clone());
        let policy = self.settings.power_at_sign_in;
        match power::asked(item, policy, &self.signed_in(), name.as_deref(), false) {
            Asked::Now => {
                eprintln!("sessiond: session {number} asked to {}", item.words().to_lowercase());
                self.power(item, Some(number), now);
                Answer::Done(String::new())
            }
            Asked::Seen { heading, words } | Asked::Password { heading, words, .. } => {
                Answer::Refused(power::elsewhere(item, &heading, &words))
            }
        }
    }

    /// The person asked to shut down or restart, at `now`: what that
    /// asks first, if anything.
    fn ask_power(&mut self, item: PowerItem, now: u64) {
        let open = self.signed_in();
        let secure = self
            .sessions
            .lent()
            .filter(|_| self.sessions.raised())
            .and_then(|number| self.sessions.get(number))
            .map(|session| (session.number, session.name.clone()));
        let at_secure = secure.as_ref().map(|(_, name)| name.as_str());
        let administrator = at_secure.is_some_and(is_administrator);
        let policy = self.settings.power_at_sign_in;
        match power::asked(item, policy, &open, at_secure, administrator) {
            Asked::Now => self.power(item, secure.map(|(number, _)| number), now),
            Asked::Seen { heading, words } => {
                self.power_check = Some((item, Needs::Nothing));
                self.ui.power_check_screen(item, heading, words, None);
            }
            Asked::Password { heading, words, name, administrator } => {
                let needs = match (&name, administrator) {
                    (_, true) => Needs::Administrator,
                    (Some(own), false) => Needs::Own(own.clone()),
                    (None, false) => Needs::Administrator,
                };
                self.power_check = Some((item, needs));
                self.ui.power_check_screen(item, heading, words, Some(name));
            }
        }
    }

    /// The power check was confirmed, with the password typed if one was
    /// asked for, at `now`.
    fn power_confirmed(
        &mut self,
        item: PowerItem,
        administrator: Option<(String, Password)>,
        now: u64,
    ) {
        let Some((asked, needs)) = self.power_check.clone().filter(|(asked, _)| *asked == item)
        else {
            eprintln!("sessiond: a power check was confirmed that was not asked");
            return;
        };
        match (needs, administrator) {
            (Needs::Nothing, _) => {
                self.power_check = None;
                self.power(asked, None, now);
            }
            (Needs::Own(expected), Some((name, _))) if name != expected => {
                self.ui.failed(WRONG_PASSWORD);
            }
            (Needs::Own(_) | Needs::Administrator, Some((name, password))) => {
                let request = Request::Check { name: name.clone(), password: password.take() };
                self.authd.ask(request, &[], For::Check(name), now);
            }
            (Needs::Own(_) | Needs::Administrator, None) => self.ui.failed(WRONG_PASSWORD),
        }
    }

    /// Powers off or restarts the machine through consoled, which does
    /// it as its own menu does; after session `signing_out` signed out,
    /// if one is to, at `now`.
    fn power(&mut self, item: PowerItem, signing_out: Option<Number>, now: u64) {
        if let Some(number) = signing_out {
            let done = self.sessions.secure_done(false, false);
            self.perform(done, now);
            let leaving = match item {
                PowerItem::ShutDown => Leaving::ShutDown,
                PowerItem::Restart => Leaving::Restart,
            };
            return self.leave(number, leaving, now);
        }
        let power = match item {
            PowerItem::ShutDown => Power::Off,
            PowerItem::Restart => Power::Restart,
        };
        if self.borrowed.tell(&Ask::Power(power)) {
            eprintln!("sessiond: the machine powers {} as the sign-in asked", power.word());
        } else {
            eprintln!("sessiond: cannot power {}: {CONSOLED_AWAY}", power.word());
            self.ui.failed(CONSOLED_AWAY);
        }
    }

    /// The person of session `number` leaves it, as `leaving` says, at
    /// `now`. While work on files is running they are asked first.
    fn leave(&mut self, number: Number, leaving: Leaving, now: u64) {
        match self.unfinished.leave(number, leaving) {
            Some(running) => self.prompts.unfinished(number, running, leaving),
            None => self.leave_now(number, leaving, now),
        }
    }

    /// Session `number` signs out at `now`, and then the machine powers off
    /// or restarts, if that is how it is left.
    fn leave_now(&mut self, number: Number, leaving: Leaving, now: u64) {
        let item = match leaving {
            Leaving::SignOut => None,
            Leaving::ShutDown => Some(PowerItem::ShutDown),
            Leaving::Restart => Some(PowerItem::Restart),
        };
        let done = self.sessions.sign_out(number, false, now);
        self.perform(done, now);
        let Some(item) = item else { return };
        // While the work ran, someone else may have signed in.
        let other = |of: &Session| of.number != number && of.phase != Phase::Ending;
        if self.sessions.all().any(other) {
            eprintln!("sessiond: the machine stays on: another person signed in meanwhile");
        } else {
            self.going = Some(Going::after(number, item, now));
        }
    }

    /// Ends session `number`, which nobody may hold, from `now` on: its
    /// programs are told and have a few seconds to keep what is unsaved. The
    /// programs of a person past their hours are paused, so it ends at once.
    fn end_session(&mut self, number: Number, now: u64) {
        let done = if self.frozen.contains_key(&number) {
            self.sessions.end(number, now)
        } else {
            self.sessions.sign_out(number, true, now)
        };
        self.perform(done, now);
    }

    /// authd said what `work` on files runs for session `number`, at `now`,
    /// as docd told it.
    fn work_runs(&mut self, number: Number, work: Option<&str>, now: u64) {
        let running = work.and_then(|work| {
            let running = serde_json::from_str::<Running>(work).ok().filter(Running::is_sound);
            if running.is_none() {
                eprintln!("sessiond: authd told of work in session {number} that is not clear");
            }
            running
        });
        if let Some(running) = running
            && let Some(asked) = self.prompts.runs_on(number, running)
        {
            self.ui.prompt_changed(asked);
        }
        if let Some(leaving) = self.unfinished.heard(number, running) {
            eprintln!("sessiond: the work in session {number} is done, and it signs out");
            self.prompts.take(Key::Unfinished(number));
            self.leave_now(number, leaving, now);
        }
    }

    /// authd started again: what runs is not known, and nobody is signed out
    /// for it.
    fn forget_work(&mut self) {
        for number in self.unfinished.forget() {
            eprintln!("sessiond: session {number} stays: authd started again");
            self.prompts.take(Key::Unfinished(number));
        }
    }

    /// Turns `aid` on or off, keeping that in the state file when `keep`.
    fn turn(&mut self, aid: Aid, on: bool, keep: bool) {
        self.aids[aid.index()] = on;
        self.ui.set_aid(aid, on);
        if keep && let Err(err) = access::write(Path::new(access::FILE), self.aids) {
            eprintln!("sessiond: {}: {err}", access::FILE);
        }
        match aid {
            Aid::StickyKeys => self.devices.set_sticky_keys(on),
            // These screens are read when consoled tells that readerd
            // listens.
            Aid::ScreenReader => {
                self.read_out.turn(on, time::monotonic_ns());
                self.voice.ask(on);
                if !on {
                    self.borrowed.say(Speech::Stop);
                }
            }
            Aid::Magnifier | Aid::HighContrast | Aid::LargerText => {}
        }
        self.dirty = true;
    }

    /// The window server of session `number` heard the screen reader's
    /// keys, which count while that session is in front.
    fn reader_key(&mut self, number: Number) {
        if self.sessions.front() == Some(number) {
            self.turn(Aid::ScreenReader, !self.read_out.is_on(), true);
        } else {
            eprintln!("sessiond: session {number} pressed the screen reader's keys while behind");
        }
    }

    /// Has the screen reader say what changed on sessiond's own screens, if
    /// it is on, and a braille display show it: the page whole as they come
    /// to the front. What changes while they are not there is not said.
    fn speak(&mut self, now: u64) {
        self.read_the_front();
        let changed = self.ui.take_spoken();
        let spoken = if self.read_out.take_page() { vec![Speak::Page] } else { changed };
        if spoken.is_empty() || !self.read_out.reads_own() {
            return;
        }
        let (time, date) = clock(unix_seconds());
        let view = self.ui.view(now, &time, &date);
        // A braille display shows the control with the focus, or the
        // page, as one row, as consoled's reader does (section 4.13).
        let row = match view.focus {
            Some(focus) => spoken::control(&view, focus),
            None => spoken::page(&view),
        };
        self.borrowed.show(&Screen::of(&[row], 0, 0));
        if !self.read_out.is_on() {
            return;
        }
        for speak in spoken {
            let said = match (speak, view.focus) {
                (Speak::Typed, _) => continue,
                (Speak::Page, _) | (Speak::Lines, None) => Speech::Now(spoken::page(&view)),
                (Speak::Focus(control), _) => Speech::Now(spoken::control(&view, control)),
                (Speak::Lines, Some(focus)) => Speech::Say(spoken::control(&view, focus)),
            };
            self.borrowed.say(said);
        }
    }

    /// What is due of itself at `now`.
    fn tick(&mut self, now: u64) {
        for (number, name) in self.sessions.late(now) {
            eprintln!("sessiond: session {number}'s desktop did not start within 15 seconds");
            if self.sessions.chosen() == Some(number) {
                self.ui.note_screen(DID_NOT_START, Some(name));
            }
        }
        let done = self.sessions.tick(now);
        self.perform(done, now);
        if self.ui.tick(now) {
            self.dirty = true;
        }
        self.read_last_input();
        if let Some((at, step)) = self.idle(now)
            && at <= now
        {
            match step {
                Step::Lock(number) => {
                    eprintln!("sessiond: idle locks session {number}");
                    let done = self.sessions.lock(number, Locks::AtOnce, now);
                    self.perform(done, now);
                }
                Step::Dim => self.dim(now),
                Step::Undim => self.undim(now),
                Step::ScreensOff => {
                    eprintln!("sessiond: idle turns the screens off");
                    self.screens_off(now);
                }
                Step::Sleep => self.sleep_idle(now),
            }
        }
        self.rest_if_critical(now);
        if let Some(going) = self.going
            && going.goes(now, |number| self.sessions.get(number).is_some())
        {
            self.going = None;
            self.power(going.item, None, now);
        }
        if let Some(backlight) = &mut self.backlight {
            backlight.save_if_due(Path::new(brightness::STATE), now);
        }
        let Sessiond { borrowed, display, devices, voice, .. } = self;
        borrowed.stand_again(now, || display.lendable());
        voice.settle(|ask| borrowed.tell(ask));
        devices.tick(now, display.waited_on());
        let minute = unix_seconds().div_euclid(60);
        if minute != self.minute && self.sessions.shows_own() {
            self.dirty = true;
        }
    }

    /// When to read the time of the last input again, while a session's
    /// screens are dimmed: sessiond hears none of its input, and a person
    /// who is back must see the dim go at once ([`idle::DIMMED_WATCH`]).
    /// The dim lasts [`idle::DIM_BEFORE`] seconds at most.
    fn dimmed_watch(&self, now: u64) -> Option<u64> {
        let dimmed = self.backlight.as_ref().is_some_and(Backlight::is_dimmed);
        (dimmed && !self.sessions.dark() && !self.sessions.shows_own())
            .then(|| now.saturating_add(idle::DIMMED_WATCH))
    }

    /// The next step of idle, and when it is due.
    fn idle(&self, now: u64) -> Option<(u64, Step)> {
        let screens = Screens {
            off: self.sessions.dark(),
            backlight: self.backlight.is_some(),
            dimmed: self
                .backlight
                .as_ref()
                .is_some_and(Backlight::is_dimmed)
                .then_some(self.dimmed_at),
            on_battery: self.battery.on_battery(),
            closed: self.sleeps_closed(),
            awake_until: self.sleeping.awake_until(),
        };
        idle::next(&self.settings.idle, self.showing(now), self.last_input, screens)
    }

    /// Turns the screens off at `now`, as idle, the lid and a sleep do.
    fn screens_off(&mut self, now: u64) {
        let done = self.sessions.set_dark(true, now);
        self.perform(done, now);
        if let Err(why) = self.display.off() {
            eprintln!("sessiond: cannot turn the screens off: {why}");
        }
    }

    /// Turns the screens on at `now`, with the backlight's level from
    /// before a dim: the lock screen shows if the lock time has passed.
    fn screens_on(&mut self, now: u64) {
        let done = self.sessions.set_dark(false, now);
        if let Err(why) = self.display.on() {
            eprintln!("sessiond: cannot turn the screens on: {why}");
        }
        self.perform(done, now);
        self.undim(now);
        self.dirty = true;
    }

    /// Dims the backlight at `now`: the screens turn off soon.
    fn dim(&mut self, now: u64) {
        let Some(backlight) = &mut self.backlight else { return };
        self.dimmed_at = self.last_input;
        match backlight.dim(now) {
            Ok(()) => eprintln!("sessiond: idle dims the screens"),
            Err(why) => eprintln!("sessiond: cannot dim {}: {why}", backlight.name()),
        }
    }

    /// Brings the backlight back at `now` from a dim, if it is dimmed.
    fn undim(&mut self, now: u64) {
        let Some(backlight) = &mut self.backlight else { return };
        if let Err(why) = backlight.undim(now) {
            eprintln!("sessiond: cannot set the brightness of {}: {why}", backlight.name());
        }
    }

    /// Takes `step` on the backlight at `now`: how bright the panel then
    /// looks, if there is a backlight and it took the level.
    fn step_backlight(&mut self, step: screen_link::Step, now: u64) -> Option<u8> {
        let backlight = self.backlight.as_mut()?;
        match backlight.step(step, now) {
            Ok(percent) => {
                say_brightness(backlight);
                Some(percent)
            }
            Err(why) => {
                eprintln!("sessiond: cannot set the brightness of {}: {why}", backlight.name());
                None
            }
        }
    }

    /// Session `number`'s window server heard a brightness key at `now`:
    /// the panel steps while that session is in front, and the window
    /// server is told the level to show.
    fn brighten(&mut self, number: Number, step: screen_link::Step, now: u64) {
        if self.sessions.front() != Some(number) {
            eprintln!("sessiond: session {number} asked for a brightness step while behind");
            return;
        }
        let Some(percent) = self.step_backlight(step, now) else { return };
        if let Some(link) = self.links.get_mut(&number) {
            link.say(&Said::Level { kind: LevelKind::Brightness, percent });
        }
    }

    /// Session `number`'s window server heard a volume key at `now`: the
    /// sound changes while that session is in front.
    fn volume_key(&mut self, number: Number, key: screen_link::VolumeKey, now: u64) {
        if self.sessions.front() != Some(number) {
            eprintln!("sessiond: session {number} asked for a volume key while behind");
            return;
        }
        self.audiod.ask(volume::key_line(key), Asker::Key(number), now);
    }

    /// What audiod answered by `now`: a key's level is shown, a request's
    /// answered.
    fn heard_audiod(&mut self, now: u64) {
        for (asker, answer) in self.audiod.heard(now) {
            match asker {
                Asker::Client(client) => self.requests.answer(client, &answer),
                Asker::Key(number) => {
                    if let Answer::Refused(why) = &answer {
                        eprintln!("sessiond: a volume key did nothing: {why}");
                    }
                    if let (Some(said), Some(link)) =
                        (volume::level(&answer), self.links.get_mut(&number))
                    {
                        link.say(&said);
                    }
                }
            }
        }
    }

    /// Answers a `brightness` request at `now`, changing the brightness
    /// as `change` asks: `PERCENT NAME TYPE`.
    fn brightness(&mut self, change: Option<Brighten>, now: u64) -> Answer {
        let Some(backlight) = &mut self.backlight else {
            return Answer::Refused("this machine has no backlight Dukovo can set".to_owned());
        };
        let percent = match change {
            None => Ok(backlight.read_percent(now)),
            Some(Brighten::Step(step)) => backlight.step(step, now),
            Some(Brighten::To(percent)) => backlight.set_percent(percent, now),
        };
        if change.is_some() && percent.is_ok() {
            say_brightness(backlight);
        }
        match percent {
            Ok(percent) => {
                Answer::Done(format!("{percent} {} {}", backlight.name(), backlight.kind().word()))
            }
            Err(why) => Answer::Refused(format!("{} refused the level: {why}", backlight.name())),
        }
    }

    /// The count of the supplies' changes moved, or the battery's timer
    /// came, at `now`: the corner, the window servers' lists and the
    /// level show the battery as it is, and the person is warned when it
    /// runs low (section 4.21).
    fn heard_battery(&mut self, now: u64) {
        let changed = self.battery.read(now);
        if self.ui.set_battery(self.battery.corner(now)) && self.sessions.shows_own() {
            self.dirty = true;
        }
        let words = self.battery.words(now);
        if words != self.battery_told {
            for link in self.links.values_mut() {
                link.say(&Said::Battery(words.clone()));
            }
            self.battery_told.clone_from(&words);
        }
        self.tell_power();
        self.watch_critical(now);
        if let (Some(plugged), Some(charge)) = (changed.plugged, self.battery.charge()) {
            eprintln!("sessiond: {words}");
            let (kind, charging) =
                if plugged { (LevelKind::Charging, true) } else { (LevelKind::OnBattery, false) };
            let percent = charge.percent;
            if self.sessions.shows_own() {
                let level =
                    Level { icon: Icon::Battery { charging }, shows: Shows::Percent(percent) };
                self.show_level(level, words.clone(), now);
            } else if let Some(link) = self.sessions.front().and_then(|n| self.links.get_mut(&n)) {
                link.say(&Said::Level { kind, percent });
            }
        }
        if let Some(percent) = changed.warn {
            eprintln!("sessiond: the battery is low: {percent}%");
            let seconds = self.battery.seconds(now).map(|s| u32::try_from(s).unwrap_or(u32::MAX));
            for link in self.links.values_mut() {
                link.say(&Said::BatteryLow { percent, seconds });
            }
        }
    }

    /// Tells session `number`'s window server, which is up (again) at
    /// `now`, the battery for its list of windows, what powers the machine,
    /// and the warning of a battery that runs low or is almost empty: a
    /// person who signs in at 8% hears of it.
    fn tell_battery(&mut self, number: Number, now: u64) {
        let seconds = self.battery.seconds(now).map(|s| u32::try_from(s).unwrap_or(u32::MAX));
        let warning = self.battery.warning();
        let Some(link) = self.links.get_mut(&number) else { return };
        if !self.battery_told.is_empty() {
            link.say(&Said::Battery(self.battery_told.clone()));
        }
        let (on_battery, saving) = (self.battery.on_battery(), self.saving.is_on());
        link.say(&Said::Power { on_battery, saving });
        if let Some(percent) = warning {
            link.say(&Said::BatteryLow { percent, seconds });
        }
        self.tell_critical(number, now);
    }

    /// Shows `level` on sessiond's own screens from `now`, and has the
    /// screen reader say `spoken` if it is on.
    fn show_level(&mut self, level: Level, spoken: String, now: u64) {
        self.ui.show_level(level, now);
        if self.read_out.is_on() {
            self.borrowed.say(Speech::Now(spoken));
        }
        self.dirty = true;
    }

    /// Reads when the person last used an input device, as the kernel
    /// says (INPUT_LAST). A failure is logged once, and idle then counts
    /// from what sessiond hears.
    fn read_last_input(&mut self) {
        let Some(control) = &self.input_control else { return };
        match input::last_input(control.as_fd()) {
            Ok(last) => self.last_input = self.last_input.max(last),
            Err(err) => {
                eprintln!("sessiond: {INPUT_CONTROL}: {err}; idle counts from what sessiond hears");
                self.input_control = None;
            }
        }
    }

    /// What shows, as idle has it. The person's own session, unlocked,
    /// counts as in front while the screens are off or the secure
    /// screen is over it, so that its lock clock runs on through both
    /// (section 4.5).
    fn showing(&self, now: u64) -> Showing {
        let chosen = self.sessions.chosen().and_then(|number| self.sessions.get(number));
        let working = chosen.filter(|session| {
            !session.locked && !session.signing_out && session.phase != Phase::Ending
        });
        match working {
            // At a text console: the session locks on its time from
            // when the graphical console left the front.
            Some(session) if !self.sessions.stacked() => Showing::Console {
                number: session.number,
                lock_after: session.locking.lock_after,
                since: self.away_since.unwrap_or(now),
            },
            Some(session) => Showing::Session {
                number: session.number,
                lock_after: session.locking.lock_after,
                inhibited: !session.inhibits.is_empty(),
            },
            None if self.sessions.shows_own() => Showing::Own,
            None => Showing::Nothing,
        }
    }

    /// Draws the screens again if they changed, at `now`.
    fn draw(&mut self, now: u64) {
        // The password kept for Ask for more time goes with the page that
        // asked for it, or that shows the time-up lock.
        if let Some((number, _)) = &self.kept
            && self.ui.time_up_shown() != Some(*number)
            && self.ui.checking() != Some(Checking::Unlock(*number))
        {
            self.kept = None;
        }
        // A key no longer blinks for a page that the person left.
        self.authd.asks_key_for(self.ui.asks_key().as_ref());
        if !self.dirty || self.sessions.dark() {
            return;
        }
        self.dirty = false;
        let seconds = unix_seconds();
        self.minute = seconds.div_euclid(60);
        let (time, date) = clock(seconds);
        let mut view = self.ui.view(now, &time, &date);
        // The pictures are drawn on the first screen alone, at its zoom.
        if let Some(&(_, size)) = self.display.screens().first() {
            let zoom = zoom_of(size);
            self.pictures.start();
            view.give_pictures(|account, points| {
                let side = u32::try_from(zoom.pixels(points)).ok()?;
                self.pictures.of(account, side, decode::decoded)
            });
            self.pictures.done();
            // Drawn again at the loop's next turn, with the next picture.
            self.dirty |= self.pictures.waiting();
        }
        // Logged once it can be seen: a prompt is drawn while its session
        // still has the front and hears the keys, and what is put on screens
        // that are off shows only once they turn on.
        let in_front = self.sessions.shows_own();
        let shown = if in_front { self.ui.shown() } else { String::new() };
        if shown != self.shown {
            if in_front {
                eprintln!("sessiond: the screens show {shown}");
            }
            self.shown = shown;
        }
        let theme = self.theme();
        let magnifier = self.aids[Aid::Magnifier.index()];
        for (at, (left, size)) in self.display.screens().into_iter().enumerate() {
            let look = draw::Look {
                theme: &theme,
                letters: &*self.letters,
                zoom: zoom_of(size),
                backdrop: self
                    .backdrop
                    .as_ref()
                    .filter(|(of, _)| self.sessions.prompting() == Some(*of))
                    .map(|(_, backdrop)| backdrop),
            };
            let panel_here = at == 0;
            let drawn = draw::draw(&view, &look, size, panel_here);
            let mut pixels = drawn.pixels;
            if panel_here {
                self.panel_left = left;
                self.magnified = magnifier.then(|| self.focus(&view, &drawn.controls));
                if let Some(focus) = self.magnified {
                    pixels = magnify::magnify(&pixels, size, focus);
                }
                self.controls = drawn.controls;
            }
            if let Err(why) = self.display.paint(at, &pixels, in_front) {
                eprintln!("sessiond: cannot show screen {at}: {why}");
            }
        }
    }

    /// Where the magnifier looks on the panel's screen: the control with
    /// the focus, or the pointer.
    fn focus(&self, view: &session_screens::View, controls: &[(Control, Rect)]) -> (i32, i32) {
        let focused = view.focus.and_then(|focus| controls.iter().find(|(c, _)| *c == focus));
        match focused {
            Some((_, rect)) => (rect.x + rect.w / 2, rect.y + rect.h / 2),
            None => {
                let (x, y) = self.devices.place();
                (x - self.panel_left, y)
            }
        }
    }

    /// The theme the screens are drawn with: the look of the session
    /// whose screen shows, or the machine's, with the aids over it.
    fn theme(&self) -> Theme {
        let person = self.ui.person().and_then(|name| self.sessions.of_name(name));
        match person.and_then(|session| session.look.as_ref()) {
            Some(look) => theme_of(look, self.aids),
            None => theme_of(&self.settings.look_now(Path::new(LOCALTIME)), self.aids),
        }
    }
}

/// Adds `more` to `fds`, and returns where they are.
fn added<'a>(
    fds: &mut Vec<PollFd<'a>>,
    more: impl IntoIterator<Item = PollFd<'a>>,
) -> std::ops::Range<usize> {
    let first = fds.len();
    fds.extend(more);
    first..fds.len()
}

/// `all`, each waited on until it can be read.
fn reading(all: Vec<BorrowedFd<'_>>) -> impl Iterator<Item = PollFd<'_>> {
    all.into_iter().map(|fd| PollFd::new(fd, libc::POLLIN))
}

/// Says in the log the level `backlight` was just set to.
fn say_brightness(backlight: &Backlight) {
    eprintln!(
        "sessiond: the brightness of {} is {} ({}%)",
        backlight.name(),
        backlight.level(),
        backlight.percent()
    );
}

/// Whether this is sessiond's first start since the boot, which it then
/// marks: its live folder is new at each boot.
fn first_since_boot() -> bool {
    match File::options().write(true).create_new(true).open(BOOTED) {
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => false,
        Err(err) => {
            eprintln!("sessiond: {BOOTED}: {err}");
            false
        }
    }
}

/// The panel's backlight, on a machine that has one the kernel drives.
fn backlight() -> Option<Backlight> {
    match Backlight::find() {
        Ok(Some(backlight)) => {
            let (name, kind) = (backlight.name(), backlight.kind().word());
            eprintln!("sessiond: the brightness is {name}'s, a {kind} backlight");
            Some(backlight)
        }
        Ok(None) => None,
        Err(why) => {
            eprintln!("sessiond: {why}; the brightness keys do nothing");
            None
        }
    }
}

/// The theme of `look`, with high contrast and larger text if `aids`
/// has them on.
fn theme_of(look: &Look, aids: access::Aids) -> Theme {
    let source = Source::built_in();
    let scheme = if aids[Aid::HighContrast.index()] {
        Scheme::HighContrast
    } else {
        Scheme::named(&look.scheme).unwrap_or_default()
    };
    let size = Size::WORDS.iter().find(|(word, _)| *word == look.size).map_or_default(|(_, s)| *s);
    let size =
        if aids[Aid::LargerText.index()] && size == Size::Normal { Size::Larger } else { size };
    let chosen = source.chosen(scheme, look.color.as_deref(), look.intensity);
    source.theme(chosen).sized(size)
}

/// The zoom of a screen of `size`: how many times 1080 rows it has,
/// whole, so that the panel is as large to the eye on a 4K screen as on
/// a 1080p one.
fn zoom_of(size: (u32, u32)) -> Zoom {
    Zoom::nearest((f64::from(size.1) / 1080.0).floor().max(1.0))
}

/// The clock's words at `seconds`, Unix time: `9:41` and `Friday,
/// December 11`.
fn clock(seconds: i64) -> (String, String) {
    const DAYS: [&str; 7] =
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let Ok(civil) = time::local(seconds) else { return (String::new(), String::new()) };
    let hour = match civil.hour % 12 {
        0 => 12,
        hour => hour,
    };
    let day = DAYS.get(civil.weekday as usize).copied().unwrap_or_default();
    let month = MONTHS.get(civil.month.saturating_sub(1) as usize).copied().unwrap_or_default();
    (format!("{hour}:{:02}", civil.minute), format!("{day}, {month} {}", civil.day))
}

/// What the time-up lock says of when its person may use the computer
/// again, their hours starting at `until` (Unix seconds, 0 for none
/// today), at `now`.
fn again_words(until: u64, now: i64) -> String {
    let at = |seconds: i64| {
        let civil = time::local(seconds).ok()?;
        let (hour, half) = match civil.hour {
            0 => (12, "AM"),
            hour @ 1..=11 => (hour, "AM"),
            12 => (12, "PM"),
            hour => (hour - 12, "PM"),
        };
        Some((civil, format!("{hour}:{:02} {half}", civil.minute)))
    };
    let until = i64::try_from(until).unwrap_or(0);
    match (until > now).then(|| at(until)).flatten() {
        Some((civil, time)) => match at(now) {
            Some((today, _))
                if (today.year, today.month, today.day) == (civil.year, civil.month, civil.day) =>
            {
                format!("You can use this computer again at {time}.")
            }
            _ => {
                const DAYS: [&str; 7] =
                    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
                let day = DAYS.get(civil.weekday as usize).copied().unwrap_or_default();
                format!("You can use this computer again on {day} at {time}.")
            }
        },
        None => "A manager can give you more time.".to_owned(),
    }
}

/// The word for a switch that is `on`, or not.
fn on_or_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The time now, in Unix seconds.
fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// `value` as an i32, at most i32::MAX.
fn to_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The words of authd's refusal `words` of a session opened with no
/// password, for whoever asked for it.
fn refusal_words(words: &str) -> String {
    match ScreenRefusal::decode(words) {
        ScreenRefusal::Closed(words)
        | ScreenRefusal::NotNow(words)
        | ScreenRefusal::Busy(words)
        | ScreenRefusal::Failed(words) => words,
        ScreenRefusal::Wrong { .. } => "authd refused it".to_owned(),
        ScreenRefusal::ChangePassword(_) => {
            "the account chooses a new password at the sign-in screen first".to_owned()
        }
    }
}

/// The size of the picture asked for under a prompt: the first of
/// `screens`, scaled down by a whole number until each side is at most
/// [`PICTURE_SIDE_MOST`].
fn picture_size(screens: &[(i32, (u32, u32))]) -> Option<(u32, u32)> {
    let &(_, (width, height)) = screens.first()?;
    let by = width.max(height).div_ceil(PICTURE_SIDE_MOST).max(1);
    let size = (width.div_ceil(by), height.div_ceil(by));
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The name of the account numbered `uid`, if there is one.
fn name_of(uid: u32) -> Option<String> {
    let users = accounts::users(&fs::read_to_string(PASSWD).unwrap_or_default());
    users.entries().find(|user| user.uid == uid).map(|user| user.name.clone())
}

/// Whether the account `name` is an administrator's.
fn is_administrator(name: &str) -> bool {
    let users = accounts::users(&fs::read_to_string(PASSWD).unwrap_or_default());
    let groups = accounts::groups(&fs::read_to_string(GROUP).unwrap_or_default());
    users
        .entries()
        .find(|user| user.name == name)
        .is_some_and(|user| accounts::is_admin(user, &groups))
}

/// What sessiond checks of a process, from `/processes/N/status`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Status {
    parent: u64,
    user: u64,
    login: u64,
    domain: String,
}

impl Status {
    /// Process `number`'s, if it can be read.
    fn of(number: u64) -> Option<Status> {
        fs::read_to_string(format!("/processes/{number}/status"))
            .ok()
            .map(|text| Status::parse(&text))
    }

    /// The status `text` says.
    fn parse(text: &str) -> Status {
        let mut status = Status::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(": ") else { continue };
            match key {
                "parent" => status.parent = value.parse().unwrap_or(0),
                "user" => status.user = value.parse().unwrap_or(u64::MAX),
                "login" => {
                    let number = value.split_once(' ').map_or(value, |(number, _)| number);
                    status.login = number.parse().unwrap_or(0);
                }
                "domain" => value.clone_into(&mut status.domain),
                _ => {}
            }
        }
        status
    }
}

/// Whether the process `number` runs, as far as `/processes` says.
fn runs(number: u64) -> bool {
    Status::of(number).is_some()
}

/// Why confirming the person of `session`, whose tile is `tile`, is
/// unavailable, if it is: locked, signing out, or `busy` confirming
/// already; or with no password that only the person knows, as the
/// guest's and an account whose password is empty, where anyone at the
/// screens would confirm. With no tile, as before authd's first answer,
/// that is not known, and authd's check of the password still holds.
fn unavailable(session: &Session, tile: Option<&Tile>, busy: bool) -> Option<&'static str> {
    if session.locked {
        Some("The session is locked.")
    } else if session.signing_out {
        Some("The session is signing out.")
    } else if busy {
        Some("Another app is confirming that it's you.")
    } else if tile.is_some_and(|tile| tile.guest) {
        Some("The guest has no password to confirm with.")
    } else if tile.is_some_and(|tile| tile.open) {
        Some("This account has no password to confirm with.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirming_needs_a_password_only_the_person_knows() {
        let mut sessions = Sessions::default();
        sessions.opened(40, "ana", 0);
        let session = sessions.get(40).unwrap().clone();
        let tile = |guest, open| Tile {
            name: "ana".into(),
            full_name: String::new(),
            picture: false,
            signed_in: Some(40),
            guest,
            open,
            key: false,
        };
        assert_eq!(unavailable(&session, Some(&tile(false, false)), false), None);
        assert_eq!(unavailable(&session, None, false), None);
        assert!(unavailable(&session, Some(&tile(true, false)), false).is_some());
        assert!(unavailable(&session, Some(&tile(false, true)), false).is_some());
        assert!(unavailable(&session, Some(&tile(false, false)), true).is_some());
        let locked = Session { locked: true, ..session.clone() };
        assert!(unavailable(&locked, Some(&tile(false, false)), false).is_some());
        let leaving = Session { signing_out: true, ..session };
        assert!(unavailable(&leaving, None, false).is_some());
    }

    #[test]
    fn the_picture_under_a_prompt_is_a_small_copy_of_the_first_screen() {
        assert_eq!(picture_size(&[]), None);
        assert_eq!(picture_size(&[(0, (1920, 1080)), (1920, (3840, 2160))]), Some((640, 360)));
        assert_eq!(picture_size(&[(0, (3840, 2160))]), Some((640, 360)));
        assert_eq!(picture_size(&[(0, (1366, 768))]), Some((456, 256)));
        assert_eq!(picture_size(&[(0, (640, 480))]), Some((640, 480)));
        assert_eq!(picture_size(&[(0, (0, 0))]), None);
    }

    #[test]
    fn the_clock_says_the_hour_of_twelve_and_the_day_in_words() {
        let (time, date) = clock(0);
        // The epoch, in whatever zone the host has.
        assert!(time.contains(':'), "{time}");
        assert!(date.contains(", "), "{date}");
    }

    #[test]
    fn a_status_says_the_parent_the_user_the_login_and_the_domain() {
        let text = "number: 812\nparent: 800\nuser: 1000\ndomain: people/=screen-ana\n\
                    login: 800 screen\nname: windowd\n";
        let status = Status::parse(text);
        assert_eq!(
            status,
            Status { parent: 800, user: 1000, login: 800, domain: "people/=screen-ana".into() }
        );
        assert_eq!(Status::parse("").user, 0);
    }

    #[test]
    fn a_screen_is_zoomed_by_whole_steps_of_its_rows() {
        assert!(zoom_of((1920, 1080)).is_one());
        assert!(zoom_of((1024, 768)).is_one());
        assert_eq!(zoom_of((3840, 2160)).whole(), 2);
    }

    #[test]
    fn the_aids_change_the_scheme_and_the_size() {
        let look =
            Look { scheme: "light".into(), color: None, intensity: None, size: "normal".into() };
        let plain = theme_of(&look, [false; 5]);
        let mut aids = [false; 5];
        aids[Aid::HighContrast.index()] = true;
        aids[Aid::LargerText.index()] = true;
        let aided = theme_of(&look, aids);
        assert_ne!(format!("{plain:?}"), format!("{aided:?}"));
    }
}
