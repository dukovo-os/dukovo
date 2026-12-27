// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game from the wish for one to its end: what is asked before one is lost,
//! the start, the pause and the way on, and what the loop says of it.

use super::*;
use crate::app::builder::BuilderCommand;

impl Rubble {
    /// The game that `way`, or else what is chosen, and the choices start.
    /// Where a wall can't be played, whoever asked hears why.
    pub(super) fn wish(&self, way: Option<Mode>, cx: &mut Cx<Rubble>) -> Option<Wish> {
        let (chosen, speed) = {
            let preferences = self.preferences.get();
            (way.unwrap_or(preferences.mode), preferences.speed)
        };
        if chosen == Mode::Journey {
            let choice = Choice::Journey { level: self.level(), speed };
            return Some(Wish { choice, wall: None });
        }
        let id = self.chosen_wall();
        let wall = id.as_ref().and_then(|id| self.shelf.get().get(id).cloned());
        let Some(wall) = wall else {
            cx.fail(t!("no-wall-chosen"));
            return None;
        };
        if let Some(fault) = faults(&wall).first() {
            cx.fail(words::fault(fault));
            return None;
        }
        Some(Wish { choice: Choice::Wall { wall: Box::new(Wall::clone(&wall)), speed }, wall: id })
    }

    /// The game that another one takes the place of, if more than a moment
    /// of play would be lost.
    pub(super) fn is_lost(&self) -> Option<Arc<Seen>> {
        let played = self.played.as_ref().filter(|played| !played.is_over() && !played.is_trial);
        let seen = match played {
            Some(played) => Arc::clone(&played.seen),
            None => Arc::new(self.book.get().under_way()?.game.seen()),
        };
        (seen.played_ms > ASKS_AFTER_MS).then_some(seen)
    }

    /// Starts the game of `wish`, unless that would lose more than a minute
    /// of play: then the person is asked, and a client told.
    pub(super) fn ask_or_start(&mut self, wish: Wish, cx: &mut Cx<Rubble>) {
        if self.is_lost().is_none() {
            self.start(wish, cx);
        } else if matches!(cx.origin(), Origin::Client(_) | Origin::Page(_)) {
            cx.fail(t!("game-under-way"));
        } else {
            self.pause();
            self.asks = Some(wish);
        }
    }

    /// Starts the game of `wish` in the field.
    pub(super) fn start(&mut self, wish: Wish, cx: &mut Cx<Rubble>) {
        let help = self.preferences.get().help;
        match Game::new(wish.choice, help, cx.random()) {
            Ok(game) => {
                self.hint = self.next_hint(cx);
                cx.send(&self.book, BookCommand::Forget);
                self.builder = None;
                self.put_on_table(Kept { game: Arc::new(game), wall: wish.wall }, cx);
            }
            Err(error) => cx.fail(Text::data(&error.to_string())),
        }
    }

    /// What the field of a new game says while it waits: at the first of all
    /// what the game is about, and once, after some quick losses, that there
    /// is help.
    pub(super) fn next_hint(&self, cx: &mut Cx<Rubble>) -> Hint {
        let preferences = self.preferences.get();
        if self.games == 0 && self.book.get().results.last.is_empty() {
            Hint::First
        } else if self.quick >= QUICK_ONES && !preferences.help_was_offered {
            cx.send(&self.preferences, PreferencesCommand::HelpWasOffered);
            Hint::Help
        } else {
            Hint::Brief
        }
    }

    /// Gives the loop `kept`.
    pub(super) fn put_on_table(&mut self, kept: Kept, cx: &mut Cx<Rubble>) {
        self.games += 1;
        self.played = Some(Played::new(self.games, kept));
        self.asks = None;
        self.page = Page::Field;
        cx.focus("field");
    }

    /// Goes home, or from a trial back to the builder.
    pub(super) fn leave(&mut self, cx: &mut Cx<Rubble>) {
        if self.played.as_ref().is_some_and(|played| played.is_trial) {
            (self.asks, self.played) = (None, None);
            self.show_builder(cx);
            return;
        }
        self.put_away(cx);
        self.page = Page::Home;
        cx.focus("onward");
        self.show_place(cx);
    }

    /// Scrolls the journey to the place the person reached, if it shows.
    pub(super) fn show_place(&mut self, cx: &mut Cx<Rubble>) {
        self.place = (self.level() - 1) / OF_A_PLACE;
        cx.scroll_into_sight(("place", self.place));
    }

    pub(super) fn show_builder(&mut self, cx: &mut Cx<Rubble>) {
        self.page = Page::Builder;
        if let Some(builder) = &self.builder {
            cx.send(builder, BuilderCommand::TakeFocus);
        }
    }

    /// Puts the game in the field into the book and the wall in the builder
    /// away. The loop gives its game back as its view goes.
    pub(super) fn put_away(&mut self, cx: &mut Cx<Rubble>) {
        self.asks = None;
        let played = self.played.take().filter(|played| !played.is_trial);
        // A game that never began is not worth going on with.
        let goes_on = |played: &Played| played.has_begun() && !played.is_over();
        if let Some(played) = played.filter(goes_on) {
            cx.send(&self.book, BookCommand::Keep(played.kept));
        }
        if let Some(id) = self.builder.take().and_then(|builder| builder.id.clone()) {
            self.walls_chosen.select(id);
        }
    }

    /// Does what a change of the book asks for: gives the game back to
    /// another window that wants it, and goes on once it came from there.
    pub(super) fn follow(&mut self, cx: &mut Cx<Rubble>) {
        let (is_asked, elsewhere) = {
            let book = self.book.get();
            (book.is_asked(), book.is_elsewhere())
        };
        if is_asked {
            // The loop has the newest of a game that moves, and gives it as
            // it pauses.
            if self.played.as_ref().is_some_and(|played| played.moves) {
                self.pause();
            } else {
                cx.send(&self.book, BookCommand::LetGo);
            }
        } else if let Some(asked) = elsewhere {
            (self.played, self.asks, self.builder) = (None, None, None);
            self.page = Page::Home;
            // While the other window is asked there is nothing to press.
            if !asked {
                cx.focus("onward");
            }
        } else if let Some(fetches) = self.fetches.take() {
            match fetches {
                Fetch::GoOn => self.fetch(cx),
                Fetch::Anew => {
                    if let Some(wish) = self.wish(None, cx) {
                        self.ask_or_start(wish, cx);
                    }
                }
            }
        } else if self.is_first_start() {
            if let Some(wish) = self.wish(Some(Mode::Journey), cx) {
                self.start(wish, cx);
            }
        } else if self.page == Page::Home && self.place != (self.level() - 1) / OF_A_PLACE {
            self.show_place(cx);
        }
    }

    /// Whether a game is to show that waits for the first ball: at the first
    /// start of all, before anything was done in the window. A file that the
    /// app was opened with goes first.
    fn is_first_start(&self) -> bool {
        self.book.get().is_new()
            && self.games == 0
            && self.page == Page::Home
            && self.came.is_empty()
            && self.trouble.is_none()
    }

    /// Has the game under way in the field, if there is one, and paused.
    pub(super) fn fetch(&mut self, cx: &mut Cx<Rubble>) {
        if self.played.is_some() {
            return;
        }
        let under_way = self.book.get().under_way().cloned();
        if let Some(kept) = under_way {
            // The wall in the builder is kept as it stands.
            self.put_away(cx);
            self.games += 1;
            self.played = Some(Played::new(self.games, kept));
            self.page = Page::Field;
            self.pause();
        }
    }

    pub(super) fn pause(&mut self) {
        if let Some(played) = self.played.as_mut().filter(|played| played.is_on()) {
            (played.paused, played.moves) = (true, false);
        }
    }

    /// Goes on with the game under way: after a pause where it was, and
    /// after a level with the next.
    pub(super) fn go_on(&mut self, cx: &mut Cx<Rubble>) {
        self.asks = None;
        let Some(played) = &mut self.played else {
            let under_way = self.book.get().under_way().cloned();
            if let Some(kept) = under_way {
                self.hint = Hint::Brief;
                self.put_on_table(kept, cx);
            }
            return;
        };
        if played.is_on() {
            played.paused = false;
            cx.focus("field");
        } else if !played.is_over() && !played.just_ended {
            let mut game = Game::clone(&played.kept.game);
            if game.go_on() {
                self.put_on_table(Kept { game: Arc::new(game), wall: None }, cx);
            }
        }
    }

    /// Plays the same again: a journey goes on from the level at which it
    /// was lost.
    pub(super) fn play_again(&mut self, cx: &mut Cx<Rubble>) {
        if self.played.as_ref().is_some_and(|played| !played.just_ended) {
            self.start_again(cx);
        }
    }

    /// Starts the level or the wall in the field from its beginning.
    pub(super) fn start_again(&mut self, cx: &mut Cx<Rubble>) {
        let Some(played) = &self.played else { return };
        let choice = match (played.kept.game.choice().clone(), played.seen.level) {
            (Choice::Journey { speed, .. }, Some(level)) => Choice::Journey { level, speed },
            (choice, _) => choice,
        };
        if played.is_trial {
            self.try_it(cx);
        } else {
            let wall = played.kept.wall.clone();
            self.ask_or_start(Wish { choice, wall }, cx);
        }
    }

    /// Asks the other window for the game, for `fetch`.
    pub(super) fn bring_it_here(&mut self, fetch: Fetch, cx: &mut Cx<Rubble>) {
        self.fetches = Some(fetch);
        cx.send(&self.book, BookCommand::BringItHere);
    }

    /// What the page's prominent button does.
    pub(super) fn onward(&mut self, cx: &mut Cx<Rubble>) {
        let elsewhere = self.book.get().is_elsewhere();
        if let Some(asked) = elsewhere {
            if !asked {
                self.bring_it_here(Fetch::GoOn, cx);
            }
            return;
        }
        match (self.page, &self.played) {
            (Page::Home, _) if self.book.get().under_way().is_some() => self.go_on(cx),
            (Page::Home, _) => {
                if let Some(wish) = self.wish(None, cx) {
                    self.ask_or_start(wish, cx);
                }
            }
            (Page::Field, Some(played)) if played.just_ended => {}
            (Page::Field, Some(played)) if played.is_trial && played.is_over() => self.leave(cx),
            (Page::Field, Some(played)) if played.is_over() => self.play_again(cx),
            (Page::Field, Some(played)) if played.is_covered() => self.go_on(cx),
            (Page::Field | Page::Builder, _) => {}
        }
    }

    /// Takes what counts in the game of `number`.
    pub(super) fn counts(
        &mut self,
        number: u64,
        seen: Arc<Seen>,
        loose: Option<u32>,
        cx: &mut Cx<Rubble>,
    ) {
        let Some(played) = self.played.as_mut().filter(|played| played.number == number) else {
            return;
        };
        let before = std::mem::replace(&mut played.seen, seen);
        played.moves = played.seen.status == Status::Playing && !played.paused;
        if let Some(words) = say::news(&before, &played.seen, loose) {
            cx.announce(words);
        }
        if !played.is_on() {
            (played.moves, played.just_ended) = (false, true);
        }
    }

    /// Takes the game of `number` as the loop has it.
    pub(super) fn stands(&mut self, number: u64, game: Arc<Game>, cx: &mut Cx<Rubble>) {
        let Some(played) = self.played.as_mut().filter(|played| played.number == number) else {
            self.stood(number, game, cx);
            return;
        };
        let came_now = played.kept.game.status() != game.status();
        played.take(game);
        if !played.is_on() && came_now {
            self.came_to_an_end(cx);
        } else if played.has_begun() && !played.is_trial {
            let kept = played.kept.clone();
            self.give(number, kept, cx);
        }
        if self.book.get().is_asked() {
            cx.send(&self.book, BookCommand::LetGo);
        }
    }

    /// Takes the game of `number`, whose view went meanwhile: the book has it
    /// to go on with, unless it never began or another one took its place.
    pub(super) fn stood(&mut self, number: u64, game: Arc<Game>, cx: &mut Cx<Rubble>) {
        if number != self.games || number == self.trial || game.seen().played_ms == 0 {
            return;
        }
        let wall = self.book.get().under_way().and_then(|kept| kept.wall.clone());
        self.give(number, Kept { game, wall }, cx);
    }

    /// Gives the book the game of `number` as it stands: its end once, what
    /// comes after a cleared level, or how far it got.
    fn give(&mut self, number: u64, kept: Kept, cx: &mut Cx<Rubble>) {
        let status = kept.game.status();
        if matches!(status, Status::Over(_)) {
            if std::mem::replace(&mut self.ended, number) != number {
                cx.send(&self.book, BookCommand::Ended(kept));
            }
            return;
        }
        if let Some(level) = kept.game.seen().level.filter(|_| status == Status::Cleared) {
            cx.send(&self.book, BookCommand::Cleared(Arc::clone(&kept.game)));
            let next = level.saturating_add(1).min(levels::COUNT);
            cx.send(&self.preferences, PreferencesCommand::Level(next));
        }
        cx.send(&self.book, BookCommand::Keep(kept));
    }

    /// Tells the book that a level or the game in the field is at its end.
    pub(super) fn came_to_an_end(&mut self, cx: &mut Cx<Rubble>) {
        let Some(played) = &mut self.played else { return };
        (played.moves, played.just_ended) = (false, true);
        if played.is_trial {
            return;
        }
        if played.is_over() {
            let lost = played.seen.status == Status::Over(Ending::NoLives);
            let quick = lost && played.seen.played_ms < ASKS_AFTER_MS;
            self.quick = if quick { self.quick.saturating_add(1) } else { 0 };
        }
        let (number, kept) = (played.number, played.kept.clone());
        self.give(number, kept, cx);
    }

    /// Asks whether a new game may take the place of the one under way.
    pub(super) fn question(&self) -> Dialog<AppCommand> {
        let (points, minutes) =
            self.is_lost().map_or((0, 0), |seen| (seen.score, seen.played_ms / ASKS_AFTER_MS));
        task_dialog(t!("replace-ask"))
            .content(t!("replace-ask-detail", points = points, minutes = minutes))
            .button(AppCommand::Replace)
            .on_cancel(AppCommand::KeepIt)
            .cancel_words(t!("replace-keep"))
            .cancel_by_default()
    }
}
