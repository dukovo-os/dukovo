// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game in lines, for a screen reader: each command is a line, and each
//! answer is sentences. The snake moves only when told to, so a game played
//! this way counts as played with help.

use dukui::{Text, t};

use super::app::App;
use crate::kept::Place;
use crate::preferences::Mode;
use crate::rules::{Choice, Direction, Event, Game, Player, Status};
use crate::say;

/// The most moves one line can ask for.
const MOST_MOVES: u32 = 40;

impl App {
    /// What is said at the start.
    #[must_use]
    pub fn greet(&mut self) -> Vec<String> {
        let mut said = vec![self.words.format_plain(&t!("term-plain-hello"))];
        said.extend(self.notice.take());
        if let Some((place, _)) = Place::Terminal.elsewhere(&self.folder) {
            said.push(self.words.format_plain(&elsewhere(place)));
        } else if let Some(game) = &self.game {
            said.push(say::sentences(&self.words, &say::status(&game.seen())));
        }
        said
    }

    /// Looks while no line comes whether the other place asked for the game or
    /// let it go, and says so.
    pub(super) fn look(&mut self) -> Option<String> {
        let was_elsewhere = !self.folder.is_here();
        self.second();
        let came = was_elsewhere && self.folder.is_here();
        let how = self.game.as_ref().filter(|_| came).map(|game| say::status(&game.seen()));
        self.notice.take().or_else(|| how.map(|how| say::sentences(&self.words, &how)))
    }

    /// Takes a line, and gives the lines of the answer and whether the game
    /// goes on.
    #[must_use]
    pub fn command(&mut self, line: &str) -> (Vec<String>, bool) {
        let line = line.trim().to_lowercase();
        if matches!(line.as_str(), "quit" | "q") {
            self.keep();
            return (vec![self.words.format_plain(&t!("term-plain-kept"))], false);
        }
        // The game may have been let go since the last line.
        self.second();
        if line == "go" && !self.folder.is_here() {
            self.take(true);
        }
        if let Some((place, asked)) = Place::Terminal.elsewhere(&self.folder) {
            let how = if asked { t!("term-asking") } else { elsewhere(place) };
            return (
                vec![self.notice.take().unwrap_or_else(|| self.words.format_plain(&how))],
                true,
            );
        }
        let mut said = self.answer(&line);
        said.extend(self.notice.take());
        (said, true)
    }

    fn answer(&mut self, line: &str) -> Vec<String> {
        let way = match line {
            "up" | "u" | "w" => Some(Direction::Up),
            "down" | "s" => Some(Direction::Down),
            "left" | "a" => Some(Direction::Left),
            "right" | "r" | "d" => Some(Direction::Right),
            _ => None,
        };
        if way.is_some() {
            return self.move_on(way, 1);
        }
        if line.is_empty() {
            return self.move_on(None, 1);
        }
        if let Ok(moves) = line.parse::<u32>() {
            return self.move_on(None, moves.min(MOST_MOVES));
        }
        if let Some(choice) = self.giving_up.take()
            && line == "yes"
        {
            self.begin(choice);
            return self.move_on(None, 0);
        }
        let texts = |texts: &[Text]| vec![say::sentences(&self.words, texts)];
        match line {
            "help" | "?" => {
                vec![
                    self.words.format_plain(&t!("term-plain-help")),
                    self.words.format_plain(&t!("term-plain-new")),
                ]
            }
            "where" | "l" => match &self.game {
                Some(game) => texts(&say::places(&game.seen())),
                None => texts(&[t!("term-plain-nothing")]),
            },
            "status" | "pause" => match &self.game {
                Some(game) => {
                    let told = say::status(&game.seen());
                    if line == "pause" {
                        self.keep();
                    }
                    vec![say::sentences(&self.words, &told)]
                }
                None => texts(&[t!("term-plain-nothing")]),
            },
            "statistics" => self.statistics_lines(),
            "new" => self.new_game(self.preferences.choice(self.today)),
            "new classic" => {
                self.preferences.mode = Mode::Classic;
                self.new_game(self.preferences.choice(self.today))
            }
            "new mazes" => {
                self.preferences.mode = Mode::Mazes;
                self.new_game(self.preferences.choice(self.today))
            }
            "new today" => {
                self.preferences.mode = Mode::Today;
                self.new_game(self.preferences.choice(self.today))
            }
            "go" => {
                if let Some(game) = &mut self.game
                    && let Err(error) = game.go_on()
                {
                    return vec![error.to_string()];
                }
                self.move_on(None, 0)
            }
            _ => texts(&[t!("term-plain-unknown")]),
        }
    }

    fn new_game(&mut self, choice: Choice) -> Vec<String> {
        // Two players need a board that moves by itself.
        let choice = if choice == Choice::Two {
            self.preferences.mode = Mode::Classic;
            self.preferences.choice(self.today)
        } else {
            choice
        };
        self.start(choice);
        if self.giving_up.is_some() {
            return vec![self.words.format_plain(&t!("term-plain-give-up"))];
        }
        self.move_on(None, 0)
    }

    /// Turns to `way`, moves up to `moves` times, and says what came of it.
    /// Stops at anything that happens.
    fn move_on(&mut self, way: Option<Direction>, moves: u32) -> Vec<String> {
        let Some(game) = &mut self.game else {
            return vec![self.words.format_plain(&t!("term-plain-nothing"))];
        };
        if moves > 0 && matches!(game.seen().status, Status::Waiting | Status::Playing) {
            game.mark_helped();
            let heading = game.seen().snakes[0].parts[0].heading;
            game.turn(Player::Leaf, way.unwrap_or(heading));
        }
        let mut happened = Vec::new();
        for _ in 0..moves {
            self.said = None;
            let events = self.step();
            for event in &events {
                if let Event::Ate { golden, .. } = *event {
                    let ate = if golden { t!("term-plain-golden") } else { t!("term-plain-ate") };
                    happened.push(self.words.format_plain(&ate));
                }
            }
            happened.extend(self.said.take());
            let stop = events.is_empty() || events.iter().any(|event| *event != Event::Moved);
            if stop {
                break;
            }
        }
        // Kept after every line: nothing tells a program in lines that its
        // terminal is closing.
        self.keep();
        happened.extend(self.notice.take());
        let Some(seen) = self.game.as_ref().map(Game::seen) else { return happened };
        let told = match seen.status {
            // A move says what is new; the start says it all.
            Status::Playing => {
                [say::berry(&seen), say::ahead(&seen)].into_iter().flatten().collect()
            }
            _ => say::status(&seen),
        };
        happened.push(say::sentences(&self.words, &told));
        happened
    }
}

fn elsewhere(place: Place) -> Text {
    match place {
        Place::Window => t!("term-elsewhere-window"),
        Place::Terminal => t!("term-elsewhere-terminal"),
    }
}
