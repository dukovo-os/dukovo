// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the menu is drawn on (design 3.6.8).
//!
//! [`Drawer`] is the seam between the menu's state and a screen: the
//! program tells it what the [`Scene`] is and whether the screen changed,
//! and it draws. [`GraphicsScreen`] paints the scene with the look
//! (`boot_manager::look`) into a picture in memory and sends the rows that
//! changed to the firmware's graphics output; [`TextScreen`] draws the
//! lines of `boot_manager::text` on the firmware's text console, which is
//! also what a machine with no graphics output, or a build without the
//! letters, shows. Both send the same lines to the serial ports
//! ([`Serial`]).
//!
//! If the menu shows on the serial port and not on the screen, or the
//! reverse, look at `ConOut` first: a firmware that mirrors the console to
//! its serial port shows the text console's lines there, and the text menu
//! leaves the port to it, while the graphical menu draws on it itself
//! (`serial.rs`). If the graphical menu has no words, the
//! letters in the program are empty or lack a face the look asks for
//! (`look::FACES`): check `target/boot-assets/letters.bin` and `ob`'s
//! check of `boot.efi`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::mem;
use core::ops::Range;

use boot_manager::look::{self, Layout, Leaving};
use boot_manager::sheet::Sheet;
use boot_manager::text::{self, Frame, Line, Scene, WIDTH};
use efiapi::Firmware;
use efiapi::console::{Console, color};
use efiapi::gop::{Blit, Gop, Pixel};

use crate::serial::Ports;

/// Something the menu is drawn on.
pub trait Drawer<'fw> {
    /// Draws the scene. `clear` says the screen is a new one, which is
    /// drawn from the top; otherwise only what changed since the last call.
    fn show(&mut self, scene: &Scene<'_>, clear: bool);

    /// Says one plain line below what is drawn: a write that did not
    /// happen, or a port that was left out.
    fn note(&mut self, text: &str);

    /// The serial ports, for their keys.
    fn ports(&mut self) -> &mut Ports<'fw>;

    /// Leaves the screen as a start finds it, for a start that follows a
    /// menu that was shown.
    fn leaving(&mut self, how: Leaving);
}

/// The serial ports the menu is on: the same lines whichever screen the
/// menu has.
pub struct Serial<'fw> {
    ports: Ports<'fw>,
    /// How many lines the last frame had.
    lines: usize,
    notes: usize,
}

impl<'fw> Serial<'fw> {
    fn new(ports: Ports<'fw>) -> Serial<'fw> {
        Serial { ports, lines: 0, notes: 0 }
    }

    /// Sends `frame`, from the top when `clear`.
    fn show(&mut self, frame: &Frame, clear: bool) {
        if clear {
            self.notes = 0;
        }
        for port in self.ports.each() {
            port.show(frame, clear);
        }
        self.lines = frame.lines.len();
    }

    /// Sends a note below the frame. Returns its row, from 0.
    fn note(&mut self, text: &str) -> usize {
        let row = self.lines + 1 + self.notes;
        self.notes += 1;
        for port in self.ports.each() {
            port.note(row, text);
        }
        row
    }
}

/// The text console and the serial ports.
pub struct TextScreen<'fw> {
    console: Console<'fw>,
    serial: Serial<'fw>,
    shown: Vec<Line>,
    columns: usize,
    rows: usize,
}

impl<'fw> TextScreen<'fw> {
    /// The text console and the ports `ports` has open.
    pub fn new(firmware: &'fw Firmware, ports: Ports<'fw>) -> TextScreen<'fw> {
        let console = Console::new(firmware);
        let (columns, rows) = console.size().unwrap_or((WIDTH, 25));
        TextScreen { console, serial: Serial::new(ports), shown: Vec::new(), columns, rows }
    }

    /// Draws one row of `frame` on the console.
    fn console_row(&self, row: usize, line: Option<&Line>) {
        if row >= self.rows {
            return;
        }
        // The last column stays empty, so that the last row does not scroll.
        let room = self.columns.saturating_sub(1).min(WIDTH);
        let text = line.map_or_else(String::new, |line| line.text.clone());
        let attributes = match line {
            Some(line) if line.chosen => (color::BLACK, color::LIGHT_GRAY),
            _ => (color::LIGHT_GRAY, color::BLACK),
        };
        // A console that refuses a move or a color leaves the line where
        // the next write puts it; the serial ports have the same lines.
        let _ = self.console.set_cursor(0, row);
        let _ = self.console.set_attributes(attributes.0, attributes.1);
        let _ = self.console.write(&format!("{text:<room$}"));
        let _ = self.console.set_attributes(color::LIGHT_GRAY, color::BLACK);
    }

    fn console_show(&mut self, frame: &Frame, clear: bool) {
        if clear {
            let _ = self.console.clear();
            self.shown.clear();
        }
        for row in 0..frame.lines.len().max(self.shown.len()) {
            let line = frame.lines.get(row);
            if line != self.shown.get(row) {
                self.console_row(row, line);
            }
        }
        if let Some((row, column)) = frame.cursor {
            let _ = self.console.set_cursor(column, row);
        }
        self.shown.clone_from(&frame.lines);
    }
}

impl<'fw> Drawer<'fw> for TextScreen<'fw> {
    fn show(&mut self, scene: &Scene<'_>, clear: bool) {
        let frame = text::frame(scene);
        self.console_show(&frame, clear);
        self.serial.show(&frame, clear);
    }

    fn note(&mut self, text: &str) {
        let row = self.serial.note(text);
        if row < self.rows {
            let _ = self.console.set_cursor(0, row);
            let _ = self.console.write(text);
        }
    }

    fn ports(&mut self) -> &mut Ports<'fw> {
        &mut self.serial.ports
    }

    fn leaving(&mut self, _how: Leaving) {
        // The text console is what a start finds, as it always has.
    }
}

/// How many rows one call of the firmware's copy takes.
const BAND: usize = 32;

/// The firmware's graphics output, drawn with the look.
pub struct GraphicsScreen<'fw> {
    gop: Gop<'fw>,
    sheet: Sheet<'static>,
    serial: Serial<'fw>,
    width: usize,
    height: usize,
    /// What the screen shows, when `known`.
    back: Vec<u32>,
    /// What is being drawn.
    next: Vec<u32>,
    /// Some rows of `next` as the firmware takes them.
    band: Vec<Pixel>,
    /// Whether the screen shows `back`: not before the first picture, and
    /// not after a copy that failed.
    known: bool,
    layout: Option<Layout>,
    notes: Vec<String>,
}

/// A vector of `len` copies of `value`, or none if there is no room.
fn filled<T: Clone>(value: T, len: usize) -> Option<Vec<T>> {
    let mut vector = Vec::new();
    vector.try_reserve_exact(len).ok()?;
    vector.resize(len, value);
    Some(vector)
}

impl<'fw> GraphicsScreen<'fw> {
    /// The graphics output, drawn with `letters` (the sheets' file `ob`
    /// made), after a mode that is not too small is chosen. Nothing is
    /// drawn until the menu shows.
    ///
    /// # Errors
    ///
    /// Gives the ports back when there is no graphics output, the letters
    /// are empty or not a sheets' file, or there is no room for the
    /// picture: the menu is then drawn as text.
    pub fn open(
        firmware: &'fw Firmware,
        ports: Ports<'fw>,
        letters: &'static [u8],
    ) -> Result<GraphicsScreen<'fw>, Ports<'fw>> {
        let Ok(sheet) = Sheet::parse(letters) else { return Err(ports) };
        let Ok(gop) = Gop::open(firmware) else { return Err(ports) };
        let size = |mode: &efiapi::gop::ModeInfo| {
            (usize::try_from(mode.width).unwrap_or(0), usize::try_from(mode.height).unwrap_or(0))
        };
        let current = gop.mode();
        let modes: Vec<(u32, usize, usize)> = gop
            .modes()
            .unwrap_or_default()
            .iter()
            .map(|mode| (mode.number, size(mode).0, size(mode).1))
            .collect();
        if let Some(number) = look::mode_for(size(&current), &modes) {
            // A screen that refuses stays as it is, and is drawn on as it is.
            let _ = gop.set_mode(number);
        }
        let (width, height) = size(&gop.mode());
        let pixels = width.checked_mul(height).filter(|&pixels| pixels > 0);
        let buffers = pixels.and_then(|pixels| {
            Some((filled(0, pixels)?, filled(0, pixels)?, filled(Pixel::default(), width * BAND)?))
        });
        let Some((back, next, band)) = buffers else { return Err(ports) };
        // Which modes a machine's firmware offers says whether it can show
        // the menu and the system at the monitor's own size.
        let mut ports = ports;
        let number = gop.mode().number;
        for &mode in &modes {
            ports.log(&look::mode_line(mode, mode.0 == number));
        }
        // Nothing of the graphical menu reaches `ConOut`, so the ports it
        // writes to are drawn on here.
        ports.draw_on_mirrored();
        Ok(GraphicsScreen {
            gop,
            sheet,
            serial: Serial::new(ports),
            width,
            height,
            back,
            next,
            band,
            known: false,
            layout: None,
            notes: Vec::new(),
        })
    }

    /// Paints the layout and sends the rows that changed.
    fn draw(&mut self) {
        let Some(layout) = &self.layout else { return };
        layout.paint(&self.sheet, &mut self.next);
        let rows = if self.known {
            look::changed(&self.back, &self.next, self.width)
        } else {
            Some(0..self.height)
        };
        if let Some(rows) = rows {
            self.known = self.send(rows);
            mem::swap(&mut self.back, &mut self.next);
        }
    }

    /// Sends rows of `next` to the screen. False if the firmware refused.
    fn send(&mut self, rows: Range<usize>) -> bool {
        let mut row = rows.start;
        while row < rows.end {
            let count = BAND.min(rows.end - row);
            let source = &self.next[row * self.width..(row + count) * self.width];
            for (pixel, &color) in self.band.iter_mut().zip(source) {
                let [_, red, green, blue] = color.to_be_bytes();
                *pixel = Pixel { blue, green, red, reserved: 0 };
            }
            let area = Blit {
                source_x: 0,
                source_y: 0,
                destination_x: 0,
                destination_y: row,
                width: self.width,
                height: count,
            };
            if self.gop.blt(&self.band, self.width, &area).is_err() {
                return false;
            }
            row += count;
        }
        true
    }
}

impl<'fw> Drawer<'fw> for GraphicsScreen<'fw> {
    fn show(&mut self, scene: &Scene<'_>, clear: bool) {
        self.serial.show(&text::frame(scene), clear);
        if clear {
            self.notes.clear();
        }
        self.layout = Layout::of(&self.sheet, scene, self.width, self.height);
        if let Some(layout) = &mut self.layout {
            for note in &self.notes {
                layout.note(&self.sheet, note);
            }
        }
        self.draw();
    }

    fn note(&mut self, text: &str) {
        self.serial.note(text);
        self.notes.push(text.to_string());
        if let Some(layout) = &mut self.layout {
            layout.note(&self.sheet, text);
            self.draw();
        }
    }

    fn ports(&mut self) -> &mut Ports<'fw> {
        &mut self.serial.ports
    }

    fn leaving(&mut self, how: Leaving) {
        // A menu that never showed drew nothing, and leaves nothing to undo.
        if self.layout.is_none() {
            return;
        }
        look::leave(how, self.width, &mut self.next);
        self.known = self.send(0..self.height);
        mem::swap(&mut self.back, &mut self.next);
        self.layout = None;
    }
}
