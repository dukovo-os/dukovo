// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model of the quick settings and the volumes: the sound as
//! audiod(8) has it, the brightness, the power mode, the settings behind the
//! tiles and the sticks and cards there are. What only root changes is asked
//! of sessiond(8), one line each way, off the thread that draws.
//!
//! The battery and the network are [`machine`](crate::machine)'s, which the
//! desk reads.
//!
//! A slider sends on every step, so what it sends is paced: one request is
//! under way at a time, none sooner than [`PACE`] after the one before, and
//! the last value is always sent. While one is under way the slider keeps
//! its own value, whatever the files say.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use accounts::request::Answer;
use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::{Attributes, ModelCommands, Sender};
use file_work::drives::{self, Drive};
use launchers::which::Apps;
use serde_json::{Value, json};
use settings_file::before::{self, Kept};
use settings_file::desktop::{Desktop, TILES, Whose};
use settings_file::hours::minute_of_day;
use settings_file::windows::{FIRST_FILTER, Windows};
use settings_file::{Watched, change, with};
use supplies::mode::{Mode, Now};
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;

use crate::desk::{Desk, DeskCommand, Follows};
use crate::machine::{Card, Named, cards, costs, uses};
use crate::notes::Notes;
use crate::text::english;
use crate::{log, session};

/// The least time between two requests of a slider.
pub const PACE: Duration = Duration::from_millis(50);

/// The most bytes read of one of the files, which each is far below.
const FILE_MOST: u64 = 64 * 1024;

/// The most characters of sessiond's words shown.
const WORDS_MOST: usize = 200;

/// For how long what uses power is counted while its list is open.
const COUNTS_FOR: Duration = Duration::from_secs(3);

/// The keys of windowd.json(5) that the quick settings change.
const WINDOW_KEYS: [&str; 8] = [
    "tint.on",
    "tint.warmth",
    "look.theme",
    "look.size",
    "keyboard.sticky_keys",
    "magnifier.on",
    "colors.on",
    "colors.filter",
];

/// A switch of the quick settings that is a key of windowd.json(5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// The screen tint.
    NightLight,
    /// High contrast.
    Contrast,
    /// Larger text.
    LargeText,
    /// Sticky keys.
    StickyKeys,
    /// The magnifier.
    Magnifier,
    /// The color filters.
    Filters,
}

impl Switch {
    /// Those in the list of "Accessibility".
    pub const AIDS: [Switch; 5] = [
        Switch::Magnifier,
        Switch::Contrast,
        Switch::LargeText,
        Switch::StickyKeys,
        Switch::Filters,
    ];

    /// What it is called.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Switch::NightLight => t!("night-light"),
            Switch::Contrast => t!("high-contrast"),
            Switch::LargeText => t!("larger-text"),
            Switch::StickyKeys => t!("sticky-keys"),
            Switch::Magnifier => t!("magnifier"),
            Switch::Filters => t!("color-filters"),
        }
    }

    /// The key of windowd.json(5) that it turns.
    fn key(self) -> &'static str {
        match self {
            Switch::NightLight => "tint.on",
            Switch::Contrast => "look.theme",
            Switch::LargeText => "look.size",
            Switch::StickyKeys => "keyboard.sticky_keys",
            Switch::Magnifier => "magnifier.on",
            Switch::Filters => "colors.on",
        }
    }

    fn is_on(self, value: &Value) -> bool {
        match self {
            Switch::Contrast => value == "high-contrast",
            Switch::LargeText => value == "larger" || value == "largest",
            _ => value == &Value::Bool(true),
        }
    }
}

/// A tile's list, which unfolds in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The sound's outputs.
    Outputs,
    /// The accessibility aids.
    Aids,
    /// The power modes.
    Power,
    /// What is connected.
    Network,
    /// For how long do not disturb is on.
    Quiet,
    /// How warm the night light is.
    Night,
    /// Which tiles show, and in which order.
    Tiles,
}

/// A tile of the quick settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    /// Do not disturb.
    Quiet,
    /// The night light.
    Night,
    /// The dark theme.
    Dark,
    /// The accessibility aids.
    Aids,
    /// The power mode.
    Power,
    /// The network.
    Network,
}

impl Tile {
    /// All of them, in the order of [`TILES`].
    pub const ALL: [Tile; 6] =
        [Tile::Quiet, Tile::Night, Tile::Dark, Tile::Aids, Tile::Power, Tile::Network];

    /// Its name in desktop.json(5).
    #[must_use]
    pub fn key(self) -> &'static str {
        TILES[self as usize]
    }

    /// The tile of this name.
    #[must_use]
    pub fn named(name: &str) -> Option<Tile> {
        Tile::ALL.into_iter().find(|tile| tile.key() == name)
    }

    /// What it is called.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Tile::Quiet => t!("do-not-disturb"),
            Tile::Night => t!("night-light"),
            Tile::Dark => t!("dark-theme"),
            Tile::Aids => t!("accessibility"),
            Tile::Power => t!("power-mode"),
            Tile::Network => t!("network"),
        }
    }
}

/// How warm the night light is, as its menu and list say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warmth {
    /// Less warm.
    Less,
    /// As built.
    Medium,
    /// Warmer.
    More,
}

impl Warmth {
    /// All of them.
    pub const ALL: [Warmth; 3] = [Warmth::Less, Warmth::Medium, Warmth::More];

    /// `tint.warmth` of windowd.json(5), from 0 to 100.
    fn value(self) -> u8 {
        match self {
            Warmth::Less => 25,
            Warmth::Medium => 50,
            Warmth::More => 75,
        }
    }

    /// The one that `value` is nearest.
    fn of(value: u64) -> Warmth {
        match value {
            0..38 => Warmth::Less,
            38..63 => Warmth::Medium,
            _ => Warmth::More,
        }
    }

    /// What it is called.
    #[must_use]
    pub fn name(self) -> Text {
        match self {
            Warmth::Less => t!("warmth-less"),
            Warmth::Medium => t!("warmth-medium"),
            Warmth::More => t!("warmth-more"),
        }
    }
}

/// Who asked for what was refused, or has words to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asker {
    /// The sound's slider, sign or outputs.
    Sound,
    /// The brightness's slider.
    Brightness,
    /// The power mode.
    Power,
    /// A switch.
    Settings,
}

/// What the files say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// The sound, while audiod runs.
    sound: Option<audio::state::State>,
    volumes: Vec<Drive>,
    /// 0 to 100, where there is a backlight.
    brightness: Option<u8>,
    settings: Settings,
    /// The network's cards and tunnels.
    cards: Vec<Card>,
}

/// What the settings files say, which the person changes here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Settings {
    /// The switches that are on.
    on: Vec<Switch>,
    /// The minutes of the day the night light begins and ends at.
    night_from: Option<u16>,
    night_to: Option<u16>,
    /// `tint.warmth`.
    warmth: Option<u64>,
    /// Those of [`WINDOW_KEYS`] that the system's file fixes.
    fixed: Vec<&'static str>,
    /// Whether a color filter is chosen.
    filtered: bool,
    /// `look.theme` and `look.size`, to see them change.
    theme: String,
    size: String,
    /// What desktop.json(5) sets, or none before it was read.
    desktop: Option<Desktop>,
}

/// A change of a settings file, which waits for the disk.
type Write = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// The changes that are to be written, one after another in the order the
/// person made them.
#[derive(Default)]
struct Writes {
    waiting: VecDeque<Write>,
    /// Whether one is under way.
    writing: bool,
}

impl Writes {
    /// Whether the files do not have all yet that the person changed.
    fn behind(&self) -> bool {
        self.writing || !self.waiting.is_empty()
    }
}

impl fmt::Debug for Writes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Writes({}, {})", self.waiting.len(), self.writing)
    }
}

impl Drop for Writes {
    fn drop(&mut self) {
        for write in self.waiting.drain(..) {
            // Nothing is left to tell of a failure at the end.
            let _ = write();
        }
    }
}

/// Where the files are.
#[derive(Clone, Debug)]
pub struct Sources {
    /// audiod's state.
    pub sound: PathBuf,
    /// volumed's list.
    pub volumes: PathBuf,
    /// Where the volumes are mounted.
    pub mounts: PathBuf,
    /// The kernel's backlights.
    pub backlights: PathBuf,
    /// The system's windowd.json(5).
    pub system: PathBuf,
    /// The person's.
    pub personal: PathBuf,
    /// sessiond's socket.
    pub sessiond: PathBuf,
    /// The system's desktop.json(5).
    pub desktop_system: PathBuf,
    /// The person's.
    pub desktop: PathBuf,
    /// The kernel's network cards.
    pub cards: PathBuf,
    /// The kernel's processes.
    pub processes: PathBuf,
    /// The launchers of the system's programs, and the folders of bundles.
    pub launchers: PathBuf,
    /// Where bundles are installed.
    pub applications: Vec<PathBuf>,
    /// The person's home folder, where what a switch replaced is kept.
    pub home: PathBuf,
}

impl Sources {
    /// Those of the desktop of `desk`: the system's, or in a test those in
    /// the person's home folder.
    #[must_use]
    pub fn of(desk: &Desk) -> Sources {
        let places = desk.places();
        let real = *desk.follows() == Follows::TheSystem;
        let at = |system: &str, test: &str| {
            if real { PathBuf::from(system) } else { places.home.join(test) }
        };
        Sources {
            sound: at(audio::state::PATH, "state.json"),
            volumes: at(drives::PATH, "drives.json"),
            mounts: at("/volumes", "volumes"),
            backlights: at("/kernel/class/backlight", "backlight"),
            system: at("/system/settings/windowd.json", "windowd-system.json"),
            personal: places.home.join(".config/windowd.json"),
            sessiond: places.sessiond.clone(),
            desktop_system: places.settings.clone(),
            desktop: places.home.join(settings_file::desktop::PERSONAL),
            cards: at("/kernel/class/net", "net"),
            processes: at("/processes", "processes"),
            launchers: places.launchers.clone(),
            applications: vec![
                at("/applications", "system-applications"),
                places.home.join("applications"),
            ],
            home: places.home.clone(),
        }
    }

    fn read(&self) -> Files {
        let sound = text(&self.sound)
            .and_then(|text| audio::state::State::read(&text).map_err(|why| log::say(&why)).ok());
        let volumes = text(&self.volumes)
            .and_then(|text| {
                let list = drives::List::read(&text);
                list.map_err(|why| log::say(&format!("{}: {why}", drives::PATH))).ok()
            })
            .map_or_default(|list| list.carried().cloned().collect());
        let windows = Windows::read(&self.system, Some(&self.personal));
        let word = |key: &str| windows.value(key).as_str().unwrap_or_default().to_owned();
        let filtered = word("colors.filter") != "none";
        let mut on = Switch::AIDS.to_vec();
        on.push(Switch::NightLight);
        // A filter that is on with none chosen changes nothing.
        on.retain(|&switch| {
            switch.is_on(&windows.value(switch.key())) && (switch != Switch::Filters || filtered)
        });
        let minute_of = |key: &str| windows.value(key).as_str().and_then(minute_of_day);
        // What is wrong in it is said when it is read for the desktop.
        let (desktop, _) = Desktop::read(&self.desktop_system, Some(&self.desktop));
        let settings = Settings {
            on,
            night_from: minute_of("tint.from"),
            night_to: minute_of("tint.to"),
            warmth: windows.value("tint.warmth").as_u64(),
            fixed: WINDOW_KEYS.into_iter().filter(|key| windows.is_fixed(key)).collect(),
            filtered,
            theme: word("look.theme"),
            size: word("look.size"),
            desktop: Some(desktop),
        };
        Files {
            sound,
            volumes,
            brightness: brightness(&self.backlights),
            settings,
            cards: cards(&self.cards),
        }
    }
}

/// What the file says, if it is there and of a sane length.
fn text(path: &Path) -> Option<String> {
    let bytes = crate::store::read(path, FILE_MOST).ok()?;
    String::from_utf8(bytes).ok()
}

/// How bright the backlight looks, on sessiond's curve: the level grows with
/// the square of the percent, from 1% of the range of a `firmware` one and
/// 5% of a `raw` one's.
fn brightness(backlights: &Path) -> Option<u8> {
    let mut found: Vec<PathBuf> =
        fs::read_dir(backlights).ok()?.flatten().map(|entry| entry.path()).take(8).collect();
    let kind = |folder: &Path| text(&folder.join("type")).unwrap_or_default().trim().to_owned();
    found.sort_by_key(|folder| (kind(folder) == "raw", folder.clone()));
    let folder = found.first()?;
    let number = |name: &str| text(&folder.join(name))?.trim().parse::<u32>().ok();
    let max = number("max_brightness")?;
    let level = number("actual_brightness").or_else(|| number("brightness"))?;
    let share = if kind(folder) == "raw" { 5 } else { 1 };
    let least = u32::try_from((u64::from(max) * share).div_ceil(100)).ok()?.min(max);
    if max <= least {
        return Some(100);
    }
    let fraction = f64::from(level.clamp(least, max) - least) / f64::from(max - least);
    // From 0 to 100.
    Some((fraction.sqrt() * 100.0).round() as u8)
}

/// What a volume holds: the bytes that are free and all of them.
pub type Room = (u64, u64);

/// A slider's value on its way.
#[derive(Clone, Copy, Debug, Default)]
struct Paced {
    /// What the person set and is not yet answered for.
    held: Option<u8>,
    /// The value of the request under way.
    sent: Option<u8>,
    last: Option<Instant>,
}

/// What reaches the model.
#[derive(Clone, Debug, PartialEq)]
pub enum QuickCommand {
    /// Begin to follow the files.
    Begin,
    /// Read the files again.
    Look,
    /// Read how bright the backlight is, which tells nobody of a change.
    Backlight,
    /// It was read.
    Lit(Option<u8>),
    /// They were read.
    Files(Box<Files>),
    /// The panel opened: read all, and ask for the power mode.
    Opened,
    /// The volume's slider moved to this.
    Volume(u8),
    /// The volume by this many percent, up or down.
    Step(i8),
    /// Mute, or unmute.
    Mute,
    /// The sound plays on this output.
    Output(String),
    /// The brightness's slider moved to this.
    Brightness(u8),
    /// A slider's request was answered.
    Set(Asker, Result<String, Text>),
    /// Turn the switch on, or off.
    Flip(Switch, bool),
    /// Dark theme on, or off.
    Dark(bool),
    /// The next power mode.
    NextMode,
    /// This power mode.
    Mode(Mode),
    /// sessiond said the power mode.
    PowerIs(Result<Now, Text>),
    /// Unfold this list, or fold it.
    Unfold(Option<List>),
    /// The list of the volumes opened on this screen.
    Volumes(ScreenId, WindowId),
    /// Read what the volumes hold.
    ReadRooms,
    /// What the volumes hold.
    Rooms(BTreeMap<String, Room>),
    /// A request was answered with words, or refused.
    Answered(Asker, Result<String, Text>),
    /// Ask for the power mode, which nobody is told of if it is refused.
    ReadPower,
    /// The power mode, if it was told.
    PowerRead(Option<Now>),
    /// Turn the night light or the dark theme on, or off.
    On(Tile, bool),
    /// The night light this warm.
    Warmth(Warmth),
    /// Show the tile, or not: its box among those to choose.
    Show(Tile, bool),
    /// Take the tile off.
    TakeOff(Tile),
    /// Move the tile one place up, or down.
    Move(Tile, bool),
    /// Show the numbers of the weeks in the month, or not.
    WeekNumbers(bool),
    /// The first of the changes to write is written, or why it is not.
    Wrote(Result<(), Text>),
    /// Copy this day's date.
    CopyDate(Date),
    /// What used the most power.
    Uses(Vec<(Named, u8)>),
}

impl Commands for QuickCommand {
    fn id(&self) -> &'static str {
        match self {
            QuickCommand::Begin => "quick.begin",
            QuickCommand::Look => "quick.look",
            QuickCommand::Backlight => "quick.backlight",
            QuickCommand::Lit(_) => "quick.lit",
            QuickCommand::Files(_) => "quick.files",
            QuickCommand::Opened => "quick.opened",
            QuickCommand::Volume(_) => "quick.volume",
            QuickCommand::Step(_) => "quick.step",
            QuickCommand::Mute => "quick.mute",
            QuickCommand::Output(_) => "quick.output",
            QuickCommand::Brightness(_) => "quick.brightness",
            QuickCommand::Set(..) => "quick.set",
            QuickCommand::Flip(..) => "quick.flip",
            QuickCommand::Dark(_) => "quick.dark",
            QuickCommand::NextMode => "quick.next-mode",
            QuickCommand::Mode(_) => "quick.mode",
            QuickCommand::PowerIs(_) => "quick.power-is",
            QuickCommand::Unfold(_) => "quick.unfold",
            QuickCommand::Volumes(..) => "quick.volumes",
            QuickCommand::ReadRooms => "quick.read-rooms",
            QuickCommand::Rooms(_) => "quick.rooms",
            QuickCommand::Answered(..) => "quick.answered",
            QuickCommand::ReadPower => "quick.read-power",
            QuickCommand::PowerRead(_) => "quick.power-read",
            QuickCommand::On(..) => "quick.on",
            QuickCommand::Warmth(_) => "quick.warmth",
            QuickCommand::Show(..) => "quick.show",
            QuickCommand::TakeOff(_) => "quick.take-off",
            QuickCommand::Move(..) => "quick.move",
            QuickCommand::WeekNumbers(_) => "quick.week-numbers",
            QuickCommand::Wrote(_) => "quick.wrote",
            QuickCommand::CopyDate(_) => "quick.copy-date",
            QuickCommand::Uses(_) => "quick.uses",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            QuickCommand::TakeOff(_) => Attributes::new().icon("list-remove"),
            QuickCommand::CopyDate(_) => Attributes::new().icon("edit-copy"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            QuickCommand::Volume(_) => Some(t!("sound-volume")),
            QuickCommand::Brightness(_) => Some(t!("brightness")),
            QuickCommand::Flip(switch, _) => Some(switch.name()),
            QuickCommand::Dark(_) => Some(t!("dark-theme")),
            QuickCommand::Mute => Some(t!("mute")),
            QuickCommand::Mode(mode) => Some(mode_name(*mode)),
            QuickCommand::Unfold(None) => Some(t!("back")),
            QuickCommand::Unfold(Some(List::Tiles)) => Some(t!("choose-tiles")),
            QuickCommand::On(..) => Some(t!("on")),
            QuickCommand::Warmth(warmth) => Some(warmth.name()),
            QuickCommand::Show(tile, _) => Some(tile.name()),
            QuickCommand::TakeOff(_) => Some(t!("take-tile-off")),
            QuickCommand::WeekNumbers(_) => Some(t!("show-week-numbers")),
            QuickCommand::CopyDate(_) => Some(t!("copy-date")),
            _ => None,
        }
    }
}

impl SetsValue<u8> for QuickCommand {
    fn with_value(self, value: u8) -> QuickCommand {
        match self {
            QuickCommand::Brightness(_) => QuickCommand::Brightness(value),
            _ => QuickCommand::Volume(value),
        }
    }
}

impl SetsValue<bool> for QuickCommand {
    fn with_value(self, value: bool) -> QuickCommand {
        match self {
            QuickCommand::Flip(switch, _) => QuickCommand::Flip(switch, value),
            QuickCommand::Dark(_) => QuickCommand::Dark(value),
            QuickCommand::On(tile, _) => QuickCommand::On(tile, value),
            QuickCommand::Show(tile, _) => QuickCommand::Show(tile, value),
            QuickCommand::WeekNumbers(_) => QuickCommand::WeekNumbers(value),
            other => other,
        }
    }
}

impl ModelCommands for QuickCommand {
    type Model = Quick;
}

/// What a power mode is called.
#[must_use]
pub fn mode_name(mode: Mode) -> Text {
    match mode {
        Mode::Saver => t!("power-saver"),
        Mode::Balanced => t!("power-balanced"),
        Mode::Full => t!("power-full"),
    }
}

/// The quick settings' state.
#[derive(Debug)]
pub struct Quick {
    sources: Sources,
    follows: bool,
    files: Files,
    volume: Paced,
    brightness: Paced,
    power: Option<Now>,
    unfolded: Option<List>,
    rooms: BTreeMap<String, Room>,
    /// The list of the volumes, and the screen it opened on.
    listed: Option<(ScreenId, WindowId)>,
    said: BTreeMap<Asker, Text>,
    uses: Vec<(Named, u8)>,
    writes: Writes,
}

impl Quick {
    /// The model with its files at `sources`, which it watches if it
    /// `follows` them.
    #[must_use]
    pub fn new(sources: Sources, follows: bool) -> Quick {
        Quick {
            sources,
            follows,
            files: Files::default(),
            volume: Paced::default(),
            brightness: Paced::default(),
            power: None,
            unfolded: None,
            rooms: BTreeMap::new(),
            listed: None,
            said: BTreeMap::new(),
            uses: Vec::new(),
            writes: Writes::default(),
        }
    }

    /// The model of the desktop of `desk`.
    #[must_use]
    pub fn of_desk(desk: &Desk) -> Quick {
        Quick::new(Sources::of(desk), *desk.follows() == Follows::TheSystem)
    }

    /// The volume and whether it is muted, while audiod says it and there is
    /// an output.
    #[must_use]
    pub fn sound(&self) -> Option<(u8, bool)> {
        let state = self.files.sound.as_ref().filter(|state| !state.outputs.is_empty())?;
        Some((self.volume.held.unwrap_or(state.percent), state.muted))
    }

    /// Whether audiod says that there is no sound output.
    #[must_use]
    pub fn no_sound(&self) -> bool {
        self.files.sound.as_ref().is_some_and(|state| state.outputs.is_empty())
    }

    /// The sound's outputs.
    #[must_use]
    pub fn outputs(&self) -> &[audio::state::Output] {
        self.files.sound.as_ref().map_or(&[], |state| &state.outputs)
    }

    /// The brightness, where there is a backlight.
    #[must_use]
    pub fn brightness(&self) -> Option<u8> {
        self.files.brightness.map(|percent| self.brightness.held.unwrap_or(percent))
    }

    /// Whether the switch is on.
    #[must_use]
    pub fn is_on(&self, switch: Switch) -> bool {
        self.files.settings.on.contains(&switch)
    }

    /// Whether the system's file fixes what the switch turns, or what it
    /// would have to choose to turn on.
    #[must_use]
    pub fn is_fixed(&self, switch: Switch) -> bool {
        let settings = &self.files.settings;
        let chooses = switch == Switch::Filters && !settings.filtered;
        settings.fixed.contains(&switch.key())
            || chooses && settings.fixed.contains(&"colors.filter")
    }

    /// Whether the system's file fixes how warm the night light is.
    #[must_use]
    pub fn warmth_fixed(&self) -> bool {
        self.files.settings.fixed.contains(&"tint.warmth")
    }

    /// The minute of the day the night light begins at, if it has hours.
    #[must_use]
    pub fn night_from(&self) -> Option<u16> {
        self.files.settings.night_from
    }

    /// The minute of the day the night light ends at.
    #[must_use]
    pub fn night_to(&self) -> Option<u16> {
        self.files.settings.night_to
    }

    /// How warm the night light is.
    #[must_use]
    pub fn warmth(&self) -> Warmth {
        self.files.settings.warmth.map_or(Warmth::Medium, Warmth::of)
    }

    /// The tiles that are chosen to show, in order.
    #[must_use]
    pub fn chosen(&self) -> Vec<Tile> {
        let names = self.desktop().map_or(&[][..], |desktop| &desktop.center.tiles);
        names.iter().filter_map(|name| Tile::named(name)).collect()
    }

    fn desktop(&self) -> Option<&Desktop> {
        self.files.settings.desktop.as_ref()
    }

    /// Whether the month says the numbers of its weeks.
    #[must_use]
    pub fn week_numbers(&self) -> bool {
        self.desktop().is_some_and(|desktop| desktop.clock.week_numbers)
    }

    /// The network's cards and tunnels.
    #[must_use]
    pub fn cards(&self) -> &[Card] {
        &self.files.cards
    }

    /// What used the most power, each with its share in percent.
    #[must_use]
    pub fn uses(&self) -> &[(Named, u8)] {
        &self.uses
    }

    /// The power mode, once sessiond said it.
    #[must_use]
    pub fn power(&self) -> Option<&Now> {
        self.power.as_ref()
    }

    /// The list that is unfolded.
    #[must_use]
    pub fn unfolded(&self) -> Option<List> {
        self.unfolded
    }

    /// The sticks, cards and discs.
    #[must_use]
    pub fn volumes(&self) -> &[Drive] {
        &self.files.volumes
    }

    /// Whether the list of the volumes is open on `screen`.
    #[must_use]
    pub fn lists_on(&self, screen: ScreenId) -> bool {
        self.listed.is_some_and(|(on, window)| on == screen && system::window_is_open(window))
    }

    /// What the volume holds, once it was asked.
    #[must_use]
    pub fn room(&self, name: &str) -> Option<Room> {
        self.rooms.get(name).copied()
    }

    /// What there is to say to who asked.
    #[must_use]
    pub fn said(&self, asker: Asker) -> Option<&Text> {
        self.said.get(&asker)
    }

    /// Says `line` to sessiond off the thread, and what it answers back to
    /// `asker`.
    fn ask(&mut self, asker: Asker, line: String, what: Text, cx: &mut ModelCx<Quick>) {
        self.said.remove(&asker);
        let socket = self.sources.sessiond.clone();
        cx.spawn_blocking(
            move || answer(&socket, &line, what),
            move |heard| QuickCommand::Answered(asker, heard),
        );
    }

    /// Sends the slider's value, unless a request is under way.
    fn pace(&mut self, asker: Asker, cx: &mut ModelCx<Quick>) {
        let now = Instant::now();
        let (paced, word, what) = match asker {
            Asker::Brightness => (&mut self.brightness, "brightness", t!("brightness")),
            _ => (&mut self.volume, "volume", t!("sound-volume")),
        };
        let Some(value) = paced.held.filter(|_| paced.sent.is_none()) else { return };
        let wait = paced.last.map_or(Duration::ZERO, |last| {
            PACE.saturating_sub(now.saturating_duration_since(last))
        });
        (paced.sent, paced.last) = (Some(value), Some(now + wait));
        let (socket, line) = (self.sources.sessiond.clone(), format!("{word} {value}%"));
        cx.spawn_blocking(
            move || {
                thread::sleep(wait);
                answer(&socket, &line, what)
            },
            move |heard| QuickCommand::Set(asker, heard),
        );
    }

    fn set(&mut self, asker: Asker, heard: Result<String, Text>, cx: &mut ModelCx<Quick>) {
        let paced = match asker {
            Asker::Brightness => &mut self.brightness,
            _ => &mut self.volume,
        };
        let sent = paced.sent.take();
        match heard {
            Err(why) => {
                paced.held = None;
                self.refused(asker, why, cx);
            }
            Ok(_) if paced.held == sent => paced.held = None,
            Ok(_) => return self.pace(asker, cx),
        }
        cx.run_next(QuickCommand::Look);
    }

    fn ask_power(&mut self, line: String, cx: &mut ModelCx<Quick>) {
        let socket = self.sources.sessiond.clone();
        cx.spawn_blocking(move || power(&socket, &line), QuickCommand::PowerIs);
    }

    /// Has `write` done after those before it.
    fn write(&mut self, write: Write, cx: &mut ModelCx<Quick>) {
        self.said.remove(&Asker::Settings);
        self.writes.waiting.push_back(write);
        self.next_write(cx);
    }

    /// Begins the next change that is to be written, unless one is under
    /// way: two at once could end in the other order.
    fn next_write(&mut self, cx: &mut ModelCx<Quick>) {
        if self.writes.writing {
            return;
        }
        if let Some(write) = self.writes.waiting.pop_front() {
            self.writes.writing = true;
            cx.spawn_blocking(write, |done: Result<(), String>| {
                QuickCommand::Wrote(done.map_err(Text::from))
            });
        }
    }

    /// Whether the system's file fixes `key`, which is then said.
    fn refuses(&mut self, key: &str, cx: &mut ModelCx<Quick>) -> bool {
        if !self.files.settings.fixed.contains(&key) {
            return false;
        }
        let file = self.sources.system.display().to_string();
        let name = Text::data(key);
        self.refused(Asker::Settings, t!("setting-fixed", name = name, file = file), cx);
        true
    }

    /// Writes keys of the person's windowd.json(5), in one change.
    fn window_keys(&mut self, keys: Vec<(&'static str, Value)>, cx: &mut ModelCx<Quick>) {
        let path = self.sources.personal.clone();
        let write = move || {
            let edit = |before: Option<&str>| {
                let mut text = before.map(str::to_owned);
                for (name, value) in &keys {
                    let (section, key) = name.split_once('.').unwrap_or_default();
                    text = Some(with(text.as_deref(), &[section], key, value)?);
                }
                Ok(text)
            };
            change(&path, edit).map(|_| ())
        };
        self.write(Box::new(write), cx);
    }

    /// Turns a switch, unless what it turns is fixed.
    fn flip(&mut self, switch: Switch, on: bool, cx: &mut ModelCx<Quick>) {
        if self.refuses(switch.key(), cx) {
            return;
        }
        let chooses = switch == Switch::Filters && on && !self.files.settings.filtered;
        if chooses && self.refuses("colors.filter", cx) {
            return;
        }
        self.files.settings.on.retain(|s| *s != switch);
        if on {
            self.files.settings.on.push(switch);
        }
        match switch {
            Switch::Contrast => self.turn(Kept::Theme, on, cx),
            Switch::LargeText => self.turn(Kept::Size, !on, cx),
            _ if chooses => {
                self.files.settings.filtered = true;
                let keys = vec![("colors.filter", FIRST_FILTER.into()), ("colors.on", true.into())];
                self.window_keys(keys, cx);
                let name = t!("filter-weak-green");
                self.said.insert(Asker::Settings, t!("filter-chosen", name = name));
            }
            _ => self.window_keys(vec![(switch.key(), on.into())], cx),
        }
    }

    /// Has the key of `kept` be the word that replaces, if `away`, or what
    /// that replaced.
    fn turn(&mut self, kept: Kept, away: bool, cx: &mut ModelCx<Quick>) {
        let sources = self.sources.clone();
        self.write(Box::new(move || turn(&sources, kept, away)), cx);
    }

    /// Keeps the memories of what the switches replaced true to a change
    /// that anything made of the files.
    fn follow_replaced(&self, before: &Settings) {
        let after = &self.files.settings;
        for (kept, from, to) in
            [(Kept::Theme, &before.theme, &after.theme), (Kept::Size, &before.size, &after.size)]
        {
            // Only what leaves: whoever turns a switch has remembered what
            // was there, which these files may have been read before.
            if from == kept.away()
                && let Err(why) = before::changed(&self.sources.home, kept, from, to)
            {
                log::say(&format!("what {} replaced is not kept: {why}", kept.key()));
            }
        }
    }

    fn read_rooms(&self, cx: &mut ModelCx<Quick>) {
        let mounts = self.sources.mounts.clone();
        let names: Vec<String> = self.files.volumes.iter().map(|v| v.called().to_owned()).collect();
        cx.spawn_blocking(move || rooms(&mounts, names), QuickCommand::Rooms);
    }

    /// Has the key `within`.`key` of desktop.json(5) be `value`, here at once
    /// and then in the person's file, unless the system's fixes it, which is
    /// then said.
    fn keep(
        &mut self,
        within: &'static str,
        key: &'static str,
        value: Value,
        cx: &mut ModelCx<Quick>,
    ) {
        // Nothing of it shows before it was read.
        let Some(desktop) = &mut self.files.settings.desktop else { return };
        let name = format!("{within}.{key}");
        if desktop.is_fixed(&name) {
            let file = self.sources.desktop_system.display().to_string();
            return self.refused(
                Asker::Settings,
                t!("setting-fixed", name = name, file = file),
                cx,
            );
        }
        let shown = json!({ within: { key: value } }).to_string();
        let _ = desktop.lay("what was changed", &shown, Whose::Person);
        let path = self.sources.desktop.clone();
        let write = move || {
            change(&path, |before| with(before, &[within], key, &value).map(Some)).map(|_| ())
        };
        self.write(Box::new(write), cx);
    }

    /// Has the tiles be as `edit` leaves their names.
    fn tiles(&mut self, edit: impl FnOnce(&mut Vec<String>), cx: &mut ModelCx<Quick>) {
        let Some(desktop) = self.desktop() else { return };
        let mut tiles = desktop.center.tiles.clone();
        edit(&mut tiles);
        self.keep("center", "tiles", tiles.into(), cx);
    }

    /// Shows `why` where `asker` asked, or as a notice of the desktop's
    /// while no center is open that would show it.
    fn refused(&mut self, asker: Asker, why: Text, cx: &mut ModelCx<Quick>) {
        if Shared::<Notes>::of_app().get().center().is_none() {
            cx.send(&Shared::<Desk>::of_app(), DeskCommand::Done(Err(why.clone())));
        }
        self.said.insert(asker, why);
    }

    fn count_uses(&mut self, cx: &mut ModelCx<Quick>) {
        self.uses.clear();
        let processes = self.sources.processes.clone();
        let launchers = self.sources.launchers.clone();
        let applications = self.sources.applications.clone();
        cx.spawn_blocking(
            move || {
                let (apps, passed) = Apps::read(&launchers, applications);
                passed.iter().for_each(|why| log::say(why));
                let before = costs(&processes, &apps);
                thread::sleep(COUNTS_FOR);
                uses(&before, &costs(&processes, &apps))
            },
            QuickCommand::Uses,
        )
        .latest("uses");
    }

    fn look(&self, cx: &mut ModelCx<Quick>) {
        let sources = self.sources.clone();
        cx.spawn_blocking(move || Box::new(sources.read()), QuickCommand::Files).latest("quick");
    }
}

/// Writes the key of `kept` in the person's windowd.json(5): the word that
/// replaces, if `away`, or else what that replaced.
fn turn(sources: &Sources, kept: Kept, away: bool) -> Result<(), String> {
    let windows = Windows::read(&sources.system, Some(&sources.personal));
    let from = windows.value(kept.key());
    let from = from.as_str().unwrap_or_default();
    let to = if away {
        kept.away()
    } else if from == kept.away() {
        kept.back(&sources.home)
    } else {
        return Ok(());
    };
    before::changed(&sources.home, kept, from, to)
        .map_err(|why| format!("what {} replaced is not kept: {why}", kept.key()))?;
    let (section, key) = kept.key().split_once('.').unwrap_or_default();
    change(&sources.personal, |was| with(was, &[section], key, &to.into()).map(Some)).map(|_| ())
}

/// sessiond's words, cut to what can be shown.
fn shown(words: &str) -> String {
    words.chars().filter(|c| !c.is_control()).take(WORDS_MOST).collect()
}

pub(crate) fn answer(socket: &Path, line: &str, what: Text) -> Result<String, Text> {
    match Answer::decode(&session::line(socket, line, what.clone())?) {
        Answer::Done(words) => Ok(shown(&words)),
        Answer::Refused(why) => {
            Err(t!("session-refused", what = what, why = Text::data(&shown(&why))))
        }
    }
}

/// Asks for the power mode, or to change it: the answer to `power-mode` is a
/// line of JSON.
fn power(socket: &Path, line: &str) -> Result<Now, Text> {
    let what = t!("power-mode");
    let said = session::line(socket, line, what.clone())?;
    let json = said.strip_prefix("ok ").unwrap_or(&said).trim();
    if let Ok(now) = serde_json::from_str::<Now>(json) {
        return Ok(now);
    }
    match Answer::decode(&said) {
        // Done, which says nothing of the mode: ask for it.
        Answer::Done(_) if line != "power-mode" => power(socket, "power-mode"),
        Answer::Done(_) => Err(t!("session-closed", what = what)),
        Answer::Refused(why) => {
            Err(t!("session-refused", what = what, why = Text::data(&shown(&why))))
        }
    }
}

/// What the volumes `names` hold, which may take a while of a slow stick.
fn rooms(mounts: &Path, names: Vec<String>) -> BTreeMap<String, Room> {
    let room = |name: String| {
        // A name is one folder of the mounts.
        if name.contains('/') || name == ".." {
            return None;
        }
        let found = sysapi::fs::statvfs(&mounts.join(&name)).ok()?;
        let bytes = |blocks: u64| blocks.saturating_mul(found.f_frsize as u64);
        Some((name, (bytes(found.f_bavail as u64), bytes(found.f_blocks as u64))))
    };
    names.into_iter().filter_map(room).collect()
}

/// Tells the model each time a file of `watched` changed, until there is no
/// model or nothing to wait on.
fn tell(mut watched: Watched, sender: &Sender<QuickCommand>) {
    loop {
        let left =
            watched.due().map(|due| Duration::from_nanos(due.saturating_sub(monotonic_ns())));
        let Some(fd) = watched.waited_on() else { return };
        match poll(&mut [PollFd::new(fd.as_fd(), libc::POLLIN)], left) {
            Err(why) if why.kind() != io::ErrorKind::Interrupted => return,
            _ => {}
        }
        if !watched.changed(monotonic_ns()).is_empty() && !sender.send(QuickCommand::Look) {
            return;
        }
    }
}

impl Model for Quick {
    type Command = QuickCommand;

    fn start(&self, cx: &mut ModelCx<Quick>) {
        cx.run_next(QuickCommand::Begin);
    }

    fn run(&mut self, command: QuickCommand, cx: &mut ModelCx<Quick>) {
        match command {
            QuickCommand::Begin => {
                self.look(cx);
                if self.follows {
                    let s = &self.sources;
                    let files = [
                        &s.sound,
                        &s.volumes,
                        &s.system,
                        &s.personal,
                        &s.desktop_system,
                        &s.desktop,
                    ];
                    let watched = Watched::new(files.map(PathBuf::as_path), []);
                    let sender = cx.sender();
                    let thread = thread::Builder::new().name("quick".into());
                    if let Err(why) = thread.spawn(move || tell(watched, &sender)) {
                        log::say(&format!("the sound and the volumes are not watched: {why}"));
                    }
                }
                cx.run_next(QuickCommand::ReadPower);
            }
            QuickCommand::ReadPower => {
                let socket = self.sources.sessiond.clone();
                cx.spawn_blocking(
                    move || power(&socket, "power-mode").ok(),
                    QuickCommand::PowerRead,
                );
            }
            QuickCommand::PowerRead(None) => {}
            QuickCommand::Look => self.look(cx),
            QuickCommand::Backlight => {
                let backlights = self.sources.backlights.clone();
                cx.spawn_blocking(move || brightness(&backlights), QuickCommand::Lit)
                    .latest("backlight");
            }
            QuickCommand::Lit(percent) => self.files.brightness = percent,
            QuickCommand::Files(files) => {
                let settings = std::mem::take(&mut self.files.settings);
                self.files = *files;
                // Those read before the last change was written would show it
                // undone for a moment.
                if self.writes.behind() {
                    self.files.settings = settings;
                } else {
                    self.follow_replaced(&settings);
                }
            }
            QuickCommand::Wrote(done) => {
                self.writes.writing = false;
                if let Err(why) = done {
                    self.refused(Asker::Settings, why, cx);
                }
                if self.writes.waiting.is_empty() {
                    self.look(cx);
                }
                self.next_write(cx);
            }
            QuickCommand::Opened => {
                self.unfolded = None;
                self.said.clear();
                self.look(cx);
                cx.run_next(QuickCommand::ReadPower);
            }
            QuickCommand::Volume(value) => {
                self.said.remove(&Asker::Sound);
                self.volume.held = Some(value.min(100));
                self.pace(Asker::Sound, cx);
            }
            QuickCommand::Step(by) => {
                if let Some((percent, _)) = self.sound() {
                    let value = percent.saturating_add_signed(by).min(100);
                    cx.run_next(QuickCommand::Volume(value));
                }
            }
            QuickCommand::Brightness(value) => {
                self.said.remove(&Asker::Brightness);
                self.brightness.held = Some(value.min(100));
                self.pace(Asker::Brightness, cx);
            }
            QuickCommand::Set(asker, heard) => self.set(asker, heard, cx),
            QuickCommand::Mute => {
                let muted = self.sound().is_some_and(|(_, muted)| muted);
                let word = if muted { "volume unmute" } else { "volume mute" };
                self.ask(Asker::Sound, word.into(), t!("sound-volume"), cx);
            }
            QuickCommand::Output(name) => {
                // A name from the file cannot begin another request.
                if !name.contains(char::is_control) {
                    let line = format!("volume output {name}");
                    self.ask(Asker::Sound, line, t!("sound-volume"), cx);
                }
            }
            QuickCommand::Flip(switch, on) => self.flip(switch, on, cx),
            QuickCommand::On(Tile::Night, on) => {
                cx.run_next(QuickCommand::Flip(Switch::NightLight, on));
            }
            QuickCommand::On(Tile::Dark, on) => cx.run_next(QuickCommand::Dark(on)),
            QuickCommand::On(..) => {}
            QuickCommand::Warmth(warmth) => {
                if !self.refuses("tint.warmth", cx) {
                    self.files.settings.warmth = Some(warmth.value().into());
                    self.window_keys(vec![("tint.warmth", warmth.value().into())], cx);
                }
            }
            QuickCommand::Show(tile, shown) => self.tiles(
                |names| {
                    names.retain(|name| name != tile.key());
                    if shown {
                        names.push(tile.key().to_owned());
                    }
                },
                cx,
            ),
            QuickCommand::TakeOff(tile) => cx.run_next(QuickCommand::Show(tile, false)),
            QuickCommand::Move(tile, up) => {
                // Past the next that is a tile and, if it is the network or
                // the power mode, that the computer has.
                self.tiles(
                    |names| {
                        let Some(at) = names.iter().position(|name| name == tile.key()) else {
                            return;
                        };
                        let is_tile = |other: &usize| Tile::named(&names[*other]).is_some();
                        let to = if up {
                            (0..at).rev().find(is_tile)
                        } else {
                            (at + 1..names.len()).find(is_tile)
                        };
                        if let Some(to) = to {
                            names.swap(at, to);
                        }
                    },
                    cx,
                );
            }
            QuickCommand::WeekNumbers(on) => self.keep("clock", "week_numbers", on.into(), cx),
            QuickCommand::CopyDate(day) => {
                // The date is in the person's own way already.
                cx.copy(ClipboardData::text(english(&format::date(day, DateStyle::Full))));
            }
            QuickCommand::Uses(uses) => self.uses = uses,
            QuickCommand::Dark(dark) => {
                let theme = if dark { "dark" } else { "light" };
                if !self.refuses("look.theme", cx) {
                    self.window_keys(vec![("look.theme", theme.into())], cx);
                }
            }
            QuickCommand::NextMode => {
                if let Some(now) = self.power.as_ref().filter(|now| now.may_change)
                    && let Some(mode) = now.mode()
                {
                    cx.run_next(QuickCommand::Mode(mode.next()));
                }
            }
            QuickCommand::Mode(mode) => {
                self.said.remove(&Asker::Power);
                self.ask_power(format!("power-mode {}", mode.name()), cx);
            }
            QuickCommand::PowerIs(Ok(now)) | QuickCommand::PowerRead(Some(now)) => {
                self.power = Some(now);
            }
            QuickCommand::PowerIs(Err(why)) => self.refused(Asker::Power, why, cx),
            QuickCommand::Unfold(list) => {
                self.unfolded = list;
                match list {
                    Some(List::Power) => self.count_uses(cx),
                    Some(List::Network) => self.look(cx),
                    _ => {}
                }
            }
            QuickCommand::Volumes(screen, window) => {
                self.listed = Some((screen, window));
                self.look(cx);
                self.read_rooms(cx);
            }
            QuickCommand::ReadRooms => {
                self.look(cx);
                self.read_rooms(cx);
            }
            QuickCommand::Rooms(rooms) => self.rooms = rooms,
            QuickCommand::Answered(asker, heard) => {
                match heard {
                    Ok(words) if words.is_empty() => {}
                    Ok(words) => {
                        self.said.insert(asker, Text::data(&words));
                    }
                    // What was refused says why in sessiond's words, which
                    // for a volume name the program that holds it.
                    Err(why) => self.refused(asker, why, cx),
                }
                self.look(cx);
            }
        }
    }
}
