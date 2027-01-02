// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Power and lock: the person's own lock, and under the shields what the
//! computer does when nobody uses it, which session.toml(5) holds and
//! `session settings` (session(1)) says and sets, as an administrator.
//!
//! A machine without a battery has no battery's controls, and one without a
//! lid none of the lid's. A change that does not take puts the control back
//! to what the file says, and why is announced and scrolled into sight.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command as Process;

use accounts::request::Answer;
use dukui::Attributes;
use dukui::command::uses;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::subscription::every;
use serde_json::{Value, json};
use supplies::mode::{Mode, Now};
use sysapi::deadline::Deadline;

use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::computer::{self, Computer, Outcome, has_battery};
use crate::key::Key::{self, Windows};
use crate::look::{Face, press, title};
use crate::rows::{Row, own};
use crate::start::Starter;
use crate::store::{Changes, Store, StoreCommand};
use crate::whole::{Changing, after};

const LOCK_AFTER: Key = Windows("session.lock_after");
const LOCK_ON_LID: Key = Windows("session.lock_on_lid");

/// The column of the labels, each of the two boxes beside it, and a box that
/// stands there alone.
const LABELS: f64 = 190.0;
const BOX: f64 = 190.0;
const WIDE: f64 = 240.0;
const BETWEEN: f64 = 12.0;

/// The element that says why the last change was not made.
const REFUSED: &str = "power-refused";

/// How often the power mode is asked for again while the page shows.
const OFTEN: std::time::Duration = std::time::Duration::from_secs(3);

/// The times that are offered, in seconds; 0 is never.
const LOCK_TIMES: [u64; 8] = [60, 120, 300, 600, 900, 1800, 3600, 0];
const SCREEN_TIMES: [u64; 8] = [60, 120, 300, 600, 900, 1800, 3600, 0];
const SLEEP_TIMES: [u64; 6] = [300, 900, 1800, 3600, 7200, 0];

pub(super) const PAGE: Page = Page {
    id: "power",
    group: Group::System,
    title: || t!("power"),
    words: || t!("power-words"),
    rows,
    ..Page::PLAIN
};

/// Where the power mode is asked for and set: sessiond(8)'s socket, one
/// line each way.
const SESSIOND_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The most bytes of sessiond's line that are read, and characters of its
/// reason that show.
const ANSWER_MOST: u64 = 4096;
const REASON_MOST: usize = 200;

/// The line that sessiond answers to `line`.
fn say(socket: &Path, line: &str) -> std::io::Result<String> {
    let stream = UnixStream::connect(socket)?;
    let mut asked = Deadline::new(&stream, SESSIOND_WAIT)?;
    asked.write_all(format!("{line}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(asked.take(ANSWER_MOST)).read_line(&mut answer)?;
    if answer.is_empty() {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(answer)
}

/// Asks sessiond for the power mode with `power-mode`, or to change it with
/// `power-mode NAME`. None where the computer has no modes.
///
/// # Errors
///
/// Why a mode was not set.
pub(super) fn mode_of(socket: &Path, line: &str) -> Result<Option<Now>, Text> {
    let sets = line != "power-mode";
    let said = match say(socket, line) {
        Ok(said) => said,
        Err(why) if sets => return Err(t!("computer-silent", why = why.to_string())),
        Err(_) => return Ok(None),
    };
    let json = said.strip_prefix("ok ").unwrap_or(&said).trim();
    if let Ok(now) = serde_json::from_str::<Now>(json) {
        return Ok(Some(now));
    }
    match Answer::decode(&said) {
        // Done, which says nothing of the mode.
        Answer::Done(_) if sets => mode_of(socket, "power-mode"),
        Answer::Refused(why) if sets => {
            let why: String = why.chars().filter(|c| !c.is_control()).take(REASON_MOST).collect();
            Err(Text::data(&why))
        }
        _ => Ok(None),
    }
}

pub(super) fn mode_name(mode: Mode) -> Text {
    match mode {
        Mode::Saver => t!("mode-saver"),
        Mode::Balanced => t!("mode-balanced"),
        Mode::Full => t!("mode-full"),
    }
}

fn rows() -> Vec<Row> {
    vec![
        own("power", [LOCK_AFTER, LOCK_ON_LID], Power::new)
            .words(t!("lock-screen"))
            .words(t!("lock-on-sleep"))
            .words(t!("power-mode"))
            .words(t!("what-uses-power"))
            .words(t!("power-search"))
            .ai(Ai::Read)
            .lets(LOCK_AFTER, t!("lock-screen"), Can::ByHand, Ai::Never)
            .lets(LOCK_ON_LID, t!("lock-on-sleep"), Can::ByHand, Ai::Never)
            .for_everyone("power.screen-off", Sets::ScreenOff.name(), Can::After, None)
            .for_everyone(
                "power.screen-off-on-battery",
                Sets::ScreenOffOnBattery.name(),
                Can::After,
                Some(on_battery),
            )
            .for_everyone("power.sleep", Sets::Sleep.name(), Can::After, None)
            .for_everyone(
                "power.sleep-on-battery",
                Sets::SleepOnBattery.name(),
                Can::After,
                Some(on_battery),
            )
            .for_everyone("power.lid-close", Sets::Lid.name(), can(Sets::Lid), Some(with_lid))
            .for_everyone(
                "power.lid-close-on-battery",
                Sets::LidOnBattery.name(),
                can(Sets::LidOnBattery),
                Some(|store| with_lid(store) && on_battery(store)),
            )
            .for_everyone(
                "power.power-button",
                Sets::PowerButton.name(),
                can(Sets::PowerButton),
                None,
            )
            .for_everyone(
                "power.battery-critical-does",
                Sets::BatteryCriticalDoes.name(),
                can(Sets::BatteryCriticalDoes),
                Some(on_battery),
            ),
    ]
}

/// What `of`, which takes a word, can be.
fn can(of: Sets) -> Can {
    let words = words_of(of).iter().map(|word| (*word, does(of, word)));
    Can::One { of: words.collect(), unset: None }
}

fn on_battery(store: &Store) -> bool {
    has_battery(&store.computer().power_supply)
}

fn with_lid(store: &Store) -> bool {
    has_lid(&store.computer().inputs)
}

/// A key of session.toml(5) that the page sets, by the name of its option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sets {
    ScreenOff,
    ScreenOffOnBattery,
    Sleep,
    SleepOnBattery,
    Lid,
    LidOnBattery,
    PowerButton,
    BatteryCriticalDoes,
}

impl Sets {
    const fn option(self) -> &'static str {
        match self {
            Sets::ScreenOff => "screen-off",
            Sets::ScreenOffOnBattery => "screen-off-on-battery",
            Sets::Sleep => "sleep",
            Sets::SleepOnBattery => "sleep-on-battery",
            Sets::Lid => "lid-close",
            Sets::LidOnBattery => "lid-close-on-battery",
            Sets::PowerButton => "power-button",
            Sets::BatteryCriticalDoes => "battery-critical-does",
        }
    }

    /// What the control is called where its row's words do not tell it from
    /// the one beside it.
    fn name(self) -> Text {
        match self {
            Sets::ScreenOff => t!("screen-off"),
            Sets::ScreenOffOnBattery => t!("screen-off-on-battery"),
            Sets::Sleep => t!("sleeps"),
            Sets::SleepOnBattery => t!("sleeps-on-battery"),
            Sets::Lid => t!("lid-closes"),
            Sets::LidOnBattery => t!("lid-closes-on-battery"),
            Sets::PowerButton => t!("the-power-button"),
            Sets::BatteryCriticalDoes => t!("battery-almost-empty"),
        }
    }
}

/// What `session settings --json` says of what the page shows.
#[derive(Clone, Debug, PartialEq)]
struct Said(Value);

impl Said {
    /// The value of `of`, as the option takes it; a time or a percent of 0
    /// is `off`.
    fn value(&self, of: Sets) -> String {
        match &self.0[of.option().replace('-', "_")] {
            Value::Number(number) if number.as_u64() == Some(0) => "off".into(),
            Value::Number(number) => number.to_string(),
            Value::String(word) => word.clone(),
            _ => String::new(),
        }
    }

    fn number(&self, name: &str) -> u64 {
        self.0[name].as_u64().unwrap_or(0)
    }
}

/// What the kernel says the machine has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Has {
    battery: bool,
    lid: bool,
}

impl Has {
    fn of(computer: &Computer) -> Has {
        Has { battery: has_battery(&computer.power_supply), lid: has_lid(&computer.inputs) }
    }
}

/// The most lines of the list of input devices that are looked
/// through: more than any machine has.
const LOOKED_MOST: usize = 256;

/// Whether a device in the kernel's list of the inputs at `list` has a
/// lid's switch, which is the first bit of its `sw` bytes (radix-sysfs(5)).
pub(crate) fn has_lid(list: &Path) -> bool {
    let text = std::fs::read_to_string(list).unwrap_or_default();
    let lid = |line: &str| {
        // The name is last and is the device's own words.
        let line = line.split(" name=").next().unwrap_or_default();
        let bits = line.split(' ').find_map(|word| word.strip_prefix("sw="));
        let first = bits.and_then(|bits| u8::from_str_radix(bits.get(..2)?, 16).ok());
        first.is_some_and(|first| first & 1 != 0)
    };
    text.lines().take(LOOKED_MOST).any(lid)
}

#[derive(Clone, Debug, PartialEq)]
enum PowerCommand {
    /// What the computer says is set, asked because time has passed.
    Seen(Result<Said, Text>),
    /// What the computer says.
    Heard(Result<Said, Text>),
    /// The person chose how long until the screen locks.
    Lock(String),
    /// The person ticked whether closing the lid locks, or on a machine
    /// without one whether sleeping does: the first word is the tick, the
    /// second whether the machine has a lid.
    LockOnLid(bool, bool),
    /// The person chose a value of the computer's.
    Set(Sets, String),
    /// The change was made, or not.
    Changed(Outcome),
    /// sessiond said the power mode, or that the computer has none.
    Mode(Result<Option<Now>, Text>),
    /// The person chose a power mode.
    ChooseMode(String),
    /// The person asked what uses power.
    Uses,
    /// The terminal started, or why not.
    Used(Result<(), Text>),
    /// The time to ask for the mode again, which the quick settings change
    /// too.
    Tick,
}

impl Commands for PowerCommand {
    fn id(&self) -> &'static str {
        match self {
            PowerCommand::Heard(_) => "power.heard",
            PowerCommand::Seen(_) => "power.seen",
            PowerCommand::Lock(_) => "power.lock",
            PowerCommand::LockOnLid(..) => "power.lock-on-lid",
            PowerCommand::Set(..) => "power.set",
            PowerCommand::Changed(_) => "power.changed",
            PowerCommand::Mode(_) => "power.mode",
            PowerCommand::ChooseMode(_) => "power.choose-mode",
            PowerCommand::Uses => "power.uses",
            PowerCommand::Used(_) => "power.used",
            PowerCommand::Tick => "power.tick",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PowerCommand::Heard(_)
            | PowerCommand::Changed(_)
            | PowerCommand::Mode(_)
            | PowerCommand::Used(_)
            | PowerCommand::Tick => Attributes::new().internal(),
            PowerCommand::Set(..) => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            PowerCommand::Lock(_) => Some(t!("lock-screen")),
            PowerCommand::LockOnLid(_, true) => Some(t!("lock-on-lid")),
            PowerCommand::LockOnLid(_, false) => Some(t!("lock-on-sleep")),
            PowerCommand::Set(of, _) => Some(of.name()),
            PowerCommand::ChooseMode(_) => Some(t!("power-mode")),
            PowerCommand::Uses => Some(t!("what-uses-power")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for PowerCommand {
    fn with_value(self, value: bool) -> PowerCommand {
        match self {
            PowerCommand::LockOnLid(_, lid) => PowerCommand::LockOnLid(value, lid),
            other => other,
        }
    }
}

impl SetsValue<String> for PowerCommand {
    fn with_value(self, value: String) -> PowerCommand {
        match self {
            PowerCommand::Lock(_) => PowerCommand::Lock(value),
            PowerCommand::Set(of, _) => PowerCommand::Set(of, value),
            PowerCommand::ChooseMode(_) => PowerCommand::ChooseMode(value),
            other => other,
        }
    }
}

struct Power {
    store: Shared<Store>,
    has: Has,
    /// What the computer said last, or why it did not.
    said: Option<Result<Said, Text>>,
    /// Whether a change is on its way, while which nothing of the
    /// computer's is changed again.
    busy: bool,
    /// Whether the question of what is set is waiting for its answer.
    listening: bool,
    /// Why the last change was not made.
    why: Option<Text>,
    /// The power mode, on a computer that has modes.
    mode: Option<Now>,
}

/// Has a terminal show what uses power, and keep it until a key.
fn uses(starter: &Starter, terminal: &Path) -> Result<(), Text> {
    let mut process = Process::new(terminal);
    process.args(["--stay", "power", "usage"]);
    starter.begin(process).map_err(|why| t!("computer-silent", why = why))
}

/// Asks the computer what it has.
fn hear(session: &Path) -> Result<Said, Text> {
    let text = computer::ask(session, &["settings", "--json"])?;
    serde_json::from_str(&text).map(Said).map_err(|_| t!("computer-unread"))
}

/// `times` with `now` among them, in order, and never last.
fn times(times: &[u64], now: u64) -> Vec<u64> {
    let mut all = times.to_vec();
    if !all.contains(&now) {
        all.push(now);
        all.sort_by_key(|seconds| if *seconds == 0 { u64::MAX } else { *seconds });
    }
    all
}

/// What a word of session.toml(5) does, as the box says it.
fn does(of: Sets, word: &str) -> Text {
    match (of, word) {
        (Sets::PowerButton, "shut-down") => t!("button-shuts-down"),
        (Sets::PowerButton, "sleep") => t!("button-sleeps"),
        (Sets::PowerButton, _) => t!("button-nothing"),
        (_, "sleep") => t!("power-sleep"),
        (_, "lock") => t!("power-lock"),
        (_, "shut-down") => t!("power-shut-down"),
        _ => t!("do-nothing"),
    }
}

fn words_of(of: Sets) -> &'static [&'static str] {
    match of {
        Sets::PowerButton => &["shut-down", "sleep", "nothing"],
        Sets::BatteryCriticalDoes => &["shut-down", "sleep"],
        _ => &["sleep", "lock", "nothing"],
    }
}

/// A heading, with the shield beside it where it is the computer's, and as
/// much room over and under it as the other pages' headings have.
pub(super) fn heading<C: Commands>(words: Text, shielded: bool) -> Element<C> {
    let style = TextStyle::body().weight(dukui::Weight::Semibold);
    let title = title(words, style, 2).into_element();
    let title = if shielded {
        row![title, decorative("shield")].spacing(7.0).align(Align::Center)
    } else {
        title
    };
    col![Element::empty().height(Length::Fixed(4.0)), title.min_height(24.0)].spacing(0.0)
}

/// `control` beside the column of the labels.
pub(super) fn labeled<C: Commands>(label: Option<Text>, control: Element<C>) -> Element<C> {
    let label = match label {
        Some(label) => text(label).into_element(),
        None => Element::empty(),
    };
    row![label.width(Length::Fixed(LABELS)), control].spacing(BETWEEN).align(Align::Center)
}

impl Power {
    fn new(store: Shared<Store>) -> Power {
        let has = Has::of(store.get().computer());
        Power { store, has, said: None, busy: false, listening: false, why: None, mode: None }
    }

    fn ask_mode(&self, line: String, cx: &mut Cx<Power>) {
        let socket = self.store.get().computer().sessiond.clone();
        cx.spawn_blocking(move || mode_of(&socket, &line), PowerCommand::Mode);
    }

    fn modes(&self) -> Option<Element<PowerCommand>> {
        let now = self.mode.as_ref()?;
        let chosen = now.mode().map_or(String::new(), |mode| mode.name().to_owned());
        let choice = dukui::choice(chosen, PowerCommand::ChooseMode)
            .of(Mode::ALL.map(|mode| mode.name().to_owned()))
            .label(|word: &String| Mode::of(word).map_or_else(|| Text::data(word), mode_name))
            .radio_row()
            .accessible_name(t!("power-mode"));
        let denied = (!now.may_change)
            .then(|| labeled(None, text(t!("mode-denied")).caption().into_element()));
        let uses = press(Face::Link, t!("what-uses-power"), PowerCommand::Uses);
        Some(
            col![
                heading(t!("power-heading"), false),
                labeled(Some(t!("power-mode")), choice.into_element()),
                denied,
                labeled(None, uses.into_element()),
            ]
            .spacing(10.0),
        )
    }

    fn listen(&self, heard: fn(Result<Said, Text>) -> PowerCommand, cx: &mut Cx<Power>) {
        let session = self.store.get().computer().session.clone();
        cx.spawn_blocking(move || hear(&session), heard);
    }

    /// Asks again for what others may have changed, one question at a time.
    fn look(&mut self, cx: &mut Cx<Power>) {
        if !self.busy && !self.listening {
            self.listening = true;
            self.listen(PowerCommand::Seen, cx);
        }
    }

    /// The longest the computer lets a session go without locking, in
    /// seconds; 0 for no limit.
    fn most(&self) -> u64 {
        match &self.said {
            Some(Ok(said)) => said.number("lock_after_most"),
            _ => 0,
        }
    }

    fn lock_after(&self) -> u64 {
        self.store.get().value(LOCK_AFTER).as_u64().unwrap_or(0)
    }

    fn lock(&self) -> Element<PowerCommand> {
        let now = self.lock_after();
        let most = self.most();
        let offered: Vec<u64> = times(&LOCK_TIMES, now)
            .into_iter()
            .filter(|&time| time == now || most == 0 || (time != 0 && time <= most))
            .collect();
        let combo = dukui::choice(now.to_string(), PowerCommand::Lock)
            .of(offered.iter().map(u64::to_string))
            .label(|value: &String| after(value.parse().unwrap_or(0)))
            .combo()
            .width(Length::Fixed(WIDE));
        let store = self.store.get();
        let fixed = store.is_fixed(LOCK_AFTER) || store.is_fixed(LOCK_ON_LID);
        // The key rules every sleep, so the box is there without a lid too.
        let has_lid = self.has.lid;
        let ticked =
            toggle(store.is_on(LOCK_ON_LID), move |on| PowerCommand::LockOnLid(on, has_lid));
        let note = |words: Text| labeled(None, text(words).caption().into_element());
        col![
            heading(t!("lock-heading"), false),
            labeled(Some(t!("lock-screen")), combo),
            // A longer time, or none, is cut to the computer's most.
            (most > 0).then(|| {
                note(if now == 0 || now > most {
                    t!("lock-really", after = after(most))
                } else {
                    t!("lock-most", minutes = most.div_ceil(60))
                })
            }),
            fixed.then(|| note(t!("fixed"))),
            labeled(None, ticked.into_element()),
        ]
        .spacing(10.0)
    }

    /// A box for a time, of `of`.
    fn timed(said: &Said, of: Sets, offered: &[u64]) -> Element<PowerCommand> {
        let value = said.value(of);
        let now: u64 = value.parse().unwrap_or(0);
        let word = |time: &u64| if *time == 0 { "off".into() } else { time.to_string() };
        dukui::choice(value, move |value: String| PowerCommand::Set(of, value))
            .of(times(offered, now).iter().map(word))
            .label(|value: &String| after(value.parse().unwrap_or(0)))
            .combo()
            .width(Length::Fixed(BOX))
    }

    /// A box for one of a few words, of `of`.
    fn worded(said: &Said, of: Sets, width: f64) -> Element<PowerCommand> {
        dukui::choice(said.value(of), move |value: String| PowerCommand::Set(of, value))
            .of(words_of(of).iter().map(|&word| word.to_owned()))
            .label(move |value: &String| does(of, value))
            .combo()
            .width(Length::Fixed(width))
    }

    /// A row with its box for the machine on its adapter, and beside it the
    /// one for the battery, if it has one.
    fn pair(
        &self,
        label: Text,
        plugged: Element<PowerCommand>,
        battery: impl FnOnce() -> Element<PowerCommand>,
    ) -> Element<PowerCommand> {
        let boxes = row![plugged, self.has.battery.then(battery)].spacing(10.0);
        labeled(Some(label), boxes)
    }

    fn computer(&self, said: &Said) -> Element<PowerCommand> {
        let sleeps = [said.number("sleep"), said.number("sleep_on_battery")];
        let sleeps = sleeps.into_iter().take(if self.has.battery { 2 } else { 1 });
        let lock = self.lock_after();
        // A machine that sleeps first is locked by that, if a sleep locks.
        let sleep_locks = self.store.get().is_on(LOCK_ON_LID)
            && sleeps.filter(|&s| s > 0).any(|s| lock == 0 || s < lock);
        let columns = self.has.battery.then(|| {
            let column = |words: Text| text(words).caption().width(Length::Fixed(BOX));
            let both = row![column(t!("plugged-in")), column(t!("on-battery"))].spacing(10.0);
            labeled(None, both)
        });
        let percent = said.number("battery_critical");
        col![
            heading(t!("nobody-uses-it"), true),
            columns,
            self.pair(
                t!("turn-screen-off"),
                Self::timed(said, Sets::ScreenOff, &SCREEN_TIMES),
                || Self::timed(said, Sets::ScreenOffOnBattery, &SCREEN_TIMES),
            ),
            self.pair(t!("power-sleep"), Self::timed(said, Sets::Sleep, &SLEEP_TIMES), || {
                Self::timed(said, Sets::SleepOnBattery, &SLEEP_TIMES)
            }),
            sleep_locks.then(|| labeled(None, text(t!("sleep-locks")).caption().into_element())),
            self.has.lid.then(|| {
                self.pair(t!("when-lid-closes"), Self::worded(said, Sets::Lid, BOX), || {
                    Self::worded(said, Sets::LidOnBattery, BOX)
                })
            }),
            heading(if self.has.battery { t!("buttons-and-battery") } else { t!("buttons") }, true),
            labeled(Some(t!("the-power-button")), Self::worded(said, Sets::PowerButton, WIDE)),
            // With 0 the machine does nothing then, whatever is chosen.
            (self.has.battery && percent > 0).then(|| labeled(
                Some(t!("when-left", percent = percent as f64 / 100.0)),
                Self::worded(said, Sets::BatteryCriticalDoes, WIDE),
            )),
            labeled(None, text(t!("shield-note")).caption().max_width(BOX * 4.0)),
        ]
        .spacing(10.0)
    }
}

impl Component for Power {
    type Command = PowerCommand;

    fn start(&self, cx: &mut Cx<Power>) {
        self.listen(PowerCommand::Heard, cx);
        self.ask_mode("power-mode".into(), cx);
    }

    fn subscriptions(&self) -> Subscriptions<PowerCommand> {
        subscriptions![Some(every(OFTEN, |_| PowerCommand::Tick))]
    }

    fn view(&self) -> Element<PowerCommand> {
        let computer = match &self.said {
            None => Element::empty(),
            Some(Err(why)) => text(why.clone()).caption().into_element(),
            Some(Ok(said)) => self.computer(said),
        };
        let why = self.why.clone().map(|why| {
            let words = t!("not-changed", why = why);
            labeled(None, text(words).into_element()).id(REFUSED)
        });
        col![self.lock(), self.modes(), computer, why].spacing(10.0)
    }

    fn command_state(&self, command: &PowerCommand) -> CommandState {
        let store = self.store.get();
        let fixed = || CommandState::unavailable(t!("fixed")).managed();
        match command {
            PowerCommand::Lock(_) if store.is_fixed(LOCK_AFTER) => fixed(),
            PowerCommand::LockOnLid(..) if store.is_fixed(LOCK_ON_LID) => fixed(),
            PowerCommand::Set(..) if self.busy => CommandState::unavailable(t!("asking")),
            PowerCommand::ChooseMode(_) if self.mode.as_ref().is_some_and(|m| !m.may_change) => {
                CommandState::unavailable(t!("mode-denied"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: PowerCommand, cx: &mut Cx<Power>) {
        match command {
            PowerCommand::Heard(said) => {
                self.said = Some(said);
                self.busy = false;
            }
            PowerCommand::Lock(seconds) => {
                if let Ok(seconds) = seconds.parse::<u64>() {
                    let set = changes(LOCK_AFTER, t!("lock-screen"), json!(seconds));
                    cx.send(&self.store, set);
                }
            }
            PowerCommand::LockOnLid(on, _) => {
                cx.send(&self.store, changes(LOCK_ON_LID, t!("lock-on-lid"), json!(on)));
            }
            PowerCommand::Set(of, value) => {
                if self.busy {
                    return;
                }
                // What shows may be older than what is set.
                if matches!(&self.said, Some(Ok(said)) if said.value(of) == value) {
                    return self.look(cx);
                }
                (self.busy, self.why) = (true, None);
                let elevate = self.store.get().computer().elevate.clone();
                let words = ["session", "settings", &format!("--{}", of.option()), &value]
                    .map(str::to_owned);
                let sets = [(format!("power.{}", of.option()), value)];
                let changing = Changing::by_administrator(&self.store.get(), sets);
                cx.spawn_blocking(
                    move || changing.made_by(|| computer::as_administrator(&elevate, &words)),
                    PowerCommand::Changed,
                );
            }
            PowerCommand::Mode(mode) => match mode {
                Ok(mode) => self.mode = mode,
                Err(why) => {
                    cx.announce(t!("not-changed", why = why.clone()));
                    self.why = Some(why);
                    self.ask_mode("power-mode".into(), cx);
                }
            },
            PowerCommand::ChooseMode(word) => {
                let Some(mode) = Mode::of(&word) else { return };
                self.why = None;
                self.ask_mode(format!("power-mode {}", mode.name()), cx);
            }
            PowerCommand::Tick => {
                self.ask_mode("power-mode".into(), cx);
                self.look(cx);
            }
            // A service that is away for a moment leaves what it said.
            PowerCommand::Seen(said) => {
                self.listening = false;
                if !self.busy && (said.is_ok() || !matches!(self.said, Some(Ok(_)))) {
                    self.said = Some(said);
                }
            }
            PowerCommand::Uses => {
                let store = self.store.get();
                let computer = store.computer();
                let (starter, terminal) = (computer.starter.clone(), computer.terminal.clone());
                drop(store);
                cx.spawn_blocking(move || uses(&starter, &terminal), PowerCommand::Used);
            }
            PowerCommand::Used(done) => {
                if let Err(why) = done {
                    cx.announce(t!("not-changed", why = why.clone()));
                    self.why = Some(why);
                }
            }
            PowerCommand::Changed(outcome) => {
                if let Outcome::Failed(why) = outcome {
                    cx.announce(t!("not-changed", why = why.clone()));
                    cx.scroll_into_sight(REFUSED);
                    self.why = Some(why);
                }
                // What the file says now is what shows.
                self.listen(PowerCommand::Heard, cx);
            }
        }
    }
}

fn changes(key: Key, label: Text, value: Value) -> StoreCommand {
    StoreCommand::Set(Changes { key, label, dimmed: None, value, percent: false, mirror: None })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn times_are_offered_in_order_with_what_is_set_and_never_last() {
        assert_eq!(times(&[60, 300, 0], 300), [60, 300, 0]);
        assert_eq!(times(&[60, 300, 0], 120), [60, 120, 300, 0]);
    }

    #[test]
    fn a_battery_and_a_lid_are_what_the_kernel_lists() {
        let folder = std::env::temp_dir().join(format!("power-has-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("supply/AC")).unwrap();
        fs::write(folder.join("supply/AC/type"), "Mains\n").unwrap();
        assert!(!has_battery(&folder.join("supply")));
        fs::create_dir_all(folder.join("supply/BAT0")).unwrap();
        fs::write(folder.join("supply/BAT0/type"), "Battery\n").unwrap();
        assert!(has_battery(&folder.join("supply")));
        fs::write(folder.join("supply/BAT0/present"), "0\n").unwrap();
        assert!(!has_battery(&folder.join("supply")));
        let list = folder.join("inputs");
        // A name that says it is no switch.
        fs::write(&list, "hub\n1 key=ff name=sw=01\n2 sw=02 name=Dock\n").unwrap();
        assert!(!has_lid(&list));
        fs::write(&list, "3 sw=01 name=Lid Switch\n").unwrap();
        assert!(has_lid(&list));
        fs::remove_dir_all(folder).unwrap();
    }
}
