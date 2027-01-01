// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels of a sign-in screen, and where each control lies in them.
//!
//! [`draw`] paints a [`View`] as windowd(1) paints its own panels: the
//! colors and the faces come from the theme (window-frame), the boxes
//! and the text from window-frame's canvas, and every length is in
//! points that the zoom turns into the pixels of the screen. The
//! picture is opaque everywhere, because sessiond(8) puts it straight
//! on an XRGB8888 screen. [`Drawn::controls`] is what the pointer
//! tests hit: the same controls as [`View::controls`], each with the
//! rectangle it was drawn in.
//!
//! There is no wallpaper yet: the ground is the theme's ground with a
//! gentle shade from the top of the screen to its bottom. A prompt
//! stands over the person's own desktop instead, blurred and dimmed
//! ([`crate::backdrop`]), when sessiond(8) has a picture of it. Where a
//! screen looks wrong, draw the view on the host with the built-in
//! theme and compare it with the mockups of plan 22a.

use window_frame::canvas::{Canvas, Colour, Line, PIXEL, Rect, all_round, shown_over};
use window_frame::letters::{Face, Letters, fitted, middle};
use window_frame::level::{self, BATTERY_BOX, BatteryColors};
use window_frame::theme::Fill;
use window_frame::{Theme, Zoom};

use crate::backdrop::Backdrop;
use crate::secret::{RECOVERY_KEY_GROUP, RECOVERY_KEY_GROUPS};
use crate::view::{
    Aid, Battery, Button, ChangePassword, Command, Control, DriveKey, Entry, Field, FieldText,
    FieldView, Files, Line as Words, Mark, NewPassword, Note, PERSON_PICTURE, POWER_MENU, Page,
    Panel, People, Person, PowerCheck, PowerItem, Prompt, Purpose, Secure, TILE_PICTURE,
    TILES_SHOWN, Unfinished, View, other_way,
};

/// What the password panel says where the secure key has to be pressed
/// first (`secure-key = "required"`).
pub const SECURE_KEY_WORDS: &str = "Press Ctrl+Alt+Delete to type your password.";

/// What a new password's page says under the person's name.
pub const NEW_PASSWORD_HEADING: &str = "Choose a new password";

/// What a prompt's foot says, for the screen reader; [`draw`] sets the
/// keys in caps.
pub const PROMPT_FOOT: &str = "To be sure this is the system asking, press Ctrl+Alt+Delete.";

/// What the tick box for a drive's key says.
pub const KEEP_WORDS: &str = "Keep it in my keyring";

/// A prompt's card, in points: its width, its width on a low screen, the
/// room at its right and left edges, and where the column beside the shield
/// starts.
const PROMPT_WIDTH: i32 = 560;
const PROMPT_WIDEST: i32 = 760;
const PROMPT_PAD: i32 = 26;
const PROMPT_COLUMN: i32 = 92;

/// How much further in than its first row the others of a file's line start,
/// in points.
const FILES_INDENT: i32 = 16;

/// How tall each of the rows under the field for a drive's key is, and that
/// of a link to another way to answer, in points.
const KEY_ROW: i32 = 30;

/// The size of the words in those rows, in tenths of a point.
const LINK_SIZE: i32 = 155;

/// The colors of the box in a prompt that shows a command or files.
const BOX_GROUND: u32 = 0x0b_121d;
const BOX_INK: u32 = 0xe8_f0fa;

/// The colors of a question's shield.
struct ShieldColors {
    fill: Fill,
    edge: Colour,
}

/// The shield where the system asks who somebody is, and where work that
/// others have open may be lost.
const SHIELD_ASKS: ShieldColors = ShieldColors {
    fill: Fill { top: Colour::rgb(0x6f_b3f5), knee: None, bottom: Colour::rgb(0x1f_5eb0) },
    edge: Colour::rgb(0xbf_e0ff),
};
const SHIELD_WARNS: ShieldColors = ShieldColors {
    fill: Fill { top: Colour::rgb(0xf5_a06f), knee: None, bottom: Colour::rgb(0xb0_4a1f) },
    edge: Colour::rgb(0xff_d9bf),
};

/// The box that the shield is drawn in, which every measure below is in.
const SHIELD_BOX: (f32, f32) = (50.0, 56.0);
/// The width of its edge, and how much white its left half is lit with.
const SHIELD_EDGE: f32 = 1.5;
const SHIELD_LIGHT: u8 = 31;
/// The padlock on it: its color, its body's corners and the width of its
/// shackle's stroke.
const SHIELD_INK: u32 = 0xf2_f7fd;
const LOCK: [(f32, f32); 2] = [(17.0, 24.0), (33.0, 37.0)];
const SHACKLE_STROKE: f32 = 2.4;

/// How many straight pieces a curve of the shield is drawn as.
const PIECES: u8 = 12;

/// The left half of the shield's edge, from the middle of its top round to
/// its tip: two straight edges, and a curve whose two handles are between
/// its ends here.
fn shield_half() -> impl DoubleEndedIterator<Item = (f32, f32)> {
    const CURVE: [(f32, f32); 4] = [(4.0, 26.0), (4.0, 40.0), (13.0, 49.0), (25.0, 54.0)];
    let curve = (0..=PIECES).map(|piece| {
        let t = f32::from(piece) / f32::from(PIECES);
        let (s, weights) = (1.0 - t, [1.0, 3.0, 3.0, 1.0]);
        let parts = [s * s * s, s * s * t, s * t * t, t * t * t];
        let mut at = (0.0, 0.0);
        for ((x, y), part) in CURVE.iter().zip(weights.iter().zip(parts).map(|(w, p)| w * p)) {
            at = (at.0 + x * part, at.1 + y * part);
        }
        at
    });
    [(25.0, 2.0), (4.0, 9.0)].into_iter().chain(curve)
}

/// The padlock's shackle: up from its body, over in half a circle, and down
/// again.
fn shackle() -> impl Iterator<Item = (f32, f32)> {
    const MIDDLE: (f32, f32) = (25.0, 20.0);
    const RADIUS: f32 = 5.0;
    let over = (0..=PIECES).map(|piece| {
        let angle = std::f32::consts::PI * f32::from(piece) / f32::from(PIECES);
        (MIDDLE.0 - RADIUS * angle.cos(), MIDDLE.1 - RADIUS * angle.sin())
    });
    let (left, right) = (MIDDLE.0 - RADIUS, MIDDLE.0 + RADIUS);
    std::iter::once((left, LOCK[0].1)).chain(over).chain([(right, LOCK[0].1)])
}

/// What a screen is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    /// The colors and sizes, in points: [`draw`] makes them the
    /// screen's own pixels with [`Look::zoom`].
    pub theme: &'a Theme,
    /// What writes the words.
    pub letters: &'a dyn Letters,
    /// How many pixels a point is across.
    pub zoom: Zoom,
    /// The person's desktop, softened, for a prompt to stand over; the
    /// theme's ground where there is none.
    pub backdrop: Option<&'a Backdrop>,
}

/// A screen drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// The pixels as B, G, R and A bytes with the colors multiplied by
    /// the alpha, `width * 4` bytes a row. Every alpha is 255.
    pub pixels: Vec<u8>,
    /// Where each control of [`View::controls`] that was drawn lies.
    pub controls: Vec<(Control, Rect)>,
}

/// The words of `button` on the page of `view`: the button that
/// changes a password says only `Change` on its own page.
pub fn button_words(view: &View, button: Button) -> &'static str {
    match (&view.page, button) {
        (Page::ChangePassword(_), Button::ChangePassword) => "Change",
        _ => button.words(),
    }
}

/// Draws `view` on a screen of `size` pixels. On a screen that has no
/// panel (`panel_here` false: the other screens of a machine with
/// several) only the ground and the clock show, and no control is
/// drawn.
pub fn draw(view: &View, look: &Look<'_>, size: (u32, u32), panel_here: bool) -> Drawn {
    let screen = Rect::new(0, 0, size.0 as i32, size.1 as i32);
    let prompt = view.page.is_over_a_session();
    let behind = look.backdrop.filter(|_| prompt);
    let mut pixels = match behind {
        Some(backdrop) => backdrop.cover(size),
        None => vec![0; Canvas::bytes_of(&screen)],
    };
    let mut scene = Scene::new(view, look, size, &mut pixels);
    if behind.is_none() {
        scene.ground();
    }
    // A prompt shows no clock, no name of the system and no corners:
    // nothing but what the system asks stands out on it.
    if !prompt {
        scene.clock(view);
    }
    if panel_here {
        let bottom = scene.page(view);
        scene.notice(view, bottom);
        if !prompt {
            scene.corners(view);
            scene.mark();
        } else if let Page::Prompt(Prompt { keyboard: Some(name), .. }) = &view.page {
            scene.keyboard(name);
        }
    }
    scene.focus_ring();
    // The level is over everything, the focus ring too.
    let level = view.level.filter(|_| panel_here).map(|level| scene.level(&level));
    let controls = scene.controls;
    if let Some((rect, over)) = level {
        lay_over(&mut pixels, size, rect, &over);
    }
    Drawn { pixels, controls }
}

/// Puts `over`, the premultiplied pixels of `rect`, over the opaque
/// pixels of a screen of `size`.
fn lay_over(pixels: &mut [u8], size: (u32, u32), rect: Rect, over: &[u8]) {
    let screen = Rect::new(0, 0, size.0 as i32, size.1 as i32);
    let seen = rect.shared(&screen);
    for y in seen.y..seen.bottom() {
        for x in seen.x..seen.right() {
            let own = (((y - rect.y) * rect.w + (x - rect.x)) as usize) * PIXEL;
            let at = (y as usize * size.0 as usize + x as usize) * PIXEL;
            let pixel: [u8; PIXEL] = over[own..own + PIXEL].try_into().expect("a whole pixel");
            let [red, green, blue] =
                shown_over(pixel, [pixels[at + 2], pixels[at + 1], pixels[at]]);
            pixels[at..at + PIXEL].copy_from_slice(&[blue, green, red, 255]);
        }
    }
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An outline on the ground.
    Plain,
    /// The theme's chosen color: what is done by default.
    Primary,
    /// Red: what shuts the machine down.
    Danger,
}

/// The colors of the words, taken from the theme and the ground.
#[derive(Clone, Copy)]
struct Palette {
    text: Colour,
    muted: Colour,
    wrong: Colour,
    warn: Colour,
    good: Colour,
    ring: Colour,
    high: bool,
    bright: bool,
}

impl Palette {
    fn of(theme: &Theme) -> Palette {
        let ground = theme.ground;
        let sum = u32::from(ground.red) + u32::from(ground.green) + u32::from(ground.blue);
        let (bright, high) = (sum > 3 * 128, ground == Colour::BLACK);
        let (wrong, warn, good) = if bright {
            (0x9a_1b0a, 0x7a_5200, 0x1f_6b34)
        } else if high {
            (0xff_8c8c, 0xff_d166, 0xb8_ffb8)
        } else {
            (0xff_b4a8, 0xf4_d46a, 0x9b_d8a8)
        };
        let panel = &theme.panel;
        Palette {
            text: panel.words,
            muted: panel.key,
            wrong: Colour::rgb(wrong),
            warn: Colour::rgb(warn),
            good: Colour::rgb(good),
            ring: if bright { panel.words } else { panel.chosen_line },
            high,
            bright,
        }
    }
}

/// What is drawn on, and what is known of it so far.
struct Scene<'a> {
    canvas: Canvas<'a>,
    theme: Theme,
    letters: &'a dyn Letters,
    zoom: Zoom,
    palette: Palette,
    size: (i32, i32),
    focus: Option<Control>,
    aids: [bool; 5],
    reachable: Vec<Control>,
    controls: Vec<(Control, Rect)>,
    radii: Vec<i32>,
}

impl<'a> Scene<'a> {
    fn new(view: &View, look: &Look<'a>, size: (u32, u32), pixels: &'a mut [u8]) -> Scene<'a> {
        let size = (size.0 as i32, size.1 as i32);
        let theme = look.theme.zoomed(look.zoom);
        Scene {
            canvas: Canvas::over(Rect::new(0, 0, size.0, size.1), pixels),
            palette: Palette::of(&theme),
            theme,
            letters: look.letters,
            zoom: look.zoom,
            size,
            focus: view.focus,
            aids: view.corners.aids.unwrap_or([false; 5]),
            reachable: view.controls(),
            controls: Vec::new(),
            radii: Vec::new(),
        }
    }

    /// `points` in pixels.
    fn p(&self, points: i32) -> i32 {
        self.zoom.pixels(points)
    }

    /// The face of letters `points` high.
    fn face(&self, points: i32, weight: u16) -> Face {
        Face::of(self.p(points) * 10, weight)
    }

    /// The face of letters `tenths` of a point high.
    fn fine(&self, tenths: i32, weight: u16) -> Face {
        Face::of(self.p(tenths), weight)
    }

    /// The width of a line, in pixels, that the theme draws with.
    fn hairline(&self) -> i32 {
        self.theme.hairline.max(1)
    }

    fn rows(&self, face: Face) -> i32 {
        self.letters.rows(face)
    }

    fn width(&self, face: Face, words: &str) -> i32 {
        self.letters.width(face, words)
    }

    /// Writes `words` with their top left corner at `at`.
    fn put(&mut self, at: (i32, i32), face: Face, words: &str, color: Colour) {
        self.letters.write(&mut self.canvas, at, face, words, color);
    }

    /// Writes `words` from column `left`, cut to `room`.
    fn left(&mut self, left: i32, top: i32, room: i32, face: Face, words: &str, color: Colour) {
        if let Some(shown) = fitted(self.letters, face, room, words) {
            self.put((left, top), face, &shown, color);
        }
    }

    /// Writes `words` around column `middle`, cut to `room`.
    fn centered(&mut self, mid: i32, top: i32, room: i32, face: Face, words: &str, color: Colour) {
        if let Some(shown) = fitted(self.letters, face, room, words) {
            let left = mid - self.width(face, &shown) / 2;
            self.put((left, top), face, &shown, color);
        }
    }

    /// `words` cut into lines that fit `room`, at their spaces.
    fn wrapped(&self, face: Face, room: i32, words: &str) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in words.split_whitespace() {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || self.width(face, &longer) <= room {
                line = longer;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// Remembers that `control` lies in `rect`, if it can be reached.
    fn register(&mut self, control: Control, rect: Rect, radius: i32) {
        if self.reachable.contains(&control) {
            self.controls.push((control, rect));
            self.radii.push(radius);
        }
    }

    /// The line around the control that has the focus, outside its
    /// rectangle, drawn last so that nothing covers it.
    fn focus_ring(&mut self) {
        let Some(focus) = self.focus else { return };
        let found =
            self.controls.iter().zip(&self.radii).find(|((control, _), _)| *control == focus);
        let Some(((_, rect), &radius)) = found else { return };
        let gap = self.p(3);
        let width = self.p(2);
        self.canvas.ring(rect.grown(gap), radius + gap, width, self.palette.ring);
    }

    /// The ground: the theme's, lighter at the top and darker below,
    /// or flat where the theme is black and white.
    fn ground(&mut self) {
        let ground = self.theme.ground;
        let (top, bottom) = if self.palette.high {
            (ground, ground)
        } else if self.palette.bright {
            (ground.towards(Colour::WHITE, 60), ground.towards(Colour::BLACK, 40))
        } else {
            (ground.towards(Colour::WHITE, 24), ground.towards(Colour::BLACK, 80))
        };
        let rows = (self.size.1 - 1).max(1);
        let screen = self.canvas.rect();
        self.canvas
            .fill_rows(screen, |y| top.towards(bottom, (y * 255 / rows).clamp(0, 255) as u8));
    }

    /// The time and the date, top left.
    fn clock(&mut self, view: &View) {
        let (face, text) = (self.face(80, 400), self.palette.text);
        let (left, top) = (self.p(58), self.p(36));
        self.put((left, top), face, &view.time, text);
        let below = top + self.rows(face) + self.p(8);
        let date = self.face(23, 400);
        self.put((self.p(60), below), date, &view.date, text);
    }

    /// The word at the bottom center, where the mark of the system
    /// stands once a picture of it can be drawn.
    fn mark(&mut self) {
        let face = self.face(28, 400);
        let top = self.size.1 - self.p(28) - self.rows(face);
        self.centered(self.size.0 / 2, top, self.size.0 / 3, face, "Dukovo", self.palette.text);
    }

    /// The line shown for a moment under the page.
    fn notice(&mut self, view: &View, bottom: i32) {
        let Some(notice) = &view.notice else { return };
        let face = self.face(15, 400);
        let top = bottom + self.p(24);
        self.centered(
            self.size.0 / 2,
            top,
            self.size.0 - self.p(80),
            face,
            notice,
            self.palette.muted,
        );
    }

    /// The page in the middle, and the row under which it ends.
    fn page(&mut self, view: &View) -> i32 {
        let top = self.size.1 / 5;
        match &view.page {
            Page::People(people) => self.people(people, top + self.p(60)),
            Page::Panel(panel) => self.panel(panel, top),
            Page::NewPassword(new) => self.new_password(new, top),
            Page::Secure(secure) => self.secure(secure, top),
            Page::ChangePassword(change) => self.change_password(change, top),
            Page::PowerCheck(check) => self.power_check(check, top),
            Page::Note(note) => self.note(note, top + self.p(60)),
            Page::Prompt(prompt) => self.prompt(prompt),
            Page::Unfinished(page) => self.unfinished(page),
        }
    }

    /// A round picture: the person's own, `picture`, when it is one of
    /// this `rect`'s side, else the placeholder with their initials. A
    /// transparent pixel of the picture shows the placeholder's ground.
    fn avatar(&mut self, rect: Rect, shown: &str, account: &str, picture: Option<&[u8]>) {
        const HUES: [(u32, u32); 4] = [
            (0x5b_9be0, 0x24_5798),
            (0x78_a85c, 0x36_612a),
            (0x8a_9098, 0x3d_4249),
            (0xc9_809e, 0x6e_3651),
        ];
        let radius = rect.w / 2;
        let blur = self.p(12);
        let shadow = Colour::BLACK.covering(120);
        self.canvas.shadow(rect.moved(0, self.p(8)), radius, blur, shadow, rect.grown(3 * blur));
        let edge = (rect.w * 4 / 144).max(self.hairline());
        let rim = if self.palette.high { Colour::WHITE } else { Colour::rgb(0xe8_f0fc) };
        self.canvas.round(rect, all_round(radius), |_| rim);
        let inner = rect.grown(-edge);
        let at = account.bytes().map(usize::from).sum::<usize>() % HUES.len();
        let (light, dark) = (Colour::rgb(HUES[at].0), Colour::rgb(HUES[at].1));
        self.canvas.round(inner, all_round(radius - edge), |y| {
            light.towards(dark, ((y - inner.y) * 255 / inner.h.max(1)).clamp(0, 255) as u8)
        });
        let side = usize::try_from(rect.w).unwrap_or(0);
        if let Some(pixels) = picture.filter(|pixels| side > 0 && pixels.len() == side * side * 4) {
            let from = |x: i32, y: i32| {
                let at = ((y - rect.y) as usize * side + (x - rect.x) as usize) * 4;
                let [blue, green, red, cover] =
                    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]];
                Colour { red, green, blue, cover }
            };
            self.canvas.round_each(inner, radius - edge, from);
            return;
        }
        let face = Face::of(rect.w * 4, 400);
        let letters = initials(shown);
        let left = rect.x + (rect.w - self.width(face, &letters)) / 2;
        let top = middle(self.letters, face, rect.y, rect.h);
        self.put((left, top), face, &letters, Colour::WHITE);
    }

    /// A person's picture, name and account name, from row `top`; the
    /// row under them.
    fn who(&mut self, top: i32, person: &Person, picture: i32) -> i32 {
        let mid = self.size.0 / 2;
        let side = self.p(picture);
        let picture = person.picture.as_deref().map(Vec::as_slice);
        self.avatar(
            Rect::new(mid - side / 2, top, side, side),
            &person.shown,
            &person.account,
            picture,
        );
        let mut y = top + side + self.p(22);
        let (name, small) = (self.face(34, 400), self.face(15, 400));
        let room = self.size.0 - self.p(80);
        self.centered(mid, y, room, name, &person.shown, self.palette.text);
        y += self.rows(name);
        if person.account != person.shown {
            self.centered(mid, y, room, small, &person.account, self.palette.muted);
            y += self.rows(small);
        }
        y
    }

    /// The colors and sizes a button of `kind` is drawn with: its line,
    /// its fill and its words.
    fn colors(&self, kind: Kind) -> (Colour, Colour, Colour) {
        let panel = &self.theme.panel;
        match kind {
            Kind::Primary => (panel.chosen_line, panel.chosen, panel.chosen_words),
            Kind::Danger => (Colour::rgb(0xf3_9582), Colour::rgb(0xd8_4b37), Colour::WHITE),
            Kind::Plain => {
                let fill = if self.palette.high {
                    Colour::BLACK
                } else if self.palette.bright {
                    Colour::WHITE.covering(120)
                } else {
                    Colour::rgb(0x12_2440).covering(110)
                };
                let line = if self.palette.high { Colour::WHITE } else { self.palette.muted };
                (line, fill, self.palette.text)
            }
        }
    }

    /// How wide a button with `words` is.
    fn button_width(&self, words: &str) -> i32 {
        self.p(100).max(self.width(self.face(17, 400), words) + 2 * self.p(24))
    }

    /// A box with a line around it.
    fn boxed(&mut self, rect: Rect, radius: i32, line: Colour, fill: Colour) {
        // The fill goes on the ground and the line around it, so that a
        // fill one sees through shows the ground and not the line.
        let hair = self.hairline();
        self.canvas.round(rect.grown(-hair), all_round((radius - hair).max(0)), |_| fill);
        self.canvas.ring(rect, radius, hair, line);
    }

    /// Draws a button with its top left corner at `at`, and registers it.
    fn button(&mut self, control: Control, at: (i32, i32), kind: Kind, words: &str) -> Rect {
        let rect = Rect::new(at.0, at.1, self.button_width(words), self.p(40));
        let (line, fill, ink) = self.colors(kind);
        let radius = self.p(3);
        self.boxed(rect, radius, line, fill);
        let face = self.face(17, 400);
        let left = rect.x + (rect.w - self.width(face, words)) / 2;
        let top = middle(self.letters, face, rect.y, rect.h);
        self.put((left, top), face, words, ink);
        self.register(control, rect, radius);
        rect
    }

    /// How wide the row of buttons `items` is.
    fn buttons_width(&self, items: &[(Control, Kind, &str)]) -> i32 {
        let widths: i32 = items.iter().map(|(_, _, words)| self.button_width(words)).sum();
        widths + (items.len() as i32 - 1).max(0) * self.p(14)
    }

    /// Draws the buttons `items` side by side from column `left`; the
    /// row under them.
    fn buttons(&mut self, left: i32, top: i32, items: &[(Control, Kind, &str)]) -> i32 {
        let mut x = left;
        for &(control, kind, words) in items {
            x += self.button(control, (x, top), kind, words).w + self.p(14);
        }
        top + self.p(40)
    }

    /// The row of buttons `items` in the middle of the screen.
    fn buttons_centered(&mut self, top: i32, items: &[(Control, Kind, &str)]) -> i32 {
        let left = (self.size.0 - self.buttons_width(items)) / 2;
        self.buttons(left, top, items)
    }

    /// Dims `rect`, a control that waits for authd.
    fn dim(&mut self, rect: Rect) {
        self.canvas.fill(rect, Colour::rgb(0x20_2830).covering(120));
    }

    /// Draws a field in `rect`. `label` is what shows in it while it
    /// is empty; a field with its label over it has none.
    fn field(
        &mut self,
        rect: Rect,
        view: &FieldView,
        label: Option<&str>,
        attached: bool,
        on: bool,
    ) {
        let (hair, radius) = (self.hairline(), self.p(3));
        let radii = if attached { [radius, 0, 0, radius] } else { all_round(radius) };
        let line = if self.palette.high { Colour::WHITE } else { Colour::rgb(0x8f_a3be) };
        let (top, bottom) = (Colour::rgb(0xfa_fbfd), Colour::rgb(0xe7_ecf2));
        self.canvas.round(rect, radii, |_| line);
        let inner = rect.grown(-hair);
        self.canvas.round(inner, radii.map(|corner| (corner - hair).max(0)), |y| {
            top.towards(bottom, ((y - inner.y) * 255 / inner.h.max(1)).clamp(0, 255) as u8)
        });
        let ink = Colour::rgb(0x14_1b26);
        let (pad, middle_row) = (self.p(14), rect.y + rect.h / 2);
        let room = rect.w - 2 * pad;
        let mut end = rect.x + pad;
        match &view.text {
            FieldText::Hidden(0) | FieldText::Shown(_) if view.text.is_empty() => {
                if let Some(label) = label {
                    let face = self.face(16, 400);
                    let gray = if self.palette.high {
                        Colour::rgb(0x59_5959)
                    } else {
                        Colour::rgb(0x6b_7888)
                    };
                    let top = middle(self.letters, face, rect.y, rect.h);
                    self.left(end, top, room, face, label, gray);
                }
            }
            FieldText::Hidden(count) if view.field == Field::RecoveryKey => {
                end += self.key_dots(rect, *count, ink);
            }
            FieldText::Hidden(count) => {
                let (dot, step) = (self.p(6), self.p(12));
                let shown = (*count).min((room / step).max(1) as usize) as i32;
                for at in 0..shown {
                    let rect = Rect::new(end + at * step, middle_row - dot / 2, dot, dot);
                    self.canvas.round(rect, all_round(dot / 2), |_| ink);
                }
                end += shown * step;
            }
            FieldText::Shown(text) => {
                let face = self.face(17, 400);
                let top = middle(self.letters, face, rect.y, rect.h);
                self.left(end, top, room, face, text, ink);
                end += self.width(face, text).min(room);
            }
        }
        if on && self.focus == Some(Control::Field(view.field)) {
            let caret =
                Rect::new(end + self.p(1), rect.y + self.p(10), self.p(2), rect.h - 2 * self.p(10));
            self.canvas.fill(caret, ink);
        }
        if !on {
            self.dim(rect);
        }
    }

    /// A dot for each of the `count` digits of a recovery key that were
    /// typed into the field `rect`, in its groups, so that one sees which
    /// is next. All of it fits. How far they go.
    fn key_dots(&mut self, rect: Rect, count: usize, ink: Colour) -> i32 {
        let (dot, pad) = (self.p(4), self.p(14));
        let gap = self.p(6);
        let digits = (RECOVERY_KEY_GROUP * RECOVERY_KEY_GROUPS) as i32;
        let room = rect.w - 2 * pad - gap * (RECOVERY_KEY_GROUPS as i32 - 1) - self.p(4);
        let step = room / digits;
        let left = |at: i32| at * step + at / RECOVERY_KEY_GROUP as i32 * gap;
        let count = (count as i32).min(digits);
        for at in 0..count {
            let dot = Rect::new(rect.x + pad + left(at), rect.y + (rect.h - dot) / 2, dot, dot);
            self.canvas.round(dot, all_round(dot.w / 2), |_| ink);
        }
        left(count - 1) + step
    }

    /// The arrow button at the end of a panel's last field.
    fn go(&mut self, rect: Rect, on: bool) {
        let (line, fill, ink) = self.colors(Kind::Primary);
        let radius = self.p(3);
        let hair = self.hairline();
        let radii = [0, radius, radius, 0];
        self.canvas.round(rect, radii, |_| line);
        self.canvas.round(rect.grown(-hair), radii.map(|corner| (corner - hair).max(0)), |_| fill);
        let (x, y) = ((rect.x + rect.w / 2) as f32, (rect.y + rect.h / 2) as f32);
        let reach = self.p(7) as f32;
        let arrow = [
            Line { from: (x - reach, y), to: (x + reach, y) },
            Line { from: (x + reach * 0.1, y - reach * 0.9), to: (x + reach, y) },
            Line { from: (x + reach * 0.1, y + reach * 0.9), to: (x + reach, y) },
        ];
        self.canvas.stroke(&arrow, self.p(2) as f32 * 1.3, ink);
        if !on {
            self.dim(rect);
        }
    }

    /// A field with its label over it, `width` wide, in the column
    /// that starts at `left`; the row under it.
    fn labelled(&mut self, left: i32, top: i32, width: i32, view: &FieldView, on: bool) -> i32 {
        let face = self.face(14, 400);
        self.left(left, top, width, face, view.field.label(), self.palette.text);
        let rect = Rect::new(left, top + self.rows(face) + self.p(4), width, self.p(40));
        self.field(rect, view, None, false, on);
        self.register(Control::Field(view.field), rect, self.p(3));
        rect.bottom() + self.p(12)
    }

    /// How tall the lines `lines` are in a column `room` wide.
    fn lines_height(&self, lines: &[Words], room: i32) -> i32 {
        let face = self.face(16, 400);
        lines
            .iter()
            .map(|line| {
                let rows = self.wrapped(face, room - self.mark_room(line.mark), &line.words).len();
                rows as i32 * self.rows(face) + self.p(8)
            })
            .sum()
    }

    /// How much room the mark before a line takes.
    fn mark_room(&self, mark: Mark) -> i32 {
        match mark {
            Mark::Wait | Mark::Warning => self.p(26),
            Mark::Plain | Mark::Wrong => 0,
        }
    }

    /// Draws `line`, with its words cut into rows that fit `room`:
    /// around column `mid`, or from column `left` where one is given.
    /// The row under it.
    fn line(&mut self, top: i32, line: &Words, mid: i32, left: Option<i32>, room: i32) -> i32 {
        let face = self.face(16, 400);
        let color = match line.mark {
            Mark::Plain => self.palette.muted,
            Mark::Wrong => self.palette.wrong,
            Mark::Wait => self.palette.text,
            Mark::Warning => self.palette.warn,
        };
        let marked = self.mark_room(line.mark);
        let mut y = top;
        for (at, row) in self.wrapped(face, room - marked, &line.words).iter().enumerate() {
            let width = self.width(face, row) + marked;
            let start = left.unwrap_or(mid - width / 2);
            if at == 0 {
                self.line_mark(line.mark, (start, y), self.rows(face), color);
            }
            self.put((start + marked, y), face, row, color);
            y += self.rows(face);
        }
        y + self.p(8)
    }

    /// The mark before a line, in a square from `at` as high as the
    /// line's `rows`.
    fn line_mark(&mut self, mark: Mark, at: (i32, i32), rows: i32, color: Colour) {
        let side = self.p(18).min(rows.max(self.p(12)));
        let rect = Rect::new(at.0, at.1 + (rows - side) / 2, side, side);
        let (left, top, size) = (rect.x as f32, rect.y as f32, side as f32);
        let stroke = (self.p(2) as f32 * 0.8).max(1.0);
        match mark {
            Mark::Plain | Mark::Wrong => {}
            Mark::Wait => {
                self.canvas.ring(rect, side / 2, self.p(2).max(1), color);
                let hands = [
                    Line {
                        from: (left + size / 2.0, top + size * 0.25),
                        to: (left + size / 2.0, top + size / 2.0),
                    },
                    Line {
                        from: (left + size / 2.0, top + size / 2.0),
                        to: (left + size * 0.7, top + size * 0.65),
                    },
                ];
                self.canvas.stroke(&hands, stroke, color);
            }
            Mark::Warning => {
                let corners = [
                    (left + size / 2.0, top + 1.0),
                    (left + size, top + size - 1.0),
                    (left, top + size - 1.0),
                ];
                self.canvas.shape(&corners, color);
                let ink = Colour::rgb(0x20_1800);
                let bang = [
                    Line {
                        from: (left + size / 2.0, top + size * 0.38),
                        to: (left + size / 2.0, top + size * 0.64),
                    },
                    Line {
                        from: (left + size / 2.0, top + size * 0.79),
                        to: (left + size / 2.0, top + size * 0.82),
                    },
                ];
                self.canvas.stroke(&bang, stroke, ink);
            }
        }
    }

    /// The lines of a page in the column of fields, from row `top`.
    fn column_lines(&mut self, lines: &[Words], top: i32) -> i32 {
        let (mid, room) = (self.size.0 / 2, self.p(346));
        let mut y = top;
        for line in lines {
            y = self.line(y, line, mid, Some(mid - room / 2), room);
        }
        y
    }

    /// The tiles of the people.
    fn people(&mut self, people: &People, top: i32) -> i32 {
        let end = (people.first + TILES_SHOWN).min(people.tiles.len());
        let shown = people.first.min(end)..end;
        let count = shown.len() as i32;
        if count == 0 {
            return top;
        }
        let (arrow, gap, side) = (self.p(44), self.p(24), self.p(TILE_PICTURE));
        let room = self.size.0 - 2 * (arrow + gap + self.p(34));
        let wide = ((room - (count - 1) * gap) / count).clamp(self.p(60), self.p(150));
        let total = count * wide + (count - 1) * gap;
        let start = (self.size.0 - total) / 2;
        let (name, small) = (self.face(19, 400), self.face(14, 400));
        let height = self.p(18)
            + side
            + self.p(14)
            + self.rows(name)
            + self.p(3)
            + self.rows(small)
            + self.p(16);
        for (at, index) in shown.clone().enumerate() {
            let tile = &people.tiles[index];
            let rect = Rect::new(start + at as i32 * (wide + gap), top, wide, height);
            let mid = rect.x + wide / 2;
            let picture = Rect::new(mid - side / 2, top + self.p(18), side, side);
            let own = tile.picture.as_deref().map(Vec::as_slice);
            self.avatar(picture, &tile.shown, &tile.account, own);
            let mut y = picture.bottom() + self.p(14);
            self.centered(mid, y, wide - self.p(8), name, &tile.shown, self.palette.text);
            y += self.rows(name) + self.p(3);
            if let Some(words) = tile.under() {
                let ink = if tile.guest.is_some() { self.palette.text } else { self.palette.good };
                self.centered(mid, y, wide - self.p(8), small, words, ink);
            }
            self.register(Control::Tile(index), rect, self.p(8));
        }
        let level = top + self.p(18) + side / 2 - arrow / 2;
        if people.first > 0 {
            self.arrow(
                Control::TilesBefore,
                Rect::new(start - gap - arrow, level, arrow, arrow),
                false,
            );
        }
        if people.first + TILES_SHOWN < people.tiles.len() {
            self.arrow(
                Control::TilesAfter,
                Rect::new(start + total + gap, level, arrow, arrow),
                true,
            );
        }
        top + height
    }

    /// A round button with a chevron, which shows the tiles `after`
    /// or before the ones shown.
    fn arrow(&mut self, control: Control, rect: Rect, after: bool) {
        let (line, fill, _) = self.colors(Kind::Plain);
        self.boxed(rect, rect.w / 2, line, fill);
        let (x, y) = ((rect.x + rect.w / 2) as f32, (rect.y + rect.h / 2) as f32);
        let (reach, lean) = (self.p(6) as f32, if after { 1.0 } else { -1.0 });
        let chevron = [
            Line { from: (x - lean * reach * 0.5, y - reach), to: (x + lean * reach * 0.5, y) },
            Line { from: (x + lean * reach * 0.5, y), to: (x - lean * reach * 0.5, y + reach) },
        ];
        self.canvas.stroke(&chevron, self.p(2) as f32 * 1.2, self.palette.text);
        self.register(control, rect, rect.w / 2);
    }

    /// A person's panel at the sign-in or the lock screen.
    fn panel(&mut self, panel: &Panel, top: i32) -> i32 {
        let (mid, on) = (self.size.0 / 2, !panel.checking);
        let (width, go_width, height) = (self.p(346), self.p(46), self.p(40));
        let left = mid - width / 2;
        let mut y = top;
        if let Some(person) = &panel.person {
            y = self.who(y, person, PERSON_PICTURE);
            if panel.purpose == Purpose::Unlock {
                let face = self.face(17, 400);
                self.centered(mid, y + self.p(8), self.size.0, face, "Locked", self.palette.text);
                y += self.p(8) + self.rows(face);
            }
            y += self.p(22);
        }
        if panel.needs_secure_key {
            let line = Words { mark: Mark::Plain, words: SECURE_KEY_WORDS.to_owned() };
            y = self.line(y, &line, mid, None, width);
        } else {
            if let Some(name) = &panel.name {
                let rect = Rect::new(left, y, width, height);
                self.field(rect, name, Some(name.field.label()), false, on);
                self.register(Control::Field(name.field), rect, self.p(3));
                y += height + self.p(12);
            }
            y = self.entry(&panel.entry_of(), (left, y), (width - go_width, go_width, height), on);
            if let Some(way) = panel.other_way {
                let wide = self.width(self.fine(LINK_SIZE, 400), way.words());
                self.link(way, (mid - wide / 2, y + self.p(6)), panel.checking);
                y += self.p(6) + self.p(KEY_ROW);
            }
        }
        y += self.p(12);
        for line in &panel.lines {
            y = self.line(y, line, mid, None, width);
        }
        y += self.p(18);
        let (control, words) = match panel.purpose {
            Purpose::SignIn if panel.back => (Control::Button(Button::Back), Button::Back.words()),
            Purpose::SignIn => return y,
            Purpose::Unlock => (Control::Button(Button::SwitchUser), Button::SwitchUser.words()),
        };
        self.buttons_centered(y, &[(control, Kind::Plain, words)])
    }

    /// The field and arrow of a panel, or the one button of an
    /// account without a password: `at` is its top left corner, and
    /// `sizes` the field's width, the arrow's and the height.
    fn entry(
        &mut self,
        entry: &PanelEntry<'_>,
        at: (i32, i32),
        sizes: (i32, i32, i32),
        on: bool,
    ) -> i32 {
        let (field_width, go_width, height) = sizes;
        match entry {
            PanelEntry::Field(view) => {
                let field = Rect::new(at.0, at.1, field_width, height);
                let go = Rect::new(at.0 + field_width, at.1, go_width, height);
                self.field(field, view, Some(view.field.label()), true, on);
                self.go(go, on);
                self.register(Control::Field(view.field), field, self.p(3));
                self.register(Control::Go, go, self.p(3));
            }
            PanelEntry::Button(button) => {
                let words = button.words();
                let left = self.size.0 / 2 - self.button_width(words) / 2;
                self.button(Control::Button(*button), (left, at.1), Kind::Primary, words);
            }
        }
        at.1 + height
    }

    /// A new password chosen at the sign-in.
    fn new_password(&mut self, new: &NewPassword, top: i32) -> i32 {
        let (mid, width) = (self.size.0 / 2, self.p(346));
        let left = mid - width / 2;
        let on = !new.checking;
        let mut y = self.who(top, &new.person, PERSON_PICTURE);
        let face = self.face(17, 400);
        self.centered(
            mid,
            y + self.p(8),
            self.size.0,
            face,
            NEW_PASSWORD_HEADING,
            self.palette.text,
        );
        y += self.p(8) + self.rows(face) + self.p(14);
        y = self.labelled(left, y, width, &new.new, on);
        y = self.labelled(left, y, width, &new.again, on);
        y = self.column_lines(&new.lines, y) + self.p(6);
        let items = [
            (Control::Button(Button::SignIn), Kind::Primary, Button::SignIn.words()),
            (Control::Button(Button::Back), Kind::Plain, Button::Back.words()),
        ];
        self.buttons_centered(y, &items)
    }

    /// A password changed from the secure screen.
    fn change_password(&mut self, change: &ChangePassword, top: i32) -> i32 {
        let (mid, width) = (self.size.0 / 2, self.p(346));
        let left = mid - width / 2;
        let on = !change.checking;
        let (name, small, heading) = (self.face(28, 400), self.face(15, 400), self.face(17, 400));
        let mut y = top;
        self.centered(mid, y, self.size.0, name, &change.person.shown, self.palette.text);
        y += self.rows(name);
        if change.person.account != change.person.shown {
            self.centered(mid, y, self.size.0, small, &change.person.account, self.palette.muted);
            y += self.rows(small);
        }
        self.centered(
            mid,
            y + self.p(8),
            self.size.0,
            heading,
            Button::ChangePassword.words(),
            self.palette.text,
        );
        y += self.p(8) + self.rows(heading) + self.p(14);
        for field in &change.fields {
            y = self.labelled(left, y, width, field, on);
        }
        y = self.column_lines(&change.lines, y) + self.p(6);
        let items = [
            (Control::Button(Button::ChangePassword), Kind::Primary, "Change"),
            (Control::Button(Button::Cancel), Kind::Plain, Button::Cancel.words()),
        ];
        self.buttons_centered(y, &items)
    }

    /// The secure screen.
    fn secure(&mut self, secure: &Secure, top: i32) -> i32 {
        let mid = self.size.0 / 2;
        let face = self.face(20, 400);
        let mut y = top;
        match &secure.signed_in_as {
            Some(who) => {
                let words = format!("Signed in as {who}");
                let (side, gap) = (self.p(56), self.p(14));
                let shown = who.split(" (").next().unwrap_or(who);
                let account = who
                    .rsplit_once('(')
                    .map_or(who.as_str(), |(_, rest)| rest.trim_end_matches(')'));
                let total = side + gap + self.width(face, &words);
                let left = (mid - total / 2).max(0);
                self.avatar(Rect::new(left, y, side, side), shown, account, None);
                let row = middle(self.letters, face, y, side);
                let room = self.size.0 - left - side - gap;
                self.left(left + side + gap, row, room, face, &words, self.palette.text);
                y += side;
            }
            None => {
                self.centered(
                    mid,
                    y,
                    self.size.0,
                    face,
                    "No one is signed in here",
                    self.palette.text,
                );
                y += self.rows(face);
            }
        }
        y += self.p(34);
        let (line, _, ink) = self.colors(Kind::Plain);
        let fill = if self.palette.high { Colour::BLACK } else { line.covering(40) };
        for &choice in secure.choices.iter().filter(|&&choice| choice != Button::Cancel) {
            let rect = Rect::new(mid - self.p(190), y, self.p(380), self.p(52));
            self.canvas.round(rect, all_round(self.p(4)), |_| fill);
            let top = middle(self.letters, face, rect.y, rect.h);
            self.left(rect.x + self.p(22), top, rect.w - self.p(44), face, choice.words(), ink);
            self.register(Control::Button(choice), rect, self.p(4));
            y += self.p(52) + self.p(10);
        }
        if secure.choices.contains(&Button::Cancel) {
            y += self.p(20);
            let cancel = (Control::Button(Button::Cancel), Kind::Plain, Button::Cancel.words());
            y = self.buttons_centered(y, &[cancel]);
        }
        y
    }

    /// A line alone in the middle, and its button.
    fn note(&mut self, note: &Note, top: i32) -> i32 {
        let face = self.face(26, 400);
        let room = (self.size.0 - self.p(80)).min(self.p(700));
        let mut y = top;
        for row in self.wrapped(face, room, &note.words) {
            self.centered(self.size.0 / 2, y, room, face, &row, self.palette.text);
            y += self.rows(face);
        }
        let Some(button) = note.button else { return y };
        let items = [(Control::Button(button), Kind::Primary, button.words())];
        self.buttons_centered(y + self.p(26), &items)
    }

    /// What shutting down or restarting would end, in a card.
    fn power_check(&mut self, check: &PowerCheck, top: i32) -> i32 {
        let (width, pad, icon) = (self.p(520), self.p(26), self.p(46));
        let card_left = (self.size.0 - width) / 2;
        let left = card_left + pad + icon + self.p(18);
        let room = width - 2 * pad - icon - self.p(18);
        let (head, body, label) = (self.face(22, 600), self.face(16, 400), self.face(14, 400));
        let words = self.wrapped(body, room, &check.words);
        let fields = check.administrator.as_ref().map_or(0, |fields| fields.len() as i32);
        let field_rows = fields * (self.rows(label) + self.p(4) + self.p(40) + self.p(12));
        let above = pad
            + self.rows(head)
            + self.p(14)
            + words.len() as i32 * self.rows(body)
            + self.p(12)
            + field_rows
            + self.lines_height(&check.lines, room)
            + self.p(8);
        let footer = self.p(16) + self.p(40) + self.p(16);
        let card = Rect::new(card_left, top, width, above + footer);
        self.card(card);
        let shield = Rect::new(card_left + pad, top + pad, icon, icon * 8 / 7);
        self.shield(shield, &SHIELD_WARNS);
        let text = self.palette.text;
        let mut y = top + pad;
        self.left(left, y, room, head, &check.heading, text);
        y += self.rows(head) + self.p(14);
        for row in &words {
            self.left(left, y, room, body, row, text);
            y += self.rows(body);
        }
        y += self.p(12);
        for field in check.administrator.iter().flatten() {
            y = self.labelled(left, y, room.min(self.p(346)), field, !check.checking);
        }
        for line in &check.lines {
            y = self.line(y, line, 0, Some(left), room);
        }
        let rule = Rect::new(card.x, card.bottom() - footer, card.w, self.hairline());
        self.canvas.fill(rule, self.theme.panel.rule);
        let (action, words) = match check.action {
            PowerItem::ShutDown => (Button::ShutDown, Button::ShutDown.words()),
            PowerItem::Restart => (Button::Restart, Button::Restart.words()),
        };
        let items = [
            (Control::Button(action), Kind::Danger, words),
            (Control::Button(Button::Cancel), Kind::Plain, Button::Cancel.words()),
        ];
        let from = card.right() - pad - self.buttons_width(&items);
        self.buttons(from, card.bottom() - self.p(16) - self.p(40), &items);
        card.bottom()
    }

    /// The card a question is asked on, and the boxes of the menus.
    fn card(&mut self, rect: Rect) {
        let panel = self.theme.panel;
        let (hair, radius) = (self.hairline(), panel.radius.max(self.p(5)));
        let (blur, shadow) = (self.p(14), Colour::BLACK.covering(110));
        self.canvas.shadow(rect.moved(0, self.p(6)), radius, blur, shadow, rect.grown(3 * blur));
        self.canvas.round(rect.grown(hair), all_round(radius + hair), |_| panel.outline);
        self.canvas.round(rect, all_round(radius), |_| panel.line);
        let inner = rect.grown(-hair);
        self.canvas.round(inner, all_round(radius - hair), |y| panel.fill.at(y - inner.y, inner.h));
    }

    /// The shield with a padlock on it that a question of the system's has.
    fn shield(&mut self, rect: Rect, colors: &ShieldColors) {
        let scale = (rect.w as f32 / SHIELD_BOX.0, rect.h as f32 / SHIELD_BOX.1);
        let point = |(x, y): (f32, f32)| (rect.x as f32 + x * scale.0, rect.y as f32 + y * scale.1);
        let lines = |points: &[(f32, f32)]| -> Vec<Line> {
            points.windows(2).map(|ends| Line { from: ends[0], to: ends[1] }).collect()
        };
        let half: Vec<_> = shield_half().map(point).collect();
        let mirrored = shield_half().map(|(x, y)| point((SHIELD_BOX.0 - x, y)));
        // The tip is in both halves; the top's middle, which is too, closes
        // the edge.
        let edge: Vec<_> = half.iter().copied().chain(mirrored.rev().skip(1)).collect();
        self.canvas.shape_rows(&edge, |y| colors.fill.at(y - rect.y, rect.h));
        self.canvas.shape(&half, Colour::WHITE.covering(SHIELD_LIGHT));
        self.canvas.stroke(&lines(&edge), SHIELD_EDGE * scale.0, colors.edge);

        let ink = Colour::rgb(SHIELD_INK);
        let shackle: Vec<_> = shackle().map(point).collect();
        self.canvas.stroke(&lines(&shackle), SHACKLE_STROKE * scale.0, ink);
        let ((left, top), (right, bottom)) = (point(LOCK[0]), point(LOCK[1]));
        let (left, top) = (left.round() as i32, top.round() as i32);
        let body = Rect::new(left, top, right.round() as i32 - left, bottom.round() as i32 - top);
        self.canvas.round(body, all_round(self.p(2)), |_| ink);
    }

    /// The rows of `words` in `face`, each no wider than `room`: cut at
    /// the spaces, and inside a word that is wider than `room` alone.
    /// A command is shown whole, so a long path or address is broken
    /// and not cut short.
    fn broken(&self, face: Face, room: i32, words: &str) -> Vec<String> {
        let mut rows = Vec::new();
        for row in self.wrapped(face, room, words) {
            let mut rest = row.as_str();
            while self.width(face, rest) > room {
                let cuts: Vec<usize> = rest.char_indices().skip(1).map(|(at, _)| at).collect();
                let fits = cuts.partition_point(|&end| self.width(face, &rest[..end]) <= room);
                let at = match fits {
                    0 => cuts.first().copied().unwrap_or(rest.len()),
                    count => cuts[count - 1],
                };
                rows.push(rest[..at].to_owned());
                rest = &rest[at..];
            }
            if !rest.is_empty() {
                rows.push(rest.to_owned());
            }
        }
        rows
    }

    /// How wide the button that shows all of a cut command is.
    fn show_all_width(&self) -> i32 {
        self.width(self.fine(135, 400), Button::ShowAll.words()) + 2 * self.p(12)
    }

    /// The box of a prompt's command in a column `room` wide: the
    /// words in its rows, and its size.
    fn command_box(&self, command: &Command, room: i32) -> CommandBox {
        let face = self.fine(145, 400);
        let edge = 2 * self.hairline();
        let width = if command.cut { room - self.show_all_width() - self.p(8) } else { room };
        let rows = if command.cut {
            vec![command.shown.clone()]
        } else {
            self.broken(face, width - 2 * self.p(12) - edge, &command.shown)
        };
        let height = rows.len() as i32 * self.rows(face) + 2 * self.p(10) + edge;
        CommandBox { rows, width, height }
    }

    /// The box of the files a prompt is about, in a column `room` wide; the
    /// lines that `short` says are cut in their middle to one row each.
    fn files_box(&self, files: &Files, room: i32, short: Short) -> FilesBox {
        let face = self.fine(145, 400);
        let room = room - 2 * (self.p(12) + self.hairline()) - self.p(FILES_INDENT);
        let rows = |lines: &[String], cut: usize| -> Vec<Vec<String>> {
            let rows = |(i, line): (usize, &String)| {
                let cut = i < cut;
                if cut { vec![self.cut(face, room, line)] } else { self.broken(face, room, line) }
            };
            lines.iter().enumerate().map(rows).collect()
        };
        let names = rows(&files.names, if short >= Short::Names { usize::MAX } else { 0 });
        // Only the first is a place. The others say who gets which rights,
        // of which nothing may be missing.
        let places = rows(&files.places, usize::from(short >= Short::All));
        let count: usize = names.iter().chain(&places).map(Vec::len).sum();
        let height = count as i32 * self.rows(face) + 2 * (self.p(10) + self.hairline());
        FilesBox { names, places, height }
    }

    /// `words` in one row at most `room` wide: of longer ones, the beginning
    /// and the end.
    fn cut(&self, face: Face, room: i32, words: &str) -> String {
        if self.width(face, words) <= room {
            return words.to_owned();
        }
        let all: Vec<char> = words.chars().collect();
        let kept = |most: usize| -> String {
            let end = most / 2;
            let start = all[..most - end].iter().copied().chain(self.letters.cut().chars());
            start.chain(all[all.len() - end..].iter().copied()).collect()
        };
        let counts: Vec<usize> = (0..all.len()).collect();
        let fits = counts.partition_point(|&most| self.width(face, &kept(most)) <= room);
        kept(fits.saturating_sub(1))
    }

    /// `prompt` as it lies in a card of `width` pixels, with its lines about
    /// files as `short` as that says.
    fn prompt_laid(&self, prompt: &Prompt, width: i32, short: Short) -> PromptLaid {
        let room = width - self.p(PROMPT_COLUMN) - self.p(PROMPT_PAD);
        let head = self.fine(210, 600);
        let heading = self.wrapped(head, room, &prompt.heading);
        let header_rows = (heading.len() as i32 * self.rows(head)).max(self.p(56));
        let mut laid = PromptLaid {
            width,
            room,
            heading,
            header_rows,
            command: prompt.command.as_ref().map(|command| self.command_box(command, room)),
            files: prompt.files.as_ref().map(|files| self.files_box(files, room, short)),
            foot: match prompt.keyboard {
                Some(_) => 0,
                None => self.hairline() + 2 * self.p(12) + self.kbd_height(),
            },
            choices: self.hairline() + self.p(16) + self.p(40) + self.p(16),
            height: 0,
        };
        let body = self.prompt_body_height(prompt, &laid);
        laid.height = self.header(&laid) + body + laid.choices + laid.foot;
        laid
    }

    /// How tall the top of a prompt's card is, with its heading.
    fn header(&self, laid: &PromptLaid) -> i32 {
        self.p(22) + laid.header_rows + self.p(14)
    }

    /// How tall the body of a prompt is, under its heading: the
    /// command, the files, who asked, the words, the field and the lines,
    /// with the room between them.
    fn prompt_body_height(&self, prompt: &Prompt, laid: &PromptLaid) -> i32 {
        let (body, meta, room) = (self.fine(155, 400), self.fine(135, 400), laid.room);
        let mut height = self.p(4);
        if let Some(command) = &laid.command {
            height += command.height + self.p(14);
        }
        if let (Some(files), Some(shown)) = (&laid.files, &prompt.files) {
            height += files.height + self.p(12);
            for words in &shown.warnings {
                height += self.wrapped(body, room, words).len() as i32 * self.rows(body);
                height += self.p(4);
            }
            height += self.p(6);
        }
        if let Some(asked_by) = &prompt.asked_by {
            height += self.wrapped(meta, room, asked_by).len() as i32 * self.rows(meta);
            height += self.p(14);
        }
        let marked = if prompt.warning { self.mark_room(Mark::Warning) } else { 0 };
        height += self.wrapped(body, room - marked, &prompt.words).len() as i32 * self.rows(body);
        if prompt.password.is_some() {
            height += self.p(10) + self.p(40);
        }
        if !prompt.lines.is_empty() {
            height += self.p(8) + self.lines_height(&prompt.lines, room);
        }
        if let Some(key) = &prompt.key {
            let rows = usize::from(key.keep.is_some()) + usize::from(key.instead.is_some());
            height += self.p(8) + rows as i32 * self.p(KEY_ROW);
        }
        if prompt.other_way.is_some() {
            height += self.p(8) + self.p(KEY_ROW);
        }
        height + self.p(20)
    }

    /// A prompt of the secure screen in a card, in the middle of the
    /// screen and a little above it; the row under it. Where the screen is
    /// too low for one about files, the card is wider, and then the names
    /// are cut before the places are.
    fn prompt(&mut self, prompt: &Prompt) -> i32 {
        let usual = self.p(PROMPT_WIDTH);
        let wide = self.p(PROMPT_WIDEST).min(self.size.0 - 2 * self.p(16)).max(usual);
        let mut laid = self.prompt_laid(prompt, usual, Short::Nothing);
        if prompt.files.is_some() {
            for short in [Short::Nothing, Short::Names, Short::All] {
                if laid.height + 2 * self.p(8) > self.size.1 {
                    laid = self.prompt_laid(prompt, wide, short);
                }
            }
        }
        let card = Rect::new(
            (self.size.0 - laid.width) / 2,
            (self.size.1 / 2 - laid.height * 52 / 100).max(0),
            laid.width,
            laid.height,
        );
        self.card(card);
        let head = self.fine(210, 600);
        let (pad, column, text) = (self.p(PROMPT_PAD), self.p(PROMPT_COLUMN), self.palette.text);
        let (shield, top) = (Rect::new(0, 0, self.p(50), self.p(56)), card.y + self.p(22));
        let picture = shield.moved(card.x + pad, top + (laid.header_rows - shield.h) / 2);
        if prompt.key.is_some() {
            self.drive(picture);
        } else {
            self.shield(picture, &SHIELD_ASKS);
        }
        let heading_height = laid.heading.len() as i32 * self.rows(head);
        let mut y = top + (laid.header_rows - heading_height) / 2;
        for row in &laid.heading {
            self.left(card.x + column, y, laid.room, head, row, text);
            y += self.rows(head);
        }
        self.prompt_body(prompt, &laid, (card.x + column, card.y + self.header(&laid)));
        let choices_top = card.bottom() - laid.foot - laid.choices;
        self.prompt_choices(&prompt.choices, card, choices_top, !prompt.checking);
        if prompt.keyboard.is_none() {
            self.prompt_foot(Rect::new(card.x, card.bottom() - laid.foot, card.w, laid.foot), pad);
        }
        card.bottom()
    }

    /// The command, the files, who asked, the words, the field and the
    /// lines of a prompt, from the top left corner `at` of its column.
    fn prompt_body(&mut self, prompt: &Prompt, laid: &PromptLaid, at: (i32, i32)) {
        let (body, meta, room) = (self.fine(155, 400), self.fine(135, 400), laid.room);
        let (left, mut y) = (at.0, at.1 + self.p(4));
        if let (Some(shown), Some(command)) = (&prompt.command, &laid.command) {
            self.prompt_command(shown, command, (left, y));
            y += command.height + self.p(14);
        }
        if let (Some(shown), Some(files)) = (&prompt.files, &laid.files) {
            self.prompt_files(files, Rect::new(left, y, room, files.height));
            y += files.height + self.p(12);
            for words in &shown.warnings {
                for row in self.wrapped(body, room, words) {
                    self.put((left, y), body, &row, self.palette.warn);
                    y += self.rows(body);
                }
                y += self.p(4);
            }
            y += self.p(6);
        }
        if let Some(asked_by) = &prompt.asked_by {
            for row in self.wrapped(meta, room, asked_by) {
                self.put((left, y), meta, &row, self.palette.muted);
                y += self.rows(meta);
            }
            y += self.p(14);
        }
        let color = self.palette.text.towards(self.palette.muted, 70);
        let marked = if prompt.warning { self.mark_room(Mark::Warning) } else { 0 };
        for (at, row) in self.wrapped(body, room - marked, &prompt.words).iter().enumerate() {
            if prompt.warning && at == 0 {
                self.line_mark(Mark::Warning, (left, y), self.rows(body), self.palette.warn);
            }
            let ink = if prompt.warning { self.palette.warn } else { color };
            self.put((left + marked, y), body, row, ink);
            y += self.rows(body);
        }
        if let Some(field) = &prompt.password {
            y += self.p(10);
            let (go_width, height) = (self.p(46), self.p(40));
            let whole = field.field == Field::RecoveryKey;
            let field_width = if whole { room - go_width } else { self.p(300) };
            let (on, rect) = (!prompt.checking, Rect::new(left, y, field_width, height));
            let go = Rect::new(rect.right(), y, go_width, height);
            self.field(rect, field, Some(field.field.label()), true, on);
            self.go(go, on);
            self.register(Control::Field(field.field), rect, self.p(3));
            self.register(Control::Go, go, self.p(3));
            y += height;
        }
        if !prompt.lines.is_empty() {
            y += self.p(8);
            for line in &prompt.lines {
                y = self.line(y, line, 0, Some(left), room);
            }
        }
        if let Some(key) = &prompt.key {
            self.drive_key(*key, (left, y + self.p(8)), !prompt.checking);
        }
        if let Some(way) = prompt.other_way {
            self.link(way, (left, y + self.p(8)), prompt.checking);
        }
    }

    /// The rows under the field for a drive's key, from `at` on: the tick
    /// box, and what asks for the other key.
    fn drive_key(&mut self, key: DriveKey, at: (i32, i32), on: bool) {
        let (face, row) = (self.fine(LINK_SIZE, 400), self.p(KEY_ROW));
        let (left, mut y) = at;
        if let Some(kept) = key.keep {
            let side = self.p(18);
            let (line, fill, ink) = self.colors(if kept { Kind::Primary } else { Kind::Plain });
            let tick = Rect::new(left, y + (row - side) / 2, side, side);
            self.boxed(tick, self.p(3), line, fill);
            if kept {
                let at = |x: f32, down: f32| {
                    (tick.x as f32 + x * side as f32, tick.y as f32 + down * side as f32)
                };
                let mark = [
                    Line { from: at(0.24, 0.52), to: at(0.43, 0.71) },
                    Line { from: at(0.43, 0.71), to: at(0.77, 0.30) },
                ];
                self.canvas.stroke(&mark, self.p(2) as f32, ink);
            }
            let words = tick.right() + self.p(9);
            let width = self.width(face, KEEP_WORDS);
            self.put(
                (words, middle(self.letters, face, y, row)),
                face,
                KEEP_WORDS,
                self.palette.text,
            );
            let rect = Rect::new(left, y, words + width - left, row);
            if !on {
                self.dim(rect);
            }
            self.register(Control::Keep, rect, self.p(3));
            y += row;
        }
        if let Some(button) = key.instead {
            self.link(button, (left, y), !on);
        }
    }

    /// The button `button` as a link, in a row of its own from `at` on, and
    /// dimmed where it does nothing while authd is `checking`.
    fn link(&mut self, button: Button, at: (i32, i32), checking: bool) {
        let (face, row, words) = (self.fine(LINK_SIZE, 400), self.p(KEY_ROW), button.words());
        let rect = Rect::new(at.0, at.1, self.width(face, words), row);
        let ink = if self.palette.high { self.palette.text } else { self.palette.ring };
        let top = middle(self.letters, face, rect.y, row);
        self.put((rect.x, top), face, words, ink);
        if self.palette.high {
            let under = Rect::new(rect.x, top + self.rows(face), rect.w, self.hairline());
            self.canvas.fill(under, ink);
        }
        if other_way(Some(button), checking).is_none() {
            self.dim(rect);
        }
        self.register(Control::Button(button), rect, self.p(3));
    }

    /// The box of a prompt's command from `at`, and Show all beside it
    /// where the command is cut.
    fn prompt_command(&mut self, command: &Command, laid: &CommandBox, at: (i32, i32)) {
        let face = self.fine(145, 400);
        let rect = Rect::new(at.0, at.1, laid.width, laid.height);
        let line = self.theme.panel.rule;
        self.boxed(rect, self.p(4), line, Colour::rgb(BOX_GROUND));
        let ink = Colour::rgb(BOX_INK);
        let inside = self.p(12) + self.hairline();
        let mut y = rect.y + self.p(10) + self.hairline();
        for row in &laid.rows {
            self.left(rect.x + inside, y, rect.w - 2 * inside, face, row, ink);
            y += self.rows(face);
        }
        if !command.cut {
            return;
        }
        let small = self.fine(135, 400);
        let (width, height) = (self.show_all_width(), self.p(28));
        let button =
            Rect::new(rect.right() + self.p(8), rect.y + (rect.h - height) / 2, width, height);
        let (line, fill, ink) = self.colors(Kind::Plain);
        self.boxed(button, self.p(3), line, fill);
        let top = middle(self.letters, small, button.y, button.h);
        self.centered(button.x + width / 2, top, width, small, Button::ShowAll.words(), ink);
        self.register(Control::Button(Button::ShowAll), button, self.p(3));
    }

    /// The box `rect` of a prompt's files, and under them, dimmer, from
    /// where to where. What goes on in a second row stands further in, so
    /// that no long name passes for two files.
    fn prompt_files(&mut self, files: &FilesBox, rect: Rect) {
        let face = self.fine(145, 400);
        let (ground, ink) = (Colour::rgb(BOX_GROUND), Colour::rgb(BOX_INK));
        self.boxed(rect, self.p(4), self.theme.panel.rule, ground);
        let left = rect.x + self.p(12) + self.hairline();
        let mut y = rect.y + self.p(10) + self.hairline();
        let dimmer = ink.towards(ground, 90);
        let names = files.names.iter().map(|rows| (rows, ink));
        for (rows, ink) in names.chain(files.places.iter().map(|rows| (rows, dimmer))) {
            for (at, row) in rows.iter().enumerate() {
                let further = if at == 0 { 0 } else { self.p(FILES_INDENT) };
                self.put((left + further, y), face, row, ink);
                y += self.rows(face);
            }
        }
    }

    /// The bar of a prompt's choices, from row `top` to the foot: a rule
    /// over it, and the buttons at its right.
    fn prompt_choices(&mut self, choices: &[Button], card: Rect, top: i32, on: bool) {
        let (pad, hair) = (self.p(PROMPT_PAD), self.hairline());
        let bar = Rect::new(card.x + hair, top + hair, card.w - 2 * hair, self.p(72));
        self.canvas.fill(bar, Colour::BLACK.covering(46));
        self.canvas.fill(Rect::new(card.x, top, card.w, hair), self.theme.panel.rule);
        let items = answers(choices);
        let mut x = card.right() - pad - self.buttons_width(&items);
        for &(control, kind, words) in &items {
            let rect = self.button(control, (x, top + hair + self.p(16)), kind, words);
            if !on {
                self.dim(rect);
            }
            x += rect.w + self.p(14);
        }
    }

    /// The question to one who leaves while work runs, in a card like a
    /// prompt's, as wide as its answers need; the row under it.
    fn unfinished(&mut self, page: &Unfinished) -> i32 {
        let (pad, column) = (self.p(PROMPT_PAD), self.p(PROMPT_COLUMN));
        let answers = self.buttons_width(&answers(&page.choices()));
        let width = self.p(PROMPT_WIDTH).max(answers + 2 * pad);
        let room = width - column - pad;
        let (head, body) = (self.fine(210, 600), self.fine(155, 400));
        let heading = self.wrapped(head, room, &page.heading);
        let words = self.wrapped(body, room, &page.words);
        let folder = Rect::new(0, 0, self.p(50), self.p(42));
        let text_height = heading.len() as i32 * self.rows(head)
            + self.p(6)
            + words.len() as i32 * self.rows(body);
        let bar = page.percent.map(|_| self.p(12) + self.p(16));
        let choices = self.hairline() + self.p(72);
        let height =
            self.p(24) + text_height.max(folder.h) + bar.unwrap_or_default() + self.p(24) + choices;
        let left = (self.size.0 - width) / 2;
        let card = Rect::new(left, (self.size.1 / 2 - height * 52 / 100).max(0), width, height);
        self.card(card);
        let mut y = card.y + self.p(24);
        self.folder(folder.moved(card.x + pad, y + self.p(2)));
        let ink = self.palette.text;
        for row in &heading {
            self.put((card.x + column, y), head, row, ink);
            y += self.rows(head);
        }
        y += self.p(6);
        for row in &words {
            let ink = ink.towards(self.palette.muted, 70);
            self.put((card.x + column, y), body, row, ink);
            y += self.rows(body);
        }
        if let Some(percent) = page.percent {
            self.progress(Rect::new(card.x + column, y + self.p(12), room, self.p(16)), percent);
        }
        self.prompt_choices(&page.choices(), card, card.bottom() - choices, true);
        card.bottom()
    }

    /// A bar in `rect` that is `percent` hundredths full.
    fn progress(&mut self, rect: Rect, percent: u8) {
        let line = self.theme.panel.rule;
        self.boxed(rect, self.p(3), line, Colour::rgb(BOX_GROUND));
        let inside = rect.grown(-2 * self.hairline());
        let full = Rect { w: inside.w * i32::from(percent.min(100)) / 100, ..inside };
        if full.is_empty() {
            return;
        }
        let (top, bottom) = if self.palette.high {
            (self.palette.good, self.palette.good)
        } else {
            (Colour::rgb(0x5f_dc6c), Colour::rgb(0x1f_9a35))
        };
        let share = |y: i32| ((y - full.y).max(0) * 255 / full.h.max(1)).min(255) as u8;
        self.canvas.round(full, all_round(self.p(2)), |y| top.towards(bottom, share(y)));
    }

    /// A drive as it stands on a desk, in `rect`: its lid, and its front
    /// with a slot and a light.
    fn drive(&mut self, rect: Rect) {
        let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
        let lid = [
            (x + w * 0.16, y + h * 0.20),
            (x + w * 0.84, y + h * 0.20),
            (x + w, y + h * 0.48),
            (x, y + h * 0.48),
        ];
        self.canvas.shape(&lid, Colour::rgb(0xe9_edf2));
        let front = Rect::new(rect.x, rect.y + rect.h * 46 / 100, rect.w, rect.h * 34 / 100);
        let (top, bottom) = (Colour::rgb(0xc9_d0d9), Colour::rgb(0x9a_a4b1));
        let share = |y: i32| ((y - front.y).max(0) * 255 / front.h.max(1)).min(255) as u8;
        self.canvas.round(front, all_round(self.p(3)), |y| top.towards(bottom, share(y)));
        let slot = Rect::new(
            front.x + front.w * 14 / 100,
            front.y + (front.h - self.p(6)) / 2,
            front.w * 52 / 100,
            self.p(6),
        );
        self.canvas.round(slot, all_round(self.p(2)), |_| Colour::rgb(0x2a_3240));
        let light = self.p(5);
        let at = front.x + front.w * 82 / 100;
        let light = Rect::new(at, front.y + (front.h - light) / 2, light, light);
        self.canvas.round(light, all_round(light.w / 2), |_| Colour::rgb(0x3f_c45a));
    }

    /// A folder with an arrow over it that leads on: work with files.
    fn folder(&mut self, rect: Rect) {
        let (back, front) = (Colour::rgb(0xd9_9a2b), Colour::rgb(0xf6_c95c));
        let corner = self.p(3);
        let tab = Rect::new(rect.x, rect.y, rect.w * 9 / 20, rect.h / 2);
        self.canvas.round(tab, all_round(corner), |_| back);
        let behind = Rect::new(rect.x, rect.y + rect.h / 8, rect.w, rect.h * 7 / 8);
        self.canvas.round(behind, all_round(corner), |_| back);
        let before = Rect::new(rect.x, rect.y + rect.h / 4, rect.w, rect.h * 3 / 4);
        self.canvas.round(before, all_round(corner), |_| front);
        let (right, row) = (before.right() as f32, (before.y + before.h * 11 / 20) as f32);
        let point = self.p(1) as f32;
        let tip = (right - 7.0 * point, row);
        let arrow = [
            Line { from: (tip.0 - 19.0 * point, row), to: tip },
            Line { from: (tip.0 - 8.0 * point, row - 8.0 * point), to: tip },
            Line { from: (tip.0 - 8.0 * point, row + 8.0 * point), to: tip },
        ];
        self.canvas.stroke(&arrow, 7.0 * point, Colour::WHITE);
        self.canvas.stroke(&arrow, 4.0 * point, Colour::rgb(0x2b_8a3e));
    }

    /// How tall a key cap of a prompt's foot is.
    fn kbd_height(&self) -> i32 {
        self.rows(self.fine(125, 400)) + self.p(5)
    }

    /// The foot of a prompt, in `foot`: a keyboard, and what to press
    /// to be sure the system is asking, with the keys as caps. `pad` is
    /// the room at its left.
    fn prompt_foot(&mut self, foot: Rect, pad: i32) {
        let (words, caps) = (self.fine(135, 400), self.fine(125, 400));
        let (hair, gap, color) = (self.hairline(), self.p(10), self.palette.muted);
        self.canvas.round(
            Rect::new(foot.x + hair, foot.y, foot.w - 2 * hair, foot.h - hair),
            [
                0,
                0,
                self.theme.panel.radius.max(self.p(5)) - hair,
                self.theme.panel.radius.max(self.p(5)) - hair,
            ],
            |_| Colour::BLACK.covering(70),
        );
        self.canvas.fill(Rect::new(foot.x, foot.y, foot.w, hair), self.theme.panel.rule);
        let middle_row = foot.y + hair + (foot.h - hair) / 2;
        let mut x = foot.x + pad;
        let unit = self.p(1) as f32;
        let (icon_left, icon_top) = (x as f32, (middle_row - self.p(7)) as f32);
        let icon = Rect::new(x, middle_row - self.p(7), self.p(18), self.p(14));
        self.canvas.ring(icon, self.p(2), self.p(1).max(1), color);
        let at = |across: f32, down: f32| (icon_left + across * unit, icon_top + down * unit);
        let keys = [4.0, 7.0, 10.0, 13.0]
            .map(|across| Line { from: at(across, 5.0), to: at(across + 1.0, 5.0) });
        self.canvas.stroke(&keys, unit * 1.4, color);
        self.canvas.stroke(&[Line { from: at(5.0, 9.0), to: at(13.0, 9.0) }], unit * 1.4, color);
        x += icon.w + gap;
        let at_keys = PROMPT_FOOT.find("Ctrl").unwrap_or(PROMPT_FOOT.len());
        let lead = PROMPT_FOOT[..at_keys].trim_end();
        let row = middle(self.letters, words, foot.y + hair, foot.h - hair);
        self.put((x, row), words, lead, color);
        x += self.width(words, lead) + gap;
        for (at, key) in PROMPT_FOOT[at_keys..].trim_end_matches('.').split('+').enumerate() {
            if at > 0 {
                let plus = middle(self.letters, words, foot.y + hair, foot.h - hair);
                self.put((x, plus), words, "+", color);
                x += self.width(words, "+") + gap;
            }
            x += self.key_cap((x, middle_row), caps, key) + gap;
        }
    }

    /// A key cap with `key` on it, its left edge at column `at.0` and
    /// its middle at row `at.1`; how wide it is.
    fn key_cap(&mut self, at: (i32, i32), face: Face, key: &str) -> i32 {
        let hair = self.hairline();
        let rect = Rect::new(
            at.0,
            at.1 - self.kbd_height() / 2,
            self.width(face, key) + 2 * self.p(6) + 2 * hair,
            self.kbd_height(),
        );
        let (line, fill) = (self.palette.muted, self.theme.panel.fill.bottom);
        self.boxed(rect, self.p(3), line, fill);
        let base =
            Rect::new(rect.x + self.p(3), rect.bottom() - 2 * hair, rect.w - 2 * self.p(3), hair);
        self.canvas.fill(base, line);
        let top = middle(self.letters, face, rect.y, rect.h - self.p(1));
        self.put((rect.x + hair + self.p(6), top), face, key, self.palette.text);
        rect.w
    }

    /// The two buttons and the menus at the bottom.
    fn corners(&mut self, view: &View) {
        let (width, height) = self.size;
        let margin = self.p(34);
        let side = self.p(56);
        let aids = Rect::new(margin, height - self.p(26) - side, side, side);
        self.aids_button(aids);
        self.layout_box(aids.right() + self.p(18), aids.y + side / 2, &view.corners.layout);
        let power = Rect::new(
            width - margin - self.p(70),
            height - self.p(30) - self.p(44),
            self.p(70),
            self.p(44),
        );
        self.power_button(power);
        if let Some(battery) = &view.corners.battery {
            self.battery(battery, power);
        }
        if view.corners.aids.is_some() {
            self.aids_menu(aids);
        }
        if view.corners.power_menu {
            self.power_menu(power);
        }
    }

    /// The keyboard's layout in a box from column `left`, its middle at row
    /// `mid`, which is a button.
    fn layout_box(&mut self, left: i32, mid: i32, words: &str) {
        let face = self.face(16, 400);
        let (width, height) = (self.width(face, words) + 2 * self.p(10), self.p(30));
        let layout = Rect::new(left, mid - height / 2, width, height);
        let (line, fill, ink) = self.colors(Kind::Plain);
        self.boxed(layout, self.p(2), line, fill);
        let top = middle(self.letters, face, layout.y, layout.h);
        self.centered(layout.x + layout.w / 2, top, layout.w, face, words, ink);
        self.register(Control::Layout, layout, self.p(2));
    }

    /// The keyboard's layout alone in the bottom left corner.
    fn keyboard(&mut self, name: &str) {
        self.layout_box(self.p(34), self.size.1 - self.p(54), name);
    }

    /// The battery left of the power button: its picture and its
    /// percent, or while it has the focus the words the screen reader
    /// says. The words grow leftwards, so that they never cover the
    /// power button.
    fn battery(&mut self, battery: &Battery, power: Rect) {
        let face = self.face(16, 400);
        let words = if self.focus == Some(Control::Battery) {
            battery.words.clone()
        } else {
            format!("{}%", battery.percent)
        };
        let icon = (self.p(BATTERY_BOX.0), self.p(BATTERY_BOX.1));
        let (gap, room) = (self.p(8), self.p(6));
        let row = power.y + power.h / 2;
        let width = icon.0 + gap + self.width(face, &words);
        let right = power.x - self.p(18);
        let left = right - width;
        let colors = self.battery_colors();
        let scale = self.zoom.number() as f32;
        level::battery(
            &mut self.canvas,
            (left, row - icon.1 / 2),
            scale,
            battery.percent,
            battery.charging,
            &colors,
        );
        let top = row - self.rows(face) / 2;
        self.put((left + icon.0 + gap, top), face, &words, self.palette.text);
        let height = icon.1.max(self.rows(face));
        let rect = Rect::new(left, row - height / 2, width, height).grown(room);
        self.register(Control::Battery, rect, self.p(4));
    }

    /// The battery's colors: the theme's for its outline, its fill and
    /// its bolt, and the screen's own for the charge, which the words
    /// beside it share.
    fn battery_colors(&self) -> BatteryColors {
        let sizes = &self.theme.level;
        BatteryColors {
            outline: sizes.icon_line,
            back: sizes.icon_back,
            good: self.palette.good,
            warn: self.palette.warn,
            wrong: self.palette.wrong,
            bolt: sizes.bolt,
        }
    }

    /// The level drawn on a canvas of its own, which [`lay_over`] puts
    /// over the screen: the rectangle it covers on the screen and its
    /// pixels.
    fn level(&self, level: &level::Level) -> (Rect, Vec<u8>) {
        let (theme, letters) = (&self.theme, self.letters);
        let size = level::size(theme, letters);
        let (x, y) = level::place(theme, size, self.canvas.rect());
        let bounds = level::bounds(theme, letters);
        let mut pixels = vec![0; Canvas::bytes_of(&bounds)];
        level::draw(theme, letters, level, &mut Canvas::over(bounds, &mut pixels));
        (bounds.moved(x, y), pixels)
    }

    /// The accessibility button: a figure in a round button.
    fn aids_button(&mut self, rect: Rect) {
        let (line, _, _) = self.colors(Kind::Plain);
        let fill = self.theme.panel.fill.top;
        let radius = rect.w / 2;
        self.boxed(rect, radius, if self.palette.high { Colour::WHITE } else { line }, fill);
        let inner = Rect::new(
            rect.x + rect.w * 9 / 56,
            rect.y + rect.h * 9 / 56,
            rect.w * 38 / 56,
            rect.h * 38 / 56,
        );
        self.canvas.round(inner, all_round(inner.w / 2), |y| {
            Colour::rgb(0x59_d3c1).towards(
                Colour::rgb(0x13_6660),
                ((y - inner.y) * 255 / inner.h.max(1)).clamp(0, 255) as u8,
            )
        });
        let (x, y, unit) = ((inner.x + inner.w / 2) as f32, inner.y as f32, inner.w as f32 / 38.0);
        let head = Rect::new(
            (x - 3.1 * unit) as i32,
            (y + 6.0 * unit) as i32,
            (6.2 * unit) as i32,
            (6.2 * unit) as i32,
        );
        self.canvas.round(head, all_round(head.w / 2), |_| Colour::WHITE);
        let at = |dx: f32, dy: f32| (x + dx * unit, y + dy * unit);
        let figure = [
            Line { from: at(-10.0, 16.0), to: at(10.0, 16.0) },
            Line { from: at(0.0, 16.0), to: at(0.0, 23.0) },
            Line { from: at(0.0, 23.0), to: at(-5.0, 32.0) },
            Line { from: at(0.0, 23.0), to: at(5.0, 32.0) },
        ];
        self.canvas.stroke(&figure, (2.6 * unit).max(1.0), Colour::WHITE);
        self.register(Control::Aids, rect, radius);
    }

    /// The power button: a red button with the power sign and a
    /// triangle that says a menu opens from it.
    fn power_button(&mut self, rect: Rect) {
        let (line, fill) = (Colour::rgb(0xf3_9582), Colour::rgb(0xd8_4b37));
        let radius = self.p(3);
        self.boxed(rect, radius, line, fill);
        let (cx, cy) = (rect.x + rect.w / 2 - self.p(8), rect.y + rect.h / 2);
        let side = self.p(18);
        let circle = Rect::new(cx - side / 2, cy - side / 2, side, side);
        self.canvas.ring(circle, side / 2, self.p(2).max(1), Colour::WHITE);
        self.canvas
            .fill(Rect::new(cx - self.p(3), circle.y - self.p(1), self.p(6), self.p(6)), fill);
        let stem = [Line {
            from: (cx as f32, (cy - side / 2 - self.p(1)) as f32),
            to: (cx as f32, cy as f32),
        }];
        self.canvas.stroke(&stem, self.p(2).max(1) as f32, Colour::WHITE);
        let (tx, ty, half) = ((cx + side) as f32, cy as f32, self.p(4) as f32);
        self.canvas.shape(
            &[(tx - half, ty - half * 0.6), (tx + half, ty - half * 0.6), (tx, ty + half * 0.8)],
            Colour::WHITE,
        );
        self.register(Control::Power, rect, radius);
    }

    /// The menu of aids above the accessibility button.
    fn aids_menu(&mut self, aids: Rect) {
        let (row, pad) = (self.p(40), self.p(5));
        let menu = Rect::new(
            aids.x,
            aids.y - self.p(8) - 2 * pad - 5 * row,
            self.p(290),
            2 * pad + 5 * row,
        );
        self.card(menu);
        let face = self.face(15, 400);
        let panel = self.theme.panel;
        for (at, aid) in Aid::ALL.into_iter().enumerate() {
            let rect =
                Rect::new(menu.x + pad, menu.y + pad + at as i32 * row, menu.w - 2 * pad, row);
            let top = middle(self.letters, face, rect.y, rect.h);
            self.left(
                rect.x + self.p(14),
                top,
                rect.w - self.p(80),
                face,
                aid.words(),
                panel.words,
            );
            self.switch(rect, self.aids[aid.index()]);
            self.register(Control::Aid(aid), rect, self.p(4));
        }
    }

    /// A switch at the end of `row`, on or off.
    fn switch(&mut self, row: Rect, on: bool) {
        let panel = self.theme.panel;
        let (width, height) = (self.p(40), self.p(22));
        let track = Rect::new(
            row.right() - self.p(14) - width,
            row.y + (row.h - height) / 2,
            width,
            height,
        );
        let fill = if on { panel.chosen_line } else { panel.fill.bottom };
        self.boxed(track, height / 2, panel.key, fill);
        let knob = self.p(16);
        let inset = (height - knob) / 2;
        let left = if on { track.right() - inset - knob } else { track.x + inset };
        let color = match (on, self.palette.high) {
            (true, true) => Colour::BLACK,
            (true, false) => Colour::WHITE,
            (false, _) => panel.key,
        };
        self.canvas.round(
            Rect::new(left, track.y + inset, knob, knob),
            all_round(knob / 2),
            |_| color,
        );
    }

    /// The menu of the power button, above it.
    fn power_menu(&mut self, power: Rect) {
        let (row, pad, width) = (self.p(40), self.p(5), self.p(200));
        let height = 2 * pad + POWER_MENU.len() as i32 * row;
        let menu = Rect::new(power.right() - width, power.y - self.p(8) - height, width, height);
        self.card(menu);
        let face = self.face(15, 400);
        let words = self.theme.panel.words;
        for (at, (control, item)) in POWER_MENU.into_iter().enumerate() {
            let rect =
                Rect::new(menu.x + pad, menu.y + pad + at as i32 * row, menu.w - 2 * pad, row);
            let top = middle(self.letters, face, rect.y, rect.h);
            self.left(rect.x + self.p(14), top, rect.w - self.p(28), face, item, words);
            self.register(control, rect, self.p(4));
        }
    }
}

/// How a prompt's command box is laid out: its words in rows, and its
/// size.
struct CommandBox {
    rows: Vec<String>,
    width: i32,
    height: i32,
}

/// The buttons for `choices`, the one that a prompt leads to in the look of
/// the first.
fn answers(choices: &[Button]) -> Vec<(Control, Kind, &'static str)> {
    let answer = |&choice: &Button| {
        let primary = matches!(
            choice,
            Button::Allow
                | Button::AllowOnce
                | Button::Confirm
                | Button::Yes
                | Button::Unlock
                | Button::WhenDone(_)
        );
        let kind = if primary { Kind::Primary } else { Kind::Plain };
        (Control::Button(choice), kind, choice.words())
    };
    choices.iter().map(answer).collect()
}

/// Which lines of a prompt's files are cut to one row each, where the screen
/// is too low for all of them: the names, and also the line of where they go
/// from and to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Short {
    Nothing,
    Names,
    All,
}

/// How the box of a prompt's files is laid out: the rows of each line, and
/// its height.
struct FilesBox {
    names: Vec<Vec<String>>,
    places: Vec<Vec<String>>,
    height: i32,
}

/// How a prompt is laid out in its card, in pixels.
struct PromptLaid {
    width: i32,
    /// The width of the column that all but the shield stands in.
    room: i32,
    heading: Vec<String>,
    header_rows: i32,
    command: Option<CommandBox>,
    files: Option<FilesBox>,
    choices: i32,
    foot: i32,
    height: i32,
}

/// What a panel takes its password in, for [`Scene::entry`].
enum PanelEntry<'a> {
    Field(&'a FieldView),
    Button(Button),
}

impl Panel {
    /// The panel's password entry, as the drawing takes it.
    fn entry_of(&self) -> PanelEntry<'_> {
        match &self.password {
            Entry::Field(view) => PanelEntry::Field(view),
            Entry::Button => PanelEntry::Button(match self.purpose {
                Purpose::SignIn => Button::SignIn,
                Purpose::Unlock => Button::Unlock,
            }),
            Entry::AskForTime => PanelEntry::Button(Button::AskForTime),
        }
    }
}

/// The capital letters of a name's first and last words.
fn initials(shown: &str) -> String {
    let words: Vec<&str> = shown.split_whitespace().collect();
    let first = words.first().and_then(|word| word.chars().next());
    let last = words.last().filter(|_| words.len() > 1).and_then(|word| word.chars().next());
    first.into_iter().chain(last).flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::Backdrop;
    use crate::view::{Command, Corners, Field, Leaving, TileView};
    use std::sync::Arc;
    use window_frame::letters::Fixed;
    use window_frame::level::{Icon, Level, Shows};
    use window_frame::theme::{Chosen, Scheme, Source};

    fn person() -> Person {
        Person { shown: "Ana Lima".into(), account: "ana".into(), picture: None }
    }

    fn hidden(field: Field, count: usize) -> FieldView {
        FieldView { field, text: FieldText::Hidden(count) }
    }

    fn view(page: Page) -> View {
        View {
            time: "9:41".into(),
            date: "Friday, December 11".into(),
            page,
            corners: Corners { layout: "EN".into(), aids: None, power_menu: false, battery: None },
            focus: None,
            notice: None,
            level: None,
        }
    }

    fn battery(percent: u8, charging: bool) -> Battery {
        Battery { percent, charging, words: format!("{percent}%, about 3 h 10 min left") }
    }

    fn lines() -> Vec<Words> {
        vec![
            Words { mark: Mark::Wrong, words: "That password is not right.".into() },
            Words { mark: Mark::Wait, words: "Wait 4 seconds: 4 wrong tries.".into() },
            Words { mark: Mark::Warning, words: "Caps Lock is on".into() },
            Words { mark: Mark::Plain, words: "Keyboard: French (AZERTY)".into() },
        ]
    }

    fn panel(purpose: Purpose, entry: Entry) -> Page {
        Page::Panel(Panel {
            purpose,
            person: Some(person()),
            name: None,
            password: entry,
            lines: lines(),
            other_way: None,
            needs_secure_key: false,
            checking: false,
            back: true,
        })
    }

    /// A prompt for a password, with the answers `choices`.
    fn prompt(command: Option<(&str, bool)>, choices: &[Button]) -> Prompt {
        Prompt {
            heading: "Terminal wants to run a command as administrator".into(),
            command: command.map(|(shown, cut)| Command { shown: shown.into(), cut }),
            files: None,
            asked_by: Some("Asked by elevate, started in Terminal by ana".into()),
            words: "Type ana's password to allow it.".into(),
            warning: false,
            password: Some(hidden(Field::Password, 11)),
            key: None,
            other_way: None,
            lines: Vec::new(),
            choices: choices.to_vec(),
            checking: false,
            keyboard: None,
        }
    }

    /// A prompt for the job `heading` with files.
    fn files(heading: &str, names: &[&str], places: &[&str], warnings: &[&str]) -> Prompt {
        let lines = |lines: &[&str]| lines.iter().map(|&line| line.to_owned()).collect();
        let mut prompt = prompt(None, &[Button::Allow, Button::Cancel]);
        prompt.heading = heading.into();
        prompt.asked_by = None;
        prompt.files =
            Some(Files { names: lines(names), places: lines(places), warnings: lines(warnings) });
        prompt
    }

    /// The prompts for the key of a locked drive: its password, and its
    /// recovery key with all there is to say.
    fn drives() -> [Prompt; 2] {
        let mut password = prompt(None, &[Button::Unlock, Button::Cancel]);
        password.heading = "Unlock Old laptop".into();
        password.asked_by = None;
        password.words = "465 GB, locked with BitLocker.".into();
        password.password = Some(hidden(Field::DrivePassword, 10));
        password.key = Some(DriveKey { keep: Some(true), instead: Some(Button::UseRecoveryKey) });
        let mut key = password.clone();
        key.heading = "Unlock a-drive-with-as-long-a-name-as-any-gets-1234".into();
        key.words = "465 GB, locked with BitLocker. Everyone here can read it then.".into();
        key.password = Some(hidden(Field::RecoveryKey, 40));
        key.key = Some(DriveKey { keep: Some(false), instead: Some(Button::UsePassword) });
        key.lines = vec![Words { mark: Mark::Wrong, words: "Group 3 is not right.".into() }];
        [password, key]
    }

    /// The prompts of somebody who has a security key: for the password, for
    /// the key's PIN after a wrong one, and while the key is asked.
    fn with_a_key() -> [Prompt; 3] {
        let choices = [Button::Allow, Button::Cancel];
        let mut password = prompt(Some(("service restart sshd", false)), &choices);
        password.other_way = Some(Button::UseSecurityKey);
        let mut pin = password.clone();
        pin.other_way = Some(Button::UseYourPassword);
        pin.password = Some(hidden(Field::KeyPin, 4));
        pin.lines = lines();
        let asked = Prompt { checking: true, ..pin.clone() };
        [password, pin, asked]
    }

    /// The longest prompts for files that authd writes, the password wrong
    /// before and Caps Lock on.
    fn long_files() -> [Prompt; 2] {
        let name = "a-name-of-forty-char…its-end-1234.tar.gz";
        let renamed = format!("{name} as {name}, 999.9 MB");
        let place = "/users/somebody/a/path/of/sixt…aracters/with/its/end/12345678";
        let from = format!("from {place} and 9999 more folders to {place} and 9999 more folders");
        let rights = "They belong to somebody. Everyone else may change 1 of them. ".repeat(3);
        let rights = &rights[..150];
        let warnings = [
            "This changes how Dukovo works for everyone here.",
            "Everyone here may change 9999 of them from then on.",
            "Some of this is closed to you, and may be open to others where it goes.",
            "9999 names are in use there. What has them stays if it is the same, and otherwise \
             may be replaced.",
            "Some of these are links: whoever can change what they lead to changes the settings.",
        ];
        let all = [
            files(
                &format!("Copy “{name}” into {name}'s folder “{name}”?"),
                &[&renamed],
                &[&from],
                &[warnings[0], warnings[2], warnings[4], warnings[3]],
            ),
            files(
                "Undo what was done with 10000 items?",
                &[&renamed, &renamed, &renamed, "and 9997 more"],
                &[&from, "to finish an undo that was cut off", rights, rights],
                &[warnings[0], warnings[1], warnings[2], warnings[4]],
            ),
        ];
        let warning = |words: &str| Words { mark: Mark::Warning, words: words.into() };
        all.map(|mut prompt| {
            let wrong = "That password is not right.".into();
            prompt.lines =
                vec![Words { mark: Mark::Wrong, words: wrong }, warning("Caps Lock is on")];
            prompt
        })
    }

    /// The prompts: a password for a program with its command cut and
    /// shown all, an app's question with a warning, a question of
    /// `bundle grant`, a check that it is the person, one that is
    /// checking, and the ones for files.
    fn prompts() -> Vec<Page> {
        let long = "service restart sshd --reason \"the host key changed after the update of the \
                    base image and every client must see the new one\" /var/lib/containers/storage/overlay/0123456789abcdef0123456789abcdef0123456789abcdef";
        let cancel = [Button::Allow, Button::Cancel];
        let mut warning =
            prompt(None, &[Button::AllowOnce, Button::AlwaysAllow, Button::DontAllow]);
        warning.heading = "Notes wants to read what other apps keep".into();
        warning.asked_by = None;
        warning.words = "Passwords saved by Browser and Mail are kept there. Only allow it for \
                         an app you trust."
            .into();
        warning.warning = true;
        warning.password = None;
        let mut grant = prompt(None, &[Button::Yes, Button::No]);
        grant.heading = "Allow Photos to use the camera?".into();
        grant.password = None;
        grant.words = "Photos asks to share the camera with the apps it opens.".into();
        let mut confirm = prompt(None, &[Button::Confirm, Button::Cancel]);
        confirm.heading = "Notes wants to make sure it's you".into();
        confirm.asked_by =
            Some("Notes learns only whether you confirmed. It never sees your password.".into());
        confirm.words =
            "\u{201c}Show the passwords saved in this notebook.\u{201d} Type ana's password to confirm."
                .into();
        let mut checking = prompt(Some(("service restart sshd", false)), &cancel);
        checking.checking = true;
        let mut wrong = prompt(Some(("service restart sshd", false)), &cancel);
        wrong.lines = lines();
        [
            prompt(Some(("service restart sshd --reason \"the host\u{2026}", true)), &cancel),
            prompt(Some((long, false)), &cancel),
            warning,
            grant,
            confirm,
            checking,
            wrong,
            prompt(Some(("service restart sshd", false)), &cancel),
            files(
                "Copy 2 files into the system's settings?",
                &["fonts.conf, 3 KB", "local.conf, 1 KB"],
                &["from Downloads to /system/settings/fonts"],
                &["This changes how Dukovo works for everyone here."],
            ),
        ]
        .into_iter()
        .chain(long_files())
        .chain(drives())
        .chain(with_a_key())
        .map(Page::Prompt)
        .collect()
    }

    /// One view of every kind of page, with the corners' menus open.
    fn pages() -> Vec<View> {
        let tile = |at: usize| TileView {
            shown: format!("Person {at}"),
            account: format!("p{at}"),
            signed_in: at == 0,
            picture: None,
            guest: None,
        };
        let tiles = |count: usize, first: usize| {
            Page::People(People { tiles: (0..count).map(tile).collect(), first })
        };
        let password = Entry::Field(hidden(Field::Password, 9));
        let mut hidden_list = panel(Purpose::SignIn, Entry::Field(hidden(Field::Password, 0)));
        if let Page::Panel(panel) = &mut hidden_list {
            panel.person = None;
            panel.back = false;
            panel.name =
                Some(FieldView { field: Field::Name, text: FieldText::Shown("ana".into()) });
        }
        let mut by_key = panel(Purpose::SignIn, password.clone());
        let mut asked = panel(Purpose::Unlock, Entry::Field(hidden(Field::KeyPin, 0)));
        for (page, way) in [
            (&mut by_key, Button::UseSecurityKey),
            (&mut hidden_list, Button::UseSecurityKey),
            (&mut asked, Button::UseYourPassword),
        ] {
            let Page::Panel(panel) = page else { unreachable!() };
            (panel.other_way, panel.checking) = (Some(way), way == Button::UseYourPassword);
        }
        let administrator = [
            FieldView { field: Field::AdministratorName, text: FieldText::Shown("ana".into()) },
            hidden(Field::AdministratorPassword, 11),
        ];
        let pages = vec![
            tiles(4, 0),
            tiles(9, 2),
            panel(Purpose::SignIn, password.clone()),
            panel(Purpose::SignIn, Entry::Field(hidden(Field::Password, 0))),
            panel(Purpose::Unlock, password),
            panel(Purpose::Unlock, Entry::Button),
            hidden_list,
            Page::NewPassword(NewPassword {
                person: person(),
                new: hidden(Field::New, 14),
                again: hidden(Field::Again, 0),
                lines: lines(),
                checking: false,
            }),
            Page::Secure(Secure {
                signed_in_as: Some("Ana Lima (ana)".into()),
                choices: vec![Button::Lock, Button::SwitchUser, Button::SignOut, Button::Cancel],
            }),
            Page::Secure(Secure { signed_in_as: None, choices: vec![Button::Cancel] }),
            Page::ChangePassword(ChangePassword {
                person: person(),
                fields: [hidden(Field::Current, 5), hidden(Field::New, 0), hidden(Field::Again, 0)],
                lines: lines(),
                checking: false,
            }),
            Page::PowerCheck(PowerCheck {
                action: PowerItem::ShutDown,
                heading: "2 other people are signed in".into(),
                words: "They may lose work that is not saved. An administrator's password is \
                        needed to shut down now."
                    .into(),
                administrator: Some(administrator),
                lines: lines(),
                checking: false,
            }),
            Page::PowerCheck(PowerCheck {
                action: PowerItem::Restart,
                heading: "Ana Lima is signed in".into(),
                words: "Restarting ends the session.".into(),
                administrator: None,
                lines: Vec::new(),
                checking: false,
            }),
            Page::Note(Note {
                words: "The desktop did not start.".into(),
                button: Some(Button::TryAgain),
            }),
            Page::Note(Note { words: "The desktop is starting.".into(), button: None }),
            by_key,
            asked,
        ];
        let unfinished = Page::Unfinished(Unfinished {
            heading: "Copying 214 files is not finished".into(),
            words: "About 2 minutes left. Dukovo can sign you out when it is done.".into(),
            percent: Some(64),
            leaving: Leaving::SignOut,
        });
        let pages = pages.into_iter().chain(prompts()).chain([unfinished]).collect::<Vec<_>>();
        pages
            .into_iter()
            .map(|page| {
                let mut screen = view(page);
                screen.corners.aids = Some([true, false, false, true, false]);
                screen.corners.power_menu = true;
                screen.notice = Some("This is the system's own screen.".into());
                screen.corners.battery = Some(battery(72, true));
                screen
            })
            .collect()
    }

    /// Calls `check` for each scheme of the built-in theme at zoom 1
    /// and 2, with the screen's size in pixels.
    fn each_look(mut check: impl FnMut(&Look<'_>, (u32, u32), &str)) {
        let source = Source::built_in();
        let letters = Fixed::new();
        for scheme in Scheme::ALL {
            let theme = source.theme(Chosen { scheme, ..source.first() });
            for whole in [1.0, 2.0] {
                let zoom = Zoom::of(whole).unwrap();
                let look = Look { theme: &theme, letters: &letters, zoom, backdrop: None };
                let size = (1280 * whole as u32, 800 * whole as u32);
                check(&look, size, &format!("{} at {whole}", scheme.name()));
            }
        }
    }

    fn pixel(drawn: &Drawn, size: (u32, u32), x: i32, y: i32) -> [u8; 4] {
        let at = (y as usize * size.0 as usize + x as usize) * 4;
        drawn.pixels[at..at + 4].try_into().unwrap()
    }

    /// A panel's picture of `side` pixels: red on its left half, and
    /// fully transparent on its right half.
    fn half_red(side: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for _ in 0..side {
            for x in 0..side {
                bytes.extend(if x < side / 2 { [0, 0, 255, 255] } else { [0, 255, 0, 0] });
            }
        }
        bytes
    }

    #[test]
    fn a_picture_shows_inside_the_circle_and_the_corners_keep_the_ground() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::ALL[0], ..source.first() });
        let look =
            Look { theme: &theme, letters: &letters, zoom: Zoom::of(1.0).unwrap(), backdrop: None };
        let size = (1280, 800);
        let page = |picture: Option<Arc<Vec<u8>>>| {
            let mut panel = panel(Purpose::SignIn, Entry::Button);
            if let Page::Panel(inner) = &mut panel {
                inner.person.as_mut().unwrap().picture = picture;
            }
            view(panel)
        };
        let plain = draw(&page(None), &look, size, true);
        let with = draw(&page(Some(Arc::new(half_red(144)))), &look, size, true);
        // The circle is 144 pixels across, from x 568 and y 160.
        assert_eq!(pixel(&with, size, 600, 232), [0, 0, 255, 255]);
        // Where the picture is transparent the placeholder's ground shows,
        // without its letters, which are drawn at the middle.
        assert_eq!(pixel(&with, size, 680, 190), pixel(&plain, size, 680, 190));
        assert_ne!(pixel(&with, size, 640, 232), pixel(&plain, size, 640, 232));
        // The square's corners lie outside the circle.
        for (x, y) in [(569, 161), (710, 161), (569, 302), (710, 302)] {
            assert_eq!(pixel(&with, size, x, y), pixel(&plain, size, x, y), "{x} {y}");
        }
    }

    #[test]
    fn a_picture_of_another_side_is_not_drawn() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::ALL[0], ..source.first() });
        let look =
            Look { theme: &theme, letters: &letters, zoom: Zoom::of(1.0).unwrap(), backdrop: None };
        let size = (1280, 800);
        let mut wrong = panel(Purpose::SignIn, Entry::Button);
        if let Page::Panel(inner) = &mut wrong {
            inner.person.as_mut().unwrap().picture = Some(Arc::new(half_red(100)));
        }
        let plain = draw(&view(panel(Purpose::SignIn, Entry::Button)), &look, size, true);
        let with = draw(&view(wrong), &look, size, true);
        assert_eq!(with.pixels, plain.pixels);
    }

    #[test]
    fn every_page_is_drawn_opaque_and_the_size_of_the_screen() {
        each_look(|look, size, name| {
            for screen in pages() {
                let drawn = draw(&screen, look, size, true);
                assert_eq!(drawn.pixels.len(), (size.0 * size.1 * 4) as usize, "{name}");
                assert!(
                    drawn.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255),
                    "{name}"
                );
            }
        });
    }

    #[test]
    fn every_control_is_drawn_inside_the_screen_and_over_no_other() {
        each_look(|look, size, name| {
            let screen_rect = Rect::new(0, 0, size.0 as i32, size.1 as i32);
            for screen in pages() {
                let drawn = draw(&screen, look, size, true);
                let wanted = screen.controls();
                let drawn_controls: Vec<Control> = drawn.controls.iter().map(|c| c.0).collect();
                assert_eq!(drawn_controls.len(), wanted.len(), "{name}: {wanted:?}");
                assert!(wanted.iter().all(|control| drawn_controls.contains(control)), "{name}");
                for (at, (control, rect)) in drawn.controls.iter().enumerate() {
                    assert!(!rect.is_empty(), "{name}: {control:?}");
                    assert_eq!(rect.shared(&screen_rect), *rect, "{name}: {control:?} {rect:?}");
                    for (other, other_rect) in &drawn.controls[at + 1..] {
                        assert!(
                            rect.shared(other_rect).is_empty(),
                            "{name}: {control:?} {rect:?} overlaps {other:?} {other_rect:?}"
                        );
                    }
                }
            }
        });
    }

    #[test]
    fn the_focused_control_has_a_ring_around_it() {
        each_look(|look, size, name| {
            for screen in pages() {
                let plain = draw(&screen, look, size, true);
                let controls = screen.controls();
                // A prompt being checked has nothing to reach.
                let Some(last) = controls.len().checked_sub(1) else { continue };
                let sampled = [0, controls.len() / 2, last];
                for control in sampled.map(|at| controls[at]) {
                    let mut focused = screen.clone();
                    focused.focus = Some(control);
                    let with = draw(&focused, look, size, true);
                    let rect = with.controls.iter().find(|c| c.0 == control).unwrap().1;
                    let near = rect.grown(look.zoom.pixels(5));
                    let ring_differs = (near.y..near.bottom()).any(|y| {
                        (near.x..near.right()).any(|x| {
                            !rect.contains(x, y)
                                && pixel(&with, size, x, y) != pixel(&plain, size, x, y)
                        })
                    });
                    assert!(ring_differs, "{name}: no ring around {control:?}");
                }
            }
        });
    }

    /// The first screen's view with a battery of `percent`, drawn at
    /// zoom 1 on 1280 by 800 pixels in the dark scheme, and where its
    /// controls lie.
    fn with_battery(percent: u8, charging: bool, focus: bool) -> (Drawn, Rect, Rect) {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::ALL[0], ..source.first() });
        let look =
            Look { theme: &theme, letters: &letters, zoom: Zoom::of(1.0).unwrap(), backdrop: None };
        let mut screen = view(Page::Note(Note { words: "x".into(), button: None }));
        screen.corners.battery = Some(battery(percent, charging));
        screen.focus = focus.then_some(Control::Battery);
        let drawn = draw(&screen, &look, (1280, 800), true);
        let found = |wanted| drawn.controls.iter().find(|c| c.0 == wanted).unwrap().1;
        let (battery, power) = (found(Control::Battery), found(Control::Power));
        (drawn, battery, power)
    }

    #[test]
    fn the_battery_is_left_of_the_power_button_with_its_charge_in_proportion() {
        // The charge is the palette's good color: 24 of 34 columns of
        // the icon at 100 percent.
        let good = [0xa8, 0xd8, 0x9b, 255];
        let charge = |percent: u8| {
            let (drawn, battery, power) = with_battery(percent, false, false);
            assert!(battery.right() <= power.x && battery.y < power.bottom(), "{battery:?}");
            let row = power.y + power.h / 2;
            let (from, to) = (battery.x, battery.x + 40);
            (from..to).filter(|&x| pixel(&drawn, (1280, 800), x, row) == good).count()
        };
        assert_eq!((charge(100), charge(72), charge(36), charge(0)), (24, 17, 9, 0));
    }

    #[test]
    fn the_battery_says_its_percent_and_while_it_has_the_focus_its_words_growing_leftwards() {
        let (plain, short, power) = with_battery(72, false, false);
        let (focused, long, same) = with_battery(72, false, true);
        assert_eq!(power, same);
        // The words are as wide as the screen reader's: 3 letters and
        // then 26 of 8 columns, so the right edge stays.
        assert_eq!(short.right(), long.right());
        assert_eq!(long.w - short.w, (26 - 3) * 8);
        assert!(long.right() <= power.x);
        // Something is written in the part the words grew into.
        let row = power.y + power.h / 2;
        let written = (long.x..short.x).any(|x| {
            (row - 8..row + 8)
                .any(|y| pixel(&focused, (1280, 800), x, y) != pixel(&plain, (1280, 800), x, y))
        });
        assert!(written);
    }

    #[test]
    fn a_charging_battery_has_a_bolt_over_its_charge() {
        let (idle, battery, _) = with_battery(72, false, false);
        let (charging, _, _) = with_battery(72, true, false);
        let white = |drawn: &Drawn| {
            (battery.x..battery.x + 40)
                .flat_map(|x| (battery.y..battery.bottom()).map(move |y| (x, y)))
                .filter(|&(x, y)| pixel(drawn, (1280, 800), x, y) == [255, 255, 255, 255])
                .count()
        };
        assert_eq!(white(&idle), 0);
        assert!(white(&charging) > 2);
    }

    #[test]
    fn a_level_is_drawn_over_the_screen_centered_near_its_bottom() {
        each_look(|look, size, name| {
            let mut screen = view(Page::Note(Note { words: "x".into(), button: None }));
            let plain = draw(&screen, look, size, true);
            screen.level = Some(Level { icon: Icon::Brightness, shows: Shows::Percent(60) });
            let with = draw(&screen, look, size, true);
            let theme = look.theme.zoomed(look.zoom);
            let (width, height) = level::size(&theme, look.letters);
            let boxed = Rect::new(
                (size.0 as i32 - width) / 2,
                size.1 as i32 - theme.level.lift - (height - theme.level.shadow_rows),
                width,
                height - theme.level.shadow_rows,
            );
            assert_eq!(
                pixel(&with, size, boxed.x + width / 2, boxed.y),
                [theme.level.line.blue, theme.level.line.green, theme.level.line.red, 255],
                "{name}"
            );
            assert!(with.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255), "{name}");
            // The corners of the screen and the row above the box are
            // as they were; the box's inside is not.
            for (x, y) in [(0, 0), (size.0 as i32 - 1, 0), (boxed.x + width / 2, boxed.y - 1)] {
                assert_eq!(pixel(&with, size, x, y), pixel(&plain, size, x, y), "{name} {x} {y}");
            }
            let drawn_inside = (boxed.x..boxed.right()).any(|x| {
                (boxed.y..boxed.bottom())
                    .any(|y| pixel(&with, size, x, y) != pixel(&plain, size, x, y))
            });
            assert!(drawn_inside, "{name}");
            // A screen with no panel shows no level.
            assert_eq!(
                draw(&screen, look, size, false).pixels,
                draw(
                    &view(Page::Note(Note { words: "x".into(), button: None })),
                    look,
                    size,
                    false
                )
                .pixels,
                "{name}"
            );
        });
    }

    #[test]
    fn a_second_screen_shows_the_ground_and_the_clock_and_no_control() {
        each_look(|look, size, name| {
            let screen = &pages()[2];
            let second = draw(screen, look, size, false);
            assert!(second.controls.is_empty(), "{name}");
            assert!(second.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255), "{name}");
            let first = draw(screen, look, size, true);
            assert_ne!(first.pixels, second.pixels, "{name}");
            // The clock is on both, and the middle of the screen only
            // on the one with the panel.
            let (clock, middle) = (size.0 as i32 / 20, size.0 as i32 / 2);
            let row = look.zoom.pixels(60);
            assert_eq!(pixel(&first, size, clock, row), pixel(&second, size, clock, row), "{name}");
            let down = size.1 as i32 / 4;
            assert_ne!(
                pixel(&first, size, middle, down),
                pixel(&second, size, middle, down),
                "{name}"
            );
        });
    }

    #[test]
    fn the_ground_is_shaded_from_the_top_to_the_bottom() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::Dark, ..source.first() });
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: None };
        let size = (400, 300);
        let drawn = draw(&pages()[13], &look, size, false);
        assert_ne!(pixel(&drawn, size, 390, 2), pixel(&drawn, size, 390, 297));
        assert_eq!(pixel(&drawn, size, 390, 100), pixel(&drawn, size, 399, 100));
    }

    #[test]
    fn a_password_shows_one_dot_for_each_character() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::Dark, ..source.first() });
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: None };
        let size = (1280, 800);
        let dark_dots = |count: usize| {
            let screen = view(panel(Purpose::SignIn, Entry::Field(hidden(Field::Password, count))));
            let drawn = draw(&screen, &look, size, true);
            let field =
                drawn.controls.iter().find(|c| c.0 == Control::Field(Field::Password)).unwrap().1;
            let row = field.y + field.h / 2;
            let ink = [0x26, 0x1b, 0x14, 255];
            let mut runs = 0;
            let mut inside = false;
            for x in field.x..field.right() {
                let dark = pixel(&drawn, size, x, row) == ink;
                runs += i32::from(dark && !inside);
                inside = dark;
            }
            runs
        };
        assert_eq!((dark_dots(0), dark_dots(1), dark_dots(5)), (0, 1, 5));
    }

    #[test]
    fn a_checking_panel_draws_its_field_and_reaches_none_of_it() {
        each_look(|look, size, name| {
            let mut waiting = pages()[2].clone();
            let Page::Panel(panel) = &mut waiting.page else { unreachable!() };
            panel.checking = true;
            let drawn = draw(&waiting, look, size, true);
            assert!(
                drawn.controls.iter().all(|c| !matches!(c.0, Control::Field(_) | Control::Go)),
                "{name}"
            );
        });
    }

    #[test]
    fn a_checking_prompt_draws_its_field_and_choices_and_reaches_none_of_them() {
        each_look(|look, size, name| {
            let checking = pages()
                .into_iter()
                .find(|screen| matches!(&screen.page, Page::Prompt(prompt) if prompt.checking));
            let drawn = draw(&checking.unwrap(), look, size, true);
            let page: Vec<Control> = drawn.controls.iter().map(|c| c.0).collect();
            assert!(
                page.iter()
                    .all(|c| !matches!(c, Control::Field(_) | Control::Go | Control::Button(_))),
                "{name}: {page:?}"
            );
        });
    }

    #[test]
    fn a_cut_command_has_show_all_beside_it_and_a_whole_one_has_none() {
        each_look(|look, size, name| {
            let (cut, whole) = (prompts().remove(0), prompts().remove(1));
            let reached = |page: Page| {
                let drawn = draw(&view(page), look, size, true);
                drawn.controls.iter().any(|c| c.0 == Control::Button(Button::ShowAll))
            };
            assert!(reached(cut), "{name}");
            assert!(!reached(whole), "{name}");
        });
    }

    #[test]
    fn the_longest_words_about_files_leave_the_choices_on_the_smallest_screen() {
        let theme = Source::built_in().theme(Source::built_in().first());
        let letters = Fixed::new();
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: None };
        let size = (800, 600);
        let whole = Rect::new(0, 0, 800, 600);
        for prompt in long_files() {
            let screen = view(Page::Prompt(prompt));
            let drawn = draw(&screen, &look, size, true);
            for (control, rect) in &drawn.controls {
                assert_eq!(rect.shared(&whole), *rect, "{control:?}");
            }
        }
    }

    #[test]
    fn a_long_line_is_cut_in_its_middle_to_the_room_there_is() {
        let theme = Source::built_in().theme(Source::built_in().first());
        let letters = Fixed::new();
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: None };
        let mut pixels = vec![0; 40 * 40 * 4];
        let scene = Scene::new(&view(prompts().remove(0)), &look, (40, 40), &mut pixels);
        let face = scene.fine(145, 400);
        let wide = scene.width(face, "0123456789");
        assert_eq!(scene.cut(face, wide, "0123456789"), "0123456789");
        let cut = scene.cut(face, wide, "0123456789abcdef");
        assert!(scene.width(face, &cut) <= wide);
        assert!(
            cut.starts_with("012") && cut.contains(letters.cut()) && cut.ends_with("def"),
            "{cut}"
        );
        assert_eq!(scene.cut(face, 0, "0123"), letters.cut());
    }

    #[test]
    fn the_padlock_on_a_prompts_shield_has_its_shackle() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::Dark, ..source.first() });
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: None };
        let size = (1280, 800);
        let drawn = draw(&view(prompts().remove(0)), &look, size, true);
        let ink = |x: i32, y: i32| pixel(&drawn, size, x, y) == [0xfd, 0xf7, 0xf2, 0xff];
        let across = (LOCK[1].0 - LOCK[0].0) as i32;
        let body = (1..size.1 as i32).find_map(|y| {
            (1..size.0 as i32 - across).find_map(|x| {
                let all = (x..x + across).all(|x| ink(x, y));
                (all && !ink(x - 1, y) && !ink(x + across, y)).then_some((x, y))
            })
        });
        // The body's first row with its whole width is under its round
        // corners: three rows above them are the shackle's two sides, with
        // the shield between them.
        let (left, top) = body.expect("the padlock's body");
        let (middle, above) = (left + across / 2, top - 5);
        let aside = (SHIELD_BOX.0 / 2.0 - shackle().next().unwrap().0) as i32;
        assert!(ink(middle - aside, above) && ink(middle + aside - 1, above));
        assert!(!ink(middle, above) && !ink(left, above) && !ink(left + across - 1, above));
    }

    #[test]
    fn the_choices_of_a_prompt_are_in_order_and_the_first_allowing_one_is_primary() {
        each_look(|look, size, name| {
            let warning = view(prompts().remove(2));
            let drawn = draw(&warning, look, size, true);
            let buttons: Vec<(Button, i32)> = drawn
                .controls
                .iter()
                .filter_map(|(c, rect)| match c {
                    Control::Button(button) => Some((*button, rect.x)),
                    _ => None,
                })
                .collect();
            let wanted = [Button::AllowOnce, Button::AlwaysAllow, Button::DontAllow];
            assert_eq!(buttons.iter().map(|b| b.0).collect::<Vec<_>>(), wanted, "{name}");
            assert!(buttons.windows(2).all(|pair| pair[0].1 < pair[1].1), "{name}");
        });
    }

    #[test]
    fn a_backdrop_is_the_ground_of_a_prompt_and_of_no_other_page() {
        let source = Source::built_in();
        let letters = Fixed::new();
        let theme = source.theme(Chosen { scheme: Scheme::Dark, ..source.first() });
        let size = (640, 400);
        let backdrop = Backdrop::soften([200, 100, 50, 255].repeat(64 * 40), (64, 40)).unwrap();
        let look =
            Look { theme: &theme, letters: &letters, zoom: Zoom::ONE, backdrop: Some(&backdrop) };
        let screens = pages();
        let prompt = screens.iter().find(|s| matches!(s.page, Page::Prompt(_))).unwrap();
        let over = draw(prompt, &look, size, true);
        assert_eq!(pixel(&over, size, 5, 5), [110, 55, 27, 255]);
        assert!(over.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        let panel = draw(&screens[2], &look, size, true);
        let plain = Look { backdrop: None, ..look };
        assert_eq!(panel.pixels, draw(&screens[2], &plain, size, true).pixels);
    }

    #[test]
    fn initials_are_the_capitals_of_the_first_and_the_last_word() {
        assert_eq!(initials("Ana Lima"), "AL");
        assert_eq!(initials("ana maria de lima"), "AL");
        assert_eq!(initials("guest"), "G");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn the_button_that_changes_a_password_says_change_on_its_own_page() {
        let screens = pages();
        assert_eq!(button_words(&screens[10], Button::ChangePassword), "Change");
        assert_eq!(button_words(&screens[8], Button::ChangePassword), "Change a password");
        assert_eq!(button_words(&screens[8], Button::Lock), "Lock");
    }

    /// A made-up desktop of `size` pixels: a gradient with a dark
    /// terminal and a pale page of text over it, for a prompt to stand
    /// over.
    fn sample_desktop(size: (u32, u32)) -> Vec<u8> {
        let (width, height) = (size.0 as usize, size.1 as usize);
        let mut pixels = Vec::with_capacity(width * height * 4);
        let inside = |x: usize, y: usize, (left, top, wide, high): (usize, usize, usize, usize)| {
            x >= left * width / 1440
                && x < (left + wide) * width / 1440
                && y >= top * height / 810
                && y < (top + high) * height / 810
        };
        for y in 0..height {
            for x in 0..width {
                let shade = (y * 60 / height) as u8;
                let (red, green, blue) = if inside(x, y, (120, 90, 820, 470)) {
                    (8, 12, 20)
                } else if inside(x, y, (700, 330, 620, 380)) {
                    (110, 112, 118)
                } else {
                    (14 - shade / 6, 40 - shade / 2, 90 - shade)
                };
                pixels.extend_from_slice(&[blue, green, red, 255]);
            }
        }
        pixels
    }

    /// The fonts of the folder `SCREENS_FONTS` names (or the image's),
    /// else the consoles' letters.
    fn render_letters(source: &Source) -> Box<dyn window_frame::letters::Letters> {
        let folder =
            std::env::var("SCREENS_FONTS").unwrap_or_else(|_| "/system/resources/fonts".to_owned());
        match window_frame::letters::Fonts::load(std::path::Path::new(&folder), &source.fonts()) {
            Ok(fonts) => Box::new(fonts),
            Err(error) => {
                eprintln!("no desktop fonts ({error}): drawing with the consoles' letters");
                Box::new(Fixed::new())
            }
        }
    }

    /// Writes `drawn` as the PNG `name` in `folder`.
    fn write_png(folder: &std::path::Path, name: &str, drawn: &Drawn, size: (u32, u32)) {
        let rgb: Vec<u8> =
            drawn.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        let file = std::fs::File::create(folder.join(name)).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size.0, size.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
    }

    /// Draws every page of the table, and the prompts over a sample
    /// desktop, at 1440 by 810 points and zoom 2, as PNG files in the
    /// folder `SCREENS_OUT` names, to be held against the mockups of
    /// plan 22a. `SCREENS_FONTS` names the folder of the fonts.
    #[test]
    #[ignore = "writes pictures into the folder SCREENS_OUT"]
    fn every_page_is_written_as_a_picture() {
        let folder = std::path::PathBuf::from(std::env::var("SCREENS_OUT").unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let source = Source::built_in();
        let theme = source.theme(Chosen { scheme: Scheme::Dark, ..source.first() });
        let letters = render_letters(source);
        let size = (2880, 1620);
        let desktop = Backdrop::soften(sample_desktop(size), size).unwrap();
        let plain = Look {
            theme: &theme,
            letters: &*letters,
            zoom: Zoom::of(2.0).unwrap(),
            backdrop: None,
        };
        for (at, screen) in pages().iter().enumerate() {
            write_png(
                &folder,
                &format!("page-{at:02}.png"),
                &draw(screen, &plain, size, true),
                size,
            );
        }
        let over = Look { backdrop: Some(&desktop), ..plain };
        for (at, page) in prompts().into_iter().enumerate() {
            let mut screen = view(page);
            screen.focus = screen.controls().first().copied();
            if let Some(field) =
                screen.controls().into_iter().find(|c| matches!(c, Control::Field(_)))
            {
                screen.focus = Some(field);
            }
            write_png(
                &folder,
                &format!("prompt-{at}.png"),
                &draw(&screen, &over, size, true),
                size,
            );
        }
    }
}
