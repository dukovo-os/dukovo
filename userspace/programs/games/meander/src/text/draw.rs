// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Each page of the terminal game on a [`Screen`].

use dukui::Choices;
use dukui::{Text, t};

use super::app::{App, Button, Page, Row};
use super::screen::{Paint, Screen, wrap};
use crate::kept::Place;
use crate::mazes;
use crate::preferences::Mode;
use crate::rules::seen::{Part, Seen};
use crate::rules::{BoardSize, Cell, Choice, Direction, Edges, Game, Player, Speed, Status, Tile};
use crate::say;

/// The column the pages of words begin at.
const MARGIN: u16 = 2;

impl App {
    /// The page at hand, as large as the terminal.
    #[must_use]
    pub fn draw(&self) -> Screen {
        let mut screen = Screen::new(self.size.0, self.size.1);
        if !self.folder.is_here() {
            self.draw_elsewhere(&mut screen);
        } else if self.too_small() {
            self.draw_too_small(&mut screen);
        } else if self.giving_up.is_some() {
            let lines = [
                (self.text(t!("term-give-up")), Paint::Bold),
                (self.text(t!("term-give-up-keys")), Paint::Plain),
            ];
            let rows = screen.size().1;
            plate(&mut screen, rows, &lines);
        } else {
            match self.page {
                Page::Home => self.draw_home(&mut screen),
                Page::Play => self.draw_play(&mut screen),
                Page::Mazes(at) => self.draw_mazes(&mut screen, at),
                Page::Today(back) => self.draw_today(&mut screen, back),
                Page::Statistics(top) => self.draw_statistics(&mut screen, top),
                Page::Keys(_) => self.draw_keys(&mut screen),
            }
        }
        if let Some(notice) = &self.notice {
            for (row, line) in (0..).zip(wrap(notice, usize::from(self.size.0))) {
                screen.write(0, row, &line, Paint::Bold);
            }
        }
        screen
    }

    fn text(&self, text: Text) -> String {
        self.words.format_plain(&text)
    }

    fn number(&self, number: u32) -> String {
        // Written as the person's language writes numbers.
        self.text(t!("term-number", number = number))
    }

    /// Writes `text` on row `y` from the margin.
    fn line(&self, screen: &mut Screen, y: u16, text: Text, paint: Paint) {
        screen.write(MARGIN, y, &self.text(text), paint);
    }

    fn draw_elsewhere(&self, screen: &mut Screen) {
        let Some((place, asked)) = Place::Terminal.elsewhere(&self.folder) else { return };
        let title = match place {
            Place::Window => t!("term-elsewhere-window"),
            Place::Terminal => t!("term-elsewhere-terminal"),
        };
        self.line(screen, 2, title, Paint::Bold);
        self.line(screen, 3, t!("term-elsewhere-why"), Paint::Plain);
        let keys = if asked { t!("term-asking") } else { t!("term-elsewhere-keys") };
        self.line(screen, 5, keys, Paint::Plain);
    }

    fn draw_too_small(&self, screen: &mut Screen) {
        let (columns, rows) = self.needs();
        let told = [
            self.text(t!("term-small-window", columns = columns, rows = rows)),
            self.text(t!("term-small-window-now", columns = self.size.0, rows = self.size.1)),
        ];
        let width = usize::from(self.size.0.max(1));
        let lines = told.iter().flat_map(|line| wrap(line, width));
        for (row, line) in (0..).zip(lines) {
            screen.write(0, row, &line, Paint::Plain);
        }
    }

    fn draw_home(&self, screen: &mut Screen) {
        self.line(screen, 1, t!("app-name"), Paint::Bold);
        self.line(screen, 2, t!("motto"), Paint::Plain);
        let chosen = &self.preferences;
        let mut y = 4;
        for (at, row) in self.rows().into_iter().enumerate() {
            let focus = at == self.row;
            let (label, options): (Text, Vec<(Text, bool)>) = match row {
                Row::Play => (
                    t!("term-play"),
                    vec![
                        (t!("mode-classic"), chosen.mode == Mode::Classic),
                        (t!("mode-mazes"), chosen.mode == Mode::Mazes),
                        (t!("mode-today"), chosen.mode == Mode::Today),
                        (t!("mode-two"), chosen.mode == Mode::Two),
                    ],
                ),
                Row::Speed => (
                    t!("preferences-speed"),
                    [Speed::Relaxed, Speed::Normal, Speed::Fast]
                        .map(|speed| (speed.label(), chosen.speed == speed))
                        .into(),
                ),
                Row::Edges => (
                    t!("preferences-edges"),
                    [Edges::Walls, Edges::WrapAround]
                        .map(|edges| (edges.label(), chosen.edges == edges))
                        .into(),
                ),
                Row::Garden => (
                    t!("preferences-size"),
                    [BoardSize::Small, BoardSize::Medium, BoardSize::Large]
                        .map(|size| (size.label(), chosen.size == size))
                        .into(),
                ),
                Row::Buttons => {
                    y = self.draw_best(screen, y + 1) + 1;
                    self.draw_buttons(screen, y, focus);
                    y += 1;
                    continue;
                }
            };
            if focus {
                screen.write(0, y, ">", Paint::Bold);
            }
            screen.write(MARGIN, y, &self.text(label), Paint::Plain);
            let mut x = MARGIN + 7;
            for (name, on) in options {
                let name = self.text(name);
                let (name, paint) = if on {
                    (format!("[{name}]"), Paint::Bold)
                } else {
                    (format!(" {name} "), Paint::Plain)
                };
                x = screen.write(x, y, &name, paint);
            }
            y += 1;
        }
        self.line(screen, y + 1, t!("term-home-keys"), Paint::Plain);
        self.line(screen, y + 2, t!("term-home-keys-2"), Paint::Plain);
    }

    /// The line under the choices, and the row after it.
    fn draw_best(&self, screen: &mut Screen, y: u16) -> u16 {
        let chosen = &self.preferences;
        let line = match chosen.mode {
            Mode::Classic => {
                let best = self.results.classic_best(chosen.size, chosen.edges, chosen.speed);
                best.first().map(|best| t!("term-best-for", points = best.points))
            }
            Mode::Mazes => Some(self.results.maze_best(chosen.speed))
                .filter(|&points| points > 0)
                .map(|points| t!("term-best-for", points = points)),
            Mode::Today => None,
            Mode::Two => {
                let [leaf, river] = self.evening;
                Some(t!("term-evening", leaf = leaf, river = river))
            }
        };
        let Some(line) = line else { return y };
        self.line(screen, y, line, Paint::Plain);
        y + 1
    }

    fn draw_buttons(&self, screen: &mut Screen, y: u16, focus: bool) {
        let buttons = self.buttons();
        let at = self.button.min(buttons.len() - 1);
        if focus {
            screen.write(0, y, ">", Paint::Bold);
        }
        let mut x = MARGIN;
        for (number, button) in buttons.into_iter().enumerate() {
            let name = match button {
                Button::GoOn => {
                    let points = self.under_way().map_or(0, |game| game.seen().score);
                    t!("term-go-on", points = points)
                }
                Button::New => t!("term-new"),
                Button::Quit => t!("term-quit"),
            };
            let name = self.text(name);
            let (name, paint) = if focus && number == at {
                (format!("[{name}]"), Paint::Button)
            } else {
                (format!(" {name} "), Paint::Plain)
            };
            x = screen.write(x, y, &name, paint) + 2;
        }
    }

    fn draw_mazes(&self, screen: &mut Screen, chosen: u8) {
        self.line(screen, 1, t!("mode-mazes"), Paint::Bold);
        for number in 1..=mazes::COUNT {
            // The files are part of the program, and a test reads each.
            let Ok(maze) = mazes::maze(number) else { continue };
            let column = u16::from((number - 1) / 10);
            let (x, y) = (MARGIN + column * 27, 3 + u16::from((number - 1) % 10));
            let cleared = self.results.cleared.iter().any(|cleared| cleared.0 == number);
            let mark = if cleared { '*' } else { ' ' };
            let name = format!("{number:>2} {}{mark}", maze.name);
            let paint = if number == chosen {
                Paint::Button
            } else if number > self.results.reached {
                Paint::Dim
            } else {
                Paint::Plain
            };
            let name =
                if number > self.results.reached { format!("{number:>2} –") } else { name };
            screen.write(x, y, &name, paint);
            if number == chosen {
                screen.write(x - 1, y, ">", Paint::Bold);
            }
        }
        self.line(screen, 15, t!("term-mazes-keys"), Paint::Plain);
    }

    fn draw_today(&self, screen: &mut Screen, back: u8) {
        let day = self.today.plus_days(-i64::from(back));
        self.line(screen, 1, t!("mode-today"), Paint::Bold);
        screen.write(MARGIN, 3, &day.to_string(), Paint::Bold);
        self.line(screen, 4, t!("term-today-stones"), Paint::Plain);
        match self.results.day(day) {
            Some(kept) => {
                self.line(screen, 6, t!("term-today-first", points = kept.first), Paint::Plain);
                if let Some(best) = kept.best {
                    self.line(screen, 7, t!("term-today-best", points = best), Paint::Plain);
                }
            }
            None => self.line(screen, 6, t!("term-today-new"), Paint::Plain),
        }
        self.line(screen, 9, t!("term-today-keys"), Paint::Plain);
    }

    /// The statistics without their places on a screen.
    pub(super) fn statistics_lines(&self) -> Vec<String> {
        self.statistics().into_iter().map(|line| line.0).filter(|line| !line.is_empty()).collect()
    }

    fn statistics(&self) -> Vec<(String, Paint)> {
        let results = &self.results;
        let counts = results.unaided;
        let minutes = counts.played_ms / 60_000;
        let plain = |text: Text| (self.text(text), Paint::Plain);
        let row = |name: Text, points: u32| {
            (format!("{:<44}{:>8}", self.text(name), self.number(points)), Paint::Plain)
        };
        let mut lines = vec![
            plain(t!(
                "term-counted",
                games = counts.games,
                berries = counts.berries,
                golden = counts.golden
            )),
            plain(t!("term-counted-more", longest = counts.longest, minutes = minutes)),
            plain(t!("term-with-help", games = results.helped.games)),
            plain(t!("term-row-reached", maze = results.reached, cleared = results.cleared.len())),
            (String::new(), Paint::Plain),
        ];
        for list in &results.classic {
            let name = t!(
                "term-row-classic",
                speed = list.speed.label(),
                edges = list.edges.label(),
                size = list.size.label()
            );
            lines.extend(list.best.first().map(|best| row(name, best.points)));
        }
        for &(speed, points) in &results.maze_best {
            lines.push(row(t!("term-row-maze", speed = speed.label()), points));
        }
        lines.push((String::new(), Paint::Plain));
        lines.push((self.text(t!("term-last")), Paint::Bold));
        for played in &results.last {
            let way = match played.choice {
                Choice::Classic { .. } => t!("mode-classic"),
                Choice::Maze { .. } => t!("mode-mazes"),
                Choice::Today { .. } => t!("mode-today"),
                Choice::Two => t!("mode-two"),
            };
            let helped = if played.helped { self.text(t!("term-helped")) } else { String::new() };
            let line = format!(
                "{}  {:<16}{:>8}  {helped}",
                played.day,
                self.text(way),
                self.number(played.points)
            );
            lines.push((line, Paint::Plain));
        }
        lines
    }

    fn room_for_statistics(&self) -> u16 {
        self.size.1.saturating_sub(6)
    }

    /// How far the statistics scroll: until their last line shows.
    pub(super) fn last_top(&self) -> u16 {
        (self.statistics().len() as u16).saturating_sub(self.room_for_statistics())
    }

    fn draw_statistics(&self, screen: &mut Screen, top: u16) {
        self.line(screen, 1, t!("statistics-title"), Paint::Bold);
        let lines = self.statistics();
        let room = usize::from(self.room_for_statistics());
        let top = usize::from(top.min(self.last_top()));
        for (y, (line, paint)) in (3..).zip(lines.iter().skip(top).take(room)) {
            screen.write(MARGIN, y, line, *paint);
        }
        self.line(screen, self.size.1.saturating_sub(2), t!("term-scroll-keys"), Paint::Plain);
    }

    fn draw_keys(&self, screen: &mut Screen) {
        self.line(screen, 1, t!("term-keys"), Paint::Bold);
        let lines = [
            t!("term-keys-turn"),
            t!("term-keys-pause"),
            t!("term-keys-where"),
            t!("term-keys-enter"),
            t!("term-keys-escape"),
            t!("term-keys-two"),
            t!("term-keys-quit"),
        ];
        for (y, line) in (3..).zip(lines) {
            self.line(screen, y, line, Paint::Plain);
        }
        self.line(screen, 11, t!("term-back-keys"), Paint::Plain);
    }

    fn draw_play(&self, screen: &mut Screen) {
        let Some(game) = &self.game else { return };
        let seen = game.seen();
        let width = u16::from(seen.columns) * 2 + 2;
        let rows = u16::from(seen.rows);
        // Centered when there is room, the strip and the foot with it.
        let block = width.max(58);
        let left = (self.size.0.saturating_sub(block)) / 2;
        let x = left + (block - width) / 2;
        self.draw_strip(screen, game, &seen, left, block);
        draw_board(screen, &seen, x, 1);
        let foot = rows + 3;
        if let Some(said) = &self.said {
            // Over the lower wall and the foot, where no snake is.
            let lines = wrap(said, usize::from(block) - 2);
            let first = foot + 1 - (lines.len() as u16).clamp(1, 2);
            for (y, line) in (first..).zip(lines.iter().take(2)) {
                let line = format!("{line:<width$}", width = usize::from(block) - 1);
                screen.write(left + 1, y, &line, Paint::Bold);
            }
        } else {
            let keys = if game.choice() == Choice::Two {
                t!("term-play-keys-two")
            } else {
                t!("term-play-keys")
            };
            screen.write(left + 1, foot, &self.text(keys), Paint::Plain);
        }
        self.draw_over(screen, &seen);
    }

    fn draw_strip(&self, screen: &mut Screen, game: &Game, seen: &Seen, left: u16, width: u16) {
        let mut x = left + 1;
        let choice = game.choice();
        if let [leaf, river] = &seen.snakes[..] {
            let wanted = seen.wanted.unwrap_or_default();
            let score =
                t!("term-strip-two", leaf = leaf.eaten, river = river.eaten, wanted = wanted);
            x = screen.write(x, 0, &self.text(score), Paint::Bold);
            let rounds = t!("term-strip-rounds", leaf = leaf.rounds, river = river.rounds);
            screen.write(x + 3, 0, &self.text(rounds), Paint::Plain);
            return;
        }
        let best = self.results.best_with(choice, seen);
        let length = seen.snakes[0].parts.len() as u32;
        let figures = [(t!("score"), seen.score), (t!("best"), best), (t!("length"), length)];
        for (name, figure) in figures {
            x = screen.write(x, 0, &self.text(name), Paint::Bold) + 1;
            x = screen.write(x, 0, &self.number(figure), Paint::Plain) + 2;
        }
        let kind = match (choice, seen.maze) {
            (Choice::Classic { edges, speed, .. }, _) => {
                [t!("mode-classic"), speed.label(), edges.label()]
                    .map(|name| self.text(name))
                    .join(" · ")
            }
            (_, Some(maze)) => self.text(t!(
                "term-strip-maze",
                maze = maze.number,
                tries = maze.tries,
                eaten = seen.snakes[0].eaten,
                wanted = seen.wanted.unwrap_or_default()
            )),
            _ => self.text(t!("mode-today")),
        };
        // Right of the figures, past a narrow board if the terminal is wider:
        // all of it, else the mark of help alone.
        let mark = seen.helped.then(|| self.text(t!("term-helped")));
        let all = mark.iter().cloned().chain([kind]).collect::<Vec<_>>().join(" · ");
        let fits = |right: u16, line: &String| {
            let at = right.checked_sub(line.chars().count() as u16)?;
            (at >= x).then_some((at, line.clone()))
        };
        let (board, wider) = (left + width - 1, self.size.0.saturating_sub(1).min(left + 71));
        let found = fits(board, &all)
            .or_else(|| fits(wider, &all))
            .or_else(|| mark.as_ref().and_then(|mark| fits(board, mark)));
        if let Some((at, line)) = found {
            screen.write(at, 0, &line, Paint::Plain);
        }
    }

    /// The plate over the board: paused, or how it ended.
    fn draw_over(&self, screen: &mut Screen, seen: &Seen) {
        let plain = |text: Text| (self.text(text), Paint::Plain);
        let title = |text: Text| (self.text(text), Paint::Bold);
        // The strip, the garden in its frame and the keys.
        let rows = u16::from(seen.rows) + 4;
        let mut lines = match seen.status {
            Status::Over(_) if seen.snakes.len() > 1 => vec![title(t!("term-over"))],
            Status::Over(_) => {
                let best = self.recorded.best;
                let name = if best { t!("term-best-garden") } else { t!("term-over") };
                vec![title(name)]
            }
            Status::Cleared => vec![title(t!("term-cleared"))],
            Status::RoundOver(_) => vec![title(t!("term-round-over"))],
            Status::Playing | Status::Waiting if self.paused => {
                plate(screen, rows, &[title(t!("term-paused")), plain(t!("term-paused-keys"))]);
                return;
            }
            Status::Playing | Status::Waiting => return,
        };
        if let Some(line) = say::end_line(seen) {
            lines.extend(wrap(&self.text(line), 48).into_iter().map(|line| (line, Paint::Plain)));
        }
        match seen.status {
            Status::Over(_) if seen.snakes.len() == 1 => {
                lines.push(title(t!("term-end-score", points = seen.score)));
                if self.recorded.before > 0 {
                    lines.push(plain(t!("term-end-before", points = self.recorded.before)));
                }
                let (berries, golden) = (seen.berries, seen.golden_eaten);
                lines.push(plain(t!("term-end-berries", berries = berries, golden = golden)));
                let length = seen.snakes[0].parts.len();
                lines.push(plain(t!("term-end-length", length = length)));
                let seconds = seen.played_ms / 1000;
                let (minutes, seconds) = (seconds / 60, seconds % 60);
                lines.push(plain(t!("term-end-time", minutes = minutes, seconds = seconds)));
                lines.push(plain(t!("term-again-keys")));
            }
            Status::Over(_) => lines.push(plain(t!("term-again-keys"))),
            _ => lines.push(plain(t!("term-next-keys"))),
        }
        plate(screen, rows, &lines);
    }
}

/// A framed plate with `lines` in the middle of the first `rows` of the
/// screen.
fn plate(screen: &mut Screen, rows: u16, lines: &[(String, Paint)]) {
    let (columns, most) = screen.size();
    let rows = rows.min(most);
    let longest = lines.iter().map(|line| line.0.chars().count()).max().unwrap_or(0);
    let width = (longest as u16).saturating_add(4).min(columns);
    let x = (columns - width) / 2;
    let y = rows.saturating_sub(lines.len() as u16 + 2) / 2;
    let inner = usize::from(width.saturating_sub(2));
    let rule = "─".repeat(inner);
    screen.write(x, y, &format!("┌{rule}┐"), Paint::Plain);
    let mut row = y + 1;
    for (line, paint) in lines {
        screen.write(x, row, &format!("│{:inner$}│", ""), Paint::Plain);
        screen.write(x + 2, row, line, *paint);
        row += 1;
    }
    screen.write(x, row, &format!("└{rule}┘"), Paint::Plain);
}

/// The garden with its frame, its left upper corner at `x`, `y`: two
/// columns a cell, and shapes that tell each thing apart without color.
fn draw_board(screen: &mut Screen, seen: &Seen, x: u16, y: u16) {
    let (columns, rows) = (u16::from(seen.columns), u16::from(seen.rows));
    let inner = usize::from(columns) * 2;
    // Sides that lead round are open in the frame.
    let (top, side) = if seen.wraps { ("╌", "╎") } else { ("─", "│") };
    screen.write(x, y, &format!("┌{}┐", top.repeat(inner)), Paint::Plain);
    screen.write(x, y + rows + 1, &format!("└{}┘", top.repeat(inner)), Paint::Plain);
    for row in 0..rows {
        screen.write(x, y + 1 + row, side, Paint::Plain);
        screen.write(x + columns * 2 + 1, y + 1 + row, side, Paint::Plain);
    }
    let mut cell = |at: Cell, glyphs: &str, paint| {
        screen.write(x + 1 + u16::from(at.x) * 2, y + 1 + u16::from(at.y), glyphs, paint);
    };
    let places = (0..seen.rows).flat_map(|y| (0..seen.columns).map(move |x| Cell { x, y }));
    for (at, tile) in places.zip(&seen.tiles) {
        let waits = || seen.gates.iter().find(|gate| gate.0 == at).map_or(0, |gate| gate.1);
        let (glyphs, paint) = match tile {
            None => ("░░".to_owned(), Paint::Dim),
            Some(Tile::Ground) => continue,
            Some(Tile::Hedge) => ("##".to_owned(), Paint::Leaf),
            Some(Tile::Stone) => ("<>".to_owned(), Paint::Plain),
            Some(Tile::Water) => ("~~".to_owned(), Paint::River),
            Some(Tile::Bridge(axis)) => {
                let along = *axis == Direction::Left.axis();
                (if along { "==" } else { "||" }.to_owned(), Paint::Gold)
            }
            Some(Tile::Gate(_)) => match waits() {
                0 => ("::".to_owned(), Paint::Dim),
                waits => (format!("[{}", waits % 10), Paint::Gold),
            },
            Some(Tile::Turnstile(way)) => (arrow(*way).repeat(2), Paint::Gold),
            Some(Tile::Lamp) => ("**".to_owned(), Paint::Gold),
        };
        cell(at, &glyphs, paint);
    }
    for &flower in &seen.flowers {
        cell(flower, ". ", Paint::Dim);
    }
    if let Some(berry) = seen.berry {
        cell(berry, "()", Paint::Berry);
    }
    if let Some(golden) = seen.golden {
        cell(golden.cell, "$$", Paint::Gold);
    }
    for snake in &seen.snakes {
        let (body, head, paint) = match snake.player {
            Player::Leaf => ("██", '●', Paint::Leaf),
            Player::River => ("▓▓", '○', Paint::River),
        };
        // A part under a bridge is hidden by it.
        let shown = |part: &&Part| !part.under;
        for (number, part) in snake.parts.iter().enumerate().rev().filter(|(_, p)| shown(p)) {
            if number == 0 {
                let glyphs = match part.heading {
                    Direction::Left => format!("<{head}"),
                    way => format!("{head}{}", arrow(way)),
                };
                cell(part.cell, &glyphs, Paint::Head);
            } else if number + 1 == snake.parts.len() {
                cell(part.cell, "▒▒", paint);
            } else {
                cell(part.cell, body, paint);
            }
        }
    }
}

fn arrow(way: Direction) -> &'static str {
    match way {
        Direction::Up => "^",
        Direction::Down => "v",
        Direction::Left => "<",
        Direction::Right => ">",
    }
}
