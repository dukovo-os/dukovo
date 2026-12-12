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
//! gentle shade from the top of the screen to its bottom. Where a
//! screen looks wrong, draw the view on the host with the built-in
//! theme and compare it with the mockups of plan 22a.

use window_frame::canvas::{Canvas, Colour, Line, Rect, all_round};
use window_frame::letters::{Face, Letters, fitted, middle};
use window_frame::{Theme, Zoom};

use crate::view::{
    Aid, Button, ChangePassword, Control, Entry, FieldText, FieldView, Line as Words, Mark,
    NewPassword, Note, Page, Panel, People, Person, PowerCheck, PowerItem, Purpose, Secure,
    TILES_SHOWN, View,
};

/// What the password panel says where the secure key has to be pressed
/// first (`secure-key = "required"`).
pub const SECURE_KEY_WORDS: &str = "Press Ctrl+Alt+Delete to type your password.";

/// What a new password's page says under the person's name.
pub const NEW_PASSWORD_HEADING: &str = "Choose a new password";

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
    let mut pixels = vec![0; Canvas::bytes_of(&screen)];
    let mut scene = Scene::new(view, look, size, &mut pixels);
    scene.ground();
    scene.clock(view);
    if panel_here {
        let bottom = scene.page(view);
        scene.notice(view, bottom);
        scene.corners(view);
        scene.mark();
    }
    scene.focus_ring();
    let controls = scene.controls;
    Drawn { pixels, controls }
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
        }
    }

    /// The colors and the initials of a round picture's placeholder.
    fn avatar(&mut self, rect: Rect, shown: &str, account: &str) {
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
        self.avatar(Rect::new(mid - side / 2, top, side, side), &person.shown, &person.account);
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
        let hair = self.hairline();
        self.canvas.round(rect, all_round(radius), |_| line);
        self.canvas.round(rect.grown(-hair), all_round((radius - hair).max(0)), |_| fill);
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
        let (arrow, gap, side) = (self.p(44), self.p(24), self.p(112));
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
            self.avatar(picture, &tile.shown, &tile.account);
            let mut y = picture.bottom() + self.p(14);
            self.centered(mid, y, wide - self.p(8), name, &tile.shown, self.palette.text);
            y += self.rows(name) + self.p(3);
            if tile.signed_in {
                self.centered(mid, y, wide - self.p(8), small, "Signed in", self.palette.good);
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
            y = self.who(y, person, 144);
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
            PanelEntry::Button(purpose) => {
                let (control, words) = match purpose {
                    Purpose::SignIn => (Control::Button(Button::SignIn), Button::SignIn.words()),
                    Purpose::Unlock => (Control::Button(Button::Unlock), Button::Unlock.words()),
                };
                let left = self.size.0 / 2 - self.button_width(words) / 2;
                self.button(control, (left, at.1), Kind::Primary, words);
            }
        }
        at.1 + height
    }

    /// A new password chosen at the sign-in.
    fn new_password(&mut self, new: &NewPassword, top: i32) -> i32 {
        let (mid, width) = (self.size.0 / 2, self.p(346));
        let left = mid - width / 2;
        let on = !new.checking;
        let mut y = self.who(top, &new.person, 144);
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
                self.avatar(Rect::new(left, y, side, side), shown, account);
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
        self.shield(shield);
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

    /// The shield a question about other people's work has.
    fn shield(&mut self, rect: Rect) {
        let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
        let corners =
            [(x, y), (x + w, y), (x + w, y + h * 0.55), (x + w / 2.0, y + h), (x, y + h * 0.55)];
        self.canvas.shape(&corners, Colour::rgb(0xe2_7a3f));
        let lock = Rect::new(
            rect.x + rect.w * 3 / 10,
            rect.y + rect.h * 4 / 10,
            rect.w * 4 / 10,
            rect.h * 3 / 10,
        );
        self.canvas.round(lock, all_round(self.p(2)), |_| Colour::WHITE);
    }

    /// The two buttons and the menus at the bottom.
    fn corners(&mut self, view: &View) {
        let (width, height) = self.size;
        let margin = self.p(34);
        let side = self.p(56);
        let aids = Rect::new(margin, height - self.p(26) - side, side, side);
        self.aids_button(aids);
        let face = self.face(16, 400);
        let box_width = self.width(face, &view.corners.layout) + 2 * self.p(10);
        let box_height = self.p(30);
        let layout = Rect::new(
            aids.right() + self.p(18),
            aids.y + (side - box_height) / 2,
            box_width,
            box_height,
        );
        let (line, fill, ink) = self.colors(Kind::Plain);
        self.boxed(layout, self.p(2), line, fill);
        let top = middle(self.letters, face, layout.y, layout.h);
        self.centered(layout.x + layout.w / 2, top, layout.w, face, &view.corners.layout, ink);
        self.register(Control::Layout, layout, self.p(2));
        let power = Rect::new(
            width - margin - self.p(70),
            height - self.p(30) - self.p(44),
            self.p(70),
            self.p(44),
        );
        self.power_button(power);
        if view.corners.aids.is_some() {
            self.aids_menu(aids);
        }
        if view.corners.power_menu {
            self.power_menu(power);
        }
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
        let menu = Rect::new(
            power.right() - width,
            power.y - self.p(8) - 2 * pad - 2 * row,
            width,
            2 * pad + 2 * row,
        );
        self.card(menu);
        let face = self.face(15, 400);
        let words = self.theme.panel.words;
        for (at, item) in [PowerItem::ShutDown, PowerItem::Restart].into_iter().enumerate() {
            let rect =
                Rect::new(menu.x + pad, menu.y + pad + at as i32 * row, menu.w - 2 * pad, row);
            let top = middle(self.letters, face, rect.y, rect.h);
            self.left(rect.x + self.p(14), top, rect.w - self.p(28), face, item.words(), words);
            self.register(Control::PowerItem(item), rect, self.p(4));
        }
    }
}

/// What a panel takes its password in, for [`Scene::entry`].
enum PanelEntry<'a> {
    Field(&'a FieldView),
    Button(Purpose),
}

impl Panel {
    /// The panel's password entry, as the drawing takes it.
    fn entry_of(&self) -> PanelEntry<'_> {
        match &self.password {
            Entry::Field(view) => PanelEntry::Field(view),
            Entry::Button => PanelEntry::Button(self.purpose),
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
    use crate::view::{Corners, Field, TileView};
    use window_frame::letters::Fixed;
    use window_frame::theme::{Chosen, Scheme, Source};

    fn person() -> Person {
        Person { shown: "Ana Lima".into(), account: "ana".into() }
    }

    fn hidden(field: Field, count: usize) -> FieldView {
        FieldView { field, text: FieldText::Hidden(count) }
    }

    fn view(page: Page) -> View {
        View {
            time: "9:41".into(),
            date: "Friday, December 11".into(),
            page,
            corners: Corners { layout: "EN".into(), aids: None, power_menu: false },
            focus: None,
            notice: None,
        }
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
            needs_secure_key: false,
            checking: false,
            back: true,
        })
    }

    /// One view of every kind of page, with the corners' menus open.
    fn pages() -> Vec<View> {
        let tile = |at: usize| TileView {
            shown: format!("Person {at}"),
            account: format!("p{at}"),
            signed_in: at == 0,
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
        ];
        pages
            .into_iter()
            .map(|page| {
                let mut screen = view(page);
                screen.corners.aids = Some([true, false, false, true, false]);
                screen.corners.power_menu = true;
                screen.notice = Some("This is the system's own screen.".into());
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
                let look = Look { theme: &theme, letters: &letters, zoom };
                let size = (1280 * whole as u32, 800 * whole as u32);
                check(&look, size, &format!("{} at {whole}", scheme.name()));
            }
        }
    }

    fn pixel(drawn: &Drawn, size: (u32, u32), x: i32, y: i32) -> [u8; 4] {
        let at = (y as usize * size.0 as usize + x as usize) * 4;
        drawn.pixels[at..at + 4].try_into().unwrap()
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
                let sampled = [0, controls.len() / 2, controls.len() - 1];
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
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE };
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
        let look = Look { theme: &theme, letters: &letters, zoom: Zoom::ONE };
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
}
