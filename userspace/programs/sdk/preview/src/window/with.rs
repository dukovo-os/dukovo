// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the preview is shown with: each thing that a person sets, or that
//! their machine says, as the developer chooses it for the app.

use dukui::prelude::*;
use dukui::widget::{Direction, direction_of};
use dukui_host::shown::{Allowed, Clock, LONG_WORDS, Shown};
use dukui_platform::Scheme;

/// The language of the usual look.
pub const ENGLISH: &str = "en-US";
/// The country of the usual look.
const UNITED_STATES: &str = "US";
/// The usual size of the text, in percent.
const REAL_SIZE: u32 = 100;

/// The sizes of text to choose from, in percent: the steps of Dukovo's own
/// setting that a layout breaks at.
pub const TEXT_SIZES: [u32; 5] = [100, 125, 150, 200, 300];
/// The scales of a screen to choose from, in percent.
pub const SCALES: [u32; 5] = [100, 125, 150, 200, 300];
/// The countries to choose from: they write numbers, dates and sums of money
/// in different ways, and measure in different units.
pub const REGIONS: [&str; 8] = ["US", "GB", "DE", "FR", "IN", "JP", "BR", "EG"];

/// The colors the app is in.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// Light words on dark ground.
    #[default]
    Dark,
    /// Dark words on light ground.
    Light,
    /// Few colors, far apart.
    HighContrast,
}

/// The size of the app's first window.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Extent {
    /// As the app opens it.
    #[default]
    Own,
    /// As in a quarter of a small screen.
    Small,
    /// As beside another window.
    Medium,
    /// As on all of a laptop's screen.
    Wide,
}

/// Whether things move on their way.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// They do.
    #[default]
    Full,
    /// They change at once.
    Reduced,
}

/// What the app may do that a person is asked about.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permissions {
    /// The developer answers each question as it comes.
    #[default]
    AsAsked,
    /// Everything.
    Everything,
    /// All but the network.
    NoNetwork,
    /// Nothing.
    Nothing,
}

/// What the app's clock says.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hour {
    /// The time it is.
    #[default]
    Now,
    /// Half a minute before the day ends.
    Midnight,
    /// Half a minute before the year ends.
    YearEnd,
    /// A day that three years of four have not.
    LeapDay,
}

/// The way lines run.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    /// From left to right.
    LeftToRight,
    /// From right to left.
    RightToLeft,
}

/// What a preview can be shown with.
#[derive(Commands)]
#[commands(prefix = "with", model = With)]
pub enum WithCommand {
    /// Shows the app in this theme.
    #[command(view)]
    Theme(Theme),
    /// Shows it with text of this size, in percent.
    #[command(view, range = 50..=400)]
    Text(u32),
    /// Shows it in this language.
    #[command(view)]
    Language(String),
    /// Lays it out in this direction, whatever its language's is.
    #[command(view)]
    Direction(Lines),
    /// Gives its first window this size.
    #[command(view)]
    Size(Extent),
    /// Draws it for a screen of this scale, in percent. With none it is as
    /// this screen's.
    #[command(view)]
    Scale(Option<u32>),
    /// Moves things on their way, or not.
    #[command(view)]
    Motion(Motion),
    /// Lets it do this much.
    #[command(view)]
    Permissions(Permissions),
    /// Has its clock say this.
    #[command(view)]
    Clock(Hour),
    /// Shows it as in this country.
    #[command(view)]
    Region(String),
    /// Shows every message two letters in five longer, or in English again.
    #[command(view, shortcut = "Ctrl+L")]
    LongWords(bool),
    /// Shows it with everything that the variant of this name has.
    #[command(internal)]
    Variant(String),
    /// Shows it as usual again.
    #[command(view, icon = "edit-undo")]
    BackToUsual,
}

/// What the preview is shown with.
#[derive(Clone, Debug, PartialEq)]
pub struct With {
    /// Its colors.
    pub theme: Theme,
    /// The size of its text, in percent.
    pub text: u32,
    /// Its language, as a BCP 47 tag, or the one of long words.
    pub language: String,
    /// The way its lines run, if not as the language is written.
    lines: Option<Lines>,
    /// The size of its first window.
    pub size: Extent,
    /// The scale of its screen in percent, if not this one's.
    pub scale: Option<u32>,
    /// Whether things move.
    pub motion: Motion,
    /// What it may do.
    pub permissions: Permissions,
    /// What its clock says.
    pub clock: Hour,
    /// Where it is, as the two letters of ISO 3166.
    pub region: String,
}

impl Default for With {
    fn default() -> With {
        With {
            theme: Theme::default(),
            text: REAL_SIZE,
            language: ENGLISH.to_owned(),
            lines: None,
            size: Extent::default(),
            scale: None,
            motion: Motion::default(),
            permissions: Permissions::default(),
            clock: Hour::default(),
            region: UNITED_STATES.to_owned(),
        }
    }
}

/// The way lines of `language` run.
fn natural(language: &str) -> Lines {
    match direction_of(language) {
        Direction::LeftToRight => Lines::LeftToRight,
        Direction::RightToLeft => Lines::RightToLeft,
    }
}

impl Extent {
    /// The size in points, its frame and all, if it is not the app's own.
    pub fn points(self) -> Option<(u32, u32)> {
        match self {
            Extent::Own => None,
            Extent::Small => Some((400, 640)),
            Extent::Medium => Some((760, 520)),
            Extent::Wide => Some((1280, 760)),
        }
    }
}

impl With {
    /// What `shown` says. A size that is none of those to choose from is the
    /// app's own, and a time is now.
    pub fn of(shown: &Shown) -> With {
        let pair = |size: dukui_platform::Size| (size.width, size.height);
        let sizes = [Extent::Small, Extent::Medium, Extent::Wide];
        let size = shown
            .size
            .and_then(|size| sizes.into_iter().find(|extent| extent.points() == Some(pair(size))));
        With {
            theme: match shown.scheme {
                Scheme::Light => Theme::Light,
                Scheme::HighContrast => Theme::HighContrast,
                _ => Theme::Dark,
            },
            text: shown.text,
            language: shown.language.clone(),
            lines: shown
                .right_to_left
                .map(|right| if right { Lines::RightToLeft } else { Lines::LeftToRight }),
            size: size.unwrap_or_default(),
            motion: if shown.still { Motion::Reduced } else { Motion::Full },
            permissions: match shown.allowed {
                Allowed::AsAsked => Permissions::AsAsked,
                Allowed::Everything => Permissions::Everything,
                Allowed::NoNetwork => Permissions::NoNetwork,
                Allowed::Nothing => Permissions::Nothing,
            },
            region: shown.region.clone(),
            ..With::default()
        }
    }

    /// The way its lines run.
    pub fn lines(&self) -> Lines {
        self.lines.unwrap_or_else(|| natural(&self.language))
    }

    fn set_lines(&mut self, lines: Lines) {
        self.lines = (lines != natural(&self.language)).then_some(lines);
    }

    /// Whether they run another way than the language is written.
    pub fn has_other_lines(&self) -> bool {
        self.lines.is_some()
    }

    /// Whether every message is made longer.
    pub fn has_long_words(&self) -> bool {
        self.language == LONG_WORDS
    }

    /// How many things are not as usual.
    pub fn changed(&self) -> usize {
        let usual = With::default();
        [
            self.theme != usual.theme,
            self.text != usual.text,
            self.language != usual.language,
            self.lines.is_some(),
            self.size != usual.size,
            self.scale.is_some(),
            self.motion != usual.motion,
            self.permissions != usual.permissions,
            self.clock != usual.clock,
            self.region != usual.region,
        ]
        .into_iter()
        .filter(|changed| *changed)
        .count()
    }

    /// The same as a program is told it, for one on a screen of `scale`
    /// percent whose person's day is `today`.
    pub fn shown(&self, scale: u32, today: Date) -> Shown {
        Shown {
            scheme: match self.theme {
                Theme::Dark => Scheme::Dark,
                Theme::Light => Scheme::Light,
                Theme::HighContrast => Scheme::HighContrast,
            },
            text: self.text,
            language: self.language.clone(),
            right_to_left: self.lines.map(|lines| lines == Lines::RightToLeft),
            size: self.size.points().map(|(width, height)| dukui_platform::Size { width, height }),
            scale: f64::from(self.scale.unwrap_or(scale)) / 100.0,
            still: self.motion == Motion::Reduced,
            allowed: match self.permissions {
                Permissions::AsAsked => Allowed::AsAsked,
                Permissions::Everything => Allowed::Everything,
                Permissions::NoNetwork => Allowed::NoNetwork,
                Permissions::Nothing => Allowed::Nothing,
            },
            clock: self.clock.at(today).map_or(Clock::Now, |at| Clock::From(at.to_string())),
            region: self.region.clone(),
        }
    }
}

impl Hour {
    /// The time it is, for a person whose day is `today`, if not now.
    fn at(self, today: Date) -> Option<DateTime> {
        const LATE: Time = Time::new(23, 59).with_second(30);
        const NOON: Time = Time::new(12, 0);
        match self {
            Hour::Now => None,
            Hour::Midnight => Some(today.at(LATE)),
            Hour::YearEnd => Some(Date::new(today.year(), 12, 31)?.at(LATE)),
            Hour::LeapDay => {
                let day = (today.year()..).find_map(|year| Date::new(year, 2, 29))?;
                Some(day.at(NOON))
            }
        }
    }
}

impl Model for With {
    type Command = WithCommand;

    fn run(&mut self, command: WithCommand, _cx: &mut ModelCx<With>) {
        match command {
            WithCommand::Theme(theme) => self.theme = theme,
            WithCommand::Text(size) => self.text = size,
            WithCommand::Language(language) => self.language = language,
            WithCommand::Direction(lines) => self.set_lines(lines),
            WithCommand::Size(size) => self.size = size,
            WithCommand::Scale(scale) => self.scale = scale,
            WithCommand::Motion(motion) => self.motion = motion,
            WithCommand::Permissions(permissions) => self.permissions = permissions,
            WithCommand::Clock(clock) => self.clock = clock,
            WithCommand::Region(region) => self.region = region,
            WithCommand::LongWords(long) => {
                let language = if long { LONG_WORDS } else { ENGLISH };
                language.clone_into(&mut self.language);
            }
            WithCommand::Variant(name) => {
                let mut variants = app_watch::variants().into_iter();
                if let Some(variant) = variants.find(|variant| variant.name == name) {
                    *self = With::of(&variant.shown);
                }
            }
            WithCommand::BackToUsual => *self = With::default(),
        }
    }

    fn command_state(&self, command: &WithCommand) -> CommandState {
        match command {
            WithCommand::BackToUsual if self.changed() == 0 => {
                CommandState::unavailable(t!("with-is-usual"))
            }
            _ => CommandState::available(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        Date::new(2026, 12, 24).unwrap()
    }

    #[test]
    fn as_usual_a_program_is_told_nothing_but_this_screens_scale() {
        let shown = With::default().shown(200, today());
        assert_eq!(shown, Shown { scale: 2.0, ..Shown::default() });
        assert_eq!(With::default().changed(), 0);
    }

    #[test]
    fn each_variant_can_be_shown_alive_with_all_that_it_has() {
        for variant in app_watch::variants() {
            let with = With::of(&variant.shown);
            assert_eq!(with.shown(100, today()), variant.shown, "{}", variant.name);
        }
    }

    #[test]
    fn a_direction_that_is_the_languages_own_is_no_change() {
        let mut with = With { language: "ar".into(), ..With::default() };
        assert_eq!((with.lines(), with.changed()), (Lines::RightToLeft, 1));
        with.set_lines(Lines::RightToLeft);
        assert_eq!(with.changed(), 1);
        with.set_lines(Lines::LeftToRight);
        assert_eq!((with.changed(), with.shown(100, today()).right_to_left), (2, Some(false)));
    }

    #[test]
    fn a_day_of_each_kind_is_never_one_that_was_left_out() {
        let at = |hour: Hour| hour.at(today()).map(|at| (at.date(), at.time()));
        assert_eq!(at(Hour::Now), None);
        assert_eq!(at(Hour::LeapDay).unwrap().0, Date::new(2028, 2, 29).unwrap());
        assert_eq!(at(Hour::YearEnd).unwrap().0, Date::new(2026, 12, 31).unwrap());
        assert_eq!(at(Hour::Midnight).unwrap().1, Time::new(23, 59).with_second(30));
    }
}
