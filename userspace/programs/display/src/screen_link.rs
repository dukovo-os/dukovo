// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of the link between sessiond(8) and the window server of a
//! screen session (windowd(1), ADR 1120): one line a message, ended by
//! a newline, of at most [`LINE_MAX`] bytes with it.
//!
//! authd makes the link, a connected Unix stream socket, and hands one
//! end to the session's keeper, which hands it on to each window server
//! it starts; sessiond keeps the other. When sessiond starts again, a
//! window server connects to sessiond's `screens` socket in its place
//! (sessiond(8)).
//!
//! sessiond lends the window server the front and says [`Said::Front`],
//! and asks for it back with [`Said::GiveBack`], which the window server
//! answers by returning it at once. The window server says
//! [`Says::Up`] once it serves, what the person set of locking and how
//! their desktop looks, and what the person asks of sessiond. Each end
//! passes over a line it does not know, so that either may later say
//! more than the other hears; sessiond also drops, with a line in its
//! log, a line that is out of turn for the session's state.
//!
//! [`Lines`] cuts what is read into lines, the same at both ends.

use std::fmt;

use radix_abi::input::{
    KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP,
};

/// The longest line, with its newline: a `launch` with the longest folder
/// and IDs.
pub const LINE_MAX: usize = 2048;

/// The most bytes of the folder a `launch` names.
pub const FOLDER_MAX: usize = 1024;

/// The characters of an activation token of the window server's.
const ACTIVATION_LENGTH: usize = 32;

/// The most bytes of the words of an inhibit or a `verify`, so that the
/// line fits.
pub const WORDS_MAX: usize = 200;

/// The most bytes of an app's name in a `verify`.
pub const APP_MAX: usize = 64;

/// The most bytes of a bundle's ID or of a version.
pub const ID_MAX: usize = 128;

/// The most a yes to `verify` may be kept, in milliseconds (section 4.9
/// of the design).
pub const WITHIN_MOST_MS: u32 = 300_000;

/// The widest and tallest the picture under a prompt is, in pixels: it
/// is blurred and dimmed, so a small one, scaled to the screens, looks
/// as a large one would, and the memory it takes stays small.
pub const PICTURE_SIDE_MOST: u32 = 640;

/// How a `verify` was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The person typed their password.
    Yes,
    /// The person canceled, or the prompt could not wait.
    Canceled,
    /// No prompt could be shown; the words say why.
    Unavailable,
}

impl Verdict {
    /// Every verdict.
    pub const ALL: [Verdict; 3] = [Verdict::Yes, Verdict::Canceled, Verdict::Unavailable];

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Yes => "yes",
            Verdict::Canceled => "canceled",
            Verdict::Unavailable => "unavailable",
        }
    }

    fn of(word: &str) -> Option<Verdict> {
        Verdict::ALL.into_iter().find(|verdict| verdict.word() == word)
    }
}

/// Why sessiond asks for the front back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The screen is to lock.
    Lock,
    /// Another person's session is to show.
    Switch,
    /// sessiond has a prompt to show.
    Prompt,
    /// A text console is to show.
    Console,
    /// The power menu is to show.
    Power,
}

impl Why {
    /// Every reason, in no order that matters.
    pub const ALL: [Why; 5] = [Why::Lock, Why::Switch, Why::Prompt, Why::Console, Why::Power];

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Why::Lock => "lock",
            Why::Switch => "switch",
            Why::Prompt => "prompt",
            Why::Console => "console",
            Why::Power => "power",
        }
    }

    fn of(word: &str) -> Option<Why> {
        Why::ALL.into_iter().find(|why| why.word() == word)
    }
}

/// What the account's managers allow AI clients (ADR 1110).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiRule {
    /// The person decides, as on every account with no managers.
    Allowed,
    /// A manager is asked first.
    Ask,
    /// No AI client is allowed.
    Never,
    /// Nobody could say now.
    Unknown,
}

impl AiRule {
    /// Every rule.
    pub const ALL: [AiRule; 4] = [AiRule::Allowed, AiRule::Ask, AiRule::Never, AiRule::Unknown];

    /// Its word, authd's own for the first three.
    pub fn word(self) -> &'static str {
        match self {
            AiRule::Allowed => "allowed",
            AiRule::Ask => "ask",
            AiRule::Never => "never",
            AiRule::Unknown => "unknown",
        }
    }

    /// The rule of `word`.
    pub fn of(word: &str) -> Option<AiRule> {
        AiRule::ALL.into_iter().find(|rule| rule.word() == word)
    }
}

/// A line sessiond says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The window server is lent the front.
    Front,
    /// The front is to be returned.
    GiveBack(Why),
    /// The session is locked: its toplevels are suspended and no banner
    /// shows.
    Locked,
    /// The session is unlocked.
    Unlocked,
    /// The text console was shown and left.
    ConsoleDone,
    /// The session is to sign out; a forced one may not be held
    /// (section 4.10 of the design).
    SignOut {
        /// Whether nothing may hold it.
        forced: bool,
    },
    /// An aid of the accessibility menu was on at the sign-in, by its
    /// word (`magnifier`, `high-contrast`, `larger-text`,
    /// `sticky-keys`). The screen reader is none of them: who reads is
    /// told over [`Said::Reader`]'s connection.
    Access {
        /// The aid's word.
        aid: String,
        /// Whether it is on.
        on: bool,
    },
    /// Something reads the screens to the person (ADR 1188): the
    /// window server is to run its screen reader. Its end of a connected
    /// Unix stream socket comes with this line, on which the loan's own
    /// lines go ([`crate::loan::reader`]): who reads, what the session's
    /// reader has said and shown in braille, and the keys a braille
    /// display types. It takes the place of one that came before, and
    /// hangs up when nothing reads any more.
    Reader,
    /// A prompt waits for the secure key, where `secure-key =
    /// "required"`: the window server shows its banner.
    PromptWaiting,
    /// No prompt waits: the banner goes.
    PromptNone,
    /// The answer to [`Says::Verify`] `id`, with why when it is
    /// [`Verdict::Unavailable`].
    Verified {
        /// The request's number.
        id: u32,
        /// The answer.
        verdict: Verdict,
        /// Why, for an unavailable one; empty otherwise.
        words: String,
    },
    /// A newer version of the app of this bundle is installed.
    Updated {
        /// The bundle's ID.
        app: String,
        /// Its new version.
        version: String,
    },
    /// A prompt is to show over the session's screens: the window
    /// server draws its first screen, scaled down to `width` by
    /// `height` pixels, into the memory file of sessiond's that comes
    /// with this line, `width * 4` bytes a row of XRGB8888, then says
    /// [`Says::Picture`]. Said just before `give-back prompt`; each side
    /// is at most [`PICTURE_SIDE_MOST`].
    Picture {
        /// How wide the picture is.
        width: u32,
        /// How tall.
        height: u32,
    },
    /// The lid closed or opened (ADR 1134): sessiond locks and turns
    /// the screens off itself, so this is for the window server to know.
    Lid {
        /// Whether it is closed.
        closed: bool,
    },
    /// The on-screen level is to show `kind` at `percent` (section 4.22
    /// of the design).
    Level {
        /// What changed.
        kind: LevelKind,
        /// Its level, from 0 to 100.
        percent: u8,
    },
    /// How the battery stands, in words for the window list and the
    /// screen reader (`On battery, 72%, about 3 h 10 min left`, ADR
    /// 1136); empty on a machine with no battery. At most
    /// [`WORDS_MAX`] bytes.
    Battery(String),
    /// The battery is low, at `percent`, with about `seconds` left if
    /// that is known: the window server warns the person.
    BatteryLow {
        /// Its charge.
        percent: u8,
        /// How long it lasts at the power drawn now.
        seconds: Option<u32>,
    },
    /// The battery is almost empty, at `percent`: the machine rests by
    /// itself after `seconds` unless it is plugged in, and the window
    /// server says so (ADR 1183).
    BatteryCritical {
        /// Its charge.
        percent: u8,
        /// What the machine does.
        rest: Rest,
        /// In how many seconds.
        seconds: u32,
    },
    /// What powers the machine, and whether it saves power, for the
    /// programs that ask (dukovo-power(7)): once the window server is up,
    /// and whenever it changes.
    Power {
        /// Whether it runs on its battery.
        on_battery: bool,
        /// Whether it is to use as little power as possible.
        saving: bool,
    },
    /// The machine sleeps a moment from now, for the programs that ask.
    Sleep,
    /// It woke after this many seconds, 0 for a sleep that was called off.
    Wake(u32),
    /// authd started a terminal in the session, as this process: no
    /// program of the person's chose how it runs, so what it says of
    /// their typing counts (ADR 1098).
    Terminal(u64),
    /// A program that runs in the session was started for a launcher, and its
    /// windows are that launcher's (ADR 1200): said of each there is as the
    /// answer to [`Says::Launchers`].
    Launcher {
        /// Its process, as [`Said::Started`] named it.
        process: u64,
        /// The launcher's ID (launchers(5)).
        launcher: String,
    },
    /// Each of those was said.
    LaunchersDone,
    /// The answer to [`Says::App`] of `serial`.
    Started {
        /// The request's number.
        serial: u32,
        /// The process of the app's runner, or why there is none, in
        /// words for the person of at most [`WORDS_MAX`] bytes.
        process: Result<u64, String>,
    },
    /// The answer to [`Says::AiActions`] of `serial`.
    AiActions {
        /// The request's number.
        serial: u32,
        /// The rule.
        rule: AiRule,
    },
    /// The program of [`Says::EndProgram`] was not ended. One that was is
    /// known by its connection, which closes.
    NotEnded {
        /// The process that was named.
        process: u64,
        /// Why, in words for the person of at most [`WORDS_MAX`] bytes.
        why: String,
    },
    /// The program of [`Says::GoOnProgram`] does not go on. One that does
    /// answers its window server again.
    NotGoneOn {
        /// The process that was named.
        process: u64,
        /// Why, in words for the person of at most [`WORDS_MAX`] bytes.
        why: String,
    },
    /// An app asks for an administrator's rights, and the secure screen
    /// is to say which client had it ask: [`Says::WhoAsked`] with this
    /// number answers.
    WhoAsks {
        /// sessiond's number for the question.
        serial: u32,
        /// The bundle's full ID.
        app: String,
    },
    /// The answer to [`Says::AiService`]. When it `comes`, two
    /// descriptors come with the line: the folder in which the service
    /// keeps what it knows of the person, and its connection to
    /// bundled(8), which speaks for their account.
    AiService {
        /// Whether authd gave them.
        comes: bool,
    },
    /// The answer to [`Says::Notifications`]. When it `comes`, one
    /// descriptor comes with the line: a connection to notifyd(8) that is
    /// the desktop's of this session.
    Notifications {
        /// Whether authd gave it.
        comes: bool,
    },
}

/// What the machine does by itself when its battery is almost empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    /// It shuts down.
    ShutDown,
    /// It sleeps, until the battery is empty.
    Sleep,
}

impl Rest {
    const ALL: [Rest; 2] = [Rest::ShutDown, Rest::Sleep];

    /// Its word on the link and in session.toml(5).
    pub fn word(self) -> &'static str {
        match self {
            Rest::ShutDown => "shut-down",
            Rest::Sleep => "sleep",
        }
    }

    /// The one `word` names.
    pub fn of(word: &str) -> Option<Rest> {
        Rest::ALL.into_iter().find(|rest| rest.word() == word)
    }
}

/// What the on-screen level shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelKind {
    /// The panel's brightness.
    Brightness,
    /// The sound's volume.
    Volume,
    /// The sound is muted: shown as no volume, with the muted sign.
    Muted,
    /// The charger was plugged in: the battery charges.
    Charging,
    /// The charger was pulled: the machine runs on its battery.
    OnBattery,
}

impl LevelKind {
    const ALL: [LevelKind; 5] = [
        LevelKind::Brightness,
        LevelKind::Volume,
        LevelKind::Muted,
        LevelKind::Charging,
        LevelKind::OnBattery,
    ];

    /// Its word on the link.
    pub fn word(self) -> &'static str {
        match self {
            LevelKind::Brightness => "brightness",
            LevelKind::Volume => "volume",
            LevelKind::Muted => "muted",
            LevelKind::Charging => "charging",
            LevelKind::OnBattery => "battery",
        }
    }

    fn of(word: &str) -> Option<LevelKind> {
        LevelKind::ALL.into_iter().find(|kind| kind.word() == word)
    }
}

impl Said {
    /// What `line`, which has no newline, says; nothing for a line not
    /// known.
    pub fn parse(line: &str) -> Option<Said> {
        // The battery's words are the rest of the line, spaces and all.
        if let Some(text) = line.strip_prefix("battery").filter(|rest| !rest.starts_with('-')) {
            let text = match text.strip_prefix(' ') {
                Some(text) => text,
                None if text.is_empty() => text,
                None => return None,
            };
            if text.len() > WORDS_MAX || text.contains(char::is_control) {
                return None;
            }
            return Some(Said::Battery(text.to_owned()));
        }
        let mut words = line.split(' ');
        let said = match (words.next()?, words.next(), words.next()) {
            ("front", None, _) => Said::Front,
            ("locked", None, _) => Said::Locked,
            ("unlocked", None, _) => Said::Unlocked,
            ("console-done", None, _) => Said::ConsoleDone,
            ("give-back", Some(why), None) => Said::GiveBack(Why::of(why)?),
            ("sign-out", None, _) => Said::SignOut { forced: false },
            ("sign-out", Some("forced"), None) => Said::SignOut { forced: true },
            ("reader", Some("comes"), None) => Said::Reader,
            ("access", Some(aid), Some(on)) if is_word(aid) && words.next().is_none() => {
                Said::Access { aid: aid.to_owned(), on: yes_or_no(on, "on", "off")? }
            }
            ("prompt", Some("waiting"), None) => Said::PromptWaiting,
            ("prompt", Some("none"), None) => Said::PromptNone,
            ("verified", Some(id), Some(verdict)) => {
                let rest: Vec<&str> = words.collect();
                Said::Verified {
                    id: number_of(id)?,
                    verdict: Verdict::of(verdict)?,
                    words: rest.join(" "),
                }
            }
            ("updated", Some(app), Some(version))
                if is_id(app) && is_id(version) && words.next().is_none() =>
            {
                Said::Updated { app: app.to_owned(), version: version.to_owned() }
            }
            ("picture", Some(width), Some(height)) if words.next().is_none() => {
                let side = |side: &str| {
                    number_of(side).filter(|side| (1..=PICTURE_SIDE_MOST).contains(side))
                };
                Said::Picture { width: side(width)?, height: side(height)? }
            }
            ("lid", Some(state), None) => Said::Lid { closed: yes_or_no(state, "closed", "open")? },
            ("level", Some(kind), Some(percent)) if words.next().is_none() => {
                Said::Level { kind: LevelKind::of(kind)?, percent: percent_of(percent)? }
            }
            ("battery-low", Some(percent), Some(seconds)) if words.next().is_none() => {
                let seconds = if seconds == "-" { None } else { Some(number_of(seconds)?) };
                Said::BatteryLow { percent: percent_of(percent)?, seconds }
            }
            ("battery-critical", Some(percent), Some(rest)) => {
                let seconds = number_of(words.next()?)?;
                if words.next().is_some() {
                    return None;
                }
                let (percent, rest) = (percent_of(percent)?, Rest::of(rest)?);
                Said::BatteryCritical { percent, rest, seconds }
            }
            ("power", Some(source), Some(r#use)) if words.next().is_none() => Said::Power {
                on_battery: yes_or_no(source, "battery", "mains")?,
                saving: yes_or_no(r#use, "saving", "normal")?,
            },
            ("sleep", None, _) => Said::Sleep,
            ("wake", Some(seconds), None) => Said::Wake(number_of(seconds)?),
            ("terminal", Some(process), None) => Said::Terminal(process_of(process)?),
            ("launcher", Some(process), Some(launcher))
                if is_launcher(launcher) && words.next().is_none() =>
            {
                Said::Launcher { process: process_of(process)?, launcher: launcher.to_owned() }
            }
            ("launchers-done", None, _) => Said::LaunchersDone,
            ("started", Some(serial), Some(process)) if words.next().is_none() => {
                Said::Started { serial: number_of(serial)?, process: Ok(process_of(process)?) }
            }
            ("not-started", Some(serial), Some(first)) => {
                Said::Started { serial: number_of(serial)?, process: Err(why_of(first, words)?) }
            }
            ("not-ended", Some(process), Some(first)) => {
                Said::NotEnded { process: process_of(process)?, why: why_of(first, words)? }
            }
            ("not-gone-on", Some(process), Some(first)) => {
                Said::NotGoneOn { process: process_of(process)?, why: why_of(first, words)? }
            }
            ("ai-actions", Some(serial), Some(rule)) if words.next().is_none() => {
                Said::AiActions { serial: number_of(serial)?, rule: AiRule::of(rule)? }
            }
            ("who-asks", Some(serial), Some(app)) if is_full_id(app) && words.next().is_none() => {
                Said::WhoAsks { serial: number_of(serial)?, app: app.to_owned() }
            }
            ("ai-service", Some(how), None) => {
                Said::AiService { comes: yes_or_no(how, "comes", "none")? }
            }
            ("notifications", Some(how), None) => {
                Said::Notifications { comes: yes_or_no(how, "comes", "none")? }
            }
            _ => return None,
        };
        Some(said)
    }

    /// The line, with its newline.
    pub fn line(&self) -> String {
        format!("{self}\n")
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Said::Front => f.write_str("front"),
            Said::GiveBack(why) => write!(f, "give-back {}", why.word()),
            Said::Locked => f.write_str("locked"),
            Said::Unlocked => f.write_str("unlocked"),
            Said::ConsoleDone => f.write_str("console-done"),
            Said::Reader => f.write_str("reader comes"),
            Said::SignOut { forced: false } => f.write_str("sign-out"),
            Said::SignOut { forced: true } => f.write_str("sign-out forced"),
            Said::Access { aid, on } => {
                write!(f, "access {aid} {}", if *on { "on" } else { "off" })
            }
            Said::PromptWaiting => f.write_str("prompt waiting"),
            Said::PromptNone => f.write_str("prompt none"),
            Said::Verified { id, verdict, words } if words.is_empty() => {
                write!(f, "verified {id} {}", verdict.word())
            }
            Said::Verified { id, verdict, words } => {
                write!(f, "verified {id} {} {}", verdict.word(), plain(words, WORDS_MAX, ' '))
            }
            Said::Updated { app, version } => write!(f, "updated {app} {version}"),
            Said::Picture { width, height } => write!(f, "picture {width} {height}"),
            Said::Lid { closed } => f.write_str(if *closed { "lid closed" } else { "lid open" }),
            Said::Level { kind, percent } => write!(f, "level {} {percent}", kind.word()),
            Said::Battery(text) if text.is_empty() => f.write_str("battery"),
            Said::Battery(text) => write!(f, "battery {}", plain(text, WORDS_MAX, ' ')),
            Said::BatteryLow { percent, seconds: Some(seconds) } => {
                write!(f, "battery-low {percent} {seconds}")
            }
            Said::BatteryLow { percent, seconds: None } => write!(f, "battery-low {percent} -"),
            Said::BatteryCritical { percent, rest, seconds } => {
                write!(f, "battery-critical {percent} {} {seconds}", rest.word())
            }
            Said::Power { on_battery, saving } => {
                let source = if *on_battery { "battery" } else { "mains" };
                write!(f, "power {source} {}", if *saving { "saving" } else { "normal" })
            }
            Said::Sleep => f.write_str("sleep"),
            Said::Wake(seconds) => write!(f, "wake {seconds}"),
            Said::Terminal(process) => write!(f, "terminal {process}"),
            Said::Launcher { process, launcher } => write!(f, "launcher {process} {launcher}"),
            Said::LaunchersDone => f.write_str("launchers-done"),
            Said::Started { serial, process: Ok(process) } => {
                write!(f, "started {serial} {process}")
            }
            Said::Started { serial, process: Err(why) } => {
                write!(f, "not-started {serial} {}", plain(why, WORDS_MAX, ' '))
            }
            Said::NotEnded { process, why } => {
                write!(f, "not-ended {process} {}", plain(why, WORDS_MAX, ' '))
            }
            Said::NotGoneOn { process, why } => {
                write!(f, "not-gone-on {process} {}", plain(why, WORDS_MAX, ' '))
            }
            Said::AiActions { serial, rule } => {
                write!(f, "ai-actions {serial} {}", rule.word())
            }
            Said::WhoAsks { serial, app } => write!(f, "who-asks {serial} {app}"),
            Said::AiService { comes } => {
                write!(f, "ai-service {}", if *comes { "comes" } else { "none" })
            }
            Said::Notifications { comes } => {
                write!(f, "notifications {}", if *comes { "comes" } else { "none" })
            }
        }
    }
}

/// How a person's desktop looks, as their lock screen is to look
/// (section 4.14 of the design): `look SCHEME COLOR INTENSITY SIZE`,
/// with `-` for a color or an intensity the person has not set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The theme's scheme: `dark`, `light` or `high-contrast`.
    pub scheme: String,
    /// The window color as written in windowd.json(5): one of the
    /// theme's names or `#RRGGBB`.
    pub color: Option<String>,
    /// How much of the window color the frames take, from 15 to 85.
    pub intensity: Option<u8>,
    /// The text size: `normal`, `larger` or `largest`.
    pub size: String,
}

/// A line the window server says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    /// The server serves.
    Up {
        /// Whether the session starts with the system's terminal, as it
        /// does for a person whose settings name nothing else: authd
        /// starts it then, and it is known for the system's.
        terminal: bool,
    },
    /// A window server that takes the place of one of the session's asks,
    /// before it is up, which programs of the session were started for a
    /// launcher: a [`Said::Launcher`] for each and [`Said::LaunchersDone`]
    /// answer.
    Launchers,
    /// How the person's desktop looks.
    Look(Look),
    /// What the person set of locking.
    Settings {
        /// Seconds without input before the session locks; 0 for never.
        lock_after: u32,
        /// Whether closing the lid locks it.
        lock_on_lid: bool,
    },
    /// The person asked for the screen to lock.
    Lock,
    /// The person asked to switch to another person.
    Switch,
    /// The person asked for the text console of this number.
    Console(u32),
    /// A window of the session asks the screens to stay on.
    Inhibit {
        /// The window server's number for it.
        id: u32,
        /// Why, for the log.
        words: String,
    },
    /// The inhibit of this number is gone.
    Uninhibit(u32),
    /// The session may end: nothing holds the sign-out.
    SignOutReady,
    /// Windows hold unsaved work: the sign-out sheet asks the person, who
    /// signs out all the same or cancels.
    SignOutHeld,
    /// The person canceled the sign-out on the sheet.
    SignOutCanceled,
    /// An app asks to confirm that the person is at the screens
    /// (`dukovo_session_v1.verify_person`, section 4.9 of the design),
    /// after the window server's own checks.
    Verify {
        /// The window server's number for the request.
        id: u32,
        /// The app's bundle ID, by which a yes is kept; none for a
        /// program outside a bundle, which gets no kept yes.
        bundle: Option<String>,
        /// How long a yes may be kept, in milliseconds, at most
        /// [`WITHIN_MOST_MS`].
        within_ms: u32,
        /// The app's name as the window server knows it, never one the
        /// app chose.
        app: String,
        /// The app's reason, plain text.
        words: String,
    },
    /// The picture [`Said::Picture`] asked for is drawn in its memory
    /// file, before the window server gives back the front for the
    /// prompt.
    Picture,
    /// The person pressed Ctrl+Alt+T: authd is to start a terminal in
    /// the session, in the person's own domain.
    Terminal,
    /// The person chose Open the actions log: authd is to start a terminal
    /// that shows it, of the AI clients of this name alone if one is given.
    ActionsLog(Option<String>),
    /// authd is to start an app in the session, as itself starts a
    /// terminal: [`Said::Started`] answers (ADR 1098).
    App {
        /// The window server's number for the request.
        serial: u32,
        /// The bundle's ID.
        id: String,
        /// How it opens.
        opens: Opens,
    },
    /// The person chose a launcher on the desktop: authd is to start what
    /// it starts in the session, an app or a program of the system's (ADR
    /// 1203). [`Said::Started`] answers.
    Launch {
        /// The window server's number for the request, one of those
        /// [`Says::App`] counts.
        serial: u32,
        /// Its ID (launchers(5)): `BUNDLE/LAUNCHER`, or one word for one of
        /// the system's.
        launcher: String,
        /// What of it to start, if that was chosen: the ID of a task of the
        /// launcher's, or for the system's a page, which may be followed by
        /// a slash and the ID of what is to show on it.
        task: Option<String>,
        /// The folder a program of the system's starts in, if one was
        /// chosen: an absolute path of at most [`FOLDER_MAX`] bytes.
        folder: Option<String>,
        /// How it starts.
        how: Launches,
        /// The activation token ([`is_activation`]) by which its window comes
        /// forward, whichever program opens it: only for one that starts
        /// [`Launches::InFront`].
        activation: Option<String>,
    },
    /// The person chose a command of their own on the desktop (launchers(5)):
    /// authd is to start it in the session. The command comes with the line,
    /// in a sealed memory file, as no line is long enough for one.
    /// [`Said::Started`] answers.
    Run {
        /// The window server's number for the request, one of those
        /// [`Says::App`] counts.
        serial: u32,
        /// Whether it runs in the system's terminal, which stays once it
        /// ended.
        terminal: bool,
        /// Whether it runs as the administrator, once the secure screen has
        /// a password.
        administrator: bool,
        /// The ID of the person's own launcher it is of, `own/NAME`, if it is
        /// of one.
        launcher: Option<String>,
        /// As that of [`Says::Launch`], for one that has windows of its own.
        activation: Option<String>,
    },
    /// The person would have the program that connected as this process
    /// ended, as its window does not answer: authd ends it, or
    /// [`Said::NotEnded`] says why not.
    EndProgram(u64),
    /// The person would have the paused program that connected as this
    /// process go on: authd has it, or [`Said::NotGoneOn`] says why not.
    GoOnProgram(u64),
    /// What the account's managers allow AI clients is asked:
    /// [`Said::AiActions`] with this number answers. With a client's
    /// name, what they allow that client; empty, every client.
    AiActions(u32, String),
    /// The person would have a manager allow the AI client of this name.
    AskManager(String),
    /// The answer to [`Said::WhoAsks`].
    WhoAsked {
        /// The question's number.
        serial: u32,
        /// The app's name as the window server knows it, never one the
        /// app chose.
        app: String,
        /// The client that may be behind the app's request, if one may.
        client: Option<Behind>,
    },
    /// The window server is to start the service that answers AI clients,
    /// for a client that waits for it, and asks what the service needs of
    /// the system: [`Said::AiService`] answers.
    AiService,
    /// The session's desktop asks for a connection to notifyd(8):
    /// [`Said::Notifications`] answers.
    Notifications,
    /// The person pressed a brightness key: sessiond, which owns the
    /// backlight, steps it and answers with [`Said::Level`].
    Brightness(Step),
    /// The person pressed a volume key: sessiond asks audiod(8) and
    /// answers with [`Said::Level`] (ADR 1209).
    Volume(VolumeKey),
    /// The person pressed the sleep key.
    Sleep,
    /// The person pressed the screen reader's keys: it is to go on, or
    /// off if it is on.
    Reader,
}

/// An AI client that had an app ask for an administrator's rights, as
/// actionsd(8) names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behind {
    /// What the client is called.
    pub name: String,
    /// The title of the command it called in the app.
    pub command: String,
    /// How many seconds ago.
    pub ago: u32,
}

/// How long ago `seconds` is, in the words the person reads.
#[must_use]
pub fn ago(seconds: u64) -> String {
    let (number, unit) = match seconds {
        0..60 => return "a moment ago".to_owned(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{number} {unit}{} ago", if number == 1 { "" } else { "s" })
}

/// How an app opens that is started in the session (ADR 1098).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Its first window comes to the front.
    InFront,
    /// Its first window waits behind the one in front.
    Behind,
    /// It opens no window until the person asks for one: it was started for
    /// what an AI client asked of it.
    Nothing,
}

impl Opens {
    fn word(self) -> &'static str {
        match self {
            Opens::InFront => "shown",
            Opens::Behind => "quiet",
            Opens::Nothing => "windowless",
        }
    }

    fn of(word: &str) -> Option<Opens> {
        [Opens::InFront, Opens::Behind, Opens::Nothing].into_iter().find(|how| how.word() == word)
    }
}

/// How a launcher starts that was chosen on the desktop (ADR 1203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launches {
    /// Its first window comes to the front.
    InFront,
    /// Its first window waits behind the one in front: nothing the person
    /// did led to it.
    Behind,
    /// An app's program that has no window runs in a terminal's, which
    /// comes to the front.
    InTerminal,
    /// A program of the system's runs as the administrator, once the
    /// secure screen has a password.
    Administrator,
    /// It runs for an AI client's call, and opens no window until a call
    /// needs one (ADR 1266).
    Windowless,
}

impl Launches {
    const ALL: [Launches; 5] = [
        Launches::InFront,
        Launches::Behind,
        Launches::InTerminal,
        Launches::Administrator,
        Launches::Windowless,
    ];

    fn word(self) -> &'static str {
        match self {
            Launches::InFront => "shown",
            Launches::Behind => "quiet",
            Launches::InTerminal => "terminal",
            Launches::Administrator => "administrator",
            Launches::Windowless => "windowless",
        }
    }

    fn of(word: &str) -> Option<Launches> {
        Launches::ALL.into_iter().find(|how| how.word() == word)
    }
}

/// What a volume key asks (ADR 1209).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeKey {
    /// A step louder (KEY_VOLUMEUP).
    Up,
    /// A step quieter (KEY_VOLUMEDOWN).
    Down,
    /// Muted, or heard again (KEY_MUTE).
    Mute,
}

impl VolumeKey {
    const ALL: [VolumeKey; 3] = [VolumeKey::Up, VolumeKey::Down, VolumeKey::Mute];

    /// Its word on the link.
    pub fn word(self) -> &'static str {
        match self {
            VolumeKey::Up => "up",
            VolumeKey::Down => "down",
            VolumeKey::Mute => "mute",
        }
    }

    fn of(word: &str) -> Option<VolumeKey> {
        VolumeKey::ALL.into_iter().find(|key| key.word() == word)
    }
}

/// What a brightness key asks (ADR 1135).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A step brighter (KEY_BRIGHTNESSUP).
    Up,
    /// A step darker (KEY_BRIGHTNESSDOWN).
    Down,
    /// A step brighter, and from the brightest to the darkest
    /// (KEY_BRIGHTNESS_CYCLE).
    Cycle,
    /// The darkest step, which is never black (KEY_BRIGHTNESS_ZERO).
    Least,
}

impl Step {
    const ALL: [Step; 4] = [Step::Up, Step::Down, Step::Cycle, Step::Least];

    /// Its word on the link and in a request to sessiond.
    pub fn word(self) -> &'static str {
        match self {
            Step::Up => "up",
            Step::Down => "down",
            Step::Cycle => "cycle",
            Step::Least => "least",
        }
    }

    /// The step of `word`.
    pub fn of(word: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|step| step.word() == word)
    }

    /// The step the key of Linux code `code` asks for, if it is a
    /// brightness key. KEY_DISPLAY_OFF is none: the screens' dark is
    /// idle's step, not brightness.
    pub fn of_key(code: u16) -> Option<Step> {
        match code {
            KEY_BRIGHTNESSUP => Some(Step::Up),
            KEY_BRIGHTNESSDOWN => Some(Step::Down),
            KEY_BRIGHTNESS_CYCLE => Some(Step::Cycle),
            KEY_BRIGHTNESS_ZERO => Some(Step::Least),
            _ => None,
        }
    }
}

impl Says {
    /// What `line`, which has no newline, says; nothing for a line not
    /// known.
    pub fn parse(line: &str) -> Option<Says> {
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        let said = match (head, rest) {
            ("up", "") => Says::Up { terminal: false },
            ("up", "terminal") => Says::Up { terminal: true },
            ("launchers", "") => Says::Launchers,
            ("lock", "") => Says::Lock,
            ("switch", "") => Says::Switch,
            ("console", number) => Says::Console(number_of(number)?),
            ("look", rest) => Says::Look(look_of(rest)?),
            ("settings", rest) => {
                let (after, lid) = rest.split_once(' ')?;
                let lock_after = number_of(after.strip_prefix("lock_after=")?)?;
                let lid = lid.strip_prefix("lock_on_lid=")?;
                Says::Settings { lock_after, lock_on_lid: yes_or_no(lid, "yes", "no")? }
            }
            ("inhibit", rest) => {
                let (id, words) = rest.split_once(' ').unwrap_or((rest, ""));
                if words.len() > WORDS_MAX || words.chars().any(char::is_control) {
                    return None;
                }
                Says::Inhibit { id: number_of(id)?, words: words.to_owned() }
            }
            ("uninhibit", id) => Says::Uninhibit(number_of(id)?),
            ("sign-out", "ready") => Says::SignOutReady,
            ("sign-out", "held") => Says::SignOutHeld,
            ("sign-out", "canceled") => Says::SignOutCanceled,
            ("picture", "") => Says::Picture,
            ("terminal", "") => Says::Terminal,
            ("actions-log", "") => Says::ActionsLog(None),
            ("actions-log", client) => Says::ActionsLog(Some(client_name(client)?)),
            ("sleep", "") => Says::Sleep,
            ("reader", "") => Says::Reader,
            ("ai-service", "") => Says::AiService,
            ("notifications", "") => Says::Notifications,
            ("brightness", step) => Says::Brightness(Step::of(step)?),
            ("volume", key) => Says::Volume(VolumeKey::of(key)?),
            ("verify", rest) => verify_of(rest)?,
            ("app", rest) => {
                let (serial, rest) = rest.split_once(' ')?;
                let (how, id) = rest.split_once(' ')?;
                let opens = Opens::of(how)?;
                let id = Some(id).filter(|id| is_id(id))?.to_owned();
                Says::App { serial: number_of(serial)?, id, opens }
            }
            ("launch", rest) => launch_of(rest)?,
            ("run", rest) => run_of(rest)?,
            ("end-program", process) => Says::EndProgram(process_of(process)?),
            ("go-on-program", process) => Says::GoOnProgram(process_of(process)?),
            ("ai-actions", rest) => match rest.split_once(' ') {
                Some((serial, client)) => Says::AiActions(number_of(serial)?, client_name(client)?),
                None => Says::AiActions(number_of(rest)?, String::new()),
            },
            ("ask-manager", client) => Says::AskManager(client_name(client)?),
            ("who-asked", rest) => who_asked_of(rest)?,
            _ => return None,
        };
        Some(said)
    }

    /// The line, with its newline. The words of an inhibit are cut to
    /// [`WORDS_MAX`] bytes and their control characters made spaces, so
    /// that the line parses.
    pub fn line(&self) -> String {
        format!("{self}\n")
    }
}

impl fmt::Display for Says {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
        match self {
            Says::Up { terminal: false } => f.write_str("up"),
            Says::Up { terminal: true } => f.write_str("up terminal"),
            Says::Launchers => f.write_str("launchers"),
            Says::Look(look) => {
                let intensity = look.intensity.map(|i| i.to_string());
                let (color, intensity) = (set(&look.color), set(&intensity));
                write!(f, "look {} {color} {intensity} {}", look.scheme, look.size)
            }
            Says::Settings { lock_after, lock_on_lid } => {
                let lid = if *lock_on_lid { "yes" } else { "no" };
                write!(f, "settings lock_after={lock_after} lock_on_lid={lid}")
            }
            Says::Lock => f.write_str("lock"),
            Says::Switch => f.write_str("switch"),
            Says::Console(console) => write!(f, "console {console}"),
            Says::Inhibit { id, words } => {
                write!(f, "inhibit {id} {}", plain(words, WORDS_MAX, ' '))
            }
            Says::Uninhibit(id) => write!(f, "uninhibit {id}"),
            Says::SignOutReady => f.write_str("sign-out ready"),
            Says::SignOutHeld => f.write_str("sign-out held"),
            Says::SignOutCanceled => f.write_str("sign-out canceled"),
            Says::Picture => f.write_str("picture"),
            Says::Terminal => f.write_str("terminal"),
            Says::ActionsLog(None) => f.write_str("actions-log"),
            Says::ActionsLog(Some(client)) => {
                write!(f, "actions-log {}", plain(client, WORDS_MAX, ' '))
            }
            Says::Sleep => f.write_str("sleep"),
            Says::Reader => f.write_str("reader"),
            Says::AiService => f.write_str("ai-service"),
            Says::Notifications => f.write_str("notifications"),
            Says::Brightness(step) => write!(f, "brightness {}", step.word()),
            Says::Volume(key) => write!(f, "volume {}", key.word()),
            Says::App { serial, id, opens } => write!(f, "app {serial} {} {id}", opens.word()),
            Says::Launch { serial, launcher, task, folder, how, activation } => {
                write!(f, "launch {serial} {} {launcher}", how.word())?;
                task.as_ref().map_or(Ok(()), |task| write!(f, " {task}"))?;
                // An empty folder before a token is none.
                let folder = folder.as_deref().or(activation.as_ref().map(|_| ""));
                folder.map_or(Ok(()), |folder| write!(f, "\t{folder}"))?;
                activation.as_ref().map_or(Ok(()), |activation| write!(f, "\t{activation}"))
            }
            Says::Run { serial, terminal, administrator, launcher, activation } => {
                let place = if *terminal { "terminal" } else { "window" };
                let whose = if *administrator { "administrator" } else { "person" };
                write!(f, "run {serial} {place} {whose}")?;
                launcher.as_ref().map_or(Ok(()), |launcher| write!(f, " {launcher}"))?;
                activation.as_ref().map_or(Ok(()), |activation| write!(f, "\t{activation}"))
            }
            Says::EndProgram(process) => write!(f, "end-program {process}"),
            Says::GoOnProgram(process) => write!(f, "go-on-program {process}"),
            Says::AiActions(serial, client) if client.is_empty() => {
                write!(f, "ai-actions {serial}")
            }
            Says::AiActions(serial, client) => {
                write!(f, "ai-actions {serial} {}", plain(client, WORDS_MAX, ' '))
            }
            Says::WhoAsked { serial, app, client: None } => {
                write!(f, "who-asked {serial} {}", unmarked(app, APP_MAX))
            }
            Says::WhoAsked { serial, app, client: Some(behind) } => {
                let (app, name) = (unmarked(app, APP_MAX), unmarked(&behind.name, WORDS_MAX));
                let (command, ago) = (unmarked(&behind.command, WORDS_MAX), behind.ago);
                write!(f, "who-asked {serial} {app}\t{name}\t{command}\t{ago}")
            }
            Says::AskManager(client) => {
                write!(f, "ask-manager {}", plain(client, WORDS_MAX, ' '))
            }
            Says::Verify { id, bundle, within_ms, app, words } => {
                let bundle = bundle.as_deref().unwrap_or("-");
                let within = (*within_ms).min(WITHIN_MOST_MS);
                let (app, words) = (plain(app, APP_MAX, ' '), plain(words, WORDS_MAX, ' '));
                write!(f, "verify {id} {bundle} {within} {app}\t{words}")
            }
        }
    }
}

/// `text` cut to `most` bytes, with each control character, the tab
/// among them, made `with`, so that it stays one field of one line.
fn plain(text: &str, most: usize, with: char) -> String {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().map(|c| if c.is_control() { with } else { c }).collect()
}

/// The why that ends a line, of its `first` word and the `rest`: at most
/// [`WORDS_MAX`] bytes, with no control character.
fn why_of<'a>(first: &str, rest: impl Iterator<Item = &'a str>) -> Option<String> {
    let why = rest.fold(first.to_owned(), |why, word| why + " " + word);
    (why.len() <= WORDS_MAX && !why.contains(char::is_control)).then_some(why)
}

/// A client's name: a text there is, of at most [`WORDS_MAX`] bytes, with
/// no control character.
fn client_name(text: &str) -> Option<String> {
    let fits = text.len() <= WORDS_MAX && !text.contains(char::is_control);
    (fits && !text.trim().is_empty()).then(|| text.to_owned())
}

/// Whether `letter` turns the direction text is read in, by which a name
/// could make the words around it read as others: the marks and the
/// embedding, override and isolate controls of Unicode's bidirectional
/// algorithm.
fn turns(letter: char) -> bool {
    matches!(
        letter,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// `text` as [`Says::WhoAsked`] carries it: cut to `most` bytes, with
/// control characters made spaces and the marks of direction left out.
fn unmarked(text: &str, most: usize) -> String {
    let text: String = text.chars().filter(|&letter| !turns(letter)).collect();
    plain(&text, most, ' ')
}

/// The `who-asked` of `SERIAL APP`, or of
/// `SERIAL APP<TAB>NAME<TAB>COMMAND<TAB>AGO`. Each text is checked here,
/// as the secure screen lays it out and trusts no window server with
/// that.
fn who_asked_of(rest: &str) -> Option<Says> {
    let (serial, texts) = rest.split_once(' ')?;
    let text = |text: &str, most: usize| {
        let fits = text.len() <= most && !text.contains(|c: char| c.is_control() || turns(c));
        (fits && !text.trim().is_empty()).then(|| text.to_owned())
    };
    let mut fields = texts.split('\t');
    let app = text(fields.next()?, APP_MAX)?;
    let client = match fields.next() {
        None => None,
        Some(name) => {
            let name = text(name, WORDS_MAX)?;
            let command = text(fields.next()?, WORDS_MAX)?;
            Some(Behind { name, command, ago: number_of(fields.next()?)? })
        }
    };
    if fields.next().is_some() {
        return None;
    }
    Some(Says::WhoAsked { serial: number_of(serial)?, app, client })
}

/// Whether a program can be asked to start in `folder`: an absolute path of
/// at most [`FOLDER_MAX`] bytes with no control character.
pub fn is_folder(folder: &str) -> bool {
    folder.starts_with('/') && folder.len() <= FOLDER_MAX && !folder.contains(char::is_control)
}

/// Whether `text` is an activation token (`xdg-activation-v1`) as the window
/// server makes them. A started program finds it in its environment, where
/// nothing else is to come in its place.
pub fn is_activation(text: &str) -> bool {
    text.len() == ACTIVATION_LENGTH && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// The `launch` of `SERIAL HOW LAUNCHER[ TASK][<TAB>[FOLDER][<TAB>ACTIVATION]]`.
fn launch_of(rest: &str) -> Option<Says> {
    let mut texts = rest.splitn(3, '\t');
    let (rest, folder, activation) = (texts.next()?, texts.next(), texts.next());
    let folder = folder.filter(|folder| !folder.is_empty() || activation.is_none());
    let mut words = rest.split(' ');
    let (serial, how, launcher) = (words.next()?, words.next()?, words.next()?);
    let task = words.next();
    if !is_launcher(launcher) || !task.is_none_or(is_task) || words.next().is_some() {
        return None;
    }
    if !folder.is_none_or(is_folder) {
        return None;
    }
    let how = Launches::of(how)?;
    if activation.is_some_and(|text| how != Launches::InFront || !is_activation(text)) {
        return None;
    }
    Some(Says::Launch {
        serial: number_of(serial)?,
        launcher: launcher.to_owned(),
        task: task.map(str::to_owned),
        folder: folder.map(str::to_owned),
        how,
        activation: activation.map(str::to_owned),
    })
}

/// The `run` of `SERIAL window|terminal person|administrator[
/// own/NAME][<TAB>ACTIVATION]`.
fn run_of(rest: &str) -> Option<Says> {
    let (rest, activation) = match rest.split_once('\t') {
        Some((rest, activation)) => (rest, Some(activation)),
        None => (rest, None),
    };
    let mut words = rest.split(' ');
    let (serial, place, whose) = (words.next()?, words.next()?, words.next()?);
    let one_of =
        |word: &str, not: &str, is: &str| (word == not || word == is).then_some(word == is);
    let launcher = words.next();
    let own = |launcher: &str| launcher.strip_prefix("own/").is_some_and(is_id);
    if !launcher.is_none_or(own) || words.next().is_some() {
        return None;
    }
    let terminal = one_of(place, "window", "terminal")?;
    let administrator = one_of(whose, "person", "administrator")?;
    if activation.is_some_and(|text| terminal || administrator || !is_activation(text)) {
        return None;
    }
    Some(Says::Run {
        serial: number_of(serial)?,
        terminal,
        administrator,
        launcher: launcher.map(str::to_owned),
        activation: activation.map(str::to_owned),
    })
}

/// A launcher's ID: `BUNDLE/LAUNCHER`, `own/NAME`, or one word for one of the
/// system's.
fn is_launcher(text: &str) -> bool {
    match text.split_once('/') {
        Some((of, launcher)) => is_full_id(of) && is_id(launcher),
        None => is_id(text),
    }
}

/// What of a launcher is started: the ID of a task or of a page, or a page
/// with a slash and the ID of what is to show on it.
fn is_task(text: &str) -> bool {
    match text.split_once('/') {
        Some((page, its)) => is_id(page) && is_id(its),
        None => is_id(text),
    }
}

/// A bundle's full ID: an ID, perhaps with `@` and a version line.
fn is_full_id(text: &str) -> bool {
    match text.split_once('@') {
        Some((id, line)) => is_id(id) && is_id(line),
        None => is_id(text),
    }
}

/// A bundle's ID or a version: letters, digits, `.`, `-`, `_` and `+`,
/// at most [`ID_MAX`] bytes.
pub fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= ID_MAX
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

/// The `verify` of `ID BUNDLE|- WITHIN_MS APP<TAB>WORDS`.
fn verify_of(rest: &str) -> Option<Says> {
    let mut words = rest.splitn(4, ' ');
    let (id, bundle, within, texts) = (words.next()?, words.next()?, words.next()?, words.next()?);
    let (app, words) = texts.split_once('\t')?;
    let bundle = match bundle {
        "-" => None,
        id if is_id(id) => Some(id.to_owned()),
        _ => return None,
    };
    let fits = |text: &str, most: usize| text.len() <= most && !text.contains(char::is_control);
    if app.trim().is_empty() || !fits(app, APP_MAX) || !fits(words, WORDS_MAX) {
        return None;
    }
    let within_ms = number_of(within)?;
    if within_ms > WITHIN_MOST_MS {
        return None;
    }
    let (app, words) = (app.to_owned(), words.to_owned());
    Some(Says::Verify { id: number_of(id)?, bundle, within_ms, app, words })
}

/// A word of a line: lowercase letters, digits and `-`, as the
/// schemes', sizes' and aids' are.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A number of decimal digits alone.
fn number_of(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The number of a process, of decimal digits alone; 0 is none's.
fn process_of(text: &str) -> Option<u64> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|process| *process != 0)
}

/// A percent: a number from 0 to 100.
fn percent_of(text: &str) -> Option<u8> {
    number_of(text).filter(|percent| *percent <= 100).and_then(|percent| u8::try_from(percent).ok())
}

fn yes_or_no(word: &str, yes: &str, no: &str) -> Option<bool> {
    (word == yes).then_some(true).or((word == no).then_some(false))
}

/// The look of `SCHEME COLOR INTENSITY SIZE`.
fn look_of(rest: &str) -> Option<Look> {
    let mut words = rest.split(' ');
    let (scheme, color, intensity, size) =
        (words.next()?, words.next()?, words.next()?, words.next()?);
    if words.next().is_some() || !is_word(scheme) || !is_word(size) {
        return None;
    }
    let color = match color {
        "-" => None,
        named if is_word(named) => Some(named.to_owned()),
        written => {
            let digits = written.strip_prefix('#')?;
            if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some(written.to_owned())
        }
    };
    let intensity = match intensity {
        "-" => None,
        number => Some(u8::try_from(number_of(number)?).ok()?),
    };
    Some(Look { scheme: scheme.to_owned(), color, intensity, size: size.to_owned() })
}

/// Bytes read from the link, cut into lines.
#[derive(Debug, Default)]
pub struct Lines {
    /// The start of a line whose end has not come.
    part: Vec<u8>,
    /// Whether the line that is coming is too long, and is dropped to
    /// its end.
    dropping: bool,
}

impl Lines {
    /// Takes `bytes` and returns the whole lines in them, without their
    /// newlines. A line longer than [`LINE_MAX`] with its newline, or
    /// that is not text, is not among them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut whole = Vec::new();
        for piece in bytes.split_inclusive(|&byte| byte == b'\n') {
            let ends = piece.last() == Some(&b'\n');
            if !self.dropping {
                self.part.extend_from_slice(piece);
                if self.part.len() > LINE_MAX {
                    self.dropping = true;
                }
            }
            if !ends {
                if self.dropping {
                    self.part.clear();
                }
                continue;
            }
            let line = std::mem::take(&mut self.part);
            if !std::mem::take(&mut self.dropping)
                && let Ok(text) = str::from_utf8(&line[..line.len() - 1])
            {
                whole.push(text.to_owned());
            }
        }
        whole
    }

    /// Forgets the line that came in part.
    pub fn clear(&mut self) {
        self.part.clear();
        self.dropping = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            scheme: "light".into(),
            color: Some("duke".into()),
            intensity: Some(60),
            size: "larger".into(),
        }
    }

    /// A token as the window server makes them.
    const TOKEN: &str = "0aZ9bY8cX7dW6eV5fU4gT3hS2iR1jQ0k";

    #[test]
    fn what_sessiond_says_reads_back_as_it_was_said() {
        let mut said = vec![
            Said::Front,
            Said::Locked,
            Said::Unlocked,
            Said::ConsoleDone,
            Said::SignOut { forced: false },
            Said::SignOut { forced: true },
            Said::Reader,
            Said::Access { aid: "magnifier".into(), on: true },
            Said::Access { aid: "sticky-keys".into(), on: false },
            Said::PromptWaiting,
            Said::PromptNone,
            Said::Verified { id: 3, verdict: Verdict::Yes, words: String::new() },
            Said::Verified {
                id: 4,
                verdict: Verdict::Unavailable,
                words: "The session is locked.".into(),
            },
            Said::Updated { app: "org.dukovo.notes".into(), version: "1.2.0_3".into() },
            Said::Picture { width: 640, height: 360 },
            Said::Picture { width: 1, height: 1 },
            Said::Lid { closed: true },
            Said::Lid { closed: false },
            Said::Battery("On battery, 72%, about 3 h 10 min left".into()),
            Said::Battery(String::new()),
            Said::BatteryLow { percent: 10, seconds: Some(1500) },
            Said::BatteryLow { percent: 5, seconds: None },
            Said::BatteryCritical { percent: 3, rest: Rest::ShutDown, seconds: 60 },
            Said::BatteryCritical { percent: 0, rest: Rest::Sleep, seconds: 60 },
            Said::Power { on_battery: true, saving: true },
            Said::Power { on_battery: false, saving: false },
            Said::Sleep,
            Said::Wake(3600),
            Said::Terminal(5_000_000_123),
            Said::Launcher { process: 5_000_000_123, launcher: "settings".into() },
            Said::Launcher { process: 813, launcher: "org.dukovo.notes@2/main".into() },
            Said::LaunchersDone,
            Said::Started { serial: 4, process: Ok(812) },
            Said::Started { serial: 5, process: Err("the app  is not installed".into()) },
            Said::Started { serial: 6, process: Err(String::new()) },
            Said::NotEnded { process: 803, why: "it is not  running".into() },
            Said::NotGoneOn { process: 803, why: "it is not running".into() },
            Said::AiActions { serial: 7, rule: AiRule::Allowed },
            Said::AiActions { serial: 8, rule: AiRule::Unknown },
            Said::WhoAsks { serial: 9, app: "org.dukovo.disks".into() },
            Said::WhoAsks { serial: 10, app: "org.dukovo.python@3.13".into() },
            Said::AiService { comes: true },
            Said::AiService { comes: false },
            Said::Notifications { comes: true },
            Said::Notifications { comes: false },
        ];
        said.extend(Why::ALL.map(Said::GiveBack));
        said.extend(LevelKind::ALL.map(|kind| Said::Level { kind, percent: 60 }));
        said.push(Said::Level { kind: LevelKind::Brightness, percent: 100 });
        for one in said {
            let line = one.line();
            assert!(line.len() <= LINE_MAX);
            assert_eq!(Said::parse(line.trim_end_matches('\n')), Some(one), "{line:?}");
        }
        assert_eq!(Said::GiveBack(Why::Console).line(), "give-back console\n");
        assert_eq!(Said::SignOut { forced: true }.line(), "sign-out forced\n");
        assert_eq!(
            Said::Level { kind: LevelKind::OnBattery, percent: 72 }.line(),
            "level battery 72\n"
        );
        assert_eq!(Said::Battery(String::new()).line(), "battery\n");
        // A control character in the battery's words never splits the line.
        let said = Said::Battery("72%\nfront".into()).line();
        assert_eq!(said, "battery 72% front\n");
        // Nor in why an app did not start, however long.
        let why = format!("no\nterminal 7 {}", "x".repeat(LINE_MAX));
        let said = Said::Started { serial: u32::MAX, process: Err(why) }.line();
        assert!(said.len() <= LINE_MAX && said.starts_with("not-started 4294967295 no terminal 7"));
    }

    #[test]
    fn lines_sessiond_does_not_say_are_passed_over() {
        for unknown in [
            "",
            "lid",
            "lid shut",
            "brightness 40",
            "level brightness 101",
            "level loudness 40",
            "level brightness",
            "level brightness 40 more",
            "battery-low 10",
            "battery-low 101 -",
            "battery-low 10 soon",
            "battery-critical 3 shut-down",
            "battery-critical 3 hibernate 60",
            "battery-critical 3 sleep 60 more",
            "power battery",
            "power wind normal",
            "sleep now",
            "wake",
            "wake soon",
            "batteryx",
            "give-back",
            "give-back soon",
            "give-back lock now",
            "front now",
            "Front",
            " front",
            "sign-out now",
            "reader",
            "reader none",
            "reader comes now",
            "access magnifier",
            "access magnifier yes",
            "access Magnifier on",
            "access magnifier on now",
            "prompt",
            "prompt maybe",
            "verified 3",
            "verified x yes",
            "verified 3 perhaps",
            "updated org.dukovo.notes",
            "updated org/dukovo 1.0",
            "updated a 1.0 more",
            "picture",
            "picture 640",
            "picture 0 360",
            "picture 641 360",
            "picture 640 360 more",
            "picture -1 360",
            "terminal",
            "terminal 0",
            "terminal +7",
            "terminal 7 8",
            "launcher 7",
            "launcher 0 settings",
            "launcher settings 7",
            "launcher 7 org.dukovo.notes/",
            "launcher 7 org.dukovo.notes/main/more",
            "launcher 7 settings more",
            "launchers-done 3",
            "started 4",
            "started 4 0",
            "started 4 7 more",
            "started x 7",
            "not-started 4",
            "not-ended 4",
            "not-ended 0 it is not running",
            "not-ended x it is not running",
            "ai-actions 4",
            "ai-actions 4 sometimes",
            "ai-actions 4 ask me",
            "who-asks 4",
            "who-asks x org.dukovo.disks",
            "who-asks 4 org/disks",
            "who-asks 4 org.dukovo.python@",
            "who-asks 4 org.dukovo.disks more",
        ] {
            assert_eq!(Said::parse(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn what_the_window_server_says_reads_back_as_it_was_said() {
        let says = [
            Says::Up { terminal: false },
            Says::Up { terminal: true },
            Says::App { serial: 3, id: "org.dukovo.notes".into(), opens: Opens::Behind },
            Says::App { serial: 4, id: "org.dukovo.notes".into(), opens: Opens::InFront },
            Says::App { serial: 5, id: "org.dukovo.notes".into(), opens: Opens::Nothing },
            Says::Launch {
                serial: 6,
                launcher: "org.dukovo.notes@2/main".into(),
                task: Some("today".into()),
                folder: None,
                how: Launches::Behind,
                activation: None,
            },
            Says::Launch {
                serial: 7,
                launcher: "org.dukovo.notes/list".into(),
                task: None,
                folder: None,
                how: Launches::InTerminal,
                activation: None,
            },
            Says::Launch {
                serial: 8,
                launcher: "terminal".into(),
                task: None,
                folder: None,
                how: Launches::Administrator,
                activation: None,
            },
            Says::Launch {
                serial: 9,
                launcher: "terminal".into(),
                task: None,
                folder: Some("/volumes/My  stick (2)".into()),
                how: Launches::InFront,
                activation: Some(TOKEN.into()),
            },
            Says::Launch {
                serial: u32::MAX,
                launcher: format!("{0}/{0}", "a".repeat(ID_MAX)),
                task: Some("b".repeat(ID_MAX)),
                folder: Some("/f".repeat(FOLDER_MAX / 2)),
                how: Launches::Administrator,
                activation: None,
            },
            Says::Launch {
                serial: 8,
                launcher: "settings".into(),
                task: Some("added-by-you/backup-photos".into()),
                folder: None,
                how: Launches::InFront,
                activation: Some(TOKEN.into()),
            },
            Says::Launch {
                serial: 9,
                launcher: "atlas".into(),
                task: None,
                folder: None,
                how: Launches::Windowless,
                activation: None,
            },
            Says::Run {
                serial: 9,
                terminal: false,
                administrator: false,
                launcher: None,
                activation: Some(TOKEN.into()),
            },
            Says::Run {
                serial: 10,
                terminal: true,
                administrator: true,
                launcher: Some("own/backup-photos".into()),
                activation: None,
            },
            Says::Launchers,
            Says::AiActions(5, String::new()),
            Says::AiActions(6, "Terminal's client".into()),
            Says::AskManager("Desk Helper".into()),
            Says::WhoAsked { serial: 7, app: "Disk Manager".into(), client: None },
            Says::WhoAsked {
                serial: 8,
                app: "Disk Manager".into(),
                client: Some(Behind {
                    name: "Terminal's client".into(),
                    command: "Repair Disk".into(),
                    ago: 7200,
                }),
            },
            Says::AiService,
            Says::Notifications,
            Says::Look(look()),
            Says::Look(Look { color: None, intensity: None, ..look() }),
            Says::Look(Look { color: Some("#1a2B3c".into()), ..look() }),
            Says::Settings { lock_after: 300, lock_on_lid: true },
            Says::Settings { lock_after: 0, lock_on_lid: false },
            Says::Lock,
            Says::Switch,
            Says::Console(3),
            Says::Inhibit { id: 7, words: "Playing a video".into() },
            Says::Inhibit { id: 8, words: String::new() },
            Says::Uninhibit(7),
            Says::SignOutReady,
            Says::SignOutHeld,
            Says::SignOutCanceled,
            Says::Picture,
            Says::Terminal,
            Says::EndProgram(803),
            Says::GoOnProgram(803),
            Says::ActionsLog(None),
            Says::ActionsLog(Some("Terminal's client".into())),
            Says::Sleep,
            Says::Volume(VolumeKey::Up),
            Says::Volume(VolumeKey::Down),
            Says::Volume(VolumeKey::Mute),
            Says::Reader,
            Says::Brightness(Step::Up),
            Says::Brightness(Step::Down),
            Says::Brightness(Step::Cycle),
            Says::Brightness(Step::Least),
            Says::Verify {
                id: 9,
                bundle: Some("org.dukovo.settings".into()),
                within_ms: 300_000,
                app: "Settings".into(),
                words: "Change who may sign in".into(),
            },
            Says::Verify {
                id: 10,
                bundle: None,
                within_ms: 0,
                app: "window test".into(),
                words: String::new(),
            },
        ];
        for one in says {
            let line = one.line();
            assert!(line.len() <= LINE_MAX);
            assert_eq!(Says::parse(line.trim_end_matches('\n')), Some(one), "{line:?}");
        }
        assert_eq!(
            Says::Settings { lock_after: 60, lock_on_lid: false }.line(),
            "settings lock_after=60 lock_on_lid=no\n"
        );
        assert_eq!(Says::Look(look()).line(), "look light duke 60 larger\n");
    }

    #[test]
    fn a_page_is_launched_with_one_word_of_its_own_after_it_and_no_more() {
        for task in ["a/b/c", "/a", "a/", "/", "a//b", "a/b more", "a/b\tc"] {
            let line = format!("launch 8 shown settings {task}");
            assert_eq!(Says::parse(&line), None, "{task:?}");
        }
        // The longest there may be is one line still.
        let id = "i".repeat(ID_MAX);
        let longest = Says::Launch {
            serial: u32::MAX,
            launcher: "settings".into(),
            task: Some(format!("{id}/{id}")),
            folder: Some("/f".repeat(FOLDER_MAX / 2)),
            how: Launches::InFront,
            activation: Some(TOKEN.into()),
        };
        assert!(longest.line().len() <= LINE_MAX);
        let launcher = format!("{id}@{id}/{id}");
        assert!(Said::Launcher { process: u64::MAX, launcher }.line().len() <= LINE_MAX);
    }

    #[test]
    fn only_a_token_of_the_window_server_s_goes_with_what_opens_in_front() {
        let token = TOKEN;
        for line in [
            format!("launch 8 shown settings sound\t\t{token}"),
            format!("launch 8 shown terminal\t/volumes\t{token}"),
            format!("run 8 window person own/backup\t{token}"),
        ] {
            assert_eq!(Says::parse(&line).map(|says| says.line()), Some(format!("{line}\n")));
        }
        let another = |c: char| format!("{}{c}", &token[1..]);
        let wrong = ["", &token[1..], &format!("{token}a"), &another('='), &another('é')];
        for wrong in wrong.into_iter().chain([&*another('\t'), "PATH=/volumes/stick/commands"]) {
            assert_eq!(Says::parse(&format!("launch 8 shown settings\t\t{wrong}")), None);
            assert_eq!(Says::parse(&format!("run 8 window person\t{wrong}")), None, "{wrong:?}");
        }
        // Nobody waits for the window of the others, or it is a terminal's.
        for how in ["quiet", "windowless", "terminal", "administrator"] {
            assert_eq!(Says::parse(&format!("launch 8 {how} settings\t\t{token}")), None);
        }
        for how in ["terminal person", "terminal administrator", "window administrator"] {
            assert_eq!(Says::parse(&format!("run 8 {how}\t{token}")), None);
        }
    }

    #[test]
    fn a_run_of_no_known_words_is_none() {
        let wrong = ["", "1", "1 window", "x window person", "1 full person", "1 window root"];
        // The launcher of one is the person's own, and never another's.
        let more = ["1 window person ls", "1 window person own/", "1 window person own/a b"];
        for rest in wrong.into_iter().chain(more).chain(["1 window person org.dukovo.notes/a"]) {
            assert_eq!(Says::parse(&format!("run {rest}")), None, "{rest:?}");
        }
    }

    #[test]
    fn the_words_of_an_inhibit_are_made_to_fit_one_line() {
        let long = Says::Inhibit { id: 1, words: format!("{}\n{}", "é".repeat(150), "x") };
        let line = long.line();
        assert!(line.len() <= LINE_MAX);
        assert_eq!(line.matches('\n').count(), 1);
        let Some(Says::Inhibit { words, .. }) = Says::parse(line.trim_end_matches('\n')) else {
            panic!("{line:?}");
        };
        assert_eq!(words.len(), WORDS_MAX);
    }

    #[test]
    fn the_texts_of_a_verify_are_made_to_fit_and_cannot_add_a_field() {
        let says = Says::Verify {
            id: 1,
            bundle: None,
            within_ms: 900_000,
            app: format!("Notes\t{}", "n".repeat(100)),
            words: format!("{}\nverify 2", "é".repeat(150)),
        };
        let line = says.line();
        assert!(line.len() <= LINE_MAX);
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(line.matches('\t').count(), 1);
        let Some(Says::Verify { within_ms, app, words, .. }) =
            Says::parse(line.trim_end_matches('\n'))
        else {
            panic!("{line:?}");
        };
        assert_eq!((within_ms, app.len(), words.len()), (WITHIN_MOST_MS, APP_MAX, WORDS_MAX));
    }

    #[test]
    fn lines_the_window_server_does_not_say_are_passed_over() {
        for unknown in [
            "end-program",
            "end-program 0",
            "end-program -4",
            "end-program 4 5",
            "brightness",
            "brightness 60",
            "brightness up now",
            "volume",
            "volume 40%",
            "",
            "up now",
            "launchers now",
            "console",
            "console -1",
            "console 99999999999",
            "settings lock_after=x lock_on_lid=yes",
            "settings lock_after=5 lock_on_lid=maybe",
            "settings lock_on_lid=yes lock_after=5",
            "look dark",
            "look dark - - normal extra",
            "look Dark - - normal",
            "look dark #12345 - normal",
            "look dark - 300 normal",
            "inhibit x why",
            "uninhibit",
            "sign-out",
            "sign-out maybe",
            "verify 1 app words 5",
            "verify 1 - 5000 Notes",
            "verify 1 - 5000 \twhy",
            "verify 1 - 300001 Notes\twhy",
            "verify 1 org/x 5000 Notes\twhy",
            "verify x - 5000 Notes\twhy",
            "picture now",
            "up terminal now",
            "app 3 quiet",
            "app 3 loud org.dukovo.notes",
            "app 3 quiet org/dukovo",
            "app 3 quiet org.dukovo.notes more",
            "app x quiet org.dukovo.notes",
            "ai-actions",
            "ai-actions x",
            "ai-actions 4 ",
            "ai-actions 4  ",
            "ask-manager",
            "ask-manager  ",
            "who-asked 4",
            "who-asked x Disks",
            "who-asked 4 ",
            "who-asked 4 Disks\t",
            "who-asked 4 Disks\tclaw",
            "who-asked 4 Disks\tclaw\tRepair",
            "who-asked 4 Disks\tclaw\tRepair\tsoon",
            "who-asked 4 Disks\tclaw\tRepair\t5\tmore",
            "who-asked 4 Disks\t \tRepair\t5",
            "who-asked 4 Disks\tclaw\x1b\tRepair\t5",
            "who-asked 4 Disks\tcl\u{202e}aw\tRepair\t5",
            "who-asked 4 Disks\tclaw\tRe\u{2067}pair\t5",
            "who-asked 4 Di\u{200f}sks",
        ] {
            assert_eq!(Says::parse(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn a_name_cannot_turn_or_split_the_line_it_is_said_in() {
        let behind = Behind { name: "cl\u{202e}aw\tx".into(), command: "x".repeat(500), ago: 5 };
        let says =
            Says::WhoAsked { serial: 1, app: "Di\u{200e}sks\n".into(), client: Some(behind) };
        let line = says.line();
        let Some(Says::WhoAsked { app, client: Some(behind), .. }) =
            Says::parse(line.trim_end_matches('\n'))
        else {
            panic!("{line:?}");
        };
        assert_eq!((app.as_str(), behind.name.as_str()), ("Disks ", "claw x"));
        assert_eq!(behind.command.len(), WORDS_MAX);
        // The longest there may be is one line still.
        let behind = Behind { name: "n".repeat(500), command: "c".repeat(500), ago: u32::MAX };
        let (app, client) = ("a".repeat(500), Some(behind));
        let line = Says::WhoAsked { serial: u32::MAX, app, client }.line();
        assert!(line.len() <= LINE_MAX);
        assert!(Says::parse(line.trim_end_matches('\n')).is_some(), "{line:?}");
    }

    #[test]
    fn how_long_ago_is_said_in_the_largest_unit_that_is_whole() {
        for (seconds, words) in [
            (0, "a moment ago"),
            (59, "a moment ago"),
            (60, "1 minute ago"),
            (3599, "59 minutes ago"),
            (7200, "2 hours ago"),
            (86_400, "1 day ago"),
            (200_000, "2 days ago"),
        ] {
            assert_eq!(ago(seconds), words, "{seconds}");
        }
    }

    #[test]
    fn lines_are_cut_where_they_end_however_the_bytes_come() {
        let mut lines = Lines::default();
        assert_eq!(lines.push(b"fro"), Vec::<String>::new());
        assert_eq!(lines.push(b"nt\nlocked\nunl"), ["front", "locked"]);
        assert_eq!(lines.push(b"ocked\n\n"), ["unlocked", ""]);
        // A line that is not text is dropped, and the next is heard.
        assert_eq!(lines.push(b"\xff\xfe\nfront\n"), ["front"]);
        lines.push(b"half a li");
        lines.clear();
        assert_eq!(lines.push(b"ne\n"), ["ne"]);
    }

    #[test]
    fn a_line_that_is_too_long_is_dropped_whole_and_the_next_is_heard() {
        let mut lines = Lines::default();
        let long = "x".repeat(LINE_MAX);
        // LINE_MAX bytes with the newline are the most.
        let longest = format!("{}\n", "y".repeat(LINE_MAX - 1));
        assert_eq!(lines.push(longest.as_bytes()).len(), 1);
        assert_eq!(lines.push(format!("{long}\nfront\n").as_bytes()), ["front"]);
        // One that comes in pieces, with no end for a long while.
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert_eq!(lines.push(&[b'z'; 2 * LINE_MAX]), Vec::<String>::new());
        assert!(lines.part.is_empty());
        assert_eq!(lines.push(b"zz\nlocked\n"), ["locked"]);
    }

    #[test]
    fn the_brightness_keys_are_steps_and_display_off_is_none() {
        use radix_abi::input::{KEY_A, KEY_DISPLAY_OFF};
        assert_eq!(Step::of_key(KEY_BRIGHTNESSUP), Some(Step::Up));
        assert_eq!(Step::of_key(KEY_BRIGHTNESSDOWN), Some(Step::Down));
        assert_eq!(Step::of_key(KEY_BRIGHTNESS_CYCLE), Some(Step::Cycle));
        assert_eq!(Step::of_key(KEY_BRIGHTNESS_ZERO), Some(Step::Least));
        assert_eq!(Step::of_key(KEY_DISPLAY_OFF), None);
        assert_eq!(Step::of_key(KEY_A), None);
    }
}
