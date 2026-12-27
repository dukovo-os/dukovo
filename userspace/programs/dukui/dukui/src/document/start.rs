// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`StartPage`]: what an app with documents may open with in place of a new
//! one (section 21.4 of the design), the documents the person opened last
//! beside the buttons that make one and open one.

use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_tokens::Token;

use super::commands::message;
use super::recent::{RecentDocument, recent_documents};
use crate::access;
use crate::command::Attributes;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::format;
use crate::icon::of_file;
use crate::layout::{Align, Arrangement, Length, Space, arrange};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::{
    Commands, Component, Cx, DateTime, FileRef, FileRequest, FileToken, Subscriptions, Text,
    Truncate, button, context, every, list, subscriptions, text,
};

/// How wide the pane with the buttons is, in logical pixels.
const PANE: f64 = 170.0;

/// What is left free around the buttons, and between them.
const PANE_PADDING: f64 = 12.0;
const BUTTON_GAP: f64 = 7.0;

/// What is left free around the list, and under its heading.
const LIST_PADDING: f64 = 12.0;
const LIST_GAP: f64 = 6.0;

/// The side of a file's icon, and the gap between it and the words.
const ICON: f64 = 24.0;
const ICON_GAP: f64 = 9.0;

/// How often its times are told anew: "2 minutes ago".
const TIMES_EVERY: Duration = Duration::from_secs(60);

/// A page with the documents the person opened last, which
/// [`App::start_page`](crate::App::start_page) opens the app with:
///
/// ```ignore
/// App::new("org.example.letters")
///     .documents(|letter: Doc<Letter>| Editor::new(letter))
///     .start_page(|| Window::new(StartPage::new()).size(640.0, 380.0))
///     .launch()
/// ```
///
/// The document the person makes or opens there has a window of its own, and
/// the page closes.
pub struct StartPage {
    /// What its times are told from.
    now: Option<DateTime>,
}

impl StartPage {
    /// The page, with nothing on it yet.
    #[must_use]
    #[expect(clippy::new_without_default, reason = "a component is made by what opens its window")]
    pub fn new() -> StartPage {
        StartPage { now: None }
    }

    #[expect(clippy::unused_self, reason = "a list asks its component for its items")]
    fn files(&self) -> Vec<RecentDocument> {
        recent_documents()
    }

    fn row(&self, file: &RecentDocument) -> Element<StartCommand> {
        let folder = file.folder();
        let says = match self.now {
            Some(now) => message("last-used-where")
                .arg("folder", folder)
                .arg("when", format::relative(file.opened(), now)),
            None => folder,
        };
        let says = text(says).caption().truncate(Truncate::End);
        let words = vec![
            text(Text::data(&format::file_name(&file.name())))
                .truncate(Truncate::Middle)
                .into_element(),
            says.into_element(),
        ];
        let row = vec![
            of_file(FileRef::at(file.name()).kind())
                .width(Length::Fixed(ICON))
                .height(Length::Fixed(ICON)),
            arrange(Arrangement::Col, words).spacing(Space::Tight).width(Length::Fill),
        ];
        arrange(Arrangement::Row, row).spacing(ICON_GAP).align(Align::Center)
    }
}

/// What the person does on the page.
#[derive(Clone, Debug, PartialEq)]
pub enum StartCommand {
    /// Makes a new document.
    New,
    /// Asks the person for files to open.
    Open,
    #[doc(hidden)]
    Chosen(Option<Vec<FileRef>>),
    #[doc(hidden)]
    Again(FileToken),
    #[doc(hidden)]
    Looked,
}

impl Commands for StartCommand {
    fn id(&self) -> &'static str {
        match self {
            StartCommand::New => "dukui-start.new",
            StartCommand::Open => "dukui-start.open",
            StartCommand::Chosen(_) => "dukui-start.chosen",
            StartCommand::Again(_) => "dukui-start.again",
            StartCommand::Looked => "dukui-start.looked",
        }
    }

    fn attributes(&self) -> Attributes {
        // The person alone hands files over.
        let attributes = Attributes::new().not_scriptable();
        match self {
            StartCommand::New => attributes.standard("file.new"),
            StartCommand::Open => attributes.standard("file.open"),
            StartCommand::Again(_) => attributes,
            StartCommand::Chosen(_) | StartCommand::Looked => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(message(match self {
            StartCommand::New => "start-new",
            StartCommand::Open => "open",
            StartCommand::Again(_) => "recent",
            StartCommand::Chosen(_) | StartCommand::Looked => return None,
        }))
    }
}

impl Component for StartPage {
    type Command = StartCommand;

    fn view(&self) -> Element<StartCommand> {
        let buttons = vec![
            button(StartCommand::New).primary().into_element().width(Length::Fill),
            button(StartCommand::Open).into_element().width(Length::Fill),
        ];
        let files = list(StartPage::files, StartPage::row)
            .key_by(RecentDocument::file)
            .single()
            .row_name(|_, file| Text::data(&format::file_name(&file.name())))
            .on_activate(StartCommand::Again)
            .empty(text(message("no-recent")).muted());
        let used = vec![
            text(message("last-used")).group_header().into_element(),
            files.into_element().width(Length::Fill).height(Length::Fill),
        ];
        let children = vec![
            arrange(Arrangement::Col, buttons).spacing(BUTTON_GAP).padding(PANE_PADDING),
            arrange(Arrangement::Col, used).spacing(LIST_GAP).padding(LIST_PADDING),
        ];
        Element::new(Kind::Widget(Rc::new(PageKind)), children, false)
    }

    fn start(&self, cx: &mut Cx<Self>) {
        cx.run_next(StartCommand::Looked);
    }

    fn subscriptions(&self) -> Subscriptions<StartCommand> {
        subscriptions![every(TIMES_EVERY, |_| StartCommand::Looked)]
    }

    fn run(&mut self, command: StartCommand, cx: &mut Cx<Self>) {
        match command {
            StartCommand::Looked => self.now = Some(cx.now()),
            StartCommand::New => {
                cx.new_document();
                cx.close_window();
            }
            StartCommand::Open => {
                let kinds = context::desk().map_or_else(Vec::new, |desk| desk.reads());
                cx.choose_file(FileRequest::open().multiple().kinds(kinds), StartCommand::Chosen);
            }
            StartCommand::Chosen(files) => {
                let files = files.unwrap_or_default();
                if files.is_empty() {
                    return;
                }
                for file in files {
                    cx.open_document(file);
                }
                cx.close_window();
            }
            StartCommand::Again(file) => {
                cx.open_document(file);
                cx.close_window();
            }
        }
    }
}

/// The places of the page's parts among its children.
const THE_BUTTONS: usize = 0;
const THE_LIST: usize = 1;

/// The buttons in a pane at the start of the window, and the list beside it.
#[derive(Clone, Copy)]
struct PageKind;

impl ElementKind for PageKind {
    fn name(&self) -> &'static str {
        "start_page"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Page)
    }
}

struct Page;

impl AnyWidget for Page {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(room.max);
        let pane = PANE.min(size.width);
        let buttons = Size::new(pane, size.height);
        cx.measure(THE_BUTTONS, Constraints::tight(buttons));
        cx.place(THE_BUTTONS, Point::new(0.0, 0.0), buttons);
        let list = Size::new(size.width - pane, size.height);
        cx.measure(THE_LIST, Constraints::tight(list));
        cx.place(THE_LIST, Point::new(pane, 0.0), list);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if let Some(pane) = cx.child_place(THE_BUTTONS) {
            painter.fill(&pane, cx.color(Token::Pane));
            // The edge toward the list, whichever side that is on.
            let bounds = cx.bounds();
            let at_left = pane.left() - bounds.left() < 1.0;
            let edge = if at_left { pane.right() - 1.0 } else { pane.left() };
            let line = Rect::new(Point::new(edge, pane.top()), Size::new(1.0, pane.height()));
            painter.fill(&line, cx.color(Token::AreaBorder));
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
