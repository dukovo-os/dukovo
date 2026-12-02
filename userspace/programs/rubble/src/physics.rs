// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field of Rubble Rebound: its bricks, the paddle, the balls and the
//! falling capsules, moved in whole numbers.
//!
//! A position is in 256ths of a unit and the rules run [`STEPS_PER_SECOND`]
//! steps a second, so a seed replays the same game on every machine and at
//! every screen rate. Nothing that decides where a ball goes uses floating
//! point: angles come from a table of whole degrees and a corner's normal
//! from an integer square root.
//!
//! Each step sweeps a ball's circle along its path. The sweep tests the
//! walls, the paddle and the bricks in the grid cells the path crosses,
//! stops at the first edge or corner it meets, bounces there and goes on
//! with the rest of the step, up to [`MAX_BOUNCES`] times. Edges that face
//! another brick are never hit and a corner is hit only where the brick's
//! outline turns, so a seam between two bricks hits the nearer one alone.
//!
//! When a ball goes through a wall of bricks, start with `contact` and
//! the `never_through` tests at the bottom of this file, which throw
//! seeded balls at thin rows and corners.

/// Position units in one field unit.
pub const UNIT: i32 = 256;
/// How many steps of the rules run in a second.
pub const STEPS_PER_SECOND: u32 = 240;
/// The field's width in units.
pub const FIELD_WIDTH: i32 = 728;
/// The field's height in units.
pub const FIELD_HEIGHT: i32 = 560;
/// How many columns of bricks the field holds.
pub const COLUMNS: usize = 13;
/// How many rows of bricks a level may have.
pub const ROWS: usize = 14;
/// A brick's width in units, which a column spans.
pub const BRICK_WIDTH: i32 = 56;
/// A brick's height in units, which a row spans.
pub const BRICK_HEIGHT: i32 = 24;
/// How far from the top of the field the first row of bricks starts.
pub const WALL_TOP: i32 = 56;
/// A ball's radius in units.
pub const BALL_RADIUS: i32 = 7;
/// The paddle's top, in units from the field's top.
pub const PADDLE_TOP: i32 = 520;
/// The paddle's height in units.
pub const PADDLE_HEIGHT: i32 = 14;
/// The paddle's width in units.
pub const PADDLE_WIDTH: i32 = 96;
/// The paddle's width in units while a Wide capsule works.
pub const PADDLE_WIDE_WIDTH: i32 = 144;
/// A capsule's width in units.
pub const CAPSULE_WIDTH: i32 = 36;
/// A capsule's height in units.
pub const CAPSULE_HEIGHT: i32 = 22;
/// How fast a capsule falls, in units a second.
pub const CAPSULE_SPEED: i32 = 140;
/// The most bounces one step of one ball makes.
pub const MAX_BOUNCES: u32 = 4;
/// How many steps without progress make a ball's next bounce turn it.
pub const STALL_STEPS: u32 = 15 * STEPS_PER_SECOND;
/// The angle in degrees a stalled ball's bounce turns it by.
pub const STALL_TURN: i32 = 3;
/// The least angle in degrees from level that a bounce leaves a ball at.
pub const LEAST_ANGLE: i32 = 20;
/// The angle in degrees from straight up at either end of the paddle.
pub const END_ANGLE: i32 = 60;

/// Further out than any place in the field, for a face with no ends.
const EVERYWHERE: i64 = 1 << 40;
/// The unit of a fraction of a step: a whole step is this many.
const WHOLE: i64 = 1 << 16;
/// The sine and cosine tables are scaled by this.
const TRIG: i64 = 1 << 14;
const UNIT_WIDE: i64 = UNIT as i64;
const RADIUS: i64 = BALL_RADIUS as i64 * UNIT_WIDE;
const FIELD_RIGHT: i64 = FIELD_WIDTH as i64 * UNIT_WIDE;
const PADDLE_TOP_AT: i64 = PADDLE_TOP as i64 * UNIT_WIDE;
const PADDLE_BOTTOM_AT: i64 = (PADDLE_TOP + PADDLE_HEIGHT) as i64 * UNIT_WIDE;
/// A ball whose middle is deeper than this beside the paddle's top is
/// taken as missed rather than caught by the paddle's side.
const PADDLE_REACH: i64 = PADDLE_HEIGHT as i64 * UNIT_WIDE / 2;
/// A ball whose middle is lower than this has passed the paddle.
const LOST_BELOW: i32 = (PADDLE_TOP + PADDLE_HEIGHT + BALL_RADIUS) * UNIT;

/// The sine of whole degrees from 0 to 90, scaled by 2^14.
const SINES: [i64; 91] = [
    0, 286, 572, 857, 1143, 1428, 1713, 1997, 2280, 2563, 2845, 3126, 3406, 3686, 3964, 4240, 4516,
    4790, 5063, 5334, 5604, 5872, 6138, 6402, 6664, 6924, 7182, 7438, 7692, 7943, 8192, 8438, 8682,
    8923, 9162, 9397, 9630, 9860, 10087, 10311, 10531, 10749, 10963, 11174, 11381, 11585, 11786,
    11982, 12176, 12365, 12551, 12733, 12911, 13085, 13255, 13421, 13583, 13741, 13894, 14044,
    14189, 14330, 14466, 14598, 14726, 14849, 14968, 15082, 15191, 15296, 15396, 15491, 15582,
    15668, 15749, 15826, 15897, 15964, 16026, 16083, 16135, 16182, 16225, 16262, 16294, 16322,
    16344, 16362, 16374, 16382, 16384,
];

/// The sine of `degrees`, scaled by 2^14.
fn sine(degrees: i32) -> i64 {
    let turn = degrees.rem_euclid(360);
    match turn {
        0..=90 => SINES[turn as usize],
        91..=180 => SINES[(180 - turn) as usize],
        181..=270 => -SINES[(turn - 180) as usize],
        _ => -SINES[(360 - turn) as usize],
    }
}

/// The cosine of `degrees`, scaled by 2^14.
fn cosine(degrees: i32) -> i64 {
    sine(degrees + 90)
}

/// What a capsule gives the player when the paddle catches it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Power {
    /// The paddle is half again as wide.
    Wide,
    /// The balls slow down.
    Easy,
    /// Each ball in play splits into three.
    Triple,
    /// A ball rests on the paddle where it lands until it is sent on.
    Catch,
    /// One more life.
    Life,
}

impl Power {
    /// Every power, in the order the random numbers pick from.
    pub const ALL: [Power; 5] =
        [Power::Wide, Power::Easy, Power::Triple, Power::Catch, Power::Life];
}

/// What a cell of the wall holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cell {
    /// Nothing: a ball passes.
    Empty,
    /// A brick that never breaks and does not count toward clearing.
    Steel,
    /// A brick that breaks after enough hits.
    Brick {
        /// How many hits it takes whole: 1 plain, 2 tough, 3 hard.
        strength: u8,
        /// How many hits it still takes.
        left: u8,
        /// Whether it always drops a capsule when it breaks.
        drops: bool,
    },
}

impl Cell {
    /// Whether a ball bounces off the cell.
    pub fn is_solid(self) -> bool {
        self != Cell::Empty
    }
}

/// The wall of bricks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grid {
    cells: [[Cell; COLUMNS]; ROWS],
    breakable: u32,
}

impl Default for Grid {
    fn default() -> Grid {
        Grid { cells: [[Cell::Empty; COLUMNS]; ROWS], breakable: 0 }
    }
}

impl Grid {
    /// The wall of `rows`, from the top; rows beyond the ones given are
    /// empty.
    ///
    /// # Panics
    ///
    /// If there are more than [`ROWS`] rows.
    pub fn from_rows(rows: &[[Cell; COLUMNS]]) -> Grid {
        assert!(rows.len() <= ROWS, "a wall of {} rows", rows.len());
        let mut grid = Grid::default();
        for (row, cells) in rows.iter().enumerate() {
            for (column, &cell) in cells.iter().enumerate() {
                grid.set(column, row, cell);
            }
        }
        grid
    }

    /// Puts `cell` at `column` and `row`.
    pub fn set(&mut self, column: usize, row: usize, cell: Cell) {
        let was = matches!(self.cells[row][column], Cell::Brick { .. });
        let is = matches!(cell, Cell::Brick { .. });
        self.breakable = self.breakable + u32::from(is) - u32::from(was);
        self.cells[row][column] = cell;
    }

    /// The cell at `column` and `row`.
    pub fn cell(&self, column: usize, row: usize) -> Cell {
        self.cells[row][column]
    }

    /// How many bricks that can break are left.
    pub fn breakable(&self) -> u32 {
        self.breakable
    }

    /// Whether the cell at `column` and `row`, which may lie outside the
    /// wall, holds a brick a ball bounces off.
    fn solid_at(&self, column: i32, row: i32) -> bool {
        usize::try_from(column).ok().zip(usize::try_from(row).ok()).is_some_and(|(column, row)| {
            column < COLUMNS && row < ROWS && self.cells[row][column].is_solid()
        })
    }

    /// Takes a hit on the brick at `column` and `row`, and says whether
    /// it broke and whether it drops a capsule.
    fn hit(&mut self, column: usize, row: usize) -> Option<(bool, bool)> {
        let Cell::Brick { strength, left, drops } = self.cells[row][column] else { return None };
        if left > 1 {
            self.cells[row][column] = Cell::Brick { strength, left: left - 1, drops };
            return Some((false, drops));
        }
        self.cells[row][column] = Cell::Empty;
        self.breakable -= 1;
        Some((true, drops))
    }
}

/// A ball.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ball {
    /// The middle's place across, in 256ths of a unit.
    pub x: i32,
    /// The middle's place down, in 256ths of a unit.
    pub y: i32,
    /// The motion across in a step, in 256ths of a unit.
    pub vx: i32,
    /// The motion down in a step, in 256ths of a unit.
    pub vy: i32,
    /// Where the middle was before the last step.
    pub prev_x: i32,
    /// Where the middle was before the last step.
    pub prev_y: i32,
    /// How far the ball rests from the middle of the paddle, in 256ths
    /// of a unit, while the paddle holds it.
    pub held: Option<i32>,
    stall: u32,
}

impl Ball {
    /// A ball resting on the paddle `offset` 256ths of a unit from its
    /// middle.
    pub fn resting(paddle: &Paddle, offset: i32) -> Ball {
        let x = paddle.center + offset;
        let y = PADDLE_TOP * UNIT - RADIUS as i32;
        Ball { x, y, vx: 0, vy: 0, prev_x: x, prev_y: y, held: Some(offset), stall: 0 }
    }

    /// A ball in flight from (`x`, `y`) moving (`vx`, `vy`) a step, all
    /// in 256ths of a unit.
    pub fn flying(x: i32, y: i32, vx: i32, vy: i32) -> Ball {
        Ball { x, y, vx, vy, prev_x: x, prev_y: y, held: None, stall: 0 }
    }

    /// The same ball with its motion turned `degrees` clockwise, as the
    /// down-pointing screen axis turns it, and kept as fast.
    pub fn turned(&self, degrees: i32) -> Ball {
        let speed = magnitude(i64::from(self.vx), i64::from(self.vy));
        let (vx, vy) = rotate(i64::from(self.vx), i64::from(self.vy), degrees);
        let (vx, vy) = limit_flatness(scaled(vx, vy, speed), speed);
        Ball { vx: vx as i32, vy: vy as i32, ..self.clone() }
    }
}

/// The paddle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Paddle {
    /// The middle's place across, in 256ths of a unit.
    pub center: i32,
    /// Where the middle was before the last step.
    pub prev_center: i32,
    /// How wide the paddle is, in units.
    pub width: i32,
}

impl Default for Paddle {
    fn default() -> Paddle {
        let center = FIELD_WIDTH * UNIT / 2;
        Paddle { center, prev_center: center, width: PADDLE_WIDTH }
    }
}

impl Paddle {
    /// The middle nearest to `center` that keeps the whole paddle in the
    /// field.
    pub fn clamped(&self, center: i32) -> i32 {
        let half = self.width * UNIT / 2;
        center.clamp(half, FIELD_WIDTH * UNIT - half)
    }

    fn left(&self) -> i64 {
        i64::from(self.center) - i64::from(self.width) * UNIT_WIDE / 2
    }

    fn right(&self) -> i64 {
        i64::from(self.center) + i64::from(self.width) * UNIT_WIDE / 2
    }

    /// The angle in degrees from straight up that a ball `offset`
    /// 256ths of a unit from the middle leaves at: 0 in the middle and
    /// [`END_ANGLE`] at either end.
    pub fn angle_at(&self, offset: i32) -> i32 {
        let half = i64::from(self.width) * UNIT_WIDE / 2;
        let offset = i64::from(offset).clamp(-half, half);
        let rounding = if offset < 0 { -half / 2 } else { half / 2 };
        ((offset * i64::from(END_ANGLE) + rounding) / half) as i32
    }
}

/// A capsule on its way down.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Falling {
    /// What it gives.
    pub power: Power,
    /// The middle's place across, in 256ths of a unit.
    pub x: i32,
    /// The middle's place down, in 256ths of a unit.
    pub y: i32,
    /// Where the middle was before the last step.
    pub prev_y: i32,
    start_y: i32,
    age: u32,
}

impl Falling {
    /// A capsule that starts to fall with its middle at (`x`, `y`) units.
    pub fn from(power: Power, x: i32, y: i32) -> Falling {
        let (x, y) = (x * UNIT, y * UNIT);
        Falling { power, x, y, prev_y: y, start_y: y, age: 0 }
    }

    /// The capsule one step further down. The fall is reckoned from the
    /// start so that 140 units a second is exact over any whole second.
    fn fall(&mut self) {
        self.prev_y = self.y;
        self.age += 1;
        let down = i64::from(self.age) * i64::from(CAPSULE_SPEED) * UNIT_WIDE
            / i64::from(STEPS_PER_SECOND);
        self.y = self.start_y + down as i32;
    }
}

/// What happened to the field in a step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Touch {
    /// A ball bounced off a wall.
    Wall,
    /// A ball bounced off a steel brick.
    Steel,
    /// A ball bounced off the paddle.
    Paddle,
    /// The paddle took a ball to hold it.
    Held,
    /// A ball hit a brick that can break.
    Brick {
        /// The brick's column.
        column: usize,
        /// The brick's row.
        row: usize,
        /// Whether the hit broke it.
        broke: bool,
        /// Whether it always drops a capsule.
        drops: bool,
    },
    /// A ball passed the paddle.
    Lost,
    /// The paddle caught a capsule.
    Caught(Power),
    /// A capsule fell past the paddle.
    Missed,
}

/// The wall, the paddle, the balls and the capsules.
#[derive(Clone, Debug, Default)]
pub struct Field {
    /// The wall of bricks.
    pub grid: Grid,
    /// The paddle.
    pub paddle: Paddle,
    /// The balls, those resting on the paddle too.
    pub balls: Vec<Ball>,
    /// The capsules on their way down.
    pub falling: Vec<Falling>,
}

/// What a sweep of a ball meets.
#[derive(Clone, Copy, Debug)]
enum Surface {
    Wall,
    Brick(usize, usize),
    Paddle,
}

/// The first thing a sweep meets.
#[derive(Clone, Copy, Debug)]
struct Contact {
    /// How far along the sweep, in [`WHOLE`]ths.
    t: i64,
    /// How far the middle is from the middle of the face it hit: of two
    /// contacts at once the nearer one is the one hit.
    nearness: i64,
    surface: Surface,
    /// Where the ball's middle is at the contact.
    at: (i64, i64),
    /// Which way the surface faces, not scaled to any length.
    normal: (i64, i64),
}

/// The number of whole 256ths of a unit `value` is, rounded down.
fn floor_div(value: i64, by: i64) -> i64 {
    value.div_euclid(by)
}

/// The length of the motion (`x`, `y`), rounded down.
fn magnitude(x: i64, y: i64) -> i64 {
    (x * x + y * y).isqrt()
}

/// The motion (`x`, `y`) with its length changed to `length`, each part
/// rounded to the nearest whole.
fn scaled(x: i64, y: i64, length: i64) -> (i64, i64) {
    let own = magnitude(x, y);
    if own == 0 {
        return (0, -length);
    }
    let round = |part: i64| (part * length + own / 2 * part.signum()) / own;
    (round(x), round(y))
}

/// The motion (`x`, `y`) turned `degrees` clockwise on the screen.
fn rotate(x: i64, y: i64, degrees: i32) -> (i64, i64) {
    let (sin, cos) = (sine(degrees), cosine(degrees));
    let half = TRIG / 2;
    ((x * cos - y * sin + half) >> 14, (x * sin + y * cos + half) >> 14)
}

/// The motion turned, if it is flatter than [`LEAST_ANGLE`] degrees
/// from level, to that angle, keeping its direction and `length`.
fn limit_flatness((x, y): (i64, i64), length: i64) -> (i64, i64) {
    let (sin, cos) = (sine(LEAST_ANGLE), cosine(LEAST_ANGLE));
    if y.abs() * cos >= x.abs() * sin {
        return (x, y);
    }
    let rise = (length * sin + TRIG / 2) >> 14;
    let run = (length * cos + TRIG / 2) >> 14;
    let up = if y > 0 { 1 } else { -1 };
    (if x < 0 { -run } else { run }, up * rise)
}

/// Where a ball whose middle starts at `from` and moves `along`, with
/// the radius [`RADIUS`], first meets the flat face whose plane is
/// `plane` on the main axis and which spans `low` to `high` on the
/// other. `from_below` says whether the ball comes from lower values of
/// the main axis. The result is the time and the place across the face.
fn meet_plane(
    (main, cross): (i64, i64),
    (along_main, along_cross): (i64, i64),
    (plane, low, high): (i64, i64, i64),
    from_below: bool,
) -> Option<(i64, i64)> {
    let sign = if from_below { 1 } else { -1 };
    let (main, along_main, plane) = (sign * main, sign * along_main, sign * plane);
    if along_main <= 0 {
        return None;
    }
    let reach = plane - main;
    if reach < 0 || reach > along_main {
        return None;
    }
    let across = cross * along_main + along_cross * reach;
    if across < low * along_main || across > high * along_main {
        return None;
    }
    Some((reach * WHOLE / along_main, floor_div(across, along_main)))
}

/// Where a ball whose middle starts at `from` and moves `along` first
/// comes within [`RADIUS`] of the point `corner`, and the middle's place
/// then, pushed out to at least that far.
fn meet_corner(
    from: (i64, i64),
    along: (i64, i64),
    corner: (i64, i64),
) -> Option<(i64, (i64, i64))> {
    let (fx, fy) = (from.0 - corner.0, from.1 - corner.1);
    let toward = fx * along.0 + fy * along.1;
    if toward >= 0 {
        return None;
    }
    let length_squared = along.0 * along.0 + along.1 * along.1;
    let gap = fx * fx + fy * fy - RADIUS * RADIUS;
    let t = if gap <= 0 {
        0
    } else {
        let room = toward * toward - length_squared * gap;
        if room < 0 {
            return None;
        }
        let entry = -toward - room.isqrt();
        let t = entry * WHOLE / length_squared;
        if t > WHOLE {
            return None;
        }
        t
    };
    let middle = (from.0 + along.0 * t / WHOLE, from.1 + along.1 * t / WHOLE);
    Some((t, pushed_out(middle, corner)))
}

/// `middle` moved straight away from `corner`, if need be, to a
/// distance of more than [`RADIUS`], each part rounded away from the
/// corner so that the circle never ends up inside the corner.
fn pushed_out(middle: (i64, i64), corner: (i64, i64)) -> (i64, i64) {
    let (dx, dy) = (middle.0 - corner.0, middle.1 - corner.1);
    let length = magnitude(dx, dy);
    if length > RADIUS {
        return middle;
    }
    if length == 0 {
        return (corner.0, corner.1 - RADIUS - 1);
    }
    let away = |part: i64| part.signum() * ((part.abs() * (RADIUS + 1) + length - 1) / length);
    (corner.0 + away(dx), corner.1 + away(dy))
}

impl Field {
    /// A field with `grid`, the paddle in the middle and no balls.
    pub fn new(grid: Grid) -> Field {
        Field { grid, ..Field::default() }
    }

    /// Changes the speed of every ball in flight to `speed`, in 256ths
    /// of a unit a step, keeping its direction.
    pub fn set_speed(&mut self, speed: i32) {
        for ball in self.balls.iter_mut().filter(|ball| ball.held.is_none()) {
            let (vx, vy) = scaled(i64::from(ball.vx), i64::from(ball.vy), i64::from(speed));
            (ball.vx, ball.vy) = (vx as i32, vy as i32);
        }
    }

    /// Sends the balls the paddle holds on their way at `speed`, in
    /// 256ths of a unit a step, at the angle of the place each rests at.
    pub fn release(&mut self, speed: i32) {
        for ball in &mut self.balls {
            let Some(offset) = ball.held.take() else { continue };
            let angle = self.paddle.angle_at(offset);
            let speed = i64::from(speed);
            ball.vx = ((speed * sine(angle) + TRIG / 2) >> 14) as i32;
            ball.vy = -(((speed * cosine(angle)) + TRIG / 2) >> 14) as i32;
            ball.stall = 0;
        }
    }

    /// One step of the rules: the paddle goes to the place nearest
    /// `paddle_center` it can stand at, the balls and capsules move, and
    /// what happens is added to `touches`. When `catching`, the paddle
    /// holds a ball it meets.
    pub fn step(&mut self, paddle_center: i32, catching: bool, touches: &mut Vec<Touch>) {
        self.paddle.prev_center = self.paddle.center;
        self.paddle.center = self.paddle.clamped(paddle_center);
        let mut lost = false;
        for index in 0..self.balls.len() {
            let ball = &mut self.balls[index];
            ball.prev_x = ball.x;
            ball.prev_y = ball.y;
            if let Some(offset) = ball.held {
                let limit = self.paddle.width * UNIT / 2;
                let offset = offset.clamp(-limit, limit);
                ball.held = Some(offset);
                ball.x = self.paddle.center + offset;
                continue;
            }
            lost |= self.advance(index, catching, touches);
        }
        if lost {
            self.balls.retain(|ball| ball.y <= LOST_BELOW);
        }
        self.drop_capsules(touches);
    }

    /// Moves capsules down, catches those on the paddle and drops those
    /// that passed it.
    fn drop_capsules(&mut self, touches: &mut Vec<Touch>) {
        let paddle = (self.paddle.left(), self.paddle.right());
        let half_width = i64::from(CAPSULE_WIDTH) * UNIT_WIDE / 2;
        let half_height = i64::from(CAPSULE_HEIGHT) * UNIT_WIDE / 2;
        self.falling.retain_mut(|capsule| {
            capsule.fall();
            let (x, y) = (i64::from(capsule.x), i64::from(capsule.y));
            let across = x + half_width >= paddle.0 && x - half_width <= paddle.1;
            if across && y + half_height >= PADDLE_TOP_AT && y - half_height <= PADDLE_BOTTOM_AT {
                touches.push(Touch::Caught(capsule.power));
                return false;
            }
            if y - half_height > i64::from(FIELD_HEIGHT) * UNIT_WIDE {
                touches.push(Touch::Missed);
                return false;
            }
            true
        });
    }

    /// Moves the ball at `index` one step, bouncing as it meets things,
    /// and says whether it passed the paddle.
    fn advance(&mut self, index: usize, catching: bool, touches: &mut Vec<Touch>) -> bool {
        let mut ball = self.balls[index].clone();
        ball.stall = ball.stall.saturating_add(1);
        let mut left = WHOLE;
        for bounces in 0..=MAX_BOUNCES {
            let along = (i64::from(ball.vx) * left / WHOLE, i64::from(ball.vy) * left / WHOLE);
            let from = (i64::from(ball.x), i64::from(ball.y));
            let Some(contact) = self.contact(from, along) else {
                ball.x += along.0 as i32;
                ball.y += along.1 as i32;
                break;
            };
            (ball.x, ball.y) = (contact.at.0 as i32, contact.at.1 as i32);
            if bounces == MAX_BOUNCES {
                break;
            }
            left = left * (WHOLE - contact.t) / WHOLE;
            if !self.respond(&mut ball, contact, catching, touches) {
                break;
            }
        }
        let lost = ball.y > LOST_BELOW;
        if lost {
            touches.push(Touch::Lost);
        }
        self.balls[index] = ball;
        lost
    }

    /// Bounces `ball` off what `contact` found, and says whether it goes
    /// on moving.
    fn respond(
        &mut self,
        ball: &mut Ball,
        contact: Contact,
        catching: bool,
        touches: &mut Vec<Touch>,
    ) -> bool {
        let speed = magnitude(i64::from(ball.vx), i64::from(ball.vy));
        let mut progress = false;
        match contact.surface {
            Surface::Paddle => {
                let offset = ball.x - self.paddle.center;
                if catching {
                    let limit = self.paddle.width * UNIT / 2;
                    ball.held = Some(offset.clamp(-limit, limit));
                    (ball.vx, ball.vy) = (0, 0);
                    ball.stall = 0;
                    touches.push(Touch::Held);
                    return false;
                }
                let angle = self.paddle.angle_at(offset);
                ball.vx = ((speed * sine(angle) + TRIG / 2) >> 14) as i32;
                ball.vy = -(((speed * cosine(angle)) + TRIG / 2) >> 14) as i32;
                ball.stall = 0;
                touches.push(Touch::Paddle);
                return true;
            }
            Surface::Wall => touches.push(Touch::Wall),
            Surface::Brick(column, row) => match self.grid.hit(column, row) {
                Some((broke, drops)) => {
                    progress = broke;
                    touches.push(Touch::Brick { column, row, broke, drops });
                }
                None => touches.push(Touch::Steel),
            },
        }
        let (vx, vy) = (i64::from(ball.vx), i64::from(ball.vy));
        let (nx, ny) = contact.normal;
        let toward = vx * nx + vy * ny;
        let normal_squared = nx * nx + ny * ny;
        let (vx, vy) =
            (vx - 2 * toward * nx / normal_squared, vy - 2 * toward * ny / normal_squared);
        let mut motion = scaled(vx, vy, speed);
        if progress {
            ball.stall = 0;
        } else if ball.stall >= STALL_STEPS {
            let (turned_x, turned_y) = rotate(motion.0, motion.1, STALL_TURN);
            motion = scaled(turned_x, turned_y, speed);
            ball.stall = 0;
        }
        let (vx, vy) = limit_flatness(motion, speed);
        (ball.vx, ball.vy) = (vx as i32, vy as i32);
        true
    }

    /// The first thing a ball whose middle is at `from` meets as it
    /// moves `along`: the walls, the paddle and the bricks in the cells
    /// the path crosses.
    fn contact(&self, from: (i64, i64), along: (i64, i64)) -> Option<Contact> {
        let mut first: Option<Contact> = None;
        let mut consider = |candidate: Contact| {
            let earlier = first
                .is_none_or(|best| (candidate.t, candidate.nearness) < (best.t, best.nearness));
            if earlier {
                first = Some(candidate);
            }
        };
        Self::wall_contacts(from, along, &mut consider);
        self.paddle_contacts(from, along, &mut consider);
        self.brick_contacts(from, along, &mut consider);
        first
    }

    fn wall_contacts(from: (i64, i64), along: (i64, i64), consider: &mut impl FnMut(Contact)) {
        let walls = [
            // The left wall, the right wall and the top, as the ball's
            // middle meets them one radius in.
            ((from.0, from.1), (along.0, along.1), RADIUS, false, (1, 0), true),
            ((from.0, from.1), (along.0, along.1), FIELD_RIGHT - RADIUS, true, (-1, 0), true),
            ((from.1, from.0), (along.1, along.0), RADIUS, false, (0, 1), false),
        ];
        for (center, motion, plane, from_below, normal, sideways) in walls {
            // A ball already past a wall's plane is taken to touch it at once.
            let past = if from_below { center.0 > plane } else { center.0 < plane };
            let met = if past {
                let moving_in = if from_below { motion.0 > 0 } else { motion.0 < 0 };
                moving_in.then_some((0, center.1))
            } else {
                meet_plane(center, motion, (plane, -EVERYWHERE, EVERYWHERE), from_below)
            };
            let Some((t, cross)) = met else { continue };
            let at = if sideways { (plane, cross) } else { (cross, plane) };
            consider(Contact { t, nearness: 0, surface: Surface::Wall, at, normal });
        }
    }

    fn paddle_contacts(
        &self,
        from: (i64, i64),
        along: (i64, i64),
        consider: &mut impl FnMut(Contact),
    ) {
        if along.1 <= 0 {
            return;
        }
        let (left, right) = (self.paddle.left(), self.paddle.right());
        let plane = PADDLE_TOP_AT - RADIUS;
        let face = if from.1 > plane && from.1 < PADDLE_TOP_AT + PADDLE_REACH {
            (left <= from.0 && from.0 <= right).then_some((0, from.0))
        } else {
            meet_plane((from.1, from.0), (along.1, along.0), (plane, left, right), true)
        };
        if let Some((t, x)) = face {
            consider(Contact {
                t,
                nearness: 0,
                surface: Surface::Paddle,
                at: (x, plane),
                normal: (0, -1),
            });
        }
        for corner in [(left, PADDLE_TOP_AT), (right, PADDLE_TOP_AT)] {
            if from.1 > corner.1 {
                continue;
            }
            if let Some((t, at)) = meet_corner(from, along, corner) {
                consider(Contact {
                    t,
                    nearness: 1,
                    surface: Surface::Paddle,
                    at,
                    normal: (at.0 - corner.0, at.1 - corner.1),
                });
            }
        }
    }

    fn brick_contacts(
        &self,
        from: (i64, i64),
        along: (i64, i64),
        consider: &mut impl FnMut(Contact),
    ) {
        let brick_width = i64::from(BRICK_WIDTH) * UNIT_WIDE;
        let brick_height = i64::from(BRICK_HEIGHT) * UNIT_WIDE;
        let wall_top = i64::from(WALL_TOP) * UNIT_WIDE;
        let last = (from.0.max(from.0 + along.0) + RADIUS, from.1.max(from.1 + along.1) + RADIUS);
        let first = (from.0.min(from.0 + along.0) - RADIUS, from.1.min(from.1 + along.1) - RADIUS);
        if last.1 < wall_top {
            return;
        }
        let columns = (floor_div(first.0, brick_width).max(0), floor_div(last.0, brick_width));
        let rows = (
            floor_div(first.1 - wall_top, brick_height).max(0),
            floor_div(last.1 - wall_top, brick_height),
        );
        for row in rows.0..=rows.1.min(ROWS as i64 - 1) {
            for column in columns.0..=columns.1.min(COLUMNS as i64 - 1) {
                let (column, row) = (column as usize, row as usize);
                if !self.grid.cell(column, row).is_solid() {
                    continue;
                }
                let rect = (
                    column as i64 * brick_width,
                    wall_top + row as i64 * brick_height,
                    (column as i64 + 1) * brick_width,
                    wall_top + (row as i64 + 1) * brick_height,
                );
                self.brick_edges(from, along, (column, row), rect, consider);
            }
        }
    }

    /// The contacts with one brick: its faces that look onto open space
    /// and its corners where two such faces meet.
    fn brick_edges(
        &self,
        from: (i64, i64),
        along: (i64, i64),
        (column, row): (usize, usize),
        (left, top, right, bottom): (i64, i64, i64, i64),
        consider: &mut impl FnMut(Contact),
    ) {
        let (c, r) = (column as i32, row as i32);
        let open = |dc: i32, dr: i32| !self.grid.solid_at(c + dc, r + dr);
        let (above, below, before, after) = (open(0, -1), open(0, 1), open(-1, 0), open(1, 0));
        let surface = Surface::Brick(column, row);
        let middle = ((left + right) / 2, (top + bottom) / 2);
        if above
            && let Some((t, x)) =
                meet_plane((from.1, from.0), (along.1, along.0), (top - RADIUS, left, right), true)
        {
            consider(Contact {
                t,
                nearness: (x - middle.0).abs(),
                surface,
                at: (x, top - RADIUS),
                normal: (0, -1),
            });
        }
        if below
            && let Some((t, x)) = meet_plane(
                (from.1, from.0),
                (along.1, along.0),
                (bottom + RADIUS, left, right),
                false,
            )
        {
            consider(Contact {
                t,
                nearness: (x - middle.0).abs(),
                surface,
                at: (x, bottom + RADIUS),
                normal: (0, 1),
            });
        }
        if before && let Some((t, y)) = meet_plane(from, along, (left - RADIUS, top, bottom), true)
        {
            consider(Contact {
                t,
                nearness: (y - middle.1).abs(),
                surface,
                at: (left - RADIUS, y),
                normal: (-1, 0),
            });
        }
        if after && let Some((t, y)) = meet_plane(from, along, (right + RADIUS, top, bottom), false)
        {
            consider(Contact {
                t,
                nearness: (y - middle.1).abs(),
                surface,
                at: (right + RADIUS, y),
                normal: (1, 0),
            });
        }
        let corners = [
            (left, top, above && before),
            (right, top, above && after),
            (left, bottom, below && before),
            (right, bottom, below && after),
        ];
        for (x, y, convex) in corners {
            if !convex {
                continue;
            }
            if let Some((t, at)) = meet_corner(from, along, (x, y)) {
                let nearness = (at.0 - middle.0).abs() + (at.1 - middle.1).abs();
                consider(Contact { t, nearness, surface, at, normal: (at.0 - x, at.1 - y) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use game_kit::random::Random;

    use super::*;

    const PLAIN: Cell = Cell::Brick { strength: 1, left: 1, drops: false };
    const HARD: Cell = Cell::Brick { strength: 3, left: 3, drops: false };

    /// A field with `bricks` in it and one ball in flight from (`x`, `y`)
    /// units moving (`vx`, `vy`) in 256ths of a unit a step.
    fn field_with(bricks: &[(usize, usize, Cell)], ball: (i32, i32, i32, i32)) -> Field {
        let mut grid = Grid::default();
        for &(column, row, cell) in bricks {
            grid.set(column, row, cell);
        }
        let mut field = Field::new(grid);
        field.balls.push(Ball::flying(ball.0 * UNIT, ball.1 * UNIT, ball.2, ball.3));
        field
    }

    fn step(field: &mut Field) -> Vec<Touch> {
        let mut touches = Vec::new();
        field.step(field.paddle.center, false, &mut touches);
        touches
    }

    /// Steps until `done` is true of the first ball, at most 2000 times,
    /// and returns every touch on the way.
    fn run(field: &mut Field, done: impl Fn(&Ball) -> bool) -> Vec<Touch> {
        let mut all = Vec::new();
        for _ in 0..2000 {
            all.extend(step(field));
            if done(&field.balls[0]) {
                return all;
            }
        }
        panic!("the ball did not get there: {:?}", field.balls[0]);
    }

    fn angle_from_level(ball: &Ball) -> f64 {
        f64::from(ball.vy).abs().atan2(f64::from(ball.vx).abs()).to_degrees()
    }

    fn speed_of(ball: &Ball) -> i64 {
        magnitude(i64::from(ball.vx), i64::from(ball.vy))
    }

    #[test]
    fn the_tables_give_whole_degrees_in_every_quarter() {
        assert_eq!(sine(0), 0);
        assert_eq!(sine(30), 8192);
        assert_eq!(sine(90), 16384);
        assert_eq!(sine(150), 8192);
        assert_eq!(sine(210), -8192);
        assert_eq!(sine(-30), -8192);
        assert_eq!(cosine(60), 8192);
        assert_eq!(cosine(180), -16384);
        assert_eq!(cosine(360), 16384);
    }

    #[test]
    fn a_ball_bounces_off_the_left_wall() {
        let mut field = field_with(&[], (20, 300, -400, -300));
        let touches = run(&mut field, |ball| ball.vx > 0);
        assert_eq!(touches, [Touch::Wall]);
        let ball = &field.balls[0];
        assert!(ball.x >= BALL_RADIUS * UNIT);
        assert_eq!(ball.vy, -300);
    }

    #[test]
    fn a_ball_bounces_off_the_right_wall_and_the_top() {
        let mut field = field_with(&[], (700, 300, 400, -300));
        let touches = run(&mut field, |ball| ball.vx < 0);
        assert_eq!(touches, [Touch::Wall]);
        assert!(field.balls[0].x <= (FIELD_WIDTH - BALL_RADIUS) * UNIT);
        let touches = run(&mut field, |ball| ball.vy > 0);
        assert_eq!(touches, [Touch::Wall]);
        assert!(field.balls[0].y >= BALL_RADIUS * UNIT);
    }

    #[test]
    fn a_bounce_keeps_the_ball_as_fast_as_it_was() {
        let mut field = field_with(&[], (20, 300, -400, -300));
        run(&mut field, |ball| ball.vx > 0);
        assert!((speed_of(&field.balls[0]) - 500).abs() <= 1);
    }

    #[test]
    fn the_paddle_sends_a_ball_straight_up_from_its_middle() {
        let mut field = field_with(&[], (364, 480, 0, 400));
        let touches = run(&mut field, |ball| ball.vy < 0);
        assert_eq!(touches, [Touch::Paddle]);
        let ball = &field.balls[0];
        assert_eq!(ball.vx, 0);
        assert_eq!(ball.vy, -400);
    }

    #[test]
    fn the_paddle_sends_a_ball_at_sixty_degrees_from_either_end() {
        for side in [-1, 1] {
            let mut field = field_with(&[], (364 + side * 48, 480, 0, 400));
            run(&mut field, |ball| ball.vy < 0);
            let ball = &field.balls[0];
            let from_up = f64::from(ball.vx).abs().atan2(f64::from(ball.vy).abs()).to_degrees();
            assert!((from_up - 60.0).abs() < 0.5, "{from_up}");
            assert_eq!(ball.vx.signum(), side);
            assert!((speed_of(ball) - 400).abs() <= 1);
        }
    }

    #[test]
    fn the_paddle_angle_grows_evenly_from_the_middle_to_the_end() {
        let paddle = Paddle::default();
        assert_eq!(paddle.angle_at(0), 0);
        assert_eq!(paddle.angle_at(24 * UNIT), 30);
        assert_eq!(paddle.angle_at(-24 * UNIT), -30);
        assert_eq!(paddle.angle_at(48 * UNIT), 60);
        assert_eq!(paddle.angle_at(500 * UNIT), 60);
    }

    #[test]
    fn a_ball_at_the_paddles_corner_bounces_away_from_it() {
        let right = 364 + 48;
        let mut field = field_with(&[], (right + 3, 480, 0, 400));
        let touches = run(&mut field, |ball| ball.vy < 0);
        assert_eq!(touches, [Touch::Paddle]);
        assert!(field.balls[0].vx > 0);
    }

    #[test]
    fn a_ball_beside_the_paddle_is_lost() {
        let mut field = field_with(&[], (364 + 48 + 20, 480, 0, 400));
        let mut touches = Vec::new();
        for _ in 0..400 {
            touches.extend(step(&mut field));
        }
        assert_eq!(touches, [Touch::Lost]);
        assert!(field.balls.is_empty());
    }

    #[test]
    fn a_ball_that_passes_the_paddle_is_lost_and_taken_out() {
        let mut field = field_with(&[], (100, 480, 0, 400));
        let mut touches = Vec::new();
        for _ in 0..400 {
            touches.extend(step(&mut field));
            if field.balls.is_empty() {
                break;
            }
        }
        assert_eq!(touches, [Touch::Lost]);
        assert!(field.balls.is_empty());
    }

    #[test]
    fn a_catching_paddle_holds_the_ball_where_it_lands() {
        let mut field = field_with(&[], (364 + 30, 480, 0, 400));
        let mut touches = Vec::new();
        for _ in 0..200 {
            field.step(field.paddle.center, true, &mut touches);
        }
        assert_eq!(touches, [Touch::Held]);
        let ball = &field.balls[0];
        assert_eq!(ball.held, Some(ball.x - field.paddle.center));
        assert!((ball.held.unwrap() - 30 * UNIT).abs() <= UNIT);
        assert_eq!((ball.vx, ball.vy), (0, 0));
    }

    #[test]
    fn a_released_ball_leaves_at_the_angle_of_its_place() {
        let mut field = Field::new(Grid::default());
        field.balls.push(Ball::resting(&field.paddle, 24 * UNIT));
        field.release(400);
        let ball = &field.balls[0];
        assert!(ball.held.is_none());
        let from_up = f64::from(ball.vx).atan2(-f64::from(ball.vy)).to_degrees();
        assert!((from_up - 30.0).abs() < 0.5, "{from_up}");
    }

    #[test]
    fn no_bounce_leaves_the_ball_flatter_than_twenty_degrees() {
        let mut field = field_with(&[], (20, 300, -500, -20));
        run(&mut field, |ball| ball.vx > 0);
        let angle = angle_from_level(&field.balls[0]);
        assert!(angle >= 19.9, "{angle}");
        assert!(angle <= 20.5, "{angle}");
        assert!((speed_of(&field.balls[0]) - 500).abs() <= 1);
    }

    #[test]
    fn a_ball_hitting_a_brick_from_below_turns_back_and_the_brick_takes_the_hit() {
        let mut field = field_with(&[(5, 3, HARD)], (5 * 56 + 28, 200, 0, -300));
        let touches = run(&mut field, |ball| ball.vy > 0);
        assert_eq!(touches, [Touch::Brick { column: 5, row: 3, broke: false, drops: false }]);
        assert_eq!(field.grid.cell(5, 3), Cell::Brick { strength: 3, left: 2, drops: false });
        let bottom = (WALL_TOP + 4 * BRICK_HEIGHT + BALL_RADIUS) * UNIT;
        assert!(field.balls[0].y >= bottom);
    }

    #[test]
    fn a_brick_that_breaks_leaves_the_ball_going_on_the_same_way() {
        let mut field = field_with(&[(5, 3, PLAIN)], (5 * 56 + 28, 200, 0, -300));
        let touches = run(&mut field, |ball| ball.vy > 0);
        assert_eq!(touches, [Touch::Brick { column: 5, row: 3, broke: true, drops: false }]);
        assert_eq!(field.grid.cell(5, 3), Cell::Empty);
        assert_eq!(field.grid.breakable(), 0);
    }

    #[test]
    fn a_corner_bounces_the_ball_along_the_line_from_the_corner_to_its_middle() {
        // The ball comes straight down with its middle 4 units left of the
        // brick's top left corner, so it meets the corner and not the top.
        let corner_x = 5 * 56;
        let mut field = field_with(&[(5, 3, PLAIN)], (corner_x - 4, 100, 0, 400));
        let touches = run(&mut field, |ball| ball.vy < 0);
        assert_eq!(touches.len(), 1);
        let ball = &field.balls[0];
        // The normal runs from the corner to the middle, which is up by
        // sqrt(7^2 - 4^2) and left by 4, so a ball moving down at 400
        // leaves at (-375, -139): the straight reflection about it.
        assert!((ball.vx + 375).abs() <= 5, "{ball:?}");
        assert!((ball.vy + 139).abs() <= 5, "{ball:?}");
        assert!((speed_of(ball) - 400).abs() <= 1);
    }

    #[test]
    fn a_seam_between_two_bricks_hits_the_nearer_brick_only() {
        let seam = 5 * 56;
        for (offset, hit_column) in [(-3, 4), (3, 5)] {
            let mut field =
                field_with(&[(4, 3, HARD), (5, 3, HARD)], (seam + offset, 200, 0, -300));
            let touches = run(&mut field, |ball| ball.vy > 0);
            assert_eq!(
                touches,
                [Touch::Brick { column: hit_column, row: 3, broke: false, drops: false }]
            );
            let other = 9 - hit_column;
            assert_eq!(field.grid.cell(other, 3), HARD);
        }
    }

    #[test]
    fn a_ball_dead_on_a_seam_still_hits_one_brick_not_two() {
        let mut field = field_with(&[(4, 3, HARD), (5, 3, HARD)], (5 * 56, 200, 0, -300));
        let touches = run(&mut field, |ball| ball.vy > 0);
        assert_eq!(touches.len(), 1);
    }

    #[test]
    fn a_ball_sliding_along_a_row_of_bricks_does_not_hit_the_seams_inside_it() {
        let row: Vec<_> = (3..8).map(|column| (column, 3, Cell::Steel)).collect();
        let mut field = field_with(&row, (3 * 56 + 5, 70, 300, 20));
        field.balls[0].y = (WALL_TOP + 3 * BRICK_HEIGHT - BALL_RADIUS) * UNIT;
        let touches = run(&mut field, |ball| ball.x > 6 * 56 * UNIT);
        assert!(touches.len() <= 1, "{touches:?}");
    }

    #[test]
    fn steel_bounces_the_ball_and_never_takes_a_hit() {
        let mut field = field_with(&[(5, 3, Cell::Steel)], (5 * 56 + 28, 200, 0, -300));
        let touches = run(&mut field, |ball| ball.vy > 0);
        assert_eq!(touches, [Touch::Steel]);
        assert_eq!(field.grid.cell(5, 3), Cell::Steel);
        assert_eq!(field.grid.breakable(), 0);
    }

    #[test]
    fn a_ball_that_has_not_touched_anything_for_fifteen_seconds_turns_three_degrees_on_its_next_bounce()
     {
        let mut turned = field_with(&[], (20, 300, -400, -300));
        turned.balls[0].stall = STALL_TURN as u32 + STALL_STEPS;
        run(&mut turned, |ball| ball.vx > 0);
        let mut plain = field_with(&[], (20, 300, -400, -300));
        run(&mut plain, |ball| ball.vx > 0);
        let angle = |ball: &Ball| f64::from(ball.vy).atan2(f64::from(ball.vx)).to_degrees();
        let difference = (angle(&turned.balls[0]) - angle(&plain.balls[0])).abs();
        assert!((difference - 3.0).abs() < 0.3, "{difference}");
    }

    #[test]
    fn the_stall_clock_runs_in_steps_and_starts_over_at_the_paddle_and_at_a_break() {
        let mut field = field_with(&[], (364, 300, 0, 400));
        for _ in 0..100 {
            step(&mut field);
        }
        assert_eq!(field.balls[0].stall, 100);
        run(&mut field, |ball| ball.vy < 0);
        assert_eq!(field.balls[0].stall, 0);
        let mut field = field_with(&[(5, 3, PLAIN)], (5 * 56 + 28, 200, 0, -300));
        field.balls[0].stall = 500;
        run(&mut field, |ball| ball.vy > 0);
        assert_eq!(field.balls[0].stall, 0);
        let mut field = field_with(&[(5, 3, HARD)], (5 * 56 + 28, 200, 0, -300));
        field.balls[0].stall = 500;
        run(&mut field, |ball| ball.vy > 0);
        assert!(field.balls[0].stall >= 500, "a hit that does not break is no progress");
    }

    #[test]
    fn a_turned_ball_keeps_its_speed() {
        let ball = Ball::flying(0, 0, 100, -400).turned(30);
        assert!((speed_of(&ball) - speed_of(&Ball::flying(0, 0, 100, -400))).abs() <= 1);
        assert!(ball.vx > 100);
    }

    #[test]
    fn a_capsule_falls_140_units_in_a_second() {
        let mut field = Field::new(Grid::default());
        field.falling.push(Falling::from(Power::Wide, 40, 100));
        for _ in 0..STEPS_PER_SECOND {
            step(&mut field);
        }
        assert_eq!(field.falling[0].y, 240 * UNIT);
        assert_eq!(field.falling[0].prev_y, 100 * UNIT + 239 * 35840 / 240);
    }

    #[test]
    fn the_paddle_catches_a_capsule_that_reaches_it_and_misses_one_beside_it() {
        let mut field = Field::new(Grid::default());
        field.falling.push(Falling::from(Power::Catch, 364, 400));
        field.falling.push(Falling::from(Power::Life, 100, 400));
        let mut touches = Vec::new();
        for _ in 0..600 {
            field.step(field.paddle.center, false, &mut touches);
        }
        assert!(touches.contains(&Touch::Caught(Power::Catch)));
        assert!(touches.contains(&Touch::Missed));
        assert!(field.falling.is_empty());
    }

    #[test]
    fn the_paddle_cannot_leave_the_field() {
        let mut field = Field::new(Grid::default());
        let mut touches = Vec::new();
        field.step(-100_000, false, &mut touches);
        assert_eq!(field.paddle.center, 48 * UNIT);
        field.paddle.width = PADDLE_WIDE_WIDTH;
        field.step(1_000_000_000, false, &mut touches);
        assert_eq!(field.paddle.center, (FIELD_WIDTH - 72) * UNIT);
    }

    #[test]
    fn a_ball_remembers_where_it_was_before_the_step() {
        let mut field = field_with(&[], (300, 300, 100, -100));
        let before = (field.balls[0].x, field.balls[0].y);
        step(&mut field);
        assert_eq!((field.balls[0].prev_x, field.balls[0].prev_y), before);
        assert_eq!(field.balls[0].x, before.0 + 100);
    }

    /// How far the middle of `ball` is from the nearest point of the
    /// brick at `column` and `row`, squared, in 256ths of a unit.
    fn distance_squared(ball: &Ball, column: usize, row: usize) -> i64 {
        let left = column as i64 * i64::from(BRICK_WIDTH * UNIT);
        let top = i64::from(WALL_TOP * UNIT) + row as i64 * i64::from(BRICK_HEIGHT * UNIT);
        let near_x = i64::from(ball.x).clamp(left, left + i64::from(BRICK_WIDTH * UNIT));
        let near_y = i64::from(ball.y).clamp(top, top + i64::from(BRICK_HEIGHT * UNIT));
        (i64::from(ball.x) - near_x).pow(2) + (i64::from(ball.y) - near_y).pow(2)
    }

    /// A wall of thin rows with gaps, isolated bricks and corners, at
    /// random.
    fn scatter(random: &mut Random) -> Grid {
        let mut grid = Grid::default();
        let bound = |n| NonZeroU32::new(n).unwrap();
        for row in 0..ROWS {
            let pattern = random.below(bound(4));
            for column in 0..COLUMNS {
                let place = match pattern {
                    0 => random.below(bound(3)) == 0,
                    1 => row % 2 == 0 && random.below(bound(5)) != 0,
                    2 => (column + row) % 2 == 0 && random.below(bound(3)) != 0,
                    _ => false,
                };
                if place {
                    let cell = if random.below(bound(4)) == 0 { Cell::Steel } else { HARD };
                    grid.set(column, row, cell);
                }
            }
        }
        grid
    }

    #[test]
    fn a_ball_at_top_speed_never_ends_a_step_inside_a_brick_or_past_one() {
        let mut random = Random::seeded(2026);
        let bound = |n| NonZeroU32::new(n).unwrap();
        let top_speed = 920 * 256 / 240;
        for throw in 0..720 {
            let mut field = Field::new(scatter(&mut random));
            field.paddle.center = 364 * UNIT;
            let angle = (throw % 360) + (random.below(bound(3)) as i32) - 1;
            let (vx, vy) = (
                ((i64::from(top_speed) * sine(angle)) >> 14) as i32,
                ((i64::from(top_speed) * cosine(angle)) >> 14) as i32,
            );
            let x = (BALL_RADIUS + random.below(bound(714)) as i32) * UNIT;
            let y = (BALL_RADIUS + random.below(bound(500)) as i32) * UNIT;
            let spot_free = (0..ROWS).all(|row| {
                (0..COLUMNS).all(|column| {
                    !field.grid.cell(column, row).is_solid()
                        || distance_squared(&Ball::flying(x, y, 0, 0), column, row)
                            >= RADIUS_SQUARED
                })
            });
            if !spot_free {
                continue;
            }
            field.balls.push(Ball::flying(x, y, vx, vy));
            for moment in 0..500 {
                let mut touches = Vec::new();
                field.step(364 * UNIT, false, &mut touches);
                let bounces = touches
                    .iter()
                    .filter(|touch| !matches!(touch, Touch::Lost | Touch::Missed))
                    .count();
                assert!(bounces <= MAX_BOUNCES as usize, "{bounces} bounces in a step");
                let Some(ball) = field.balls.first() else { break };
                assert!(
                    ball.x >= BALL_RADIUS * UNIT && ball.x <= (FIELD_WIDTH - BALL_RADIUS) * UNIT
                );
                assert!(ball.y >= BALL_RADIUS * UNIT, "throw {throw} step {moment}: {ball:?}");
                for row in 0..ROWS {
                    for column in 0..COLUMNS {
                        if field.grid.cell(column, row).is_solid() {
                            assert!(
                                distance_squared(ball, column, row) >= RADIUS_SQUARED,
                                "throw {throw} step {moment}: {ball:?} is inside the brick at {column}, {row}"
                            );
                        }
                    }
                }
            }
        }
    }

    const RADIUS_SQUARED: i64 = RADIUS * RADIUS;

    #[test]
    fn a_ball_aimed_at_every_corner_of_a_lone_brick_at_every_angle_never_gets_in() {
        let top_speed = 920 * 256 / 240;
        let corners = [(0, 0), (1, 0), (0, 1), (1, 1)];
        for (corner_x, corner_y) in corners {
            for angle in 0..360 {
                for lateral in [-9, -5, -1, 0, 1, 5, 9] {
                    let mut field = Field::new(Grid::default());
                    field.grid.set(6, 4, PLAIN);
                    let target_x = (6 + corner_x) * BRICK_WIDTH + lateral;
                    let target_y = WALL_TOP + (4 + corner_y) * BRICK_HEIGHT;
                    let (vx, vy) = (
                        ((i64::from(top_speed) * sine(angle)) >> 14) as i32,
                        ((i64::from(top_speed) * cosine(angle)) >> 14) as i32,
                    );
                    let back = 60;
                    let (x, y) =
                        (target_x * UNIT - (back * vx) / 4, target_y * UNIT - (back * vy) / 4);
                    if x < 8 * UNIT || y < 8 * UNIT || x > 720 * UNIT || y > 500 * UNIT {
                        continue;
                    }
                    if distance_squared(&Ball::flying(x, y, 0, 0), 6, 4) < RADIUS_SQUARED {
                        continue;
                    }
                    field.balls.push(Ball::flying(x, y, vx, vy));
                    for _ in 0..80 {
                        step(&mut field);
                        let Some(ball) = field.balls.first() else { break };
                        if field.grid.cell(6, 4).is_solid() {
                            assert!(distance_squared(ball, 6, 4) >= RADIUS_SQUARED);
                        }
                    }
                }
            }
        }
    }
}
