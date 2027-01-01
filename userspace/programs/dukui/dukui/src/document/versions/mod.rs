// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The view of earlier versions of a document, which a window shows in place
//! of the app's own (File > Revert to): the document as it is now beside a
//! version of it, each as the app shows it but for its command bar, over a
//! time line of all there are.
//!
//! The window holds it as a part and does what the person chooses; nothing
//! changes before that. Where the parts stand is in `frame.rs`, and the time
//! line is in `line.rs`.

mod frame;
mod line;

use std::any::Any;
use std::rc::Rc;

use file_work::versions::Kept;

use super::commands::message as document_message;
use super::contract::{Document, DocumentError, Loaded};
use super::desk::Desk;
use super::disk;
use super::doc::Doc;
use super::keeper::{self, MadeBy, Version};
use super::open::Held;
use super::raw;
use crate::command::{Attributes, CommandState, Commands};
use crate::controls::command_bar_of;
use crate::controls::menu::item;
use crate::element::{Element, IntoElement};
use crate::format::{self, DateStyle};
use crate::layout::{Align, Arrangement, arrange};
use crate::part::Part;
use crate::recording::kept::own_commands;
use crate::{Carried, Component, Cx, DateTime, FileRef, Text, button, part, text};

/// The gap between the legend's words, and between the buttons.
const GAP: f64 = 16.0;

/// The gap between a heading's words.
const WORDS_GAP: f64 = 9.0;

/// What the person does in the view. The window does the last three.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum VersionsCmd {
    Listed(Carried<keeper::Versions>),
    /// The version at this place on the time line, from the oldest.
    Look(usize),
    /// The version was read: a document of the window's type, or why not.
    Came(Carried<Box<dyn Any + Send>>),
    Older,
    Newer,
    CopyAsNew,
    Restore,
    Done,
}

impl Commands for VersionsCmd {
    own_commands! {
        "dukui-versions.listed" => Listed(versions),
        "dukui-versions.look" => Look(at),
        "dukui-versions.came" => Came(came),
        "dukui-versions.older" => Older,
        "dukui-versions.newer" => Newer,
        "dukui-versions.copy-as-new" => CopyAsNew,
        "dukui-versions.restore" => Restore,
        "dukui-versions.done" => Done,
    }

    fn attributes(&self) -> Attributes {
        let attributes = Attributes::new().not_scriptable();
        match self {
            VersionsCmd::Listed(_) | VersionsCmd::Came(_) => attributes.internal(),
            VersionsCmd::Older => attributes.icon("go-previous").shortcuts(&["PageUp"]),
            VersionsCmd::Newer => attributes.icon("go-next").shortcuts(&["PageDown"]),
            VersionsCmd::Done => attributes.shortcuts(&["Escape"]),
            VersionsCmd::Look(_) | VersionsCmd::CopyAsNew | VersionsCmd::Restore => attributes,
        }
    }

    fn message(&self) -> Option<Text> {
        Some(message(match self {
            VersionsCmd::Listed(_) | VersionsCmd::Came(_) => return None,
            VersionsCmd::Look(_) => "look",
            VersionsCmd::Older => "older",
            VersionsCmd::Newer => "newer",
            VersionsCmd::CopyAsNew => "copy-as-new",
            VersionsCmd::Restore => "restore",
            VersionsCmd::Done => "done",
        }))
    }
}

/// A document as the app shows it, with what it holds.
struct Looked<T, C> {
    value: Held<T>,
    /// What of it could not be read.
    lossy: Option<Text>,
    part: Part<C>,
}

/// What shows of the version the person looks at.
enum Then<T, C> {
    /// It is read, or there is none.
    Nothing,
    Looked(Looked<T, C>),
    Unread(Text),
}

pub(super) struct Versions<T: Document, C: Component> {
    desk: Rc<Desk<T, C>>,
    file: FileRef,
    /// The document as the window has it, and when that is.
    now: (Looked<T, C>, DateTime),
    /// The versions from the oldest to the last, once they are listed.
    versions: Option<Vec<Version>>,
    /// Why no more are kept, if none are.
    none: Option<Text>,
    /// The place of the version the person looks at.
    at: usize,
    then: Then<T, C>,
}

fn message(name: &str) -> Text {
    Text::message(format!("dukui-versions-{name}"))
}

impl<T: Document, C: Component> Versions<T, C> {
    /// The versions of `file`, whose window has `now`.
    pub(super) fn new(desk: Rc<Desk<T, C>>, file: FileRef, now: T, at: DateTime) -> Versions<T, C> {
        let now = (Versions::looked(&desk, Loaded::new(now)), at);
        let (versions, none, then) = (None, None, Then::Nothing);
        Versions { desk, file, now, versions, none, at: 0, then }
    }

    /// `value` as the app shows it, apart from every window's document.
    fn looked(desk: &Rc<Desk<T, C>>, loaded: Loaded<T>) -> Looked<T, C> {
        let Loaded { document, lossy, .. } = loaded;
        let part = Part::new(desk.component(Doc::new(document.clone())));
        Looked { value: Held::new(document), lossy, part }
    }

    /// The document of the version the person looks at, once it is read.
    pub(super) fn chosen(&self) -> Option<Loaded<T>> {
        match &self.then {
            Then::Looked(Looked { value, lossy, .. }) => {
                let document = value.clone().into_value();
                Some(Loaded { lossy: lossy.clone(), ..Loaded::new(document) })
            }
            Then::Nothing | Then::Unread(_) => None,
        }
    }

    fn version(&self) -> Option<&Version> {
        self.versions.as_ref()?.get(self.at)
    }

    fn count(&self) -> usize {
        self.versions.as_ref().map_or(0, Vec::len)
    }

    /// Reads the version at `at`.
    fn look(&mut self, at: usize, cx: &mut Cx<Self>) {
        self.at = at;
        self.then = Then::Nothing;
        let Some((version, keeper)) = self.version().zip(self.desk.keeper()) else { return };
        let (id, file) = (version.id.clone(), self.file.clone());
        let read = move || -> Box<dyn Any + Send> {
            let opened = keeper.open(&file, &id).map_err(DocumentError::from);
            Box::new(opened.and_then(|opened| disk::read_version::<T>(&file, opened)))
        };
        cx.spawn_blocking(read, VersionsCmd::Came).replacing("version");
    }

    /// "Today, 2:15 PM", or with its day for one of another.
    fn moment(&self, when: DateTime) -> Text {
        let (today, day) = (self.now.1.date(), when.date());
        let day = match day.days_until(today) {
            0 => message("today"),
            1 => message("yesterday"),
            _ if day.year() == today.year() => format::month_day(day),
            _ => format::date(day, DateStyle::Medium),
        };
        document_message("moment").arg("day", day).arg("time", format::time(when.time()))
    }

    /// A document as it was, under what says when.
    fn half(name: Text, rest: Text, shown: Element<VersionsCmd>) -> [Element<VersionsCmd>; 2] {
        let words = vec![
            text(name).group_header().into_element(),
            text(rest).muted().truncate(crate::Truncate::End).into_element(),
        ];
        [arrange(Arrangement::Row, words).spacing(WORDS_GAP).align(Align::Baseline), shown]
    }

    /// The version the person looks at, or why there is none.
    fn then(&self) -> [Element<VersionsCmd>; 2] {
        let (name, rest) = match self.version() {
            Some(version) => (self.moment(version.moment), made_by(version)),
            None => (message("none-yet"), Text::verbatim("")),
        };
        let says =
            |words: Text| arrange(Arrangement::Col, vec![text(words).into_element()]).padding(GAP);
        let shown = match (&self.then, &self.versions) {
            (Then::Looked(looked), _) => {
                part(&looked.part, |this: &mut Versions<T, C>| match &mut this.then {
                    Then::Looked(looked) => Some(&mut looked.part),
                    _ => None,
                })
                .still()
            }
            (Then::Unread(why), _) => says(why.clone()),
            (Then::Nothing, Some(versions)) if versions.is_empty() => {
                says(self.none.clone().unwrap_or_else(|| message("none-yet-rest")))
            }
            (Then::Nothing, _) => Element::empty(),
        };
        Self::half(name, rest, shown)
    }

    /// What the marks of the time line mean.
    fn legend(&self) -> Element<VersionsCmd> {
        let key = |mark: line::Mark, words: &str| {
            let row = vec![line::sign(mark), text(message(words)).caption().into_element()];
            arrange(Arrangement::Row, row).spacing(4.0).align(Align::Center)
        };
        let mut row = vec![key(line::Mark::App, "by-app")];
        let mut versions = self.versions.iter().flatten();
        if versions.any(|version| matches!(version.by, MadeBy::Computer)) {
            row.push(key(line::Mark::Computer, "by-computer"));
        }
        if let Some(none) = &self.none {
            row.push(text(none.clone()).caption().into_element());
        }
        arrange(Arrangement::Wrap, row).spacing(GAP)
    }

    fn line(&self) -> Element<VersionsCmd> {
        let versions = self.versions.iter().flatten();
        let marks = versions.map(|version| line::Moment {
            when: version.moment,
            mark: match version.by {
                MadeBy::App(..) | MadeBy::Found => line::Mark::App,
                MadeBy::Computer => line::Mark::Computer,
            },
        });
        let said = self.version().map(|version| {
            message("said").arg("when", self.moment(version.moment)).arg("why", made_by(version))
        });
        line::time_line(marks.collect(), self.now.1, self.at, said)
    }
}

/// Who kept `version`, and when in the person's work.
fn made_by(version: &Version) -> Text {
    message(match &version.by {
        MadeBy::Computer => "kept-by-computer",
        MadeBy::Found => "kept-found",
        MadeBy::App(_, Kept::Opened) => "kept-opened",
        MadeBy::App(_, Kept::Saved) => "kept-saved",
        MadeBy::App(_, Kept::Resumed) => "kept-resumed",
        MadeBy::App(_, Kept::LeftOut) => "kept-left-out",
    })
}

impl<T: Document, C: Component> Component for Versions<T, C> {
    type Command = VersionsCmd;

    fn view(&self) -> Element<VersionsCmd> {
        let bar = command_bar_of(|bar| {
            bar.push(item(VersionsCmd::Older));
            bar.push(item(VersionsCmd::Newer));
        });
        let tells = text(message("tells")).muted();
        let now = part(&self.now.0.part, |this: &mut Versions<T, C>| Some(&mut this.now.0.part));
        let time = format::time(self.now.1.time());
        frame::frame(frame::Parts {
            bar: bar.inline().into_element(),
            tells: tells.single_line().into_element(),
            now: Self::half(message("now"), time, now.still()),
            then: self.then(),
            line: self.line(),
            legend: self.legend(),
            buttons: arrange(
                Arrangement::Wrap,
                vec![
                    button(VersionsCmd::CopyAsNew).into_element(),
                    button(VersionsCmd::Restore).into_element(),
                    button(VersionsCmd::Done).primary().into_element(),
                ],
            )
            .spacing(GAP),
        })
    }

    fn start(&self, cx: &mut Cx<Self>) {
        let (keeper, file) = (self.desk.keeper(), self.file.clone());
        let list = move || match keeper {
            Some(keeper) => keeper.versions(&file),
            None => (Vec::new(), Some(keeper::none())),
        };
        cx.spawn_blocking(list, VersionsCmd::Listed).replacing("list");
    }

    fn command_state(&self, command: &VersionsCmd) -> CommandState {
        let when = |ready: bool, why: &str| {
            if ready { CommandState::available() } else { CommandState::unavailable(message(why)) }
        };
        match command {
            VersionsCmd::Older => when(self.at > 0, "no-older"),
            VersionsCmd::Newer => when(self.at + 1 < self.count(), "no-newer"),
            VersionsCmd::CopyAsNew | VersionsCmd::Restore => {
                when(matches!(self.then, Then::Looked(_)), "nothing-chosen")
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: VersionsCmd, cx: &mut Cx<Self>) {
        match command {
            VersionsCmd::Listed(listed) => {
                let (mut versions, none) = listed.into_inner();
                versions.reverse();
                let last = versions.len().saturating_sub(1);
                (self.versions, self.none) = (Some(versions), none);
                self.look(last, cx);
            }
            VersionsCmd::Look(at) => {
                if at != self.at && at < self.count() {
                    self.look(at, cx);
                }
            }
            VersionsCmd::Older => self.look(self.at.saturating_sub(1), cx),
            VersionsCmd::Newer => self.look(self.at + 1, cx),
            VersionsCmd::Came(came) => {
                let came = came.into_inner().downcast::<raw::Version<T>>();
                let Ok(came) = came else {
                    return;
                };
                self.then = match *came {
                    Ok((loaded, _)) => Then::Looked(Versions::looked(&self.desk, loaded)),
                    Err(error) => Then::Unread(error.reason()),
                };
            }
            VersionsCmd::CopyAsNew | VersionsCmd::Restore | VersionsCmd::Done => {}
        }
    }
}
