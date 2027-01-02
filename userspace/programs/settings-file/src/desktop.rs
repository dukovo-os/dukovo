// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktop.json(5) holds: the taskbar, the Super menu, the wallpaper
//! and the icons on the desktop, as the person has them.
//!
//! Two files hold it, as windowd.json(5) is held: the system's,
//! [`SYSTEM`], for everyone, and the person's own, [`PERSONAL`] in their
//! home folder, which is laid over it key by key. Neither has to be
//! there. A mistake in one key costs that key alone, which stays as it
//! was before the file. A key this version does not know is said and
//! stays in the file, as a later version's may.
//!
//! The system's file has one key of its own, `fixed`: the keys it alone
//! sets, for a machine whose administrator decides them. In the person's
//! file such a key is said and passed over.
//!
//! [`KEYS`] is the one table of the keys. A key more is a field with its
//! default, and a line there.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use manifest::comes_with::{self, Bundle, ComesWith};
use serde_json::Value;

pub use crate::laid::Whose;

use crate::Reading;
use crate::laid::{self, Laid, Lay, put};

mod bar;
mod icons;
mod over;
mod places;
mod value;
mod views;

pub use bar::{
    AreaIcon, BarScreens, BarWindows, DATE_LEAST, DesktopsButton, Edge, Labels, SIZE_STEP, SIZES,
    TRANSPARENCIES, Taskbar,
};
pub use icons::{
    At, CELLS_MOST, ICON_NAME_MOST, ICON_SIZES, ICONS_MOST, IconScreens, Icons, Item, Sort,
};
pub use over::{desktops_over, items_over, place_now, screens_over};
pub use places::{Hidden, PLACES_MOST, Places, SYSTEM_PLACES};
pub use views::{PreviewSize, Previews, Reach, Spread, Switcher, WAITS};

/// The system's settings.
pub const SYSTEM: &str = "/system/settings/desktop.json";

/// The person's own, below their home folder.
pub const PERSONAL: &str = ".config/desktop.json";

/// How many launchers a list of pins holds: more than the widest screen
/// has room for on its taskbar, at 40 points each.
pub const PINS_MOST: usize = 256;

/// How many bytes a launcher's ID has at the most: a bundle's ID and a
/// launcher's, each of which is a word.
const LAUNCHER_MOST: usize = 256;

/// How many screens have a picture of their own at the most. The person's
/// file keeps those of every monitor they ever plugged in.
const SCREENS_MOST: usize = 64;

/// How many bytes the key of a screen has at the most: a monitor says its
/// maker and model in far fewer.
const SCREEN_MOST: usize = 128;

/// How many bytes the path of a picture has at the most, which is the
/// kernel's limit.
const PATH_MOST: usize = 4096;

/// How many apps start at a sign-in at the most: they start one after
/// another, and more would take a minute.
pub const STARTUP_MOST: usize = 64;

/// How many minutes a picture of a slide show stays, up to a day; 0 is no
/// slide show.
pub const SLIDE_MINUTES: RangeInclusive<u32> = 0..=1440;

/// How many hours a copy stays in the clipboard's history.
pub const CLIPBOARD_HOURS: RangeInclusive<u32> = 1..=72;

/// The tiles of the quick settings, in the order they have as built.
pub const TILES: [&str; 6] =
    ["do-not-disturb", "night-light", "dark-theme", "accessibility", "power-mode", "network"];

/// How many names `center.tiles` holds: those there are, and as many again
/// and more that a later version's file may have.
pub const TILES_MOST: usize = 32;

/// How many names `taskbar.hidden_icons` holds: far more than a taskbar
/// has room for, as a later version's file may have icons of its own.
pub const SIGNS_MOST: usize = 32;

/// How many bytes the name of a tile or an icon has at the most: a few words.
const NAME_MOST: usize = 64;

/// How many desktops a screen's row holds at the most, as the window server
/// has it: more are told apart by no dot and no picture.
pub const DESKTOPS_MOST: usize = 16;

/// How many bytes a desktop's name has at the most, which is what the window
/// server takes.
pub const DESKTOP_NAME_MOST: usize = 64;

/// What the power button of the Super menu does when it is pressed. Its
/// menu has the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerButton {
    /// Shuts the machine down.
    #[default]
    ShutDown,
    /// Starts it again.
    Restart,
    /// Puts it to sleep.
    Sleep,
    /// Signs the person out.
    SignOut,
    /// Locks the screen.
    Lock,
}

impl PowerButton {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, PowerButton); 5] = [
        ("shut-down", PowerButton::ShutDown),
        ("restart", PowerButton::Restart),
        ("sleep", PowerButton::Sleep),
        ("sign-out", PowerButton::SignOut),
        ("lock", PowerButton::Lock),
    ];
}

/// How a picture that has not the screen's shape is laid on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// It covers the screen, and what reaches past an edge is cut.
    #[default]
    Fill,
    /// The whole of it shows, with the ground beside it.
    Fit,
    /// It is made the screen's shape.
    Stretch,
    /// It is in the middle at its own size.
    Center,
    /// It is repeated at its own size.
    Tile,
}

impl Fit {
    /// The word for each, as the file has them.
    pub const WORDS: [(&str, Fit); 5] = [
        ("fill", Fit::Fill),
        ("fit", Fit::Fit),
        ("stretch", Fit::Stretch),
        ("center", Fit::Center),
        ("tile", Fit::Tile),
    ];
}

/// The picture of a wallpaper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    /// One of the system's own, by its name.
    Named(String),
    /// A file of the person's, by its whole path.
    File(PathBuf),
    /// One color, `0xRRGGBB`.
    Color(u32),
}

impl Picture {
    /// As the file has it: a name, a path, or `#rrggbb`.
    #[must_use]
    pub fn word(&self) -> String {
        match self {
            Picture::Named(name) => name.clone(),
            Picture::File(path) => path.display().to_string(),
            Picture::Color(color) => format!("#{color:06x}"),
        }
    }
}

/// `super_menu`: the menu of the Super button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuperMenu {
    /// The launchers pinned in it, by their IDs, in order.
    pub pinned: Vec<String>,
    /// Whether it shows them.
    pub show_pinned: bool,
    /// Whether it shows what was used last.
    pub show_recent: bool,
    /// Whether it shows the list of all apps.
    pub show_all: bool,
    /// Whether it shows the person's name and picture.
    pub show_person: bool,
    /// What its power button does.
    pub power_button: PowerButton,
    /// What the person changed of the places on its left.
    pub places: Places,
}

/// The wallpaper of one screen, where it is not every screen's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenWallpaper {
    /// Its picture, if it has its own.
    pub picture: Option<Picture>,
    /// How that is laid, if in a way of its own.
    pub fit: Option<Fit>,
    /// The pictures of those of its desktops that have their own, by the
    /// desktop's number from 1.
    pub desktops: BTreeMap<u32, Picture>,
}

/// `wallpaper`: what is behind the windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    /// The picture.
    pub picture: Picture,
    /// How it is laid on a screen of another shape.
    pub fit: Fit,
    /// Whether one picture goes over all the screens together.
    pub span: bool,
    /// Whether a picture that has a light and a dark side shows the one
    /// the theme has.
    pub match_theme: bool,
    /// How many minutes each picture of a slide show stays; 0 without one.
    pub slide_minutes: u32,
    /// The folder whose pictures the slide show has; the system's own
    /// pictures without one.
    pub slide_folder: Option<PathBuf>,
    /// What a screen has of its own, by the screen's name.
    pub screens: BTreeMap<String, ScreenWallpaper>,
}

/// `clipboard`: what is kept of what was copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clipboard {
    /// Whether the last copies are kept, until the person signs out.
    pub history: bool,
    /// How many hours one of them stays.
    pub hours: u32,
}

/// `session`: what starts at a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Whether the apps that were open at the last sign-out open again.
    pub open_again: bool,
    /// The launchers that start, by their IDs, in order.
    pub startup: Vec<String>,
    /// Those of them that are turned off, and wait to be turned on again.
    pub startup_off: Vec<String>,
}

impl Session {
    /// The launchers that start at the next sign-in, in order.
    pub fn starts(&self) -> impl Iterator<Item = &str> {
        let on = |id: &&String| !self.startup_off.contains(id);
        self.startup.iter().filter(on).map(String::as_str)
    }
}

/// `center`: the panel beside the screen's edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Center {
    /// The tiles of the quick settings that show, in order, by their
    /// names. A name that is no tile's stays in the file.
    pub tiles: Vec<String>,
}

/// `clock`: the time and the month.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Whether the month says the number of each week.
    pub week_numbers: bool,
}

/// What desktop.json sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// The bar with the windows.
    pub taskbar: Taskbar,
    /// The screen whose taskbar has the notification area and on which the
    /// desktop's own notices show, by its key; the largest one without it.
    pub main_screen: Option<String>,
    /// The menu of the Super button.
    pub super_menu: SuperMenu,
    /// What is behind the windows.
    pub wallpaper: Wallpaper,
    /// The lines that the person took out of the menus.
    pub hidden_lines: Hidden,
    /// What is kept of what was copied.
    pub clipboard: Clipboard,
    /// What starts at a sign-in.
    pub session: Session,
    /// The icons on the desktop.
    pub icons: Icons,
    /// The names of each screen's desktops by the screen's name, one for each
    /// place of its row and empty for a desktop without one.
    pub desktops: BTreeMap<String, Vec<String>>,
    /// The panel beside the screen's edge.
    pub center: Center,
    /// The time and the month.
    pub clock: Clock,
    /// The windows over a button of the taskbar.
    pub previews: Previews,
    /// Alt+Tab.
    pub switcher: Switcher,
    /// Every window side by side.
    pub spread: Spread,
    /// The keys that the person's file does not change, such as
    /// `wallpaper.picture`.
    pub fixed: BTreeSet<String>,
}

impl Default for Desktop {
    fn default() -> Desktop {
        let pins = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
        Desktop {
            taskbar: Taskbar::default(),
            main_screen: None,
            super_menu: SuperMenu {
                pinned: pins(&["atlas", "terminal", "settings", "help"]),
                show_pinned: true,
                show_recent: true,
                show_all: true,
                show_person: true,
                power_button: PowerButton::ShutDown,
                places: Places::default(),
            },
            wallpaper: Wallpaper {
                picture: Picture::Named("twilight".to_owned()),
                fit: Fit::Fill,
                span: false,
                match_theme: true,
                slide_minutes: 0,
                slide_folder: None,
                screens: BTreeMap::new(),
            },
            hidden_lines: Hidden::new(),
            clipboard: Clipboard { history: false, hours: 8 },
            session: Session { open_again: true, startup: Vec::new(), startup_off: Vec::new() },
            icons: Icons::default(),
            desktops: BTreeMap::new(),
            center: Center { tiles: TILES.map(str::to_owned).to_vec() },
            clock: Clock::default(),
            previews: Previews::default(),
            switcher: Switcher::default(),
            spread: Spread::default(),
            fixed: BTreeSet::new(),
        }
    }
}

/// Every key but `fixed`, by its name as a mistake in it is named.
const KEYS: &[(&str, Lay<Desktop>)] = &[
    ("main_screen", |set, file, key, value| {
        set.main_screen = file.screen(key, value).or(set.main_screen.take());
    }),
    ("taskbar.pinned", |set, file, key, value| {
        put(&mut set.taskbar.pinned, file.pins(key, value));
    }),
    ("taskbar.edge", |set, file, key, value| {
        put(&mut set.taskbar.edge, file.word(key, value, &Edge::WORDS));
    }),
    ("taskbar.size", |set, file, key, value| {
        put(&mut set.taskbar.size, file.whole(key, value, &SIZES));
    }),
    ("taskbar.transparency", |set, file, key, value| {
        put(&mut set.taskbar.transparency, file.whole(key, value, &TRANSPARENCIES));
    }),
    ("taskbar.locked", |set, file, key, value| {
        put(&mut set.taskbar.locked, file.flag(key, value));
    }),
    ("taskbar.hide", |set, file, key, value| {
        put(&mut set.taskbar.hide, file.flag(key, value));
    }),
    ("taskbar.labels", |set, file, key, value| {
        put(&mut set.taskbar.labels, file.word(key, value, &Labels::WORDS));
    }),
    ("taskbar.screens", |set, file, key, value| {
        put(&mut set.taskbar.screens, file.word(key, value, &BarScreens::WORDS));
    }),
    ("taskbar.windows", |set, file, key, value| {
        put(&mut set.taskbar.windows, file.word(key, value, &BarWindows::WORDS));
    }),
    ("taskbar.date", |set, file, key, value| {
        put(&mut set.taskbar.date, file.flag(key, value));
    }),
    ("taskbar.seconds", |set, file, key, value| {
        put(&mut set.taskbar.seconds, file.flag(key, value));
    }),
    ("taskbar.battery_percent", |set, file, key, value| {
        put(&mut set.taskbar.battery_percent, file.flag(key, value));
    }),
    ("taskbar.hidden_icons", |set, file, key, value| {
        put(&mut set.taskbar.hidden_icons, file.names(key, value, &NamesOf::SIGNS));
    }),
    ("taskbar.desktops_button", |set, file, key, value| {
        put(&mut set.taskbar.desktops_button, file.word(key, value, &DesktopsButton::WORDS));
    }),
    ("taskbar.show_desktop", |set, file, key, value| {
        put(&mut set.taskbar.show_desktop, file.flag(key, value));
    }),
    ("taskbar.look_through", |set, file, key, value| {
        put(&mut set.taskbar.look_through, file.flag(key, value));
    }),
    ("previews.show", |set, file, key, value| {
        put(&mut set.previews.show, file.flag(key, value));
    }),
    ("previews.size", |set, file, key, value| {
        put(&mut set.previews.size, file.word(key, value, &PreviewSize::WORDS));
    }),
    ("previews.wait_ms", |set, file, key, value| {
        put(&mut set.previews.wait_ms, file.whole(key, value, &WAITS));
    }),
    ("previews.peek", |set, file, key, value| {
        put(&mut set.previews.peek, file.flag(key, value));
    }),
    ("switcher.desktops", |set, file, key, value| {
        put(&mut set.switcher.desktops, file.word(key, value, &Reach::WORDS));
    }),
    ("switcher.screens", |set, file, key, value| {
        put(&mut set.switcher.screens, file.word(key, value, &Reach::WORDS));
    }),
    ("switcher.minimized", |set, file, key, value| {
        put(&mut set.switcher.minimized, file.flag(key, value));
    }),
    ("spread.minimized", |set, file, key, value| {
        put(&mut set.spread.minimized, file.flag(key, value));
    }),
    ("spread.titles", |set, file, key, value| {
        put(&mut set.spread.titles, file.flag(key, value));
    }),
    ("super_menu.pinned", |set, file, key, value| {
        put(&mut set.super_menu.pinned, file.pins(key, value));
    }),
    ("super_menu.show_pinned", |set, file, key, value| {
        put(&mut set.super_menu.show_pinned, file.flag(key, value));
    }),
    ("super_menu.show_recent", |set, file, key, value| {
        put(&mut set.super_menu.show_recent, file.flag(key, value));
    }),
    ("super_menu.show_all", |set, file, key, value| {
        put(&mut set.super_menu.show_all, file.flag(key, value));
    }),
    ("super_menu.show_person", |set, file, key, value| {
        put(&mut set.super_menu.show_person, file.flag(key, value));
    }),
    ("super_menu.places", |set, file, key, value| {
        put(&mut set.super_menu.places, file.places(key, value));
    }),
    ("super_menu.power_button", |set, file, key, value| {
        put(&mut set.super_menu.power_button, file.word(key, value, &PowerButton::WORDS));
    }),
    ("wallpaper.picture", |set, file, key, value| {
        put(&mut set.wallpaper.picture, file.picture(key, value));
    }),
    ("wallpaper.fit", |set, file, key, value| {
        put(&mut set.wallpaper.fit, file.word(key, value, &Fit::WORDS));
    }),
    ("wallpaper.span", |set, file, key, value| {
        put(&mut set.wallpaper.span, file.flag(key, value));
    }),
    ("wallpaper.match_theme", |set, file, key, value| {
        put(&mut set.wallpaper.match_theme, file.flag(key, value));
    }),
    ("wallpaper.slide_minutes", |set, file, key, value| {
        put(&mut set.wallpaper.slide_minutes, file.whole(key, value, &SLIDE_MINUTES));
    }),
    ("wallpaper.slide_folder", |set, file, key, value| {
        put(&mut set.wallpaper.slide_folder, file.folder(key, value));
    }),
    ("wallpaper.screens", |set, file, key, value| {
        file.wallpapers(key, value, &mut set.wallpaper.screens);
    }),
    ("menus.hidden", |set, file, key, value| {
        put(&mut set.hidden_lines, file.hidden_lines(key, value));
    }),
    ("clipboard.history", |set, file, key, value| {
        put(&mut set.clipboard.history, file.flag(key, value));
    }),
    ("clipboard.hours", |set, file, key, value| {
        put(&mut set.clipboard.hours, file.whole(key, value, &CLIPBOARD_HOURS));
    }),
    ("session.open_again", |set, file, key, value| {
        put(&mut set.session.open_again, file.flag(key, value));
    }),
    ("session.startup", |set, file, key, value| {
        put(&mut set.session.startup, file.launchers(key, value, STARTUP_MOST));
    }),
    ("session.startup_off", |set, file, key, value| {
        put(&mut set.session.startup_off, file.launchers(key, value, STARTUP_MOST));
    }),
    ("center.tiles", |set, file, key, value| {
        put(&mut set.center.tiles, file.names(key, value, &NamesOf::TILES));
    }),
    ("clock.week_numbers", |set, file, key, value| {
        put(&mut set.clock.week_numbers, file.flag(key, value));
    }),
    ("icons.show", |set, file, key, value| {
        put(&mut set.icons.show, file.flag(key, value));
    }),
    ("icons.items", |set, file, key, value| {
        put(&mut set.icons.items, file.icon_items(key, value));
    }),
    ("icons.size", |set, file, key, value| {
        put(&mut set.icons.size, file.whole(key, value, &ICON_SIZES));
    }),
    ("icons.grid", |set, file, key, value| {
        put(&mut set.icons.grid, file.flag(key, value));
    }),
    ("icons.arrange", |set, file, key, value| {
        put(&mut set.icons.arrange, file.flag(key, value));
    }),
    ("icons.sort", |set, file, key, value| {
        put(&mut set.icons.sort, file.word(key, value, &Sort::WORDS));
    }),
    ("icons.one_press", |set, file, key, value| {
        put(&mut set.icons.one_press, file.flag(key, value));
    }),
    ("icons.screens", |set, file, key, value| {
        put(&mut set.icons.screens, file.word(key, value, &IconScreens::WORDS));
    }),
    ("icons.files", |set, file, key, value| {
        put(&mut set.icons.files, file.flag(key, value));
    }),
    ("icons.home", |set, file, key, value| {
        put(&mut set.icons.home, file.flag(key, value));
    }),
    ("icons.computer", |set, file, key, value| {
        put(&mut set.icons.computer, file.flag(key, value));
    }),
    ("icons.trash", |set, file, key, value| {
        put(&mut set.icons.trash, file.flag(key, value));
    }),
    ("icons.drives", |set, file, key, value| {
        put(&mut set.icons.drives, file.flag(key, value));
    }),
    ("desktops", |set, file, key, value| {
        file.desktops(key, value, &mut set.desktops);
    }),
];

/// What a list of names is of, as a mistake in it is said.
struct NamesOf {
    one: &'static str,
    all: &'static str,
    most: usize,
}

impl NamesOf {
    const TILES: NamesOf = NamesOf { one: "a tile", all: "tiles", most: TILES_MOST };
    const SIGNS: NamesOf = NamesOf { one: "an icon", all: "icons", most: SIGNS_MOST };
}

/// Whether `id` can be a launcher's ID: `BUNDLE/LAUNCHER`, or a word alone
/// for one of the system's own. A bundle of one line of versions has that
/// line in its ID, as `org.python.python@3.13`, and what is said of the app of
/// a later maker of its ID has that maker's number behind it, as
/// `org.example.chat~2` (ADR 1291).
#[must_use]
pub fn names_a_launcher(id: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
    };
    let bundle = |said: &str| {
        let (full, maker) = said.split_once('~').map_or((said, None), |(id, its)| (id, Some(its)));
        let number = |its: &str| !its.is_empty() && its.bytes().all(|byte| byte.is_ascii_digit());
        let (id, line) = full.split_once('@').map_or((full, None), |(id, line)| (id, Some(line)));
        word(id) && line.is_none_or(word) && maker.is_none_or(number)
    };
    id.len() <= LAUNCHER_MOST
        && id.split_once('/').map_or_else(|| word(id), |(its, own)| bundle(its) && word(own))
}

/// Whether `key` can be a screen's.
fn names_a_screen(key: &str) -> bool {
    !key.is_empty() && key.len() <= SCREEN_MOST && !key.chars().any(char::is_control)
}

/// The word by which Settings is asked for the picture of one desktop's own:
/// the name of its screen, `screen`, in small letters, with a dash for each
/// character that is no ASCII letter or digit, and the desktop's `number`
/// from 1.
#[must_use]
pub fn desktop_word(screen: &str, number: u32) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
    let screen: String = screen.chars().map(plain).collect();
    format!("{screen}-{number}")
}

/// The picture `text` names.
fn picture_of(text: &str) -> Option<Picture> {
    let plain = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit();
    if let Some(color) = text.strip_prefix('#') {
        let right = color.len() == 6 && color.bytes().all(|byte| byte.is_ascii_hexdigit());
        let color = right.then(|| u32::from_str_radix(color, 16).ok()).flatten();
        return color.map(Picture::Color);
    }
    if text.starts_with('/') {
        let right = text.len() <= PATH_MOST && !text.chars().any(char::is_control);
        return right.then(|| Picture::File(PathBuf::from(text)));
    }
    let name = text.len() <= 64
        && text.starts_with(plain)
        && text.chars().all(|letter| plain(letter) || letter == '-');
    name.then(|| Picture::Named(text.to_owned()))
}

/// What desktop.json has that windowd.json does not.
impl Reading<'_> {
    /// `value`, which is to be a list of launchers' IDs. One that is in it
    /// twice is pinned once.
    fn pins(&mut self, key: &str, value: &Value) -> Option<Vec<String>> {
        let Some(list) = value.as_array() else {
            self.complain(key, format_args!("is {value}, not a list of launchers"));
            return None;
        };
        let mut pins: Vec<String> = Vec::new();
        for entry in list {
            let Some(id) = entry.as_str().filter(|id| names_a_launcher(id)) else {
                self.complain(
                    key,
                    format_args!(
                        "has {entry}, not a launcher such as \"org.dukovo.mosaic/main\" or \
                         \"terminal\""
                    ),
                );
                continue;
            };
            if pins.iter().any(|pin| pin == id) {
                continue;
            }
            if pins.len() == PINS_MOST {
                self.complain(key, format_args!("has more than {PINS_MOST} launchers"));
                break;
            }
            pins.push(id.to_owned());
        }
        Some(pins)
    }

    /// `value`, which is to be a list of names, of tiles or of icons. A
    /// name that nothing here has stays: a later version may have it. One
    /// that is in the list twice counts once.
    fn names(&mut self, key: &str, value: &Value, of: &NamesOf) -> Option<Vec<String>> {
        let NamesOf { one, all, most } = of;
        let Some(list) = value.as_array() else {
            self.complain(key, format_args!("is {value}, not a list of {all}"));
            return None;
        };
        let plain = |name: &str| {
            let fits =
                |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
            !name.is_empty() && name.len() <= NAME_MOST && name.bytes().all(fits)
        };
        let mut names: Vec<String> = Vec::new();
        for entry in list {
            let Some(name) = entry.as_str().filter(|name| plain(name)) else {
                self.complain(key, format_args!("has {entry}, not {one} such as \"network\""));
                continue;
            };
            if names.iter().any(|other| other == name) {
                continue;
            }
            if names.len() == *most {
                self.complain(key, format_args!("has more than {most} {all}"));
                break;
            }
            names.push(name.to_owned());
        }
        Some(names)
    }

    /// `value`, which is to be a screen's key.
    fn screen(&mut self, key: &str, value: &Value) -> Option<String> {
        let screen = value.as_str().filter(|screen| names_a_screen(screen));
        if screen.is_none() {
            self.complain(
                key,
                format_args!("is {value}, not a screen such as \"DEL U2720Q\" or \"virtio0/0\""),
            );
        }
        screen.map(str::to_owned)
    }

    /// `value`, which is to be the name of a picture or a file's path.
    fn picture(&mut self, key: &str, value: &Value) -> Option<Picture> {
        let picture = value.as_str().and_then(picture_of);
        if picture.is_none() {
            self.complain(
                key,
                format_args!(
                    "is {value}, not a picture's name such as \"twilight\", a file's whole path or \
                     a color such as \"#1b3a5c\""
                ),
            );
        }
        picture
    }

    /// `value`, which is to be a folder's whole path, or nothing for none.
    fn folder(&mut self, key: &str, value: &Value) -> Option<Option<PathBuf>> {
        if value.is_null() {
            return Some(None);
        }
        let path = match value.as_str().and_then(picture_of) {
            Some(Picture::File(path)) => Some(path),
            _ => None,
        };
        if path.is_none() {
            self.complain(key, format_args!("is {value}, not a folder's whole path or null"));
        }
        path.map(Some)
    }

    /// `value`, which is to be an object of desktops' numbers and the
    /// picture of each, which is laid over `desktops`.
    fn desktop_pictures(
        &mut self,
        key: &str,
        value: &Value,
        desktops: &mut BTreeMap<u32, Picture>,
    ) {
        let Some(entries) = self.object(key, value) else { return };
        for (number, value) in entries {
            let Some(at) = number.parse().ok().filter(|at| (1..=DESKTOPS_MOST as u32).contains(at))
            else {
                let range = format_args!("a desktop's number from 1 to {DESKTOPS_MOST}");
                self.complain(key, format_args!("has an entry whose key is not {range}"));
                continue;
            };
            if let Some(picture) = self.picture(&format!("{key}.{number}"), value) {
                desktops.insert(at, picture);
            }
        }
    }

    /// `value`, which is to be an object of screens' names and the list of
    /// each one's desktops, which takes the place of the list in `screens`.
    fn desktops(&mut self, key: &str, value: &Value, screens: &mut BTreeMap<String, Vec<String>>) {
        let Some(entries) = self.object(key, value) else { return };
        for (screen, value) in entries {
            if !names_a_screen(screen) {
                self.complain(key, "has an entry whose key cannot be a screen's");
                continue;
            }
            if screens.len() == SCREENS_MOST && !screens.contains_key(screen) {
                self.complain(key, format_args!("has more than {SCREENS_MOST} screens"));
                break;
            }
            let key = format!("{key}.{screen}");
            let Some(list) = value.as_array() else {
                self.complain(&key, "is not a list of desktops");
                continue;
            };
            if list.len() > DESKTOPS_MOST {
                self.complain(&key, format_args!("has more than {DESKTOPS_MOST} desktops"));
            }
            let row = list.iter().take(DESKTOPS_MOST).enumerate();
            let names = row.map(|(at, entry)| self.desktop(&format!("{key}.{at}"), entry));
            screens.insert(screen.clone(), names.collect());
        }
    }

    /// The name of the desktop `value`, which is to be an object; empty for
    /// one that has none or a wrong one.
    fn desktop(&mut self, key: &str, value: &Value) -> String {
        let mut name = String::new();
        for (within, value) in self.object(key, value).into_iter().flatten() {
            let key = format!("{key}.{within}");
            if within != "name" {
                self.complain(&key, "is not a setting the desktop knows");
                continue;
            }
            let right = |name: &&str| {
                name.len() <= DESKTOP_NAME_MOST && !name.chars().any(char::is_control)
            };
            match value.as_str().filter(right) {
                Some(read) => read.clone_into(&mut name),
                None => self.complain(
                    &key,
                    format_args!("is {value}, not a name of at most {DESKTOP_NAME_MOST} bytes"),
                ),
            }
        }
        name
    }

    /// `value`, which is to be an object of screens' keys and what each
    /// has of its own, which is laid over `screens`.
    fn wallpapers(
        &mut self,
        key: &str,
        value: &Value,
        screens: &mut BTreeMap<String, ScreenWallpaper>,
    ) {
        let Some(entries) = self.object(key, value) else { return };
        for (screen, value) in entries {
            if !names_a_screen(screen) {
                self.complain(key, "has an entry whose key cannot be a screen's");
                continue;
            }
            if screens.len() == SCREENS_MOST && !screens.contains_key(screen) {
                self.complain(key, format_args!("has more than {SCREENS_MOST} screens"));
                break;
            }
            let key = format!("{key}.{screen}");
            let Some(entry) = self.object(&key, value) else { continue };
            let set = screens.entry(screen.clone()).or_default();
            for (within, value) in entry {
                let key = format!("{key}.{within}");
                match within.as_str() {
                    "picture" => set.picture = self.picture(&key, value).or(set.picture.take()),
                    "fit" => set.fit = self.word(&key, value, &Fit::WORDS).or(set.fit),
                    "desktops" => self.desktop_pictures(&key, value, &mut set.desktops),
                    _ => self.complain(&key, "is not a setting the desktop knows"),
                }
            }
        }
    }
}

impl Laid for Desktop {
    const SYSTEM: &'static str = SYSTEM;
    const KEYS: &'static [(&'static str, Lay<Desktop>)] = KEYS;
    const KNOWN_BY: &'static str = "the desktop";
    const EXAMPLE: &'static str = "wallpaper.picture";

    fn built() -> Desktop {
        Desktop::built()
    }

    fn fixed(&mut self) -> &mut BTreeSet<String> {
        &mut self.fixed
    }
}

impl Desktop {
    /// The settings where neither file sets any: those of the default, with
    /// the launchers pinned that the system comes with
    /// (comes-with.toml(5)).
    pub fn built() -> Desktop {
        let mut desktop = Desktop::default();
        let text = fs::read_to_string(Path::new("/system").join(comes_with::FILE));
        // A list that does not read pins nothing. bundled(8) says why.
        if let Some(list) = text.ok().and_then(|text| comes_with::from_toml(&text).ok()) {
            desktop.pin_first(&list);
        }
        desktop
    }

    /// Pins what `list` has pinned after the first pin, which is Atlas.
    fn pin_first(&mut self, list: &ComesWith) {
        let pins: Vec<String> = list.bundles.iter().filter_map(Bundle::pin).collect();
        for pinned in [&mut self.taskbar.pinned, &mut self.super_menu.pinned] {
            let fitting = pins.iter().filter(|id| names_a_launcher(id)).cloned();
            pinned.splice(1..1, fitting);
        }
    }

    /// Lays the settings of `text`, the JSON of the file `file`, over
    /// these: `whose` says if it is the system's file or the person's.
    /// Returns what is wrong in the text, a line for each thing; a key
    /// that is wrong stays as it was, and so does one that is fixed.
    pub fn lay(&mut self, file: &str, text: &str, whose: Whose) -> Vec<String> {
        laid::lay(self, file, text, whose)
    }

    /// Whether the system's file fixes the key `key`, such as
    /// `wallpaper.picture`: the person's file does not change it, so a
    /// program offers no change of it.
    pub fn is_fixed(&self, key: &str) -> bool {
        self.fixed.contains(key)
    }

    /// The settings of the system's file `system` with the person's
    /// `personal` laid over them, and what is wrong in the two. A file
    /// that is not there is not wrong.
    pub fn read(system: &Path, personal: Option<&Path>) -> (Desktop, Vec<String>) {
        laid::read_both(system, personal)
    }
}

#[cfg(test)]
mod known;

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings of the system's file with `system` and the person's
    /// with `person`, and what is wrong in them.
    fn laid(system: &str, person: &str) -> (Desktop, Vec<String>) {
        let mut desktop = Desktop::default();
        let mut wrong = desktop.lay("system", system, Whose::System);
        wrong.extend(desktop.lay("person", person, Whose::Person));
        (desktop, wrong)
    }

    #[test]
    fn what_the_system_comes_with_is_pinned_after_atlas_until_the_person_pins() {
        let list = "comes_with_version = 1\n\
            [[bundle]]\nid = \"org.example.browser\"\nkey = \"k\"\ncatalog = \"dukovo\"\n\
            with = \"desktop\"\npinned = \"browser\"\n\
            [[bundle]]\nid = \"org.example.engine\"\nkey = \"k\"\ncatalog = \"dukovo\"\n\
            with = \"desktop\"\npinned = \"no launcher\"\n";
        let mut desktop = Desktop::default();
        desktop.pin_first(&comes_with::from_toml(list).unwrap());
        let browser = "org.example.browser/browser";
        assert_eq!(desktop.taskbar.pinned, ["atlas", browser, "terminal", "settings"]);
        assert_eq!(desktop.super_menu.pinned, ["atlas", browser, "terminal", "settings", "help"]);
        let wrong = desktop.lay("p", r#"{"taskbar": {"pinned": ["settings"]}}"#, Whose::Person);
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(desktop.taskbar.pinned, ["settings"]);
    }

    #[test]
    fn with_no_key_the_settings_are_as_built() {
        let (desktop, wrong) = laid("{}", "{}");
        assert_eq!((&desktop, wrong), (&Desktop::default(), vec![]));
        assert_eq!(desktop.wallpaper.picture, Picture::Named("twilight".into()));
        let menu = &desktop.super_menu;
        assert!(menu.show_pinned && menu.show_recent && menu.show_all);
        assert_eq!(menu.power_button, PowerButton::ShutDown);
        assert!(desktop.wallpaper.match_theme && !desktop.wallpaper.span);
        assert_eq!((desktop.wallpaper.fit, desktop.main_screen), (Fit::Fill, None));
    }

    #[test]
    fn the_persons_file_is_laid_over_the_systems_key_by_key() {
        let (desktop, wrong) = laid(
            r#"{"taskbar": {"pinned": ["terminal", "org.dukovo.suits/main"]},
                "main_screen": "virtio0/1",
                "super_menu": {"pinned": [], "show_recent": false, "power_button": "sleep"},
                "wallpaper": {"picture": "dawn", "fit": "fit", "span": true,
                    "screens": {"DEL U2720Q": {"picture": "dusk", "fit": "tile"}}}}"#,
            r#"{"super_menu": {"show_recent": true, "show_all": false},
                "wallpaper": {"picture": "/users/ada/Pictures/sea.jpg", "match_theme": false,
                    "screens": {"DEL U2720Q": {"fit": "center"}, "virtio0/0": {"picture": "fog"}}},
                "main_screen": "DEL U2720Q"}"#,
        );
        assert_eq!(wrong, [""; 0]);
        assert_eq!(desktop.taskbar.pinned, ["terminal", "org.dukovo.suits/main"]);
        assert_eq!(desktop.main_screen.as_deref(), Some("DEL U2720Q"));
        let menu = SuperMenu {
            pinned: vec![],
            show_pinned: true,
            show_recent: true,
            show_all: false,
            show_person: true,
            power_button: PowerButton::Sleep,
            places: Places::default(),
        };
        assert_eq!(desktop.super_menu, menu);
        let wallpaper = &desktop.wallpaper;
        assert_eq!(wallpaper.picture, Picture::File("/users/ada/Pictures/sea.jpg".into()));
        assert_eq!((wallpaper.fit, wallpaper.span, wallpaper.match_theme), (Fit::Fit, true, false));
        let of = |screen: &str| wallpaper.screens[screen].clone();
        let named = |name: &str| Some(Picture::Named(name.into()));
        assert_eq!(
            of("DEL U2720Q"),
            ScreenWallpaper {
                picture: named("dusk"),
                fit: Some(Fit::Center),
                ..ScreenWallpaper::default()
            }
        );
        assert_eq!(
            of("virtio0/0"),
            ScreenWallpaper { picture: named("fog"), ..ScreenWallpaper::default() }
        );
    }

    #[test]
    fn a_mistake_is_said_and_costs_its_own_key_alone() {
        let (desktop, wrong) = laid(
            r#"{"main_screen": "virtio0/0", "wallpaper": {"fit": "fit"}}"#,
            r#"{"main_screen": 1, "taskbar": {"pinned": ["a/b/c", "terminal", 3, "terminal"]},
                "super_menu": {"pinned": "terminal", "show_all": "no", "power_button": "explode"},
                "wallpaper": {"picture": "../sea.jpg", "fit": "zoom", "span": true,
                    "screens": {"": {}, "a": 3, "b": {"fit": "no", "glow": 1}}},
                "clock": 3}"#,
        );
        assert_eq!(
            wrong,
            [
                "person: `clock` is not an object",
                "person: `main_screen` is 1, not a screen such as \"DEL U2720Q\" or \"virtio0/0\"",
                "person: `super_menu.pinned` is \"terminal\", not a list of launchers",
                "person: `super_menu.power_button` is \"explode\", not \"shut-down\", \"restart\", \
                 \"sleep\", \"sign-out\" or \"lock\"",
                "person: `super_menu.show_all` is \"no\", not true or false",
                "person: `taskbar.pinned` has \"a/b/c\", not a launcher such as \
                 \"org.dukovo.mosaic/main\" or \"terminal\"",
                "person: `taskbar.pinned` has 3, not a launcher such as \
                 \"org.dukovo.mosaic/main\" or \"terminal\"",
                "person: `wallpaper.fit` is \"zoom\", not \"fill\", \"fit\", \"stretch\", \
                 \"center\" or \"tile\"",
                "person: `wallpaper.picture` is \"../sea.jpg\", not a picture's name such as \
                 \"twilight\", a file's whole path or a color such as \"#1b3a5c\"",
                "person: `wallpaper.screens` has an entry whose key cannot be a screen's",
                "person: `wallpaper.screens.a` is not an object",
                "person: `wallpaper.screens.b.fit` is \"no\", not \"fill\", \"fit\", \"stretch\", \
                 \"center\" or \"tile\"",
                "person: `wallpaper.screens.b.glow` is not a setting the desktop knows",
            ]
        );
        assert_eq!(desktop.main_screen.as_deref(), Some("virtio0/0"));
        assert_eq!(desktop.taskbar.pinned, ["terminal"]);
        assert_eq!((desktop.wallpaper.fit, desktop.wallpaper.span), (Fit::Fit, true));
        assert_eq!(desktop.super_menu, Desktop::default().super_menu);
    }

    #[test]
    fn a_screen_s_desktops_are_read_by_their_places_and_the_person_s_list_wins() {
        let (desktop, wrong) = laid(
            r#"{"desktops": {"DP-1": [{"name": "Mail"}], "DP-2": [{"name": "Play"}]}}"#,
            r#"{"desktops": {"DP-1": [{"name": "Work"}, {}, {"name": "Music"}]}}"#,
        );
        assert_eq!(wrong, [""; 0]);
        assert_eq!(desktop.desktops["DP-1"], ["Work", "", "Music"]);
        assert_eq!(desktop.desktops["DP-2"], ["Play"]);
    }

    #[test]
    fn a_wrong_desktop_is_said_and_keeps_its_place() {
        let long = "x".repeat(DESKTOP_NAME_MOST + 1);
        let text = serde_json::json!({ "desktops": {
            "": [], "a": 3, "b": [3, {"name": long}, {"name": 1, "color": 2}, {"name": "c"}],
        } });
        let (desktop, wrong) = laid("{}", &text.to_string());
        assert_eq!(desktop.desktops["b"], ["", "", "", "c"]);
        assert_eq!(wrong.len(), 6, "{wrong:?}");
        assert!(!desktop.desktops.contains_key("a"));
        let row = vec![serde_json::json!({}); DESKTOPS_MOST + 1];
        let text = serde_json::json!({ "desktops": { "a": row } }).to_string();
        let (desktop, wrong) = laid("{}", &text);
        assert_eq!((desktop.desktops["a"].len(), wrong.len()), (DESKTOPS_MOST, 1));
    }

    #[test]
    fn a_key_the_system_fixes_is_not_the_persons_to_change() {
        let (desktop, wrong) = laid(
            r#"{"fixed": ["wallpaper.picture", "main_screen", "wallpaper", 7],
                "wallpaper": {"picture": "company"}}"#,
            r#"{"wallpaper": {"picture": "fog", "span": true}, "main_screen": "a",
                "fixed": ["taskbar.pinned"]}"#,
        );
        assert_eq!(
            wrong,
            [
                "system: `fixed` has \"wallpaper\", not a key such as \"wallpaper.picture\"",
                "system: `fixed` has 7, not a key such as \"wallpaper.picture\"",
                "person: `fixed` counts in /system/settings/desktop.json alone",
                "person: `main_screen` is fixed in /system/settings/desktop.json, and stays as it \
                 is there",
                "person: `wallpaper.picture` is fixed in /system/settings/desktop.json, and stays \
                 as it is there",
            ]
        );
        assert_eq!(desktop.wallpaper.picture, Picture::Named("company".into()));
        assert!(desktop.wallpaper.span, "a key beside it is still the person's");
        assert_eq!(desktop.main_screen, None);
        assert!(desktop.is_fixed("wallpaper.picture") && !desktop.is_fixed("taskbar.pinned"));
    }

    #[test]
    fn a_hidden_icon_no_version_here_knows_is_kept_and_passed_over() {
        let person = r#"{"taskbar": {"hidden_icons": ["volume", "bell", "volume", "N o", 3]}}"#;
        let (desktop, wrong) = laid("{}", person);
        assert_eq!(desktop.taskbar.hidden_icons, ["volume", "bell"]);
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        let hidden = AreaIcon::WORDS.map(|(_, icon)| desktop.taskbar.hides(icon));
        assert_eq!(hidden, [false, true, false]);
        assert!(AreaIcon::WORDS.iter().all(|(word, icon)| *word == icon.word()));
    }

    /// The page's list of the keys is this file's table.
    #[test]
    fn the_keys_are_those_of_desktop_json_5() {
        let page = include_str!("../../../../docs/man/desktop.json.5.scd");
        // A key's own lines begin with its name between stars; keys that
        // belong together share a line.
        let terms = page.lines().filter(|line| line.starts_with('*') && line.ends_with('*'));
        let names = terms.flat_map(|line| line.split(", ")).map(|name| name.trim_matches('*'));
        let ours = |name: &&str| {
            let group = |key: &str| key.split('.').next().map(str::to_owned);
            *name != "fixed" && Desktop::keys().any(|key| group(key) == group(name))
        };
        let documented: BTreeSet<&str> = names.filter(ours).collect();
        assert_eq!(documented, Desktop::keys().collect());
    }

    #[test]
    fn with_no_icons_key_settings_and_terminal_stand_on_the_grid_of_the_main_screen() {
        let icons = Desktop::default().icons;
        let launchers: Vec<_> = icons.items.iter().map(|item| item.launcher.as_str()).collect();
        assert_eq!(launchers, ["settings", "terminal"]);
        assert!(icons.show && icons.grid && !icons.arrange && !icons.one_press);
        assert_eq!((icons.size, icons.sort, icons.screens), (48, Sort::None, IconScreens::Main));
    }

    #[test]
    fn an_icon_is_a_launcher_alone_or_with_a_name_and_a_place_that_may_lie_between_cells() {
        let (desktop, wrong) = laid(
            "{}",
            r#"{"icons": {"items": ["help", {"launcher": "terminal", "name": "Shell", "at": [1, 2.5]},
                "help"], "size": 96, "sort": "kind", "screens": "all", "show": false,
                "grid": false, "arrange": true, "one_press": true}}"#,
        );
        assert_eq!(wrong, [""; 0]);
        let icons = desktop.icons;
        let shell = Item {
            launcher: "terminal".into(),
            name: Some("Shell".into()),
            at: Some(At::new(1.0, 2.5)),
        };
        assert_eq!(icons.items, [Item::new("help"), shell.clone()]);
        assert_eq!(
            shell.value(),
            serde_json::json!({ "launcher": "terminal", "name": "Shell", "at": [1, 2.5] })
        );
        assert_eq!((icons.size, icons.sort, icons.screens), (96, Sort::Kind, IconScreens::All));
        assert!(!icons.show && !icons.grid && icons.arrange && icons.one_press);
    }

    #[test]
    fn a_wrong_icon_is_said_and_the_others_stand() {
        let long = "x".repeat(ICON_NAME_MOST + 1);
        let text = serde_json::json!({ "icons": { "size": 31, "items": [
            "a b", 3, {"name": "n"}, {"launcher": "a/x", "name": long, "at": [1], "glow": 1},
            {"launcher": "b/x", "name": "a\nb", "at": [-1, 0]}, "c/x",
        ] } });
        let (desktop, wrong) = laid("{}", &text.to_string());
        let items = desktop.icons.items;
        assert_eq!(items, [Item::new("a/x"), Item::new("b/x"), Item::new("c/x")]);
        assert_eq!((wrong.len(), desktop.icons.size), (9, 48), "{wrong:#?}");
    }

    #[test]
    fn there_are_no_more_icons_than_their_most() {
        let ids: Vec<String> = (0..=ICONS_MOST).map(|at| format!("a/{at}")).collect();
        let text = serde_json::json!({ "icons": { "items": ids } }).to_string();
        let (desktop, wrong) = laid("{}", &text);
        assert_eq!((desktop.icons.items.len(), wrong.len()), (ICONS_MOST, 1));
    }

    #[test]
    fn lists_and_texts_have_a_most() {
        let ids: Vec<String> = (0..=PINS_MOST).map(|at| format!("a/{at}")).collect();
        let text = serde_json::json!({ "taskbar": { "pinned": ids },
            "main_screen": "x".repeat(SCREEN_MOST + 1),
            "wallpaper": { "picture": format!("/{}", "x".repeat(PATH_MOST)) } });
        let (desktop, wrong) = laid("{}", &text.to_string());
        assert_eq!(desktop.taskbar.pinned.len(), PINS_MOST);
        assert_eq!(wrong.len(), 3);
        assert_eq!(
            wrong[1],
            format!("person: `taskbar.pinned` has more than {PINS_MOST} launchers")
        );
        let screens = (0..=SCREENS_MOST).map(|at| (format!("s{at:03}"), serde_json::json!({})));
        let screens = serde_json::Map::from_iter(screens);
        let text = serde_json::json!({ "wallpaper": { "screens": screens } }).to_string();
        let (desktop, wrong) = laid("{}", &text);
        assert_eq!((desktop.wallpaper.screens.len(), wrong.len()), (SCREENS_MOST, 1));
        let long = "a".repeat(LAUNCHER_MOST + 1);
        for wrong in ["", "a b", "a/", "/b", "a/b/c", "a\nb", "a~/b", "a~b/c", "a~2", &long] {
            assert!(!names_a_launcher(wrong), "{wrong:?}");
        }
        for right in ["help", "own/a", "a.b/c", "a.b@3.13/c", "a.b~2/c", "a.b@3~12/c"] {
            assert!(names_a_launcher(right), "{right:?}");
        }
    }

    #[test]
    fn the_tiles_keep_names_that_are_not_known_and_the_week_numbers_are_off() {
        let built = Desktop::default();
        assert_eq!(built.center.tiles, TILES);
        assert!(!built.clock.week_numbers);
        let (desktop, wrong) = laid(
            "{}",
            r#"{"center": {"tiles": ["network", "later-one", "network", "No", 3]},
                "clock": {"week_numbers": true}}"#,
        );
        assert_eq!(desktop.center.tiles, ["network", "later-one"]);
        assert!(desktop.clock.week_numbers);
        assert_eq!(wrong.len(), 2, "{wrong:?}");
    }

    #[test]
    fn the_taskbar_has_every_sign_and_the_date_until_the_person_hides_them() {
        let built = Desktop::default().taskbar;
        assert_eq!((built.hidden_icons, built.date, built.seconds), (vec![], true, false));
        let (desktop, wrong) = laid(
            "{}",
            r#"{"taskbar": {"hidden_icons": ["battery", "later-one", "battery", 3],
                "date": false, "seconds": true}}"#,
        );
        let taskbar = desktop.taskbar;
        assert_eq!(taskbar.hidden_icons, ["battery", "later-one"]);
        assert!(!taskbar.date && taskbar.seconds);
        assert_eq!(
            wrong,
            ["person: `taskbar.hidden_icons` has 3, not an icon such as \"network\""]
        );
        let most: Vec<String> = (0..=SIGNS_MOST).map(|at| "a".repeat(at + 1)).collect();
        let text = serde_json::json!({ "taskbar": { "hidden_icons": most } }).to_string();
        assert_eq!(laid("{}", &text).0.taskbar.hidden_icons.len(), SIGNS_MOST);
    }

    #[test]
    fn both_files_are_read_and_one_that_cannot_be_is_named() {
        let folder = std::env::temp_dir().join(format!("desktop-json-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let (system, person) = (folder.join("system.json"), folder.join("person.json"));
        assert_eq!(Desktop::read(&system, Some(&person)), (Desktop::default(), vec![]));
        fs::write(&system, r#"{"wallpaper": {"fit": "tile"}, "fixed": ["wallpaper.fit"]}"#)
            .unwrap();
        fs::write(&person, r#"{"super_menu": {"show_all": false}}"#).unwrap();
        let (desktop, wrong) = Desktop::read(&system, Some(&person));
        assert_eq!(wrong, [""; 0]);
        assert_eq!((desktop.wallpaper.fit, desktop.super_menu.show_all), (Fit::Tile, false));
        assert!(Desktop::read(&system, None).0.super_menu.show_all);
        fs::write(&person, "[]").unwrap();
        let (_, wrong) = Desktop::read(&system, Some(&person));
        assert_eq!(wrong, [format!("{}: not a JSON object", person.display())]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_key_no_version_here_knows_stays_when_another_is_changed() {
        let before = r#"{"taskbar": {"glow": "top"}, "wallpaper": {"fit": "fit"}}"#;
        let fit = Value::from("tile");
        let after = crate::with(Some(before), &["wallpaper"], "fit", &fit).unwrap();
        assert_eq!(after.trim_end(), before.replace("\"fit\"}", "\"tile\"}"));
        let (desktop, wrong) = laid("{}", &after);
        assert_eq!(wrong, ["person: `taskbar.glow` is not a setting the desktop knows"]);
        assert_eq!(desktop.wallpaper.fit, Fit::Tile);
    }
}
