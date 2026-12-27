// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one table of a frame's sizes and colours (ADR 0719), and of
//! those of what windowd shows over the windows, read from a theme
//! file (ADR 0870).
//!
//! Nothing in the library or in windowd holds a size or a colour of
//! the frame: they are the keys of `themes/dukovo.toml`, which is
//! built in, and of a theme file a person lays over it
//! ([`Source::laid_over`]). A file holds three schemes, dark, light
//! and high contrast (ADR 0871), and the window colours a person
//! chooses among. [`Source::theme`] gives the [`Theme`] of one scheme
//! in one window colour at one intensity (ADR 0872), which is what
//! everything that draws takes. [`Theme::basic`] is the built-in theme
//! as it is before a person chooses anything: dark, in Twilight.
//!
//! The `app` tables of the file (`[app]`, `[light.app]` and
//! `[high-contrast.app]`) are the tokens of the programs' own windows.
//! They are not part of a [`Theme`]: `dukui-tokens` reads them, so a
//! wrong key is refused by file and key, and [`Source::app_tokens`]
//! gives the table of one scheme.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use dukui_tokens::Resolved;
use serde::Deserialize;
use toml::{Table, Value};

use crate::canvas::{Colour, Rect};
use crate::colour::{Designed, Turn, close_in_hue};
use crate::letters::Face;
use crate::zoom::{By, Zoom};

/// A fill that changes from the top of a box to its bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Fill {
    /// The colour of the first row.
    pub top: Colour,
    /// A row at which the fill has reached a colour of its own, if it
    /// does not go straight from top to bottom.
    #[serde(default)]
    pub knee: Option<(i32, Colour)>,
    /// The colour of the last row.
    pub bottom: Colour,
}

impl Fill {
    /// The colour of row `row` of a box of `rows` rows.
    pub fn at(&self, row: i32, rows: i32) -> Colour {
        let between = |from: Colour, to: Colour, row: i32, rows: i32| {
            let rows = rows.max(1);
            from.towards(to, (row.clamp(0, rows) * 255 / rows) as u8)
        };
        match self.knee {
            Some((knee, colour)) if row < knee => between(self.top, colour, row, knee),
            Some((knee, colour)) => between(colour, self.bottom, row - knee, rows - 1 - knee),
            None => between(self.top, self.bottom, row, rows - 1),
        }
    }
}

impl Fill {
    /// The fill with its knee at the row it is at when every length
    /// is made larger by `by`.
    const fn scaled(self, by: By) -> Fill {
        match self.knee {
            Some((knee, colour)) => Fill { knee: Some((by.of(knee), colour)), ..self },
            None => self,
        }
    }
}

/// A button's fill: glass that is lit from above, in two halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Glass {
    /// The colours at the top, just above the middle, just below it and
    /// at the bottom.
    pub stops: [Colour; 4],
    /// The line just inside the button's edge.
    pub ring: Colour,
}

impl Glass {
    /// Where the upper half ends and the lower begins, in 100ths of
    /// the button's height.
    const HALVES: (i32, i32) = (48, 52);

    /// The colour of row `row` of a button of `rows` rows.
    pub fn at(&self, row: i32, rows: i32) -> Colour {
        let [top, above, below, bottom] = self.stops;
        // A row is where its middle is, in 200ths of the height.
        let at = (row * 200 + 100) / rows.max(1);
        let (upper, lower) = (Glass::HALVES.0 * 2, Glass::HALVES.1 * 2);
        let share = |from: i32, to: i32| ((at - from) * 255 / (to - from)).clamp(0, 255) as u8;
        if at < upper {
            top.towards(above, share(0, upper))
        } else if at < lower {
            above.towards(below, share(upper, lower))
        } else {
            below.towards(bottom, share(lower, 200))
        }
    }

    /// The glass with every colour `share` of 255 of the way to
    /// `colour`: lit under the pointer, or dimmed while pressed.
    #[must_use]
    pub fn towards(&self, colour: Colour, share: u8) -> Glass {
        Glass {
            stops: self.stops.map(|stop| stop.towards(colour, share)),
            ring: self.ring.towards(colour, share),
        }
    }

    /// The glass `share` of 255 of the way to `other`: a button whose
    /// fill is on its way to another.
    #[must_use]
    pub fn mixed(&self, other: &Glass, share: u8) -> Glass {
        let mut stops = self.stops;
        for (stop, to) in stops.iter_mut().zip(other.stops) {
            *stop = stop.towards(to, share);
        }
        Glass { stops, ring: self.ring.towards(other.ring, share) }
    }
}

/// What differs between the frame of the window the person works in and
/// the frames of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Tone {
    /// The frame's fill.
    pub fill: Fill,
    /// The line inside the frame's edge.
    pub line: Colour,
    /// How wide that line is.
    pub line_width: i32,
    /// How far inside the edge it starts: the fill shows between.
    pub line_inset: i32,
    /// The line outside the frame.
    pub outline: Colour,
    /// How wide that line is.
    pub edge: i32,
    /// The title.
    pub title: Colour,
    /// The copy of the title a row lower, which sets it off. One that
    /// covers nothing is not drawn.
    pub title_shadow: Colour,
    /// The dot before the title of a window with changes not saved, if
    /// it is not the title's own.
    #[serde(default)]
    pub unsaved: Option<Colour>,
    /// How many rows under the frame its shadow shows.
    pub shadow_rows: i32,
    /// The shadow.
    pub shadow: Colour,
    /// The mark on minimize and on maximize.
    pub mark: Colour,
    /// The mark on close.
    pub close_mark: Colour,
    /// Minimize and maximize.
    pub buttons: Glass,
    /// Close.
    pub close: Glass,
    /// Minimize or maximize under the pointer, if that is not the
    /// button's fill made lighter ([`Theme::lit`]). Of the tones of a
    /// frame the active one's counts: a button under the pointer is
    /// the same in every window.
    #[serde(default)]
    pub hot: Option<Glass>,
    /// Minimize or maximize while pressed, if not the fill made darker.
    #[serde(default)]
    pub pressed: Option<Glass>,
    /// Close under the pointer, likewise.
    #[serde(default)]
    pub close_hot: Option<Glass>,
    /// Close while pressed, likewise.
    #[serde(default)]
    pub close_pressed: Option<Glass>,
    /// The mark on a button under the pointer or pressed, if it is not
    /// the mark of the button at rest.
    #[serde(default)]
    pub hot_mark: Option<Colour>,
}

/// What marks the frame of an elevated window, which a program of
/// root's shows in a desktop that is not root's (ADR 0843): colours of
/// its own, which no window colour a person chooses comes near
/// (ADR 0875), a shield in the icon's place and a word before the
/// title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Elevated {
    /// The frame of an elevated window the person works in.
    pub active: Tone,
    /// The frames of the other elevated windows.
    pub inactive: Tone,
    /// The ring just outside the content.
    pub content_ring: Colour,
    /// The line at the buttons' sides and bottom.
    pub button_line: Colour,
    /// The shield's fill, in the window the person works in and in the
    /// others.
    pub shield: [Colour; 2],
    /// The shield's edge and the tick on it.
    pub shield_edge: Colour,
    /// The fill of the box the word stands in.
    pub word_fill: Colour,
    /// The line around that box, in the window the person works in and
    /// in the others.
    pub word_line: [Colour; 2],
    /// The word's colour, likewise.
    #[serde(rename = "word-color")]
    pub word_colour: [Colour; 2],
    /// The radius of the box's corners.
    pub word_radius: i32,
    /// The room between the box's line and the word, at its sides and
    /// above and below it.
    pub word_room: (i32, i32),
}

/// The sizes and colours of the boxes windowd shows over the windows:
/// the window menu, the list of windows and the picker of layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Panel {
    /// The box's fill.
    pub fill: Fill,
    /// The line around it.
    pub line: Colour,
    /// The line between groups of lines.
    pub rule: Colour,
    /// The width of the list of windows.
    pub list_width: i32,
    /// The radius of its corners.
    pub radius: i32,
    /// The room between its edge and its lines.
    pub padding: i32,
    /// The height of a line.
    pub row: i32,
    /// The radius of the corners of the line that is chosen.
    pub row_radius: i32,
    /// The height of the room a line between groups takes.
    pub gap: i32,
    /// How far the line between groups ends from the lines' sides.
    pub gap_inset: i32,
    /// The room left of a line's words, where a tick shows.
    pub indent: i32,
    /// The room right of a line's words.
    pub margin: i32,
    /// A line's words.
    pub words: Colour,
    /// The words of a line that cannot be chosen.
    pub words_off: Colour,
    /// The words that name a line's key.
    pub key: Colour,
    /// The fill of the line the pointer or the keys are on.
    pub chosen: Colour,
    /// The line around that line.
    pub chosen_line: Colour,
    /// That line's words.
    pub chosen_words: Colour,
    /// The name of the keys on that line.
    pub chosen_key: Colour,
    /// The width and the height of a picture of the picker of layouts.
    pub picture: (i32, i32),
    /// The room between two pictures.
    pub picture_gap: i32,
    /// The room between two divisions of a picture.
    pub picture_room: i32,
    /// The room between the picker's name and its pictures.
    pub caption_room: i32,
    /// The line outside the box.
    pub outline: Colour,
    /// How many rows under the box its shadow shows.
    pub shadow_rows: i32,
    /// The shadow.
    pub shadow: Colour,
    /// The ground of a picture of a window, and the line around it.
    pub target: Colour,
    /// See [`Panel::target`].
    pub target_line: Colour,
    /// The zones in the pictures of layouts.
    pub zone: Zone,
}

/// The colours of the picture of a layout: its plate, and the zones on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Zone {
    /// The plate the zones of one layout stand on.
    pub plate: Colour,
    /// The fill of a zone, and the line around it.
    pub fill: Fill,
    /// See [`Zone::fill`].
    pub line: Colour,
    /// The fill of the zone the pointer or the keys are on, and the line
    /// around it.
    pub lit: Fill,
    /// See [`Zone::lit`].
    pub lit_line: Colour,
}

/// The sizes and colours of a banner, which shows a notification over
/// the windows (ADR 0845), and of the notice that a password is asked
/// for (ADR 0846), which is a banner in colours of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Banner {
    /// The room between a screen's edges and its banners.
    pub margin: i32,
    /// A banner's width.
    pub width: i32,
    /// The room between two banners.
    pub gap: i32,
    /// The radius of a banner's corners.
    pub radius: i32,
    /// The room between a banner's edge and what it holds: at its
    /// sides, above and below.
    pub padding: (i32, i32, i32),
    /// The side of the icon's box.
    pub icon_side: i32,
    /// How far under the room above the icon's box starts.
    pub icon_down: i32,
    /// The room between the icon and the words.
    pub icon_gap: i32,
    /// The room between the sender's name, the title and the body.
    pub line_gap: i32,
    /// The room between two lines of the body.
    pub body_gap: i32,
    /// The most lines of the body.
    pub body_lines: usize,
    /// How many rows under a banner its shadow shows.
    pub shadow_rows: i32,
    /// The shadow.
    pub shadow: Colour,
    /// The line outside a banner.
    pub outline: Colour,
    /// A notification's fill.
    pub fill: Fill,
    /// The line just inside a notification's edge.
    pub line: Colour,
    /// The width of the ring that is in that line's place in a
    /// critical notification and in the notice.
    pub ring: i32,
    /// A critical notification's ring.
    pub critical_ring: Colour,
    /// The sender's name.
    pub from: Colour,
    /// The title.
    pub title: Colour,
    /// The body.
    pub body: Colour,
    /// A notification's icon: its fill, its edge and its tick.
    pub icon: [Colour; 3],
    /// A critical notification's: its fill, its edge and its mark.
    pub warning: [Colour; 3],
    /// The notice's fill.
    pub ask_fill: Fill,
    /// The notice's ring.
    pub ask_ring: Colour,
    /// The sender's name in the notice.
    pub ask_from: Colour,
    /// The notice's icon, a key.
    pub ask_icon: Colour,
    /// The fill of the box a key's name stands in, in the body.
    pub key_fill: Colour,
    /// The key's name.
    pub key_words: Colour,
    /// The radius of that box's corners.
    pub key_radius: i32,
    /// The room between the box's edge and the name, at its sides and
    /// above and below it.
    pub key_room: (i32, i32),
}

/// The sizes and colours of a tip, which names a button the pointer
/// rests on (ADR 0874).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Tip {
    /// The box's fill.
    pub fill: Fill,
    /// The line just inside its edge.
    pub line: Colour,
    /// The line outside it.
    pub outline: Colour,
    /// The name.
    pub words: Colour,
    /// The radius of the box's corners.
    pub radius: i32,
    /// The room between the box's line and the name, at its sides and
    /// above and below it.
    pub room: (i32, i32),
    /// How far below the button the box is.
    pub below: i32,
    /// How many rows under the box its shadow shows.
    pub shadow_rows: i32,
    /// The shadow.
    pub shadow: Colour,
}

/// The sizes and colors of the tabs in a title bar ([`crate::tabs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Tabs {
    /// How high a tab is: it stands on the title bar's lower edge.
    pub height: i32,
    /// The radius of its upper corners and of the plates of the signs.
    pub radius: i32,
    /// How wide a tab is at the most, and at the least before the bar shows
    /// some of them alone.
    pub widest: i32,
    /// See [`Tabs::widest`].
    pub least: i32,
    /// The room between two tabs.
    pub between: i32,
    /// The room at the two sides of what a tab holds, and between two things
    /// it holds.
    pub room: i32,
    /// See [`Tabs::room`].
    pub gap: i32,
    /// The side of the icon in a tab.
    pub icon_side: i32,
    /// The side of the plate of a cross, the plus and the arrows.
    pub sign: i32,
    /// The thickness of a sign's strokes, in 10ths of a pixel.
    pub stroke_tenths: i32,
    /// How wide the dot of changes not saved is, and its color.
    pub dot: i32,
    /// See [`Tabs::dot`].
    pub edited: Colour,
    /// The fill and the line of the tab that shows. A tab under the pointer
    /// has that line too.
    pub front: Fill,
    /// See [`Tabs::front`].
    pub front_line: Colour,
    /// How many rows along the top of the tab that shows are in a color of
    /// their own, and that color.
    pub top_rows: i32,
    /// See [`Tabs::top_rows`].
    pub top: Colour,
    /// The fill and the line of the others.
    pub other: Colour,
    /// See [`Tabs::other`].
    pub line: Colour,
    /// The fill of one of them under the pointer.
    pub lit: Colour,
    /// The plate of a sign under the pointer, a pressed one, and the line of
    /// both.
    pub sign_lit: Colour,
    /// See [`Tabs::sign_lit`].
    pub sign_pressed: Colour,
    /// See [`Tabs::sign_lit`].
    pub sign_line: Colour,
    /// The strokes of a pressed sign, where the title's color does not read
    /// on its plate.
    #[serde(default)]
    pub sign_pressed_ink: Option<Colour>,
    /// The line that shows where a tab in the person's hand would go: how
    /// wide it is, and its color.
    pub mark_width: i32,
    /// See [`Tabs::mark_width`].
    pub mark: Colour,
    /// The dashes around the window that such a tab would make.
    pub outline: Colour,
}

/// The sizes and colors of the level, a small box shown near the
/// bottom of a screen for a moment when the brightness changes, the
/// touchpad is switched or the charger is plugged in or pulled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Level {
    /// The box's width.
    pub width: i32,
    /// The room between the box's line and what it holds: at the
    /// sides, then above and below.
    pub padding: (i32, i32),
    /// The radius of the box's corners.
    pub radius: i32,
    /// The room between the icon, the bar and the percent.
    pub gap: i32,
    /// The side of the icon's box.
    pub icon_side: i32,
    /// How tall the bar is.
    pub bar_height: i32,
    /// The radius of the bar's corners.
    pub bar_radius: i32,
    /// The width of the column the percent is written at the right
    /// of.
    pub percent_width: i32,
    /// How far above the screen's bottom the box's bottom is.
    pub lift: i32,
    /// The box's fill.
    pub fill: Fill,
    /// The line around the box.
    pub line: Colour,
    /// The percent, and the word that takes the bar's place.
    pub words: Colour,
    /// The bar's track, and the line around it.
    pub track: Colour,
    /// See [`Level::track`].
    pub track_line: Colour,
    /// The color of the bar's filled part at its left end and at its
    /// right end.
    pub bar: [Colour; 2],
    /// The sun of the brightness's icon.
    pub sun: Colour,
    /// The outline of the battery and of the touchpad.
    pub icon_line: Colour,
    /// The fill of the battery's body.
    pub icon_back: Colour,
    /// The battery's charge: when it is plenty, when it is 10 percent
    /// or less and when it is 5 percent or less.
    pub good: Colour,
    /// See [`Level::good`].
    pub warn: Colour,
    /// See [`Level::good`].
    pub wrong: Colour,
    /// The bolt of a battery that charges: its fill and its edge.
    pub bolt: [Colour; 2],
    /// The stroke through the touchpad that is off.
    pub off: Colour,
    /// How many rows under the box its shadow shows.
    pub shadow_rows: i32,
    /// The shadow.
    pub shadow: Colour,
}

/// The sizes of the letters of windowd's words, in 10ths of a pixel,
/// and the weights of those that are heavier than the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Text {
    /// A window's title.
    pub title: i32,
    /// A line of a menu or of a list.
    pub menu: i32,
    /// The sender's name in a notification.
    pub from: i32,
    /// A notification's title.
    pub notice_title: i32,
    /// How heavy that title is, where 400 is plain and 700 bold.
    pub notice_title_weight: u16,
    /// A notification's body.
    pub body: i32,
    /// A tip.
    pub tip: i32,
    /// The word that marks an elevated window.
    pub word: i32,
    /// How heavy that word is.
    pub word_weight: u16,
    /// The percent and the words of the level.
    pub level: i32,
    /// How heavy they are.
    pub level_weight: u16,
}

impl Text {
    /// How a window's title is set.
    pub const fn title_face(&self) -> Face {
        Face::plain(self.title)
    }

    /// How a line of a menu or of a list is set.
    pub const fn menu_face(&self) -> Face {
        Face::plain(self.menu)
    }

    /// How the sender's name in a notification is set.
    pub const fn from_face(&self) -> Face {
        Face::plain(self.from)
    }

    /// How a notification's title is set.
    pub const fn notice_title_face(&self) -> Face {
        Face::of(self.notice_title, self.notice_title_weight)
    }

    /// How a notification's body is set.
    pub const fn body_face(&self) -> Face {
        Face::plain(self.body)
    }

    /// How the name of a key in a notification's body is set: as the
    /// body, and as heavy as the title.
    pub const fn key_face(&self) -> Face {
        Face::of(self.body, self.notice_title_weight)
    }

    /// How the title on a tab is set, heavier on the one that shows.
    pub const fn tab_face(&self, front: bool) -> Face {
        if front { self.key_face() } else { self.body_face() }
    }

    /// How a tip is set.
    pub const fn tip_face(&self) -> Face {
        Face::plain(self.tip)
    }

    /// How the word that marks an elevated window is set.
    pub const fn word_face(&self) -> Face {
        Face::of(self.word, self.word_weight)
    }

    /// How the percent and the words of the level are set.
    pub const fn level_face(&self) -> Face {
        Face::of(self.level, self.level_weight)
    }
}

/// A soft shadow: what a box casts on what lies under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Soft {
    /// How far below the box it lies.
    pub down: i32,
    /// How far past the box's edge it fades out.
    pub blur: i32,
    /// Its colour where it is darkest.
    #[serde(rename = "color")]
    pub colour: Colour,
}

impl Soft {
    /// The shadow with its lengths made larger by `by`.
    const fn scaled(self, by: By) -> Soft {
        Soft { down: by.of(self.down), blur: by.of(self.blur), ..self }
    }

    /// How far it reaches past the box at the left, the top, the right
    /// and the bottom.
    pub const fn reach(&self) -> [i32; 4] {
        let above = if self.blur > self.down { self.blur - self.down } else { 0 };
        [self.blur, above, self.blur, self.blur + self.down]
    }

    /// The rectangle around `shape` and the shadow it casts.
    pub const fn around(&self, shape: Rect) -> Rect {
        let [left, top, right, bottom] = self.reach();
        Rect::new(shape.x - left, shape.y - top, shape.w + left + right, shape.h + top + bottom)
    }
}

/// What a frame of glass has that no other frame has (ADR 0879). Such
/// a frame is a tint, the fill of its tone, over a blurred picture of
/// what lies beneath it. Of each pair, the first is the frame of the
/// window the person works in and the second the others'.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Pane {
    /// How far what lies beneath is blurred: about two thirds of what
    /// a pixel takes in lie no further from it than this.
    pub blur: i32,
    /// How strong the colours beneath are made, in 100ths.
    pub saturate: [i32; 2],
    /// How light what lies beneath is made, in 100ths.
    pub brighten: [i32; 2],
    /// How many rows at the top of the frame the sheen lies over.
    pub sheen_rows: i32,
    /// The sheen's fill, from its first row to its last.
    pub sheen: Fill,
    /// How much of the sheen the other windows' frames have, in 100ths.
    pub sheen_others: i32,
    /// The bright line along the top of the frame, inside its edge.
    pub highlight: [Colour; 2],
    /// How far in from its edge the frame of the window the person
    /// works in is lit, and with what colour at the edge.
    pub glow: i32,
    /// See `glow`.
    #[serde(rename = "glow-color")]
    pub glow_colour: Colour,
    /// How wide the warm ring just outside that frame is, the line at
    /// its edge among it, and its colour.
    pub warm_ring: i32,
    /// See `warm_ring`.
    #[serde(rename = "warm-ring-color")]
    pub warm_ring_colour: Colour,
    /// How far the warm light around that frame fades out, and its
    /// colour at the frame.
    pub warm_halo: i32,
    /// See `warm_halo`.
    #[serde(rename = "warm-halo-color")]
    pub warm_halo_colour: Colour,
    /// The shadows the frames cast.
    pub shadow: [Soft; 2],
    /// How far a pixel of the frame may differ from its neighbour by
    /// the grain, of 255.
    pub grain: i32,
    /// How far the light around a button under the pointer fades out.
    pub button_glow: i32,
    /// That light's colour: of Minimize and Maximize, and of Close.
    #[serde(rename = "button-glow-colors")]
    pub button_glow_colours: [Colour; 2],
    /// How far the title's shadow spreads around its letters. Its
    /// colour is the tone's `title-shadow`.
    pub title_halo: i32,
    /// The shadow a panel, a banner and a tip cast.
    pub boxes: Soft,
}

impl Pane {
    /// The pane with its lengths made larger by `by`.
    const fn scaled(self, by: By) -> Pane {
        Pane {
            blur: by.of(self.blur),
            sheen_rows: by.of(self.sheen_rows),
            sheen: self.sheen.scaled(by),
            glow: by.of(self.glow),
            warm_ring: by.of(self.warm_ring),
            warm_halo: by.of(self.warm_halo),
            shadow: [self.shadow[0].scaled(by), self.shadow[1].scaled(by)],
            button_glow: by.of(self.button_glow),
            title_halo: by.of(self.title_halo),
            boxes: self.boxes.scaled(by),
            ..self
        }
    }

    /// The pane in a window colour: the light inside the frame's edge
    /// and around its buttons takes it. The warm light does not.
    fn turned(self, turn: &Turn) -> Pane {
        let [ordinary, close] = self.button_glow_colours;
        Pane {
            glow_colour: turn.of(self.glow_colour),
            button_glow_colours: [turn.of(ordinary), close],
            ..self
        }
    }

    /// How far a frame of glass draws past its box at the left, the
    /// top, the right and the bottom: its shadow or the warm light,
    /// whichever reaches further, of either kind of window.
    pub fn reach(&self) -> [i32; 4] {
        let warm = self.warm_halo.max(self.warm_ring);
        let (first, second) = (self.shadow[0].reach(), self.shadow[1].reach());
        std::array::from_fn(|side| first[side].max(second[side]).max(warm))
    }
}

/// Every size and colour of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Theme {
    /// Whether the frames take the window colour a person chose.
    pub turns: bool,
    /// Whether the frames' outlines, the buttons' marks and the lines
    /// at the content and the buttons take it too.
    pub edges_turn: bool,
    /// How much of the difference in lightness between the chosen
    /// window colour and the designed one a frame takes, in 100ths.
    pub lightness: u8,
    /// The desktop where no window is.
    pub ground: Colour,
    /// The plate in the place of a window whose contents are hidden, dark in
    /// every scheme, as the words that desktopd puts on it are white.
    pub hidden: Colour,
    /// The frame at the sides and the bottom of a window's content.
    pub border: i32,
    /// The frame above it: the title bar.
    pub bar: i32,
    /// The radius of the frame's corners.
    pub radius: i32,
    /// The ring just outside the content.
    pub content_ring: Colour,
    /// The line between that ring and the content.
    pub content_line: Colour,
    /// The frame of the window the person works in.
    pub active: Tone,
    /// The frames of the other windows.
    pub inactive: Tone,
    /// What an elevated window's frame has in their place, and more.
    pub elevated: Elevated,
    /// Where the icon's top left corner is in the frame.
    pub icon_at: (i32, i32),
    /// The icon's side.
    pub icon_side: i32,
    /// The icon's fill, its edge and its mark.
    pub icon: [Colour; 3],
    /// The room between the icon and the title, and between the title
    /// and the buttons.
    pub title_gap: i32,
    /// The buttons' height.
    pub button_height: i32,
    /// The widths of minimize, maximize and close.
    pub button_widths: [i32; 3],
    /// The room between close and the frame's right edge.
    pub buttons_right: i32,
    /// The radius of the outer bottom corners of the row of buttons.
    pub button_radius: i32,
    /// The line at the buttons' sides and bottom.
    pub button_line: Colour,
    /// The side of the box a button's mark is drawn in.
    pub mark_side: i32,
    /// The thickness of the mark's strokes, in 10ths of a pixel.
    pub mark_stroke_tenths: i32,
    /// How far a button under the pointer goes towards white, of 255.
    pub lit: u8,
    /// How far a pressed button goes towards black, of 255.
    pub dimmed: u8,
    /// How far outside the frame an edge is still taken hold of.
    pub grab: i32,
    /// How far along an edge from a corner both edges are taken hold
    /// of.
    pub corner: i32,
    /// How much of the title bar's top is its top edge.
    pub top_edge: i32,
    /// The width of the title bar a program's region always leaves, to
    /// move the window by.
    pub drag_strip: i32,
    /// The box around what the screen reader reads (ADR 0883).
    pub reading_mark_color: Colour,
    /// The line around the magnifier's lens (ADR 0894).
    pub lens_border_color: Colour,
    /// The menu and the list.
    pub panel: Panel,
    /// The banners.
    pub banner: Banner,
    /// The tips.
    pub tip: Tip,
    /// The tabs of the windows that share a frame.
    pub tabs: Tabs,
    /// The level.
    pub level: Level,
    /// The sizes of letters.
    pub text: Text,
    /// How wide the thinnest line is: one in a theme as its file has
    /// it, and as many pixels as a point is across in a theme made
    /// for a screen ([`Theme::zoomed`]). No file sets it.
    #[serde(skip, default = "one")]
    pub hairline: i32,
    /// What the frames have as frames of glass, in a theme read for
    /// Glass (ADR 0879). A theme file has it in its `glass` table.
    #[serde(default)]
    pub pane: Option<Pane>,
    /// The colors of the card that asks the person yes or no, which
    /// are the scheme's own of the `app` tables. No key of the frame's
    /// tables sets them.
    #[serde(skip, default = "Consent::unread")]
    pub consent: Consent,
}

/// The colors of the card that asks the person yes or no
/// ([`crate::consent`]), each the app token of the same meaning
/// (dukovo-look(7)), so that the card reads as the programs' own
/// windows do in every scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consent {
    /// Whether the scheme is high contrast: its frames are wider, it
    /// casts no shadow, and buttons that are held have dashed frames.
    pub contrast: bool,
    /// Words.
    pub text: Colour,
    /// Quieter words.
    pub muted: Colour,
    /// The sentence that says what is asked.
    pub instruction: Colour,
    /// What opens something.
    pub link: Colour,
    /// An icon's fill.
    pub accent: Colour,
    /// What is drawn on the accent.
    pub on_accent: Colour,
    /// The ring around what has the keyboard.
    pub focus: Colour,
    /// The frame of something to know first.
    pub warn: Colour,
    /// The fill of that frame.
    pub warn_soft: Colour,
    /// The sign that nothing can be allowed.
    pub bad: Colour,
    /// The bottom of the card's fill, and the fill of a list.
    pub background: Colour,
    /// The top of the card's fill, and the edges behind the card.
    pub pane: Colour,
    /// The strip, the buttons' band and the foot.
    pub area: Colour,
    /// The lines that set those apart.
    pub area_border: Colour,
    /// The fill of a framed part.
    pub sunken: Colour,
    /// The frame of a framed part.
    pub border: Colour,
    /// The card's own frame, a tag's and a box's to tick.
    pub control: Colour,
    /// A button's fill, from its top to its bottom.
    pub button: [Colour; 4],
    /// A button's frame.
    pub button_border: Colour,
    /// The fill of a button under the pointer.
    pub hover: [Colour; 4],
    /// The frame of a button under the pointer, and of the default.
    pub hover_border: Colour,
    /// The fill of the row that is picked, top and bottom.
    pub picked: [Colour; 2],
    /// That row's frame.
    pub picked_border: Colour,
    /// The fill of another row under the pointer.
    pub row_hover: [Colour; 2],
    /// That row's frame.
    pub row_hover_border: Colour,
}

impl Consent {
    /// What a theme holds between being read from its tables and being
    /// given its scheme's tokens.
    fn unread() -> Consent {
        Consent::of(Resolved::built_in(), false)
    }

    /// The card's colors among the tokens `app`.
    fn of(app: &Resolved, contrast: bool) -> Consent {
        // Every name here is a token of the built-in theme, which
        // every table of tokens is laid over.
        let color = |name: &str| {
            app.color_named(name).map_or(Colour::BLACK, |color| Colour {
                red: color.red,
                green: color.green,
                blue: color.blue,
                cover: color.alpha,
            })
        };
        let stops = |of: &str| [1, 2, 3, 4].map(|stop| color(&format!("{of}.{stop}")));
        let pair = |of: &str| [1, 2].map(|stop| color(&format!("{of}.{stop}")));
        Consent {
            contrast,
            text: color("text"),
            muted: color("muted"),
            instruction: color("instruction"),
            link: color("link"),
            accent: color("accent"),
            on_accent: color("on-accent"),
            focus: color("focus"),
            warn: color("warn"),
            warn_soft: color("warn-soft"),
            bad: color("bad"),
            background: color("background"),
            pane: color("pane"),
            area: color("area"),
            area_border: color("area-border"),
            sunken: color("sunken"),
            border: color("border"),
            control: color("control"),
            button: stops("button.fill"),
            button_border: color("button.border"),
            hover: stops("button.hover"),
            hover_border: color("button.hover.border"),
            picked: pair("item.selected"),
            picked_border: color("item.selected.border"),
            row_hover: pair("item.hover"),
            row_hover_border: color("item.hover.border"),
        }
    }
}

/// The width of the thinnest line of a theme as its file has it.
const fn one() -> i32 {
    1
}

/// One of a theme's schemes (ADR 0871).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    /// Light words on dark frames.
    #[default]
    Dark,
    /// Dark words on pale frames.
    Light,
    /// Black and white, for a person who sees little contrast: it
    /// takes no window colour.
    HighContrast,
}

impl Scheme {
    /// Every scheme.
    pub const ALL: [Scheme; 3] = [Scheme::Dark, Scheme::Light, Scheme::HighContrast];

    /// The scheme's name in a settings file, and the name of its table
    /// in a theme file.
    pub const fn name(self) -> &'static str {
        match self {
            Scheme::Dark => "dark",
            Scheme::Light => "light",
            Scheme::HighContrast => "high-contrast",
        }
    }

    /// The scheme of that name.
    pub fn named(name: &str) -> Option<Scheme> {
        Scheme::ALL.into_iter().find(|scheme| scheme.name() == name)
    }
}

/// How large the bars, the menus and the words of a theme are, in the
/// words the consoles have for their text's size (ADR 0325).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// As the theme has them.
    #[default]
    Normal,
    /// A third larger.
    Larger,
    /// Two thirds larger.
    Largest,
}

impl Size {
    /// The word for each of the three.
    pub const WORDS: [(&str, Size); 3] =
        [("normal", Size::Normal), ("larger", Size::Larger), ("largest", Size::Largest)];
}

/// What a person chose of a theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// The scheme.
    pub scheme: Scheme,
    /// The window colour.
    pub colour: Colour,
    /// How strong the window colour is in a frame, of 100.
    pub intensity: u8,
    /// Whether the frames are of glass (ADR 0879). The high-contrast
    /// scheme has none.
    pub glass: bool,
}

impl Chosen {
    /// The least and the most intensity a person may choose.
    pub const INTENSITIES: (u8, u8) = (15, 85);
}

/// What a theme's frames were designed for, as its file has it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Design {
    /// The window colour: one of the theme's names, or a colour.
    #[serde(rename = "color")]
    colour: String,
    /// The intensity.
    intensity: u8,
    /// The least a title stands out from its bar, in 10ths to one.
    contrast: u8,
}

/// The fonts of windowd's words.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Fonts {
    /// The family the words are set in.
    pub family: String,
    /// The families tried after it for a letter it lacks.
    #[serde(default)]
    pub fallback: Vec<String>,
}

/// A key of a theme file that was not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The key, with the tables it is in: `light.active.title`. Empty
    /// when the file as a whole could not be read.
    pub key: String,
    /// Why.
    pub why: String,
}

/// The keys of a theme file that are tables of their own kind and no
/// part of a scheme's sizes and colours.
const APART: [&str; 4] = ["designed", "colors", "fonts", APP];

/// The table of the tokens every app draws with, in the dark scheme at
/// the top of a file and in the others' tables (ADR 1024). It is read
/// by `dukui-tokens`.
const APP: &str = "app";

/// How high the frame is whose bar a program is told the colour of
/// ([`Theme::bar_tone`]).
pub const ORDINARY_ROWS: i32 = 480;

/// The size of the body text, in 10ths of a pixel, for which the lengths
/// of the boxes that grow with the text are given ([`Theme::points`]).
const ORDINARY_BODY: i32 = 135;

/// The table laid over a scheme's `elevated` when the window colour is
/// near its own.
const ALTERNATE: &str = "elevated-alternate";

/// The table laid over a scheme for frames of glass, and the key of
/// it that holds what only such frames have.
const GLASS: &str = "glass";
const PANE: &str = "pane";

/// The theme that is built in.
const BUILT_IN: &str = include_str!("../themes/dukovo.toml");

/// A theme as its file has it: its schemes, the window colours it
/// names and what its frames were designed for.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The file, with every key in its place.
    table: Table,
}

/// Lays `over` on `under`: a key of `over` takes the place of the same
/// key of `under`, and a table is laid over a table key by key.
fn lay(under: &mut Table, over: &Table) {
    for (key, value) in over {
        match (under.get_mut(key), value) {
            (Some(Value::Table(under)), Value::Table(over)) => lay(under, over),
            _ => {
                under.insert(key.clone(), value.clone());
            }
        }
    }
}

/// A key of a theme file that is no table: its name after those of the
/// tables it is in, and what it is set to.
type Key = (Vec<String>, Value);

/// Every key of `table` that is no table, with the tables it is in.
fn keys(table: &Table, within: &mut Vec<String>, found: &mut Vec<Key>) {
    for (key, value) in table {
        within.push(key.clone());
        match value {
            Value::Table(inner) => keys(inner, within, found),
            other => found.push((within.clone(), other.clone())),
        }
        within.pop();
    }
}

/// What `table` has at `path`.
fn at<'a>(table: &'a Table, path: &[String]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    rest.iter().try_fold(table.get(first)?, |value, name| value.get(name))
}

/// Puts `value` at `path` in `table`, making the tables on the way.
fn put(table: &mut Table, path: &[String], value: Value) {
    let Some((last, tables)) = path.split_last() else { return };
    let mut at = table;
    for name in tables {
        let inner = at.entry(name.clone()).or_insert_with(|| Value::Table(Table::new()));
        if !inner.is_table() {
            *inner = Value::Table(Table::new());
        }
        let Value::Table(inner) = inner else { return };
        at = inner;
    }
    at.insert(last.clone(), value);
}

/// What is said of a key that was refused for `why`. Of a key no theme
/// has, the reader names every key its table may have: a long list,
/// without the tables that are read apart from it. The manual has them
/// all.
fn plainly(why: String) -> String {
    if why.contains("unknown field `") {
        "a theme has no key of that name (windowd-theme(5))".into()
    } else {
        why
    }
}

impl Source {
    /// The theme that is built in.
    ///
    /// # Panics
    ///
    /// If the built-in theme file is not a theme, which a unit test
    /// holds it to be.
    pub fn built_in() -> &'static Source {
        static SOURCE: OnceLock<Source> = OnceLock::new();
        SOURCE.get_or_init(|| {
            let table = BUILT_IN.parse::<Table>().expect("the built-in theme is TOML");
            let source = Source { table };
            if let Err(why) = source.checked() {
                panic!("the built-in theme is not a theme: {why}");
            }
            source
        })
    }

    /// This theme with the theme file `file` laid over it key by key,
    /// and the keys of the file that were not taken: a key no theme
    /// has, a colour that is none, a size out of its range. The theme
    /// keeps its own value for each of those.
    pub fn laid_over(&self, file: &str) -> (Source, Vec<Refusal>) {
        let over = match file.parse::<Table>() {
            Ok(over) => over,
            Err(error) => {
                let why = error.message().to_owned();
                return (self.clone(), vec![Refusal { key: String::new(), why }]);
            }
        };
        let mut found = Vec::new();
        keys(&over, &mut Vec::new(), &mut found);
        // The installed file has every key, most of them as they are here.
        found.retain(|(path, value)| at(&self.table, path) != Some(value));
        let mut source = self.clone();
        loop {
            let mut refused = Vec::new();
            source.take(&found, &mut Source::checked, &mut refused);
            if refused.is_empty() || refused.len() == found.len() {
                let refused = refused
                    .into_iter()
                    .map(|((path, _), why)| Refusal { key: path.join("."), why: plainly(why) });
                return (source, refused.collect());
            }
            // One of them may hold beside a key that was taken after it.
            found = refused.into_iter().map(|(key, _)| key).collect();
        }
    }

    /// Puts `keys` of a theme file in this theme, but for those with which
    /// it is no theme any more by `check`, which are added to `refused` with
    /// why.
    ///
    /// A check reads the whole theme, and a file may have hundreds of keys:
    /// they are tried together, and by halves only where one of them is
    /// wrong.
    fn take(
        &mut self,
        keys: &[Key],
        check: &mut impl FnMut(&Source) -> Result<(), String>,
        refused: &mut Vec<(Key, String)>,
    ) {
        if keys.is_empty() {
            return;
        }
        let mut with = self.clone();
        for (path, value) in keys {
            put(&mut with.table, path, value.clone());
        }
        match (check(&with), keys) {
            (Ok(()), _) => *self = with,
            (Err(why), [key]) => refused.push((key.clone(), why)),
            (Err(_), _) => {
                let (first, rest) = keys.split_at(keys.len() / 2);
                self.take(first, check, refused);
                self.take(rest, check, refused);
            }
        }
    }

    /// Whether every scheme of the theme can be shown.
    fn checked(&self) -> Result<(), String> {
        let design = self.design()?;
        if self.colour(&design.colour).is_none() {
            return Err(format!("`{}` is no color of the theme's", design.colour));
        }
        if !(1..=100).contains(&design.intensity) || !(10..=210).contains(&design.contrast) {
            return Err("an intensity is 1 to 100 and a contrast 10 to 210".into());
        }
        self.fonts_read()?;
        self.colours_read()?;
        for scheme in Scheme::ALL {
            self.app_read(scheme)?;
            for (alternate, glass) in [(false, false), (true, false), (false, true), (true, true)] {
                self.read(scheme, alternate, glass)?.sound()?;
            }
        }
        Ok(())
    }

    /// One of the tables that are no part of a scheme.
    fn apart<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        let table = self.table.get(name).cloned().unwrap_or_else(|| Value::Table(Table::new()));
        table.try_into().map_err(|error| format!("{name}: {}", error.message()))
    }

    fn design(&self) -> Result<Design, String> {
        self.apart("designed")
    }

    fn fonts_read(&self) -> Result<Fonts, String> {
        self.apart("fonts")
    }

    fn colours_read(&self) -> Result<BTreeMap<String, Colour>, String> {
        self.apart("colors")
    }

    /// The app tokens of `scheme`: the file's `app` table with the
    /// scheme's own laid over it, key by key.
    fn app_read(&self, scheme: Scheme) -> Result<Resolved, String> {
        let table_of = |table: &Table| match table.get(APP) {
            Some(Value::Table(app)) => Ok(app.clone()),
            Some(_) => Err(format!("`{APP}` is not a table")),
            None => Ok(Table::new()),
        };
        let mut app = table_of(&self.table)?;
        if let Some(Value::Table(own)) = self.table.get(scheme.name()) {
            lay(&mut app, &table_of(own)?);
        }
        Resolved::from_table(&app).map_err(|refused| refused.why)
    }

    /// The tokens every app draws with, in `scheme` (dukovo-look(7)).
    ///
    /// # Panics
    ///
    /// If the source is one that [`Source::laid_over`] did not make,
    /// which cannot be.
    pub fn app_tokens(&self, scheme: Scheme) -> Resolved {
        match self.app_read(scheme) {
            Ok(tokens) => tokens,
            Err(why) => panic!("a theme that was checked has no app tokens: {why}"),
        }
    }

    /// The fonts of the theme's words.
    pub fn fonts(&self) -> Fonts {
        self.fonts_read().unwrap_or_else(|_| Fonts { family: String::new(), fallback: Vec::new() })
    }

    /// The window colours the theme names, by name.
    pub fn colours(&self) -> BTreeMap<String, Colour> {
        self.colours_read().unwrap_or_default()
    }

    /// The window colour a person wrote as `name`: one of the theme's
    /// names, or any colour as `#RRGGBB`.
    pub fn colour(&self, name: &str) -> Option<Colour> {
        match self.colours().get(name) {
            Some(colour) => Some(*colour),
            None => Colour::written(name).filter(|colour| colour.cover == 255),
        }
    }

    /// The name of the window color the theme was designed for.
    pub fn designed_name(&self) -> String {
        self.design().map_or_else(|_| String::new(), |design| design.colour)
    }

    /// What a person has before choosing anything: the dark scheme, in
    /// the window colour and at the intensity the theme was designed
    /// for.
    pub fn first(&self) -> Chosen {
        let design = self.design().ok();
        let colour = design.as_ref().and_then(|design| self.colour(&design.colour));
        Chosen {
            scheme: Scheme::Dark,
            colour: colour.unwrap_or(Colour::BLACK),
            intensity: design.map_or(Chosen::INTENSITIES.0, |design| design.intensity),
            glass: false,
        }
    }

    /// What a person chose of the theme, as their settings say it: a
    /// scheme, a window colour as [`Source::colour`] reads it, and an
    /// intensity. What they left out is as the theme was designed, and
    /// so is a colour the theme does not know. The frames are not of
    /// glass.
    pub fn chosen(&self, scheme: Scheme, colour: Option<&str>, intensity: Option<u8>) -> Chosen {
        let first = self.first();
        Chosen {
            scheme,
            colour: colour.and_then(|name| self.colour(name)).unwrap_or(first.colour),
            intensity: intensity.unwrap_or(first.intensity),
            glass: false,
        }
    }

    /// A scheme as the file has it, before any window colour: the keys
    /// outside the schemes' tables with the scheme's own laid over
    /// them, and with the alternate colours of an elevated window in
    /// the place of its usual ones if `alternate`. For frames of
    /// `glass`, the scheme's `glass` table is laid over all of that;
    /// the high-contrast scheme has no such frames.
    fn read(&self, scheme: Scheme, alternate: bool, glass: bool) -> Result<Theme, String> {
        let mut table = self.table.clone();
        for name in APART {
            table.remove(name);
        }
        let over: Vec<Table> = Scheme::ALL
            .into_iter()
            .filter_map(|each| match table.remove(each.name()) {
                Some(Value::Table(mut over)) if each == scheme => {
                    over.remove(APP);
                    Some(over)
                }
                _ => None,
            })
            .collect();
        for over in &over {
            lay(&mut table, over);
        }
        if table.contains_key(PANE) {
            return Err(format!("`{PANE}` is a key of the `{GLASS}` table alone"));
        }
        match table.remove(GLASS) {
            Some(Value::Table(over)) if glass && scheme != Scheme::HighContrast => {
                lay(&mut table, &over);
            }
            _ => {}
        }
        let other = table.remove(ALTERNATE);
        if alternate
            && let (Some(Value::Table(other)), Some(Value::Table(elevated))) =
                (other, table.get_mut("elevated"))
        {
            lay(elevated, &other);
        }
        let mut theme: Theme = Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        theme.consent = Consent::of(&self.app_read(scheme)?, scheme == Scheme::HighContrast);
        Ok(theme)
    }

    /// The theme as `chosen` has it: the sizes and colours of its
    /// scheme, with the frames turned to its window colour at its
    /// intensity and kept readable (ADR 0872), and with an elevated
    /// window's alternate colours if the window colour is near its
    /// usual ones (ADR 0875).
    ///
    /// # Panics
    ///
    /// If the source is one that [`Source::laid_over`] did not make,
    /// which cannot be.
    pub fn theme(&self, chosen: Chosen) -> Theme {
        let read = |alternate| match self.read(chosen.scheme, alternate, chosen.glass) {
            Ok(theme) => theme,
            Err(why) => panic!("a theme that was checked cannot be read: {why}"),
        };
        let theme = read(false);
        if !theme.turns {
            return theme;
        }
        // The line is the elevated frame's own colour at its fullest in
        // every scheme; a fill may be a pale wash of it, with a hue
        // that has drifted.
        let near = close_in_hue(chosen.colour, theme.elevated.active.line);
        let theme = if near { read(true) } else { theme };
        let Ok(design) = self.design() else { return theme };
        let designed = Designed {
            colour: self.colour(&design.colour).unwrap_or(chosen.colour),
            intensity: design.intensity,
            lightness: theme.lightness,
        };
        let (least, most) = Chosen::INTENSITIES;
        let turn = Turn::new(designed, chosen.colour, chosen.intensity.clamp(least, most));
        // The title is over the top of the bar's fill and, where the
        // fill has a knee, nearly down to it: it must read on both.
        let fill = theme.active.fill;
        let under = fill.knee.map_or(fill.bottom, |(_, colour)| colour);
        let turn = turn.readable(theme.active.title, fill.top, design.contrast).readable(
            theme.active.title,
            under,
            design.contrast,
        );
        theme.turned(&turn)
    }
}

impl Fill {
    /// The fill in a window colour.
    fn turned(self, turn: &Turn) -> Fill {
        Fill {
            top: turn.of(self.top),
            knee: self.knee.map(|(row, colour)| (row, turn.of(colour))),
            bottom: turn.of(self.bottom),
        }
    }
}

impl Glass {
    /// The glass in a window colour.
    fn turned(self, turn: &Turn) -> Glass {
        Glass { stops: self.stops.map(|stop| turn.of(stop)), ring: turn.of(self.ring) }
    }
}

impl Tone {
    /// The tone with its lengths made larger by `by`.
    const fn scaled(self, by: By) -> Tone {
        Tone {
            fill: self.fill.scaled(by),
            line_width: by.of(self.line_width),
            line_inset: by.of(self.line_inset),
            edge: by.of(self.edge),
            shadow_rows: by.of(self.shadow_rows),
            ..self
        }
    }

    /// The tone in a window colour: its fill, its line, its buttons
    /// and what they are under the pointer and pressed. Its close
    /// button stays red, and its title and shadow stay.
    fn turned(self, turn: &Turn, edges: bool) -> Tone {
        let edge = |colour: Colour| if edges { turn.of(colour) } else { colour };
        Tone {
            fill: self.fill.turned(turn),
            line: turn.of(self.line),
            outline: edge(self.outline),
            mark: edge(self.mark),
            buttons: self.buttons.turned(turn),
            hot: self.hot.map(|glass| glass.turned(turn)),
            pressed: self.pressed.map(|glass| glass.turned(turn)),
            ..self
        }
    }
}

impl Panel {
    /// The panel with its lengths made larger by `by`.
    const fn scaled(self, by: By) -> Panel {
        Panel {
            fill: self.fill.scaled(by),
            list_width: by.of(self.list_width),
            radius: by.of(self.radius),
            padding: by.of(self.padding),
            row: by.of(self.row),
            row_radius: by.of(self.row_radius),
            gap: by.of(self.gap),
            gap_inset: by.of(self.gap_inset),
            indent: by.of(self.indent),
            margin: by.of(self.margin),
            picture: by.size(self.picture),
            picture_gap: by.of(self.picture_gap),
            picture_room: by.of(self.picture_room),
            caption_room: by.of(self.caption_room),
            shadow_rows: by.of(self.shadow_rows),
            ..self
        }
    }
}

impl Tabs {
    /// The tabs with their lengths made larger by `by`.
    const fn scaled(self, by: By) -> Tabs {
        Tabs {
            height: by.of(self.height),
            radius: by.of(self.radius),
            widest: by.of(self.widest),
            least: by.of(self.least),
            between: by.of(self.between),
            room: by.of(self.room),
            gap: by.of(self.gap),
            icon_side: by.of(self.icon_side),
            sign: by.of(self.sign),
            stroke_tenths: by.of(self.stroke_tenths),
            dot: by.of(self.dot),
            front: self.front.scaled(by),
            top_rows: by.of(self.top_rows),
            mark_width: by.of(self.mark_width),
            ..self
        }
    }

    /// The tabs in a window color. What a color says stays: the dot, and
    /// where a tab would go.
    fn turned(self, turn: &Turn) -> Tabs {
        Tabs {
            front: self.front.turned(turn),
            front_line: turn.of(self.front_line),
            top: turn.of(self.top),
            other: turn.of(self.other),
            line: turn.of(self.line),
            lit: turn.of(self.lit),
            sign_lit: turn.of(self.sign_lit),
            sign_pressed: turn.of(self.sign_pressed),
            sign_line: turn.of(self.sign_line),
            ..self
        }
    }
}

impl Level {
    /// The level with its lengths made larger by `by`.
    const fn scaled(self, by: By) -> Level {
        Level {
            width: by.of(self.width),
            padding: by.size(self.padding),
            radius: by.of(self.radius),
            gap: by.of(self.gap),
            icon_side: by.of(self.icon_side),
            bar_height: by.of(self.bar_height),
            bar_radius: by.of(self.bar_radius),
            percent_width: by.of(self.percent_width),
            lift: by.of(self.lift),
            fill: self.fill.scaled(by),
            shadow_rows: by.of(self.shadow_rows),
            ..self
        }
    }
}

impl Banner {
    /// The banners with their lengths made larger by `by`.
    const fn scaled(self, by: By) -> Banner {
        let (sides, above, below) = self.padding;
        Banner {
            margin: by.of(self.margin),
            width: by.of(self.width),
            gap: by.of(self.gap),
            radius: by.of(self.radius),
            padding: (by.of(sides), by.of(above), by.of(below)),
            icon_side: by.of(self.icon_side),
            icon_down: by.of(self.icon_down),
            icon_gap: by.of(self.icon_gap),
            line_gap: by.of(self.line_gap),
            body_gap: by.of(self.body_gap),
            shadow_rows: by.of(self.shadow_rows),
            fill: self.fill.scaled(by),
            ring: by.of(self.ring),
            ask_fill: self.ask_fill.scaled(by),
            key_radius: by.of(self.key_radius),
            key_room: by.size(self.key_room),
            ..self
        }
    }
}

impl Theme {
    /// The built-in theme as it is before a person chooses anything:
    /// the dark scheme, in Twilight.
    pub fn basic() -> Theme {
        static BASIC: OnceLock<Theme> = OnceLock::new();
        *BASIC.get_or_init(|| {
            let source = Source::built_in();
            source.theme(source.first())
        })
    }

    /// The theme with every size in the pixels of a screen at `zoom`,
    /// each to the nearest pixel: what is drawn from it is drawn for
    /// that screen's own pixels, its lines whole pixels wide and its
    /// letters shaped for the size they show at (ADR 0878). At a zoom
    /// of one it is the theme itself.
    #[must_use]
    pub fn zoomed(self, zoom: Zoom) -> Theme {
        if zoom.is_one() { self } else { self.scaled(zoom.by()) }
    }

    /// `points` of a box that is laid out for the ordinary size of the
    /// text, as long as they are beside this theme's text.
    pub(crate) fn points(&self, points: i32) -> i32 {
        (points * self.text.body + ORDINARY_BODY / 2) / ORDINARY_BODY
    }

    /// The theme with every length and every text's size as much
    /// larger as `size` says, each to the nearest point: the bars, the
    /// buttons, the menus and lists, the notices and the tips, and the
    /// words in them (ADR 0888). What a program draws in its window is
    /// the program's.
    #[must_use]
    pub fn sized(self, size: Size) -> Theme {
        match size {
            Size::Normal => self,
            Size::Larger => self.scaled(By::new(4, 3)),
            Size::Largest => self.scaled(By::new(5, 3)),
        }
    }

    /// The theme with every length made larger by `by`.
    fn scaled(self, by: By) -> Theme {
        let larger = |length: i32| by.of(length);
        Theme {
            border: larger(self.border),
            bar: larger(self.bar),
            radius: larger(self.radius),
            active: self.active.scaled(by),
            inactive: self.inactive.scaled(by),
            elevated: Elevated {
                active: self.elevated.active.scaled(by),
                inactive: self.elevated.inactive.scaled(by),
                word_radius: larger(self.elevated.word_radius),
                word_room: by.size(self.elevated.word_room),
                ..self.elevated
            },
            icon_at: by.size(self.icon_at),
            icon_side: larger(self.icon_side),
            title_gap: larger(self.title_gap),
            button_height: larger(self.button_height),
            button_widths: self.button_widths.map(larger),
            buttons_right: larger(self.buttons_right),
            button_radius: larger(self.button_radius),
            mark_side: larger(self.mark_side),
            mark_stroke_tenths: larger(self.mark_stroke_tenths),
            grab: larger(self.grab),
            corner: larger(self.corner),
            top_edge: larger(self.top_edge),
            drag_strip: larger(self.drag_strip),
            panel: self.panel.scaled(by),
            banner: self.banner.scaled(by),
            tip: Tip {
                fill: self.tip.fill.scaled(by),
                radius: larger(self.tip.radius),
                room: by.size(self.tip.room),
                below: larger(self.tip.below),
                shadow_rows: larger(self.tip.shadow_rows),
                ..self.tip
            },
            tabs: self.tabs.scaled(by),
            level: self.level.scaled(by),
            text: Text {
                title: larger(self.text.title),
                menu: larger(self.text.menu),
                from: larger(self.text.from),
                notice_title: larger(self.text.notice_title),
                body: larger(self.text.body),
                tip: larger(self.text.tip),
                word: larger(self.text.word),
                level: larger(self.text.level),
                ..self.text
            },
            hairline: larger(self.hairline),
            pane: self.pane.map(|pane| pane.scaled(by)),
            ..self
        }
    }

    /// The theme with its frames in a window colour.
    fn turned(self, turn: &Turn) -> Theme {
        let edge = |colour: Colour| if self.edges_turn { turn.of(colour) } else { colour };
        let inactive = self.inactive.turned(turn, self.edges_turn);
        Theme {
            active: self.active.turned(turn, self.edges_turn),
            // The buttons of a window a person does not work in are
            // all of the frame's colour, close too, and so is its
            // title.
            inactive: Tone {
                title: turn.of(inactive.title),
                close: inactive.close.turned(turn),
                close_mark: edge(inactive.close_mark),
                ..inactive
            },
            content_ring: turn.of(self.content_ring),
            content_line: edge(self.content_line),
            button_line: edge(self.button_line),
            tabs: self.tabs.turned(turn),
            pane: self.pane.map(|pane| pane.turned(turn)),
            ..self
        }
    }

    /// Whether every size is one a frame can be drawn with.
    fn sound(&self) -> Result<(), String> {
        let tones = [&self.active, &self.inactive, &self.elevated.active, &self.elevated.inactive];
        let mut sizes = vec![
            ("border", self.border, 1, 32),
            ("bar", self.bar, 20, 128),
            ("radius", self.radius, 0, 32),
            ("icon-side", self.icon_side, 8, self.bar),
            ("title-gap", self.title_gap, 0, 64),
            ("button-height", self.button_height, 8, self.bar),
            ("buttons-right", self.buttons_right, 0, 64),
            ("button-radius", self.button_radius, 0, 32),
            ("mark-side", self.mark_side, 4, self.button_height),
            ("mark-stroke-tenths", self.mark_stroke_tenths, 5, 80),
            ("grab", self.grab, 0, 64),
            ("corner", self.corner, 0, 128),
            ("top-edge", self.top_edge, 0, self.bar),
            ("drag-strip", self.drag_strip, 0, 1024),
            ("lightness", i32::from(self.lightness), 0, 100),
            ("panel.list-width", self.panel.list_width, 120, 2048),
            ("panel.row", self.panel.row, 12, 128),
            ("panel.radius", self.panel.radius, 0, 32),
            ("panel.padding", self.panel.padding, 0, 64),
            ("panel.picture", self.panel.picture.0.min(self.panel.picture.1), 16, 512),
            ("panel.caption-room", self.panel.caption_room, 0, 64),
            ("panel.shadow-rows", self.panel.shadow_rows, 0, 32),
            ("banner.width", self.banner.width, 160, 2048),
            ("banner.radius", self.banner.radius, 0, 32),
            ("banner.ring", self.banner.ring, 1, 8),
            ("banner.shadow-rows", self.banner.shadow_rows, 0, 32),
            ("banner.body-lines", self.banner.body_lines.min(64) as i32, 1, 16),
            ("tip.radius", self.tip.radius, 0, 32),
            ("tip.below", self.tip.below, 0, 64),
            ("tip.shadow-rows", self.tip.shadow_rows, 0, 32),
            ("tabs.height", self.tabs.height, 12, 128),
            ("tabs.radius", self.tabs.radius, 0, 16),
            ("tabs.least", self.tabs.least, 32, 512),
            ("tabs.widest", self.tabs.widest, self.tabs.least, 1024),
            ("tabs.between", self.tabs.between, 0, 16),
            ("tabs.room", self.tabs.room, 0, 16),
            ("tabs.gap", self.tabs.gap, 0, 16),
            ("tabs.icon-side", self.tabs.icon_side, 8, self.tabs.height),
            ("tabs.sign", self.tabs.sign, 8, self.tabs.height),
            ("tabs.stroke-tenths", self.tabs.stroke_tenths, 5, 80),
            ("tabs.dot", self.tabs.dot, 2, self.tabs.height),
            ("tabs.top-rows", self.tabs.top_rows, 0, 8),
            ("tabs.mark-width", self.tabs.mark_width, 1, 8),
            ("level.width", self.level.width, 120, 2048),
            ("level.radius", self.level.radius, 0, 32),
            ("level.icon-side", self.level.icon_side, 8, 128),
            ("level.bar-height", self.level.bar_height, 2, 32),
            ("level.bar-radius", self.level.bar_radius, 0, 16),
            ("level.shadow-rows", self.level.shadow_rows, 0, 32),
            ("level.padding", self.level.padding.0.min(self.level.padding.1), 0, 64),
            ("level.padding", self.level.padding.0.max(self.level.padding.1), 0, 64),
            ("level.gap", self.level.gap, 0, 64),
            ("level.percent-width", self.level.percent_width, 16, 256),
            ("level.lift", self.level.lift, 0, 1024),
            // The bar keeps at least 16 pixels between the icon and the
            // percent.
            ("level.width", self.level.width, self.level_least_width(), 2048),
            ("text.notice-title-weight", i32::from(self.text.notice_title_weight), 100, 900),
            ("text.word-weight", i32::from(self.text.word_weight), 100, 900),
            ("text.level-weight", i32::from(self.text.level_weight), 100, 900),
        ];
        for width in self.button_widths {
            sizes.push(("button-widths", width, 8, 256));
        }
        if let Some(pane) = &self.pane {
            sizes.extend([
                ("pane.blur", pane.blur, 0, 64),
                ("pane.sheen-rows", pane.sheen_rows, 0, self.bar),
                ("pane.sheen-others", pane.sheen_others, 0, 100),
                ("pane.glow", pane.glow, 0, 64),
                ("pane.warm-ring", pane.warm_ring, 0, 8),
                ("pane.warm-halo", pane.warm_halo, 0, 64),
                ("pane.grain", pane.grain, 0, 32),
                ("pane.button-glow", pane.button_glow, 0, 32),
                ("pane.title-halo", pane.title_halo, 0, 16),
            ]);
            for each in [0, 1] {
                sizes.push(("pane.saturate", pane.saturate[each], 0, 300));
                sizes.push(("pane.brighten", pane.brighten[each], 50, 200));
            }
            for soft in [pane.shadow[0], pane.shadow[1], pane.boxes] {
                sizes.push(("a shadow's `down`", soft.down, 0, 64));
                sizes.push(("a shadow's `blur`", soft.blur, 0, 96));
            }
        }
        for tone in tones {
            sizes.push(("edge", tone.edge, 1, 8));
            sizes.push(("line-width", tone.line_width, 0, self.border));
            sizes.push(("line-inset", tone.line_inset, 0, self.border - tone.line_width));
            sizes.push(("shadow-rows", tone.shadow_rows, 0, 32));
        }
        let text = self.text;
        for size in
            [text.title, text.menu, text.from, text.notice_title, text.body, text.tip, text.level]
        {
            sizes.push(("text", size, 60, 960));
        }
        sizes.push(("text.word", text.word, 60, 960));
        match sizes.into_iter().find(|(_, size, least, most)| !(least..=most).contains(&size)) {
            Some((name, size, least, most)) => {
                Err(format!("`{name}` is {size}, and may be {least} to {most}"))
            }
            None => Ok(()),
        }
    }

    /// The least width of the level's box that leaves its bar 16 pixels
    /// between the icon and the percent.
    fn level_least_width(&self) -> i32 {
        let level = &self.level;
        let sides = 2 * (self.hairline + level.padding.0.clamp(0, 64));
        let gaps = 2 * level.gap.clamp(0, 64);
        sides + level.icon_side.clamp(8, 128) + gaps + level.percent_width.clamp(16, 256) + 16
    }

    /// The tone of a window's frame: that of the window the person
    /// works in or the others', of an elevated window or of any other.
    pub fn tone(&self, active: bool, elevated: bool) -> &Tone {
        match (elevated, active) {
            (false, true) => &self.active,
            (false, false) => &self.inactive,
            (true, true) => &self.elevated.active,
            (true, false) => &self.elevated.inactive,
        }
    }

    /// What a program that draws in a part of its window's title bar
    /// is told of the bars (ADR 0876): the colour under its part and
    /// the colour words have there, of the window the person works in.
    /// The colour under it is the bar's in the middle of the bar's
    /// rows. A frame's fill runs over all its rows, so a bar's colours
    /// may differ a little with its window's height: they are taken of
    /// a frame [`ORDINARY_ROWS`] high. The built-in theme's do not
    /// differ. Of a frame of glass the colour is its tint over the
    /// desktop's own colour: what lies beneath a frame is not a
    /// program's to know (ADR 0879).
    pub fn bar_tone(&self) -> (Colour, Colour) {
        let front = self.tone(true, false);
        let fill = front.fill.at(self.bar / 2, ORDINARY_ROWS);
        (self.ground.towards(fill.covering(255), fill.cover), front.title)
    }

    /// The ring just outside the content of a window, elevated or not.
    pub fn content_ring_of(&self, elevated: bool) -> Colour {
        if elevated { self.elevated.content_ring } else { self.content_ring }
    }

    /// The line at the sides and bottom of the buttons of a window,
    /// elevated or not.
    pub fn button_line_of(&self, elevated: bool) -> Colour {
        if elevated { self.elevated.button_line } else { self.button_line }
    }
}

#[cfg(test)]
mod tests {
    use dukui_tokens::Token;

    use super::*;

    #[test]
    fn a_fill_with_a_knee_meets_its_three_colours() {
        let fill = Theme::basic().active.fill;
        assert_eq!(fill.at(0, 400), Colour::rgb(0x3e_5c7e));
        assert_eq!(fill.at(41, 400), Colour::rgb(0x1b_3558));
        assert_eq!(fill.at(399, 400), Colour::rgb(0x12_2640));
        // Between two of them, a colour between.
        let between = fill.at(20, 400);
        assert!(between.red < 0x3e && between.red > 0x1b);
        // A box shorter than the knee is cut off, not squeezed.
        assert_eq!(fill.at(20, 30), between);
    }

    #[test]
    fn a_fill_without_a_knee_goes_straight() {
        let fill = Theme::basic().inactive.fill;
        assert_eq!(fill.at(0, 100), Colour::rgb(0x2c_4463));
        assert_eq!(fill.at(99, 100), Colour::rgb(0x17_283f));
        assert_eq!(fill.at(0, 1), Colour::rgb(0x2c_4463));
    }

    #[test]
    fn glass_is_two_halves_with_a_step_between() {
        let glass = Theme::basic().active.buttons;
        let rows = 21;
        let (top, bottom) = (glass.at(0, rows), glass.at(rows - 1, rows));
        // The first and last rows are half a row from the ends.
        assert!(top.red <= 0xa9 && top.red > 0xa0, "{top:?}");
        assert!(bottom.red <= 0x5d && bottom.red > 0x58, "{bottom:?}");
        // Row 9 ends above the middle and row 11 starts below it.
        assert!(glass.at(9, rows).red > 0x6c - 8);
        assert!(glass.at(11, rows).red < 0x3f + 8);
        // Lit, every colour is nearer white.
        let lit = glass.towards(Colour::WHITE, 64);
        assert!(lit.at(5, rows).red > glass.at(5, rows).red);
        assert!(lit.ring.red > glass.ring.red);
    }

    #[test]
    fn the_basic_look_is_the_approved_sizes() {
        let theme = Theme::basic();
        assert_eq!((theme.border, theme.bar, theme.radius), (5, 36, 8));
        assert_eq!(theme.button_widths.iter().sum::<i32>(), 120);
        assert_eq!(theme.tone(true, false).shadow_rows, 6);
        assert_eq!(theme.tone(false, false).shadow_rows, 4);
        // 35% and 30% of black.
        assert_eq!(theme.active.shadow.cover, 89);
        assert_eq!(theme.inactive.shadow.cover, 77);
    }

    #[test]
    fn an_elevated_window_s_frame_is_the_approved_amber_at_the_same_sizes() {
        let theme = Theme::basic();
        let (front, behind) = (theme.tone(true, true), theme.tone(false, true));
        assert_eq!(front.fill.at(0, 400), Colour::rgb(0x9a_7230));
        assert_eq!(front.fill.at(41, 400), Colour::rgb(0x5c_3f12));
        assert_eq!(front.fill.at(399, 400), Colour::rgb(0x3d_2a0c));
        assert_eq!((front.line, behind.line), (Colour::rgb(0xd9_a441), Colour::rgb(0x8f_7234)));
        assert_eq!(behind.fill.at(0, 100), Colour::rgb(0x6b_5327));
        // Its shadow is any window's, and its close is as red.
        for active in [true, false] {
            let (plain, marked) = (theme.tone(active, false), theme.tone(active, true));
            assert_eq!((plain.shadow_rows, plain.shadow), (marked.shadow_rows, marked.shadow));
        }
        assert_eq!(front.close, theme.active.close);
        // Every colour of the frame is warmer than it is blue, which no
        // other frame's is.
        let warm = |colour: Colour| colour.red > colour.blue;
        for tone in [front, behind] {
            assert!(warm(tone.fill.top) && warm(tone.fill.bottom) && warm(tone.line));
            assert!(tone.buttons.stops.iter().all(|stop| warm(*stop)));
        }
        for tone in [theme.tone(true, false), theme.tone(false, false)] {
            assert!(!warm(tone.fill.top) && !warm(tone.fill.bottom) && !warm(tone.line));
        }
        assert_eq!(theme.content_ring_of(true), Colour::rgb(0x6b_4e1b));
        assert_eq!(theme.content_ring_of(false), theme.content_ring);
        assert_eq!(theme.button_line_of(true), Colour::rgb(0x1a_1003));
        assert_eq!(theme.button_line_of(false), theme.button_line);
    }

    #[test]
    fn a_banner_is_the_approved_sizes_and_the_notice_is_no_notification_s_colours() {
        let banner = Theme::basic().banner;
        assert_eq!((banner.margin, banner.width, banner.gap, banner.radius), (14, 372, 10, 5));
        assert_eq!(banner.padding, (14, 11, 12));
        assert_eq!((banner.icon_side, banner.icon_gap, banner.body_lines), (22, 12, 3));
        // 33% of black, five rows under it.
        assert_eq!((banner.shadow_rows, banner.shadow.cover), (5, 84));
        // A notification is a panel's blue.
        assert_eq!(
            (banner.fill, banner.line),
            (Theme::basic().panel.fill, Theme::basic().panel.line)
        );
        assert_eq!(banner.critical_ring, Colour::rgb(0xe2_6848));
        // The notice's ring is cyan, the colour of the console's own
        // prompt, which neither kind of notification has.
        let ring = banner.ask_ring;
        assert!(ring.green > ring.red && ring.blue > ring.red);
        assert!(banner.critical_ring.red > banner.critical_ring.blue);
        assert_ne!(banner.ask_fill, banner.fill);
    }

    /// The window colours of the built-in theme.
    fn named(name: &str) -> Colour {
        Source::built_in().colour(name).expect("a colour of the theme's")
    }

    fn chosen(scheme: Scheme, colour: &str, intensity: u8) -> Chosen {
        Chosen { scheme, colour: named(colour), intensity, glass: false }
    }

    /// Whether two colours are a step of a channel apart at most: the
    /// design's colours were worked with fractions.
    fn near(one: Colour, other: u32) -> bool {
        let other = Colour::rgb(other);
        one.red.abs_diff(other.red) <= 1
            && one.green.abs_diff(other.green) <= 1
            && one.blue.abs_diff(other.blue) <= 1
    }

    #[test]
    fn the_built_in_theme_has_three_schemes_and_eight_colours() {
        let source = Source::built_in();
        assert_eq!(source.checked(), Ok(()));
        let colours = source.colours();
        assert_eq!(colours.len(), 8);
        assert_eq!(colours["twilight"], Colour::rgb(0x1d_4e94));
        assert_eq!(source.colour("duke"), Some(Colour::rgb(0xc8_873a)));
        // A colour of a person's own is any that covers all.
        assert_eq!(source.colour("#7A3FD0"), Some(Colour::rgb(0x7a_3fd0)));
        assert_eq!(source.colour("#7A3FD080"), None);
        assert_eq!(source.colour("mauve"), None);
        assert_eq!(source.fonts().family, "Noto Sans");
        let first = source.first();
        assert_eq!(
            (first.scheme, first.colour, first.intensity),
            (Scheme::Dark, named("twilight"), 42)
        );
        assert_eq!(Scheme::named("high-contrast"), Some(Scheme::HighContrast));
        assert_eq!(Scheme::named("dusk"), None);
    }

    #[test]
    fn the_light_scheme_is_the_dark_one_with_its_own_keys_laid_over() {
        let (dark, light) =
            (Theme::basic(), Source::built_in().theme(chosen(Scheme::Light, "twilight", 42)));
        // Every size is the dark scheme's.
        assert_eq!((light.border, light.bar, light.radius), (dark.border, dark.bar, dark.radius));
        assert_eq!(light.button_widths, dark.button_widths);
        assert_eq!(light.panel.list_width, dark.panel.list_width);
        assert_eq!(light.banner.padding, dark.banner.padding);
        // The colours are its own: a pale frame, dark words and marks,
        // a dark blue outline, and a close button as red as ever.
        assert_eq!(light.active.fill.at(0, 400), Colour::rgb(0xde_e6f0));
        assert_eq!(light.active.fill.at(41, 400), Colour::rgb(0xae_c0d9));
        assert_eq!(light.active.title, Colour::rgb(0x14_181d));
        assert_eq!(light.active.mark, Colour::rgb(0x1b_2a3d));
        assert_eq!(light.active.outline, Colour::rgb(0x27_3a55));
        assert_eq!(light.active.close, dark.active.close);
        assert_eq!(light.active.close_mark, Colour::WHITE);
        assert_eq!(light.ground, Colour::rgb(0xc3_cedb));
        assert_eq!(light.panel.fill.top, Colour::WHITE);
        // It gives its buttons fills of their own under the pointer,
        // where the dark scheme lights its own.
        assert!(light.active.hot.is_some() && dark.active.hot.is_none());
        // The title of a window not worked in has no copy under it.
        assert_eq!(light.inactive.title_shadow.cover, 0);
    }

    #[test]
    fn high_contrast_is_black_and_white_with_one_yellow_and_takes_no_colour() {
        let source = Source::built_in();
        let plain = source.theme(chosen(Scheme::HighContrast, "twilight", 42));
        let other = source.theme(chosen(Scheme::HighContrast, "duke", 85));
        assert_eq!(plain, other);
        assert!(!plain.turns);
        let yellow = Colour::rgb(0xff_d166);
        assert_eq!((plain.active.outline, plain.active.edge), (yellow, 2));
        assert_eq!((plain.inactive.outline, plain.inactive.edge), (Colour::WHITE, 1));
        assert_eq!(plain.active.fill.at(0, 400), Colour::BLACK);
        assert_eq!(plain.active.fill.at(200, 400), Colour::BLACK);
        assert_eq!((plain.active.shadow_rows, plain.inactive.shadow_rows), (0, 0));
        assert_eq!(plain.inactive.title, Colour::WHITE);
        assert_eq!(plain.active.hot.map(|glass| glass.stops[0]), Some(yellow));
        assert_eq!(plain.active.hot_mark, Some(Colour::BLACK));
        assert_eq!((plain.panel.chosen, plain.panel.chosen_words), (yellow, Colour::BLACK));
        // An elevated window wears a double ring of orange.
        let orange = Colour::rgb(0xff_b86b);
        let elevated = plain.elevated.active;
        assert_eq!((elevated.outline, elevated.edge), (orange, 2));
        assert_eq!((elevated.line, elevated.line_width, elevated.line_inset), (orange, 2, 2));
    }

    #[test]
    fn the_designed_colour_at_the_designed_intensity_is_the_file_s_own_bytes() {
        let source = Source::built_in();
        for scheme in Scheme::ALL {
            let shown = source.theme(chosen(scheme, "twilight", 42));
            assert_eq!(shown, source.read(scheme, false, false).expect("a scheme"), "{scheme:?}");
        }
    }

    #[test]
    fn a_window_colour_turns_the_frames_and_nothing_else() {
        let source = Source::built_in();
        let (basic, duke) = (Theme::basic(), source.theme(chosen(Scheme::Dark, "duke", 42)));
        // The design's colours for Duke at 42 (plan/1.1/step7-design.md).
        assert!(near(duke.active.fill.top, 0x91_6d4f), "{:?}", duke.active.fill.top);
        assert!(near(duke.active.fill.knee.expect("a knee").1, 0x67_4623));
        assert!(near(duke.active.fill.bottom, 0x51_381f));
        assert!(near(duke.active.line, 0xc4_966e));
        assert!(near(duke.active.buttons.stops[0], 0xed_d5c2));
        assert!(near(duke.active.buttons.ring, 0xff_eedf));
        assert!(near(duke.inactive.fill.top, 0x75_5739));
        assert!(near(duke.inactive.title, 0xff_f2e7));
        assert!(near(duke.inactive.close.stops[1], 0x91_755d));
        assert!(near(duke.content_ring, 0x76_5939));
        // The knee stays at its row.
        assert_eq!(duke.active.fill.knee.map(|(row, _)| row), Some(41));
        // What does not turn: the title, close, the outline and marks
        // of the dark scheme, the panels, the banners and every size.
        assert_eq!(duke.active.title, basic.active.title);
        assert_eq!(duke.active.close, basic.active.close);
        assert_eq!((duke.active.outline, duke.active.mark), (Colour::BLACK, Colour::WHITE));
        assert_eq!((duke.panel, duke.banner, duke.tip), (basic.panel, basic.banner, basic.tip));
        assert_eq!(duke.button_line, basic.button_line);
        assert_eq!((duke.bar, duke.border, duke.text), (basic.bar, basic.border, basic.text));
        // In the light scheme the outline and the marks turn too.
        let (light, sky) = (
            source.theme(chosen(Scheme::Light, "twilight", 42)),
            source.theme(chosen(Scheme::Light, "sky", 42)),
        );
        assert!(near(sky.active.fill.top, 0xe8_f2fd));
        assert!(near(sky.active.outline, 0x2a_4462));
        assert!(near(sky.active.mark, 0x1f_3449));
        assert!(near(sky.inactive.outline, 0x64_7f9f));
        assert_eq!(sky.active.title, light.active.title);
        assert_eq!(sky.panel, light.panel);
    }

    #[test]
    fn intensity_is_held_between_its_ends() {
        let source = Source::built_in();
        let at = |intensity| source.theme(chosen(Scheme::Dark, "twilight", intensity));
        assert_eq!(at(0), at(15));
        assert_eq!(at(100), at(85));
        assert_ne!(at(15), at(42));
        assert!(near(at(85).active.fill.top, 0x23_5b96));
        assert!(near(at(15).active.fill.top, 0x4e_5b6b));
    }

    #[test]
    fn a_frame_too_light_for_its_title_is_darkened_as_a_whole() {
        let source = Source::built_in();
        let colour = Colour::rgb(0xff_e14d);
        let lemon = Chosen { scheme: Scheme::Dark, colour, intensity: 42, glass: false };
        let theme = source.theme(lemon);
        assert!(crate::colour::reads(theme.active.title, theme.active.fill.top, 45));
        assert!(near(theme.active.fill.top, 0x89_7537), "{:?}", theme.active.fill.top);
        assert!(near(theme.active.buttons.stops[0], 0xe8_dbb6));
    }

    #[test]
    fn an_elevated_window_steps_aside_from_a_window_colour_near_its_own() {
        let source = Source::built_in();
        let amber = Theme::basic().elevated;
        // Twilight, Fern and Graphite are nowhere near amber.
        for colour in ["twilight", "sky", "steel", "lagoon", "fern", "orchid", "graphite"] {
            for scheme in [Scheme::Dark, Scheme::Light] {
                let theme = source.theme(chosen(scheme, colour, 42));
                let usual = source.theme(chosen(scheme, "twilight", 42)).elevated;
                assert_eq!(theme.elevated, usual, "{colour}");
            }
        }
        // Duke is: the elevated frame is violet, at the same sizes.
        let duke = source.theme(chosen(Scheme::Dark, "duke", 42)).elevated;
        assert_eq!(duke.active.fill.top, Colour::rgb(0x7a_5ab8));
        assert_eq!(duke.word_line[0], Colour::rgb(0xb7_9cff));
        assert_eq!((duke.word_radius, duke.word_room), (amber.word_radius, amber.word_room));
        assert_eq!(duke.active.close, amber.active.close);
        assert!(duke.active.fill.top.blue > duke.active.fill.top.red);
        let light = source.theme(chosen(Scheme::Light, "duke", 42)).elevated;
        assert_eq!(light.active.fill.top, Colour::rgb(0xe6_dcfa));
        // So is a yellow of a person's own.
        let colour = Colour::rgb(0xff_e14d);
        let own = Chosen { scheme: Scheme::Dark, colour, intensity: 42, glass: false };
        assert_eq!(source.theme(own).elevated, duke);
    }

    #[test]
    fn a_file_laid_over_changes_its_keys_and_no_other() {
        let file = "bar = 40\n[active]\ntitle = \"#FFEEDD\"\n[light.active]\ntitle = \"#001122\"\n\
                    [colors]\nplum = \"#7A3FD0\"\n[fonts]\nfamily = \"Inter\"\n";
        let (source, refused) = Source::built_in().laid_over(file);
        assert_eq!(refused, []);
        let (theme, basic) = (source.theme(source.first()), Theme::basic());
        assert_eq!((theme.bar, theme.active.title), (40, Colour::rgb(0xff_eedd)));
        assert_eq!(
            Theme {
                bar: basic.bar,
                active: Tone { title: basic.active.title, ..theme.active },
                ..theme
            },
            basic
        );
        // The light scheme takes the key outside the schemes and its own.
        let light = source.theme(Chosen { scheme: Scheme::Light, ..source.first() });
        assert_eq!((light.bar, light.active.title), (40, Colour::rgb(0x00_1122)));
        assert_eq!(source.colour("plum"), Some(Colour::rgb(0x7a_3fd0)));
        assert_eq!(source.colours().len(), 9);
        assert_eq!(source.fonts().family, "Inter");
        // The built-in theme is as it was.
        assert_eq!(Source::built_in().colour("plum"), None);
    }

    #[test]
    fn a_key_that_cannot_be_taken_is_refused_by_name_and_the_rest_is_taken() {
        let file = "bar = 400\nradius = 6\nsparkle = true\n[active]\ntitle = \"white\"\nedge = 0\n\
                    [panel]\nrow = \"tall\"\n[designed]\ncolor = \"mauve\"\n[light]\nlightness = 101\n";
        let (source, refused) = Source::built_in().laid_over(file);
        let keys: Vec<&str> = refused.iter().map(|refusal| refusal.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "active.edge",
                "active.title",
                "bar",
                "designed.color",
                "light.lightness",
                "panel.row",
                "sparkle"
            ]
        );
        assert!(refused[1].why.contains("#RRGGBB"), "{}", refused[1].why);
        assert!(refused[2].why.contains("20 to 128"), "{}", refused[2].why);
        assert!(refused.iter().all(|refusal| !refusal.why.is_empty()));
        let theme = source.theme(source.first());
        assert_eq!(theme, Theme { radius: 6, ..Theme::basic() });
        // A file that is not TOML changes nothing.
        let (same, refused) = source.laid_over("bar = = 40");
        assert_eq!(same, source);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].key.is_empty());
    }

    #[test]
    fn keys_that_hold_only_together_are_taken() {
        let (alone, refused) = Source::built_in().laid_over("bar = 20\n");
        assert_eq!(refused.len(), 1, "the buttons are higher: {refused:?}");
        assert_eq!(&alone, Source::built_in());
        let lower = "bar = 20\nbutton-height = 18\n";
        let (both, refused) = Source::built_in().laid_over(lower);
        assert_eq!(refused, []);
        let theme = both.theme(both.first());
        assert_eq!((theme.bar, theme.button_height), (20, 18));
        // A wrong key beside them is refused by itself.
        let (same, refused) = Source::built_in().laid_over(&format!("{lower}sparkle = true\n"));
        assert_eq!(
            refused.iter().map(|refusal| refusal.key.as_str()).collect::<Vec<_>>(),
            ["sparkle"]
        );
        assert_eq!(same, both);
    }

    /// A person's session starts with the installed theme, which has every
    /// key: one check for each took more than a second at each sign-in.
    #[test]
    fn a_whole_theme_is_checked_once_and_a_wrong_key_found_in_a_few_checks() {
        let tried = |file: &str| {
            let (mut found, mut refused, mut checks) = (Vec::new(), Vec::new(), 0);
            keys(&file.parse().expect("TOML"), &mut Vec::new(), &mut found);
            let mut source = Source::built_in().clone();
            let mut check = |source: &Source| {
                checks += 1;
                source.checked()
            };
            source.take(&found, &mut check, &mut refused);
            assert!(found.len() > 500, "the built-in theme has every key: {}", found.len());
            (source, refused, checks)
        };
        assert_eq!(tried(BUILT_IN), (Source::built_in().clone(), vec![], 1));
        let (source, refused, checks) = tried(&format!("sparkle = true\n{BUILT_IN}"));
        assert_eq!(source, *Source::built_in());
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(checks <= 25, "{checks} checks");
    }

    #[test]
    fn a_level_too_narrow_for_its_icon_bar_and_percent_is_refused() {
        let (source, refused) =
            Source::built_in().laid_over("[level]\nwidth = 120\nicon-side = 128\n");
        let keys: Vec<&str> = refused.iter().map(|refusal| refusal.key.as_str()).collect();
        assert_eq!(keys, ["level.width"], "{refused:?}");
        assert!(refused[0].why.contains("262 to 2048"), "{}", refused[0].why);
        // The icon is taken, in the box as wide as it was.
        let level = source.theme(source.first()).level;
        assert_eq!((level.width, level.icon_side), (Theme::basic().level.width, 128));
    }

    #[test]
    fn the_glass_tables_are_laid_over_a_scheme_for_frames_of_glass_alone() {
        let source = Source::built_in();
        let glass = |scheme| source.theme(Chosen { glass: true, ..chosen(scheme, "twilight", 42) });
        let plain = |scheme| source.theme(chosen(scheme, "twilight", 42));
        // A theme read for any other frame knows nothing of glass.
        assert_eq!(plain(Scheme::Dark), Theme::basic());
        assert_eq!((plain(Scheme::Dark).pane, plain(Scheme::Light).pane), (None, None));
        // Read for glass, the frames' fills let what is beneath show,
        // and every size of the frame is as it was.
        let (dark, light) = (glass(Scheme::Dark), glass(Scheme::Light));
        let pane = dark.pane.unwrap();
        assert_eq!((pane.blur, pane.grain, pane.warm_ring), (22, 5, 2));
        assert!(dark.active.fill.top.cover < 255 && dark.inactive.fill.bottom.cover < 255);
        let basic = Theme::basic();
        assert_eq!((dark.border, dark.bar, dark.radius), (basic.border, basic.bar, basic.radius));
        assert_eq!(dark.panel, basic.panel);
        // An elevated window's frame stays what it is: nothing shows
        // through the frame of a program that runs as the administrator.
        assert_eq!(dark.elevated, basic.elevated);
        // The light scheme has its own glass.
        assert_ne!(light.pane, dark.pane);
        assert_ne!(light.active.fill, dark.active.fill);
        assert!(light.active.fill.top.cover < 255);
        // High contrast has none, whatever is asked.
        assert_eq!(glass(Scheme::HighContrast), plain(Scheme::HighContrast));
        // The window colour a person chose tints the glass, and what
        // shows through it is as much.
        let fern = source.theme(Chosen { glass: true, ..chosen(Scheme::Dark, "fern", 42) });
        assert_ne!(fern.active.fill, dark.active.fill);
        assert_eq!(fern.active.fill.top.cover, dark.active.fill.top.cover);
        assert_ne!(fern.pane.unwrap().glow_colour, pane.glow_colour);
        assert_eq!(fern.pane.unwrap().warm_ring_colour, pane.warm_ring_colour);
    }

    #[test]
    fn a_file_changes_the_glass_and_what_it_cannot_take_there_is_refused() {
        let file = "[glass.pane]\nblur = 12\n[light.glass.active]\nline = \"#FFFFFF40\"\n";
        let (source, refused) = Source::built_in().laid_over(file);
        assert_eq!(refused, []);
        let glass = |scheme| source.theme(Chosen { glass: true, ..chosen(scheme, "twilight", 42) });
        assert_eq!(glass(Scheme::Dark).pane.unwrap().blur, 12);
        assert_eq!(glass(Scheme::Light).active.line, Colour { cover: 0x40, ..Colour::WHITE });
        assert_eq!(source.theme(chosen(Scheme::Dark, "twilight", 42)), Theme::basic());
        // A blur wider than is allowed, and the keys of glass where no
        // glass is.
        for (file, key) in [
            ("[glass.pane]\nblur = 900\n", "glass.pane.blur"),
            ("[glass.pane]\nsparkle = 1\n", "glass.pane.sparkle"),
            ("[pane]\nblur = 12\n", "pane.blur"),
            ("[high-contrast.pane]\nblur = 12\n", "high-contrast.pane.blur"),
        ] {
            let (same, refused) = Source::built_in().laid_over(file);
            let keys: Vec<&str> = refused.iter().map(|refusal| refusal.key.as_str()).collect();
            assert_eq!(keys, [key], "{file}: {refused:?}");
            assert_eq!(&same, Source::built_in(), "{file}");
        }
    }

    #[test]
    fn the_app_tokens_are_the_dark_ones_with_the_schemes_own_laid_over_them() {
        let source = Source::built_in();
        let (dark, light, high) = (
            source.app_tokens(Scheme::Dark),
            source.app_tokens(Scheme::Light),
            source.app_tokens(Scheme::HighContrast),
        );
        assert_eq!(&dark, Resolved::built_in());
        assert_eq!(dark.color(Token::Text), dukui_tokens::Color::rgb(0xe8, 0xf0, 0xfa));
        assert_eq!(light.color(Token::Text), dukui_tokens::Color::rgb(0x1b, 0x1f, 0x24));
        assert_eq!(high.color(Token::Background), dukui_tokens::Color::rgb(0, 0, 0));
        // What a scheme does not say is the dark scheme's.
        assert_eq!(light.size_named("space.related"), Some(7));
        assert_eq!(high.get("font.mono"), dark.get("font.mono"));
        // The tables are no keys of the frame.
        assert_eq!(source.theme(source.first()), Theme::basic());
    }

    #[test]
    fn a_file_changes_the_app_tokens_and_what_it_cannot_take_there_is_refused_by_key() {
        let file = "[app]\nspace.label = 6\n[light.app]\nlink = \"#112233\"\n";
        let (source, refused) = Source::built_in().laid_over(file);
        assert_eq!(refused, []);
        let light = source.app_tokens(Scheme::Light);
        assert_eq!(light.color(Token::Link), dukui_tokens::Color::rgb(0x11, 0x22, 0x33));
        assert_eq!(source.app_tokens(Scheme::Dark).size_named("space.label"), Some(6));
        assert_eq!(light.size_named("space.label"), Some(6));
        let wrong = "[app]\nbutton.fill.9 = \"#FFFFFF\"\ntext = \"red\"\nspace.tight = -1\n\
                     [light.app]\nmuted = 4\n[high-contrast.app]\nsparkle = 1\n";
        let (same, refused) = Source::built_in().laid_over(wrong);
        let keys: Vec<&str> = refused.iter().map(|refusal| refusal.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "app.button.fill.9",
                "app.space.tight",
                "app.text",
                "high-contrast.app.sparkle",
                "light.app.muted"
            ]
        );
        assert!(refused[0].why.contains("not an app token"), "{}", refused[0].why);
        assert!(refused[2].why.contains("#RRGGBB"), "{}", refused[2].why);
        assert_eq!(&same, Source::built_in());
        let (same, refused) = Source::built_in().laid_over("app = 1\n");
        assert_eq!(refused.len(), 1);
        assert_eq!(&same, Source::built_in());
    }
}
