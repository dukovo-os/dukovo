// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person has set of the desktop (windowd.json(5), ADR 0722).
//!
//! Two files hold it: the system's, [`SYSTEM`], and the person's own,
//! [`PERSONAL`] in their home folder, which is laid over the system's
//! key by key. Neither has to be there. What a file has wrong is said
//! on the standard error, by the file's name and the key's, and the
//! value from before it stays: a mistake in one key costs that key
//! alone. The system's file may fix keys (`fixed`): the person's own are
//! then said and passed over, and what a key or a menu of the desktop's
//! turns on is not kept.
//!
//! windowd writes one thing itself: the person's choice, from a
//! window's menu, of whether an application may draw a part of its
//! title bars (ADR 0720). It goes into the person's file, where
//! everything else stays as it was. So does what a key of the
//! desktop's turned on or off ([`Choice`]), and what `desktop
//! --at-sign-in` keeps ([`at_sign_in`]). How a file is read, changed and
//! watched is the crate `settings-file`'s, which the Settings program
//! has too (ADR 1207); [`Files`] is the files of a window server that
//! runs.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aids::settings::Access;
use serde_json::{Map, Value, json};
use settings_file::desktop::{Switcher, Whose};
use settings_file::hours::{self, WallClock};
use settings_file::keys::DesktopKeys;
use settings_file::region::{Region, formats_of_session, is_tag, tag_of_locale};
use settings_file::windows::{PICTURE_FOLDER, fixed_keys, fixes, names_a_folder, takes};
use settings_file::{Reading, object_of, with};
use touchpad::{ClickMethod, PalmRule, ThreeFingerTap};
use window_frame::theme::{self, Chosen, Scheme};
use window_pointers::Colour;
use window_protocols::look::{Measurement, Temperature};

use crate::global_shortcuts::{self, Kept};
use crate::magnify::{self, LENS_BUILT, LENS_LEAST, PERCENT_LEAST, PERCENT_MOST};
use crate::mouse_keys;
use screen_colors::filter::Kind;

pub mod at_sign_in;
mod files;
#[cfg(test)]
mod known;
pub mod screens;
mod writer;

pub use files::{Files, OwnScreens, Written};
use screens::{Places, ScreensSet};
pub use writer::Edit;

/// The system's settings.
pub const SYSTEM: &str = "/system/settings/windowd.json";

/// The person's own, below their home folder.
pub const PERSONAL: &str = ".config/windowd.json";

/// How much faster or slower the pointer may be set: every motion
/// times 2 to this power.
const SPEED: RangeInclusive<f64> = -1.0..=1.0;

/// How far apart, in milliseconds, the two presses of a double click
/// may be set to be.
const DOUBLE_CLICK_MS: RangeInclusive<u32> = 100..=2000;

/// How long, in milliseconds, a key may be set to be held before it
/// repeats.
const REPEAT_DELAY_MS: RangeInclusive<u32> = 100..=2000;

/// How many times a second a held key may be set to repeat.
const REPEAT_RATE: RangeInclusive<u32> = 1..=100;

/// How many seconds a notification whose sender did not say how long
/// may be set to show.
const TIMEOUT_SECONDS: RangeInclusive<u32> = 1..=60;

/// Which applications may draw a part of their windows' title bars
/// (ADR 0720).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleBars {
    /// Whether an application with no entry of its own has the full
    /// title bar whatever it asks. Otherwise it decides.
    pub all_full: bool,
    /// The applications that have the full title bar whatever they ask.
    pub full: BTreeSet<String>,
    /// The applications that decide, whatever the others do.
    pub shared: BTreeSet<String>,
}

impl TitleBars {
    /// Whether the application `app` may share its windows' title
    /// bars. An application of no name has no entry.
    pub fn lets(&self, app: &str) -> bool {
        if self.full.contains(app) {
            return false;
        }
        self.shared.contains(app) || !self.all_full
    }

    /// Gives the application `app` an entry of its own, which lets it
    /// share its windows' title bars or does not.
    pub fn set(&mut self, app: &str, lets: bool) {
        let (to, from) = if lets {
            (&mut self.shared, &mut self.full)
        } else {
            (&mut self.full, &mut self.shared)
        };
        from.remove(app);
        to.insert(app.to_owned());
    }
}

/// The corner of a screen the notifications' banners stack from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    /// The top right corner.
    #[default]
    TopRight,
    /// The top left corner.
    TopLeft,
    /// The bottom right corner.
    BottomRight,
    /// The bottom left corner.
    BottomLeft,
}

impl Corner {
    /// The corner windowd.json(5) names `name`.
    fn named(name: &str) -> Option<Corner> {
        match name {
            "top-right" => Some(Corner::TopRight),
            "top-left" => Some(Corner::TopLeft),
            "bottom-right" => Some(Corner::BottomRight),
            "bottom-left" => Some(Corner::BottomLeft),
            _ => None,
        }
    }

    /// Whether the corner is at a screen's left edge.
    pub fn left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }

    /// Whether the corner is at a screen's bottom edge.
    pub fn bottom(self) -> bool {
        matches!(self, Corner::BottomRight | Corner::BottomLeft)
    }
}

/// What the person has set of notifications (ADR 0845).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notifications {
    /// The corner their banners stack from.
    pub position: Corner,
    /// How many seconds a banner shows whose sender did not say how
    /// long.
    pub timeout_seconds: u32,
}

impl Default for Notifications {
    fn default() -> Notifications {
        Notifications { position: Corner::TopRight, timeout_seconds: 5 }
    }
}

/// The theme that is built in, by its name.
pub const BUILT_IN: &str = "dukovo";

/// What the person has set of how the desktop looks (ADR 0870).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looks {
    /// The theme, by the name of its file.
    pub name: String,
    /// Which of the theme's schemes: dark, light or high contrast. With
    /// `by_time` it is the one that holds, which
    /// [`ByTime`](crate::by_time::ByTime) works out.
    pub scheme: Scheme,
    /// Whether the scheme is the light one or the dark one by the time of
    /// day.
    pub by_time: bool,
    /// The minute of the day, from 0 for midnight, at which it is then the
    /// light one (`look.light_from`).
    pub light_from: u16,
    /// The minute of the day at which it is the dark one
    /// (`look.dark_from`).
    pub dark_from: u16,
    /// The window colour, as written: one of the theme's names or
    /// `#RRGGBB`. Without one it is the colour the theme is designed
    /// in.
    pub colour: Option<String>,
    /// How much of the window colour the frames take, from 15 to 85.
    /// Without it, as much as the theme is designed with.
    pub intensity: Option<u8>,
    /// Whether what changes on the desktop changes at once, with
    /// nothing fading or moving on the way.
    pub still: bool,
    /// Whether the frames are of glass: what lies beneath one shows
    /// through it, blurred (ADR 0879).
    pub glass: bool,
    /// How large the bars, the menus and the words are (ADR 0888).
    pub size: theme::Size,
    /// Whether the frames are never of glass, and the programs are
    /// told that translucent surfaces are solid (ADR 1024).
    pub opaque: bool,
    /// Whether what goes away by itself stays longer.
    pub longer: bool,
    /// Whether Left and Right move the cursor through the text's order.
    pub logical_cursor: bool,
    /// The person's desktop style.
    pub style: Style,
}

/// The desktop styles (dukui design, section 15.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// The default: the taskbar at the bottom.
    #[default]
    Horizon,
    /// The taskbar at the top.
    Zenith,
    /// Windows tiled.
    Quadrant,
    /// The menus across the top of the screen.
    Meridian,
}

impl Style {
    /// The word for each of the four, as the settings file has them.
    pub const WORDS: [(&str, Style); 4] = [
        ("horizon", Style::Horizon),
        ("zenith", Style::Zenith),
        ("quadrant", Style::Quadrant),
        ("meridian", Style::Meridian),
    ];

    /// The style's word, which the programs are told it by.
    pub fn word(self) -> &'static str {
        Style::WORDS.iter().find(|(_, style)| *style == self).map_or("horizon", |(word, _)| word)
    }
}

impl Default for Looks {
    fn default() -> Looks {
        Looks {
            name: BUILT_IN.to_owned(),
            scheme: Scheme::Dark,
            by_time: false,
            light_from: hours::LIGHT_FROM,
            dark_from: hours::DARK_FROM,
            colour: None,
            intensity: None,
            still: false,
            glass: false,
            size: theme::Size::Normal,
            opaque: false,
            longer: false,
            logical_cursor: false,
            style: Style::Horizon,
        }
    }
}

impl Looks {
    /// The minutes of the day at which the scheme becomes the light one
    /// and the dark one, if it goes by the time of day.
    pub fn light_hours(&self) -> Option<(u16, u16)> {
        self.by_time.then_some((self.light_from, self.dark_from))
    }

    /// What is wrong of those times, if anything: both are the same.
    fn wrong(&self) -> Option<&'static str> {
        (self.light_from == self.dark_from).then_some(
            "`look.dark_from` is the time `look.light_from` is, so the theme \"by-time\" is \
             always the dark one",
        )
    }
}

/// What the person has set of their languages, formats and units
/// (ADR 1024), which every program is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    /// The languages the person prefers, as BCP 47 tags, the first
    /// they prefer most. Without any, those of the session they signed
    /// in to ([`Locale::following`]).
    pub languages: Vec<String>,
    /// The locale whose number and date formats the person has, as a
    /// BCP 47 tag: the one the file or the session names, and once the
    /// files are read, the one programs are told, with the extensions
    /// of the clock and the week
    /// ([`Formats::tag`](settings_file::region::Formats::tag)).
    pub formats: Option<String>,
    /// The system of measurement.
    pub measurement: Measurement,
    /// The temperature scale.
    pub temperature: Temperature,
    /// The language the person chose for an application, by its ID,
    /// which is that program's first.
    pub apps: BTreeMap<String, String>,
}

impl Default for Locale {
    fn default() -> Locale {
        Locale {
            languages: Vec::new(),
            formats: None,
            measurement: Measurement::Metric,
            temperature: Temperature::Celsius,
            apps: BTreeMap::new(),
        }
    }
}

/// The language the desktop is in where no setting and no session says
/// otherwise: the one the installer speaks.
pub const LANGUAGE_BUILT: &str = "en-US";

impl Locale {
    /// The locale with what the person left out as the session they
    /// signed in to has it: `get` reads its environment. Their
    /// languages are `LANGUAGE`'s, then the locale of `LC_ALL`,
    /// `LC_MESSAGES` and `LANG`; their formats `LC_ALL`, `LC_TIME`,
    /// `LC_NUMERIC` or `LANG`. The C locale is no language: where that
    /// is all there is, the languages are [`LANGUAGE_BUILT`] and there are
    /// no formats, which are then the country's.
    #[must_use]
    pub fn following(mut self, get: &dyn Fn(&str) -> Option<String>) -> Locale {
        if self.languages.is_empty() {
            let listed = get("LANGUAGE").unwrap_or_default();
            let listed = listed.split(':').filter_map(tag_of_locale);
            let mut own = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|name| get(name));
            let own = own.find_map(|value| tag_of_locale(&value));
            let mut languages: Vec<String> = Vec::new();
            for tag in listed.chain(own) {
                if !languages.contains(&tag) {
                    languages.push(tag);
                }
            }
            if languages.is_empty() {
                languages.push(LANGUAGE_BUILT.to_owned());
            }
            self.languages = languages;
        }
        if self.formats.is_none() {
            self.formats = formats_of_session(get);
        }
        self
    }

    /// The languages the program of the application `app` is told: the
    /// one the person chose for it first, if they did.
    pub fn languages_of(&self, app: Option<&str>) -> Vec<String> {
        let own = app.and_then(|app| self.apps.get(app));
        let others = self.languages.iter().filter(|tag| Some(*tag) != own);
        own.into_iter().chain(others).cloned().collect()
    }
}

/// The sizes a pointer may be set to, in points: its picture's width
/// and height on a screen that is not magnified.
const POINTER_SIZES: RangeInclusive<u32> = 24..=64;

/// What the person has set of how the pointer looks (ADR 0877).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerLooks {
    /// The set of pointers, by the name of its folder.
    pub set: String,
    /// How wide and high the pointer is, in points.
    pub size: u32,
    /// Its colour.
    pub colour: Colour,
}

impl Default for PointerLooks {
    fn default() -> PointerLooks {
        PointerLooks { set: window_pointers::BUILT_IN.to_owned(), size: 32, colour: Colour::White }
    }
}

/// How strong a color filter may be set to be, in hundredths.
const STRENGTHS: RangeInclusive<u32> = 0..=100;

/// What the person has set of the color filter (ADR 0887).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// The filter that is chosen.
    pub filter: Kind,
    /// How strong it is, from 0 to 100, for a filter that has a
    /// strength.
    pub strength: u8,
    /// Whether the chosen filter is on.
    pub on: bool,
}

impl Default for Colors {
    fn default() -> Colors {
        Colors { filter: Kind::None, strength: 100, on: true }
    }
}

/// How warm the tint may be set to be, from none to the warmest.
const WARMTHS: RangeInclusive<u32> = 0..=100;

/// What the person has set of the screen tint (ADR 1171).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    /// Whether the tint is on.
    pub on: bool,
    /// How warm it is, from 0 to 100.
    pub warmth: u8,
    /// The minute of the day, from 0 for midnight, that the tint begins
    /// at each day (`tint.from`).
    pub from: Option<u16>,
    /// The minute of the day it ends at (`tint.to`).
    pub to: Option<u16>,
}

impl Default for Tint {
    fn default() -> Tint {
        Tint { on: false, warmth: 50, from: None, to: None }
    }
}

impl Tint {
    /// The minutes of the day the tint begins and ends at, if it has
    /// hours. With only one of the two set it has none: it shows all
    /// day while it is on.
    pub fn hours(&self) -> Option<(u16, u16)> {
        Some((self.from?, self.to?))
    }

    /// What is wrong of the hours, if anything: one end without the
    /// other, or both at the same time.
    fn wrong(&self) -> Option<&'static str> {
        match (self.from, self.to) {
            (Some(from), Some(to)) if from == to => {
                Some("`tint.to` is the time `tint.from` is, so the tint never shows")
            }
            (Some(_), None) => Some("`tint.from` needs `tint.to` too, and is ignored without it"),
            (None, Some(_)) => Some("`tint.to` needs `tint.from` too, and is ignored without it"),
            _ => None,
        }
    }
}

/// The minute of the day that `value`, that of the key `key`, names.
fn time_of_day(reading: &mut Reading, key: &str, value: &Value) -> Option<u16> {
    let minute = value.as_str().and_then(hours::minute_of_day);
    if minute.is_none() {
        let not = format_args!("is {value}, not a time such as \"21:30\" (HH:MM, 24 hours)");
        reading.complain(key, not);
    }
    minute
}

/// How long slow keys may be set to wait, in milliseconds: the
/// consoles' range (accessibility.toml(5)).
const SLOW_DELAY_MS: RangeInclusive<u32> = 100..=2000;

/// How long they wait where neither a file of the desktop's nor the
/// consoles' says.
const SLOW_DELAY_BUILT_MS: u32 = 300;

/// How fast mouse keys may be set to move the pointer at the most, in
/// points a second.
const MOUSE_SPEED: RangeInclusive<u32> = mouse_keys::SPEED_LEAST..=mouse_keys::SPEED_MOST;

/// How long mouse keys may be set to take to reach that speed, in
/// milliseconds.
const MOUSE_RAMP_MS: RangeInclusive<u32> = 0..=mouse_keys::RAMP_MOST_MS;

/// What the person has set of the keyboard's aids (ADRs 0889 and
/// 0893). What no file says of sticky keys and slow keys is as the
/// consoles have it (accessibility.toml(5)), so that what a person
/// chose when the system was installed holds in the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// Whether sticky keys are on, if a file says.
    pub sticky: Option<bool>,
    /// Whether slow keys are on, if a file says.
    pub slow: Option<bool>,
    /// How long a key is held before it counts with slow keys, in
    /// milliseconds, if a file says.
    pub slow_delay_ms: Option<u32>,
    /// Whether the number pad moves the pointer.
    pub mouse: bool,
    /// The speed the pointer reaches then, in points a second.
    pub mouse_speed: u32,
    /// How long it takes to reach it, in milliseconds.
    pub mouse_ramp_ms: u32,
}

impl Default for Keys {
    fn default() -> Keys {
        Keys {
            sticky: None,
            slow: None,
            slow_delay_ms: None,
            mouse: false,
            mouse_speed: mouse_keys::SPEED_BUILT,
            mouse_ramp_ms: mouse_keys::RAMP_BUILT_MS,
        }
    }
}

impl Keys {
    /// These with what they leave open of sticky keys and slow keys as
    /// the `consoles` have it.
    #[must_use]
    pub fn following(self, consoles: &Access) -> Keys {
        let delay = u32::try_from(consoles.slow_delay.as_millis()).ok();
        Keys {
            sticky: self.sticky.or(Some(consoles.sticky)),
            slow: self.slow.or(Some(consoles.slow.is_some())),
            slow_delay_ms: self.slow_delay_ms.or(delay),
            ..self
        }
    }

    /// Whether sticky keys are on.
    pub fn sticky(&self) -> bool {
        self.sticky.unwrap_or(false)
    }

    /// How long a key is held before it counts, if slow keys are on.
    pub fn slow(&self) -> Option<Duration> {
        let delay = self.slow_delay_ms.unwrap_or(SLOW_DELAY_BUILT_MS);
        self.slow.unwrap_or(false).then(|| Duration::from_millis(u64::from(delay)))
    }
}

/// What the magnifier's view of the whole screen follows
/// (`magnifier.follow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follows {
    /// The pointer.
    pub pointer: bool,
    /// What has the keyboard.
    pub focus: bool,
    /// The text cursor.
    pub caret: bool,
    /// What the screen reader reads.
    pub reader: bool,
}

impl Follows {
    /// Everything.
    const ALL: Follows = Follows { pointer: true, focus: true, caret: true, reader: true };
    /// Nothing.
    const NONE: Follows = Follows { pointer: false, focus: false, caret: false, reader: false };
}

/// What the person has set of the magnifier (ADRs 0886 and 0894).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Magnifying {
    /// Whether it is on.
    pub on: bool,
    /// By how much it enlarges, in percent.
    pub percent: u32,
    /// By how many percent a press of its keys changes that.
    pub step: u32,
    /// What the whole screen's view follows.
    pub follow: Follows,
    /// How that view follows the pointer.
    pub pointer: magnify::Pointer,
    /// Whether what is enlarged is smoothed.
    pub smooth: bool,
    /// Whether it is a lens around the pointer, and not the whole
    /// screen.
    pub lens: bool,
    /// The lens's width and height, in points.
    pub lens_size: (u32, u32),
}

impl Default for Magnifying {
    fn default() -> Magnifying {
        Magnifying {
            on: false,
            percent: 200,
            step: 100,
            follow: Follows::ALL,
            pointer: magnify::Pointer::Edge,
            smooth: true,
            lens: false,
            lens_size: (LENS_BUILT.0 as u32, LENS_BUILT.1 as u32),
        }
    }
}

/// The most a side of the lens may be set to, in points: a lens is
/// never larger than its screen, whatever is set.
const LENS_MOST: u32 = 16384;

/// Whether `name` can be a theme's or a set of pointers': the name of
/// a file, of small letters, digits and hyphens.
fn names_a_theme(name: &str) -> bool {
    let plain = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit();
    name.len() <= 64
        && name.starts_with(plain)
        && name.chars().all(|letter| plain(letter) || letter == '-')
}

/// The most seconds a screen may stay unused before it locks: a day.
const LOCK_AFTER_SECONDS: RangeInclusive<u32> = 0..=86400;

/// When the touchpads are heard (`touchpad.enabled`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadsHeard {
    /// Always.
    #[default]
    On,
    /// Never: the pointer is a mouse's, or a pointing stick's.
    Off,
    /// While no mouse of USB or Bluetooth is plugged in. A pointing
    /// stick, and another pointer of the machine's own, is no such
    /// mouse.
    OffWithMouse,
}

/// What is set of the touchpads and the pointing sticks
/// (`touchpad.*`, `trackpoint.*`, ADR 1132).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pads {
    /// When the touchpads are heard.
    pub heard: PadsHeard,
    /// How a touchpad feels.
    pub touchpad: touchpad::Settings,
    /// How a pointing stick feels.
    pub stick: touchpad::stick::Settings,
    /// Whether the right button of a mouse is the main one
    /// (`pointer.main_button`). A touchpad's buttons and taps are as they
    /// are.
    pub right_is_main: bool,
}

/// What is set of when a screen session locks, which sessiond acts on
/// (`session.*`). A window server of a screen session sends it on the
/// link to sessiond; any other has no use for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locking {
    /// Seconds without input after which the screen locks; 0 for
    /// never.
    pub lock_after: u32,
    /// Whether closing the lid locks the screen.
    pub lock_on_lid: bool,
}

impl Default for Locking {
    fn default() -> Locking {
        Locking { lock_after: 300, lock_on_lid: true }
    }
}

/// What the pointer that is pushed into a corner of a screen does
/// ([`crate::hot_corner`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerDoes {
    /// Nothing.
    #[default]
    Nothing,
    /// Shows every window side by side, as Super+W.
    Spread,
    /// Shows every desktop, as Super+Tab.
    Overview,
    /// Clears the desktop and brings the windows back, as Super+D.
    Clear,
}

impl CornerDoes {
    /// The word for each, as the file has them.
    const WORDS: [(&str, CornerDoes); 4] = [
        ("off", CornerDoes::Nothing),
        ("spread", CornerDoes::Spread),
        ("overview", CornerDoes::Overview),
        ("desktop", CornerDoes::Clear),
    ];
}

/// What the person has set.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Which applications may draw a part of their title bars.
    pub title_bars: TitleBars,
    /// How much faster or slower than as built the pointer moves:
    /// every motion of a mouse times 2 to this power.
    pub pointer_speed: f64,
    /// How far apart the two presses of a double click may be, in
    /// milliseconds.
    pub double_click_ms: u32,
    /// How long a key is held before it repeats, in milliseconds.
    pub repeat_delay_ms: u32,
    /// How many times a second it repeats then.
    pub repeat_rate: u32,
    /// What is set of the screens (ADR 0725).
    pub screens: ScreensSet,
    /// What is set of notifications.
    pub notifications: Notifications,
    /// What is set of how the desktop looks.
    pub look: Looks,
    /// What is set of the person's languages, formats and units.
    pub locale: Locale,
    /// What is set of how the person writes the time and the date.
    pub region: Region,
    /// What is set of how the pointer looks.
    pub pointer: PointerLooks,
    /// Whether a middle click pastes what was selected, through the
    /// primary selection (ADR 1092).
    pub middle_click_paste: bool,
    /// Whether Ctrl pressed and let go alone shows where the pointer is
    /// (ADR 1172).
    pub locate_pointer: bool,
    /// The folder pictures of the screen are saved in, from `/` or, with
    /// `~/`, from the person's home folder (ADR 1211).
    pub picture_folder: String,
    /// Whether the pointer is in those pictures.
    pub picture_pointer: bool,
    /// Whether a window has its shadow in the picture of it.
    pub picture_shadow: bool,
    /// Whether the frame around a part stays until Enter once it is drawn.
    pub picture_stays: bool,
    /// Whether the bar opens with what the last picture was of, and not with
    /// an area each time.
    pub picture_as_last: bool,
    /// Whether a box shows around what the screen reader reads
    /// (ADR 0883).
    pub reader_mark: bool,
    /// What is set of the color filter.
    pub colors: Colors,
    /// What is set of the screen tint.
    pub tint: Tint,
    /// The clock on the wall, in the computer's time zone, which the hours
    /// of the tint and of the theme go by. It is no setting of a file's.
    pub wall_clock: WallClock,
    /// What is set of the magnifier.
    pub magnifier: Magnifying,
    /// What is set of the keyboard's aids.
    pub keys: Keys,
    /// What is set of the desktop's keys.
    pub desktop_keys: DesktopKeys,
    /// What is set of when the screen locks.
    pub session: Locking,
    /// Whether the layouts come down at the top of a screen while a
    /// window is dragged there ([`crate::snap_bar`]).
    pub snap_bar: bool,
    /// Whether a window that is shaken has the others minimized
    /// ([`crate::shake`]).
    pub shake: bool,
    /// Whether the pointer resting on a maximize button opens the layouts
    /// ([`crate::picker`]).
    pub picker: bool,
    /// Whether the other windows are offered for the free zones after a snap
    /// ([`crate::offers`]).
    pub assist: bool,
    /// Whether windows that are snapped side by side are a group.
    pub groups: bool,
    /// What the corner of a screen does.
    pub corner: CornerDoes,
    /// Whether every screen goes to its desktop of the same place when one
    /// does.
    pub desktops_together: bool,
    /// Whether the desktops, and which of them a window is on, are kept for
    /// the next sign-in ([`crate::places`]).
    pub keep_desktops: bool,
    /// Which windows Alt+Tab goes through: all that windowd follows of
    /// desktop.json(5), since a quick Alt+Tab is its own to do ([`Files`]).
    pub switcher: Switcher,
    /// The applications whose windows' contents show in no preview.
    pub hidden_previews: BTreeSet<String>,
    /// The applications whose windows are in nothing that an app records or
    /// shares.
    pub kept_out: BTreeSet<String>,
    /// Whether the desktop has its shell: the program that shows the
    /// taskbar, the Super menu and the wallpaper.
    pub shell: bool,
    /// What is set of the touchpads and the pointing sticks.
    pub pads: Pads,
    /// The shortcuts that work from anywhere that the person allowed
    /// or refused, by bundle ID and command ID.
    pub global_shortcuts: Kept,
    /// The keys and the groups of keys that the system's file alone sets,
    /// such as `session.lock_after`.
    pub fixed: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            title_bars: TitleBars::default(),
            pointer_speed: 0.0,
            double_click_ms: 500,
            repeat_delay_ms: 250,
            repeat_rate: 30,
            screens: ScreensSet::default(),
            notifications: Notifications::default(),
            look: Looks::default(),
            locale: Locale::default(),
            region: Region::default(),
            pointer: PointerLooks::default(),
            middle_click_paste: false,
            locate_pointer: false,
            picture_folder: PICTURE_FOLDER.to_owned(),
            picture_pointer: false,
            picture_shadow: false,
            picture_stays: false,
            picture_as_last: false,
            reader_mark: true,
            colors: Colors::default(),
            tint: Tint::default(),
            wall_clock: WallClock::default(),
            magnifier: Magnifying::default(),
            keys: Keys::default(),
            desktop_keys: DesktopKeys::default(),
            session: Locking::default(),
            snap_bar: true,
            shake: false,
            picker: true,
            assist: true,
            groups: true,
            corner: CornerDoes::Nothing,
            desktops_together: false,
            keep_desktops: true,
            switcher: Switcher::default(),
            hidden_previews: BTreeSet::new(),
            kept_out: BTreeSet::new(),
            shell: true,
            pads: Pads::default(),
            global_shortcuts: Kept::new(),
            fixed: BTreeSet::new(),
        }
    }
}

/// `value`, which is to be a list of what the magnifier follows.
fn follows(reading: &mut Reading<'_>, key: &str, value: &Value) -> Option<Follows> {
    let Some(list) = value.as_array() else {
        reading.complain(key, "is not a list");
        return None;
    };
    let mut follows = Follows::NONE;
    for entry in list {
        match entry.as_str() {
            Some("pointer") => follows.pointer = true,
            Some("focus") => follows.focus = true,
            Some("caret") => follows.caret = true,
            Some("reader") => follows.reader = true,
            _ => reading.complain(
                key,
                format_args!("has {entry}, not \"pointer\", \"focus\", \"caret\" or \"reader\""),
            ),
        }
    }
    Some(follows)
}

/// `value`, which is to be the lens's width and height.
fn lens(reading: &mut Reading<'_>, key: &str, value: &Value) -> Option<(u32, u32)> {
    let side = |side: &Value, least: f64| {
        let side = side.as_u64().and_then(|side| u32::try_from(side).ok());
        side.filter(|side| (least as u32..=LENS_MOST).contains(side))
    };
    let size = match value.as_array().map(Vec::as_slice) {
        Some([width, height]) => side(width, LENS_LEAST.0).zip(side(height, LENS_LEAST.1)),
        _ => None,
    };
    if size.is_none() {
        let (wide, high) = (LENS_LEAST.0 as u32, LENS_LEAST.1 as u32);
        reading.complain(
            key,
            format_args!(
                "is {value}, not a width and a height in whole numbers, {wide} by {high} at \
                 the least"
            ),
        );
    }
    size
}

/// `value`, which is to be a list of BCP 47 tags.
fn tags(reading: &mut Reading<'_>, key: &str, value: &Value) -> Option<Vec<String>> {
    let Some(list) = value.as_array() else {
        reading.complain(key, format_args!("is {value}, not a list of BCP 47 tags"));
        return None;
    };
    let mut tags = Vec::new();
    for entry in list {
        match entry.as_str().filter(|tag| is_tag(tag)) {
            Some(tag) => tags.push(tag.to_owned()),
            None => reading.complain(key, format_args!("has {entry}, which is not a BCP 47 tag")),
        }
    }
    Some(tags)
}

/// `value`, which is to be an object of applications' IDs and the
/// tag of the language chosen for each, which is laid over `apps`.
fn app_languages(
    reading: &mut Reading<'_>,
    key: &str,
    value: &Value,
    apps: &mut BTreeMap<String, String>,
) {
    let Some(chosen) = reading.object(key, value) else { return };
    for (app, tag) in chosen {
        match tag.as_str().filter(|tag| is_tag(tag)) {
            Some(tag) => {
                apps.insert(app.clone(), tag.to_owned());
            }
            None => reading
                .complain(&format!("{key}.{app}"), format_args!("is {tag}, not a BCP 47 tag")),
        }
    }
}

/// `value`, which is to be an object of applications' IDs and, for each,
/// whether something holds of its windows, which is laid over `apps`.
fn apps_that(reading: &mut Reading<'_>, key: &str, value: &Value, apps: &mut BTreeSet<String>) {
    let Some(chosen) = reading.object(key, value) else { return };
    for (app, hides) in chosen {
        match reading.flag(&format!("{key}.{app}"), hides) {
            Some(true) => {
                apps.insert(app.clone());
            }
            Some(false) => {
                apps.remove(app);
            }
            None => {}
        }
    }
}

/// `value`, which is to be an object of bundles' IDs and, for
/// each, an object of commands' IDs and the key the person chose
/// for the command, or no text for a shortcut they did not allow,
/// which is laid over `kept`.
fn lay_global_shortcuts(reading: &mut Reading<'_>, value: &Value, kept: &mut Kept) {
    let Some(bundles) = reading.object(global_shortcuts::GROUP, value) else { return };
    for (bundle, value) in bundles {
        let key = format!("{}.{bundle}", global_shortcuts::GROUP);
        let Some(commands) = reading.object(&key, value) else { continue };
        for (command, value) in commands {
            let key = format!("{key}.{command}");
            match value.as_str().filter(|text| text.is_empty() || global_shortcuts::is_key(text)) {
                Some(text) => {
                    kept.entry(bundle.clone())
                        .or_default()
                        .insert(command.clone(), text.to_owned());
                }
                None => reading.complain(
                    &key,
                    format_args!("is {value}, not a key such as \"Ctrl+Alt+Space\" or \"\""),
                ),
            }
        }
    }
}

/// `value`, which is to be a list of applications' names.
fn names(reading: &mut Reading<'_>, key: &str, value: &Value) -> Vec<String> {
    let Some(list) = value.as_array() else {
        reading.complain(key, "is not a list of applications' names");
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in list {
        match entry.as_str() {
            Some(name) if !name.is_empty() => names.push(name.to_owned()),
            _ => reading.complain(key, format_args!("has {entry}, which is not a name")),
        }
    }
    names
}

impl Settings {
    /// Takes `fixed` out of `root`, the keys of the file `whose`, and out
    /// of the person's each key that the system's file fixes, which is
    /// said in `reading`.
    fn settle_fixed(
        &mut self,
        reading: &mut Reading<'_>,
        root: &mut Map<String, Value>,
        whose: Whose,
    ) {
        let list = root.remove("fixed");
        if whose == Whose::System {
            self.fixed.extend(list.iter().flat_map(|list| fixed_keys(reading, list)));
            return;
        }
        if list.is_some() {
            reading.complain("fixed", format_args!("counts in {SYSTEM} alone"));
        }
        let mut may_set = |key: &str| {
            let fixed = fixes(&self.fixed, key);
            if fixed {
                reading
                    .complain(key, format_args!("is fixed in {SYSTEM}, and stays as it is there"));
            }
            !fixed
        };
        root.retain(|key, value| {
            // The groups that are fixed as one, and those with a key that is.
            may_set(key) && {
                if let Some(group) = value.as_object_mut().filter(|_| takes(key).is_none()) {
                    group.retain(|within, _| may_set(&format!("{key}.{within}")));
                }
                true
            }
        });
    }

    /// Lays the settings of `text`, the JSON of the file `file`, over
    /// these: `whose` says if it is the system's file or the person's.
    /// Returns what is wrong in the text, a line for each thing; a key
    /// that is wrong stays as it was, and so does one that is fixed.
    pub fn lay(&mut self, file: &str, text: &str, whose: Whose) -> Vec<String> {
        let mut root = match object_of(file, text) {
            Ok(root) => root,
            Err(why) => return vec![why],
        };
        let mut reading = Reading::new(file);
        self.settle_fixed(&mut reading, &mut root, whose);
        let clashes = self.desktop_keys.table().1;
        for (key, value) in &root {
            match key.as_str() {
                "screens" => {
                    self.screens.lay_screens(&mut reading, value);
                    continue;
                }
                "layouts" => {
                    self.screens.lay_layouts(&mut reading, value);
                    continue;
                }
                global_shortcuts::GROUP => {
                    lay_global_shortcuts(&mut reading, value, &mut self.global_shortcuts);
                    continue;
                }
                // `desktop --signed-in` reads it, from the person's
                // own file; here it is only looked over.
                at_sign_in::KEY => {
                    if let Err(why) = at_sign_in::words(value) {
                        reading.note(why);
                    }
                    continue;
                }
                "picture_folder" => {
                    match value.as_str().filter(|folder| names_a_folder(folder)) {
                        Some(folder) => folder.clone_into(&mut self.picture_folder),
                        None => reading.complain(
                            key,
                            format_args!("is {value}, not a folder's path from \"/\" or \"~/\""),
                        ),
                    }
                    continue;
                }
                "picture_pointer" | "picture_shadow" | "picture_stays" | "picture_as_last" => {
                    let set = match key.as_str() {
                        "picture_pointer" => &mut self.picture_pointer,
                        "picture_shadow" => &mut self.picture_shadow,
                        "picture_stays" => &mut self.picture_stays,
                        _ => &mut self.picture_as_last,
                    };
                    *set = reading.flag(key, value).unwrap_or(*set);
                    continue;
                }
                "region" => {
                    self.region.lay(&mut reading, key, value);
                    continue;
                }
                _ => {}
            }
            let name = |within: &str| format!("{key}.{within}");
            let Some(group) = reading.object(key, value) else { continue };
            for (within, value) in group {
                let key = name(within);
                // notifyd(8) has do not disturb. A file that still says it
                // is not wrong.
                if key == "notifications.do_not_disturb" {
                    continue;
                }
                if takes(&key).is_none() {
                    reading.complain(&key, "is not a setting windowd knows");
                    continue;
                }
                match key.as_str() {
                    "windows.snap_bar" => {
                        let shows = reading.flag(&key, value);
                        self.snap_bar = shows.unwrap_or(self.snap_bar);
                    }
                    "windows.shake" => {
                        let shakes = reading.flag(&key, value);
                        self.shake = shakes.unwrap_or(self.shake);
                    }
                    "windows.picker" => {
                        let opens = reading.flag(&key, value);
                        self.picker = opens.unwrap_or(self.picker);
                    }
                    "windows.assist" => {
                        let offers = reading.flag(&key, value);
                        self.assist = offers.unwrap_or(self.assist);
                    }
                    "windows.groups" => {
                        let groups = reading.flag(&key, value);
                        self.groups = groups.unwrap_or(self.groups);
                    }
                    "windows.corner" => {
                        let does = reading.word(&key, value, &CornerDoes::WORDS);
                        self.corner = does.unwrap_or(self.corner);
                    }
                    "windows.desktops_together" => {
                        let together = reading.flag(&key, value);
                        self.desktops_together = together.unwrap_or(self.desktops_together);
                    }
                    "windows.keep_desktops" => {
                        let keeps = reading.flag(&key, value);
                        self.keep_desktops = keeps.unwrap_or(self.keep_desktops);
                    }
                    "previews.hidden" => {
                        apps_that(&mut reading, &key, value, &mut self.hidden_previews);
                    }
                    "capture.kept_out" => {
                        apps_that(&mut reading, &key, value, &mut self.kept_out);
                    }
                    "title_bars.apps" => match value.as_str() {
                        Some("decide") => self.title_bars.all_full = false,
                        Some("full") => self.title_bars.all_full = true,
                        _ => reading
                            .complain(&key, format_args!("is {value}, not \"decide\" or \"full\"")),
                    },
                    // The two lists are laid below, once the group's
                    // other keys are.
                    "title_bars.full" | "title_bars.shared" => {}
                    "pointer.speed" => {
                        let speed = reading.number(&key, value, &SPEED);
                        self.pointer_speed = speed.unwrap_or(self.pointer_speed);
                    }
                    "pointer.main_button" => {
                        let right = reading.word(&key, value, &[("left", false), ("right", true)]);
                        self.pads.right_is_main = right.unwrap_or(self.pads.right_is_main);
                    }
                    "pointer.double_click_ms" => {
                        let ms = reading.whole(&key, value, &DOUBLE_CLICK_MS);
                        self.double_click_ms = ms.unwrap_or(self.double_click_ms);
                    }
                    "pointer.set" => match value.as_str().filter(|name| names_a_theme(name)) {
                        Some(name) => name.clone_into(&mut self.pointer.set),
                        None => reading.complain(
                            &key,
                            format_args!(
                                "is {value}, not a set's name: small letters, digits and hyphens"
                            ),
                        ),
                    },
                    "pointer.size" => {
                        let size = reading.whole(&key, value, &POINTER_SIZES);
                        self.pointer.size = size.unwrap_or(self.pointer.size);
                    }
                    "pointer.color" => match value.as_str().and_then(Colour::named) {
                        Some(colour) => self.pointer.colour = colour,
                        None => reading.complain(
                            &key,
                            format_args!("is {value}, not \"white\", \"black\" or \"yellow\""),
                        ),
                    },
                    "keyboard.repeat_delay_ms" => {
                        let ms = reading.whole(&key, value, &REPEAT_DELAY_MS);
                        self.repeat_delay_ms = ms.unwrap_or(self.repeat_delay_ms);
                    }
                    "keyboard.repeat_rate" => {
                        let rate = reading.whole(&key, value, &REPEAT_RATE);
                        self.repeat_rate = rate.unwrap_or(self.repeat_rate);
                    }
                    "pointer.middle_click_paste" => {
                        let pastes = reading.flag(&key, value);
                        self.middle_click_paste = pastes.unwrap_or(self.middle_click_paste);
                    }
                    "pointer.locate" => {
                        let locates = reading.flag(&key, value);
                        self.locate_pointer = locates.unwrap_or(self.locate_pointer);
                    }
                    "reader.mark" => {
                        let shows = reading.flag(&key, value);
                        self.reader_mark = shows.unwrap_or(self.reader_mark);
                    }
                    "colors.filter" => match value.as_str().and_then(Kind::parse) {
                        Some(filter) => self.colors.filter = filter,
                        None => reading.complain(
                            &key,
                            format_args!(
                                "is {value}, not \"none\", \"inverted\", \"grayscale\", \
                                 \"inverted-grayscale\", \"red-green\", \
                                 \"red-green-weak-red\" or \"blue-yellow\""
                            ),
                        ),
                    },
                    "colors.strength" => {
                        if let Some(strength) = reading.whole(&key, value, &STRENGTHS) {
                            self.colors.strength = u8::try_from(strength).unwrap_or(100);
                        }
                    }
                    "colors.on" => {
                        let on = reading.flag(&key, value);
                        self.colors.on = on.unwrap_or(self.colors.on);
                    }
                    "tint.on" => {
                        let on = reading.flag(&key, value);
                        self.tint.on = on.unwrap_or(self.tint.on);
                    }
                    "tint.warmth" => {
                        if let Some(warmth) = reading.whole(&key, value, &WARMTHS) {
                            self.tint.warmth = u8::try_from(warmth).unwrap_or(100);
                        }
                    }
                    "tint.from" => {
                        self.tint.from = time_of_day(&mut reading, &key, value).or(self.tint.from);
                    }
                    "tint.to" => {
                        self.tint.to = time_of_day(&mut reading, &key, value).or(self.tint.to);
                    }
                    "session.lock_after" => {
                        let seconds = reading.whole(&key, value, &LOCK_AFTER_SECONDS);
                        self.session.lock_after = seconds.unwrap_or(self.session.lock_after);
                    }
                    "session.lock_on_lid" => {
                        let locks = reading.flag(&key, value);
                        self.session.lock_on_lid = locks.unwrap_or(self.session.lock_on_lid);
                    }
                    "session.shell" => {
                        self.shell = reading.flag(&key, value).unwrap_or(self.shell);
                    }
                    "touchpad.enabled" => {
                        let words = [
                            ("on", PadsHeard::On),
                            ("off", PadsHeard::Off),
                            ("off-with-mouse", PadsHeard::OffWithMouse),
                        ];
                        let heard = reading.word(&key, value, &words);
                        self.pads.heard = heard.unwrap_or(self.pads.heard);
                    }
                    "touchpad.speed" => {
                        let speed = reading.number(&key, value, &SPEED);
                        self.pads.touchpad.speed = speed.unwrap_or(self.pads.touchpad.speed);
                    }
                    "touchpad.tap" => {
                        let tap = reading.flag(&key, value);
                        self.pads.touchpad.tap = tap.unwrap_or(self.pads.touchpad.tap);
                    }
                    "touchpad.three_finger_tap" => {
                        let words =
                            [("middle", ThreeFingerTap::Middle), ("off", ThreeFingerTap::Off)];
                        let three = reading.word(&key, value, &words);
                        let set = &mut self.pads.touchpad.three_finger_tap;
                        *set = three.unwrap_or(*set);
                    }
                    "touchpad.tap_drag_lock" => {
                        let lock = reading.flag(&key, value);
                        let set = &mut self.pads.touchpad.tap_drag_lock;
                        *set = lock.unwrap_or(*set);
                    }
                    "touchpad.click" => {
                        let words = [
                            ("fingers", ClickMethod::Fingers),
                            ("areas", ClickMethod::Areas),
                            ("both", ClickMethod::Both),
                        ];
                        let click = reading.word(&key, value, &words);
                        self.pads.touchpad.click = click.unwrap_or(self.pads.touchpad.click);
                    }
                    "touchpad.scroll_speed" => {
                        let speed = reading.number(&key, value, &SPEED);
                        let set = &mut self.pads.touchpad.scroll_speed;
                        *set = speed.unwrap_or(*set);
                    }
                    "touchpad.natural_scroll" => {
                        let natural = reading.flag(&key, value);
                        let set = &mut self.pads.touchpad.natural_scroll;
                        *set = natural.unwrap_or(*set);
                    }
                    "touchpad.palm" => {
                        let words = [
                            ("off", PalmRule::Off),
                            ("normal", PalmRule::Normal),
                            ("strict", PalmRule::Strict),
                        ];
                        let palm = reading.word(&key, value, &words);
                        self.pads.touchpad.palm = palm.unwrap_or(self.pads.touchpad.palm);
                    }
                    "touchpad.gestures" => {
                        let on = reading.flag(&key, value);
                        self.pads.touchpad.gestures = on.unwrap_or(self.pads.touchpad.gestures);
                    }
                    "trackpoint.speed" => {
                        let speed = reading.number(&key, value, &SPEED);
                        self.pads.stick.speed = speed.unwrap_or(self.pads.stick.speed);
                    }
                    "trackpoint.middle_scroll" => {
                        let scrolls = reading.flag(&key, value);
                        let set = &mut self.pads.stick.middle_scroll;
                        *set = scrolls.unwrap_or(*set);
                    }
                    "keyboard.sticky_keys" => {
                        self.keys.sticky = reading.flag(&key, value).or(self.keys.sticky);
                    }
                    "keyboard.slow_keys" => {
                        self.keys.slow = reading.flag(&key, value).or(self.keys.slow);
                    }
                    "keyboard.slow_keys_delay_ms" => {
                        let ms = reading.whole(&key, value, &SLOW_DELAY_MS);
                        self.keys.slow_delay_ms = ms.or(self.keys.slow_delay_ms);
                    }
                    "keyboard.mouse_keys" => {
                        let on = reading.flag(&key, value);
                        self.keys.mouse = on.unwrap_or(self.keys.mouse);
                    }
                    "keyboard.mouse_keys_speed" => {
                        let speed = reading.whole(&key, value, &MOUSE_SPEED);
                        self.keys.mouse_speed = speed.unwrap_or(self.keys.mouse_speed);
                    }
                    "keyboard.mouse_keys_ramp_ms" => {
                        let ms = reading.whole(&key, value, &MOUSE_RAMP_MS);
                        self.keys.mouse_ramp_ms = ms.unwrap_or(self.keys.mouse_ramp_ms);
                    }
                    "keys.changed" => {
                        self.desktop_keys.lay_changed(&mut reading, &key, value);
                    }
                    "keys.apps" => {
                        self.desktop_keys.lay_apps(&mut reading, &key, value);
                    }
                    "keys.own" => {
                        self.desktop_keys.lay_own(&mut reading, &key, value);
                    }
                    "magnifier.on" => {
                        let on = reading.flag(&key, value);
                        self.magnifier.on = on.unwrap_or(self.magnifier.on);
                    }
                    "magnifier.percent" => {
                        let percent = reading.whole(&key, value, &(PERCENT_LEAST..=PERCENT_MOST));
                        self.magnifier.percent = percent.unwrap_or(self.magnifier.percent);
                    }
                    "magnifier.step" => match value.as_u64() {
                        Some(step @ (25 | 50 | 100)) => self.magnifier.step = step as u32,
                        _ => reading.complain(&key, format_args!("is {value}, not 25, 50 or 100")),
                    },
                    "magnifier.follow" => {
                        let follows = follows(&mut reading, &key, value);
                        self.magnifier.follow = follows.unwrap_or(self.magnifier.follow);
                    }
                    "magnifier.pointer" => {
                        let words = [
                            ("edge", magnify::Pointer::Edge),
                            ("centered", magnify::Pointer::Centered),
                        ];
                        let how = reading.word(&key, value, &words);
                        self.magnifier.pointer = how.unwrap_or(self.magnifier.pointer);
                    }
                    "magnifier.smooth" => {
                        let smooth = reading.flag(&key, value);
                        self.magnifier.smooth = smooth.unwrap_or(self.magnifier.smooth);
                    }
                    "magnifier.shape" => {
                        let lens = reading.word(&key, value, &[("screen", false), ("lens", true)]);
                        self.magnifier.lens = lens.unwrap_or(self.magnifier.lens);
                    }
                    "magnifier.lens" => {
                        let size = lens(&mut reading, &key, value);
                        self.magnifier.lens_size = size.unwrap_or(self.magnifier.lens_size);
                    }
                    "notifications.position" => match value.as_str().and_then(Corner::named) {
                        Some(corner) => self.notifications.position = corner,
                        None => reading.complain(
                            &key,
                            format_args!(
                                "is {value}, not \"top-right\", \"top-left\", \"bottom-right\" \
                                 or \"bottom-left\""
                            ),
                        ),
                    },
                    "notifications.timeout_seconds" => {
                        let seconds = reading.whole(&key, value, &TIMEOUT_SECONDS);
                        let set = &mut self.notifications.timeout_seconds;
                        *set = seconds.unwrap_or(*set);
                    }
                    "look.name" => match value.as_str().filter(|name| names_a_theme(name)) {
                        Some(name) => name.clone_into(&mut self.look.name),
                        None => reading.complain(
                            &key,
                            format_args!(
                                "is {value}, not a theme's name: small letters, digits and hyphens"
                            ),
                        ),
                    },
                    "look.theme" => match value.as_str() {
                        Some(hours::BY_TIME) => self.look.by_time = true,
                        word => match word.and_then(Scheme::named) {
                            Some(scheme) => {
                                (self.look.scheme, self.look.by_time) = (scheme, false);
                            }
                            None => reading.complain(
                                &key,
                                format_args!(
                                    "is {value}, not \"dark\", \"light\", \"high-contrast\" or \
                                     \"by-time\""
                                ),
                            ),
                        },
                    },
                    "look.light_from" => {
                        let from = time_of_day(&mut reading, &key, value);
                        self.look.light_from = from.unwrap_or(self.look.light_from);
                    }
                    "look.dark_from" => {
                        let from = time_of_day(&mut reading, &key, value);
                        self.look.dark_from = from.unwrap_or(self.look.dark_from);
                    }
                    // Whether the theme names the colour is known when
                    // the theme is read (windowd-theme(5)).
                    "look.color" => match value.as_str().filter(|name| !name.is_empty()) {
                        Some(colour) => self.look.colour = Some(colour.to_owned()),
                        None => reading.complain(
                            &key,
                            format_args!("is {value}, not a color's name or \"#RRGGBB\""),
                        ),
                    },
                    "look.intensity" => {
                        let (least, most) = Chosen::INTENSITIES;
                        let range = u32::from(least)..=u32::from(most);
                        if let Some(intensity) = reading.whole(&key, value, &range) {
                            self.look.intensity = u8::try_from(intensity).ok();
                        }
                    }
                    "look.frame" => match value.as_str() {
                        Some("basic") => self.look.glass = false,
                        Some("glass") => self.look.glass = true,
                        _ => reading
                            .complain(&key, format_args!("is {value}, not \"basic\" or \"glass\"")),
                    },
                    "look.size" => {
                        if let Some(size) = reading.word(&key, value, &theme::Size::WORDS) {
                            self.look.size = size;
                        }
                    }
                    "look.motion" => match value.as_str() {
                        Some("full") => self.look.still = false,
                        Some("reduced") => self.look.still = true,
                        _ => reading.complain(
                            &key,
                            format_args!("is {value}, not \"full\" or \"reduced\""),
                        ),
                    },
                    "look.transparency" => match value.as_str() {
                        Some("full") => self.look.opaque = false,
                        Some("reduced") => self.look.opaque = true,
                        _ => reading.complain(
                            &key,
                            format_args!("is {value}, not \"full\" or \"reduced\""),
                        ),
                    },
                    "look.time" => match value.as_str() {
                        Some("usual") => self.look.longer = false,
                        Some("longer") => self.look.longer = true,
                        _ => reading.complain(
                            &key,
                            format_args!("is {value}, not \"usual\" or \"longer\""),
                        ),
                    },
                    "look.cursor" => match value.as_str() {
                        Some("visual") => self.look.logical_cursor = false,
                        Some("logical") => self.look.logical_cursor = true,
                        _ => reading.complain(
                            &key,
                            format_args!("is {value}, not \"visual\" or \"logical\""),
                        ),
                    },
                    "look.style" => {
                        if let Some(style) = reading.word(&key, value, &Style::WORDS) {
                            self.look.style = style;
                        }
                    }
                    "locale.languages" => {
                        let tags = tags(&mut reading, &key, value);
                        self.locale.languages =
                            tags.unwrap_or_else(|| self.locale.languages.clone());
                    }
                    "locale.formats" => match value.as_str().filter(|tag| is_tag(tag)) {
                        Some(tag) => self.locale.formats = Some(tag.to_owned()),
                        None => {
                            reading.complain(&key, format_args!("is {value}, not a BCP 47 tag"));
                        }
                    },
                    "locale.measurement" => {
                        let words = [
                            ("metric", Measurement::Metric),
                            ("us", Measurement::Us),
                            ("uk", Measurement::Uk),
                        ];
                        let system = reading.word(&key, value, &words);
                        self.locale.measurement = system.unwrap_or(self.locale.measurement);
                    }
                    "locale.temperature" => {
                        let words = [
                            ("celsius", Temperature::Celsius),
                            ("fahrenheit", Temperature::Fahrenheit),
                        ];
                        let scale = reading.word(&key, value, &words);
                        self.locale.temperature = scale.unwrap_or(self.locale.temperature);
                    }
                    "locale.apps" => {
                        app_languages(&mut reading, &key, value, &mut self.locale.apps);
                    }
                    _ => reading.complain(&key, "is not a setting windowd knows"),
                }
            }
            if key == "title_bars" {
                // `full` last: an application in both lists of one
                // file has the full bar.
                let fixed = ["full", "shared"].map(|list| fixes(&self.fixed, &name(list)));
                for (list, lets) in [("shared", true), ("full", false)] {
                    let Some(value) = group.get(list) else { continue };
                    for app in names(&mut reading, &name(list), value) {
                        // An application stays in the list that is fixed.
                        let [full, shared] = [&self.title_bars.full, &self.title_bars.shared];
                        let stays =
                            fixed[0] && full.contains(&app) || fixed[1] && shared.contains(&app);
                        if whose == Whose::System || !stays {
                            self.title_bars.set(&app, lets);
                        }
                    }
                }
            }
        }
        for clash in self.desktop_keys.table().1 {
            // One that the files before had is not this one's.
            if !clashes.contains(&clash) {
                reading.note(clash);
            }
        }
        reading.into_wrong()
    }

    /// The settings of the system's file `system` with the person's
    /// `personal` laid over them, and what is wrong in the two. A file
    /// that is not there is not wrong. What they leave open of sticky keys
    /// and slow keys is as the consoles' file has it, whose mistakes
    /// consoled(8) says.
    pub fn read(system: &Path, personal: Option<&Path>) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        let files = [(Some(system), Whose::System), (personal, Whose::Person)];
        let texts = files.into_iter().filter_map(|(file, whose)| {
            let file = file?;
            let text = settings_file::read(file).transpose()?;
            Some((file.display().to_string(), whose, text))
        });
        let wrong = settings.lay_each(texts);
        settings.keys = settings.keys.following(&Access::read().0);
        (settings, wrong)
    }

    /// Lays the files `files`, each a name, whose it is and what reading it
    /// gave, over these settings one after another. Returns what is wrong
    /// in them. The hours of the tint and of the theme may have an end in
    /// each of two files, so what is wrong of them is said once all are
    /// laid, of the last file that set either end.
    fn lay_each(
        &mut self,
        files: impl IntoIterator<Item = (String, Whose, io::Result<String>)>,
    ) -> Vec<String> {
        let mut wrong = Vec::new();
        let (mut tint_in, mut theme_in) = (None, None);
        for (name, whose, text) in files {
            match text {
                Ok(text) => {
                    let tint = |of: &Settings| (of.tint.from, of.tint.to);
                    let theme = |of: &Settings| (of.look.light_from, of.look.dark_from);
                    let before = (tint(self), theme(self));
                    wrong.extend(self.lay(&name, &text, whose));
                    if tint(self) != before.0 {
                        tint_in = Some(name.clone());
                    }
                    if theme(self) != before.1 {
                        theme_in = Some(name);
                    }
                }
                Err(error) => wrong.push(format!("{name}: {error}")),
            }
        }
        let of_hours = [tint_in.zip(self.tint.wrong()), theme_in.zip(self.look.wrong())];
        for (file, what) in of_hours.into_iter().flatten() {
            wrong.push(format!("{file}: {what}"));
        }
        wrong
    }
}

/// What was on at the sign-in, as sessiond says on the link of a screen
/// session (ADR 1120): the aids of the sign-in's accessibility menu that
/// the window server has a switch for. The screen reader's is the
/// desktop's own, which `Session` wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SignIn {
    /// `sticky-keys`.
    pub sticky_keys: bool,
    /// `magnifier`.
    pub magnifier: bool,
    /// `high-contrast`.
    pub high_contrast: bool,
    /// `larger-text`.
    pub larger_text: bool,
}

impl SignIn {
    /// Turns on in `settings` what was on at the sign-in, except what
    /// the person's own settings file, whose text is `personal`, sets
    /// itself, and what the system's fixes: what a person set is theirs,
    /// and what an administrator fixed is so for everyone, whatever the
    /// sign-in had.
    pub fn lay(self, settings: &mut Settings, personal: Option<&str>) {
        let root = personal.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let fixed = &settings.fixed;
        let sets = |group: &str, key: &str| {
            fixes(fixed, &format!("{group}.{key}"))
                || root.as_ref().and_then(|root| root.get(group)?.get(key)).is_some()
        };
        let sets_sticky = sets("keyboard", "sticky_keys");
        let sets_magnifier = sets("magnifier", "on");
        let (sets_theme, sets_size) = (sets("look", "theme"), sets("look", "size"));
        if self.sticky_keys && !sets_sticky {
            settings.keys.sticky = Some(true);
        }
        if self.magnifier && !sets_magnifier {
            settings.magnifier.on = true;
        }
        if self.high_contrast && !sets_theme {
            (settings.look.scheme, settings.look.by_time) = (Scheme::HighContrast, false);
        }
        if self.larger_text && !sets_size {
            settings.look.size = theme::Size::Larger;
        }
    }
}

/// The person's settings file, if the environment says where their
/// home folder is.
pub fn personal() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(Path::new(&home).join(PERSONAL))
}

/// The text of a settings file that had `text`, or was not there, once
/// the application `app` has an entry of its own in it that lets it
/// share its windows' title bars or does not. Everything else in the
/// file stays as it was written.
///
/// # Errors
///
/// Why the entry cannot be put into the text: the text is not what a
/// settings file is, and is not to be written over.
pub fn with_app(text: Option<&str>, app: &str, lets: bool) -> Result<String, String> {
    let root = text.and_then(|text| serde_json::from_str::<Value>(text).ok());
    let mut after = text.map(str::to_owned);
    for (list, has) in [("full", !lets), ("shared", lets)] {
        let mut names = match root.as_ref().and_then(|root| root.get("title_bars")?.get(list)) {
            Some(Value::Array(names)) => names.clone(),
            Some(_) => return Err(format!("`title_bars.{list}` is not a list")),
            None if has => Vec::new(),
            None => continue,
        };
        names.retain(|name| name.as_str() != Some(app));
        if has {
            names.push(Value::String(app.to_owned()));
        }
        after = Some(with(after.as_deref(), &["title_bars"], list, &Value::Array(names))?);
    }
    // One of the two lists has the application, so there is a text.
    Ok(after.unwrap_or_default())
}

/// A setting a key of the desktop's changed, which windowd keeps in
/// the person's file for the next start.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The group of settings the setting is in, as `colors`.
    pub group: &'static str,
    /// The entry of the group it is in, where a group is of entries:
    /// a screen's name in `screens`.
    pub entry: Option<String>,
    /// Its key in the group or in the entry, as `on`; a command's ID in
    /// the entries of `global_shortcuts`.
    pub key: String,
    /// What it is now.
    pub value: Value,
    /// The layout of the screens that goes with it, for a scale that would
    /// have them overlap or stand apart in the one there was.
    pub layout: Option<Places>,
}

impl Choice {
    /// The setting `key` of `group` is `value` now.
    pub fn of(group: &'static str, key: &'static str, value: impl Into<Value>) -> Choice {
        Choice { group, entry: None, key: key.to_owned(), value: value.into(), layout: None }
    }

    /// The setting's name, as a mistake in it is named.
    pub fn name(&self) -> String {
        match &self.entry {
            None => format!("{}.{}", self.group, self.key),
            Some(entry) => format!("{}.{entry}.{}", self.group, self.key),
        }
    }
}

/// The text of a settings file that had `text`, or was not there, once
/// it has `choice`. Everything else in the file stays as it was written.
///
/// # Errors
///
/// Why the setting cannot be put into the text: the text is not what a
/// settings file is, and is not to be written over.
pub fn with_choice(text: Option<&str>, choice: &Choice) -> Result<String, String> {
    let within: Vec<&str> = [choice.group].into_iter().chain(choice.entry.as_deref()).collect();
    let after = with(text, &within, &choice.key, &choice.value)?;
    match &choice.layout {
        Some(layout) => with_layout(&after, layout),
        None => Ok(after),
    }
}

/// The text of a settings file that had `text` once `layouts` has `layout`,
/// in the place of the one for the same screens if it has one.
fn with_layout(text: &str, layout: &Places) -> Result<String, String> {
    let root: Value = serde_json::from_str(text).unwrap_or_default();
    let mut layouts = match root.get("layouts") {
        Some(Value::Array(layouts)) => layouts.clone(),
        Some(_) => return Err("`layouts` is not a list".to_owned()),
        None => Vec::new(),
    };
    let is_for_them = |entry: &&mut Value| {
        let screens = entry.get("screens").and_then(Value::as_object);
        screens.is_some_and(|screens| {
            screens.len() == layout.len() && layout.keys().all(|key| screens.contains_key(key))
        })
    };
    let new = json!({ "screens": layout });
    // Of two for the same screens the last is in use.
    match layouts.iter_mut().rev().find(is_for_them) {
        Some(entry) => *entry = new,
        None => layouts.push(new),
    }
    with(Some(text), &[], "layouts", &Value::Array(layouts))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use settings_file::change;
    use settings_file::region::{Day, Hours};
    use settings_file::windows::Takes;

    use super::*;

    fn laid(texts: &[&str]) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        let files = [("system", Whose::System), ("personal", Whose::Person)];
        let files = files
            .into_iter()
            .zip(texts)
            .map(|((name, whose), text)| (name.to_owned(), whose, Ok((*text).to_owned())));
        let wrong = settings.lay_each(files);
        (settings, wrong)
    }

    #[test]
    fn keys_that_two_are_to_have_are_the_first_one_s_and_are_said_of_the_file_that_gave_them() {
        let mut settings = Settings::default();
        let system = r#"{"keys": {"changed": {"lock": "Super+D"}}}"#;
        let personal = r#"{"keys": {"own": [{"keys": "Super+D", "launcher": "terminal"},
            {"keys": "Super+F9", "launcher": "help"}]}}"#;
        assert_eq!(
            settings.lay("system", system, Whose::System),
            ["system: `keys.changed.lock` is \"Super+D\", which `clear` has"]
        );
        assert_eq!(
            settings.lay("personal", personal, Whose::Person),
            ["personal: `keys.own` has \"Super+D\", which `clear` has"]
        );
        let (table, _) = settings.desktop_keys.table();
        assert_eq!(table.shown("lock"), None);
        let own = table.holder(desktop_keys::Keys::read("Super+F9").unwrap()).unwrap();
        assert_eq!((own.row, own.number), (None, 2));
    }

    #[test]
    fn what_was_on_at_the_sign_in_is_on_unless_the_person_s_own_file_sets_it() {
        let everything =
            SignIn { sticky_keys: true, magnifier: true, high_contrast: true, larger_text: true };
        let mut settings = Settings::default();
        everything.lay(&mut settings, None);
        assert_eq!(settings.keys.sticky, Some(true));
        assert!(settings.magnifier.on);
        assert_eq!(settings.look.scheme, Scheme::HighContrast);
        assert_eq!(settings.look.size, theme::Size::Larger);
        // Each key the person's file sets is theirs: no more is said of
        // it than that it is set, whatever it is set to.
        let own = r#"{ "keyboard": { "sticky_keys": false }, "magnifier": { "on": false },
                       "look": { "theme": "light", "size": "normal" } }"#;
        let mut settings = Settings::default();
        everything.lay(&mut settings, Some(own));
        assert_eq!(settings.keys.sticky, None);
        assert!(!settings.magnifier.on);
        assert_eq!(settings.look.scheme, Scheme::Dark);
        assert_eq!(settings.look.size, theme::Size::Normal);
        // A file that sets other keys of the groups leaves these open.
        let other = r#"{ "magnifier": { "percent": 300 }, "look": { "color": "duke" } }"#;
        let mut settings = Settings::default();
        everything.lay(&mut settings, Some(other));
        assert!(settings.magnifier.on);
        assert_eq!(settings.look.scheme, Scheme::HighContrast);
        // What was not on at the sign-in changes nothing.
        let mut settings = Settings::default();
        SignIn::default().lay(&mut settings, None);
        assert_eq!(settings, Settings::default());
    }

    /// `value` in a settings file, as the setting `key`.
    fn file_of(key: &str, value: &Value) -> String {
        let value = match key.split_once('.') {
            Some((group, within)) => json!({ group: { within: value } }),
            None => json!({ key: value }),
        };
        value.to_string()
    }

    /// What `settings` come to once what no file says is as built: the
    /// keys of the aids are then the consoles', and the intensity is the
    /// theme's.
    fn come_to(mut settings: Settings) -> Settings {
        settings.keys = settings.keys.following(&Access::default());
        settings.look.intensity = settings.look.intensity.or(Some(42));
        settings
    }

    #[test]
    fn each_key_of_the_table_is_as_built_and_takes_what_the_table_says_and_no_more() {
        let said = |key: &str, value: &Value| {
            let mut settings = Settings::default();
            let wrong = settings.lay("f", &file_of(key, value), Whose::Person);
            (come_to(settings), wrong)
        };
        for (key, takes) in settings_file::windows::KEYS {
            let accepted = |value: Value| {
                assert_eq!(said(key, &value).1, [""; 0], "{key}: {value}");
            };
            let refused = |value: Value| {
                let (settings, wrong) = said(key, &value);
                assert_eq!(wrong.len(), 1, "{key}: {value}");
                assert!(!wrong[0].ends_with("knows"), "{}", wrong[0]);
                assert_eq!(settings, come_to(Settings::default()), "{key}: {value}");
            };
            if *takes == Takes::Else {
                // Known, though not as this.
                refused(json!(-7));
                continue;
            }
            let (settings, wrong) = said(key, &takes.built());
            assert_eq!((settings, wrong), (come_to(Settings::default()), vec![]), "{key}");
            match *takes {
                Takes::Time(_) => {
                    accepted(json!("23:59"));
                    refused(json!("24:00"));
                }
                Takes::Folder(_) => {
                    accepted(json!("~/shots"));
                    accepted(json!("/shots"));
                    refused(json!("shots"));
                }
                Takes::Flag(built) => {
                    accepted(json!(!built));
                    refused(json!("yes"));
                }
                Takes::Word(words) => {
                    words.iter().for_each(|word| accepted(json!(word)));
                    refused(json!("no such word"));
                }
                Takes::Whole { range: (least, most), .. } => {
                    [least, most].into_iter().for_each(|end| accepted(json!(end)));
                    let past = [i64::from(least) - 1, i64::from(most) + 1];
                    past.into_iter().for_each(|past| refused(json!(past)));
                }
                Takes::Number { range: (least, most), .. } => {
                    [least, most].into_iter().for_each(|end| accepted(json!(end)));
                    let past = [least - 0.01, most + 0.01];
                    past.into_iter().for_each(|past| refused(json!(past)));
                }
                Takes::Else => {}
            }
        }
        // The reader has no key that the table has not.
        let (_, wrong) = said("look.later", &json!(1));
        assert_eq!(wrong, ["f: `look.later` is not a setting windowd knows"]);
    }

    #[test]
    fn a_key_the_system_fixes_is_said_and_passed_over_in_the_persons_file() {
        let system = r#"{"fixed": ["session.lock_after", "region", "look.theme", "sun"],
            "session": {"lock_after": 60}}"#;
        let personal = r#"{"session": {"lock_after": 0, "lock_on_lid": false},
            "region": {"hours": "12"}, "look": {"theme": "light"}, "fixed": ["pointer.speed"]}"#;
        let (settings, wrong) = laid(&[system, personal]);
        let stays = "is fixed in /system/settings/windowd.json, and stays as it is there";
        assert_eq!(
            wrong,
            [
                "system: `fixed` has \"sun\", not a key such as \"session.lock_after\"".to_owned(),
                "personal: `fixed` counts in /system/settings/windowd.json alone".to_owned(),
                format!("personal: `look.theme` {stays}"),
                format!("personal: `region` {stays}"),
                format!("personal: `session.lock_after` {stays}"),
            ]
        );
        assert_eq!(settings.session, Locking { lock_after: 60, lock_on_lid: false });
        assert_eq!((settings.look.scheme, &settings.region), (Scheme::Dark, &Region::default()));
    }

    #[test]
    fn an_application_of_a_list_that_is_fixed_stays_in_it() {
        let system = r#"{"fixed": ["title_bars.full"], "title_bars": {"full": ["a.b"]}}"#;
        let personal = r#"{"title_bars": {"shared": ["a.b", "c.d"]}}"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [""; 0]);
        let bars = &settings.title_bars;
        assert!(!bars.lets("a.b") && bars.shared.contains("c.d"));
    }

    #[test]
    fn what_was_on_at_the_sign_in_does_not_change_a_key_the_system_fixes() {
        let on = SignIn { high_contrast: true, larger_text: true, ..SignIn::default() };
        let (mut settings, _) = laid(&[r#"{"fixed": ["look.theme"]}"#]);
        on.lay(&mut settings, None);
        assert_eq!(settings.look.scheme, Scheme::Dark);
        assert_eq!(settings.look.size, theme::Size::Larger);
    }

    #[test]
    fn an_application_decides_unless_the_person_says_otherwise() {
        let mut bars = TitleBars::default();
        assert!(bars.lets("org.example.browser"));
        assert!(bars.lets(""));
        bars.set("org.example.browser", false);
        assert!(!bars.lets("org.example.browser"));
        assert!(bars.lets("org.example.editor"));
        bars.set("org.example.browser", true);
        assert!(bars.lets("org.example.browser"));
        assert!(bars.full.is_empty());
    }

    #[test]
    fn an_applications_own_entry_wins_over_the_rule_for_all() {
        let mut bars = TitleBars { all_full: true, ..TitleBars::default() };
        assert!(!bars.lets("org.example.browser"));
        bars.set("org.example.browser", true);
        assert!(bars.lets("org.example.browser"));
        assert!(!bars.lets("org.example.editor"));
        bars.set("org.example.browser", false);
        assert!(!bars.lets("org.example.browser"));
        assert!(bars.shared.is_empty());
    }

    #[test]
    fn with_no_file_the_settings_are_as_built() {
        let (settings, wrong) = laid(&[]);
        assert_eq!(settings, Settings::default());
        assert!(wrong.is_empty());
        assert_eq!((settings.double_click_ms, settings.repeat_delay_ms), (500, 250));
        assert_eq!((settings.repeat_rate, settings.pointer_speed), (30, 0.0));
    }

    #[test]
    fn the_persons_file_is_laid_over_the_systems_key_by_key() {
        let system = r#"{
            "title_bars": { "apps": "full", "shared": ["org.example.editor", "org.example.mail"] },
            "pointer": { "speed": 0.5, "double_click_ms": 400 },
            "keyboard": { "repeat_delay_ms": 300, "repeat_rate": 25 }
        }"#;
        let personal = r#"{
            "title_bars": { "full": ["org.example.mail"] },
            "pointer": { "speed": -1 },
            "keyboard": { "repeat_rate": 40 }
        }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [] as [&str; 0]);
        assert_eq!(settings.pointer_speed, -1.0);
        assert_eq!(settings.double_click_ms, 400);
        assert_eq!((settings.repeat_delay_ms, settings.repeat_rate), (300, 40));
        let bars = &settings.title_bars;
        assert!(bars.all_full);
        assert!(bars.lets("org.example.editor"));
        // The person's entry for an application wins over the system's.
        assert!(!bars.lets("org.example.mail"));
        assert!(!bars.lets("org.example.browser"));
    }

    #[test]
    fn an_application_in_both_lists_of_a_file_has_the_full_bar() {
        let (settings, wrong) =
            laid(&[r#"{ "title_bars": { "full": ["a.b"], "shared": ["a.b", "c.d"] } }"#]);
        assert!(wrong.is_empty());
        assert!(!settings.title_bars.lets("a.b"));
        assert_eq!(settings.title_bars.shared.len(), 1);
    }

    #[test]
    fn what_is_wrong_is_named_and_costs_its_own_key_alone() {
        let system = r#"{ "pointer": { "speed": 0.5 }, "keyboard": { "repeat_rate": 25 } }"#;
        let personal = r#"{
            "title_bars": { "apps": "never", "full": "org.example.mail", "shared": ["a.b", 7, ""] },
            "pointer": { "speed": 3, "double_click_ms": 50, "color": "red", "glow": 1 },
            "keyboard": { "repeat_delay_ms": 250.5, "repeat_rate": 0 },
            "sound": true,
            "screens": {}
        }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(
            wrong,
            [
                "personal: `keyboard.repeat_delay_ms` is 250.5, not a whole number from 100 to 2000",
                "personal: `keyboard.repeat_rate` is 0, not a whole number from 1 to 100",
                "personal: `pointer.color` is \"red\", not \"white\", \"black\" or \"yellow\"",
                "personal: `pointer.double_click_ms` is 50, not a whole number from 100 to 2000",
                "personal: `pointer.glow` is not a setting windowd knows",
                "personal: `pointer.speed` is 3, not a number from -1 to 1",
                "personal: `sound` is not an object",
                "personal: `title_bars.apps` is \"never\", not \"decide\" or \"full\"",
                "personal: `title_bars.shared` has 7, which is not a name",
                "personal: `title_bars.shared` has \"\", which is not a name",
                "personal: `title_bars.full` is not a list of applications' names",
            ]
        );
        // What was right in the file holds, and what was wrong is as
        // the file before had it, or as built.
        assert_eq!((settings.pointer_speed, settings.repeat_rate), (0.5, 25));
        assert_eq!((settings.double_click_ms, settings.repeat_delay_ms), (500, 250));
        assert!(settings.title_bars.shared.contains("a.b"));
        assert!(!settings.title_bars.all_full);
    }

    #[test]
    fn the_pointer_locator_is_off_unless_the_person_turns_it_on() {
        let (settings, wrong) = laid(&[]);
        assert!(!settings.locate_pointer && wrong.is_empty());
        let on = r#"{ "pointer": { "locate": true } }"#;
        let (settings, wrong) = laid(&[on]);
        assert!(settings.locate_pointer && wrong.is_empty());
        let (settings, wrong) = laid(&[r#"{ "pointer": { "locate": "yes" } }"#]);
        assert!(!settings.locate_pointer && wrong.len() == 1, "{wrong:?}");
    }

    #[test]
    fn the_left_button_of_a_mouse_is_the_main_one_unless_the_right_one_is_set() {
        let (settings, wrong) = laid(&[]);
        assert!(!settings.pads.right_is_main && wrong.is_empty());
        let right = r#"{ "pointer": { "main_button": "right" } }"#;
        let (settings, wrong) = laid(&[right]);
        assert!(settings.pads.right_is_main && wrong.is_empty());
        let (settings, wrong) = laid(&[right, r#"{ "pointer": { "main_button": "left" } }"#]);
        assert!(!settings.pads.right_is_main && wrong.is_empty());
        let (settings, wrong) = laid(&[right, r#"{ "pointer": { "main_button": 2 } }"#]);
        assert!(settings.pads.right_is_main && wrong.len() == 1, "{wrong:?}");
    }

    #[test]
    fn pictures_go_into_the_folder_that_is_set_whole_and_have_the_pointer_if_it_is_asked_for() {
        let mut settings = Settings::default();
        assert_eq!(settings.picture_folder, "~/pictures/screenshots");
        assert!(!settings.picture_pointer);
        let text = r#"{"picture_folder": "~/shots", "picture_pointer": true}"#;
        let wrong = settings.lay("a", text, Whose::Person);
        assert!(wrong.is_empty() && settings.picture_pointer, "{wrong:?}");
        assert_eq!(settings.picture_folder, "~/shots");
        for folder in ["shots", "", "~else/shots", "/a\\u0007b"] {
            let text = format!(r#"{{"picture_folder": "{folder}"}}"#);
            let wrong = settings.lay("a", &text, Whose::Person);
            assert_eq!(wrong.len(), 1, "{folder}");
            assert_eq!(settings.picture_folder, "~/shots");
        }
    }

    #[test]
    fn a_picture_s_shadow_its_frame_and_what_the_bar_opens_with_are_each_set_by_itself() {
        type Of = fn(&Settings) -> bool;
        let keys: [(&str, Of); 3] = [
            ("picture_shadow", |set| set.picture_shadow),
            ("picture_stays", |set| set.picture_stays),
            ("picture_as_last", |set| set.picture_as_last),
        ];
        for (key, _) in keys {
            let mut settings = Settings::default();
            let wrong = settings.lay("a", &format!(r#"{{"{key}": true}}"#), Whose::Person);
            assert!(wrong.is_empty(), "{wrong:?}");
            for (other, of) in keys {
                assert_eq!(of(&settings), other == key, "{other} with {key}");
            }
            let wrong = settings.lay("a", &format!(r#"{{"{key}": 1}}"#), Whose::Person);
            assert_eq!(wrong.len(), 1, "{key}");
        }
    }

    #[test]
    fn middle_click_paste_is_off_unless_the_person_turns_it_on() {
        let (settings, wrong) = laid(&[]);
        assert!(!settings.middle_click_paste && wrong.is_empty());
        let on = r#"{ "pointer": { "middle_click_paste": true } }"#;
        let (settings, wrong) = laid(&[on]);
        assert!(settings.middle_click_paste && wrong.is_empty());
        // The person's own file lays over the system's.
        let off = r#"{ "pointer": { "middle_click_paste": false } }"#;
        let (settings, wrong) = laid(&[on, off]);
        assert!(!settings.middle_click_paste && wrong.is_empty());
        // A value that is not true or false leaves the key as it was.
        let (settings, wrong) = laid(&[on, r#"{ "pointer": { "middle_click_paste": "yes" } }"#]);
        assert!(settings.middle_click_paste);
        assert_eq!(wrong, ["personal: `pointer.middle_click_paste` is \"yes\", not true or false"]);
    }

    #[test]
    fn the_reading_mark_shows_unless_the_person_says_otherwise() {
        let (settings, wrong) = laid(&[]);
        assert!(settings.reader_mark && wrong.is_empty());
        let (settings, wrong) = laid(&[r#"{ "reader": { "mark": false } }"#]);
        assert!(!settings.reader_mark && wrong.is_empty());
        let (settings, wrong) = laid(&[r#"{ "reader": { "mark": 0, "voice": "low" } }"#]);
        assert!(settings.reader_mark);
        assert_eq!(
            wrong,
            [
                "system: `reader.mark` is 0, not true or false",
                "system: `reader.voice` is not a setting windowd knows",
            ]
        );
    }

    #[test]
    fn a_color_filter_is_chosen_by_its_word_and_is_on_unless_it_is_said_not_to_be() {
        let (settings, wrong) = laid(&[]);
        assert!(wrong.is_empty());
        assert_eq!(settings.colors, Colors { filter: Kind::None, strength: 100, on: true });
        let system = r#"{ "colors": { "filter": "red-green", "strength": 60 } }"#;
        let personal = r#"{ "colors": { "on": false } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [] as [&str; 0]);
        assert_eq!(settings.colors, Colors { filter: Kind::RedGreen, strength: 60, on: false });
        let (settings, wrong) = laid(&[
            system,
            r#"{ "colors": { "filter": "greyscale", "strength": 101, "on": "yes" } }"#,
        ]);
        assert_eq!(settings.colors, Colors { filter: Kind::RedGreen, strength: 60, on: true });
        assert_eq!(
            wrong,
            [
                "personal: `colors.filter` is \"greyscale\", not \"none\", \"inverted\", \
                 \"grayscale\", \"inverted-grayscale\", \"red-green\", \
                 \"red-green-weak-red\" or \"blue-yellow\"",
                "personal: `colors.on` is \"yes\", not true or false",
                "personal: `colors.strength` is 101, not a whole number from 0 to 100",
            ]
        );
    }

    #[test]
    fn the_screen_tint_is_off_until_it_is_turned_on_and_has_hours_only_with_both_ends() {
        let (settings, wrong) = laid(&[]);
        assert!(wrong.is_empty());
        assert_eq!(settings.tint, Tint { on: false, warmth: 50, from: None, to: None });
        let system = r#"{ "tint": { "on": true, "warmth": 70, "from": "21:30", "to": "06:05" } }"#;
        let (settings, wrong) = laid(&[system]);
        assert_eq!(wrong, [] as [&str; 0]);
        let tint = Tint { on: true, warmth: 70, from: Some(21 * 60 + 30), to: Some(6 * 60 + 5) };
        assert_eq!(settings.tint, tint);
        assert_eq!(settings.tint.hours(), Some((1290, 365)));
        // A person's own file lays over the system's key by key, and a
        // key that is wrong leaves the key as it was.
        let personal = r#"{ "tint": { "warmth": 101, "from": "9:00", "to": "24:00" } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(settings.tint, tint);
        assert_eq!(
            wrong,
            [
                "personal: `tint.from` is \"9:00\", not a time such as \"21:30\" (HH:MM, 24 hours)",
                "personal: `tint.to` is \"24:00\", not a time such as \"21:30\" (HH:MM, 24 hours)",
                "personal: `tint.warmth` is 101, not a whole number from 0 to 100",
            ]
        );
    }

    #[test]
    fn a_theme_goes_by_the_time_with_hours_as_built_until_a_file_chooses_one() {
        let by_time = r#"{"look": {"theme": "by-time"}}"#;
        let (settings, wrong) = laid(&[by_time]);
        assert_eq!((settings.look.light_hours(), wrong), (Some((420, 1140)), vec![]));
        // The hours are laid key by key, and kept while they are not used.
        let set = r#"{"look": {"light_from": "06:30", "theme": "high-contrast"}}"#;
        let (settings, wrong) = laid(&[by_time, set]);
        assert_eq!((settings.look.light_hours(), wrong), (None, vec![]));
        assert_eq!(settings.look.scheme, Scheme::HighContrast);
        let (settings, wrong) = laid(&[set, by_time]);
        assert_eq!((settings.look.light_hours(), wrong), (Some((390, 1140)), vec![]));
        let (settings, wrong) = laid(&[by_time, r#"{"look": {"dark_from": "7 PM"}}"#]);
        assert_eq!(settings.look.light_hours(), Some((420, 1140)));
        let not = "not a time such as \"21:30\" (HH:MM, 24 hours)";
        assert_eq!(wrong, [format!("personal: `look.dark_from` is \"7 PM\", {not}")]);
        // An end in each file, at the same time.
        let ends = [r#"{"look": {"light_from": "08:00"}}"#, r#"{"look": {"dark_from": "08:00"}}"#];
        let same = "personal: `look.dark_from` is the time `look.light_from` is, so the theme \
                    \"by-time\" is always the dark one";
        assert_eq!(laid(&ends).1, [same]);
    }

    #[test]
    fn high_contrast_at_the_sign_in_stays_where_the_systems_theme_goes_by_the_time() {
        let on = SignIn { high_contrast: true, ..SignIn::default() };
        let (mut settings, _) = laid(&[r#"{"look": {"theme": "by-time"}}"#]);
        on.lay(&mut settings, None);
        assert_eq!(settings.look.light_hours(), None);
        assert_eq!(settings.look.scheme, Scheme::HighContrast);
        let personal = r#"{"look": {"theme": "by-time"}}"#;
        let (mut settings, _) = laid(&["{}", personal]);
        on.lay(&mut settings, Some(personal));
        assert_eq!(settings.look.light_hours(), Some((420, 1140)));
    }

    #[test]
    fn a_tint_with_one_end_only_has_no_hours_and_is_said_to_be_wrong() {
        let (settings, wrong) = laid(&[r#"{ "tint": { "on": true, "from": "21:00" } }"#]);
        assert_eq!(settings.tint.hours(), None);
        assert_eq!(wrong, ["system: `tint.from` needs `tint.to` too, and is ignored without it"]);
        let (settings, wrong) = laid(&[r#"{ "tint": { "to": "07:00" } }"#]);
        assert_eq!(settings.tint.hours(), None);
        assert_eq!(wrong, ["system: `tint.to` needs `tint.from` too, and is ignored without it"]);
        // The other end may come from the other file, which is no mistake.
        let (settings, wrong) =
            laid(&[r#"{ "tint": { "from": "21:00" } }"#, r#"{ "tint": { "to": "07:00" } }"#]);
        assert_eq!(settings.tint.hours(), Some((1260, 420)));
        assert!(wrong.is_empty(), "{wrong:?}");
        // One end in each file, at the same time: the file that set the
        // last end is named.
        let (_, wrong) =
            laid(&[r#"{ "tint": { "from": "21:00" } }"#, r#"{ "tint": { "to": "21:00" } }"#]);
        assert_eq!(
            wrong,
            ["personal: `tint.to` is the time `tint.from` is, so the tint never shows"]
        );
    }

    #[test]
    fn a_tint_that_ends_when_it_begins_never_shows_and_is_said_to_be() {
        let (settings, wrong) = laid(&[r#"{ "tint": { "from": "07:00", "to": "07:00" } }"#]);
        assert_eq!(settings.tint.hours(), Some((420, 420)));
        assert_eq!(
            wrong,
            ["system: `tint.to` is the time `tint.from` is, so the tint never shows"]
        );
    }

    #[test]
    fn the_keyboard_s_aids_follow_the_consoles_where_no_file_says() {
        let ms = Duration::from_millis;
        let mut settings = Settings::default();
        assert_eq!(settings.keys, Keys::default());
        assert!(!settings.keys.sticky() && settings.keys.slow().is_none());
        // What the consoles have holds where no file of the desktop's
        // says.
        let consoles =
            Access { sticky: true, slow: Some(ms(400)), slow_delay: ms(400), ..Access::default() };
        let keys = settings.keys.following(&consoles);
        assert!(keys.sticky());
        assert_eq!(keys.slow(), Some(ms(400)));
        assert!(!keys.mouse);
        // A file's word wins, key by key: slow keys stay the consoles',
        // with a delay of the desktop's own.
        let personal = r#"{ "keyboard": { "sticky_keys": false, "slow_keys_delay_ms": 800,
            "mouse_keys": true, "mouse_keys_speed": 1200, "mouse_keys_ramp_ms": 0 } }"#;
        assert_eq!(settings.lay("personal", personal, Whose::Person), Vec::<String>::new());
        let keys = settings.keys.following(&consoles);
        assert!(!keys.sticky());
        assert_eq!(keys.slow(), Some(ms(800)));
        assert_eq!((keys.mouse, keys.mouse_speed, keys.mouse_ramp_ms), (true, 1200, 0));
        // Slow keys on here and off at the consoles wait as long as
        // the consoles' file says they would.
        let mut settings = Settings::default();
        assert!(
            settings
                .lay("personal", r#"{ "keyboard": { "slow_keys": true } }"#, Whose::Person)
                .is_empty()
        );
        let consoles = Access { slow_delay: ms(500), ..Access::default() };
        assert_eq!(settings.keys.following(&consoles).slow(), Some(ms(500)));
        assert_eq!(settings.keys.slow(), Some(ms(300)));
        // What is wrong is said, and the key stays as it was.
        let wrong = settings.lay(
            "personal",
            r#"{ "keyboard": { "sticky_keys": "yes", "slow_keys": 1, "slow_keys_delay_ms": 50,
                "mouse_keys": 0, "mouse_keys_speed": 5000, "mouse_keys_ramp_ms": 6000 } }"#,
            Whose::Person,
        );
        assert_eq!(settings.keys, Keys { slow: Some(true), ..Keys::default() });
        assert_eq!(
            wrong,
            [
                "personal: `keyboard.mouse_keys` is 0, not true or false",
                "personal: `keyboard.mouse_keys_ramp_ms` is 6000, not a whole number from 0 to 5000",
                "personal: `keyboard.mouse_keys_speed` is 5000, not a whole number from 100 to 4000",
                "personal: `keyboard.slow_keys` is 1, not true or false",
                "personal: `keyboard.slow_keys_delay_ms` is 50, not a whole number from 100 to 2000",
                "personal: `keyboard.sticky_keys` is \"yes\", not true or false",
            ]
        );
    }

    #[test]
    fn the_magnifier_is_off_and_at_twice_the_size_unless_the_person_says_otherwise() {
        let (settings, wrong) = laid(&[]);
        assert!(wrong.is_empty());
        let built = Magnifying {
            on: false,
            percent: 200,
            step: 100,
            follow: Follows::ALL,
            pointer: magnify::Pointer::Edge,
            smooth: true,
            lens: false,
            lens_size: (480, 300),
        };
        assert_eq!(settings.magnifier, built);
        let system = r#"{ "magnifier": { "on": true, "percent": 350, "step": 50,
            "follow": ["pointer", "caret"], "pointer": "centered", "smooth": false } }"#;
        let personal = r#"{ "magnifier": { "shape": "lens", "lens": [640, 200] } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [] as [&str; 0]);
        let set = Magnifying {
            on: true,
            percent: 350,
            step: 50,
            follow: Follows { pointer: true, caret: true, ..Follows::NONE },
            pointer: magnify::Pointer::Centered,
            smooth: false,
            lens: true,
            lens_size: (640, 200),
        };
        assert_eq!(settings.magnifier, set);
        let personal = r#"{ "magnifier": { "percent": 99, "step": 30, "follow": ["mouse"],
            "pointer": "middle", "shape": "round", "lens": [100, 100], "on": 1 } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        // What is wrong keeps what the file before had; a list with a
        // wrong word in it is the rest of the list.
        let kept = Magnifying { lens: false, lens_size: (480, 300), follow: Follows::NONE, ..set };
        assert_eq!(settings.magnifier, kept);
        assert_eq!(
            wrong,
            [
                "personal: `magnifier.follow` has \"mouse\", not \"pointer\", \"focus\", \
                 \"caret\" or \"reader\"",
                "personal: `magnifier.lens` is [100,100], not a width and a height in whole \
                 numbers, 160 by 100 at the least",
                "personal: `magnifier.on` is 1, not true or false",
                "personal: `magnifier.percent` is 99, not a whole number from 100 to 1600",
                "personal: `magnifier.pointer` is \"middle\", not \"edge\" or \"centered\"",
                "personal: `magnifier.shape` is \"round\", not \"screen\" or \"lens\"",
                "personal: `magnifier.step` is 30, not 25, 50 or 100",
            ]
        );
    }

    #[test]
    fn a_choice_made_by_a_key_is_kept_with_everything_else_as_it_was() {
        let choice = Choice::of("colors", "on", false);
        let before = r#"{ "colors": { "filter": "inverted" }, "pointer": { "speed": 0.5 } }"#;
        let after = with_choice(Some(before), &choice).unwrap();
        let mut settings = Settings::default();
        assert_eq!(settings.lay("personal", &after, Whose::Person), [] as [&str; 0]);
        assert_eq!(settings.colors, Colors { filter: Kind::Inverted, strength: 100, on: false });
        assert_eq!(settings.pointer_speed, 0.5);
        // A file that is not there is made, and a group that is not.
        let new = with_choice(None, &choice).unwrap();
        assert_eq!(new, "{\n  \"colors\": {\n    \"on\": false\n  }\n}\n");
        // What is no settings file is not written over.
        assert_eq!(with_choice(Some("[]"), &choice).unwrap_err(), "not a JSON object");
        let wrong = with_choice(Some(r#"{ "colors": 3 }"#), &choice);
        assert_eq!(wrong.unwrap_err(), "`colors` is not an object");
        // A screen's scale goes into the screen's entry, beside what
        // else the entry has.
        let scale =
            Choice { entry: Some("DEL U2720Q".into()), ..Choice::of("screens", "scale", 1.5) };
        assert_eq!(scale.name(), "screens.DEL U2720Q.scale");
        let before = r#"{ "screens": { "DEL U2720Q": { "turn": 90, "scale": 1 } } }"#;
        let after = with_choice(Some(before), &scale).unwrap();
        let mut settings = Settings::default();
        assert_eq!(settings.lay("personal", &after, Whose::Person), [] as [&str; 0]);
        let set = settings.screens.of("virtio0/0", "DEL U2720Q");
        assert_eq!((set.zoom, set.turn), (screens::Zoom::of(1.5), Some(screens::Turn::Quarter)));
        let new = with_choice(None, &scale).unwrap();
        assert_eq!(
            new,
            "{\n  \"screens\": {\n    \"DEL U2720Q\": {\n      \"scale\": 1.5\n    }\n  }\n}\n"
        );
        let wrong = with_choice(Some(r#"{ "screens": { "DEL U2720Q": [] } }"#), &scale);
        assert_eq!(wrong.unwrap_err(), "`screens.DEL U2720Q` is not an object");
    }

    #[test]
    fn the_shortcuts_the_person_allowed_or_refused_are_read_by_bundle_and_command() {
        let text = r#"{ "global_shortcuts": {
            "org.example.notes": { "quick": "Ctrl+Alt+N", "talk": "" },
            "org.example.mail": { "compose": "ctrl+alt+m" } } }"#;
        let (settings, wrong) = laid(&[text]);
        assert_eq!(wrong, [] as [&str; 0]);
        let notes = &settings.global_shortcuts["org.example.notes"];
        assert_eq!(notes["quick"], "Ctrl+Alt+N");
        assert_eq!(notes["talk"], "");
        assert_eq!(settings.global_shortcuts["org.example.mail"]["compose"], "ctrl+alt+m");
    }

    #[test]
    fn a_shortcut_that_is_no_key_is_said_and_left_out_and_the_person_s_file_wins() {
        let system =
            r#"{ "global_shortcuts": { "a.b": { "one": "Ctrl+Alt+O", "two": "Ctrl+Alt+W" } } }"#;
        let personal =
            r#"{ "global_shortcuts": { "a.b": { "one": "Hyper+O", "two": "" }, "c.d": 3 } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(
            wrong,
            [
                "personal: `global_shortcuts.a.b.one` is \"Hyper+O\", not a key such as \
                 \"Ctrl+Alt+Space\" or \"\"",
                "personal: `global_shortcuts.c.d` is not an object",
            ]
        );
        assert_eq!(settings.global_shortcuts["a.b"]["one"], "Ctrl+Alt+O");
        assert_eq!(settings.global_shortcuts["a.b"]["two"], "");
    }

    #[test]
    fn a_shortcut_the_person_chose_is_kept_in_its_bundle_s_entry_beside_what_else_it_has() {
        let choice = Choice {
            entry: Some("a.b".into()),
            key: "quick".into(),
            ..Choice::of("global_shortcuts", "", "Ctrl+Alt+N")
        };
        assert_eq!(choice.name(), "global_shortcuts.a.b.quick");
        let before = r#"{ "global_shortcuts": { "a.b": { "talk": "F13" } } }"#;
        let after = with_choice(Some(before), &choice).unwrap();
        let (settings, wrong) = laid(&[&after]);
        assert_eq!(wrong, [] as [&str; 0]);
        assert_eq!(settings.global_shortcuts["a.b"]["quick"], "Ctrl+Alt+N");
        assert_eq!(settings.global_shortcuts["a.b"]["talk"], "F13");
    }

    #[test]
    fn notifications_show_top_right_for_five_seconds_unless_the_person_says_otherwise() {
        let (settings, wrong) = laid(&[]);
        assert!(wrong.is_empty());
        let as_built = Notifications { position: Corner::TopRight, timeout_seconds: 5 };
        assert_eq!(settings.notifications, as_built);
        let system = r#"{ "notifications": { "position": "bottom-left", "timeout_seconds": 10 } }"#;
        let personal = r#"{ "notifications": { "timeout_seconds": 60 } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [] as [&str; 0]);
        let set = Notifications { position: Corner::BottomLeft, timeout_seconds: 60 };
        assert_eq!(settings.notifications, set);
        assert!(set.position.left() && set.position.bottom());
        assert!(!Corner::TopRight.left() && !Corner::TopRight.bottom());
        assert!(Corner::TopLeft.left() && Corner::BottomRight.bottom());
        // What is wrong is named, and stays as it was.
        let wrong_ones = r#"{ "notifications": {
            "position": "middle", "timeout_seconds": 0, "sound": true
        } }"#;
        let (settings, wrong) = laid(&[system, wrong_ones]);
        assert_eq!(
            wrong,
            [
                "personal: `notifications.position` is \"middle\", not \"top-right\", \
                 \"top-left\", \"bottom-right\" or \"bottom-left\"",
                "personal: `notifications.sound` is not a setting windowd knows",
                "personal: `notifications.timeout_seconds` is 0, not a whole number from 1 to 60",
            ]
        );
        let kept = Notifications { position: Corner::BottomLeft, timeout_seconds: 10 };
        assert_eq!(settings.notifications, kept);
    }

    #[test]
    fn do_not_disturb_is_notifyd_s_and_a_file_that_has_it_is_not_wrong() {
        for value in ["true", "false", r#""yes""#] {
            let file = format!(r#"{{ "notifications": {{ "do_not_disturb": {value} }} }}"#);
            let (settings, wrong) = laid(&[&file]);
            assert_eq!(wrong, [] as [&str; 0]);
            assert_eq!(settings.notifications, Notifications::default());
        }
    }

    #[test]
    fn a_shake_does_nothing_until_it_is_turned_on() {
        assert!(!Settings::default().shake);
        let (settings, wrong) =
            laid(&[r#"{"windows": {"shake": true}}"#, r#"{"windows": {"shake": "no"}}"#]);
        assert!(settings.shake);
        assert_eq!(wrong, ["personal: `windows.shake` is \"no\", not true or false"]);
    }

    #[test]
    fn what_windows_and_desktops_do_is_as_the_last_file_that_says_it_has_it() {
        let built = Settings::default();
        assert!(built.picker && built.assist && built.groups && built.keep_desktops);
        assert!(!built.desktops_together && built.corner == CornerDoes::Nothing);
        let system = r#"{"windows": {"picker": false, "assist": false, "groups": false,
            "corner": "overview", "desktops_together": true, "keep_desktops": false}}"#;
        let (settings, wrong) = laid(&[system]);
        assert_eq!(wrong, [] as [&str; 0]);
        assert!(!(settings.picker || settings.assist || settings.groups));
        assert!(settings.desktops_together && !settings.keep_desktops);
        assert_eq!(settings.corner, CornerDoes::Overview);
        // A mistake costs its key alone, which stays as the system's has it.
        let personal = r#"{"windows": {"picker": "no", "groups": true, "corner": "left"}}"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert!(!settings.picker && settings.groups && settings.corner == CornerDoes::Overview);
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        for (word, does) in CornerDoes::WORDS {
            let (settings, _) = laid(&[&format!(r#"{{"windows": {{"corner": "{word}"}}}}"#)]);
            assert_eq!(settings.corner, does, "{word}");
        }
    }

    #[test]
    fn an_application_is_hidden_in_previews_as_the_last_file_that_names_it_says() {
        let (settings, wrong) = laid(&[
            r#"{ "previews": { "hidden": { "a.b": true, "c.d": true, "e.f": false } } }"#,
            r#"{ "previews": { "hidden": { "a.b": false, "c.d": 1 } } }"#,
        ]);
        assert_eq!(settings.hidden_previews.into_iter().collect::<Vec<String>>(), ["c.d"]);
        assert_eq!(wrong, ["personal: `previews.hidden.c.d` is 1, not true or false"]);
        // What the person chooses in a window's menu is kept so.
        let entry = Some("hidden".to_owned());
        let (key, value) = ("a.b".to_owned(), Value::Bool(true));
        let choice = Choice { group: "previews", entry, key, value, layout: None };
        let text = with_choice(None, &choice).unwrap();
        let (settings, wrong) = laid(&["{}", &text]);
        assert!(settings.hidden_previews.contains("a.b") && wrong.is_empty());
    }

    #[test]
    fn an_application_is_kept_out_of_captures_as_its_menu_says() {
        let choice = |keeps: bool| {
            let entry = Some("kept_out".to_owned());
            let key = "org.example.bank".to_owned();
            Choice { group: "capture", entry, key, value: keeps.into(), layout: None }
        };
        let kept = with_choice(None, &choice(true)).unwrap();
        let (settings, wrong) = laid(&["{}", &kept]);
        assert!(settings.kept_out.contains("org.example.bank") && wrong.is_empty());
        let shown = with_choice(Some(&kept), &choice(false)).unwrap();
        assert!(laid(&["{}", &shown]).0.kept_out.is_empty());
    }

    #[test]
    fn the_snap_bar_is_on_until_it_is_turned_off() {
        let (settings, _) = laid(&["{}"]);
        assert!(settings.snap_bar);
        let (settings, wrong) =
            laid(&[r#"{"windows": {"snap_bar": false}}"#, r#"{"windows": {"snap_bar": 1}}"#]);
        assert!(!settings.snap_bar);
        assert_eq!(wrong, ["personal: `windows.snap_bar` is 1, not true or false"]);
    }

    #[test]
    fn the_screen_locks_after_five_minutes_and_when_the_lid_closes_unless_set_otherwise() {
        let (settings, wrong) = laid(&[]);
        assert!(wrong.is_empty());
        assert_eq!(settings.session, Locking { lock_after: 300, lock_on_lid: true });
        let system = r#"{ "session": { "lock_after": 600, "lock_on_lid": false } }"#;
        let personal = r#"{ "session": { "lock_after": 0 } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        assert_eq!(wrong, [] as [&str; 0]);
        // Never, from the person's file, over the system's 600; the lid
        // is as the system's file has it.
        assert_eq!(settings.session, Locking { lock_after: 0, lock_on_lid: false });
        let (settings, _) = laid(&[r#"{ "session": { "lock_after": 86400 } }"#]);
        assert_eq!(settings.session.lock_after, 86400);
    }

    #[test]
    fn the_desktop_has_its_shell_unless_a_file_says_otherwise() {
        assert!(laid(&["{}"]).0.shell);
        let (settings, wrong) = laid(&[r#"{"session": {"shell": false}}"#]);
        assert_eq!((settings.shell, settings.session, wrong), (false, Locking::default(), vec![]));
        let (settings, wrong) =
            laid(&[r#"{"session": {"shell": false}}"#, r#"{"session": {"shell": "yes"}}"#]);
        assert!(!settings.shell);
        assert_eq!(wrong, ["personal: `session.shell` is \"yes\", not true or false"]);
    }

    #[test]
    fn the_region_is_laid_key_by_key_and_a_mistake_in_it_is_named() {
        let (settings, wrong) = laid(&[
            r#"{"region": {"formats": "de-DE", "hours": "24", "first_day": "monday"}}"#,
            r#"{"region": {"hours": "12", "first_day": 7}}"#,
        ]);
        assert_eq!(settings.region.formats.as_deref(), Some("de-DE"));
        assert_eq!(settings.region.hours, Some(Hours::Twelve));
        assert_eq!((settings.region.first_day, settings.region.date), (Some(Day::Monday), None));
        assert_eq!(wrong.len(), 1);
        assert!(wrong[0].starts_with("personal: `region.first_day` is 7, not \"monday\""));
    }

    #[test]
    fn a_lock_setting_that_is_wrong_is_named_and_stays_as_it_was() {
        let system = r#"{ "session": { "lock_after": 120, "lock_on_lid": false } }"#;
        let wrong_ones = r#"{ "session": {
            "lock_after": 86401, "lock_on_lid": "yes", "lock_never": true
        } }"#;
        let (settings, wrong) = laid(&[system, wrong_ones]);
        assert_eq!(
            wrong,
            [
                "personal: `session.lock_after` is 86401, not a whole number from 0 to 86400",
                "personal: `session.lock_never` is not a setting windowd knows",
                "personal: `session.lock_on_lid` is \"yes\", not true or false",
            ]
        );
        assert_eq!(settings.session, Locking { lock_after: 120, lock_on_lid: false });
        let (_, wrong) = laid(&[r#"{ "session": { "lock_after": -1 } }"#]);
        assert_eq!(
            wrong,
            ["system: `session.lock_after` is -1, not a whole number from 0 to 86400"]
        );
        let (_, wrong) = laid(&[r#"{ "session": { "lock_after": 1.5 } }"#]);
        assert_eq!(wrong.len(), 1);
    }

    #[test]
    fn the_look_is_the_built_in_theme_dark_as_designed_unless_the_person_says_otherwise() {
        let (settings, wrong) = laid(&["{}"]);
        assert_eq!((settings.look, wrong), (Looks::default(), vec![]));
        let (settings, wrong) = laid(&[
            r#"{"look": {"name": "plum", "theme": "light", "color": "duke", "intensity": 60}}"#,
            r##"{"look": {"theme": "high-contrast", "color": "#7A3FD0", "motion": "reduced",
                "frame": "glass", "size": "largest"}}"##,
        ]);
        assert_eq!(wrong, Vec::<String>::new());
        let set = Looks {
            name: "plum".into(),
            scheme: Scheme::HighContrast,
            colour: Some("#7A3FD0".into()),
            intensity: Some(60),
            still: true,
            glass: true,
            size: theme::Size::Largest,
            ..Looks::default()
        };
        assert_eq!(settings.look, set);
        let (settings, wrong) =
            laid(&[r#"{"look": {"frame": "glass"}}"#, r#"{"look": {"frame": "basic"}}"#]);
        assert_eq!((settings.look, wrong), (Looks::default(), vec![]));
        // What is wrong is named, and what was set before it stays.
        let (settings, wrong) = laid(&[
            r#"{"look": {"name": "plum", "theme": "light", "intensity": 60, "motion": "reduced"}}"#,
            r#"{"look": {"name": "../plum", "theme": "dusk", "color": 7, "intensity": 90,
                "motion": "none", "frame": "wood", "size": "huge"}}"#,
        ]);
        assert_eq!(
            wrong,
            [
                "personal: `look.color` is 7, not a color's name or \"#RRGGBB\"",
                "personal: `look.frame` is \"wood\", not \"basic\" or \"glass\"",
                "personal: `look.intensity` is 90, not a whole number from 15 to 85",
                "personal: `look.motion` is \"none\", not \"full\" or \"reduced\"",
                "personal: `look.name` is \"../plum\", not a theme's name: small letters, digits \
                 and hyphens",
                "personal: `look.size` is \"huge\", not \"normal\", \"larger\" or \"largest\"",
                "personal: `look.theme` is \"dusk\", not \"dark\", \"light\", \"high-contrast\" or \
                 \"by-time\"",
            ]
        );
        let kept = Looks {
            name: "plum".into(),
            scheme: Scheme::Light,
            intensity: Some(60),
            still: true,
            ..Looks::default()
        };
        assert_eq!(settings.look, kept);
    }

    #[test]
    fn more_time_and_the_cursors_way_are_words_and_another_is_refused() {
        let (settings, wrong) = laid(&[r#"{"look": {"time": "longer", "cursor": "logical"}}"#]);
        assert_eq!((settings.look.longer, settings.look.logical_cursor), (true, true));
        assert!(wrong.is_empty(), "{wrong:?}");
        let (settings, wrong) = laid(&[r#"{"look": {"time": 900, "cursor": "both"}}"#]);
        assert_eq!((settings.look.longer, settings.look.logical_cursor), (false, false));
        assert_eq!(wrong.len(), 2, "{wrong:?}");
    }

    #[test]
    fn transparency_and_the_desktop_style_are_the_persons_to_set() {
        let (settings, wrong) =
            laid(&[r#"{"look": {"transparency": "reduced", "style": "meridian"}}"#]);
        assert_eq!(wrong, Vec::<String>::new());
        assert_eq!((settings.look.opaque, settings.look.style), (true, Style::Meridian));
        assert_eq!(settings.look.style.word(), "meridian");
        let (settings, wrong) = laid(&[
            r#"{"look": {"transparency": "reduced", "style": "zenith"}}"#,
            r#"{"look": {"transparency": "none", "style": "dock"}}"#,
        ]);
        assert_eq!(
            wrong,
            [
                "personal: `look.style` is \"dock\", not \"horizon\", \"zenith\", \"quadrant\" or \
                 \"meridian\"",
                "personal: `look.transparency` is \"none\", not \"full\" or \"reduced\"",
            ]
        );
        assert_eq!((settings.look.opaque, settings.look.style), (true, Style::Zenith));
        assert_eq!(Looks::default().style.word(), "horizon");
    }

    #[test]
    fn the_locale_is_metric_and_celsius_with_no_language_of_its_own_unless_the_person_says_so() {
        let (settings, wrong) = laid(&["{}"]);
        assert_eq!((&settings.locale, wrong), (&Locale::default(), vec![]));
        let (settings, wrong) = laid(&[
            r#"{"locale": {"languages": ["de-AT", "en"], "formats": "de-DE", "measurement": "uk",
                "temperature": "fahrenheit", "apps": {"org.example.notes": "fr"}}}"#,
            r#"{"locale": {"apps": {"org.example.mail": "pt-BR"}, "measurement": "us"}}"#,
        ]);
        assert_eq!(wrong, Vec::<String>::new());
        let locale = settings.locale;
        assert_eq!(locale.languages, ["de-AT", "en"]);
        assert_eq!(locale.formats.as_deref(), Some("de-DE"));
        assert_eq!(
            (locale.measurement, locale.temperature),
            (Measurement::Us, Temperature::Fahrenheit)
        );
        assert_eq!(locale.apps.len(), 2);
        // The language chosen for an application is that program's first.
        assert_eq!(locale.languages_of(Some("org.example.notes")), ["fr", "de-AT", "en"]);
        assert_eq!(locale.languages_of(Some("org.example.mail")), ["pt-BR", "de-AT", "en"]);
        assert_eq!(locale.languages_of(Some("org.example.other")), ["de-AT", "en"]);
        assert_eq!(locale.languages_of(None), ["de-AT", "en"]);
    }

    #[test]
    fn a_locale_key_that_is_wrong_is_named() {
        let (settings, wrong) = laid(&[
            r#"{"locale": {"languages": ["de-AT"], "measurement": "uk", "temperature": "kelvin"}}"#,
            r#"{"locale": {"languages": ["de_AT", 7, "en"], "formats": "not a tag",
                "measurement": "imperial",
                "apps": {"org.example.notes": "fr!", "org.example.mail": "fr"}}}"#,
        ]);
        assert_eq!(
            wrong,
            [
                "system: `locale.temperature` is \"kelvin\", not \"celsius\" or \"fahrenheit\"",
                "personal: `locale.apps.org.example.notes` is \"fr!\", not a BCP 47 tag",
                "personal: `locale.formats` is \"not a tag\", not a BCP 47 tag",
                "personal: `locale.languages` has \"de_AT\", which is not a BCP 47 tag",
                "personal: `locale.languages` has 7, which is not a BCP 47 tag",
                "personal: `locale.measurement` is \"imperial\", not \"metric\", \"us\" or \"uk\"",
            ]
        );
        // What was wrong leaves what was set before it.
        assert_eq!(settings.locale.measurement, Measurement::Uk);
        assert_eq!(settings.locale.languages, ["en"]);
        assert_eq!(settings.locale.apps["org.example.mail"], "fr");
        let (settings, wrong) = laid(&[r#"{"locale": {"languages": "de", "apps": []}}"#]);
        assert_eq!(
            wrong,
            [
                "system: `locale.apps` is not an object",
                "system: `locale.languages` is \"de\", not a list of BCP 47 tags",
            ]
        );
        assert_eq!(settings.locale, Locale::default());
    }

    #[test]
    fn what_the_person_left_out_is_the_sessions_languages_and_formats() {
        let session = |settings: &'static [(&str, &str)]| {
            move |name: &str| {
                settings.iter().find(|(set, _)| *set == name).map(|(_, value)| (*value).to_owned())
            }
        };
        let follow =
            |settings: &'static [(&str, &str)]| Locale::default().following(&session(settings));
        // The C locale that every sign-in has says nothing of a language.
        let plain = follow(&[("LANG", "C.UTF-8")]);
        assert_eq!(
            (plain.languages, plain.formats.as_deref()),
            (vec![LANGUAGE_BUILT.to_owned()], None)
        );
        assert_eq!(follow(&[]).languages, ["en-US"]);
        let german = follow(&[("LANG", "de_DE.UTF-8"), ("LC_TIME", "en_GB.UTF-8")]);
        assert_eq!(
            (german.languages.as_slice(), german.formats.as_deref()),
            (&["de-DE".to_owned()][..], Some("en-GB"))
        );
        // LANGUAGE lists, and the first of LC_ALL, LC_MESSAGES and LANG follows.
        let listed = follow(&[
            ("LANGUAGE", "fr:de_CH:fr"),
            ("LC_MESSAGES", "fr_FR@euro"),
            ("LANG", "nl_NL"),
        ]);
        assert_eq!(listed.languages, ["fr", "de-CH", "fr-FR"]);
        assert_eq!(listed.formats.as_deref(), Some("nl-NL"));
        // What the person set is not replaced.
        let own = Locale {
            languages: vec!["ja".into()],
            formats: Some("ja-JP".into()),
            ..Locale::default()
        };
        let kept = own.clone().following(&session(&[("LANG", "de_DE.UTF-8")]));
        assert_eq!(kept, own);
        // A name that is no tag is left out.
        assert_eq!(follow(&[("LANG", "../x")]).languages, ["en-US"]);
    }

    #[test]
    fn the_pointer_is_the_built_in_set_white_at_32_unless_the_person_says_otherwise() {
        let (settings, wrong) = laid(&[]);
        let built = PointerLooks { set: "dukovo".into(), size: 32, colour: Colour::White };
        assert_eq!((settings.pointer, wrong), (built.clone(), vec![]));
        let (settings, wrong) = laid(&[
            r#"{"pointer": {"set": "mine", "size": 48, "color": "yellow"}}"#,
            r#"{"pointer": {"size": 64}}"#,
        ]);
        let set = PointerLooks { set: "mine".into(), size: 64, colour: Colour::Yellow };
        assert_eq!((settings.pointer, wrong), (set, vec![]));
        // What is wrong is said, and the pointer stays as it was.
        let (settings, wrong) = laid(&[
            r##"{"pointer": {"set": "../mine", "size": 16, "color": "#FFE14D"}}"##,
            r#"{"pointer": {"size": 65, "color": 3}}"#,
        ]);
        assert_eq!(
            wrong,
            [
                "system: `pointer.color` is \"#FFE14D\", not \"white\", \"black\" or \"yellow\"",
                "system: `pointer.set` is \"../mine\", not a set's name: small letters, digits and \
                 hyphens",
                "system: `pointer.size` is 16, not a whole number from 24 to 64",
                "personal: `pointer.color` is 3, not \"white\", \"black\" or \"yellow\"",
                "personal: `pointer.size` is 65, not a whole number from 24 to 64",
            ]
        );
        assert_eq!(settings.pointer, built);
    }

    #[test]
    fn a_file_that_is_not_json_or_not_an_object_changes_nothing() {
        let (settings, wrong) = laid(&[r#"{ "pointer": { "speed": 1 } }"#, "{ pointer: fast }"]);
        assert_eq!(settings.pointer_speed, 1.0);
        assert_eq!(wrong.len(), 1);
        assert!(wrong[0].starts_with("personal: not JSON: "), "{wrong:?}");
        let (settings, wrong) = laid(&["[1, 2]"]);
        assert_eq!(settings, Settings::default());
        assert_eq!(wrong, ["system: not a JSON object"]);
    }

    #[test]
    fn touchpads_and_pointing_sticks_feel_as_set_and_a_wrong_value_changes_nothing() {
        let system = r#"{
            "touchpad": { "enabled": "off-with-mouse", "speed": 0.5, "tap": false,
                "three_finger_tap": "off", "tap_drag_lock": true, "click": "areas",
                "scroll_speed": -0.5, "natural_scroll": true, "palm": "strict",
                "gestures": false },
            "trackpoint": { "speed": -1, "middle_scroll": false } }"#;
        let personal = r#"{ "touchpad": { "click": "corners", "speed": 2, "gestures": "on" } }"#;
        let (settings, wrong) = laid(&[system, personal]);
        let touchpad = touchpad::Settings {
            speed: 0.5,
            tap: false,
            three_finger_tap: ThreeFingerTap::Off,
            tap_drag_lock: true,
            click: ClickMethod::Areas,
            scroll_speed: -0.5,
            natural_scroll: true,
            palm: PalmRule::Strict,
            gestures: false,
        };
        let stick = touchpad::stick::Settings { speed: -1.0, middle_scroll: false };
        let heard = PadsHeard::OffWithMouse;
        assert_eq!(settings.pads, Pads { heard, touchpad, stick, right_is_main: false });
        assert_eq!(
            wrong,
            [
                "personal: `touchpad.click` is \"corners\", not \"fingers\", \"areas\" or \"both\"",
                "personal: `touchpad.gestures` is \"on\", not true or false",
                "personal: `touchpad.speed` is 2, not a number from -1 to 1",
            ]
        );
        assert_eq!(laid(&["{}"]).0.pads, Pads::default());
    }

    #[test]
    fn an_applications_entry_is_written_and_everything_else_stays() {
        let before = r#"{
            "theme": "dusk",
            "title_bars": { "apps": "full", "full": ["a.b", "c.d"], "later": 1 },
            "pointer": { "speed": 0.5 }
        }"#;
        let after = with_app(Some(before), "a.b", true).unwrap();
        let read: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(
            read,
            serde_json::json!({
                "theme": "dusk",
                "title_bars": { "apps": "full", "full": ["c.d"], "shared": ["a.b"], "later": 1 },
                "pointer": { "speed": 0.5 }
            })
        );
        assert!(after.ends_with("}\n"));
        // And back: one entry for an application, never two.
        let back = with_app(Some(&after), "a.b", false).unwrap();
        let read: Value = serde_json::from_str(&back).unwrap();
        assert_eq!(read["title_bars"]["full"], serde_json::json!(["c.d", "a.b"]));
        assert_eq!(read["title_bars"]["shared"], serde_json::json!([]));
        let mut settings = Settings::default();
        assert!(
            settings.lay("personal", &back, Whose::Person).len() == 2,
            "theme and later are not known"
        );
        assert!(!settings.title_bars.lets("a.b"));
    }

    #[test]
    fn a_file_that_is_not_there_is_begun_and_one_that_is_not_settings_is_left() {
        let new = with_app(None, "a.b", false).unwrap();
        assert_eq!(new, "{\n  \"title_bars\": {\n    \"full\": [\n      \"a.b\"\n    ]\n  }\n}\n");
        assert_eq!(
            with_app(Some("{ nope"), "a.b", false).unwrap_err().split(':').next(),
            Some("not JSON")
        );
        assert_eq!(with_app(Some("[]"), "a.b", false).unwrap_err(), "not a JSON object");
        let wrong = with_app(Some(r#"{ "title_bars": { "full": "a.b" } }"#), "a.b", false);
        assert_eq!(wrong.unwrap_err(), "`title_bars.full` is not a list");
        let wrong = with_app(Some(r#"{ "title_bars": 3 }"#), "a.b", true);
        assert_eq!(wrong.unwrap_err(), "`title_bars` is not an object");
    }

    #[test]
    fn the_files_are_read_in_their_order_and_an_entry_is_kept_in_the_persons() {
        let folder = std::env::temp_dir().join(format!("windowd-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (system, personal) = (folder.join("system.json"), folder.join("home/.config/own.json"));
        fs::write(&system, r#"{ "pointer": { "speed": 1 }, "keyboard": { "repeat_rate": 200 } }"#)
            .unwrap();
        // The person's is not there yet, which is not wrong.
        let (settings, wrong) = Settings::read(&system, Some(&personal));
        assert_eq!(settings.pointer_speed, 1.0);
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(wrong[0].contains("system.json: `keyboard.repeat_rate` is 200"), "{wrong:?}");
        // Kept, it is there, in a folder made for it, and nothing but
        // the lock's file is left beside it.
        let keep = |app: &str, lets| change(&personal, |own| with_app(own, app, lets).map(Some));
        keep("org.example.browser", false).unwrap();
        keep("org.example.editor", false).unwrap();
        keep("org.example.browser", true).unwrap();
        let (settings, _) = Settings::read(&system, Some(&personal));
        assert!(settings.title_bars.lets("org.example.browser"));
        assert!(!settings.title_bars.lets("org.example.editor"));
        let beside = fs::read_dir(personal.parent().unwrap()).unwrap();
        let mut beside: Vec<_> = beside.map(|entry| entry.unwrap().file_name()).collect();
        beside.sort();
        assert_eq!(beside, [".own.json.lock", "own.json"]);
        // A file that is not settings is not written over.
        fs::write(&personal, "not settings").unwrap();
        let refused = keep("org.example.editor", true).unwrap_err();
        assert!(refused.contains("own.json: not JSON"), "{refused}");
        assert_eq!(fs::read_to_string(&personal).unwrap(), "not settings");
        fs::remove_dir_all(&folder).unwrap();
    }
}
