// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Choices page.

use dukui::layout::{Point, Rect};
use dukui::prelude::*;
use dukui::render::StrokeStyle;

use crate::code::LookCommand;

use super::{beside, shown};

pub struct Choices {
    checked: bool,
    on: bool,
    size: Size,
    days: Vec<Day>,
    /// What the search field of the chips holds.
    search: String,
    mine: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            checked: true,
            on: true,
            size: Size::Small,
            days: vec![Day::Saturday],
            search: "harbor by:kofi in:src".into(),
            mine: false,
        }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum ChoicesCommand {
    /// Ticks or clears the check box.
    Check(bool),
    /// Turns the switch on or off.
    Switch(bool),
    /// Picks one size.
    Pick(Size),
    /// Picks a size in the segmented control.
    Segment(Size),
    /// Picks a size in the combo box.
    Drop(Size),
    /// Picks a size by its drawing.
    Draw(Size),
    /// Picks a size in the box of lines.
    List(Size),
    /// Picks any of the days.
    Days(Vec<Day>),
    /// Searches for the text that taking a part out leaves.
    #[command(internal)]
    Search(String),
    /// Narrows the search to the person's own.
    #[command(internal)]
    Mine(bool),
    /// Shows an unavailable toggle.
    Locked(bool),
    /// Shows an unavailable choice of one.
    LockedSize(Size),
    /// Shows an unavailable choice of several.
    LockedDays(Vec<Day>),
}

#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    #[default]
    Small,
    Large,
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    Saturday,
    Sunday,
}

impl Component for Choices {
    type Command = ChoicesCommand;

    fn view(&self) -> Element<ChoicesCommand> {
        col![
            beside(
                t!("caption-check"),
                toggle(self.checked, ChoicesCommand::Check),
                toggle(true, ChoicesCommand::Locked),
            ),
            beside(
                t!("caption-bare"),
                toggle(self.checked, ChoicesCommand::Check)
                    .bare()
                    .accessible_name(t!("choices-bare")),
                toggle(true, ChoicesCommand::Locked).bare(),
            ),
            beside(
                t!("caption-wrapped"),
                toggle(self.checked, ChoicesCommand::Check)
                    .accessible_name(t!("choices-wrapped"))
                    .width(Length::Fixed(120.0)),
                toggle(true, ChoicesCommand::Locked).width(Length::Fixed(120.0)),
            ),
            beside(
                t!("caption-switch"),
                toggle(self.on, ChoicesCommand::Switch).switch(),
                toggle(true, ChoicesCommand::Locked).switch(),
            ),
            beside(
                t!("caption-radio"),
                choice(self.size, ChoicesCommand::Pick).radio(),
                choice(self.size, ChoicesCommand::LockedSize).radio(),
            ),
            beside(
                t!("caption-segmented"),
                // The narrow one's list has the same names, and a group
                // tells these from them.
                col![choice(self.size, ChoicesCommand::Segment).segmented()]
                    .accessible_name(t!("choices-segment")),
                choice(self.size, ChoicesCommand::LockedSize).segmented(),
            ),
            shown(
                t!("caption-segmented-narrow"),
                choice(self.size, ChoicesCommand::Segment).segmented().width(Length::Fixed(84.0)),
            ),
            beside(
                t!("caption-dropdown"),
                choice(self.size, ChoicesCommand::Drop).combo(),
                choice(self.size, ChoicesCommand::LockedSize).combo(),
            ),
            beside(
                t!("caption-drawn"),
                drawn(self.size, ChoicesCommand::Draw),
                drawn(self.size, ChoicesCommand::LockedSize),
            ),
            beside(
                t!("caption-listed"),
                listed(self.size, ChoicesCommand::List),
                listed(self.size, ChoicesCommand::LockedSize),
            ),
            beside(
                t!("caption-several"),
                choices(self.days.clone(), ChoicesCommand::Days),
                choices(self.days.clone(), ChoicesCommand::LockedDays),
            ),
            shown(t!("caption-chips"), self.chips()),
        ]
    }

    fn run(&mut self, command: ChoicesCommand, _cx: &mut Cx<Choices>) {
        match command {
            ChoicesCommand::Check(checked) => self.checked = checked,
            ChoicesCommand::Switch(on) => self.on = on,
            ChoicesCommand::Pick(size)
            | ChoicesCommand::Segment(size)
            | ChoicesCommand::Drop(size)
            | ChoicesCommand::Draw(size)
            | ChoicesCommand::List(size) => self.size = size,
            ChoicesCommand::Days(days) => self.days = days,
            ChoicesCommand::Mine(mine) => self.mine = mine,
            ChoicesCommand::Search(search) => self.search = search,
            ChoicesCommand::Locked(_)
            | ChoicesCommand::LockedSize(_)
            | ChoicesCommand::LockedDays(_) => {}
        }
    }

    fn command_state(&self, command: &ChoicesCommand) -> CommandState {
        match command {
            ChoicesCommand::Locked(_)
            | ChoicesCommand::LockedSize(_)
            | ChoicesCommand::LockedDays(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}

/// The names the chips' search text is read with.
const SEARCHED: [&str; 2] = ["by", "in"];

impl Choices {
    /// The chips of what a search text says, and one that adds to it.
    fn chips(&self) -> Element<ChoicesCommand> {
        // ANCHOR: chips
        let query = SearchQuery::read(&self.search, &SEARCHED);
        let understood = query.parts().iter().enumerate().map(|(index, part)| {
            let typed = Text::data(&self.search[part.range()]);
            filter_chip(typed, true, ChoicesCommand::Search(query.without(index)))
                .removable()
                .key(index)
        });
        let mine =
            filter_chip(t!("choices-only-mine"), self.mine, ChoicesCommand::Mine(!self.mine));
        col![wrap(understood).spacing(6.0).line_spacing(6.0), row![mine]].spacing(8.0)
        // ANCHOR_END: chips
    }
}

/// A choice whose items are lines in a box, each with an icon and how many
/// notes there are of the size.
fn listed(
    size: Size,
    make: fn(Size) -> ChoicesCommand,
) -> impl IntoElement<ChoicesCommand> + use<> {
    choice(size, make)
        .listed()
        .icon(|size| match size {
            Size::Small => "text-x-generic",
            Size::Large => "folder",
        })
        .trailing(|size| match size {
            Size::Small => t!("choices-notes", count = 6),
            Size::Large => t!("choices-notes", count = 0),
        })
        .width(Length::Fixed(190.0))
}

/// A choice whose items the app draws: a square of each size, with a frame
/// around the chosen one.
fn drawn(size: Size, make: fn(Size) -> ChoicesCommand) -> impl IntoElement<ChoicesCommand> + use<> {
    // A square's size is its name.
    let squares = choice(size, make).describe(|_| Text::verbatim(""));
    squares.drawn(move |its: &Size| {
        let (its, chosen) = (*its, *its == size);
        canvas(move |painter, cx| {
            let side = match its {
                Size::Small => 10.0,
                Size::Large => 20.0,
            };
            let size = cx.size();
            let middle = Point::new(size.width / 2.0, size.height / 2.0);
            let corner = Point::new(middle.x - side / 2.0, middle.y - side / 2.0);
            let square = Rect::new(corner, dukui::layout::Size::new(side, side));
            painter.fill(&square, cx.color(Token::Text));
            if chosen {
                let frame = Rect::new(Point::new(0.0, 0.0), size).inset(1.0);
                painter.stroke(&frame, cx.color(Token::Focus), &StrokeStyle::new(2.0));
            }
        })
        .into_element()
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
    })
}
