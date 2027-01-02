// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every token there is, by name, in the order the compact form
//! writes them.
//!
//! The names are the theme file's keys (windowd-theme(5)): the public
//! tokens of DukUI's appendix B first, which [`Token`] names, then the
//! widgets' own, then sizes, corners, control sizes, durations and the
//! text families.

use crate::value::Kind;

/// Names a color of the theme that every app may use, by its purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    /// Body text.
    Text,
    /// Captions and secondary text.
    Muted,
    /// Main instructions and group headers.
    Instruction,
    /// Category headings.
    Category,
    /// Links.
    Link,
    /// A link under the pointer.
    LinkHover,
    /// Accent fills.
    Accent,
    /// The text on an accent fill.
    OnAccent,
    /// The 2 px focus ring.
    Focus,
    /// Success.
    Ok,
    /// Caution.
    Warn,
    /// Failure.
    Bad,
    /// The ground of a success message.
    OkSoft,
    /// The ground of a caution.
    WarnSoft,
    /// The ground of a failure.
    BadSoft,
    /// The ground of a window.
    Background,
    /// The ground of a page.
    Page,
    /// Tiles and panels.
    Pane,
    /// The footer areas of dialogs and command areas.
    Area,
    /// The border of an area.
    AreaBorder,
    /// Tracks and wells.
    Sunken,
    /// The borders of grounds.
    Border,
    /// The borders of controls.
    Control,
    /// What stands out over a scene: the ring around what was chosen in it,
    /// a day that is done. It is the color of a prominent button.
    Highlight,
    /// One of the twelve named colors the person chooses from. Each keeps
    /// 3:1 with the grounds of every scheme.
    Label(NamedColor),
    /// The color of a chart's series, numbered from 1: `series.1` to
    /// `series.8`. A ninth begins again with the first. Each keeps 3:1 with
    /// the grounds of every scheme.
    Series(u8),
}

/// Names one of the twelve colors a theme defines for the person to choose from, for a calendar, a
/// tag or a contact (`Token::Label`), in the theme file's order: its keys number them `label.1` to
/// `label.12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NamedColor {
    /// `label.1`.
    Red,
    /// `label.2`.
    Orange,
    /// `label.3`.
    Yellow,
    /// `label.4`.
    Green,
    /// `label.5`.
    Mint,
    /// `label.6`.
    Teal,
    /// `label.7`.
    Blue,
    /// `label.8`.
    Indigo,
    /// `label.9`.
    Purple,
    /// `label.10`.
    Pink,
    /// `label.11`.
    Brown,
    /// `label.12`.
    Gray,
}

impl NamedColor {
    /// The twelve, in the theme file's order.
    pub const ALL: [NamedColor; 12] = [
        NamedColor::Red,
        NamedColor::Orange,
        NamedColor::Yellow,
        NamedColor::Green,
        NamedColor::Mint,
        NamedColor::Teal,
        NamedColor::Blue,
        NamedColor::Indigo,
        NamedColor::Purple,
        NamedColor::Pink,
        NamedColor::Brown,
        NamedColor::Gray,
    ];

    /// The color the theme file's key `label.{number}` holds, from 1 for
    /// red to 12 for gray; none for another number.
    #[must_use]
    pub fn from_number(number: u8) -> Option<NamedColor> {
        let place = usize::from(number).checked_sub(1)?;
        NamedColor::ALL.get(place).copied()
    }

    /// Its number in the theme file's keys, from 1.
    #[must_use]
    pub fn number(self) -> u8 {
        // Twelve variants, numbered from 0 in order.
        self as u8 + 1
    }
}

/// The place of `label.1` in [`SPECS`].
const FIRST_LABEL: usize = 83;

/// The place of `series.1` in [`SPECS`].
const FIRST_SERIES: usize = FIRST_LABEL + NamedColor::ALL.len();

impl Token {
    /// How many colors a chart's series have before they begin again.
    pub const SERIES: u8 = 8;

    /// Every public token but the numbered ones, in the order of [`SPECS`],
    /// which begins with them.
    pub const ALL: [Token; 24] = [
        Token::Text,
        Token::Muted,
        Token::Instruction,
        Token::Category,
        Token::Link,
        Token::LinkHover,
        Token::Accent,
        Token::OnAccent,
        Token::Focus,
        Token::Ok,
        Token::Warn,
        Token::Bad,
        Token::OkSoft,
        Token::WarnSoft,
        Token::BadSoft,
        Token::Background,
        Token::Page,
        Token::Pane,
        Token::Area,
        Token::AreaBorder,
        Token::Sunken,
        Token::Border,
        Token::Control,
        Token::Highlight,
    ];

    /// The token's name in a theme file and in the compact form.
    pub fn name(self) -> &'static str {
        SPECS[self.place()].name
    }

    /// The token's place in [`SPECS`].
    pub(crate) fn place(self) -> usize {
        match self {
            Token::Label(color) => FIRST_LABEL + usize::from(color.number()) - 1,
            Token::Series(number) => {
                FIRST_SERIES + usize::from(number.saturating_sub(1) % Token::SERIES)
            }
            Token::Text => 0,
            Token::Muted => 1,
            Token::Instruction => 2,
            Token::Category => 3,
            Token::Link => 4,
            Token::LinkHover => 5,
            Token::Accent => 6,
            Token::OnAccent => 7,
            Token::Focus => 8,
            Token::Ok => 9,
            Token::Warn => 10,
            Token::Bad => 11,
            Token::OkSoft => 12,
            Token::WarnSoft => 13,
            Token::BadSoft => 14,
            Token::Background => 15,
            Token::Page => 16,
            Token::Pane => 17,
            Token::Area => 18,
            Token::AreaBorder => 19,
            Token::Sunken => 20,
            Token::Border => 21,
            Token::Control => 22,
            Token::Highlight => 23,
        }
    }
}

/// A token's name and the kind of value it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The name.
    pub name: &'static str,
    /// The kind of its value.
    pub kind: Kind,
}

const fn color(name: &'static str) -> Spec {
    Spec { name, kind: Kind::Color }
}

const fn size(name: &'static str) -> Spec {
    Spec { name, kind: Kind::Size }
}

const fn time(name: &'static str) -> Spec {
    Spec { name, kind: Kind::Duration }
}

/// Every token, in the fixed order of the compact form.
pub const SPECS: [Spec; 144] = [
    color("text"),
    color("muted"),
    color("instruction"),
    color("category"),
    color("link"),
    color("link-hover"),
    color("accent"),
    color("on-accent"),
    color("focus"),
    color("ok"),
    color("warn"),
    color("bad"),
    color("ok-soft"),
    color("warn-soft"),
    color("bad-soft"),
    color("background"),
    color("page"),
    color("pane"),
    color("area"),
    color("area-border"),
    color("sunken"),
    color("border"),
    color("control"),
    color("highlight"),
    color("button.fill.1"),
    color("button.fill.2"),
    color("button.fill.3"),
    color("button.fill.4"),
    color("button.border"),
    color("button.hover.1"),
    color("button.hover.2"),
    color("button.hover.3"),
    color("button.hover.4"),
    color("button.hover.border"),
    color("button.pressed.1"),
    color("button.pressed.2"),
    color("button.pressed.3"),
    color("button.pressed.4"),
    color("button.pressed.border"),
    color("button.prominent.1"),
    color("button.prominent.2"),
    color("button.prominent.3"),
    color("button.prominent.4"),
    color("button.prominent.border"),
    color("button.prominent.text"),
    color("segment.chosen.1"),
    color("segment.chosen.2"),
    color("segment.chosen.3"),
    color("segment.chosen.4"),
    color("segment.chosen.border"),
    color("segment.chosen.text"),
    color("plate.fill"),
    color("plate.border"),
    color("plate.line"),
    color("item.hover.1"),
    color("item.hover.2"),
    color("item.hover.border"),
    color("item.selected.1"),
    color("item.selected.2"),
    color("item.selected.border"),
    color("field.border-top"),
    color("field.border"),
    color("tooltip.fill.1"),
    color("tooltip.fill.2"),
    color("command-bar.1"),
    color("command-bar.2"),
    color("command-bar.border"),
    color("progress.1"),
    color("progress.2"),
    color("progress.3"),
    color("progress.paused.1"),
    color("progress.paused.2"),
    color("progress.paused.3"),
    color("progress.track"),
    color("slider.fill.1"),
    color("slider.fill.2"),
    color("slider.thumb.1"),
    color("slider.thumb.2"),
    color("slider.thumb.border"),
    color("placeholder"),
    color("badge.fill"),
    color("badge.text"),
    color("selection"),
    color("label.1"),
    color("label.2"),
    color("label.3"),
    color("label.4"),
    color("label.5"),
    color("label.6"),
    color("label.7"),
    color("label.8"),
    color("label.9"),
    color("label.10"),
    color("label.11"),
    color("label.12"),
    color("series.1"),
    color("series.2"),
    color("series.3"),
    color("series.4"),
    color("series.5"),
    color("series.6"),
    color("series.7"),
    color("series.8"),
    color("version.added"),
    color("version.added-words"),
    color("version.removed"),
    color("version.removed-words"),
    color("version.moved"),
    color("version.gap"),
    color("chip.fill"),
    color("chip.border"),
    color("chip.lit"),
    color("picture.differs"),
    color("merge.one"),
    color("merge.one-words"),
    color("merge.one-edge"),
    color("merge.other"),
    color("merge.other-words"),
    color("merge.other-edge"),
    Spec { name: "elevation.dialog", kind: Kind::Shadow },
    size("high-contrast.line"),
    size("space.tight"),
    size("space.label"),
    size("space.related"),
    size("space.unrelated"),
    size("space.margin"),
    size("space.section"),
    size("space.indent"),
    size("corner.field"),
    size("corner.button"),
    size("corner.balloon"),
    size("corner.menu"),
    size("corner.window"),
    size("control-size.height"),
    size("control-size.button-width"),
    size("control-size.row"),
    size("control-size.progress"),
    time("motion.short"),
    time("motion.medium"),
    time("motion.long"),
    Spec { name: "motion.ease", kind: Kind::Ease },
    Spec { name: "font.ui", kind: Kind::Families },
    Spec { name: "font.mono", kind: Kind::Families },
    Spec { name: "font.brand", kind: Kind::Families },
];

/// The place of the token `name` in [`SPECS`].
pub fn place(name: &str) -> Option<usize> {
    SPECS.iter().position(|spec| spec.name == name)
}

/// Whether `name` can name a token of a later version: small letters,
/// digits, dots, hyphens and underscores, not longer than 64 bytes.
pub fn is_name(name: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    name.len() <= 64
        && name.bytes().next().is_some_and(plain)
        && name.bytes().all(|byte| plain(byte) || b".-_".contains(&byte))
}
