// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that opens from the name in a document's title bar: the name and
//! the folder, which rename and move the file when they are changed, how the
//! document is saved, its earlier versions and a copy of it.
//!
//! The window holds it as a part while it is open, and does what the person
//! chose. The title is the window server's to draw, which tells of a press on
//! it (`dukovo_title_bar_v1`).

use std::path::Path;
use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Size};

use super::contract::Document;
use super::desk::Desk;
use super::doc::Doc;
use super::place;
use crate::access;
use crate::command::{Attributes, CommandState, Commands, SetsValue};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::format;
use crate::layout::{Align, Arrangement, Length, arrange, spacer};
use crate::popover::Popover;
use crate::recording::kept::own_commands;
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, Key, KeyPhase, LayoutCx,
    Named, PaintCx, UpdateCx,
};
use crate::{
    Component, Cx, DateTime, FileKind, FileRef, Text, button, choice, icon, text, text_field,
};

/// How wide the sheet is with its edge, in logical pixels.
const WIDTH: f64 = 372.0;

/// The room beside its parts, and over and under them all.
const SIDE: f64 = 15.0;
const END: f64 = 13.0;

/// The labels before the name and the folder: how wide they are, and the
/// gaps after and between them.
const LABEL: f64 = 64.0;
const LABEL_GAP: f64 = 10.0;
const FIELD_GAP: f64 = 8.0;

/// The gap over and under the line that says how the document is saved.
const SAVED_GAP: f64 = 11.0;

/// What is under the line: the room beside it and over it, and in each row
/// how high it is and the gap between its parts.
const ROWS_SIDE: f64 = 6.0;
const ROWS_ABOVE: f64 = 5.0;
const ROW_HEIGHT: f64 = 29.0;
const ROW_GAP: f64 = 9.0;

/// The icons' side.
const ICON: f64 = 16.0;

/// How far left of the title the sheet begins.
const BEFORE_TITLE: f64 = 12.0;

/// What the person does in the sheet. All but the first two are the window's
/// to do.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TitleCmd {
    /// The name was changed so far.
    Name(String),
    /// How many versions there are, and how many of them are of today.
    Counted(usize, usize),
    Rename,
    /// The name stays as it was.
    Cancel,
    /// The document goes into another folder, which the person is asked for.
    Elsewhere(bool),
    Versions,
    CopyAsNew,
}

impl Commands for TitleCmd {
    own_commands! {
        "dukui-title.name" => Name(name),
        "dukui-title.counted" => Counted(all, today),
        "dukui-title.rename" => Rename,
        "dukui-title.cancel" => Cancel,
        "dukui-title.elsewhere" => Elsewhere(elsewhere),
        "dukui-title.versions" => Versions,
        "dukui-title.copy-as-new" => CopyAsNew,
    }

    fn attributes(&self) -> Attributes {
        match self {
            TitleCmd::Counted(..) => Attributes::new().internal(),
            _ => Attributes::new().not_scriptable(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(message(match self {
            TitleCmd::Counted(..) => return None,
            TitleCmd::Name(_) => "name",
            TitleCmd::Rename => "rename",
            TitleCmd::Cancel => "cancel",
            TitleCmd::Elsewhere(_) => "in",
            TitleCmd::Versions => "versions",
            TitleCmd::CopyAsNew => "copy-as-new",
        }))
    }
}

impl SetsValue<String> for TitleCmd {
    fn with_value(self, value: String) -> TitleCmd {
        TitleCmd::Name(value)
    }
}

impl SetsValue<bool> for TitleCmd {
    fn with_value(self, value: bool) -> TitleCmd {
        TitleCmd::Elsewhere(value)
    }
}

fn message(name: &str) -> Text {
    Text::message(format!("dukui-title-{name}"))
}

pub(super) struct TitleSheet<T: Document, C: Component> {
    desk: Rc<Desk<T, C>>,
    doc: Doc<T>,
    file: FileRef,
    /// Where the title starts across the window.
    start: f64,
    /// The name as the person has it.
    name: String,
    /// When the sheet opened.
    now: DateTime,
    /// How many versions there are and how many of them are of today, once
    /// they are counted.
    versions: Option<(usize, usize)>,
}

impl<T: Document, C: Component> TitleSheet<T, C> {
    /// The sheet of `doc`, which is in `file`, below the title that starts at
    /// `start`.
    pub(super) fn new(
        desk: Rc<Desk<T, C>>,
        doc: Doc<T>,
        file: FileRef,
        start: f64,
        now: DateTime,
    ) -> TitleSheet<T, C> {
        let name = file.name();
        TitleSheet { desk, doc, file, start, name, now, versions: None }
    }

    /// The name the file is to have, if the person gave it another. One
    /// without the ending that says what the file is keeps that.
    pub(super) fn renamed(&self) -> Option<String> {
        let (now, name) = (self.file.name(), self.name.trim());
        let (stem, ending) = file_work::names::stem_and_ending(&now);
        if name.is_empty() || name == now || name == stem {
            return None;
        }
        // What follows a dot is part of the name, as in "Plan v1.2", unless
        // the app knows files of that kind.
        let of_name = FileKind::of_name(name.as_ref());
        let is_ending = T::reads().iter().chain(&T::writes()).any(|kind| kind.takes(name, of_name));
        Some(if is_ending { name.to_owned() } else { format!("{name}{ending}") })
    }

    /// `popover`, which shows the sheet, below the title.
    pub(super) fn below(&self, mut popover: Popover) -> Popover {
        let start = Point::new((self.start - BEFORE_TITLE).max(0.0), 0.0);
        popover.at = Some(Rect::new(start, Size::new(1.0, 1.0)));
        popover.arrow = false;
        popover
    }

    fn field(label: &str, control: Element<TitleCmd>) -> Element<TitleCmd> {
        let label = text(message(label)).muted().into_element();
        let row = vec![label.width(Length::Fixed(LABEL)), control.width(Length::Fill)];
        arrange(Arrangement::Row, row).spacing(LABEL_GAP).align(Align::Center)
    }

    /// How the document stands to its file.
    fn saved(&self) -> Element<TitleCmd> {
        let open = self.doc.0.get();
        let Some(saves) = open.saves() else { return Element::empty() };
        let saving = &saves.saving;
        let how = message(if saving.rules().in_place { "by-itself" } else { "by-hand" });
        let (good, stands) = match (saving.hold(), saving.is_edited(), saves.written) {
            (Some(_), true, _) => (false, message("held")),
            (_, true, _) => (false, message("not-yet").arg("how", how)),
            (_, false, Some(when)) => {
                // A drive that another computer wrote can have times to come.
                let when = format::relative(when.min(self.now), self.now);
                (true, message("saved").arg("when", when).arg("how", how))
            }
            (_, false, None) => (true, message("is-saved").arg("how", how)),
        };
        let mark = if good { "dialog-success" } else { "dialog-information" };
        let row = vec![
            icon::decorative(mark).width(Length::Fixed(ICON)).height(Length::Fixed(ICON)),
            text(stands).muted().into_element(),
        ];
        arrange(Arrangement::Row, row).spacing(5.0).align(Align::Center)
    }

    /// The row that sends `command`, with `beside` at its end.
    fn row(command: TitleCmd, mark: &str, beside: Option<Text>) -> Element<TitleCmd> {
        let words = Commands::message(&command).unwrap_or_else(|| Text::verbatim(""));
        let mut row = vec![
            icon::decorative(mark).width(Length::Fixed(ICON)).height(Length::Fixed(ICON)),
            text(words).into_element(),
            spacer(),
        ];
        row.extend(beside.map(|beside| text(beside).caption().into_element()));
        let row = arrange(Arrangement::Row, row).spacing(ROW_GAP).align(Align::Center);
        let row = row.width(Length::Fill).height(Length::Fixed(ROW_HEIGHT));
        button(command).flat().content(row).into_element().width(Length::Fill)
    }
}

impl<T: Document, C: Component> Component for TitleSheet<T, C> {
    type Command = TitleCmd;

    fn view(&self) -> Element<TitleCmd> {
        let (stem, _) = file_work::names::stem_and_ending(&self.name);
        let name = text_field(&self.name, TitleCmd::Name)
            .selected_to(stem.len())
            .on_submit(TitleCmd::Rename)
            .on_cancel(TitleCmd::Cancel)
            .into_element()
            .initial_focus();
        let here = self.file.place();
        let here = place::words(here.parent().unwrap_or(Path::new("/")));
        let folder = choice(false, TitleCmd::Elsewhere)
            .of([false, true])
            .label(move |elsewhere| if *elsewhere { message("another") } else { here.clone() })
            .combo();
        let fields = vec![
            TitleSheet::<T, C>::field("name", name),
            TitleSheet::<T, C>::field("in", folder.into_element()),
        ];
        let fields = arrange(Arrangement::Col, fields).spacing(FIELD_GAP);
        let above = arrange(Arrangement::Col, vec![fields, self.saved()]).spacing(SAVED_GAP);
        let today = self.versions.map(|(_, today)| today).filter(|today| *today > 0);
        let today = today.map(|today| message("today").arg("count", today));
        let rows = vec![
            TitleSheet::<T, C>::row(TitleCmd::Versions, "folder-snapshots", today),
            TitleSheet::<T, C>::row(TitleCmd::CopyAsNew, "edit-copy", None),
        ];
        let children = vec![above, arrange(Arrangement::Col, rows)];
        Element::new(Kind::Widget(Rc::new(SheetKind)), children, false)
            .accessible_name(message("sheet"))
    }

    fn start(&self, cx: &mut Cx<Self>) {
        let (keeper, file, today) = (self.desk.keeper(), self.file.clone(), self.now.date());
        let count = move || {
            let versions = keeper.map_or_else(Vec::new, |keeper| keeper.versions(&file).0);
            let of_today = versions.iter().filter(|version| version.moment.date() == today);
            (versions.len(), of_today.count())
        };
        cx.spawn_blocking(count, |(all, today)| TitleCmd::Counted(all, today)).replacing("count");
    }

    fn command_state(&self, command: &TitleCmd) -> CommandState {
        match (command, self.versions) {
            (TitleCmd::Versions, Some((0, _))) => {
                CommandState::unavailable(Text::message("dukui-versions-none-yet"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: TitleCmd, _cx: &mut Cx<Self>) {
        match command {
            TitleCmd::Name(name) => self.name = name,
            TitleCmd::Counted(all, today) => self.versions = Some((all, today)),
            TitleCmd::Rename
            | TitleCmd::Cancel
            | TitleCmd::Elsewhere(_)
            | TitleCmd::Versions
            | TitleCmd::CopyAsNew => {}
        }
    }
}

/// The places of the sheet's parts among its children.
const ABOVE: usize = 0;
const ROWS: usize = 1;

/// The fields and what is said of the file, over a line and the rows below
/// it.
#[derive(Clone, Copy)]
struct SheetKind;

impl ElementKind for SheetKind {
    fn name(&self) -> &'static str {
        "title_sheet"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Sheet { line: 0.0 })
    }
}

struct Sheet {
    /// How far down the line is.
    line: f64,
}

impl AnyWidget for Sheet {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = WIDTH.min(room.max.width);
        let mut part = |index: usize, side: f64, top: f64| {
            let wide = (width - 2.0 * side).max(0.0);
            let least = Size::new(wide, 0.0);
            let most = Size::new(wide, (room.max.height - top).max(0.0));
            let size = cx.measure(index, Constraints { min: least, max: most });
            cx.place(index, Point::new(side, top), size);
            top + size.height
        };
        self.line = part(ABOVE, SIDE, END) + SAVED_GAP - 2.0;
        let rows = part(ROWS, ROWS_SIDE, self.line + 1.0 + ROWS_ABOVE);
        room.fit(Size::new(width, rows + END))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        // Between the sheet's own edges.
        let from = Point::new(bounds.left() + 1.0, bounds.top() + self.line);
        let line = Rect::new(from, Size::new(bounds.width() - 2.0, 1.0));
        painter.fill(&line, cx.color(Token::AreaBorder));
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        if key.phase() != KeyPhase::Down || *key.key() != Key::Named(Named::Escape) {
            return Handled::No;
        }
        // Wherever the keyboard is in the sheet: the window takes a sheet
        // that is closed in another way for a name that is meant.
        cx.send(Act::own(TitleCmd::Cancel));
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
