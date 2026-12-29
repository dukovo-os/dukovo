// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Numbers and plates page: what an app counts, day by day and one after
//! another, and what it says over a scene.

use dukui::image;
use dukui::prelude::*;

use crate::code::LookCommand;

use super::{gradient, shown};

/// How high the scene is.
const SCENE: f64 = 270.0;

pub struct Numbers {
    /// Whether the scene waits under its cover.
    paused: bool,
    /// Which walk is on the selection, by the days since it.
    walk: u32,
}

impl Default for Numbers {
    fn default() -> Numbers {
        Numbers { paused: false, walk: 1 }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum NumbersCommand {
    /// Covers the scene.
    Pause,
    /// Goes on with it.
    GoOn,
    /// Shows a button that can't be pressed.
    Locked,
    /// Shows the walk of one of the days.
    Walk(u32),
    /// Goes to the page of the maps.
    Maps,
}

fn counts() -> [(Text, Text); 3] {
    [
        (t!("numbers-walks"), format::number(27)),
        (t!("numbers-longest"), format::number(12)),
        (t!("numbers-rain"), format::percent(0.25)),
    ]
}

impl Numbers {
    fn scene(&self) -> Element<NumbersCommand> {
        let place = plate(t!("numbers-summit"))
            .description(t!("numbers-summit-about"))
            .button(button(NumbersCommand::Pause).primary())
            .button(button(NumbersCommand::Locked));
        let rest = self.paused.then(|| {
            let walked = counts().map(|(label, value)| (label, text(value)));
            let plate = plate(t!("numbers-rest"))
                .content(facts(walked).at_ends())
                .button(button(NumbersCommand::GoOn).prominent())
                .button(button(NumbersCommand::Locked));
            cover(plate).on_press_outside(NumbersCommand::GoOn).on_escape(NumbersCommand::GoOn)
        });
        image::decorative(gradient())
            .fit(Fit::Cover)
            .width(Length::Fill)
            .height(Length::Fixed(SCENE))
            .overlay((!self.paused).then_some(place), Anchor::Bottom)
            .overlay(rest, Anchor::Center)
    }
}

impl Numbers {
    /// The last two walks as lines of a box, one of them on the selection.
    fn walks(&self) -> Element<NumbersCommand> {
        let today = system::today();
        line_box([1, 4].map(|before| {
            let day = format::date(today.plus_days(-i64::from(before)), DateStyle::Medium);
            let words = col![text(day), text(t!("numbers-walk-more", count = before)).caption()];
            box_line(words.spacing(2.0).read_as_one())
                .icon(dukui::icon::decorative("folder"))
                .beside(text(format::percent(0.1)).caption())
                .at_end(button(NumbersCommand::Maps))
                .chosen(self.walk == before)
                .on_choose(NumbersCommand::Walk(before))
                .key(before)
        }))
        .into_element()
    }
}

impl Component for Numbers {
    type Command = NumbersCommand;

    fn view(&self) -> Element<NumbersCommand> {
        let today = system::today();
        let walked = [1, 2, 4].map(|before| today.plus_days(-before));
        let days = walked.into_iter().map(|day| {
            [format::date(day, DateStyle::Medium), format::number(9), format::percent(0.1)]
        });
        let titles = [t!("numbers-day"), t!("numbers-walks"), t!("numbers-rain")];
        let went = [false, true, true, false, true, true, true];
        let numbered = || counts().into_iter().enumerate();
        let figures = numbered().map(|(at, (label, value))| figure(label, value).key(at));
        let tiles = numbered().map(|(at, (label, value))| figure(label, value).tile().key(at));
        col![
            shown(t!("caption-week"), week(today).marked(walked)),
            shown(t!("caption-figures"), wrap(figures).spacing(18.0)),
            shown(t!("caption-figure-tiles"), grid_auto(118.0, tiles)),
            shown(
                t!("caption-outcomes"),
                outcomes(went, t!("numbers-dry"), t!("numbers-outcomes", days = 7, dry = 5)),
            ),
            shown(t!("caption-divider"), divider()),
            shown(
                t!("caption-text-table"),
                text_table(titles, days).accessible_name(t!("caption-text-table")),
            ),
            shown(t!("caption-plate"), self.scene()),
            shown(t!("caption-line-box"), self.walks()),
            shown(
                t!("caption-pill"),
                wrap([
                    button(NumbersCommand::Maps).pill("folder").into_element().key("maps"),
                    button(NumbersCommand::Locked).pill("").into_element().key("locked"),
                ])
                .spacing(8.0),
            ),
        ]
    }

    fn run(&mut self, command: NumbersCommand, _cx: &mut Cx<Numbers>) {
        match command {
            NumbersCommand::Pause => self.paused = true,
            NumbersCommand::GoOn => self.paused = false,
            NumbersCommand::Walk(walk) => self.walk = walk,
            NumbersCommand::Locked | NumbersCommand::Maps => {}
        }
    }

    fn command_state(&self, command: &NumbersCommand) -> CommandState {
        match command {
            NumbersCommand::Locked => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
