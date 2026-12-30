// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose: the app's stored model [`Preferences`].
//!
//! It holds the choices of the home page, how the deck and the table look,
//! and how a game is played. The home page and the Preferences window change
//! it with [`PreferencesCommand`], and each change acts at once.

use dukui::Random;
use dukui::prelude::*;

use crate::rules::{Cells, Choice, Deal, Draw, FREECELL_DEALS, KINDS, Kind, Passes, SpiderSuits};

/// Which deals Klondike deals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Deals {
    /// Those that can be won.
    #[default]
    Winnable,
    /// Any.
    Any,
}

/// Whether Klondike counts points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Score {
    /// The standard ones.
    #[default]
    Standard,
    /// None.
    None,
}

/// Whether a king and an ace are one apart in TriPeaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Around {
    /// They are.
    #[default]
    JoinsUp,
    /// They are not.
    Ends,
}

/// The picture on the cards' backs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum Back {
    /// Blue.
    #[default]
    Tide,
    /// Red.
    Ember,
    /// Gray.
    Slate,
    /// Green.
    Fern,
}

impl Back {
    /// All four, as they are listed.
    pub const ALL: [Back; 4] = [Back::Tide, Back::Ember, Back::Slate, Back::Fern];
}

/// The cloth on the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, CommandArg)]
pub enum Cloth {
    /// The green of deep water.
    #[default]
    Tide,
    /// The green of a wood.
    Pine,
    /// The red of plums.
    Plum,
    /// The brown of a desk.
    Walnut,
}

impl Cloth {
    /// All four, as they are listed.
    pub const ALL: [Cloth; 4] = [Cloth::Tide, Cloth::Pine, Cloth::Plum, Cloth::Walnut];
}

/// How much moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CommandArg)]
pub enum Effects {
    /// As the computer's own setting for motion says.
    #[default]
    AsComputer,
    /// Everything.
    Full,
    /// Nothing: a card is at once where it belongs.
    Calm,
}

/// What the person chose.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "preferences", check = Preferences::is_sound)]
pub struct Preferences {
    /// The solitaire the home page shows.
    pub kind: Kind,
    /// The cards Klondike turns.
    pub draw: Draw,
    /// The deals of Klondike.
    pub deals: Deals,
    /// Klondike's points.
    pub score: Score,
    /// Spider's suits.
    pub suits: SpiderSuits,
    /// The number of FreeCell's next deal.
    pub deal: u32,
    /// FreeCell's cells.
    pub cells: Cells,
    /// TriPeaks' king and ace.
    pub around: Around,
    /// Pyramid's times through the stock.
    pub passes: Passes,
    /// The picture on the backs.
    pub back: Back,
    /// The cloth of each solitaire, in the order of [`KINDS`].
    pub cloths: [Cloth; 5],
    /// Whether each suit has a color of its own.
    pub four_colors: bool,
    /// Whether one click sends a card to its best place.
    pub one_click: bool,
    /// Whether a game that can't be won any more is said at once.
    pub tells_lost: bool,
    /// Whether a game finishes by itself once every card is open.
    pub finishes: bool,
    /// How much moves.
    pub effects: Effects,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            kind: Kind::Klondike,
            draw: Draw::default(),
            deals: Deals::default(),
            score: Score::default(),
            suits: SpiderSuits::default(),
            deal: 40_127,
            cells: Cells::default(),
            around: Around::default(),
            passes: Passes::default(),
            back: Back::default(),
            cloths: [Cloth::Tide, Cloth::Pine, Cloth::Plum, Cloth::Tide, Cloth::Walnut],
            four_colors: false,
            one_click: true,
            tells_lost: false,
            finishes: true,
            effects: Effects::default(),
        }
    }
}

impl Preferences {
    /// What these choose for `kind`.
    #[must_use]
    pub fn choice(&self, kind: Kind) -> Choice {
        match kind {
            Kind::Klondike => Choice::Klondike {
                draw: self.draw,
                winnable: self.deals == Deals::Winnable,
                points: self.score == Score::Standard,
            },
            Kind::Spider => Choice::Spider { suits: self.suits },
            Kind::FreeCell => Choice::FreeCell { cells: self.cells },
            Kind::TriPeaks => Choice::TriPeaks { wrap: self.around == Around::JoinsUp },
            Kind::Pyramid => Choice::Pyramid { passes: self.passes },
        }
    }

    /// The deal of a game of `kind`: FreeCell's has its number, and the
    /// others are drawn with `random`.
    #[must_use]
    pub fn draw_deal(&self, kind: Kind, random: u64) -> Deal {
        match self.choice(kind) {
            choice @ Choice::FreeCell { .. } => Deal { choice, number: self.deal.into() },
            choice => Deal::draw(choice, &mut Random::from_seed(random)),
        }
    }

    /// The cloth `kind` is played on.
    #[must_use]
    pub fn cloth(&self, kind: Kind) -> Cloth {
        self.cloths[place(kind)]
    }

    /// Whether nothing moves.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        match self.effects {
            Effects::AsComputer => system::accessibility().reduce_motion(),
            Effects::Full => false,
            Effects::Calm => true,
        }
    }

    /// Whether the deal is one there is: the file may have been edited.
    fn is_sound(&self) -> bool {
        (1..=FREECELL_DEALS).contains(&self.deal.into())
    }
}

/// The place of `kind` among [`KINDS`].
fn place(kind: Kind) -> usize {
    KINDS.iter().position(|&other| other == kind).unwrap_or(0)
}

/// What changes the preferences.
#[derive(Commands)]
#[commands(model = Preferences, prefix = "preferences")]
pub enum PreferencesCommand {
    /// Shows a solitaire's choices.
    #[command(not_scriptable)]
    Kind(Kind),
    /// Sets how many cards Klondike turns.
    #[command(not_scriptable)]
    Draw(Draw),
    /// Sets which deals Klondike deals.
    #[command(not_scriptable)]
    Deals(Deals),
    /// Sets whether Klondike counts points.
    #[command(not_scriptable)]
    Score(Score),
    /// Sets Spider's suits.
    #[command(not_scriptable)]
    Suits(SpiderSuits),
    /// Sets the number of FreeCell's next deal.
    #[command(not_scriptable, range = 1..=999_999)]
    Deal(u32),
    /// Draws the number of FreeCell's next deal.
    #[command(not_scriptable)]
    AnyDeal,
    /// Sets FreeCell's cells.
    #[command(not_scriptable)]
    Cells(Cells),
    /// Sets whether a king and an ace are one apart in TriPeaks.
    #[command(not_scriptable)]
    Around(Around),
    /// Sets how often Pyramid's stock is gone through.
    #[command(not_scriptable)]
    Passes(Passes),
    /// Sets the picture on the backs.
    #[command(not_scriptable)]
    Back(Back),
    /// Sets the cloth of the solitaire the home page shows.
    #[command(not_scriptable)]
    Cloth(Cloth),
    /// Sets the choices that the home page shows, for the next game. What is
    /// left out stays as it is.
    SetChoices {
        /// The solitaire.
        game: Option<Kind>,
        /// How many cards Klondike turns.
        draw: Option<Draw>,
        /// Which deals Klondike deals.
        deals: Option<Deals>,
        /// Whether Klondike counts points.
        score: Option<Score>,
        /// Spider's suits.
        suits: Option<SpiderSuits>,
        /// The number of FreeCell's next deal, from 1 to 999,999.
        deal: Option<u32>,
        /// FreeCell's cells.
        cells: Option<Cells>,
        /// Whether a king and an ace are one apart in TriPeaks.
        around: Option<Around>,
        /// How often Pyramid's stock is gone through.
        passes: Option<Passes>,
    },
    /// Gives each suit a color of its own, or not.
    #[command(not_scriptable)]
    FourColors(bool),
    /// Has one click send a card to its best place, or not.
    #[command(not_scriptable)]
    OneClick(bool),
    /// Has a game that can't be won any more be said at once, or not.
    #[command(not_scriptable)]
    TellsLost(bool),
    /// Has a game finish by itself once every card is open, or not.
    #[command(not_scriptable)]
    Finishes(bool),
    /// Sets how much moves.
    #[command(not_scriptable)]
    Effects(Effects),
}

impl Model for Preferences {
    type Command = PreferencesCommand;

    fn run(&mut self, command: PreferencesCommand, cx: &mut ModelCx<Preferences>) {
        match command {
            PreferencesCommand::Kind(kind) => self.kind = kind,
            PreferencesCommand::Draw(draw) => self.draw = draw,
            PreferencesCommand::Deals(deals) => self.deals = deals,
            PreferencesCommand::Score(score) => self.score = score,
            PreferencesCommand::Suits(suits) => self.suits = suits,
            PreferencesCommand::Deal(deal) => self.deal = deal,
            PreferencesCommand::AnyDeal => {
                let mut random = Random::from_seed(cx.random());
                self.deal = Deal::draw(self.choice(Kind::FreeCell), &mut random).number as u32;
            }
            PreferencesCommand::Cells(cells) => self.cells = cells,
            PreferencesCommand::Around(around) => self.around = around,
            PreferencesCommand::Passes(passes) => self.passes = passes,
            PreferencesCommand::Back(back) => self.back = back,
            PreferencesCommand::Cloth(cloth) => self.cloths[place(self.kind)] = cloth,
            PreferencesCommand::SetChoices { deal: Some(deal), .. }
                if !(1..=FREECELL_DEALS).contains(&deal.into()) =>
            {
                cx.fail(t!("no-such-deal"));
            }
            PreferencesCommand::SetChoices {
                game,
                draw,
                deals,
                score,
                suits,
                deal,
                cells,
                around,
                passes,
            } => {
                self.kind = game.unwrap_or(self.kind);
                self.draw = draw.unwrap_or(self.draw);
                self.deals = deals.unwrap_or(self.deals);
                self.score = score.unwrap_or(self.score);
                self.suits = suits.unwrap_or(self.suits);
                self.deal = deal.unwrap_or(self.deal);
                self.cells = cells.unwrap_or(self.cells);
                self.around = around.unwrap_or(self.around);
                self.passes = passes.unwrap_or(self.passes);
            }
            PreferencesCommand::FourColors(on) => self.four_colors = on,
            PreferencesCommand::OneClick(on) => self.one_click = on,
            PreferencesCommand::TellsLost(on) => self.tells_lost = on,
            PreferencesCommand::Finishes(on) => self.finishes = on,
            PreferencesCommand::Effects(effects) => self.effects = effects,
        }
    }
}
