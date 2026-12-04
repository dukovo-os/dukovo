// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the menu is drawn on (design 3.6.8).
//!
//! [`Drawer`] is the seam between the menu's state and a screen: the
//! program tells it what the [`Scene`] is and whether the screen changed,
//! and it draws. [`TextScreen`] draws the lines of `boot_manager::text` on
//! the firmware's text console and on the serial ports, which is also what
//! a machine with no graphics output shows. The graphical drawer of the
//! look (step 5) is another `Drawer` fed the same scene and the same
//! `words`.
//!
//! If the menu shows on the serial port and not on the screen, or the
//! reverse, look at `ConOut` first: a firmware that mirrors the console to
//! its serial port shows the text console's lines there, and the port is
//! then left to it (`serial.rs`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use boot_manager::text::{self, Frame, Line, Scene, WIDTH};
use efiapi::Firmware;
use efiapi::console::{Console, color};

use crate::serial::Ports;

/// Something the menu is drawn on.
pub trait Drawer {
    /// Draws the scene. `clear` says the screen is a new one, which is
    /// drawn from the top; otherwise only what changed since the last call.
    fn show(&mut self, scene: &Scene<'_>, clear: bool);

    /// Says one plain line below what is drawn: a write that did not
    /// happen, or a port that was left out.
    fn note(&mut self, text: &str);
}

/// The text console and the serial ports.
pub struct TextScreen<'fw> {
    console: Console<'fw>,
    ports: Ports<'fw>,
    shown: Vec<Line>,
    columns: usize,
    rows: usize,
    notes: usize,
}

impl<'fw> TextScreen<'fw> {
    /// The text console and the ports `ports` has open.
    pub fn new(firmware: &'fw Firmware, ports: Ports<'fw>) -> TextScreen<'fw> {
        let console = Console::new(firmware);
        let (columns, rows) = console.size().unwrap_or((WIDTH, 25));
        TextScreen { console, ports, shown: Vec::new(), columns, rows, notes: 0 }
    }

    /// The ports, for their keys.
    pub fn ports(&mut self) -> &mut Ports<'fw> {
        &mut self.ports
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

impl Drawer for TextScreen<'_> {
    fn show(&mut self, scene: &Scene<'_>, clear: bool) {
        let frame = text::frame(scene);
        if clear {
            self.notes = 0;
        }
        self.console_show(&frame, clear);
        for port in self.ports.each() {
            port.show(&frame, clear);
        }
    }

    fn note(&mut self, text: &str) {
        let row = self.shown.len() + 1 + self.notes;
        self.notes += 1;
        if row < self.rows {
            let _ = self.console.set_cursor(0, row);
            let _ = self.console.write(text);
        }
        for port in self.ports.each() {
            port.note(row, text);
        }
    }
}
