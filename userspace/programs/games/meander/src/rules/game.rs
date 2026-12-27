// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under way: turns, moves and what each move brings.

use std::time::Duration;

use dukui::Random;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::berry::{self, Golden};
use super::choice::{
    ALL_MAZES_POINTS, BERRY, GOLDEN_EVERY, GOLDEN_SECONDS, MAZE_BERRIES, MAZE_POINTS,
    ROUND_BERRIES, ROUNDS_TO_WIN,
};
use super::end::{self, MOVES_KEPT};
use super::snake::{MOST_TURNS, Segment, Snake};
use super::{
    Board, BoardSize, Cell, Choice, Direction, Edges, Ending, Help, Hit, Player, Speed, Tile,
};
use crate::mazes::{self, MazeError};

/// How long a night maze shows whole before it gets dark.
pub const GLIMPSE: Duration = Duration::from_secs(2);

/// How many days a garden of the day that was missed can still be played.
pub const MADE_UP_DAYS: u8 = 7;

/// The fewest and most stones of today's garden.
const STONES: (u32, u32) = (4, 9);

/// Where a game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// The snakes wait for the first turn.
    Waiting,
    /// The snakes move at each step.
    Playing,
    /// A maze is cleared; [`Game::go_on`] brings the next.
    Cleared,
    /// A round for two is over, won by this player or by neither;
    /// [`Game::go_on`] starts the next.
    RoundOver(Option<Player>),
    /// The game is over.
    Over(Ending),
}

/// What became of a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turned {
    /// The snake turns at its next move but one already waiting.
    Taken,
    /// The snake already goes that way.
    Same,
    /// Refused: a snake can't turn straight back.
    Back,
    /// Refused: two turns already wait.
    Full,
    /// Refused: no snake of this player can move in this game now.
    Still,
}

/// What happened in a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Every snake went on by a cell.
    Moved,
    /// A snake ate a berry.
    Ate {
        /// Whose head.
        player: Player,
        /// Where, which is where a flower opens.
        cell: Cell,
        /// Whether it was the golden one.
        golden: bool,
        /// The points it brought.
        points: u32,
    },
    /// A snake is longer.
    Grew {
        /// Which.
        player: Player,
        /// Its length.
        length: u32,
    },
    /// A berry came to lie.
    BerryCame(Cell),
    /// A golden berry came to lie.
    GoldenCame {
        /// Where.
        cell: Cell,
        /// The moves it stays.
        moves: u32,
    },
    /// The golden berry went uneaten.
    GoldenWent,
    /// The gates that waited for this many berries opened.
    Opened(u8),
    /// The maze is cleared.
    Cleared {
        /// Its number.
        maze: u8,
        /// The points for it.
        points: u32,
    },
    /// A try is lost, and the snake is at the start again.
    LostLife {
        /// What it ran into.
        hit: Hit,
        /// The tries left.
        left: u8,
    },
    /// A round for two is over.
    RoundOver(Option<Player>),
    /// The game is over.
    Ended(Ending),
    /// The next move would be a crash, and the snake holds for a second of
    /// moves, in which a turn saves it.
    Held,
}

/// The events of one move, in the order they happened.
pub type Events = Vec<Event>;

/// A game under way, which serde keeps whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Game {
    pub(super) choice: Choice,
    pub(super) board: Board,
    /// One snake, or two for two players.
    pub(super) snakes: Vec<Snake>,
    pub(super) random: Random,
    pub(super) status: Status,
    pub(super) berry: Option<Cell>,
    pub(super) golden: Option<Golden>,
    /// Where berries were eaten, each cell once.
    pub(super) flowers: Vec<Cell>,
    pub(super) score: u32,
    pub(super) berries: u32,
    pub(super) golden_eaten: u32,
    /// The maze at hand, from 1; 0 outside the mazes.
    pub(super) maze: u8,
    pub(super) tries: u8,
    /// The rounds each of two players has won.
    pub(super) rounds: [u8; 2],
    /// The time the moves took, in microseconds.
    pub(super) played: u64,
    /// Whether a night maze still shows whole.
    pub(super) glimpse: bool,
    pub(super) help: Help,
    /// Whether the game ever had help.
    pub(super) helped: bool,
    /// The moves the snake still holds before a crash, while it does.
    pub(super) held: Option<u32>,
}

impl Game {
    /// A new game of `choice` whose berries follow from `seed`; today's
    /// garden follows from its day alone. A game for two takes no help.
    ///
    /// # Errors
    ///
    /// A maze that is not there or can't be read.
    pub fn new(choice: Choice, help: Help, seed: u64) -> Result<Game, MazeError> {
        let mut random = match choice {
            Choice::Today { day } => Random::for_day(day, "meander"),
            _ => Random::from_seed(seed),
        };
        let (board, snakes, maze) = match choice {
            Choice::Maze { number, .. } => {
                let maze = mazes::maze(number)?;
                let snake = Snake::new(&maze.board, maze.start, maze.heading);
                (maze.board, vec![snake], number)
            }
            Choice::Two => {
                let (board, snakes) = for_two();
                (board, snakes, 0)
            }
            Choice::Classic { size, edges, .. } => {
                let (columns, rows) = size.cells();
                let board = Board::open(columns, rows, edges == Edges::WrapAround);
                let snake = in_the_middle(&board);
                (board, vec![snake], 0)
            }
            Choice::Today { .. } => {
                let (columns, rows) = BoardSize::Medium.cells();
                let mut board = Board::open(columns, rows, false);
                let snake = in_the_middle(&board);
                set_stones(&mut board, &snake, &mut random);
                (board, vec![snake], 0)
            }
        };
        let mut game = Game {
            choice,
            board,
            snakes,
            random,
            status: Status::Waiting,
            berry: None,
            golden: None,
            flowers: Vec::new(),
            score: 0,
            berries: 0,
            golden_eaten: 0,
            maze,
            tries: Help::default().tries,
            rounds: [0; 2],
            played: 0,
            glimpse: mazes::is_night(maze),
            help: Help::default(),
            helped: false,
            held: None,
        };
        game.set_help(help);
        game.berry = berry::place(&game.board, &game.snakes, None, &mut game.random);
        Ok(game)
    }

    /// The way to play that was chosen.
    #[must_use]
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// Where the game stands.
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The help the game is played with now.
    #[must_use]
    pub fn help(&self) -> Help {
        self.help
    }

    /// Changes the help of a game under way. Tries that are added or taken
    /// away count for the maze at hand too. A game that had help once stays
    /// marked. A game for two takes no help, and neither does one that is
    /// over.
    pub fn set_help(&mut self, help: Help) {
        if self.choice == Choice::Two || matches!(self.status, Status::Over(_)) {
            return;
        }
        let help = help.within_bounds();
        if self.tries > 0 {
            let tries = (self.tries + help.tries).saturating_sub(self.help.tries);
            self.tries = tries.max(1);
        }
        self.help = help;
        self.helped |= help.is_help();
        if !help.stop_before_crash {
            self.held = None;
        }
        self.board.wraps = self.wraps();
    }

    /// Marks the game as played with help for a move that was not the
    /// person's own, such as an AI client's.
    pub fn mark_helped(&mut self) {
        self.helped = true;
    }

    /// Whether the sides of the board at hand lead round.
    fn wraps(&self) -> bool {
        self.help.no_edges
            || matches!(self.choice, Choice::Classic { edges: Edges::WrapAround, .. })
    }

    /// How fast the snakes are now, in moves a second as a fixed-point number
    /// with 8 bits of fraction: the next step is due `256 / n` seconds on.
    #[must_use]
    pub fn moves_a_second(&self) -> u32 {
        let speed = match self.choice {
            Choice::Classic { speed, .. } | Choice::Maze { speed, .. } => speed,
            Choice::Today { .. } | Choice::Two => Speed::Normal,
        };
        let eaten = self.snakes.iter().map(|snake| snake.eaten).max().unwrap_or(0);
        (speed.moves(eaten) << 8) * u32::from(self.help.speed) / 100
    }

    /// Turns `player`'s snake to `way` at its next move, after a turn that
    /// already waits. The first turn starts a waiting game.
    pub fn turn(&mut self, player: Player, way: Direction) -> Turned {
        if !matches!(self.status, Status::Waiting | Status::Playing) {
            return Turned::Still;
        }
        let waiting = self.status == Status::Waiting;
        let Some(snake) = self.snakes.get_mut(player as usize) else { return Turned::Still };
        // A turn of a snake that holds takes the place of those that wait,
        // one of which would end it.
        let waits = snake.turns.back().copied().filter(|_| self.held.is_none());
        let heading = waits.unwrap_or(snake.head().heading);
        if way == heading.back() {
            return Turned::Back;
        }
        if self.held.is_some() {
            snake.turns.clear();
        }
        if way != heading {
            if snake.turns.len() >= MOST_TURNS {
                return Turned::Full;
            }
            snake.turns.push_back(way);
        }
        self.status = Status::Playing;
        self.glimpse = false;
        if way == heading && !waiting { Turned::Same } else { Turned::Taken }
    }

    /// Whether a night maze still shows whole, as it does before its first
    /// turn until [`Game::darken`].
    #[must_use]
    pub fn shows_whole(&self) -> bool {
        self.glimpse
    }

    /// Ends the look at a night maze that its start gives.
    pub fn darken(&mut self) {
        self.glimpse = false;
    }

    /// Moves every snake once, and says what happened. Nothing happens while
    /// the game waits or stands still.
    pub fn step(&mut self) -> Events {
        let mut events = Events::new();
        if self.status != Status::Playing {
            return events;
        }
        self.played = self.played.saturating_add(256_000_000 / u64::from(self.moves_a_second()));
        let moves: Vec<Result<Segment, Hit>> =
            self.snakes.iter().map(|s| self.head_to(s)).collect();
        let hits = self.hits(&moves);
        let crashes = hits.iter().any(Option::is_some);
        if crashes && self.holds(&mut events) {
            return events;
        }
        self.held = None;
        if let Some(golden) = &mut self.golden {
            golden.left = golden.left.saturating_sub(1);
        }
        if crashes {
            self.crashed(&hits, &mut events);
            return events;
        }
        events.push(Event::Moved);
        for (number, head) in moves.into_iter().flatten().enumerate() {
            self.advance(number, head, &mut events);
        }
        if self.golden.is_some_and(|golden| golden.left == 0) {
            self.golden = None;
            events.push(Event::GoldenWent);
        }
        if self.status == Status::Playing && self.berry.is_none() {
            self.next_berry(&mut events);
        }
        events
    }

    /// Whether the snake holds instead of crashing at this move.
    fn holds(&mut self, events: &mut Events) -> bool {
        if !self.help.stop_before_crash {
            return false;
        }
        match self.held {
            None => {
                self.held = Some(self.moves_a_second().div_ceil(256) - 1);
                events.push(Event::Held);
                true
            }
            Some(0) => false,
            Some(left) => {
                self.held = Some(left - 1);
                true
            }
        }
    }

    /// Goes on from a cleared maze to the next, or from a round for two to
    /// the next, and answers whether there was something to go on from.
    ///
    /// # Errors
    ///
    /// A maze that can't be read.
    pub fn go_on(&mut self) -> Result<bool, MazeError> {
        match self.status {
            Status::Cleared => {
                let maze = mazes::maze(self.maze + 1)?;
                self.snakes = vec![Snake::new(&maze.board, maze.start, maze.heading)];
                self.board = maze.board;
                self.maze += 1;
                self.tries = self.help.tries;
                self.board.wraps = self.wraps();
                self.glimpse = mazes::is_night(self.maze);
            }
            Status::RoundOver(_) if self.choice == Choice::Two => {
                (self.board, self.snakes) = for_two();
            }
            _ => return Ok(false),
        }
        self.status = Status::Waiting;
        self.flowers.clear();
        self.berry = berry::place(&self.board, &self.snakes, None, &mut self.random);
        Ok(true)
    }

    /// Where `snake`'s head goes at this move, or what it hits of the board.
    fn head_to(&self, snake: &Snake) -> Result<Segment, Hit> {
        let head = snake.head();
        let way = if self.board.tile(head.cell).holds_course() {
            head.heading
        } else {
            snake.turns.front().copied().unwrap_or(head.heading)
        };
        let cell = self.board.go(head.cell, way, snake.eaten)?;
        Ok(Segment { cell, heading: way, under: self.board.tile(cell).under(way) })
    }

    /// What each snake hits, all moving at once.
    fn hits(&self, moves: &[Result<Segment, Hit>]) -> Vec<Option<Hit>> {
        let grows: Vec<bool> =
            moves.iter().map(|head| head.is_ok_and(|head| Some(head.cell) == self.berry)).collect();
        let same = |a: Segment, b: Segment| a.cell == b.cell && a.under == b.under;
        let hit = |number: usize, head: Segment| {
            let index = self.board.index(head.cell);
            for (other, snake) in self.snakes.iter().enumerate() {
                let lies = snake.lies_on(&self.board, index, head.under, !grows[other]);
                let meets = other != number && moves[other].is_ok_and(|to| same(head, to));
                if lies || meets {
                    return Some(if other == number { Hit::Itself } else { Hit::Other });
                }
            }
            None
        };
        moves
            .iter()
            .enumerate()
            .map(|(number, head)| match head {
                Ok(head) => hit(number, *head),
                Err(hit) => Some(*hit),
            })
            .collect()
    }

    fn crashed(&mut self, hits: &[Option<Hit>], events: &mut Events) {
        if self.choice == Choice::Two {
            let winner = match hits {
                [None, Some(_)] => Some(Player::Leaf),
                [Some(_), None] => Some(Player::River),
                _ => None,
            };
            self.round_over(winner, events);
            return;
        }
        let Some(hit) = hits[0] else { return };
        if self.maze > 0 && self.tries > 1 {
            self.tries -= 1;
            self.start_again();
            events.push(Event::LostLife { hit, left: self.tries });
            return;
        }
        if self.maze > 0 {
            self.tries = 0;
        }
        let ending = Ending::Crashed(end::crash(&self.board, &self.snakes[0], hit));
        self.over(ending, events);
    }

    /// Puts the snake back at its maze's start after a lost try.
    fn start_again(&mut self) {
        // The maze was read when it came up.
        let Ok(maze) = mazes::maze(self.maze) else { return };
        let eaten = self.snakes[0].eaten;
        self.snakes[0] = Snake::new(&maze.board, maze.start, maze.heading);
        self.snakes[0].eaten = eaten;
        self.status = Status::Waiting;
        if self.berry.is_some_and(|berry| self.snakes[0].body.iter().any(|p| p.cell == berry)) {
            self.berry = berry::place(&self.board, &self.snakes, None, &mut self.random);
        }
    }

    /// Moves the snake of `number` to `head` and eats what lies there.
    fn advance(&mut self, number: usize, head: Segment, events: &mut Events) {
        let player = if number == 0 { Player::Leaf } else { Player::River };
        let ate = Some(head.cell) == self.berry;
        let snake = &mut self.snakes[number];
        if !self.board.tile(snake.head().cell).holds_course() {
            snake.turns.pop_front();
        }
        snake.body.push_front(head);
        let tail = if ate { None } else { snake.body.pop_back() };
        snake.left.push_back(tail);
        if snake.left.len() > MOVES_KEPT {
            snake.left.pop_front();
        }
        if let Some(golden) = self.golden.filter(|golden| golden.cell == head.cell) {
            let points = golden.worth();
            self.golden = None;
            self.golden_eaten = self.golden_eaten.saturating_add(1);
            self.score = self.score.saturating_add(points);
            self.flower(head.cell);
            events.push(Event::Ate { player, cell: head.cell, golden: true, points });
        }
        if ate {
            self.ate(number, player, head.cell, events);
        }
    }

    fn ate(&mut self, number: usize, player: Player, cell: Cell, events: &mut Events) {
        let snake = &mut self.snakes[number];
        snake.eaten += 1;
        let (eaten, length) = (snake.eaten, snake.body.len() as u32);
        let points = if self.choice == Choice::Two { 0 } else { BERRY };
        self.score = self.score.saturating_add(points);
        self.berries = self.berries.saturating_add(1);
        self.berry = None;
        self.flower(cell);
        events.push(Event::Ate { player, cell, golden: false, points });
        events.push(Event::Grew { player, length });
        match self.choice {
            Choice::Two => {
                if eaten >= ROUND_BERRIES {
                    self.round_over(Some(player), events);
                }
            }
            Choice::Maze { .. } => self.ate_in_maze(eaten, events),
            Choice::Classic { .. } | Choice::Today { .. } => {
                self.next_berry(events);
                if eaten % GOLDEN_EVERY == 0 && self.golden.is_none() {
                    self.next_golden(events);
                }
            }
        }
    }

    fn ate_in_maze(&mut self, eaten: u32, events: &mut Events) {
        if let Some(after) = self.board.tiles.iter().find_map(|tile| match tile {
            Tile::Gate(after) if u32::from(*after) == eaten => Some(*after),
            _ => None,
        }) {
            events.push(Event::Opened(after));
        }
        if eaten < MAZE_BERRIES {
            return;
        }
        let points = MAZE_POINTS * u32::from(self.maze);
        self.score = self.score.saturating_add(points);
        events.push(Event::Cleared { maze: self.maze, points });
        if self.maze < mazes::COUNT {
            self.status = Status::Cleared;
            return;
        }
        if matches!(self.choice, Choice::Maze { number: 1, .. }) {
            self.score = self.score.saturating_add(ALL_MAZES_POINTS);
        }
        self.over(Ending::AllMazes, events);
    }

    /// Lays the next berry, and ends a game whose garden is full.
    fn next_berry(&mut self, events: &mut Events) {
        self.berry = berry::place(&self.board, &self.snakes, self.golden, &mut self.random);
        if let Some(cell) = self.berry {
            events.push(Event::BerryCame(cell));
        } else if self.golden.is_none() && berry::none_left(&self.board, &self.snakes, None) {
            self.over(Ending::Filled, events);
        }
    }

    fn next_golden(&mut self, events: &mut Events) {
        let moves = (GOLDEN_SECONDS * self.moves_a_second()) >> 8;
        let cell =
            berry::place_golden(&self.board, &self.snakes, self.berry, moves, &mut self.random);
        if let Some(cell) = cell {
            self.golden = Some(Golden { cell, left: moves, of: moves });
            events.push(Event::GoldenCame { cell, moves });
        }
    }

    fn flower(&mut self, cell: Cell) {
        if !self.flowers.contains(&cell) {
            self.flowers.push(cell);
        }
    }

    fn round_over(&mut self, winner: Option<Player>, events: &mut Events) {
        events.push(Event::RoundOver(winner));
        self.status = Status::RoundOver(winner);
        if let Some(player) = winner {
            self.rounds[player as usize] += 1;
            if self.rounds[player as usize] >= ROUNDS_TO_WIN {
                self.over(Ending::Won(player), events);
            }
        }
    }

    fn over(&mut self, ending: Ending, events: &mut Events) {
        self.status = Status::Over(ending);
        events.push(Event::Ended(ending));
    }

    /// Whether a kept game is one that can be played: a file may have been
    /// edited.
    fn sound(&self) -> bool {
        let board = &self.board;
        let has = |cell: &Cell| board.has(*cell);
        let part = |part: &Segment| has(&part.cell);
        let (columns, rows) = match self.choice {
            Choice::Classic { size, .. } => size.cells(),
            _ => BoardSize::Medium.cells(),
        };
        let snakes = if self.choice == Choice::Two { 2 } else { 1 };
        (board.columns, board.rows) == (columns, rows)
            && board.len() == usize::from(columns) * usize::from(rows)
            && self.snakes.len() == snakes
            && self.snakes.iter().all(|snake| {
                (1..=board.len() * 2).contains(&snake.body.len())
                    && snake.body.iter().all(part)
                    && snake.turns.len() <= MOST_TURNS
                    && snake.left.len() <= MOVES_KEPT
                    // Taking the snake back must leave it a head.
                    && snake.left.iter().filter(|tail| tail.is_none()).count() < snake.body.len()
                    && snake.left.iter().flatten().all(part)
                    && snake.eaten <= board.len() as u32
            })
            && self.berry.iter().all(has)
            && self.golden.iter().all(|golden| has(&golden.cell) && golden.left <= golden.of)
            && self.flowers.len() <= board.len()
            && self.flowers.iter().all(has)
            && match self.choice {
                Choice::Maze { .. } => (1..=mazes::COUNT).contains(&self.maze),
                _ => self.maze == 0,
            }
            && match self.status {
                Status::Cleared => (1..mazes::COUNT).contains(&self.maze),
                Status::RoundOver(_) => self.choice == Choice::Two,
                Status::Waiting | Status::Playing | Status::Over(_) => true,
            }
            && self.tries <= *Help::TRIES.end()
            && self.help == self.help.within_bounds()
            && (self.helped || !self.help.is_help())
            && self.held.is_none_or(|left| left < 64)
            && self.rounds.iter().all(|&won| won <= ROUNDS_TO_WIN)
    }
}

impl Serialize for Game {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Game::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Game, D::Error> {
        let game = Game::deserialize(deserializer)?;
        if game.sound() { Ok(game) } else { Err(D::Error::custom("not a game of Meander")) }
    }
}

/// A snake left of the middle, going right.
fn in_the_middle(board: &Board) -> Snake {
    let head = Cell { x: board.columns / 2 - 4, y: board.rows / 2 };
    Snake::new(board, head, Direction::Right)
}

/// The board and the snakes of a round for two: Leaf starts at the left, a
/// third of the way down, and River at the right, a third of the way up.
fn for_two() -> (Board, Vec<Snake>) {
    let (columns, rows) = BoardSize::Medium.cells();
    let board = Board::open(columns, rows, false);
    let leaf = Cell { x: 5, y: rows / 3 };
    let river = Cell { x: columns - 6, y: rows - 1 - rows / 3 };
    let snakes = vec![
        Snake::new(&board, leaf, Direction::Right),
        Snake::new(&board, river, Direction::Left),
    ];
    (board, snakes)
}

/// Sets today's stones. Each keeps two cells of grass from the sides and from
/// the other stones, so none shuts a way or makes a dead end, and none lies
/// in the snake's row, where it starts.
fn set_stones(board: &mut Board, snake: &Snake, random: &mut Random) {
    let count = STONES.0 + random.below(STONES.1 - STONES.0 + 1);
    let row = snake.head().cell.y;
    let mut stones: Vec<Cell> = Vec::new();
    for _ in 0..count {
        let cells: Vec<Cell> = board
            .cells()
            .filter(|cell| {
                (2..board.columns - 2).contains(&cell.x)
                    && (2..board.rows - 2).contains(&cell.y)
                    && cell.y.abs_diff(row) > 1
                    && stones
                        .iter()
                        .all(|stone| cell.x.abs_diff(stone.x).max(cell.y.abs_diff(stone.y)) > 2)
            })
            .collect();
        if let Some(&cell) = random.pick(&cells) {
            let index = board.index(cell);
            board.tiles[index] = Tile::Stone;
            stones.push(cell);
        }
    }
}
