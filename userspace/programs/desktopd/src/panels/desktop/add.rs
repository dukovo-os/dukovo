// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialog that puts an app on the desktop: a field that narrows the
//! list of the apps, which the arrows go through, and Enter or two presses
//! add the chosen one.

use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::widget::KeyCode;
use dukui::{Attributes, CommandState, Commands};
use std::time::Instant;

use crate::desk::{Desk, DeskCommand, DesktopCommand};
use crate::desktop_icons::edit::Change;
use crate::icons::Side;
use crate::look::{Stroke, strokes};
use crate::overview::DOUBLE_PRESS;
use crate::panels::app_icon;
use crate::panels::dialog::{self, Dialog, dialog};
use crate::panels::views::parts::{Acts, Face, Spot, list as listed, spot};

/// How high the list is, which scrolls.
const LIST: f64 = 280.0;

/// How large an app's icon is in it.
const ICON: f64 = 26.0;

/// What reaches the dialog.
#[derive(Clone, Debug, PartialEq)]
enum AddCommand {
    /// The field holds this.
    Typed(String),
    /// Choose the app this many places on.
    Step(i32),
    /// The app at this place of the list was pressed.
    Press(u64),
    /// Add the chosen one.
    Go,
    /// Do nothing.
    Cancel,
    /// The desktop's state changed.
    Look,
}

impl Commands for AddCommand {
    fn id(&self) -> &'static str {
        match self {
            AddCommand::Typed(_) => "add.typed",
            AddCommand::Step(_) => "add.step",
            AddCommand::Press(_) => "add.press",
            AddCommand::Go => "add.go",
            AddCommand::Cancel => "add.cancel",
            AddCommand::Look => "add.look",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            AddCommand::Go => Some(t!("add")),
            AddCommand::Cancel => Some(t!("cancel")),
            _ => None,
        }
    }
}

impl SetsValue<String> for AddCommand {
    fn with_value(self, typed: String) -> AddCommand {
        AddCommand::Typed(typed)
    }
}

/// The dialog while it is open.
struct Add {
    desk: Shared<Desk>,
    typed: String,
    /// The ID of the chosen app; none while it is the first of the list. A
    /// place would name another app once one is installed or removed.
    chosen: Option<String>,
    /// The last press on an app, for a second one to add it.
    last: Option<(String, Instant)>,
}

/// Opens the dialog on `screen`.
pub(super) fn open<T: Component>(screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let add = Add { desk: desk.clone(), typed: String::new(), chosen: None, last: None };
    let panel = dialog::panel(&desk.get(), screen, "add", false);
    cx.open_window(Window::new(add).panel(panel).unique("add"));
}

/// Whether the app `id` is on the desktop.
fn there(desk: &Desk, id: &str) -> bool {
    desk.icon_settings().items.iter().any(|item| item.launcher == id)
}

/// What the reader says of the line of the app `id`.
fn said(desk: &Desk, id: &str, name: &str) -> Text {
    if there(desk, id) {
        t!("app-on-the-desktop", app = Text::data(name))
    } else {
        Text::data(name)
    }
}

impl Add {
    /// The place of the chosen app in `found`, if it is still there.
    fn place(&self, found: &[(String, String)]) -> Option<usize> {
        match &self.chosen {
            Some(chosen) => found.iter().position(|(id, _)| id == chosen),
            None => (!found.is_empty()).then_some(0),
        }
    }

    /// The ID of the chosen app, if the list has one.
    fn pick(&self) -> Option<String> {
        let found = self.desk.get().apps_named(&self.typed);
        let at = self.place(&found)?;
        found.into_iter().nth(at).map(|(id, _)| id)
    }

    fn go(&self, cx: &mut Cx<Add>) {
        let Some(launcher) = self.pick().filter(|id| !there(&self.desk.get(), id)) else {
            return;
        };
        let change = Change::Add { launcher, at: None, before: None };
        cx.send(&self.desk, DeskCommand::Desktop(DesktopCommand::Change(change)));
        cx.close_window();
    }

    /// The line of the app `id`, which is number `at` of `of`.
    fn line(
        desk: &Desk,
        (at, of, chosen): (usize, usize, bool),
        id: &str,
        name: &str,
    ) -> Element<AddCommand> {
        let marked = there(desk, id).then(|| text(t!("on-the-desktop")).caption().into_element());
        let words = text(Text::data(name)).into_element().width(Length::Fill);
        let content = dukui::row(
            [app_icon(desk, Some(id), Side::Bar, ICON), words].into_iter().chain(marked),
        )
        .spacing(8.0)
        .padding(4.0)
        .align(Align::Center)
        .width(Length::Fill);
        let line = Spot {
            window: at as u64,
            face: Face::Line,
            name: said(desk, id, name),
            chosen,
            position: Some((at + 1, of)),
            acts: Acts { hover: None, press: AddCommand::Press, middle: None, menu: None },
        };
        spot(line, content).width(Length::Fill).id(at).key(id.to_owned())
    }

    /// After another app is chosen: it scrolls into sight and the reader
    /// says it, as the focus stays in the field.
    fn moved(&self, cx: &mut Cx<Add>) {
        let desk = self.desk.get();
        let found = desk.apps_named(&self.typed);
        let Some((at, (id, name))) = self.place(&found).and_then(|at| Some((at, found.get(at)?)))
        else {
            cx.announce(t!("nothing-found"));
            return;
        };
        cx.announce(said(&desk, id, name));
        cx.scroll_into_sight(at);
    }
}

impl Component for Add {
    type Command = AddCommand;

    fn view(&self) -> Element<AddCommand> {
        let desk = self.desk.get();
        let found = desk.apps_named(&self.typed);
        let of = found.len();
        let chosen = self.place(&found);
        let lines = found.iter().enumerate();
        let lines =
            lines.map(|(at, (id, name))| Add::line(&desk, (at, of, chosen == Some(at)), id, name));
        let list = dukui::col(lines).spacing(1.0).width(Length::Fill);
        let list = listed(t!("all-apps"), list.into_element());
        let field = text_field(&self.typed, AddCommand::Typed)
            .placeholder(t!("type-to-find-an-app"))
            .on_submit(AddCommand::Go)
            .on_cancel(AddCommand::Cancel)
            .width(Length::Fill)
            .into_element()
            .accessible_name(t!("type-to-find-an-app"))
            .initial_focus();
        let list = scroll(list).into_element().width(Length::Fill).height(Length::Fixed(LIST));
        let asks = Dialog {
            title: t!("add-to-desktop"),
            picture: dialog::picture("list-add"),
            heading: t!("choose-an-app"),
            says: vec![field, list],
            buttons: vec![
                button(AddCommand::Cancel).into_element(),
                button(AddCommand::Go).primary().into_element(),
            ],
            close: AddCommand::Cancel,
        };
        let plain = |code| Stroke { code, control: false, shift: false };
        let keys = vec![
            (plain(KeyCode::ArrowUp), AddCommand::Step(-1)),
            (plain(KeyCode::ArrowDown), AddCommand::Step(1)),
            (plain(KeyCode::Escape), AddCommand::Cancel),
        ];
        strokes(keys, dialog(&desk, asks))
    }

    fn run(&mut self, command: AddCommand, cx: &mut Cx<Add>) {
        match command {
            AddCommand::Typed(typed) => {
                (self.typed, self.chosen) = (typed, None);
                self.moved(cx);
            }
            AddCommand::Step(by) => {
                let found = self.desk.get().apps_named(&self.typed);
                let at = self.place(&found).unwrap_or(0).saturating_add_signed(by as isize);
                let at = at.min(found.len().saturating_sub(1));
                self.chosen = found.into_iter().nth(at).map(|(id, _)| id);
                self.moved(cx);
            }
            AddCommand::Press(at) => {
                let at = usize::try_from(at).unwrap_or(usize::MAX);
                let found = self.desk.get().apps_named(&self.typed);
                let Some((id, _)) = found.into_iter().nth(at) else { return };
                let now = self.desk.get().steady().now();
                let twice = self.last.take().is_some_and(|(last, then)| {
                    last == id && now.saturating_duration_since(then) <= DOUBLE_PRESS
                });
                self.chosen = Some(id.clone());
                if twice {
                    self.go(cx);
                } else {
                    self.last = Some((id, now));
                }
            }
            AddCommand::Go => self.go(cx),
            AddCommand::Cancel => cx.close_window(),
            AddCommand::Look => {}
        }
    }

    fn command_state(&self, command: &AddCommand) -> CommandState {
        let added = |id: &String| there(&self.desk.get(), id);
        match command {
            AddCommand::Go if self.pick().is_none_or(|id| added(&id)) => {
                CommandState::unavailable(t!("on-the-desktop"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<AddCommand> {
        subscriptions![changes(&self.desk, AddCommand::Look)]
    }
}
