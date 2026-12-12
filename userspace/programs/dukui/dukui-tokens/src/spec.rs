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

/// A token that every app may name: a color of the spec's Foundations.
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
}

impl Token {
    /// Every public token, in the order of [`SPECS`], which begins with
    /// them.
    pub const ALL: [Token; 23] = [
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
    ];

    /// The token's name in a theme file and in the compact form.
    pub fn name(self) -> &'static str {
        SPECS[self as usize].name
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
pub const SPECS: [Spec; 80] = [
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
    color("progress.track"),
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
