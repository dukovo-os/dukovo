// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal's colours: what a cell's colour is on the screen.
//!
//! A program names a colour one of three ways: by one of the names
//! (the sixteen ANSI colours, and the terminal's own text and ground),
//! by a number of the 256-colour table, or by its red, green and blue.
//! A program may also change what a name or a number means (OSC 4, 10
//! and 11); the screen keeps those changes, and a colour is looked up
//! there first.
//!
//! The sixteen are the terminal's own, chosen for its ground: each
//! but black reads on it at 4.5 to 1 or better. The rest of the table
//! is xterm's.

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use window_frame::Colour;

/// The text and the ground of a cell that names neither.
pub const TEXT: Colour = Colour::rgb(0xD6_DEE8);
/// See [`TEXT`].
pub const GROUND: Colour = Colour::rgb(0x0B_121D);

/// The ground and the text of what is selected.
pub const SELECTED: Colour = Colour::rgb(0x2B_5C97);
/// See [`SELECTED`].
pub const SELECTED_TEXT: Colour = Colour::WHITE;

/// The sixteen ANSI colours: black to white, then the bright eight.
const SIXTEEN: [u32; 16] = [
    0x1B_2533, 0xFF_8A75, 0x7F_D99A, 0xFF_D166, 0x6C_B2FF, 0xB7_9CFF, 0x6F_D3D9, 0xD6_DEE8,
    0x8E_9DB0, 0xFF_A898, 0xA5_E8B8, 0xFF_DE8F, 0x97_C8FF, 0xCD_BAFF, 0x9A_E3E7, 0xFF_FFFF,
];

/// The six steps of red, of green and of blue in the colour cube of
/// the 256-colour table, as xterm has them.
const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// How much of a colour is left in dim text (SGR 2): two thirds, the
/// rest being the ground.
const DIM_SHARE: u8 = 85;

fn rgb(colour: Rgb) -> Colour {
    Colour { red: colour.r, green: colour.g, blue: colour.b, cover: 255 }
}

/// The colour of number `index` of the 256-colour table.
pub fn indexed(index: u8) -> Colour {
    match index {
        0..=15 => Colour::rgb(SIXTEEN[usize::from(index)]),
        16..=231 => {
            let cube = usize::from(index - 16);
            let (red, green, blue) = (CUBE[cube / 36], CUBE[cube / 6 % 6], CUBE[cube % 6]);
            Colour { red, green, blue, cover: 255 }
        }
        // The grey ramp, from near black to near white.
        232..=255 => {
            let grey = 8 + 10 * (index - 232);
            Colour { red: grey, green: grey, blue: grey, cover: 255 }
        }
    }
}

/// The colour of number `number` of the screen's table when no
/// program changed it: the 256 colours, then the names beyond them
/// (`alacritty_terminal::term::color`).
pub fn by_number(number: usize) -> Colour {
    const TEXT_AT: usize = NamedColor::Foreground as usize;
    const GROUND_AT: usize = NamedColor::Background as usize;
    const CURSOR_AT: usize = NamedColor::Cursor as usize;
    const DIM_FROM: usize = NamedColor::DimBlack as usize;
    const DIM_TO: usize = NamedColor::DimWhite as usize;
    const DIM_TEXT_AT: usize = NamedColor::DimForeground as usize;
    let dim = |colour: Colour| GROUND.towards(colour, 255 - DIM_SHARE);
    match number {
        0..=255 => indexed(number as u8),
        GROUND_AT => GROUND,
        // The dim eight are in the order of the first eight.
        DIM_FROM..=DIM_TO => dim(indexed((number - DIM_FROM) as u8)),
        DIM_TEXT_AT => dim(TEXT),
        // The text, the bright text, the cursor, and a number past the
        // table's end, which no program can name.
        TEXT_AT | CURSOR_AT | _ => TEXT,
    }
}

/// The colour `colour` is, with what programs changed in `changed`.
pub fn of(colour: Color, changed: &Colors) -> Colour {
    match colour {
        Color::Spec(spec) => rgb(spec),
        Color::Named(name) => changed[name].map_or_else(|| by_number(name as usize), rgb),
        Color::Indexed(index) => {
            changed[usize::from(index)].map_or_else(|| indexed(index), rgb)
        }
    }
}

/// The text and the ground of a cell whose colours are `fg` and `bg`
/// and whose attributes are `flags`: swapped for inverse, the text
/// two thirds of itself for dim, and the ground's own colour for text
/// that is hidden.
pub fn of_cell(fg: Color, bg: Color, flags: Flags, changed: &Colors) -> (Colour, Colour) {
    let (mut text, mut ground) = (of(fg, changed), of(bg, changed));
    if flags.contains(Flags::DIM) {
        text = ground.towards(text, 255 - DIM_SHARE);
    }
    if flags.contains(Flags::INVERSE) {
        (text, ground) = (ground, text);
    }
    if flags.contains(Flags::HIDDEN) {
        text = ground;
    }
    (text, ground)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_the_sixteen_the_cube_and_the_grey_ramp() {
        assert_eq!(indexed(2), Colour::rgb(0x7F_D99A));
        assert_eq!(indexed(15), Colour::WHITE);
        assert_eq!(indexed(16), Colour::rgb(0));
        assert_eq!(indexed(196), Colour::rgb(0xFF_0000));
        assert_eq!(indexed(21), Colour::rgb(0x00_00FF));
        assert_eq!(indexed(231), Colour::WHITE);
        assert_eq!(indexed(232), Colour::rgb(0x08_0808));
        assert_eq!(indexed(255), Colour::rgb(0xEE_EEEE));
    }

    #[test]
    fn a_colour_a_program_changed_is_as_the_program_set_it() {
        let mut changed = Colors::default();
        let red = Color::Named(NamedColor::Red);
        assert_eq!(of(red, &changed), Colour::rgb(0xFF_8A75));
        assert_eq!(of(Color::Named(NamedColor::Background), &changed), GROUND);
        changed[NamedColor::Red] = Some(Rgb { r: 1, g: 2, b: 3 });
        changed[200] = Some(Rgb { r: 4, g: 5, b: 6 });
        assert_eq!(of(red, &changed), Colour::rgb(0x01_0203));
        assert_eq!(of(Color::Indexed(200), &changed), Colour::rgb(0x04_0506));
        // A colour given by its parts is nobody's to change.
        assert_eq!(of(Color::Spec(Rgb { r: 9, g: 8, b: 7 }), &changed), Colour::rgb(0x09_0807));
    }

    #[test]
    fn a_cells_attributes_change_its_colours() {
        let changed = Colors::default();
        let (fg, bg) = (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background));
        assert_eq!(of_cell(fg, bg, Flags::empty(), &changed), (TEXT, GROUND));
        assert_eq!(of_cell(fg, bg, Flags::INVERSE, &changed), (GROUND, TEXT));
        assert_eq!(of_cell(fg, bg, Flags::HIDDEN, &changed), (GROUND, GROUND));
        let (dim, ground) = of_cell(fg, bg, Flags::DIM, &changed);
        assert_eq!(ground, GROUND);
        // Between the two, nearer the text.
        assert!(dim.red < TEXT.red && dim.red > (TEXT.red / 2));
        assert_eq!(of(Color::Named(NamedColor::DimForeground), &changed), dim);
    }
}
