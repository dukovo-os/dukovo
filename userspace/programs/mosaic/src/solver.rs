// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The solver: which tiles are proven safe and which proven mines, from
//! what is showing and nothing else.
//!
//! A [`Position`] holds the open numbers, which tiles are hidden and the
//! count of mines on the whole board. Flags are not part of it, since a
//! player's flag can be wrong: a flagged tile is a hidden tile here. The
//! solver keeps no state between calls, uses whole numbers only, and
//! trusts the position to be one some layout of the mines produces.
//!
//! Every claim it makes is a fact about all layouts that agree with the
//! position: a tile proven safe holds no mine in any of them, and a tile
//! proven a mine holds one in every one of them. Three steps find them,
//! cheapest first, and a fact one step finds is fed to all the steps, which
//! stay sound because a fact true in every agreeing layout may be added to
//! what is showing without removing a layout.
//!
//! 1. **Single numbers.** A number needs some count of mines among its
//!    unresolved hidden neighbors. If it needs none they are all safe; if it
//!    needs as many as there are, they are all mines. Both read straight
//!    from the number.
//! 2. **Pairs.** When the unresolved neighbors of number A all lie among
//!    those of number B, B's neighbors outside A's hold exactly B's need
//!    minus A's, since the layout satisfies both numbers and the shared
//!    tiles count the same in each. That difference being none or all of
//!    the outside tiles proves them.
//! 3. **Every arrangement.** Unresolved tiles that touch a number fall into
//!    groups, two tiles being in one group when a chain of numbers links
//!    them, so no number reaches two groups and a layout's mines in one
//!    group are independent of its mines in another. Backtracking finds
//!    every placement of mines in a group that meets all its numbers, and
//!    records, for each count of mines, which tiles can be a mine and which
//!    safe. A whole layout is a placement in every group plus some mines in
//!    the tiles that touch no number, with the total equal to the mines on
//!    the board, so a count for a group is possible only if the other
//!    groups and the free tiles can make up the rest. A tile is a mine in
//!    every agreeing layout when no possible count lets it be safe, and
//!    safe in every one when none lets it be a mine. The free tiles are
//!    proven the same way from the counts they can take. A group of more
//!    than [`GROUP_LIMIT`] tiles, or one whose search outgrows
//!    `SEARCH_BUDGET` nodes, is not searched: it then counts as able to hold
//!    any number of mines up to its size, which only allows more layouts
//!    and so can never prove a falsehood.
//!
//! The tests hold the claim above to a brute-force check of every layout on
//! thousands of small positions, and hand-made positions show what each
//! step proves.

use crate::board::{Tile, around};

/// The largest group of tiles the third step searches.
pub const GROUP_LIMIT: usize = 30;

/// How many nodes of the backtracking search the third step visits in one
/// group before it gives the group up, which keeps its worst case small.
const SEARCH_BUDGET: usize = 200_000;

/// What is showing: the open numbers, the hidden tiles and how many mines
/// the board holds.
#[derive(Clone, Debug)]
pub struct Position {
    width: usize,
    height: usize,
    mines: usize,
    /// The number on an open tile, `None` on a hidden one.
    cells: Vec<Option<u8>>,
}

impl Position {
    /// A position of `width` by `height` hidden tiles on a board of
    /// `mines` mines.
    #[must_use]
    pub fn new(width: usize, height: usize, mines: usize) -> Position {
        Position::from_cells(width, height, mines, vec![None; width * height])
    }

    /// A position from the numbers of every tile along the rows.
    pub(crate) fn from_cells(
        width: usize,
        height: usize,
        mines: usize,
        cells: Vec<Option<u8>>,
    ) -> Position {
        Position { width, height, mines, cells }
    }

    /// Shows `number` mines around the open tile `at`.
    ///
    /// # Panics
    ///
    /// When `at` is outside the position.
    pub fn open(&mut self, at: Tile, number: u8) {
        self.cells[at.index(self.width)] = Some(number);
    }

    /// The number on `at`, or `None` while it is hidden.
    #[must_use]
    pub fn number(&self, at: Tile) -> Option<u8> {
        self.cells[at.index(self.width)]
    }

    /// The mines on the whole board.
    #[must_use]
    pub fn mines(&self) -> usize {
        self.mines
    }
}

/// The tiles one call proves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proof {
    /// Hidden tiles that hold no mine in any layout that fits.
    pub safe: Vec<Tile>,
    /// Hidden tiles that hold a mine in every layout that fits.
    pub mines: Vec<Tile>,
}

/// How many steps `solve` takes: single numbers, pairs, every arrangement.
const STEPS: usize = 3;

/// What is known of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fact {
    Open,
    Unknown,
    Safe,
    Mine,
}

/// A number's claim on the hidden tiles still unresolved around it.
struct Constraint {
    /// The open tile the number is on.
    at: usize,
    /// The unresolved neighbors, in ascending order.
    tiles: Vec<usize>,
    /// How many of them hold a mine.
    need: i32,
}

/// The tiles proven safe and proven mines in `position`, by all three
/// steps.
#[must_use]
pub fn solve(position: &Position) -> Proof {
    prove_with(position, STEPS)
}

/// The proof of the first `steps` of the steps, as the module documentation
/// numbers them.
fn prove_with(position: &Position, steps: usize) -> Proof {
    let mut facts: Vec<Fact> = position
        .cells
        .iter()
        .map(|cell| if cell.is_some() { Fact::Open } else { Fact::Unknown })
        .collect();
    // Only an open tile with a hidden neighbor can ever make a constraint,
    // and proofs never open a tile, so the list stays valid.
    let frontier: Vec<usize> = (0..facts.len())
        .filter(|&at| {
            facts[at] == Fact::Open
                && around(position.width, position.height, at)
                    .any(|other| facts[other] != Fact::Open)
        })
        .collect();
    loop {
        let constraints = constraints(position, &frontier, &facts);
        let progress = single_numbers(&constraints, &mut facts)
            || (steps >= 2 && pairs(position, &constraints, &mut facts))
            || (steps >= 3 && arrangements(position, &constraints, &mut facts));
        if !progress {
            break;
        }
    }
    let collect = |wanted| {
        (0..facts.len())
            .filter(|&index| facts[index] == wanted)
            .map(|index| Tile::at(index, position.width))
            .collect()
    };
    Proof { safe: collect(Fact::Safe), mines: collect(Fact::Mine) }
}

/// The constraint of every open number in `frontier` that still has unresolved
/// neighbors, with the mines already proven around it taken off its need.
fn constraints(position: &Position, frontier: &[usize], facts: &[Fact]) -> Vec<Constraint> {
    let mut found = Vec::new();
    for &at in frontier {
        let Some(number) = position.cells[at] else { continue };
        let mut need = i32::from(number);
        let mut tiles = Vec::new();
        for other in around(position.width, position.height, at) {
            match facts[other] {
                Fact::Unknown => tiles.push(other),
                Fact::Mine => need -= 1,
                Fact::Open | Fact::Safe => {}
            }
        }
        if !tiles.is_empty() {
            found.push(Constraint { at, tiles, need });
        }
    }
    found
}

/// Records `fact` for `tile` and says whether that was news.
fn learn(facts: &mut [Fact], tile: usize, fact: Fact) -> bool {
    if facts[tile] == Fact::Unknown {
        facts[tile] = fact;
        true
    } else {
        false
    }
}

/// Step one: a number that needs none of its tiles clears them all, and
/// one that needs all of them marks them all.
fn single_numbers(constraints: &[Constraint], facts: &mut [Fact]) -> bool {
    let mut progress = false;
    for constraint in constraints {
        let fact = if constraint.need == 0 {
            Fact::Safe
        } else if usize::try_from(constraint.need).is_ok_and(|need| need == constraint.tiles.len())
        {
            Fact::Mine
        } else {
            continue;
        };
        for &tile in &constraint.tiles {
            progress |= learn(facts, tile, fact);
        }
    }
    progress
}

/// Step two: where one number's tiles all lie among another's, the tiles
/// of the other outside the first hold the difference of the needs.
fn pairs(position: &Position, constraints: &[Constraint], facts: &mut [Fact]) -> bool {
    let (width, height) = (position.width, position.height);
    let mut owner = vec![usize::MAX; position.cells.len()];
    for (number, constraint) in constraints.iter().enumerate() {
        owner[constraint.at] = number;
    }
    let mut progress = false;
    for small in constraints {
        // Two numbers share a tile only when they are at most two apart.
        let (x, y) = (small.at % width, small.at / width);
        for row in y.saturating_sub(2)..=(y + 2).min(height - 1) {
            for column in x.saturating_sub(2)..=(x + 2).min(width - 1) {
                let Some(large) = constraints.get(owner[row * width + column]) else { continue };
                if large.tiles.len() <= small.tiles.len()
                    || !small.tiles.iter().all(|tile| large.tiles.binary_search(tile).is_ok())
                {
                    continue;
                }
                let outside: Vec<usize> = large
                    .tiles
                    .iter()
                    .copied()
                    .filter(|tile| small.tiles.binary_search(tile).is_err())
                    .collect();
                let held = large.need - small.need;
                let fact = if held == 0 {
                    Fact::Safe
                } else if usize::try_from(held).is_ok_and(|held| held == outside.len()) {
                    Fact::Mine
                } else {
                    continue;
                };
                for tile in outside {
                    progress |= learn(facts, tile, fact);
                }
            }
        }
    }
    progress
}

/// A set of tiles that no number links to a tile outside it.
struct Group {
    /// The tiles in ascending order.
    tiles: Vec<usize>,
    /// The constraints that touch them.
    constraints: Vec<usize>,
}

/// What searching a group found, by the number of mines it holds.
struct Placements {
    /// Whether some placement of this many mines meets every number.
    exists: Vec<bool>,
    /// The tiles that are a mine in some such placement, as bits of the
    /// group's tiles.
    can_mine: Vec<u32>,
    /// The tiles that are safe in some such placement.
    can_be_safe: Vec<u32>,
}

/// Step three, as the module documentation describes it.
fn arrangements(position: &Position, constraints: &[Constraint], facts: &mut [Fact]) -> bool {
    let known_mines = facts.iter().filter(|&&fact| fact == Fact::Mine).count();
    let Some(remaining) = position.mines.checked_sub(known_mines) else { return false };
    let groups = groups(position.cells.len(), constraints);
    let free: Vec<usize> = {
        let mut in_group = vec![false; facts.len()];
        for tile in groups.iter().flat_map(|group| group.tiles.iter()) {
            in_group[*tile] = true;
        }
        (0..facts.len()).filter(|&t| facts[t] == Fact::Unknown && !in_group[t]).collect()
    };

    let searched: Vec<Option<Placements>> =
        groups.iter().map(|group| search(group, constraints, remaining)).collect();
    let mut totals: Vec<Vec<bool>> = groups
        .iter()
        .zip(&searched)
        .map(|(group, placements)| match placements {
            Some(placements) => placements.exists.clone(),
            None => vec![true; group.tiles.len() + 1],
        })
        .collect();
    totals.push(vec![true; free.len() + 1]);
    let Some(possible) = possible_counts(&totals, remaining) else { return false };

    let mut progress = false;
    for ((group, placements), counts) in groups.iter().zip(&searched).zip(&possible) {
        let Some(placements) = placements else { continue };
        let (mut can_mine, mut can_be_safe) = (0, 0);
        for count in (0..counts.len()).filter(|&count| counts[count]) {
            can_mine |= placements.can_mine[count];
            can_be_safe |= placements.can_be_safe[count];
        }
        for (bit, &tile) in group.tiles.iter().enumerate() {
            if can_mine >> bit & 1 == 0 {
                progress |= learn(facts, tile, Fact::Safe);
            } else if can_be_safe >> bit & 1 == 0 {
                progress |= learn(facts, tile, Fact::Mine);
            }
        }
    }
    let counts = &possible[groups.len()];
    if counts.iter().rposition(|&possible| possible) == Some(0) {
        for &tile in &free {
            progress |= learn(facts, tile, Fact::Safe);
        }
    } else if counts.iter().position(|&possible| possible) == Some(free.len()) {
        for &tile in &free {
            progress |= learn(facts, tile, Fact::Mine);
        }
    }
    progress
}

/// Splits the tiles that touch a number into groups that share no number.
fn groups(tiles: usize, constraints: &[Constraint]) -> Vec<Group> {
    let mut parent: Vec<usize> = (0..tiles).collect();
    fn root(parent: &mut [usize], mut tile: usize) -> usize {
        while parent[tile] != tile {
            parent[tile] = parent[parent[tile]];
            tile = parent[tile];
        }
        tile
    }
    for constraint in constraints {
        let first = root(&mut parent, constraint.tiles[0]);
        for &tile in &constraint.tiles[1..] {
            let other = root(&mut parent, tile);
            parent[other] = first;
        }
    }
    let mut slot = vec![usize::MAX; tiles];
    let mut groups: Vec<Group> = Vec::new();
    for (number, constraint) in constraints.iter().enumerate() {
        let top = root(&mut parent, constraint.tiles[0]);
        if slot[top] == usize::MAX {
            slot[top] = groups.len();
            groups.push(Group { tiles: Vec::new(), constraints: Vec::new() });
        }
        groups[slot[top]].constraints.push(number);
    }
    let mut touched = vec![false; tiles];
    for constraint in constraints {
        for &tile in &constraint.tiles {
            touched[tile] = true;
        }
    }
    for tile in (0..tiles).filter(|&tile| touched[tile]) {
        let top = root(&mut parent, tile);
        groups[slot[top]].tiles.push(tile);
    }
    groups
}

/// Every placement of at most `limit` mines in the group that meets all its
/// numbers, summed up by count; `None` when the group is too big or its
/// search too long.
fn search(group: &Group, constraints: &[Constraint], limit: usize) -> Option<Placements> {
    let size = group.tiles.len();
    if size > GROUP_LIMIT {
        return None;
    }
    let mut state = Search {
        of_tile: vec![Vec::new(); size],
        need: Vec::new(),
        mines_in: vec![0; group.constraints.len()],
        left: Vec::new(),
        limit,
        size,
        steps: 0,
        placements: Placements {
            exists: vec![false; size + 1],
            can_mine: vec![0; size + 1],
            can_be_safe: vec![0; size + 1],
        },
    };
    for (local, &number) in group.constraints.iter().enumerate() {
        let constraint = &constraints[number];
        state.need.push(constraint.need);
        // A number has at most eight neighbors.
        state.left.push(constraint.tiles.len() as i32);
        for tile in &constraint.tiles {
            let bit = group.tiles.binary_search(tile).expect("a group holds its numbers' tiles");
            state.of_tile[bit].push(local);
        }
    }
    state.extend(0, 0, 0).then_some(state.placements)
}

/// The state of the backtracking search over one group.
struct Search {
    /// For each tile, the group's constraints that touch it.
    of_tile: Vec<Vec<usize>>,
    need: Vec<i32>,
    /// The mines placed so far among each constraint's tiles.
    mines_in: Vec<i32>,
    /// The tiles of each constraint not yet decided.
    left: Vec<i32>,
    limit: usize,
    size: usize,
    steps: usize,
    placements: Placements,
}

impl Search {
    /// Decides the tiles from `depth` on, given the mines `chosen` so far
    /// as bits and their `count`. False when the budget ran out.
    fn extend(&mut self, depth: usize, chosen: u32, count: usize) -> bool {
        if depth == self.size {
            let everything = (1u32 << self.size) - 1;
            self.placements.exists[count] = true;
            self.placements.can_mine[count] |= chosen;
            self.placements.can_be_safe[count] |= !chosen & everything;
            return true;
        }
        self.steps += 1;
        if self.steps > SEARCH_BUDGET {
            return false;
        }
        for mine in [false, true] {
            if mine && count == self.limit {
                continue;
            }
            let fits = self.decide(depth, mine);
            let finished = !fits
                || self.extend(
                    depth + 1,
                    if mine { chosen | 1 << depth } else { chosen },
                    count + usize::from(mine),
                );
            self.undo(depth, mine);
            if !finished {
                return false;
            }
        }
        true
    }

    /// Decides the tile `depth` and says whether every number touching it
    /// can still be met.
    fn decide(&mut self, depth: usize, mine: bool) -> bool {
        let mut fits = true;
        for k in 0..self.of_tile[depth].len() {
            let number = self.of_tile[depth][k];
            self.left[number] -= 1;
            self.mines_in[number] += i32::from(mine);
            fits &= self.mines_in[number] <= self.need[number]
                && self.mines_in[number] + self.left[number] >= self.need[number];
        }
        fits
    }

    fn undo(&mut self, depth: usize, mine: bool) {
        for k in 0..self.of_tile[depth].len() {
            let number = self.of_tile[depth][k];
            self.left[number] += 1;
            self.mines_in[number] -= i32::from(mine);
        }
    }
}

/// For each part, which of its counts of mines can be part of a whole
/// layout of exactly `target` mines, given which counts each part allows.
/// `None` when no whole layout exists, which a real position never gives.
fn possible_counts(allowed: &[Vec<bool>], target: usize) -> Option<Vec<Vec<bool>>> {
    let combine = |sums: &[bool], counts: &[bool]| {
        let mut made = vec![false; target + 1];
        for sum in (0..=target).filter(|&sum| sums[sum]) {
            for count in (0..counts.len()).filter(|&count| counts[count]) {
                if sum + count <= target {
                    made[sum + count] = true;
                }
            }
        }
        made
    };
    let mut nothing = vec![false; target + 1];
    nothing[0] = true;
    let mut before = vec![nothing.clone()];
    for counts in allowed {
        before.push(combine(&before[before.len() - 1], counts));
    }
    let mut after = vec![nothing];
    for counts in allowed.iter().rev() {
        after.push(combine(&after[after.len() - 1], counts));
    }
    after.reverse();
    if !before[allowed.len()][target] {
        return None;
    }
    Some(
        allowed
            .iter()
            .enumerate()
            .map(|(part, counts)| {
                (0..counts.len())
                    .map(|count| {
                        counts[count]
                            && count <= target
                            && (0..=target - count).any(|sum| {
                                before[part][sum] && after[part + 1][target - count - sum]
                            })
                    })
                    .collect()
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_kit::random::Random;
    use std::num::NonZeroU32;

    /// A position drawn as rows, where `.` is an open tile, `*` a hidden
    /// mine and `#` a hidden tile with none. The numbers come from the
    /// mines drawn, and `mines` is the board's count.
    fn drawn(rows: &[&str]) -> (Position, Vec<bool>) {
        let (width, height) = (rows[0].len(), rows.len());
        let layout: Vec<bool> =
            rows.iter().flat_map(|row| row.bytes().map(|b| b == b'*')).collect();
        let mut position = Position::new(width, height, layout.iter().filter(|&&m| m).count());
        for (index, row) in rows.iter().flat_map(|row| row.bytes()).enumerate() {
            if row == b'.' {
                let number = around(width, height, index).filter(|&other| layout[other]).count();
                position.cells[index] = Some(u8::try_from(number).unwrap());
            }
        }
        (position, layout)
    }

    fn tile(x: usize, y: usize) -> Tile {
        Tile { x, y }
    }

    fn sorted(mut tiles: Vec<Tile>) -> Vec<(usize, usize)> {
        tiles.sort_by_key(|tile| (tile.y, tile.x));
        tiles.into_iter().map(|tile| (tile.x, tile.y)).collect()
    }

    type Coordinates = Vec<(usize, usize)>;

    /// What `proof` says, as sorted coordinates: safe tiles, then mines.
    fn said(proof: Proof) -> (Coordinates, Coordinates) {
        (sorted(proof.safe), sorted(proof.mines))
    }

    #[test]
    fn a_number_needing_all_its_hidden_neighbors_marks_them_and_clears_the_rest() {
        let (position, _) = drawn(&["#*.", "#..", "..."]);
        let proof = prove_with(&position, 1);
        assert_eq!(said(proof), (vec![(0, 0), (0, 1)], vec![(1, 0)]));
    }

    #[test]
    fn a_number_needing_none_of_its_neighbors_clears_them_all() {
        let (position, _) = drawn(&["#*.", "...", "..."]);
        let proof = prove_with(&position, 1);
        assert_eq!(said(proof), (vec![(0, 0)], vec![(1, 0)]));
    }

    #[test]
    fn a_one_two_one_along_a_wall_needs_the_pair_rule() {
        let (position, _) = drawn(&["#*#*#", ".....", "....."]);
        assert_eq!(prove_with(&position, 1), Proof::default());
        let proof = prove_with(&position, 2);
        assert_eq!(said(proof), (vec![(0, 0), (2, 0), (4, 0)], vec![(1, 0), (3, 0)]));
    }

    #[test]
    fn a_one_two_two_one_along_a_wall_is_solved() {
        let (position, _) = drawn(&["##**##", "......", "......"]);
        let proof = solve(&position);
        assert_eq!(said(proof), (vec![(0, 0), (1, 0), (4, 0), (5, 0)], vec![(2, 0), (3, 0)]));
    }

    #[test]
    fn the_pair_rule_proves_what_a_single_number_cannot() {
        let (position, _) = drawn(&["#*#", "...", "..."]);
        assert_eq!(prove_with(&position, 1), Proof::default());
        let proof = prove_with(&position, 2);
        assert_eq!(said(proof), (vec![(0, 0), (2, 0)], vec![(1, 0)]));
    }

    #[test]
    fn a_group_that_needs_every_arrangement_is_proven_by_the_third_step() {
        // Single numbers and pairs leave these tiles open; only trying
        // every arrangement of the hidden tiles beside the numbers proves them.
        let (position, _) = drawn(&["*##", "**#", "*..", "#.."]);
        let by_pairs = prove_with(&position, 2);
        assert!(!by_pairs.mines.contains(&tile(0, 1)));
        assert!(solve(&position).mines.contains(&tile(0, 1)));

        let (position, _) = drawn(&[".***", "*##.", ".###"]);
        let by_pairs = prove_with(&position, 2);
        assert!(!by_pairs.safe.contains(&tile(1, 2)));
        let proof = solve(&position);
        assert!(proof.safe.contains(&tile(1, 2)));
        assert!(proof.mines.contains(&tile(1, 0)));
    }

    #[test]
    fn an_ending_needs_the_mines_left_to_tell_two_arrangements_apart() {
        // The tile below the middle is a mine, or the two beside it are.
        // Three mines on the board settle it: the two beside it.
        let (position, _) = drawn(&["...", ".*.", "*#*"]);
        let proof = solve(&position);
        assert_eq!(said(proof), (vec![(1, 2)], vec![(1, 1), (0, 2), (2, 2)]));
        // With two mines on the board the other arrangement is the one.
        let mut fewer = position.clone();
        fewer.mines = 2;
        let proof = solve(&fewer);
        assert_eq!(said(proof), (vec![(0, 2), (2, 2)], vec![(1, 1), (1, 2)]));
    }

    #[test]
    fn a_tile_beside_no_number_is_proven_safe_by_the_count() {
        let (position, _) = drawn(&["......", "......", "....*#", "....##"]);
        let proof = solve(&position);
        assert!(proof.safe.contains(&tile(5, 3)));
        assert!(proof.mines.contains(&tile(4, 2)));
    }

    #[test]
    fn a_tile_beside_no_number_is_proven_a_mine_by_the_count() {
        let (position, _) = drawn(&["......", "......", "....**", "....#*"]);
        let proof = solve(&position);
        assert_eq!(said(proof), (vec![(4, 3)], vec![(4, 2), (5, 2), (5, 3)]));
    }

    #[test]
    fn a_group_too_big_to_search_leaves_the_other_steps_to_prove_what_is_true() {
        let wall = "#*#*".repeat(10);
        let (position, layout) = drawn(&[wall.as_str(), &".".repeat(40)]);
        let proof = solve(&position);
        assert!(!proof.safe.is_empty());
        for at in proof.safe {
            assert!(!layout[at.index(40)]);
        }
        for at in proof.mines {
            assert!(layout[at.index(40)]);
        }
    }

    #[test]
    fn flags_are_not_part_of_a_position() {
        // A position has no flags to read: a tile a player flagged is
        // simply hidden, so a wrong flag cannot mislead a proof.
        let (position, _) = drawn(&["**.", "...", "..."]);
        assert_eq!(position.number(tile(0, 0)), None);
        assert_eq!(position.number(tile(2, 0)), Some(1));
    }

    /// Every layout of `position.mines` mines among its hidden tiles that
    /// leaves the numbers right, as a mask over tile indexes.
    fn fitting_layouts(position: &Position) -> Vec<u64> {
        let hidden: Vec<usize> =
            (0..position.cells.len()).filter(|&i| position.cells[i].is_none()).collect();
        let numbers: Vec<(u64, u32)> = position
            .cells
            .iter()
            .enumerate()
            .filter_map(|(at, cell)| {
                let around_mask = around(position.width, position.height, at)
                    .fold(0u64, |mask, other| mask | 1 << other);
                cell.map(|number| (around_mask, u32::from(number)))
            })
            .collect();
        let mut fitting = Vec::new();
        let mut chosen = vec![0usize; position.mines];
        let mut visit = |mask: u64| {
            if numbers.iter().all(|&(near, number)| (mask & near).count_ones() == number) {
                fitting.push(mask);
            }
        };
        // Combinations in lexicographic order, over the hidden tiles.
        if position.mines > hidden.len() {
            return fitting;
        }
        for (slot, value) in chosen.iter_mut().enumerate() {
            *value = slot;
        }
        loop {
            visit(chosen.iter().fold(0u64, |mask, &k| mask | 1 << hidden[k]));
            let mut slot = position.mines;
            loop {
                if slot == 0 {
                    return fitting;
                }
                slot -= 1;
                if chosen[slot] != hidden.len() - position.mines + slot {
                    break;
                }
            }
            chosen[slot] += 1;
            for later in slot + 1..position.mines {
                chosen[later] = chosen[later - 1] + 1;
            }
        }
    }

    /// A position from a random layout, with a random run of safe tiles
    /// opened the way play opens them: a tile with no mines around it
    /// opens its neighbors.
    fn random_position(random: &mut Random) -> Position {
        loop {
            let position = candidate_position(random);
            let hidden = position.cells.iter().filter(|cell| cell.is_none()).count();
            let layouts =
                (0..position.mines).fold(1u128, |n, k| n * (hidden - k) as u128 / (k as u128 + 1));
            if hidden >= position.mines && layouts <= 100_000 {
                return position;
            }
        }
    }

    fn candidate_position(random: &mut Random) -> Position {
        let mut below = |bound: u32| random.below(NonZeroU32::new(bound).unwrap()) as usize;
        let (width, height) = (3 + below(4), 3 + below(4));
        let tiles = width * height;
        let mines = 1 + below(u32::try_from(tiles / 3).unwrap());
        let mut layout = vec![false; tiles];
        let mut placed = 0;
        while placed < mines {
            let at = below(u32::try_from(tiles).unwrap());
            if !layout[at] {
                layout[at] = true;
                placed += 1;
            }
        }
        let number = |index: usize| around(width, height, index).filter(|&o| layout[o]).count();
        let mut open = vec![false; tiles];
        for _ in 0..=below(8) {
            let start = below(u32::try_from(tiles).unwrap());
            let mut visit = vec![start];
            while let Some(index) = visit.pop() {
                if layout[index] || open[index] {
                    continue;
                }
                open[index] = true;
                if number(index) == 0 {
                    visit.extend(around(width, height, index));
                }
            }
        }
        let cells = (0..tiles).map(|i| open[i].then(|| u8::try_from(number(i)).unwrap())).collect();
        Position::from_cells(width, height, mines, cells)
    }

    #[test]
    fn what_the_solver_proves_holds_in_every_layout_that_fits() {
        let mut random = Random::seeded(2026);
        let (mut positions, mut proofs) = (0, 0);
        for _ in 0..3000 {
            let position = random_position(&mut random);
            let layouts = fitting_layouts(&position);
            assert!(!layouts.is_empty());
            let proof = solve(&position);
            for at in &proof.safe {
                let bit = 1u64 << at.index(position.width);
                assert!(layouts.iter().all(|layout| layout & bit == 0), "{position:?} {at:?}");
            }
            for at in &proof.mines {
                let bit = 1u64 << at.index(position.width);
                assert!(layouts.iter().all(|layout| layout & bit != 0), "{position:?} {at:?}");
            }
            positions += 1;
            proofs += proof.safe.len() + proof.mines.len();
        }
        // The check is empty if the solver proves nothing on these.
        assert_eq!(positions, 3000);
        assert!(proofs > 3000, "only {proofs} tiles proven");
    }

    #[test]
    fn each_step_alone_is_also_never_wrong() {
        let mut random = Random::seeded(77);
        for _ in 0..1000 {
            let position = random_position(&mut random);
            let layouts = fitting_layouts(&position);
            for steps in [1, 2] {
                let proof = prove_with(&position, steps);
                for at in &proof.safe {
                    let bit = 1u64 << at.index(position.width);
                    assert!(layouts.iter().all(|layout| layout & bit == 0));
                }
                for at in &proof.mines {
                    let bit = 1u64 << at.index(position.width);
                    assert!(layouts.iter().all(|layout| layout & bit != 0));
                }
            }
        }
    }
}
