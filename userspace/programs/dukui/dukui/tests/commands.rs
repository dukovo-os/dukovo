// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Commands)]` on a group that uses most of section 9.1's
//! attributes: what `Commands` answers for each command, `with_value` for
//! value controls (section 10.1), and the group's file in the commands
//! folder, `commands/canvas.toml`, which the derive's own test compares.

#![forbid(unsafe_code)]

use dukui::{Carried, Commands, Declare, Model, ModelCx, SetsValue};

/// A drawing whose shapes are numbered.
pub struct Canvas {
    zoom: f64,
    grid: bool,
}

/// What a person, a script or a client can do with a drawing.
#[derive(Commands)]
#[commands(model = Canvas)]
pub enum CanvasCommand {
    /// Sets how far the drawing is zoomed in.
    #[command(range = 0.1..=8.0, bind("Ctrl+0", 1.0), bind("Ctrl+1", 2.0), no_merge)]
    SetZoom(f64),
    /// Shows or hides the grid.
    #[command(view, shortcut = "Ctrl+'")]
    SetGrid {
        /// Whether the grid is shown.
        #[value]
        shown: bool,
    },
    /// Removes every shape.
    #[command(destructive, confirm, shortcut = ["Ctrl+Shift+K", "Ctrl+Shift+Delete"])]
    Clear,
    /// Deletes a shape.
    #[command(standard = Delete)]
    Delete {
        /// The shape's number.
        shape: u32,
    },
    /// Sends the drawing to a printer.
    #[command(uses("print"), long)]
    Print {
        /// How many copies to print.
        copies: u8,
    },
    /// The drawing was saved, or could not be.
    #[command(internal)]
    Saved(Carried<Result<(), String>>),
}

impl Model for Canvas {
    type Command = CanvasCommand;

    fn declare(_: &mut Declare<Canvas>) {}

    fn run(&mut self, command: CanvasCommand, _: &mut ModelCx<Canvas>) {
        match command {
            CanvasCommand::SetZoom(zoom) => self.zoom = zoom,
            CanvasCommand::SetGrid { shown } => self.grid = shown,
            CanvasCommand::Clear
            | CanvasCommand::Delete { .. }
            | CanvasCommand::Print { .. }
            | CanvasCommand::Saved(_) => {}
        }
    }
}

#[test]
fn each_command_has_its_prefixed_id_and_a_standard_one_keeps_its_own() {
    let ids = [
        CanvasCommand::SetZoom(1.0).id(),
        CanvasCommand::SetGrid { shown: true }.id(),
        CanvasCommand::Clear.id(),
        CanvasCommand::Delete { shape: 3 }.id(),
        CanvasCommand::Print { copies: 1 }.id(),
        CanvasCommand::Saved(Ok(()).into()).id(),
    ];
    assert_eq!(
        ids,
        [
            "canvas.set-zoom",
            "canvas.set-grid",
            "canvas.clear",
            "canvas.delete",
            "canvas.print",
            "canvas.saved"
        ]
    );
}

#[test]
fn each_command_answers_the_attributes_it_was_given() {
    let clear = CanvasCommand::Clear.attributes();
    assert!(clear.destructive && clear.confirm && !clear.view);
    let grid = CanvasCommand::SetGrid { shown: false }.attributes();
    assert!(grid.view && !grid.destructive);
    assert!(CanvasCommand::SetZoom(1.0).attributes().no_merge);
    assert_eq!(CanvasCommand::Delete { shape: 1 }.attributes().standard, Some("edit.delete"));
    let print = CanvasCommand::Print { copies: 2 }.attributes();
    assert!(print.long);
    assert_eq!(print.uses, ["print"]);
    assert!(CanvasCommand::Saved(Ok(()).into()).attributes().internal);
}

#[test]
fn with_value_fills_the_value_field_and_leaves_the_rest() {
    assert_eq!(CanvasCommand::SetZoom(1.0).with_value(4.0), CanvasCommand::SetZoom(4.0));
    assert_eq!(
        CanvasCommand::SetGrid { shown: false }.with_value(true),
        CanvasCommand::SetGrid { shown: true }
    );
}

#[test]
fn a_value_outside_its_range_or_nan_is_out_of_range() {
    for (zoom, inside) in
        [(0.1, true), (8.0, true), (1.0, true), (0.05, false), (8.5, false), (f64::NAN, false)]
    {
        assert_eq!(CanvasCommand::SetZoom(zoom).in_range(), inside, "{zoom}");
    }
    assert!(CanvasCommand::SetGrid { shown: true }.in_range(), "a command with no range");
    assert!(CanvasCommand::Clear.in_range());
}

#[test]
fn the_derived_clone_debug_and_equality_see_every_field() {
    let print = CanvasCommand::Print { copies: 2 };
    assert_eq!(print.clone(), print);
    assert_ne!(print, CanvasCommand::Print { copies: 3 });
    assert_ne!(CanvasCommand::Clear, CanvasCommand::SetZoom(1.0));
    assert_eq!(format!("{print:?}"), "Print { copies: 2 }");
    assert_eq!(format!("{:?}", CanvasCommand::SetZoom(0.5)), "SetZoom(0.5)");
    assert_eq!(format!("{:?}", CanvasCommand::Clear), "Clear");
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "CanvasCommand::SetZoom takes `f64` as its value, and was given `&str`")]
fn a_value_of_the_wrong_type_is_a_bug() {
    let _ = CanvasCommand::SetZoom(1.0).with_value("two");
}
