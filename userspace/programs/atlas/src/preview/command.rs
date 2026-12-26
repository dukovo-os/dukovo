// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What reaches the window of a preview: what the person does with the file
//! and with the look at it, and what comes back.

use std::sync::Arc;

use dukui::layout::{Point, Vector};
use dukui::prelude::*;
use dukui::{Attributes, Edit};
use file_kit::list::Item;
use file_kit::menus::{Does, Line};

use super::peek::OnPeek;
use super::sight;
use crate::commands::words;

/// The keys of the window that no menu of files has.
const LEAVE: &[&str] = &["Escape", "Ctrl+W"];
const NEXT: &[&str] = &["Right", "Down"];
const BEFORE: &[&str] = &["Left", "Up"];

/// What reaches the window of a preview.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewCommand {
    /// Something came back from the look into the file.
    Peek(OnPeek),
    /// A key, for something that is done with files.
    Key(Does),
    /// A line of a menu, or a button.
    Line(Box<Line>),
    /// The key that opened the window closes it.
    Close,
    /// Escape: ends the search in the text, or else closes the window.
    Leave,
    /// The files beside the one that was opened alone, and which it is.
    Beside(Option<(Vec<Arc<Item>>, usize)>),
    /// Goes to the next file, or to the one before.
    Go(bool),
    /// The picture is looked at in another way.
    See(OnSight),
    /// The picture as it shows goes to the clipboard.
    CopyPicture,
    /// The picture is written, to go there.
    Written(Carried<Option<Vec<u8>>>),
    /// Something of the search in the text.
    Find(OnFind),
    /// The picture is behind the windows now, or why not.
    Papered(Result<(), Text>),
    /// What could not be done was read.
    Read,
    /// Something changed that the window shows and shares.
    Shared,
}

/// How a picture is to be looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnSight {
    /// So many times as large as now, around this point or the middle.
    Zoom(f64, Option<Point>),
    /// Moved with the pointer.
    Move(Vector),
    /// At 100 percent around this point, or whole again.
    Toggle(Point),
    /// At 100 percent.
    Full,
    /// Whole.
    Whole,
    /// Turned to the right, or to the left.
    Turn(bool),
}

/// What is done to find something in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnFind {
    /// The field is to show.
    Open,
    /// This was typed.
    Typed(String),
    /// The next place, or the one before.
    Go(bool),
}

impl PreviewCommand {
    /// One step closer to the picture, or away from it.
    #[must_use]
    pub fn zoom(closer: bool) -> PreviewCommand {
        let factor = if closer { sight::STEP } else { 1.0 / sight::STEP };
        PreviewCommand::See(OnSight::Zoom(factor, None))
    }

    /// What has a key whatever the file is.
    pub fn keyed() -> impl Iterator<Item = PreviewCommand> {
        [
            PreviewCommand::Close,
            PreviewCommand::Leave,
            PreviewCommand::Go(true),
            PreviewCommand::Go(false),
            PreviewCommand::Key(Does::Open),
            PreviewCommand::Key(Does::Copy),
            PreviewCommand::Key(Does::CopyPath),
        ]
        .into_iter()
    }

    /// What has a key for a picture.
    pub fn keyed_for_picture() -> impl Iterator<Item = PreviewCommand> {
        [
            PreviewCommand::zoom(true),
            PreviewCommand::zoom(false),
            PreviewCommand::See(OnSight::Whole),
            PreviewCommand::See(OnSight::Full),
            PreviewCommand::See(OnSight::Turn(true)),
            PreviewCommand::See(OnSight::Turn(false)),
            PreviewCommand::CopyPicture,
        ]
        .into_iter()
    }

    /// The ways to look at a picture that its menu has.
    pub fn ways_to_see() -> impl Iterator<Item = PreviewCommand> {
        [OnSight::Whole, OnSight::Full, OnSight::Turn(true), OnSight::Turn(false)]
            .map(PreviewCommand::See)
            .into_iter()
    }

    /// What has a key for a text.
    pub fn keyed_for_text() -> impl Iterator<Item = PreviewCommand> {
        [OnFind::Open, OnFind::Go(true), OnFind::Go(false)].map(PreviewCommand::Find).into_iter()
    }

    fn keys(&self) -> &'static [&'static str] {
        match self {
            PreviewCommand::Key(does) => does.keys(),
            PreviewCommand::Close => Does::Preview.keys(),
            PreviewCommand::Leave => LEAVE,
            PreviewCommand::Go(true) => NEXT,
            PreviewCommand::Go(false) => BEFORE,
            PreviewCommand::See(see) => match see {
                OnSight::Zoom(factor, None) if *factor > 1.0 => &["Ctrl++"],
                OnSight::Zoom(_, None) => &["Ctrl+-"],
                OnSight::Whole => &["Ctrl+0"],
                OnSight::Full => &["Ctrl+1"],
                OnSight::Turn(true) => &["Ctrl+R"],
                OnSight::Turn(false) => &["Ctrl+Shift+R"],
                OnSight::Zoom(..) | OnSight::Move(_) | OnSight::Toggle(_) => &[],
            },
            PreviewCommand::CopyPicture => &["Ctrl+Shift+X"],
            PreviewCommand::Find(OnFind::Open) => &["Ctrl+F"],
            PreviewCommand::Find(OnFind::Go(true)) => &["F3", "Ctrl+G"],
            PreviewCommand::Find(OnFind::Go(false)) => &["Shift+F3", "Ctrl+Shift+G"],
            _ => &[],
        }
    }

    fn icon(&self) -> Option<&'static str> {
        Some(match self {
            PreviewCommand::Key(does) => return does.icon(),
            PreviewCommand::See(OnSight::Zoom(factor, _)) if *factor > 1.0 => "zoom-in",
            PreviewCommand::See(OnSight::Zoom(..)) => "zoom-out",
            PreviewCommand::CopyPicture => "image-x-generic",
            PreviewCommand::Find(OnFind::Go(true)) => "go-next",
            PreviewCommand::Find(OnFind::Go(false)) => "go-previous",
            _ => return None,
        })
    }
}

impl Commands for PreviewCommand {
    fn id(&self) -> &'static str {
        match self {
            PreviewCommand::Key(does) => does.command(),
            PreviewCommand::Line(line) => line.does.command(),
            PreviewCommand::Peek(_) => "atlas-preview.peek",
            // Whatever key a person gives to the preview closes it too.
            PreviewCommand::Close => Does::Preview.command(),
            PreviewCommand::Leave => "atlas-preview.leave",
            PreviewCommand::Go(true) => "atlas-preview.next",
            PreviewCommand::Go(false) => "atlas-preview.before",
            PreviewCommand::See(see) => match see {
                OnSight::Zoom(factor, _) if *factor > 1.0 => "atlas-preview.larger",
                OnSight::Zoom(..) => "atlas-preview.smaller",
                OnSight::Move(_) => "atlas-preview.move",
                OnSight::Toggle(_) => "atlas-preview.toggle",
                OnSight::Full => "atlas-preview.full",
                OnSight::Whole => "atlas-preview.whole",
                OnSight::Turn(true) => "atlas-preview.turn-right",
                OnSight::Turn(false) => "atlas-preview.turn-left",
            },
            PreviewCommand::CopyPicture => "atlas-preview.copy-picture",
            PreviewCommand::Written(_) => "atlas-preview.written",
            PreviewCommand::Find(OnFind::Open) => "atlas-preview.find",
            PreviewCommand::Find(OnFind::Typed(_)) => "atlas-preview.find-typed",
            PreviewCommand::Find(OnFind::Go(true)) => "atlas-preview.find-next",
            PreviewCommand::Find(OnFind::Go(false)) => "atlas-preview.find-before",
            PreviewCommand::Papered(_) => "atlas-preview.papered",
            PreviewCommand::Read => "atlas-preview.read",
            PreviewCommand::Beside(_) => "atlas-preview.beside",
            PreviewCommand::Shared => "atlas-preview.shared",
        }
    }

    fn attributes(&self) -> Attributes {
        if let PreviewCommand::Line(line) = self {
            return line.attributes();
        }
        if self.message().is_none() {
            return Attributes::new().internal();
        }
        let attributes = Attributes::new().shortcuts(self.keys());
        let attributes = match self.icon() {
            Some(icon) => attributes.icon(icon),
            None => attributes,
        };
        match self {
            PreviewCommand::Key(does) => match does.standard() {
                Some(standard) => attributes.standard(standard.id()),
                None => attributes,
            },
            _ => attributes,
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            PreviewCommand::Key(does) => words(does),
            PreviewCommand::Line(line) => line.words.clone(),
            PreviewCommand::Close | PreviewCommand::Leave => t!("atlas-preview-close"),
            PreviewCommand::Go(true) => t!("atlas-preview-next"),
            PreviewCommand::Go(false) => t!("atlas-preview-before"),
            PreviewCommand::See(see) => match see {
                OnSight::Zoom(factor, None) if *factor > 1.0 => t!("atlas-preview-larger"),
                OnSight::Zoom(_, None) => t!("atlas-preview-smaller"),
                OnSight::Full => t!("atlas-preview-full"),
                OnSight::Whole => t!("atlas-preview-whole"),
                OnSight::Turn(true) => t!("atlas-preview-turn-right"),
                OnSight::Turn(false) => t!("atlas-preview-turn-left"),
                OnSight::Zoom(..) | OnSight::Move(_) | OnSight::Toggle(_) => return None,
            },
            PreviewCommand::CopyPicture => t!("atlas-preview-copy-picture"),
            PreviewCommand::Find(OnFind::Open) => t!("atlas-preview-find"),
            PreviewCommand::Find(OnFind::Typed(_)) => t!("atlas-preview-find-field"),
            PreviewCommand::Find(OnFind::Go(true)) => t!("atlas-preview-find-next"),
            PreviewCommand::Find(OnFind::Go(false)) => t!("atlas-preview-find-before"),
            PreviewCommand::Read => t!("atlas-read"),
            PreviewCommand::Peek(_)
            | PreviewCommand::Written(_)
            | PreviewCommand::Beside(_)
            | PreviewCommand::Papered(_)
            | PreviewCommand::Shared => return None,
        })
    }
}

impl SetsValue<Edit> for PreviewCommand {
    fn with_value(self, value: Edit) -> PreviewCommand {
        match self {
            PreviewCommand::Peek(OnPeek::Read(_)) => PreviewCommand::Peek(OnPeek::Read(value)),
            other => other,
        }
    }
}

impl SetsValue<String> for PreviewCommand {
    fn with_value(self, value: String) -> PreviewCommand {
        match self {
            PreviewCommand::Find(OnFind::Typed(_)) => PreviewCommand::Find(OnFind::Typed(value)),
            other => other,
        }
    }
}
