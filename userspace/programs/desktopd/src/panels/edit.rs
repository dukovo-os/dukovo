// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Edit this menu": the lines of a menu, each with a box that says whether
//! it shows, over "Put back" and "Done". A change shows at once and is kept
//! in `menus.hidden` of desktop.json(5). "Done", which has the keyboard at
//! the start, Escape and a press beside the panel end it. It opens where the
//! menu was opened.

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
    /// The line with this number and these words shows, or does not.
    Show(usize, Text, bool),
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
            // The line's words are the box's label, on which a press ticks
            // it too.
            EditCommand::Show(_, words, _) => Some(words.clone()),
            EditCommand::PutBack => Some(t!("put-back")),
            EditCommand::Done => Some(t!("done")),
        }
    }
}

impl SetsValue<bool> for EditCommand {
    fn with_value(self, value: bool) -> EditCommand {
        match self {
            EditCommand::Show(at, words, _) => EditCommand::Show(at, words, value),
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
    /// How far along the taskbar the menu was opened, if it was one of the
    /// taskbar's.
    middle: Option<f64>,
}

/// Over `middle` of the taskbar, or over the Super button's end of it, as
/// high as its lines, or as the screen has room for.
fn place(desk: &Desk, screen: ScreenId, lines: usize, middle: Option<f64>) -> PanelPlace {
    let high = 2.0 * EDGE + 2.0 * AROUND + ROW * lines as f64 + RULE + FOOT;
    let room = desk.screen(screen).map_or(u32::MAX, |found| {
        found.size.height.saturating_sub(lay::covered(desk, screen) + 2 * MARGIN)
    });
    let size = (points(WIDE), points(high).min(room));
    let edge = desk.settings().taskbar.edge;
    let aside = middle.zip(desk.screen(screen)).map_or(MARGIN, |(middle, found)| {
        let (long, deep) =
            if edge.is_side() { (found.size.height, size.1) } else { (found.size.width, size.0) };
        let aside = lay::over_the_point(edge, Over::Orb, (middle, f64::from(long)), size);
        aside.min(long.saturating_sub(deep + MARGIN))
    });
    lay::place(desk, screen, Over::Orb, size, aside)
}

/// Opens the panel that edits `menu`, whose lines are `lines`, on `screen`,
/// over `middle` of its taskbar if the menu was opened there.
pub(super) fn open<T: Component>(
    menu: MenuName,
    lines: Vec<EditLine>,
    screen: ScreenId,
    middle: Option<f64>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let place = place(&desk.get(), screen, lines.len(), middle);
    let panel = Panel { dismiss: true, ..over(screen, "edit-menu", place) };
    let edit = Edit { desk: desk.clone(), screen, menu, lines, middle };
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
        let words = line.words.clone();
        let tick = toggle(shown, move |on| EditCommand::Show(at, words.clone(), on))
            .into_element()
            .description(if shown { t!("line-shown") } else { t!("line-hidden") });
        let tick = if shown { tick } else { tick.opacity(0.65) };
        row![tick.width(Length::Fill)]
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
        // Enter is for the button that has the keyboard: "Put back" or "Done".
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        let place = place(&self.desk.get(), self.screen, self.lines.len(), self.middle);
        strokes(vec![(escape, EditCommand::Done)], frame)
            .width(Length::Fill)
            .height(Length::Fill)
            .panel_place(place)
    }

    fn run(&mut self, command: EditCommand, cx: &mut Cx<Edit>) {
        match command {
            EditCommand::Show(at, _, shown) => {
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
