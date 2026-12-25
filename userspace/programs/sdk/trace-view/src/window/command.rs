// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do in the window. What is below the lanes is a command
//! of [`Viewing`](super::viewing::Viewing).

use std::io;

use dukui::prelude::*;
use trace_model::lanes::{Filter, What};
use trace_model::window::Told;
use trace_model::{Thing, Time};

use super::load::Loaded;
use super::table::Column;
use super::viewing::ViewingCommand;
use crate::look::{Rows, Step};

/// The commands of the window.
#[derive(Commands)]
#[commands(prefix = "trace", uses(ViewingCommand))]
pub enum TraceCommand {
    /// Shows the trace of another file.
    #[command(standard = Open)]
    Open,
    /// Writes the trace into a file.
    #[command(standard = Save)]
    Save,
    /// Writes it into a file that Perfetto opens.
    #[command(view)]
    Export,
    /// Traces the app again.
    #[command(standard = Refresh)]
    Again,

    /// Shows the lane with the commands, or not.
    #[command(view)]
    ShowCommands(bool),
    /// Shows the lane with the frames, or not.
    #[command(view)]
    ShowFrames(bool),
    /// Shows the lanes of the threads, or not.
    #[command(view)]
    ShowThreads(bool),
    /// Shows the lanes of the calls, or not.
    #[command(view)]
    ShowCalls(bool),
    /// Shows all of the trace, with nothing left out.
    #[command(standard = ZoomReset)]
    ShowAll,
    /// Shows a shorter stretch.
    #[command(standard = ZoomIn)]
    Closer,
    /// Shows a longer stretch.
    #[command(standard = ZoomOut)]
    Farther,
    /// Shows only what was in the time of a late frame, or all.
    #[command(view)]
    OnlyLate(bool),
    /// Shows only what has this text in its name, or in the name of its
    /// file.
    #[command(view)]
    SetSearch(String),

    /// Opens the line of the app's code that made the chosen thing.
    #[command(view, shortcut = "Ctrl+E")]
    ShowLine,
    /// Copies what is known of it.
    #[command(standard = Copy)]
    CopyIt,
    /// Shows only the calls of its name.
    #[command(view)]
    OnlyLikeThis,
    /// Shows no calls of its name.
    #[command(view)]
    LeaveOutLikeThis,
    /// Shows only the time of it.
    #[command(view, shortcut = "Z")]
    CloseIn,

    /// Hides the lane the keyboard is in.
    #[command(view)]
    HideLane,
    /// Moves it up.
    #[command(view, shortcut = "Alt+Up")]
    LaneUp,
    /// Moves it down.
    #[command(view, shortcut = "Alt+Down")]
    LaneDown,
    /// Shows all lanes in the order they are built in.
    #[command(view)]
    LanesAsBuilt,

    /// Opens the page about tasks.
    #[command(view, uses("link.open"))]
    ReadAboutTasks,

    /// The wheel was turned, which makes the stretch so many times as long
    /// and leaves this place of it where it is.
    #[command(internal)]
    Zoom(f64, f64),
    /// What shows is moved by so many times its length.
    #[command(internal)]
    Pan(f64),
    /// This was picked in a lane.
    #[command(internal)]
    Pick(Option<Thing>, What),
    /// This was picked in the flame graph.
    #[command(internal)]
    PickBelow(Option<Thing>),
    /// The keyboard goes into this lane.
    #[command(internal)]
    Enter(What),
    /// This stretch was chosen.
    #[command(internal)]
    Choose(Time),
    /// An arrow key was pressed in the lanes.
    #[command(internal)]
    Go(Step),
    /// One was in the flame graph.
    #[command(internal)]
    GoBelow(Step),
    /// Other rows of the table were chosen.
    #[command(internal)]
    Select(SelectionChange<Thing>),
    /// The table is to be in this order.
    #[command(internal)]
    Sort(Sorts<Column>),

    /// The trace was read, or why it was not.
    #[command(internal)]
    Loaded(Carried<Result<Loaded, Text>>),
    /// A file to open was chosen, or none.
    #[command(internal)]
    OpenFrom(Option<FileRef>),
    /// A file to save the trace in was chosen, or none.
    #[command(internal)]
    SaveInto(Option<FileRef>),
    /// One for Perfetto was.
    #[command(internal)]
    ExportInto(Option<FileRef>),
    /// Something that took a while is done, or why it is not.
    #[command(internal)]
    Done(Result<Text, Text>),
    /// The app was traced again, or why it was not.
    #[command(internal)]
    Answered(Carried<io::Result<Told>>),
    /// What the filter let through.
    #[command(internal)]
    Sieved(Carried<(Filter, Rows)>),
    /// The rows of the table.
    #[command(internal)]
    Listed(Carried<Keys<Thing>>),
    /// What the window shows, and how, changed.
    #[command(internal)]
    ViewingChanged,
}
