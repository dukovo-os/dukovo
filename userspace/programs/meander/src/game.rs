// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander's rules: the board, the snake, the food and what a move does.
//!
//! A [`Game`] knows nothing of keys, clocks or screens. The caller turns
//! it with [`Game::turn`] and moves it with [`Game::step`], which says what
//! happened. [`crate::play`] decides when a move is due and what a crash,
//! a cleared level or a full board leads to. When a game plays wrong, the
//! tests at the bottom of this file are the quickest way to reproduce the
//! rule in question.

use std::collections::VecDeque;
use std::num::NonZeroU32;

use game_kit::random::Random;
use serde::{Deserialize, Serialize};

use crate::mazes;

/// How long the snake is at the start of a game and of each try.
pub const START_LENGTH: usize = 4;

/// What one food is worth.
pub const FOOD_POINTS: u32 = 10;

/// How many food raise the speed one step in Classic.
pub const CLASSIC_FOOD_PER_STEP: u32 = 5;

/// How many food raise the speed one step in a maze.
pub const MAZE_FOOD_PER_STEP: u32 = 4;

/// How many food clear a maze level.
pub const MAZE_FOOD_TO_CLEAR: u32 = 12;

/// How many turns wait for the next moves.
const MOST_QUEUED_TURNS: usize = 2;

/// A cell of the board, counted from the top left corner.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Cell {
    /// The column.
    pub x: i32,
    /// The row.
    pub y: i32,
}

/// A way the snake can head.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Toward the top row.
    Up,
    /// Toward the bottom row.
    Down,
    /// Toward the first column.
    Left,
    /// Toward the last column.
    Right,
}

impl Direction {
    /// The way that turns the snake back onto itself.
    #[must_use]
    pub const fn opposite(self) -> Direction {
        match self {
            Direction::Up => Direction::Down,
            Direction::Down => Direction::Up,
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
        }
    }

    /// How far a step in this direction moves across and down.
    #[must_use]
    pub const fn delta(self) -> (i32, i32) {
        match self {
            Direction::Up => (0, -1),
            Direction::Down => (0, 1),
            Direction::Left => (-1, 0),
            Direction::Right => (1, 0),
        }
    }
}

impl Cell {
    /// The cell one step from this one, which may lie off the board.
    #[must_use]
    pub const fn toward(self, direction: Direction) -> Cell {
        let (across, down) = direction.delta();
        Cell { x: self.x + across, y: self.y + down }
    }
}

/// How fast the snake starts.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speed {
    /// 6 moves a second, rising to 10.
    Relaxed,
    /// 9 moves a second, rising to 15.
    #[default]
    Normal,
    /// 13 moves a second, rising to 20.
    Fast,
}

impl Speed {
    /// The speeds in the order the menu lists them.
    pub const ALL: [Speed; 3] = [Speed::Relaxed, Speed::Normal, Speed::Fast];

    /// The speed's name as the menu shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Speed::Relaxed => "Relaxed",
            Speed::Normal => "Normal",
            Speed::Fast => "Fast",
        }
    }

    /// Moves a second at the start of a game.
    #[must_use]
    pub const fn start_rate(self) -> u32 {
        match self {
            Speed::Relaxed => 6,
            Speed::Normal => 9,
            Speed::Fast => 13,
        }
    }

    /// The most moves a second the speed steps rise to.
    #[must_use]
    pub const fn top_rate(self) -> u32 {
        match self {
            Speed::Relaxed => 10,
            Speed::Normal => 15,
            Speed::Fast => 20,
        }
    }
}

/// What happens at the edge of the board.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edges {
    /// The edge ends the game.
    #[default]
    Walls,
    /// The snake comes back in on the other side.
    Wrap,
}

impl Edges {
    /// The edges in the order the menu lists them.
    pub const ALL: [Edges; 2] = [Edges::Walls, Edges::Wrap];

    /// The choice's name as the menu shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Edges::Walls => "Walls",
            Edges::Wrap => "Wrap-around",
        }
    }
}

/// How big a Classic board is.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BoardSize {
    /// 20 by 14 cells.
    Small,
    /// 28 by 20 cells.
    #[default]
    Medium,
    /// 40 by 28 cells.
    Large,
}

impl BoardSize {
    /// The sizes in the order the menu lists them.
    pub const ALL: [BoardSize; 3] = [BoardSize::Small, BoardSize::Medium, BoardSize::Large];

    /// The size's name as the menu shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            BoardSize::Small => "Small",
            BoardSize::Medium => "Medium",
            BoardSize::Large => "Large",
        }
    }

    /// The board's width and height in cells.
    #[must_use]
    pub const fn cells(self) -> (i32, i32) {
        match self {
            BoardSize::Small => (20, 14),
            BoardSize::Medium => (28, 20),
            BoardSize::Large => (40, 28),
        }
    }
}

/// The grid the snake moves on, with its edge rule and its walls.
#[derive(Clone, Debug)]
pub struct Board {
    width: i32,
    height: i32,
    edges: Edges,
    walls: Vec<bool>,
    open_cells: usize,
}

impl Board {
    /// A board with no walls inside it.
    #[must_use]
    pub fn open(width: i32, height: i32, edges: Edges) -> Board {
        let walls = vec![false; cell_count(width, height)];
        Board { width, height, edges, open_cells: walls.len(), walls }
    }

    /// A board whose walls are the `true` entries of `walls`, row after
    /// row. Its edge ends the snake, as every maze's does.
    ///
    /// # Panics
    ///
    /// If `walls` does not hold one entry for each cell.
    #[must_use]
    pub fn walled(width: i32, height: i32, walls: Vec<bool>) -> Board {
        assert_eq!(walls.len(), cell_count(width, height), "a wall for each cell of the board");
        let open_cells = walls.iter().filter(|&&wall| !wall).count();
        Board { width, height, edges: Edges::Walls, walls, open_cells }
    }

    /// The number of columns.
    #[must_use]
    pub const fn width(&self) -> i32 {
        self.width
    }

    /// The number of rows.
    #[must_use]
    pub const fn height(&self) -> i32 {
        self.height
    }

    /// What happens at the edge.
    #[must_use]
    pub const fn edges(&self) -> Edges {
        self.edges
    }

    /// How many cells have no wall.
    #[must_use]
    pub const fn open_cells(&self) -> usize {
        self.open_cells
    }

    /// Whether `cell` is on the board.
    #[must_use]
    pub const fn contains(&self, cell: Cell) -> bool {
        0 <= cell.x && cell.x < self.width && 0 <= cell.y && cell.y < self.height
    }

    /// Whether `cell` is a wall. A cell off the board is not.
    #[must_use]
    pub fn is_wall(&self, cell: Cell) -> bool {
        self.contains(cell) && self.walls[self.index(cell)]
    }

    /// The cell a snake reaches from `cell` heading `direction`, or `None`
    /// where the edge is a wall that ends it. The cell may hold a wall of
    /// the maze.
    #[must_use]
    pub fn next(&self, cell: Cell, direction: Direction) -> Option<Cell> {
        let next = cell.toward(direction);
        if self.contains(next) {
            return Some(next);
        }
        match self.edges {
            Edges::Walls => None,
            Edges::Wrap => {
                Some(Cell { x: next.x.rem_euclid(self.width), y: next.y.rem_euclid(self.height) })
            }
        }
    }

    /// The position of `cell` in a row-after-row list of the cells.
    fn index(&self, cell: Cell) -> usize {
        (cell.y * self.width + cell.x) as usize
    }

    /// Every cell, row after row.
    fn cells(&self) -> impl Iterator<Item = Cell> {
        let width = self.width;
        (0..self.height).flat_map(move |y| (0..width).map(move |x| Cell { x, y }))
    }
}

/// The number of cells of a board of `width` by `height`.
fn cell_count(width: i32, height: i32) -> usize {
    width.max(0) as usize * height.max(0) as usize
}

/// What starts a game.
#[derive(Clone, Debug)]
pub struct Setup {
    /// The board to play on.
    pub board: Board,
    /// The cell the snake's head starts in. Its body lies behind it.
    pub head: Cell,
    /// The way the snake starts out.
    pub heading: Direction,
    /// The speed the game starts at.
    pub speed: Speed,
    /// How many food raise the speed one step.
    pub food_per_step: u32,
    /// How many food clear the game, or `None` for a game that goes on
    /// until the snake crashes or fills the board.
    pub food_to_clear: Option<u32>,
    /// The score the game starts with, for a maze run that goes on.
    pub score: u32,
}

impl Setup {
    /// A Classic game on a board of `size` with the edge rule `edges`: the
    /// snake starts in the middle, heading right.
    #[must_use]
    pub fn classic(speed: Speed, edges: Edges, size: BoardSize) -> Setup {
        let (width, height) = size.cells();
        Setup {
            board: Board::open(width, height, edges),
            head: Cell { x: width / 2 + 1, y: height / 2 },
            heading: Direction::Right,
            speed,
            food_per_step: CLASSIC_FOOD_PER_STEP,
            food_to_clear: None,
            score: 0,
        }
    }

    /// A try at maze level `number` (1 to 10), starting with `score`.
    ///
    /// # Panics
    ///
    /// If `number` is not the number of a level.
    #[must_use]
    pub fn maze(number: u8, speed: Speed, score: u32) -> Setup {
        let layout = mazes::layout(number);
        Setup {
            board: layout.board,
            head: layout.head,
            heading: layout.heading,
            speed,
            food_per_step: MAZE_FOOD_PER_STEP,
            food_to_clear: Some(MAZE_FOOD_TO_CLEAR),
            score,
        }
    }
}

/// Why a move ended the game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Crash {
    /// The head met a wall of a maze or the edge of the board.
    Wall,
    /// The head met the snake's own body.
    Tail,
}

/// What a move did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// The snake moved one cell.
    Moved,
    /// The snake moved and ate, and grew by a cell.
    Ate,
    /// The snake did not move: it would have crashed.
    Crashed(Crash),
    /// The snake ate the last food a level asks for.
    Cleared,
    /// The snake ate and now covers every cell that has no wall.
    Filled,
}

/// A game of Meander in progress.
#[derive(Clone, Debug)]
pub struct Game {
    board: Board,
    snake: VecDeque<Cell>,
    on_snake: Vec<bool>,
    heading: Direction,
    turns: VecDeque<Direction>,
    food: Option<Cell>,
    vacated: Option<Cell>,
    score: u32,
    food_eaten: u32,
    speed: Speed,
    food_per_step: u32,
    food_to_clear: Option<u32>,
}

impl Game {
    /// A game that starts as `setup` says, with its first food placed.
    ///
    /// # Panics
    ///
    /// If the head's start and the cells behind it are not free cells of
    /// the board. [`mazes::read`] checks that for every level.
    #[must_use]
    pub fn new(setup: Setup, random: &mut Random) -> Game {
        let Setup { board, head, heading, speed, food_per_step, food_to_clear, score } = setup;
        let mut snake = VecDeque::with_capacity(START_LENGTH);
        let mut on_snake = vec![false; cell_count(board.width, board.height)];
        let mut cell = head;
        for _ in 0..START_LENGTH {
            assert!(board.contains(cell) && !board.is_wall(cell), "a free start at {cell:?}");
            on_snake[board.index(cell)] = true;
            snake.push_back(cell);
            cell = cell.toward(heading.opposite());
        }
        let mut game = Game {
            board,
            snake,
            on_snake,
            heading,
            turns: VecDeque::new(),
            food: None,
            vacated: None,
            score,
            food_eaten: 0,
            speed,
            food_per_step,
            food_to_clear,
        };
        game.place_food(random);
        game
    }

    /// Asks the snake to turn toward `direction` at a coming move. Up to
    /// two turns wait; a turn that repeats or reverses the one before it
    /// (or the way the snake heads, with none waiting) is ignored.
    pub fn turn(&mut self, direction: Direction) {
        let facing = self.turns.back().copied().unwrap_or(self.heading);
        let useless = direction == facing || direction == facing.opposite();
        if useless || self.turns.len() == MOST_QUEUED_TURNS {
            return;
        }
        self.turns.push_back(direction);
    }

    /// Moves the snake one cell, taking the next waiting turn first.
    pub fn step(&mut self, random: &mut Random) -> Step {
        if let Some(direction) = self.turns.pop_front() {
            self.heading = direction;
        }
        let Some(head) = self.board.next(self.head(), self.heading) else {
            return Step::Crashed(Crash::Wall);
        };
        if self.board.is_wall(head) {
            return Step::Crashed(Crash::Wall);
        }
        let eats = self.food == Some(head);
        // The tail leaves its cell on the same move, so the head may enter
        // it, unless the snake grows and the tail stays.
        let tail_leaves = !eats && self.snake.back() == Some(&head);
        if self.on_snake[self.board.index(head)] && !tail_leaves {
            return Step::Crashed(Crash::Tail);
        }
        self.advance_head(head, eats);
        if !eats {
            return Step::Moved;
        }
        self.food_eaten += 1;
        self.score += FOOD_POINTS;
        if self.food_to_clear == Some(self.food_eaten) {
            self.food = None;
            return Step::Cleared;
        }
        self.place_food(random);
        if self.food.is_none() { Step::Filled } else { Step::Ate }
    }

    /// Puts the head in `head` and takes the tail off unless the snake
    /// grows.
    fn advance_head(&mut self, head: Cell, grows: bool) {
        self.vacated = None;
        if !grows && let Some(tail) = self.snake.pop_back() {
            self.on_snake[self.board.index(tail)] = false;
            self.vacated = Some(tail);
        }
        self.on_snake[self.board.index(head)] = true;
        self.snake.push_front(head);
    }

    /// Puts the food on a free cell chosen at random, or nowhere when
    /// the snake covers every free cell.
    fn place_food(&mut self, random: &mut Random) {
        self.food = None;
        let free = self.board.open_cells() - self.snake.len();
        let Some(count) = u32::try_from(free).ok().and_then(NonZeroU32::new) else {
            return;
        };
        let mut skip = random.below(count);
        for cell in self.board.cells() {
            if self.board.is_wall(cell) || self.on_snake[self.board.index(cell)] {
                continue;
            }
            if skip == 0 {
                self.food = Some(cell);
                return;
            }
            skip -= 1;
        }
    }

    /// Puts the food on `cell`, which a test steers toward.
    #[cfg(test)]
    pub(crate) fn put_food(&mut self, cell: Cell) {
        self.food = Some(cell);
    }

    /// Puts the snake on `cells`, head first, heading `heading`.
    #[cfg(test)]
    pub(crate) fn put_snake(&mut self, cells: &[Cell], heading: Direction) {
        self.on_snake.fill(false);
        for &part in cells {
            let at = self.board.index(part);
            self.on_snake[at] = true;
        }
        self.snake = cells.iter().copied().collect();
        self.heading = heading;
        self.vacated = None;
    }

    /// Adds points to the score, as a cleared maze level does.
    pub fn award(&mut self, points: u32) {
        self.score += points;
    }

    /// The board the game is played on.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// The snake's cells from the head to the tail.
    pub fn snake(&self) -> impl ExactSizeIterator<Item = Cell> + '_ {
        self.snake.iter().copied()
    }

    /// How many cells the snake covers.
    #[must_use]
    pub fn length(&self) -> usize {
        self.snake.len()
    }

    /// The cell of the snake's head.
    #[must_use]
    pub fn head(&self) -> Cell {
        self.snake[0]
    }

    /// The way the snake moved last, or starts out.
    #[must_use]
    pub const fn heading(&self) -> Direction {
        self.heading
    }

    /// Where the food is, if there is any.
    #[must_use]
    pub const fn food(&self) -> Option<Cell> {
        self.food
    }

    /// The cell the tail left on the last move, which a drawing that
    /// glides still shows the tail leaving. `None` after a move that ate,
    /// and before the first move.
    #[must_use]
    pub const fn vacated(&self) -> Option<Cell> {
        self.vacated
    }

    /// The score.
    #[must_use]
    pub const fn score(&self) -> u32 {
        self.score
    }

    /// How many food the snake has eaten in this game.
    #[must_use]
    pub const fn food_eaten(&self) -> u32 {
        self.food_eaten
    }

    /// How many food are left to eat to clear the game, if it has a
    /// number.
    #[must_use]
    pub fn food_left(&self) -> Option<u32> {
        self.food_to_clear.map(|total| total.saturating_sub(self.food_eaten))
    }

    /// How many speed steps the snake has made: one for every
    /// `food_per_step` food, up to the top speed.
    #[must_use]
    pub fn speed_step(&self) -> u32 {
        let top = self.speed.top_rate() - self.speed.start_rate();
        (self.food_eaten / self.food_per_step).min(top)
    }

    /// How many moves a second the game is at.
    #[must_use]
    pub fn moves_per_second(&self) -> u32 {
        self.speed.start_rate() + self.speed_step()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board read from `rows`, with its start, as the mazes are read.
    fn setup(rows: &[&str]) -> Setup {
        let layout = mazes::read(&rows.join("\n")).unwrap();
        Setup {
            board: layout.board,
            head: layout.head,
            heading: layout.heading,
            speed: Speed::Normal,
            food_per_step: CLASSIC_FOOD_PER_STEP,
            food_to_clear: None,
            score: 0,
        }
    }

    /// An open 12 by 8 board with the head at (5, 3) and room all round.
    fn room() -> Setup {
        setup(&[
            "############",
            "#..........#",
            "#..........#",
            "#....>.....#",
            "#..........#",
            "#..........#",
            "#..........#",
            "############",
        ])
    }

    fn cell(x: i32, y: i32) -> Cell {
        Cell { x, y }
    }

    fn game(setup: Setup) -> (Game, Random) {
        let mut random = Random::seeded(1);
        (Game::new(setup, &mut random), random)
    }

    fn food_at(game: &mut Game, cell: Cell) {
        game.put_food(cell);
    }

    fn place(game: &mut Game, cells: &[Cell], heading: Direction) {
        game.put_snake(cells, heading);
    }

    #[test]
    fn a_game_starts_four_cells_long_heading_right() {
        let (game, _) = game(Setup::classic(Speed::Normal, Edges::Walls, BoardSize::Medium));
        let snake: Vec<Cell> = game.snake().collect();
        assert_eq!(snake, [cell(15, 10), cell(14, 10), cell(13, 10), cell(12, 10)]);
        assert_eq!(game.heading(), Direction::Right);
        assert_eq!(game.score(), 0);
    }

    #[test]
    fn a_move_takes_one_cell_ahead_and_leaves_the_tail() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        assert_eq!(game.step(&mut random), Step::Moved);
        let snake: Vec<Cell> = game.snake().collect();
        assert_eq!(snake, [cell(6, 3), cell(5, 3), cell(4, 3), cell(3, 3)]);
        assert_eq!(game.vacated(), Some(cell(2, 3)));
    }

    #[test]
    fn eating_grows_the_snake_scores_and_keeps_the_tail() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(6, 3));
        assert_eq!(game.step(&mut random), Step::Ate);
        assert_eq!(game.length(), START_LENGTH + 1);
        assert_eq!(game.score(), FOOD_POINTS);
        assert_eq!(game.food_eaten(), 1);
        assert_eq!(game.vacated(), None);
        assert!(game.food().is_some_and(|food| food != cell(6, 3)));
    }

    #[test]
    fn a_turn_takes_effect_on_the_next_move() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Down);
        game.step(&mut random);
        assert_eq!(game.head(), cell(5, 4));
        assert_eq!(game.heading(), Direction::Down);
    }

    #[test]
    fn a_turn_back_onto_the_snake_is_ignored() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Left);
        game.step(&mut random);
        assert_eq!(game.head(), cell(6, 3));
    }

    #[test]
    fn a_turn_in_the_way_the_snake_already_heads_is_ignored() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Right);
        game.turn(Direction::Down);
        game.step(&mut random);
        assert_eq!(game.head(), cell(5, 4));
    }

    #[test]
    fn two_quick_turns_make_a_u_turn_on_two_moves() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Up);
        game.turn(Direction::Left);
        game.step(&mut random);
        assert_eq!(game.head(), cell(5, 2));
        game.step(&mut random);
        assert_eq!(game.head(), cell(4, 2));
        assert_eq!(game.heading(), Direction::Left);
    }

    #[test]
    fn a_third_turn_waits_for_nothing_and_is_dropped() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Up);
        game.turn(Direction::Left);
        game.turn(Direction::Down);
        for _ in 0..3 {
            game.step(&mut random);
        }
        assert_eq!(game.head(), cell(3, 2));
    }

    #[test]
    fn a_turn_that_reverses_the_one_waiting_is_ignored() {
        let (mut game, mut random) = game(room());
        food_at(&mut game, cell(1, 1));
        game.turn(Direction::Up);
        game.turn(Direction::Down);
        game.step(&mut random);
        game.step(&mut random);
        assert_eq!(game.head(), cell(5, 1));
    }

    #[test]
    fn the_head_may_enter_the_cell_the_tail_leaves() {
        let (mut game, mut random) = game(room());
        place(&mut game, &[cell(5, 3), cell(6, 3), cell(6, 4), cell(5, 4)], Direction::Left);
        food_at(&mut game, cell(9, 5));
        game.turn(Direction::Down);
        assert_eq!(game.step(&mut random), Step::Moved);
        assert_eq!(game.head(), cell(5, 4));
        assert_eq!(game.length(), 4);
    }

    #[test]
    fn hitting_the_body_is_a_crash_that_leaves_the_snake_where_it_is() {
        let (mut game, mut random) = game(room());
        let snake = [cell(5, 3), cell(5, 4), cell(4, 4), cell(4, 3), cell(4, 2)];
        place(&mut game, &snake, Direction::Up);
        food_at(&mut game, cell(9, 5));
        game.turn(Direction::Left);
        assert_eq!(game.step(&mut random), Step::Crashed(Crash::Tail));
        assert_eq!(game.head(), cell(5, 3));
        assert_eq!(game.length(), 5);
    }

    #[test]
    fn walls_end_the_game_at_the_edge() {
        let (mut game, mut random) =
            game(Setup::classic(Speed::Normal, Edges::Walls, BoardSize::Small));
        food_at(&mut game, cell(0, 0));
        // The head starts at column 11 of 20 columns.
        for _ in 0..8 {
            assert_eq!(game.step(&mut random), Step::Moved);
        }
        assert_eq!(game.head(), cell(19, 7));
        assert_eq!(game.step(&mut random), Step::Crashed(Crash::Wall));
        assert_eq!(game.head(), cell(19, 7));
    }

    #[test]
    fn wrap_around_brings_the_snake_in_on_the_other_side() {
        let (mut game, mut random) =
            game(Setup::classic(Speed::Normal, Edges::Wrap, BoardSize::Small));
        food_at(&mut game, cell(0, 5));
        for _ in 0..8 {
            game.step(&mut random);
        }
        assert_eq!(game.step(&mut random), Step::Moved);
        assert_eq!(game.head(), cell(0, 7));
        game.turn(Direction::Up);
        game.step(&mut random);
        assert_eq!(game.head(), cell(0, 6));
    }

    #[test]
    fn wrap_around_works_at_the_top_and_bottom_too() {
        let (mut game, mut random) =
            game(Setup::classic(Speed::Normal, Edges::Wrap, BoardSize::Small));
        food_at(&mut game, cell(0, 0));
        game.turn(Direction::Up);
        for _ in 0..7 {
            game.step(&mut random);
        }
        assert_eq!(game.head().y, 0);
        game.step(&mut random);
        assert_eq!(game.head().y, 13);
    }

    #[test]
    fn a_wall_inside_a_maze_is_a_crash_of_its_own_cause() {
        let (mut game, mut random) = game(setup(&[
            "########", //
            "#...>.##", "#......#", "########",
        ]));
        food_at(&mut game, cell(1, 2));
        assert_eq!(game.step(&mut random), Step::Moved);
        assert_eq!(game.step(&mut random), Step::Crashed(Crash::Wall));
        assert_eq!(game.head(), cell(5, 1));
    }

    #[test]
    fn a_level_is_cleared_by_the_last_food_it_asks_for() {
        let mut level = room();
        level.food_to_clear = Some(2);
        let (mut game, mut random) = game(level);
        food_at(&mut game, cell(6, 3));
        assert_eq!(game.step(&mut random), Step::Ate);
        assert_eq!(game.food_left(), Some(1));
        food_at(&mut game, cell(7, 3));
        assert_eq!(game.step(&mut random), Step::Cleared);
        assert_eq!(game.food_left(), Some(0));
        assert_eq!(game.food(), None);
    }

    #[test]
    fn eating_the_last_free_cell_fills_the_board() {
        let mut tiny = setup(&[
            "#######", //
            "#...>.#", "#######",
        ]);
        tiny.head = cell(4, 1);
        let (mut game, mut random) = game(tiny);
        game.food = Some(cell(5, 1));
        assert_eq!(game.board.open_cells(), 5);
        assert_eq!(game.step(&mut random), Step::Filled);
        assert_eq!(game.length(), 5);
        assert_eq!(game.food(), None);
    }

    #[test]
    fn food_never_lands_on_the_snake_or_a_wall() {
        let mut random = Random::seeded(9);
        let level = Setup::maze(7, Speed::Normal, 0);
        let mut game = Game::new(level, &mut random);
        for _ in 0..400 {
            game.place_food(&mut random);
            let food = game.food().unwrap();
            assert!(!game.board().is_wall(food));
            assert!(!game.snake().any(|part| part == food));
        }
    }

    #[test]
    fn food_reaches_every_free_cell() {
        let mut random = Random::seeded(3);
        let mut game = Game::new(room(), &mut random);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3000 {
            game.place_food(&mut random);
            seen.insert(game.food().unwrap());
        }
        assert_eq!(seen.len(), game.board().open_cells() - START_LENGTH);
    }

    #[test]
    fn a_seed_gives_the_same_food_in_the_same_places() {
        let places = |seed: u64| {
            let mut random = Random::seeded(seed);
            let mut game = Game::new(room(), &mut random);
            let mut places = Vec::new();
            for _ in 0..20 {
                places.push(game.food().unwrap());
                game.place_food(&mut random);
            }
            places
        };
        assert_eq!(places(7), places(7));
        assert_ne!(places(7), places(8));
    }

    #[test]
    fn speed_rises_one_step_every_five_food_in_classic() {
        let (mut game, _) = game(room());
        assert_eq!(game.moves_per_second(), 9);
        game.food_eaten = 4;
        assert_eq!(game.moves_per_second(), 9);
        game.food_eaten = 5;
        assert_eq!(game.moves_per_second(), 10);
        game.food_eaten = 12;
        assert_eq!(game.moves_per_second(), 11);
    }

    #[test]
    fn speed_rises_one_step_every_four_food_in_a_maze() {
        let mut random = Random::seeded(1);
        let mut game = Game::new(Setup::maze(1, Speed::Relaxed, 0), &mut random);
        game.food_eaten = 3;
        assert_eq!(game.moves_per_second(), 6);
        game.food_eaten = 4;
        assert_eq!(game.moves_per_second(), 7);
        game.food_eaten = 11;
        assert_eq!(game.moves_per_second(), 8);
    }

    #[test]
    fn speed_stops_at_the_top_of_each_speed() {
        for (speed, top) in [(Speed::Relaxed, 10), (Speed::Normal, 15), (Speed::Fast, 20)] {
            let mut starting = room();
            starting.speed = speed;
            let (mut game, _) = game(starting);
            game.food_eaten = 1000;
            assert_eq!(game.moves_per_second(), top);
            assert_eq!(speed.top_rate(), top);
        }
    }

    #[test]
    fn a_game_starts_with_the_score_it_is_given() {
        let mut random = Random::seeded(1);
        let mut game = Game::new(Setup::maze(2, Speed::Fast, 640), &mut random);
        assert_eq!(game.score(), 640);
        game.award(50);
        assert_eq!(game.score(), 690);
    }

    #[test]
    fn the_start_of_each_speed_matches_the_design() {
        assert_eq!(
            Speed::ALL.map(|speed| (speed.start_rate(), speed.top_rate())),
            [(6, 10), (9, 15), (13, 20)]
        );
    }

    #[test]
    fn the_board_sizes_match_the_design() {
        assert_eq!(BoardSize::ALL.map(BoardSize::cells), [(20, 14), (28, 20), (40, 28)]);
    }
}
