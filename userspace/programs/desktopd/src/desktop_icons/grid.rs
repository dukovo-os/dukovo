// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The grid the icons stand on, in the lengths of a panel as large as the
//! work area. Its cells are counted from the top start corner, down the
//! first column and then the next. The desktop's layout mirrors the whole in
//! a language read from the right, where the first column is at the right.

use dukui::layout::{Point, Rect, Size, Vector};
use settings_file::desktop::At;

use super::Id;
use super::edit::Change;
use super::keys::Arrow;

/// The height of a line of a name.
pub const LINE: f64 = 15.0;

/// The room of a cell above its icon.
pub const ABOVE: f64 = 4.0;

/// The room of a cell under the second line of its name.
const BELOW: f64 = 2.0;

/// The narrowest a cell is, and how much wider than its icon a wide one.
const NARROWEST: f64 = 76.0;
const BESIDE: f64 = 28.0;

/// The room between two columns, and before the first cell.
const BETWEEN: f64 = 14.0;
const MARGIN: f64 = 16.0;

/// The cells of a work area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// How large the box of an icon and its name is.
    cell: Size,
    /// From one cell to the next, across and down.
    pitch: Size,
    columns: u32,
    rows: u32,
}

impl Grid {
    /// The grid of a work area of the size `area` for icons `icon` across.
    #[must_use]
    pub fn new(area: Size, icon: u32) -> Grid {
        let icon = f64::from(icon);
        let cell = Size::new((icon + BESIDE).max(NARROWEST), icon + ABOVE + 2.0 * LINE + BELOW);
        let pitch = Size::new(cell.width + BETWEEN, cell.height);
        // One cell shows however small the screen is.
        let many = |room: f64, cell: f64, pitch: f64| {
            let fit = ((room - MARGIN - cell) / pitch).floor().max(0.0) + 1.0;
            // A screen has far fewer cells than a `u32` counts.
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fit = fit as u32;
            fit
        };
        Grid {
            cell,
            pitch,
            columns: many(area.width, cell.width, pitch.width),
            rows: many(area.height, cell.height, pitch.height),
        }
    }

    /// How many cells there are.
    #[must_use]
    pub fn cells(&self) -> usize {
        self.columns as usize * self.rows as usize
    }

    /// The box of an icon and its name.
    #[must_use]
    pub fn cell(&self) -> Size {
        self.cell
    }

    /// Where the icon at `at` lies. One past the last column or row lies in
    /// it.
    #[must_use]
    pub fn rect(&self, at: At) -> Rect {
        let at = self.held(at);
        let left = MARGIN + at.column() * self.pitch.width;
        Rect::new(Point::new(left, MARGIN + at.row() * self.pitch.height), self.cell)
    }

    /// The place of an icon whose box has its corner at `corner`.
    #[must_use]
    pub fn at(&self, corner: Point) -> At {
        let column = (corner.x - MARGIN) / self.pitch.width;
        self.held(At::new(column, (corner.y - MARGIN) / self.pitch.height))
    }

    /// `at` within the columns and rows there are.
    fn held(&self, at: At) -> At {
        let last = |many: u32| f64::from(many - 1);
        At::new(at.column().min(last(self.columns)), at.row().min(last(self.rows)))
    }

    /// Whether `at` is within the columns and rows there are.
    fn holds(&self, at: At) -> bool {
        self.held(at) == at
    }

    /// The cell that is number `index` in the order of the grid; the last
    /// one for any past it.
    fn numbered(&self, index: u64) -> At {
        let cells = u64::from(self.columns) * u64::from(self.rows);
        let index = index.min(cells - 1);
        let (column, row) = (index / u64::from(self.rows), index % u64::from(self.rows));
        At::new(column as f64, row as f64)
    }

    /// The number of the cell nearest `at` in the order of the grid.
    fn number_of(&self, at: At) -> u64 {
        let at = self.held(at);
        // Both are within the columns and rows, which are whole numbers.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (column, row) = (at.column().round() as u64, at.row().round() as u64);
        column * u64::from(self.rows) + row
    }

    /// Whether no icon of `taken` overlaps one at `at`.
    fn free(at: At, taken: &[At]) -> bool {
        let apart = |other: &At| {
            (other.column() - at.column()).abs() >= 1.0 || (other.row() - at.row()).abs() >= 1.0
        };
        taken.iter().all(apart)
    }

    /// The free cell nearest `at`, or the cell nearest it when none is free.
    #[must_use]
    pub fn nearest_free(&self, at: At, taken: &[At]) -> At {
        let want = self.rect(at).origin;
        let cells = u64::from(self.columns) * u64::from(self.rows);
        let free = (0..cells).map(|index| self.numbered(index)).filter(|&c| Grid::free(c, taken));
        let far = |cell: &At| {
            let from = self.rect(*cell).origin;
            (from.x - want.x).hypot(from.y - want.y)
        };
        let nearest = free.min_by(|a, b| far(a).total_cmp(&far(b)));
        nearest.unwrap_or_else(|| self.numbered(self.number_of(at)))
    }

    /// Where each icon of a list stands, of which `own` has the places that
    /// the file has. Arranged by itself they are in order with no gaps.
    /// Else one whose own place is on this screen has it, unless the icons
    /// line up and an earlier one is in that cell, and every other takes the
    /// first free cell.
    #[must_use]
    pub fn place(&self, own: &[Option<At>], rules: Rules) -> Vec<At> {
        if rules.arrange {
            return (0..own.len()).map(|at| self.numbered(at as u64)).collect();
        }
        let mut taken: Vec<At> = Vec::new();
        let mut placed: Vec<Option<At>> = vec![None; own.len()];
        for (place, own) in placed.iter_mut().zip(own) {
            // Off the grid a person lays one partly over another.
            let may = |at| self.holds(at) && (!rules.grid || Grid::free(at, &taken));
            *place = own.filter(|&at| may(at));
            taken.extend(*place);
        }
        let mut next = 0;
        let cells = u64::from(self.columns) * u64::from(self.rows);
        for place in &mut placed {
            if place.is_none() {
                while next < cells - 1 && !Grid::free(self.numbered(next), &taken) {
                    next += 1;
                }
                *place = Some(self.numbered(next));
                taken.extend(*place);
            }
        }
        placed.into_iter().flatten().collect()
    }
}

/// How icons are dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Whether a dropped icon goes to a cell.
    pub grid: bool,
    /// Whether they are kept in order with no gaps.
    pub arrange: bool,
}

/// An icon as it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// What it is.
    pub id: Id,
    /// Where it stands.
    pub at: At,
    /// Whether it has no place of its own yet.
    pub drifts: bool,
}

/// What a drop of the icons `moved` does, `by` as far as the pointer took
/// them, of which `pressed` is the one it held. None for a drop that
/// changes nothing.
#[must_use]
pub fn dropped(
    grid: &Grid,
    rules: Rules,
    placed: &[Placed],
    moved: &[Id],
    (pressed, by): (&Id, Vector),
) -> Option<Change> {
    let is_moved = |icon: &&Placed| moved.contains(&icon.id);
    let to = |icon: &Placed| grid.at(grid.rect(icon.at).origin + by);
    if rules.arrange {
        let held = placed.iter().find(|icon| icon.id == *pressed)?;
        let index = usize::try_from(grid.number_of(to(held))).unwrap_or(usize::MAX);
        let rest = placed.iter().filter(|icon| !is_moved(icon));
        let before = rest.skip(index).find_map(|icon| icon.id.app()).map(str::to_owned);
        let launchers = apps(placed.iter().filter(is_moved));
        return (!launchers.is_empty()).then_some(Change::Insert { launchers, before });
    }
    let mut taken: Vec<At> =
        placed.iter().filter(|icon| !is_moved(icon)).map(|icon| icon.at).collect();
    let mut places = Vec::new();
    for icon in placed.iter().filter(is_moved) {
        let at = if rules.grid { grid.nearest_free(to(icon), &taken) } else { to(icon) };
        taken.push(at);
        places.push((icon.id.clone(), at));
    }
    places.extend(kept(placed, moved));
    Some(Change::Place(places))
}

/// The launchers of those of `icons` that are apps.
fn apps<'a>(icons: impl Iterator<Item = &'a Placed>) -> Vec<String> {
    icons.filter_map(|icon| icon.id.app().map(str::to_owned)).collect()
}

/// Where the icons with no place of their own stand once those of `leaving`
/// have left their cells: where they are, and not in a cell that is left.
#[must_use]
pub fn kept(placed: &[Placed], leaving: &[Id]) -> Vec<(Id, At)> {
    let stay = placed.iter().filter(|icon| icon.drifts && !leaving.contains(&icon.id));
    stay.map(|icon| (icon.id.clone(), icon.at)).collect()
}

/// The place of an icon that is dropped at `point` of the work area, with
/// the others of `placed` where they are.
#[must_use]
pub fn place_at(grid: &Grid, rules: Rules, placed: &[Placed], point: Point) -> At {
    let cell = grid.cell();
    let at = grid.at(Point::new(point.x - cell.width / 2.0, point.y - cell.height / 2.0));
    let taken: Vec<At> = placed.iter().map(|icon| icon.at).collect();
    if rules.grid { grid.nearest_free(at, &taken) } else { at }
}

/// What brings the app with `launcher` to the desktop at `point` of the
/// work area.
#[must_use]
pub fn added(grid: &Grid, rules: Rules, placed: &[Placed], launcher: &str, point: Point) -> Change {
    let launcher = launcher.to_owned();
    if rules.arrange {
        let at = place_at(grid, Rules { grid: false, ..rules }, placed, point);
        let index = usize::try_from(grid.number_of(at)).unwrap_or(usize::MAX);
        let before = placed.iter().skip(index).find_map(|icon| icon.id.app()).map(str::to_owned);
        return Change::Add { launcher, at: None, before };
    }
    let at = place_at(grid, rules, placed, point);
    Change::Add { launcher, at: Some(at), before: None }
}

/// What lines every icon of `placed` up on a cell.
#[must_use]
pub fn lined_up(grid: &Grid, placed: &[Placed]) -> Change {
    let mut taken = Vec::new();
    let mut places = Vec::new();
    for icon in placed {
        let at = grid.nearest_free(icon.at, &taken);
        taken.push(at);
        places.push((icon.id.clone(), at));
    }
    Change::Place(places)
}

/// Where the icons stand once those of `moved` have gone one place `way`:
/// in the order where they arrange themselves, on a grid to the next place
/// with room for all of them, and else one cell. None if they cannot go: the
/// apps alone have an order of the person's.
#[must_use]
pub fn stepped(
    grid: &Grid,
    rules: Rules,
    placed: &[Placed],
    moved: &[Id],
    way: Arrow,
) -> Option<Vec<Placed>> {
    let is_moved = |icon: &Placed| moved.contains(&icon.id);
    if rules.arrange {
        let is_app = |icon: &Placed| icon.id.app().is_some();
        let first = placed.iter().position(is_app)?;
        let last = placed.iter().rposition(is_app)?;
        if !moved.iter().all(|id| id.app().is_some()) {
            return None;
        }
        let held = placed.iter().position(is_moved)?;
        let rows = grid.rows as isize;
        let by = match way {
            Arrow::Up => -1,
            Arrow::Down => 1,
            Arrow::Back => -rows,
            Arrow::Ahead => rows,
        };
        let (block, mut order): (Vec<Placed>, Vec<Placed>) =
            placed.iter().cloned().partition(is_moved);
        let most = (last + 1).saturating_sub(block.len());
        let to = held.saturating_add_signed(by).clamp(first, most.max(first));
        order.splice(to..to, block);
        for (at, icon) in (0..).zip(&mut order) {
            icon.at = grid.numbered(at);
        }
        let same = order.iter().map(|icon| &icon.id);
        return (!same.eq(placed.iter().map(|icon| &icon.id))).then_some(order);
    }
    let (across, down) = match way {
        Arrow::Up => (0.0, -1.0),
        Arrow::Down => (0.0, 1.0),
        Arrow::Back => (-1.0, 0.0),
        Arrow::Ahead => (1.0, 0.0),
    };
    let stay: Vec<At> = placed.iter().filter(|icon| !is_moved(icon)).map(|icon| icon.at).collect();
    let by = |icon: &Placed, cells: f64| {
        At::new(icon.at.column() + across * cells, icon.at.row() + down * cells)
    };
    // A place past an edge is held at it, which ends the look for room.
    let inside = |icon: &Placed, cells: f64| {
        let (column, row) = (icon.at.column() + across * cells, icon.at.row() + down * cells);
        column >= 0.0 && row >= 0.0 && grid.holds(At::new(column, row))
    };
    let cells = if rules.grid {
        let most = grid.columns.max(grid.rows);
        (1..=most).map(f64::from).find(|&cells| {
            let fits = |icon: &Placed| inside(icon, cells) && Grid::free(by(icon, cells), &stay);
            placed.iter().filter(|icon| is_moved(icon)).all(fits)
        })?
    } else {
        placed.iter().filter(|icon| is_moved(icon)).all(|icon| inside(icon, 1.0)).then_some(1.0)?
    };
    let went = placed.iter().map(|icon| {
        if is_moved(icon) {
            Placed { at: by(icon, cells), drifts: false, ..icon.clone() }
        } else {
            icon.clone()
        }
    });
    Some(went.collect())
}

/// What writes the places that [`stepped`] gave the icons of `moved`.
#[must_use]
pub fn step_change(rules: Rules, placed: &[Placed], moved: &[Id]) -> Change {
    let is_moved = |icon: &&Placed| moved.contains(&icon.id);
    if rules.arrange {
        let launchers = apps(placed.iter().filter(is_moved));
        let after = placed.iter().skip_while(|icon| !is_moved(icon)).find(|icon| !is_moved(icon));
        let before = after.and_then(|icon| icon.id.app()).map(str::to_owned);
        return Change::Insert { launchers, before };
    }
    let went = placed.iter().filter(is_moved).map(|icon| (icon.id.clone(), icon.at));
    Change::Place(went.chain(kept(placed, moved)).collect())
}

#[cfg(test)]
mod tests;
