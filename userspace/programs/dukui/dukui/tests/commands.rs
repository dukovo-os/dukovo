// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[derive(Commands)]` on a group that uses most of section 9.1's
//! attributes: what `Commands` answers for each command, `with_value` for
//! value controls (section 10.1), and the group's file in the commands
//! folder, `commands/canvas.toml`, which the derive's own test compares.

#![forbid(unsafe_code)]

use dukui::__private::KeyedMake;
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
    #[command(view, shortcut = "Ctrl+'", bind("Ctrl+G", true))]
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
    /// Quits the drawing program.
    #[command(standard = Quit)]
    Quit,
    /// Puts a shape on a layer.
    #[command(bind("Ctrl+2", 2), bind("Ctrl+3", 3))]
    Layer {
        /// The shape's number.
        shape: u32,
        /// The layer it goes on.
        #[value]
        layer: u8,
    },
    /// Takes a picture of the drawing, from any app.
    #[command(
        shortcut = "Ctrl+K Ctrl+S",
        global_shortcut = "Ctrl+Alt+S",
        gamepad = ["North", "LeftShoulder+West"],
        bridge
    )]
    Snapshot,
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
            | CanvasCommand::Quit
            | CanvasCommand::Layer { .. }
            | CanvasCommand::Snapshot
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
        CanvasCommand::Quit.id(),
        CanvasCommand::Layer { shape: 1, layer: 1 }.id(),
        CanvasCommand::Snapshot.id(),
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
            "canvas.quit",
            "canvas.layer",
            "canvas.snapshot",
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
fn the_attributes_carry_a_global_shortcut_and_controller_buttons() {
    let snapshot = CanvasCommand::Snapshot.attributes();
    assert_eq!(snapshot.global_shortcut, Some("Ctrl+Alt+S"));
    assert_eq!(snapshot.gamepad, ["North", "LeftShoulder+West"]);
    assert_eq!(snapshot.shortcuts, ["Ctrl+K Ctrl+S"]);
    assert!(snapshot.bridge);
    let clear = CanvasCommand::Clear.attributes();
    assert_eq!(clear.global_shortcut, None);
    assert!(clear.gamepad.is_empty());
}

/// The keys of each keyed command, with what it makes: the command whole,
/// or the ID of the offer whose value it changes.
fn keyed() -> Vec<(Vec<&'static str>, Result<CanvasCommand, &'static str>)> {
    CanvasCommand::keyed()
        .into_iter()
        .map(|keyed| {
            let made = match keyed.make {
                KeyedMake::Whole(command) => Ok(command),
                KeyedMake::Rebind { id, .. } => Err(id),
            };
            (keyed.keys.to_vec(), made)
        })
        .collect()
}

#[test]
fn keyed_lists_what_a_key_reaches_with_nothing_to_take_arguments_from() {
    let keyed = keyed();
    let find = |keys: &[&str]| {
        keyed.iter().find(|(own, _)| own == keys).unwrap_or_else(|| panic!("no entry for {keys:?}"))
    };
    // A command with no fields and shortcuts is whole, with all of them.
    assert_eq!(find(&["Ctrl+Shift+K", "Ctrl+Shift+Delete"]).1, Ok(CanvasCommand::Clear));
    assert_eq!(find(&["Ctrl+K Ctrl+S"]).1, Ok(CanvasCommand::Snapshot));
    // A standard command's keys are the keymap's, so it lists none.
    assert_eq!(find(&[]).1, Ok(CanvasCommand::Quit));
    // A bind on the one field is the command whole, with that value.
    assert_eq!(find(&["Ctrl+0"]).1, Ok(CanvasCommand::SetZoom(1.0)));
    assert_eq!(find(&["Ctrl+1"]).1, Ok(CanvasCommand::SetZoom(2.0)));
    assert_eq!(find(&["Ctrl+G"]).1, Ok(CanvasCommand::SetGrid { shown: true }));
    // A bind on a command with other fields changes the nearest offer's value.
    assert_eq!(find(&["Ctrl+2"]).1, Err("canvas.layer"));
    assert_eq!(find(&["Ctrl+3"]).1, Err("canvas.layer"));
}

#[test]
fn keyed_leaves_out_a_command_with_fields_and_no_bind_and_an_internal_one() {
    let keyed = keyed();
    // Clear, Quit, Snapshot, two SetZoom binds, SetGrid's bind and two Layer binds.
    assert_eq!(keyed.len(), 8, "{keyed:?}");
    let made: Vec<_> = keyed.iter().filter_map(|(_, made)| made.as_ref().ok()).collect();
    assert!(!made.iter().any(|command| matches!(
        command,
        CanvasCommand::Saved(_) | CanvasCommand::Print { .. } | CanvasCommand::Delete { .. }
    )));
    assert!(keyed.iter().all(|(keys, _)| !keys.contains(&"Ctrl+Alt+S")), "a global shortcut");
}

#[test]
fn a_rebind_changes_the_value_of_the_command_it_is_given() {
    let keyed = CanvasCommand::keyed();
    let rebind = keyed
        .iter()
        .find_map(|keyed| match keyed.make {
            KeyedMake::Rebind { rebind, .. } if keyed.keys == ["Ctrl+3"] => Some(rebind),
            _ => None,
        })
        .expect("Ctrl+3 rebinds");
    assert_eq!(
        rebind(CanvasCommand::Layer { shape: 7, layer: 0 }),
        CanvasCommand::Layer { shape: 7, layer: 3 }
    );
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
fn a_command_says_whether_it_has_arguments() {
    assert!(CanvasCommand::SetZoom(1.0).has_args());
    assert!(CanvasCommand::Print { copies: 2 }.has_args());
    assert!(!CanvasCommand::Clear.has_args());
    assert!(!CanvasCommand::Quit.has_args());
}

#[test]
fn a_ranged_command_gives_its_bounds_and_the_others_none() {
    assert_eq!(CanvasCommand::SetZoom(1.0).value_range(), Some(0.1..=8.0));
    assert_eq!(CanvasCommand::SetGrid { shown: true }.value_range(), None);
    assert_eq!(CanvasCommand::Clear.value_range(), None);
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

#[test]
fn commands_that_differ_only_in_their_value_merge() {
    let layer = |shape, layer| CanvasCommand::Layer { shape, layer };
    assert!(layer(1, 2).same_but_value(&layer(1, 3)));
    assert!(!layer(1, 2).same_but_value(&layer(2, 2)));
    let grid = |shown| CanvasCommand::SetGrid { shown };
    assert!(grid(true).same_but_value(&grid(false)));
    assert!(!grid(true).same_but_value(&layer(1, 1)));
    assert!(!CanvasCommand::Quit.same_but_value(&CanvasCommand::Quit));
}
