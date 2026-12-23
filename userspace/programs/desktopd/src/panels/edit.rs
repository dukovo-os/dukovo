// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Edit this menu": the lines of a menu, each with a box that says whether
//! it shows, over "Put back" and "Done". A change shows at once and is kept
//! in `menus.hidden` of desktop.json(5). Enter, Escape and a press beside
//! the panel end it.

use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands};

use super::lay::{self, Over};
use super::{EDGE, over, points};
use crate::desk::{Desk, DeskCommand};
use crate::look::{Ground, Stroke, ground, strokes};
use crate::menus::{EditLine, MenuName};
use crate::super_menu::MARGIN;

/// How wide the panel is, how high a line of it, and its foot.
const WIDE: f64 = 300.0;
const ROW: f64 = 27.0;
const FOOT: f64 = 44.0;
/// The rule over the foot, with the room that keeps the lines from scrolling
/// where the screen is high enough for them.
const RULE: f64 = 4.0;

/// The room around the lines.
const AROUND: f64 = 8.0;

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
enum EditCommand {
    /// The line with this number shows, or does not.
    Show(usize, bool),
    /// Every line shows again.
    PutBack,
    /// The person is finished.
    Done,
}

impl Commands for EditCommand {
    fn id(&self) -> &'static str {
        match self {
            EditCommand::Show(..) => "edit-menu.show",
            EditCommand::PutBack => "edit-menu.put-back",
            EditCommand::Done => "edit-menu.done",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            // The line's words are the box's name, which the view gives it.
            EditCommand::Show(..) => Some(Text::verbatim("")),
            EditCommand::PutBack => Some(t!("put-back")),
            EditCommand::Done => Some(t!("done")),
        }
    }
}

impl SetsValue<bool> for EditCommand {
    fn with_value(self, value: bool) -> EditCommand {
        match self {
            EditCommand::Show(at, _) => EditCommand::Show(at, value),
            other => other,
        }
    }
}

/// The panel while it is open.
struct Edit {
    desk: Shared<Desk>,
    screen: ScreenId,
    menu: MenuName,
    lines: Vec<EditLine>,
}

/// Over the Super button's end of the taskbar, as high as its lines, or as
/// the screen has room for.
fn place(desk: &Desk, screen: ScreenId, lines: usize) -> PanelPlace {
    let high = 2.0 * EDGE + 2.0 * AROUND + ROW * lines as f64 + RULE + FOOT;
    let room = desk.screen(screen).map_or(u32::MAX, |found| {
        found.size.height.saturating_sub(lay::covered(desk, screen) + 2 * MARGIN)
    });
    let size = (points(WIDE), points(high).min(room));
    lay::place(desk, screen, Over::Orb, size, MARGIN)
}

/// Opens the panel that edits `menu`, whose lines are `lines`, on `screen`.
pub(super) fn open<T: Component>(
    menu: MenuName,
    lines: Vec<EditLine>,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let place = place(&desk.get(), screen, lines.len());
    let panel = Panel { dismiss: true, ..over(screen, "edit-menu", place) };
    let edit = Edit { desk: desk.clone(), screen, menu, lines };
    cx.open_window(Window::new(edit).panel(panel).unique(menu.word()));
}

impl Edit {
    /// Whether the line `word` shows.
    fn shows(&self, word: &str) -> bool {
        let desk = self.desk.get();
        let hidden = desk.settings().hidden_lines.get(self.menu.word());
        hidden.is_none_or(|hidden| !hidden.iter().any(|its| its == word))
    }

    fn row(&self, at: usize, line: &EditLine) -> Element<EditCommand> {
        let shown = self.shows(&line.word);
        let tick = toggle(shown, move |on| EditCommand::Show(at, on))
            .into_element()
            .accessible_name(line.words.clone())
            .description(if shown { t!("line-shown") } else { t!("line-hidden") });
        let words = text(line.words.clone()).single_line().width(Length::Fill);
        let words = if shown { words } else { words.opacity(0.65) };
        row![tick, words]
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fixed(ROW))
            .key(at)
    }
}

impl Component for Edit {
    type Command = EditCommand;

    fn view(&self) -> Element<EditCommand> {
        let lines = self.lines.iter().enumerate().map(|(at, line)| self.row(at, line));
        let lines = dukui::col(lines).spacing(0.0).padding(AROUND).width(Length::Fill);
        let foot = row![
            button(EditCommand::PutBack).into_element(),
            spacer().width(Length::Fill),
            button(EditCommand::Done).primary().initial_focus(),
        ]
        .align(Align::Center)
        .padding(AROUND)
        .width(Length::Fill)
        .height(Length::Fixed(FOOT));
        let sheet = col![
            scroll(lines).into_element().width(Length::Fill).height(Length::Fill),
            ground(Ground::Rule, spacer()).width(Length::Fill).height(Length::Fixed(1.0)),
            foot,
        ];
        let sheet =
            ground(Ground::Sheet, sheet.spacing(0.0)).width(Length::Fill).height(Length::Fill);
        let inside = col![sheet].padding(EDGE).width(Length::Fill).height(Length::Fill);
        let frame = ground(Ground::Frame, inside).width(Length::Fill).height(Length::Fill);
        let keys = [KeyCode::Enter, KeyCode::Escape]
            .map(|code| (Stroke { code, control: false, shift: false }, EditCommand::Done));
        strokes(keys.into(), frame).width(Length::Fill).height(Length::Fill).panel_place(place(
            &self.desk.get(),
            self.screen,
            self.lines.len(),
        ))
    }

    fn run(&mut self, command: EditCommand, cx: &mut Cx<Edit>) {
        match command {
            EditCommand::Show(at, shown) => {
                let Some(line) = self.lines.get(at) else { return };
                let hide =
                    DeskCommand::Hide { menu: self.menu, line: line.word.clone(), hidden: !shown };
                cx.send(&self.desk, hide);
            }
            EditCommand::PutBack => {
                cx.send(&self.desk, DeskCommand::PutBack(self.menu));
            }
            EditCommand::Done => cx.close_window(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<EditCommand> {
        subscriptions![]
    }
}
