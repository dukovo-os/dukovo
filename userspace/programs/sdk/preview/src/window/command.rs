// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person can do in the window. What a preview is shown with and
//! which parts the window has are commands of their own models.

use std::sync::Arc;

use dukui::prelude::*;
use dukui_host::Input;

use super::editor::Spot;
use super::game::Pace;
use super::viewing::ViewingCommand;
use super::with::WithCommand;
use crate::session::Event;

/// The commands of the window.
#[derive(Commands)]
#[commands(prefix = "preview", uses(WithCommand, ViewingCommand))]
pub enum PreviewCommand {
    /// Shows the previews of another app, in a window of their own.
    #[command(standard = Open)]
    OpenAnother,
    /// Writes the chosen picture into a file.
    #[command(standard = Save)]
    SavePicture,
    /// Writes the pictures of every preview in every variant into a folder.
    #[command(view, shortcut = "Ctrl+Shift+S")]
    SaveAllPictures,
    /// Writes those of the chosen preview into a folder.
    #[command(view, icon = "document-save")]
    SavePictures,
    /// Copies the chosen picture.
    #[command(standard = Copy)]
    CopyPicture,
    /// Opens the code of the preview in the person's editor.
    #[command(view, icon = "accessories-text-editor", shortcut = "Ctrl+E")]
    OpenInEditor,
    /// Opens a place in the code there.
    #[command(view)]
    ShowCode(Spot),
    /// Opens the code there that made this line of what the screen reader
    /// says.
    #[command(internal)]
    OpenLine(usize),
    /// Shows the element the person pointed at in the picture, or else the
    /// one with the focus there, in the app's inspector.
    #[command(view)]
    LookAtElement,
    /// Opens the code there that makes it.
    #[command(view, icon = "accessories-text-editor")]
    ShowElementCode,
    /// Copies what it is in, from the window on.
    #[command(view, icon = "edit-copy")]
    CopyElementPath,
    /// Shows what the app wrote to its standard error.
    #[command(view, icon = "utilities-terminal")]
    ShowPrinted,
    /// Shows it no more.
    #[command(view)]
    HidePrinted,
    /// Builds and shows the code again as it changes, or not.
    #[command(view)]
    Follow(bool),

    /// Shows the preview from its beginning.
    #[command(standard = Refresh)]
    StartAgain,

    /// Has the app's game go on, or holds it.
    #[command(view, icon = "media-playback-start", shortcut = "F8")]
    PlayGame(bool),
    /// Has the held one show its next frame.
    #[command(view, icon = "media-frame-next", shortcut = "F7")]
    NextFrame,
    /// Has it show the frame before.
    #[command(view, icon = "media-frame-previous", shortcut = "Shift+F7")]
    FrameBefore,
    /// Holds it at the frame of this number.
    #[command(view)]
    ShowFrame(u64),
    /// Has it go at this pace.
    #[command(view)]
    PaceGame(Pace),
    /// Begins it again.
    #[command(view, icon = "media-skip-backward")]
    BeginGame,

    /// Draws the picture larger.
    #[command(standard = ZoomIn)]
    Larger,
    /// Draws it smaller, until all of it shows.
    #[command(standard = ZoomOut)]
    Smaller,
    /// Draws it as large as the app is on the screen.
    #[command(standard = ZoomReset)]
    RealSize,

    /// Lists only the previews whose name holds this text.
    #[command(view)]
    SetSearch(String),
    /// Shows the preview of this test.
    #[command(view)]
    Choose(String),
    /// Copies the name of the chosen preview.
    #[command(view, icon = "edit-copy")]
    CopyName,
    /// Shows what the preview is shown with over the picture.
    #[command(view)]
    ShowPanel(bool),

    /// Shows the preview in this variant, alive.
    #[command(view)]
    OpenVariant(String),
    /// Shows only the variants in the theme of the chosen one, or all.
    #[command(view)]
    OnlyThisTheme(bool),
    /// Copies an example of a preview.
    #[command(view)]
    CopyExample,
    /// Opens the page about previews.
    #[command(view, uses("link.open"))]
    ReadMore,

    /// Takes the new picture as the one it is to be.
    #[command(view)]
    Take(String),
    /// Takes that of the chosen one.
    #[command(view, icon = "dialog-success", shortcut = "T")]
    TakeChosen,
    /// Leaves the picture of before as the one it is to be.
    #[command(view)]
    Leave(String),
    /// Leaves that of the chosen one.
    #[command(view, shortcut = "L")]
    LeaveChosen,
    /// Takes the new pictures of the chosen one's preview.
    #[command(view, icon = "dialog-success")]
    TakeAllOfPreview,
    /// Takes every new picture.
    #[command(view)]
    TakeAll,

    /// Allows the app what it asks for.
    #[command(view)]
    Allow,
    /// Allows it this time.
    #[command(view)]
    AllowOnce,
    /// Does not allow it.
    #[command(view)]
    Refuse,
    /// Presses the notification, as on its place on Dukovo.
    #[command(internal)]
    PressNotice(String),
    /// Presses the button of this number of a notification.
    #[command(internal)]
    PressNoticeButton(String, u32),

    /// Another preview was chosen in the list.
    #[command(internal)]
    Select(SelectionChange<String>),
    /// Another variant was chosen.
    #[command(internal)]
    SelectVariant(SelectionChange<String>),
    /// Another picture that differs was chosen.
    #[command(internal)]
    SelectDifference(SelectionChange<String>),
    /// The person did this in the picture.
    #[command(internal)]
    Input(Carried<Input>),
    /// The person asks for what there is to do with the element at this
    /// place of the picture, in its pixels.
    #[command(internal)]
    PointAt(f64, f64),
    /// Something else than the picture has the keyboard now, beside a game.
    #[command(internal)]
    LeftGame,
    /// The person leaves the picture by the keyboard.
    #[command(internal)]
    LeavePicture,
    /// The stage is this wide and this high, with so many of the screen's
    /// pixels to a point.
    #[command(internal)]
    Staged(f64, f64, f64),
    /// Something of the project, its builds or its programs was heard.
    #[command(internal, uses("link.open"))]
    Heard(Carried<Event>),
    /// The picture was shown.
    #[command(internal)]
    Presented,
    /// A program that is waited for took its time.
    #[command(internal)]
    TimeIsUp,
    /// What the preview is shown with changed.
    #[command(internal)]
    WithChanged,
    /// The window that shows the app as it was says something.
    #[command(internal)]
    WasChanged,
    /// What the window shows changed.
    #[command(internal)]
    ViewingChanged,
    /// The bytes of the picture that is copied were read.
    #[command(internal)]
    PutPicture(Carried<Arc<[u8]>>),
    /// A file for the picture was chosen, or none.
    #[command(internal)]
    SaveInto(Option<FileRef>),
    /// A folder for the pictures was chosen, or none.
    #[command(internal)]
    SaveAllInto(Option<FileRef>, bool),
    /// The folder of another app was chosen, or none.
    #[command(internal)]
    OpenFolder(Option<FileRef>),
    /// A test was written, whose last line is still to be, at this place.
    #[command(internal)]
    TestWritten(Text, Spot),
    /// Something that took a while is done, or why it is not.
    #[command(internal)]
    Done(Result<Text, Text>),
}
