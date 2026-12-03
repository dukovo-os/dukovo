// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TriPeaks and Pyramid at the table.
//!
//! Neither game builds piles, so the cursor, the pointer and the keys do
//! less of what they do in the other three. In both the cursor visits the
//! free cards (and Pyramid's waste) and the stock, in the order of
//! [`Layout::grid`]. In TriPeaks a click, Enter or Space on a free card
//! plays it to the waste when it is one rank away, and says why when it is
//! not. In Pyramid the same presses hold a card, and a second free card
//! that makes 13 with it takes both; a free king is taken at once. A card
//! can also be dragged: onto the waste in TriPeaks, onto its partner in
//! Pyramid.

use crate::cards::Rank;
use crate::layout::Layout;
use crate::pyramid::DISCARD;
use crate::rules::{Move, PileId, PileKind};
use crate::said;
use crate::session::Kind;

use super::{Board, Ctx, Held};

const WASTE: PileId = PileId::new(PileKind::Waste, 0);

impl Board {
    /// The move that puts the cards `held` on `to`: a pair in Pyramid,
    /// except onto the discard pile, a carry in the other games.
    pub(super) fn move_to(&self, held: Held, to: PileId) -> Move {
        if self.kind() == Kind::Pyramid && to.kind != PileKind::Foundation {
            Move::Pair { a: held.from, b: to }
        } else {
            Move::Carry { from: held.from, to, count: u8::try_from(held.count).unwrap_or(u8::MAX) }
        }
    }

    /// Moves the cursor to the stop nearest to where it is when the pile
    /// it was on has no free card any more.
    pub(super) fn keep_cursor_on_a_stop(&mut self, layout: &Layout) {
        if !matches!(self.kind(), Kind::TriPeaks | Kind::Pyramid) {
            return;
        }
        let stops: Vec<PileId> = layout.grid().iter().flatten().copied().collect();
        if stops.contains(&self.cursor) {
            return;
        }
        let nearest = stops
            .iter()
            .filter(|stop| stop.kind == PileKind::Column)
            .min_by_key(|stop| stop.number.abs_diff(self.cursor.number))
            .or(stops.last());
        if let Some(&stop) = nearest {
            self.cursor = stop;
            self.depth = 1;
        }
    }

    /// What Enter and Space do: turn the stock when the cursor is on it,
    /// else play or hold the card under it.
    pub(super) fn act_on_cursor(&mut self, ctx: &mut Ctx<'_>) {
        let cursor = self.cursor;
        if cursor.kind == PileKind::Stock {
            self.stock_move(ctx);
        } else if self.kind() == Kind::TriPeaks {
            self.play_peak_card(cursor, ctx);
        } else {
            self.pyramid_pick(cursor, ctx);
        }
    }

    /// Plays the card of place `pile` to the waste, or says why not.
    pub(super) fn play_peak_card(&mut self, pile: PileId, ctx: &mut Ctx<'_>) {
        let mv = Move::Carry { from: pile, to: WASTE, count: 1 };
        if self.play(mv, ctx) {
            return;
        }
        if !self.session.game().free_piles().contains(&pile) {
            ctx.say("That card is covered by another");
            return;
        }
        let waste = self.session.table().get(WASTE).and_then(crate::rules::Pile::top);
        if let Some(slot) = waste {
            ctx.say(said::not_one_away(slot.card));
        }
    }

    /// Holds the card of `pile`, or takes it with the card held, or lets
    /// go of it: what a click or Enter on a free card of Pyramid does.
    pub(super) fn pyramid_pick(&mut self, pile: PileId, ctx: &mut Ctx<'_>) {
        let Some(slot) = self.session.table().get(pile).and_then(crate::rules::Pile::top) else {
            return;
        };
        if slot.card.rank == Rank::King {
            self.play(Move::Carry { from: pile, to: DISCARD, count: 1 }, ctx);
            return;
        }
        *ctx.redraw = true;
        match self.held {
            Some(held) if held.from == pile => {
                self.held = None;
                ctx.say("Put back");
            }
            Some(held) if self.session.game().allows(Move::Pair { a: held.from, b: pile }) => {
                self.play(Move::Pair { a: held.from, b: pile }, ctx);
            }
            _ => {
                let held = Held { from: pile, count: 1 };
                self.held = Some(held);
                self.hint = None;
                let places = self.targets(held).len();
                ctx.say(said::picked_up(&self.held_slots(held), places));
            }
        }
    }

    /// Does what a press of the pointer at `at` does on the peaks or the
    /// pyramid, where `hit` is the card under it.
    pub(super) fn press_table(
        &mut self,
        hit: Option<(PileId, usize)>,
        at: (f32, f32),
        layout: &Layout,
        ctx: &mut Ctx<'_>,
    ) {
        let Some((pile, index)) = hit else {
            if self.held.take().is_some() || self.hint.take().is_some() {
                *ctx.redraw = true;
            }
            return;
        };
        if pile.kind == PileKind::Stock {
            self.cursor = pile;
            self.stock_move(ctx);
            return;
        }
        if !layout.grid().iter().flatten().any(|stop| *stop == pile) {
            if pile.kind == PileKind::Column {
                ctx.say("That card is covered by another");
            }
            return;
        }
        self.cursor = pile;
        let fits = self.session.game().allows(Move::Carry { from: pile, to: WASTE, count: 1 });
        if self.kind() == Kind::TriPeaks && !fits {
            self.play_peak_card(pile, ctx);
            return;
        }
        self.press_card_at(pile, index, at, layout, ctx);
    }
}
