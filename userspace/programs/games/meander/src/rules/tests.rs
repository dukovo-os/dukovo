// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The design's rules, each by example, and games played by the thousand.

use dukui::Random;
use dukui::time::Date;

use super::berry::Golden;
use super::snake::{Segment, Snake};
use super::{
    BoardSize, Cell, Choice, Crash, Direction, Edges, Ending, Event, Game, Help, Hit, Player,
    Speed, Status, Tile, Turned, Way,
};

mod games;
mod help;
mod seen;

use Direction::{Down, Left, Right, Up};

fn classic(edges: Edges) -> Game {
    let choice = Choice::Classic { size: BoardSize::Small, edges, speed: Speed::Normal };
    Game::new(choice, Help::default(), 1).expect("a game")
}

fn in_maze(number: u8) -> Game {
    Game::new(Choice::Maze { number, speed: Speed::Normal }, Help::default(), 1).expect("a maze")
}

fn at(x: u8, y: u8) -> Cell {
    Cell { x, y }
}

/// A snake along `cells`, the head first, going `heading`.
fn snake(cells: &[(u8, u8)], heading: Direction) -> Snake {
    let part = |&(x, y): &(u8, u8)| Segment { cell: at(x, y), heading, under: false };
    Snake {
        body: cells.iter().map(part).collect(),
        turns: std::collections::VecDeque::new(),
        eaten: 0,
        left: std::collections::VecDeque::new(),
    }
}

fn head(game: &Game) -> Cell {
    game.snakes[0].head().cell
}

fn set(game: &mut Game, x: u8, y: u8, tile: Tile) {
    let index = game.board.index(at(x, y));
    game.board.tiles[index] = tile;
}

/// Puts the berry before the head.
fn feed(game: &mut Game) {
    let head = game.snakes[0].head();
    game.berry = game.board.next(head.cell, head.heading);
}

#[test]
fn a_snake_starts_four_long_and_waits_for_the_first_turn() {
    let mut game = classic(Edges::Walls);
    let start = head(&game);
    assert_eq!(game.snakes[0].body.len(), 4);
    assert_eq!(game.status, Status::Waiting);
    assert_eq!(game.step(), []);
    assert_eq!(head(&game), start);
    assert_eq!(game.turn(Player::Leaf, Right), Turned::Taken);
    assert_eq!(game.step()[0], Event::Moved);
    assert_eq!(head(&game), at(start.x + 1, start.y));
    assert_eq!(game.turn(Player::River, Up), Turned::Still);
}

#[test]
fn two_turns_wait_and_none_goes_straight_back() {
    let mut game = classic(Edges::Walls);
    assert_eq!(game.turn(Player::Leaf, Left), Turned::Back);
    assert_eq!(game.turn(Player::Leaf, Up), Turned::Taken);
    assert_eq!(game.turn(Player::Leaf, Down), Turned::Back);
    assert_eq!(game.turn(Player::Leaf, Up), Turned::Same);
    assert_eq!(game.turn(Player::Leaf, Left), Turned::Taken);
    assert_eq!(game.turn(Player::Leaf, Down), Turned::Full);
    let start = head(&game);
    game.step();
    game.step();
    assert_eq!(head(&game), at(start.x - 1, start.y - 1));
}

#[test]
fn the_cell_the_tail_leaves_may_be_entered() {
    let mut game = classic(Edges::Walls);
    game.snakes = vec![snake(&[(5, 5), (6, 5), (6, 6), (5, 6)], Left)];
    game.berry = Some(at(0, 0));
    game.turn(Player::Leaf, Down);
    assert_eq!(game.step(), [Event::Moved]);
    assert_eq!(head(&game), at(5, 6));
}

#[test]
fn a_wall_ends_the_game_and_without_walls_the_snake_comes_round() {
    let mut walls = classic(Edges::Walls);
    let mut round = classic(Edges::WrapAround);
    for game in [&mut walls, &mut round] {
        game.berry = Some(at(0, 0));
        game.turn(Player::Leaf, Right);
        for _ in 0..30 {
            game.step();
        }
    }
    let crash = Crash { hit: Hit::Edge, way: Way::Free(walls_free(&walls)) };
    assert_eq!(walls.status, Status::Over(Ending::Crashed(crash)));
    assert_eq!(walls.step(), []);
    assert_eq!(walls.turn(Player::Leaf, Up), Turned::Still);
    assert_eq!(round.status, Status::Playing);
}

/// The way the end names as free.
fn walls_free(game: &Game) -> Direction {
    match game.status {
        Status::Over(Ending::Crashed(Crash { way: Way::Free(way), .. })) => way,
        status => panic!("{status:?}"),
    }
}

#[test]
fn a_berry_is_ten_points_grows_the_snake_and_leaves_a_flower() {
    let mut game = classic(Edges::Walls);
    game.turn(Player::Leaf, Right);
    feed(&mut game);
    let cell = game.berry.expect("a berry");
    let events = game.step();
    assert_eq!(
        events[1..3],
        [
            Event::Ate { player: Player::Leaf, cell, golden: false, points: 10 },
            Event::Grew { player: Player::Leaf, length: 5 },
        ]
    );
    assert!(matches!(events[3], Event::BerryCame(next) if Some(next) == game.berry));
    assert_eq!((game.score, game.flowers.clone()), (10, vec![cell]));
}

#[test]
fn a_golden_berry_comes_after_every_fifth_and_is_worth_less_the_longer_it_lies() {
    let mut game = classic(Edges::WrapAround);
    game.turn(Player::Leaf, Right);
    let mut came = None;
    for _ in 0..5 {
        feed(&mut game);
        for event in game.step() {
            if let Event::GoldenCame { cell, moves } = event {
                came = Some((cell, moves));
            }
        }
    }
    let (cell, moves) = came.expect("a golden berry");
    assert_eq!(moves, 8 * 10, "8 seconds of moves at the speed it comes at");
    let golden = game.golden.expect("lies");
    assert_eq!(golden.worth(), 50);
    assert_eq!(Golden { left: moves / 2, ..golden }.worth(), 30);
    assert_eq!(Golden { left: 0, ..golden }.worth(), 10);
    let head = game.snakes[0].head();
    let reach = game.board.reach(head.cell, head.heading, 0, &|_, _| false);
    assert!(reach[game.board.index(cell)].is_some_and(|far| far <= moves));
    // Uneaten, it goes, and costs nothing.
    game.golden = Some(Golden { cell: at(0, 0), left: 2, of: moves });
    game.berry = Some(at(1, 0));
    assert!(!game.step().contains(&Event::GoldenWent));
    assert!(game.step().contains(&Event::GoldenWent));
    assert_eq!((game.golden, game.score), (None, 50));
}

#[test]
fn a_golden_berry_eaten_does_not_grow_the_snake() {
    let mut game = classic(Edges::Walls);
    game.turn(Player::Leaf, Right);
    let cell = at(head(&game).x + 1, head(&game).y);
    game.golden = Some(Golden { cell, left: 41, of: 80 });
    game.berry = Some(at(0, 0));
    let ate = Event::Ate { player: Player::Leaf, cell, golden: true, points: 30 };
    assert!(game.step().contains(&ate));
    assert_eq!((game.snakes[0].body.len(), game.score, game.golden_eaten), (4, 30, 1));
}

#[test]
fn a_golden_berry_lies_only_where_a_free_way_reaches_it_in_time() {
    let game = classic(Edges::Walls);
    let mut random = Random::from_seed(4);
    for moves in [1, 3, 7] {
        for _ in 0..50 {
            let cell =
                super::berry::place_golden(&game.board, &game.snakes, None, moves, &mut random)
                    .expect("a cell");
            let head = game.snakes[0].head();
            let body = game.snakes[0].places(&game.board, false);
            let reach =
                game.board.reach(head.cell, head.heading, 0, &|i, u| body[i * 2 + usize::from(u)]);
            assert!(reach[game.board.index(cell)].is_some_and(|far| far <= moves));
        }
    }
}

#[test]
fn a_berry_never_lies_where_no_snake_can_get() {
    let mut game = classic(Edges::Walls);
    // A pocket shut all round.
    for (x, y) in [(2, 0), (2, 1), (0, 2), (1, 2)] {
        set(&mut game, x, y, Tile::Hedge);
    }
    let mut random = Random::from_seed(5);
    for _ in 0..2000 {
        let cell = super::berry::place(&game.board, &game.snakes, None, &mut random);
        assert!(cell.is_some_and(|c| c.x >= 2 || c.y >= 2), "{cell:?}");
    }
}

#[test]
fn the_snake_is_a_step_faster_every_five_berries_up_to_its_fastest() {
    for (speed, slow, fast) in
        [(Speed::Relaxed, 6, 10), (Speed::Normal, 9, 15), (Speed::Fast, 13, 20)]
    {
        assert_eq!([0, 4, 5, 10].map(|n| speed.moves(n)), [slow, slow, slow + 1, slow + 2]);
        assert_eq!(speed.moves(1000), fast);
    }
    assert_eq!(classic(Edges::Walls).moves_a_second(), 9 << 8);
}

#[test]
fn a_full_garden_is_won() {
    let mut game = classic(Edges::Walls);
    game.turn(Player::Leaf, Right);
    let kept = [head(&game), at(head(&game).x + 1, head(&game).y)];
    for cell in game.board.cells().collect::<Vec<_>>() {
        if !kept.contains(&cell) && game.snakes[0].body.iter().all(|p| p.cell != cell) {
            set(&mut game, cell.x, cell.y, Tile::Hedge);
        }
    }
    feed(&mut game);
    assert_eq!(game.step().last(), Some(&Event::Ended(Ending::Filled)));
}

#[test]
fn the_end_says_how_many_moves_ago_the_last_chance_was() {
    let mut game = classic(Edges::Walls);
    // A lane one cell wide and six long, entered from the left at its mouth.
    for x in 10..16 {
        set(&mut game, x, 6, Tile::Hedge);
        set(&mut game, x, 8, Tile::Hedge);
    }
    set(&mut game, 16, 7, Tile::Hedge);
    game.snakes = vec![snake(&[(9, 7), (8, 7), (7, 7), (6, 7)], Right)];
    game.berry = Some(at(0, 0));
    game.turn(Player::Leaf, Right);
    for _ in 0..6 {
        assert_eq!(game.step(), [Event::Moved]);
    }
    let crash = Crash { hit: Hit::Hedge, way: Way::Shut(Some(6)) };
    assert_eq!(game.step(), [Event::Ended(Ending::Crashed(crash))]);
}

#[test]
fn a_lost_try_in_a_maze_puts_the_snake_back_and_keeps_berries_and_points() {
    let mut game = in_maze(1);
    let start = head(&game);
    for left in [2, 1] {
        game.turn(Player::Leaf, game.snakes[0].head().heading);
        feed(&mut game);
        game.step();
        let lost = lose(&mut game);
        assert_eq!(lost, Event::LostLife { hit: Hit::Edge, left });
        assert_eq!((game.status, head(&game)), (Status::Waiting, start));
        assert_eq!(game.snakes[0].body.len(), 4);
    }
    assert_eq!((game.snakes[0].eaten, game.score), (2, 20));
    game.turn(Player::Leaf, Right);
    assert!(matches!(lose(&mut game), Event::Ended(Ending::Crashed(_))));
}

/// Takes the snake up into the wall.
fn lose(game: &mut Game) -> Event {
    game.turn(Player::Leaf, game.snakes[0].head().heading);
    game.turn(Player::Leaf, Up);
    game.berry = Some(at(27, 19));
    for _ in 0..30 {
        if let Some(event) = game.step().into_iter().find(|&e| e != Event::Moved) {
            return event;
        }
    }
    panic!("no wall");
}

/// Eats the maze's last berry.
fn finish(game: &mut Game) -> Vec<Event> {
    game.snakes[0].eaten = 11;
    game.turn(Player::Leaf, game.snakes[0].head().heading);
    feed(game);
    game.step()
}

#[test]
fn twelve_berries_clear_a_maze_and_the_next_comes_with_fresh_tries() {
    let mut game = in_maze(3);
    game.tries = 1;
    let events = finish(&mut game);
    assert!(events.contains(&Event::Cleared { maze: 3, points: 150 }));
    assert_eq!((game.status, game.score), (Status::Cleared, 160));
    assert_eq!(game.go_on(), Ok(true));
    assert_eq!((game.maze, game.tries, game.snakes[0].eaten), (4, 3, 0));
    assert_eq!((game.status, game.flowers.len()), (Status::Waiting, 0));
    assert_eq!(game.go_on(), Ok(false));
}

#[test]
fn the_points_for_all_mazes_go_to_a_game_begun_at_the_first() {
    for (number, score) in [(1, 10 + 1000 + 500), (20, 10 + 1000)] {
        let mut game = in_maze(number);
        if number == 1 {
            // Straight to the last maze, as a game that played them all.
            game.maze = 19;
            game.status = Status::Cleared;
            game.go_on().expect("the last maze");
        }
        let events = finish(&mut game);
        assert_eq!(events.last(), Some(&Event::Ended(Ending::AllMazes)));
        assert_eq!(game.score, score);
    }
}

#[test]
fn gates_open_after_four_and_eight_berries() {
    let mut game = in_maze(11);
    let start = head(&game);
    set(&mut game, start.x + 1, start.y, Tile::Gate(4));
    assert_eq!(game.board.go(start, Right, 3), Err(Hit::Gate));
    assert!(game.board.go(start, Right, 4).is_ok());
    for (eaten, opened) in [(3, Event::Opened(4)), (7, Event::Opened(8))] {
        let mut game = in_maze(11);
        game.turn(Player::Leaf, Right);
        game.snakes[0].eaten = eaten;
        feed(&mut game);
        assert!(game.step().contains(&opened));
    }
}

#[test]
fn a_turnstile_is_passed_one_way_and_straight() {
    let mut game = classic(Edges::Walls);
    let start = head(&game);
    set(&mut game, start.x + 1, start.y, Tile::Turnstile(Left));
    assert_eq!(game.board.go(start, Right, 0), Err(Hit::Turnstile));
    set(&mut game, start.x + 1, start.y, Tile::Turnstile(Right));
    game.berry = Some(at(0, 0));
    game.turn(Player::Leaf, Right);
    game.step();
    game.turn(Player::Leaf, Up);
    game.step();
    assert_eq!(head(&game), at(start.x + 2, start.y), "the turn waits");
    game.step();
    assert_eq!(head(&game), at(start.x + 2, start.y - 1));
}

#[test]
fn a_body_on_a_bridge_is_passed_under_once() {
    let mut game = classic(Edges::Walls);
    set(&mut game, 8, 5, Tile::Bridge(super::Axis::LeftRight));
    game.berry = Some(at(0, 0));
    // A body on the deck, and the head coming down across it.
    game.snakes = vec![snake(&[(8, 4), (9, 4), (9, 5), (8, 5), (7, 5), (6, 5)], Down)];
    game.status = Status::Playing;
    assert_eq!(game.step(), [Event::Moved]);
    assert!(game.snakes[0].head().under);
    // A body under it: the deck is free, the way under it is not.
    let mut body = snake(&[(7, 5), (7, 6), (8, 6), (8, 5), (8, 4), (9, 4)], Right);
    body.body[3].under = true;
    let mut over = game.clone();
    over.snakes = vec![body.clone()];
    assert_eq!(over.step(), [Event::Moved]);
    assert!(!over.snakes[0].head().under);
    body.body.pop_front();
    body.body.pop_front();
    body.body[0].heading = Left;
    body.turns.push_back(Up);
    body.body.extend(snake(&[(10, 4), (11, 4)], Down).body);
    game.snakes = vec![body];
    let crash = game.step();
    assert!(
        matches!(crash[..], [Event::Ended(Ending::Crashed(Crash { hit: Hit::Itself, .. }))]),
        "{crash:?}"
    );
}

#[test]
fn heads_that_meet_both_lose_and_the_first_to_win_two_rounds_wins() {
    let mut game = Game::new(Choice::Two, Help::default(), 2).expect("two");
    let meet = |game: &mut Game| {
        game.snakes = vec![
            snake(&[(5, 5), (4, 5), (3, 5), (2, 5)], Right),
            snake(&[(7, 5), (8, 5), (9, 5), (10, 5)], Left),
        ];
        game.berry = Some(at(0, 0));
        game.status = Status::Playing;
        game.step()
    };
    assert_eq!(meet(&mut game), [Event::RoundOver(None)]);
    assert_eq!(game.rounds, [0, 0]);
    for round in 1..=2 {
        assert_eq!(game.go_on(), Ok(true));
        assert_eq!(game.turn(Player::Leaf, Right), Turned::Taken);
        game.snakes[0].eaten = 14;
        feed(&mut game);
        let events = game.step();
        assert!(events.contains(&Event::RoundOver(Some(Player::Leaf))), "{events:?}");
        assert_eq!(game.rounds, [round, 0]);
    }
    assert_eq!(game.status, Status::Over(Ending::Won(Player::Leaf)));
    assert_eq!((game.score, game.golden), (0, None));
}

#[test]
fn todays_garden_is_the_same_for_everybody_and_has_four_to_nine_stones() {
    let day = Date::new(2026, 12, 26).expect("a day");
    let today = |seed| Game::new(Choice::Today { day }, Help::default(), seed).expect("today");
    assert_eq!(today(1), today(2));
    let mut counts = Vec::new();
    for days in 0..60 {
        let day = day.plus_days(days);
        let game = Game::new(Choice::Today { day }, Help::default(), 0).expect("today");
        let stones = game.board.tiles.iter().filter(|&&t| t == Tile::Stone).count();
        counts.push(stones);
        let head = game.snakes[0].head().cell;
        assert!((1..=6).all(|ahead| game.board.tile(at(head.x + ahead, head.y)) == Tile::Ground));
    }
    assert_eq!((counts.iter().min(), counts.iter().max()), (Some(&4), Some(&9)));
}

#[test]
fn a_kept_game_that_cannot_be_played_is_refused() {
    let game = classic(Edges::Walls);
    let kept = serde_json::to_string(&game).expect("kept");
    assert_eq!(serde_json::from_str::<Game>(&kept).expect("a game"), game);
    let broken: [fn(&mut Game); 6] = [
        |game| game.snakes.clear(),
        |game| game.snakes[0].body.clear(),
        |game| game.snakes[0].body[0].cell.x = 200,
        |game| game.board.tiles.truncate(3),
        |game| game.berry = Some(at(99, 0)),
        |game| game.snakes[0].left = vec![None; 4].into(),
    ];
    for edit in broken {
        let mut game = game.clone();
        edit(&mut game);
        let kept = serde_json::to_string(&game).expect("kept");
        assert!(serde_json::from_str::<Game>(&kept).is_err(), "{kept}");
    }
}

/// The rules and the mazes hold whole numbers only, so that a game is the
/// same on every computer.
#[test]
fn no_rule_uses_a_fraction_of_the_machines() {
    let files = [
        include_str!("../rules.rs"),
        include_str!("berry.rs"),
        include_str!("board.rs"),
        include_str!("choice.rs"),
        include_str!("end.rs"),
        include_str!("game.rs"),
        include_str!("seen.rs"),
        include_str!("snake.rs"),
        include_str!("../mazes.rs"),
    ];
    for text in files {
        assert!(!text.contains(concat!("f", "32")) && !text.contains(concat!("f", "64")));
    }
}
