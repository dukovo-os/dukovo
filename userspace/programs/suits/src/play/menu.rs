// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu's rows and what choosing in each does to the [`Choices`].
//!
//! The menu shows five tiles, one for each game, then the choices of the
//! chosen game, then the choices all games share, then the buttons. Every
//! row has choices written out as words, so that the window, the reader
//! and the keyboard all agree on them.

use crate::cards::SuitCount;
use crate::freecell::{FIRST_DEAL, LAST_DEAL};
use crate::klondike::{Draw, Scoring};
use crate::layout::Row;
use crate::look::Back;
use crate::pyramid::Passes;
use crate::records::Choices;
use crate::said::grouped;
use crate::session::Kind;

/// A row of the menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuRow {
    /// The five games.
    Games,
    /// Klondike: cards drawn at a time.
    Draw,
    /// Klondike: winnable deals only, or any.
    Deals,
    /// Klondike: the score.
    Scoring,
    /// Spider: the suits.
    Suits,
    /// FreeCell: the free cells.
    Cells,
    /// FreeCell: the deal's number.
    Deal,
    /// TriPeaks: whether king and ace are neighbors.
    Wrap,
    /// Pyramid: how many times the stock is gone through.
    Passes,
    /// Two colors or four.
    Colors,
    /// The card back.
    Back,
    /// Whether moves slide.
    Animations,
    /// Goes back to the game under way.
    Resume,
    /// Starts a game.
    NewDeal,
    /// Leaves the program.
    Quit,
}

impl MenuRow {
    /// Every row, in the order their numbers go by.
    pub const ALL: [MenuRow; 15] = [
        MenuRow::Games,
        MenuRow::Draw,
        MenuRow::Deals,
        MenuRow::Scoring,
        MenuRow::Suits,
        MenuRow::Cells,
        MenuRow::Deal,
        MenuRow::Wrap,
        MenuRow::Passes,
        MenuRow::Colors,
        MenuRow::Back,
        MenuRow::Animations,
        MenuRow::Resume,
        MenuRow::NewDeal,
        MenuRow::Quit,
    ];

    /// The row's number, which the screen reader's items are numbered by.
    #[must_use]
    pub fn number(self) -> u32 {
        MenuRow::ALL.iter().position(|&row| row == self).unwrap_or(0) as u32
    }

    /// The row's name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            MenuRow::Games => "Game",
            MenuRow::Draw => "Draw",
            MenuRow::Deals => "Deals",
            MenuRow::Scoring => "Scoring",
            MenuRow::Suits => "Suits",
            MenuRow::Cells => "Free cells",
            MenuRow::Deal => "Deal",
            MenuRow::Wrap => "Wrap",
            MenuRow::Passes => "Passes",
            MenuRow::Colors => "Cards",
            MenuRow::Back => "Back",
            MenuRow::Animations => "Animations",
            MenuRow::Resume => "Resume game",
            MenuRow::NewDeal => "New deal",
            MenuRow::Quit => "Quit",
        }
    }

    /// Whether the row is a button.
    #[must_use]
    pub fn is_button(self) -> bool {
        matches!(self, MenuRow::Resume | MenuRow::NewDeal | MenuRow::Quit)
    }

    /// How the layout sees the row.
    #[must_use]
    pub fn shape(self, choices: &Choices) -> Row {
        if self == MenuRow::Games {
            Row::Games
        } else if self.is_button() {
            Row::Button
        } else {
            Row::Chips(self.chips(choices).len())
        }
    }

    /// The words of the row's choices.
    #[must_use]
    pub fn chips(self, choices: &Choices) -> Vec<String> {
        let words = |list: &[&str]| list.iter().map(|word| (*word).to_owned()).collect();
        match self {
            MenuRow::Games => Kind::ALL.iter().map(|kind| kind.name().to_owned()).collect(),
            MenuRow::Draw => words(&["One card", "Three cards"]),
            MenuRow::Deals => words(&["Winnable only", "Any"]),
            MenuRow::Scoring => words(&["Standard", "None"]),
            MenuRow::Suits => words(&["One suit", "Two suits", "Four suits"]),
            MenuRow::Cells => words(&["Four cells", "Three cells", "Two cells"]),
            MenuRow::Deal => vec![
                "Random".to_owned(),
                choices.number.map_or_else(
                    || "Chosen".to_owned(),
                    |number| format!("Deal {}", grouped(number)),
                ),
                "Less".to_owned(),
                "More".to_owned(),
            ],
            MenuRow::Wrap => words(&["King and ace", "Off"]),
            MenuRow::Passes => words(&["One pass", "Three passes", "Unlimited"]),
            MenuRow::Colors => words(&["Two colors", "Four colors"]),
            MenuRow::Back => Back::ALL.iter().map(|back| back.name().to_owned()).collect(),
            MenuRow::Animations => words(&["On", "Off"]),
            MenuRow::Resume | MenuRow::NewDeal | MenuRow::Quit => Vec::new(),
        }
    }

    /// The number of the choice made, from 0.
    #[must_use]
    pub fn selected(self, choices: &Choices) -> usize {
        match self {
            MenuRow::Games => Kind::ALL.iter().position(|&kind| kind == choices.game).unwrap_or(0),
            MenuRow::Draw => usize::from(choices.draw == Draw::Three),
            MenuRow::Deals => usize::from(!choices.winnable),
            MenuRow::Scoring => usize::from(choices.scoring == Scoring::None),
            MenuRow::Suits => match choices.suits {
                SuitCount::One => 0,
                SuitCount::Two => 1,
                SuitCount::Four => 2,
            },
            MenuRow::Cells => usize::from(4 - choices.cells.clamp(2, 4)),
            MenuRow::Deal => usize::from(choices.number.is_some()),
            MenuRow::Wrap => usize::from(!choices.wrap),
            MenuRow::Passes => match choices.passes {
                Passes::One => 0,
                Passes::Three => 1,
                Passes::Unlimited => 2,
            },
            MenuRow::Colors => usize::from(choices.four_colour),
            MenuRow::Back => Back::ALL.iter().position(|&back| back == choices.back).unwrap_or(0),
            MenuRow::Animations => usize::from(!choices.animations),
            MenuRow::Resume | MenuRow::NewDeal | MenuRow::Quit => 0,
        }
    }

    /// Makes choice number `index` of the row, if it has one.
    pub fn pick(self, choices: &mut Choices, index: usize) {
        match self {
            MenuRow::Games => {
                if let Some(&kind) = Kind::ALL.get(index) {
                    choices.game = kind;
                }
            }
            MenuRow::Draw => choices.draw = if index == 0 { Draw::One } else { Draw::Three },
            MenuRow::Deals => choices.winnable = index == 0,
            MenuRow::Scoring => {
                choices.scoring = if index == 0 { Scoring::Standard } else { Scoring::None };
            }
            MenuRow::Suits => {
                choices.suits = [SuitCount::One, SuitCount::Two, SuitCount::Four]
                    .get(index)
                    .copied()
                    .unwrap_or(SuitCount::One);
            }
            MenuRow::Cells => choices.cells = 4 - u8::try_from(index.min(2)).unwrap_or(0),
            MenuRow::Deal => match index {
                0 => choices.number = None,
                1 => choices.number = Some(choices.number.unwrap_or(FIRST_DEAL)),
                2 => MenuRow::nudge(choices, -1),
                _ => MenuRow::nudge(choices, 1),
            },
            MenuRow::Wrap => choices.wrap = index == 0,
            MenuRow::Passes => {
                choices.passes = [Passes::One, Passes::Three, Passes::Unlimited]
                    .get(index)
                    .copied()
                    .unwrap_or(Passes::Three);
            }
            MenuRow::Colors => choices.four_colour = index == 1,
            MenuRow::Back => {
                if let Some(&back) = Back::ALL.get(index) {
                    choices.back = back;
                }
            }
            MenuRow::Animations => choices.animations = index == 0,
            MenuRow::Resume | MenuRow::NewDeal | MenuRow::Quit => {}
        }
    }

    /// Moves the deal's number by `by`, which makes the deal a chosen one.
    pub fn nudge(choices: &mut Choices, by: i64) {
        let now = i64::from(choices.number.unwrap_or(FIRST_DEAL));
        let next = (now + by).clamp(i64::from(FIRST_DEAL), i64::from(LAST_DEAL));
        choices.number = Some(u32::try_from(next).unwrap_or(FIRST_DEAL));
    }

    /// Moves the choice one place along, for the arrow keys: `step` is -1
    /// or 1. The deal's number moves by 1, or by 100 with `far`.
    pub fn step(self, choices: &mut Choices, step: isize, far: bool) {
        if self == MenuRow::Deal {
            MenuRow::nudge(choices, step as i64 * if far { 100 } else { 1 });
            return;
        }
        let count = self.chips(choices).len() as isize;
        let next = self.selected(choices) as isize + step;
        if (0..count).contains(&next) {
            self.pick(choices, next as usize);
        }
    }
}

/// The rows the menu shows for `game`, with the button that resumes only
/// when a game is under way.
#[must_use]
pub fn rows(game: Kind, resumable: bool) -> Vec<MenuRow> {
    let mut rows = vec![MenuRow::Games];
    match game {
        Kind::Klondike => rows.extend([MenuRow::Draw, MenuRow::Deals, MenuRow::Scoring]),
        Kind::Spider => rows.push(MenuRow::Suits),
        Kind::FreeCell => rows.extend([MenuRow::Cells, MenuRow::Deal]),
        Kind::TriPeaks => rows.push(MenuRow::Wrap),
        Kind::Pyramid => rows.push(MenuRow::Passes),
    }
    rows.extend([MenuRow::Colors, MenuRow::Back, MenuRow::Animations]);
    if resumable {
        rows.push(MenuRow::Resume);
    }
    rows.extend([MenuRow::NewDeal, MenuRow::Quit]);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_game_shows_its_own_choices_then_the_shared_ones_then_the_buttons() {
        let klondike = rows(Kind::Klondike, false);
        assert_eq!(
            klondike,
            [
                MenuRow::Games,
                MenuRow::Draw,
                MenuRow::Deals,
                MenuRow::Scoring,
                MenuRow::Colors,
                MenuRow::Back,
                MenuRow::Animations,
                MenuRow::NewDeal,
                MenuRow::Quit
            ]
        );
        assert!(rows(Kind::Spider, false).contains(&MenuRow::Suits));
        assert!(rows(Kind::FreeCell, false).contains(&MenuRow::Cells));
        assert!(rows(Kind::FreeCell, false).contains(&MenuRow::Deal));
        assert!(rows(Kind::TriPeaks, false).contains(&MenuRow::Wrap));
        assert!(rows(Kind::Pyramid, false).contains(&MenuRow::Passes));
        assert!(!rows(Kind::Pyramid, false).contains(&MenuRow::Wrap));
        assert!(!rows(Kind::TriPeaks, false).contains(&MenuRow::Resume));
        assert!(rows(Kind::Pyramid, true).contains(&MenuRow::Resume));
    }

    #[test]
    fn a_choice_made_is_the_choice_selected() {
        let mut choices = Choices::default();
        for row in rows(Kind::Klondike, false)
            .into_iter()
            .chain(rows(Kind::Spider, false))
            .chain(rows(Kind::FreeCell, false))
            .chain(rows(Kind::TriPeaks, false))
            .chain(rows(Kind::Pyramid, false))
            .filter(|row| !row.is_button() && *row != MenuRow::Deal)
        {
            for index in 0..row.chips(&choices).len() {
                row.pick(&mut choices, index);
                assert_eq!(row.selected(&choices), index, "{row:?}");
            }
        }
    }

    #[test]
    fn the_arrows_step_along_the_choices_and_stop_at_the_ends() {
        let mut choices = Choices::default();
        MenuRow::Back.step(&mut choices, 1, false);
        MenuRow::Back.step(&mut choices, 1, false);
        MenuRow::Back.step(&mut choices, 1, false);
        assert_eq!(choices.back, Back::Slate);
        MenuRow::Back.step(&mut choices, -1, false);
        assert_eq!(choices.back, Back::Ember);
        MenuRow::Draw.step(&mut choices, -1, false);
        MenuRow::Draw.step(&mut choices, -1, false);
        assert_eq!(choices.draw, Draw::One);
    }

    #[test]
    fn the_deal_number_moves_by_one_or_a_hundred_and_stays_in_range() {
        let mut choices = Choices::default();
        assert_eq!(MenuRow::Deal.selected(&choices), 0);
        MenuRow::Deal.step(&mut choices, 1, false);
        assert_eq!(choices.number, Some(2));
        MenuRow::Deal.step(&mut choices, 1, true);
        assert_eq!(choices.number, Some(102));
        MenuRow::Deal.step(&mut choices, -1, true);
        MenuRow::Deal.step(&mut choices, -1, true);
        assert_eq!(choices.number, Some(FIRST_DEAL));
        choices.number = Some(LAST_DEAL);
        MenuRow::Deal.step(&mut choices, 1, true);
        assert_eq!(choices.number, Some(LAST_DEAL));
        MenuRow::Deal.pick(&mut choices, 0);
        assert_eq!(choices.number, None);
        assert_eq!(MenuRow::Deal.chips(&choices)[0], "Random");
    }

    #[test]
    fn the_wrap_and_the_passes_are_chosen_by_words() {
        let mut choices = Choices::default();
        assert_eq!(MenuRow::Wrap.chips(&choices), ["King and ace", "Off"]);
        assert_eq!(MenuRow::Wrap.selected(&choices), 0);
        MenuRow::Wrap.step(&mut choices, 1, false);
        assert!(!choices.wrap);
        assert_eq!(MenuRow::Wrap.selected(&choices), 1);
        MenuRow::Wrap.pick(&mut choices, 0);
        assert!(choices.wrap);
        assert_eq!(MenuRow::Passes.selected(&choices), 1, "three passes are the default");
        for (index, passes) in [(0, Passes::One), (1, Passes::Three), (2, Passes::Unlimited)] {
            MenuRow::Passes.pick(&mut choices, index);
            assert_eq!(choices.passes, passes);
            assert_eq!(MenuRow::Passes.selected(&choices), index);
        }
        MenuRow::Passes.step(&mut choices, 1, false);
        assert_eq!(choices.passes, Passes::Unlimited, "the arrows stop at the end");
    }

    #[test]
    fn the_cells_run_from_four_down_to_two() {
        let mut choices = Choices::default();
        MenuRow::Cells.pick(&mut choices, 2);
        assert_eq!(choices.cells, 2);
        assert_eq!(MenuRow::Cells.selected(&choices), 2);
        MenuRow::Cells.pick(&mut choices, 0);
        assert_eq!(choices.cells, 4);
    }
}
