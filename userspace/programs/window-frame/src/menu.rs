// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The look of a window's menu: a panel ([`crate::panel`]) of
//! [`Choice`]s.
//!
//! It is the look of the menus in the programs' windows and on the
//! taskbar, which draw their own: a person sees one kind of menu. A column
//! of icons at the left ends in a thin upright line, a triangle stands at
//! the end of a line that opens another menu, and the lines between the
//! groups begin after the icons' column. The box lets nothing through
//! whatever theme is on, and casts a soft shadow.
//!
//! The icons are drawn here, each a body that is lighter at its top, as the
//! title bar's buttons are, and in the same colors in every theme.

use crate::canvas::{Canvas, Colour, Line, Radii, Rect, all_round};
use crate::draw::{Stroke, tick};
use crate::letters::{Face, Letters, middle, words};
use crate::panel::{Entry, Placed};
use crate::theme::{Soft, Theme};

/// The side of the box the icons are given in, and the side they show in.
const BOX: i32 = 18;
const SIDE: i32 = 16;

/// The height of a line, and of the room between two groups.
const ROW: i32 = 25;
const GAP: i32 = 9;

/// The room between the box's edge and its lines, and the radius of the
/// box's corners and of a chosen line's.
const PADDING: i32 = 4;
const RADIUS: i32 = 5;
const LINE_RADIUS: i32 = 2;

/// Where the icons' column has its middle, where the upright line is and
/// where the words begin, from a line's left end.
const COLUMN: i32 = 16;
const UPRIGHT_AT: i32 = 29;
const WORDS_AT: i32 = 32;

/// The room right of a line's words, and the least between them and what
/// stands at the line's end.
const MARGIN: i32 = 8;
const BETWEEN: i32 = 24;

/// The width and the height of the triangle, and the side of the dot.
const TRIANGLE: (i32, i32) = (5, 8);
const DOT: i32 = 6;

/// The soft shadow in a theme that has none of its own: how far down it
/// lies, how far it reaches, and how dark it is.
const SHADOW: (i32, i32, u8) = (5, 14, 115);

/// How far the colors of a line that is off go towards the box's fill.
const DIMMED: u8 = 150;

/// A picture at the left of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Layouts: two frames, one over the other.
    Layouts,
    /// Desktops: a folder's plate.
    Desktops,
    /// A screen.
    Screen,
    /// A picture of the screen: a pane between four corners.
    Picture,
    /// A window.
    Window,
    /// A time to wait: a clock.
    Clock,
    /// To close: a disc with a bar.
    Close,
    /// One more: a disc with a plus.
    More,
}

/// What a line says is so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    /// Nothing.
    #[default]
    None,
    /// It is on: a tick.
    On,
    /// It is the one of its group that is so: a dot.
    One,
}

/// A line of a menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice<'a> {
    /// What it says.
    pub words: &'a str,
    /// The key that does the same, or nothing.
    pub key: &'a str,
    /// The picture at its left.
    pub icon: Option<Icon>,
    /// The mark in the picture's place.
    pub check: Check,
    /// Whether it opens another menu.
    pub opens: bool,
    /// Whether it cannot be chosen now.
    pub off: bool,
}

/// Whether `entries` are a menu's.
pub(crate) fn is(entries: &[Entry<'_>]) -> bool {
    entries.iter().any(|entry| matches!(entry, Entry::Choice(_)))
}

/// The face of a menu's words.
fn face(theme: &Theme) -> Face {
    theme.text.body_face()
}

/// Places `entries` in a menu `width` wide.
pub(crate) fn place(theme: &Theme, width: i32, entries: &[Entry<'_>]) -> Placed {
    let edge = theme.points(PADDING);
    let mut top = edge;
    let entries = entries
        .iter()
        .map(|entry| {
            let rows = theme.points(if matches!(entry, Entry::Gap) { GAP } else { ROW });
            let rect = Rect::new(edge, top, width - 2 * edge, rows);
            top += rows;
            rect
        })
        .collect();
    Placed { size: (width, top + edge), entries }
}

/// The least width of a menu of `entries` whose words `letters` writes, so
/// that none of them is cut.
pub fn width(theme: &Theme, letters: &dyn Letters, entries: &[Entry<'_>]) -> i32 {
    let face = face(theme);
    let widths = entries.iter().map(|entry| match entry {
        Entry::Choice(choice) => {
            let end = match (choice.opens, choice.key) {
                (true, _) => theme.points(TRIANGLE.0 + BETWEEN),
                (false, "") => 0,
                (false, key) => letters.width(face, key) + theme.points(BETWEEN),
            };
            letters.width(face, choice.words) + end
        }
        _ => 0,
    });
    let aside = 2 * theme.points(PADDING) + theme.points(WORDS_AT) + theme.points(MARGIN);
    aside + widths.max().unwrap_or(0)
}

/// The shadow the box casts: the theme's own where its boxes cast a soft
/// one, and none in high contrast.
fn shadow(theme: &Theme) -> Option<Soft> {
    let (down, blur, cover) = SHADOW;
    let own = || Soft {
        down: theme.points(down),
        blur: theme.points(blur),
        colour: Colour::BLACK.covering(cover),
    };
    (!theme.consent.contrast).then(|| theme.pane.map_or_else(own, |pane| pane.boxes))
}

/// The rectangle a menu of `size` is drawn in, from its own top left
/// corner: its box, whose edge is its line, and its shadow.
pub(crate) fn bounds(theme: &Theme, size: (i32, i32)) -> Rect {
    let around = Rect::new(0, 0, size.0, size.1);
    shadow(theme).map_or(around, |soft| soft.around(around))
}

/// Draws the box of a menu: its shadow, the line at its edge and its fill.
fn draw_box(theme: &Theme, around: Rect, canvas: &mut Canvas<'_>) {
    let (colors, line, radius) = (&theme.consent, theme.hairline, theme.points(RADIUS));
    if let Some(soft) = shadow(theme) {
        let all = canvas.rect();
        canvas.shadow(around.moved(0, soft.down), radius, soft.blur, soft.colour, all);
    }
    canvas.round(around, all_round(radius), |_| colors.area_border.covering(255));
    let inside = all_round((radius - line).max(0));
    canvas.round(around.grown(-line), inside, |_| colors.pane.covering(255));
}

/// Draws the menu of `entries`, `width` wide, with the entry `chosen` shown
/// as the one the pointer or the keys are on. What the canvas held is gone.
pub(crate) fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    width: i32,
    entries: &[Entry<'_>],
    chosen: Option<usize>,
    canvas: &mut Canvas<'_>,
) {
    let (rule, line) = (theme.consent.area_border, theme.hairline);
    let placed = place(theme, width, entries);
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    canvas.clear();
    draw_box(theme, around, canvas);
    let edge = theme.points(PADDING);
    canvas.fill(Rect::new(edge + theme.points(UPRIGHT_AT), edge, line, around.h - 2 * edge), rule);
    for (index, (entry, rect)) in entries.iter().zip(&placed.entries).enumerate() {
        match entry {
            Entry::Choice(choice) => {
                draw_choice(theme, letters, *rect, choice, chosen == Some(index), canvas);
            }
            Entry::Gap => {
                let from = rect.x + theme.points(WORDS_AT);
                let across = Rect::new(from, rect.y + rect.h / 2, rect.right() - from, line);
                canvas.fill(across, rule);
            }
            // No menu has any other.
            Entry::Line { .. } | Entry::Says(_) | Entry::Two(..) => {}
        }
    }
}

/// Draws the plate of the line at `rect`, which the pointer or the keys are
/// on. The upright line goes on over it.
fn draw_plate(theme: &Theme, rect: Rect, canvas: &mut Canvas<'_>) {
    let (colors, line, radius) = (&theme.consent, theme.hairline, theme.points(LINE_RADIUS));
    canvas.round(rect, all_round(radius), |_| colors.row_hover_border);
    let inside = all_round((radius - line).max(0));
    canvas.round(rect.grown(-line), inside, |_| colors.row_hover[0]);
    let upright =
        Rect::new(rect.x + theme.points(UPRIGHT_AT), rect.y + line, line, rect.h - 2 * line);
    canvas.fill(upright, colors.area_border);
}

/// Draws the line `choice` at `rect`, which the pointer or the keys are on
/// if `chosen`.
fn draw_choice(
    theme: &Theme,
    letters: &dyn Letters,
    rect: Rect,
    choice: &Choice<'_>,
    chosen: bool,
    canvas: &mut Canvas<'_>,
) {
    let (colors, face) = (&theme.consent, face(theme));
    if chosen && !choice.off {
        draw_plate(theme, rect, canvas);
    }
    let color = if choice.off { theme.panel.words_off } else { colors.text };
    let centered = |side: i32| {
        let middle = rect.x + theme.points(COLUMN);
        Rect::new(middle - side / 2, rect.y + (rect.h - side) / 2, side, side)
    };
    match choice.check {
        Check::None => {}
        Check::On => tick(canvas, theme, centered(theme.points(SIDE)), color),
        Check::One => {
            let dot = centered(theme.points(DOT));
            canvas.round(dot, all_round(dot.w / 2), |_| color);
        }
    }
    if let Some(icon) = choice.icon {
        draw_icon(canvas, theme, icon, centered(theme.points(SIDE)), choice.off);
    }
    let row = middle(letters, face, rect.y, rect.h);
    let mut end = rect.right() - theme.points(MARGIN);
    if choice.opens {
        let (wide, high) = (theme.points(TRIANGLE.0), theme.points(TRIANGLE.1));
        let (left, middle) = ((end - wide) as f32, rect.y as f32 + rect.h as f32 / 2.0);
        let half = high as f32 / 2.0;
        let corners = [(left, middle - half), (left + wide as f32, middle), (left, middle + half)];
        canvas.shape(&corners, color);
        end -= wide + theme.points(BETWEEN);
    } else if !choice.key.is_empty() {
        let from = end - letters.width(face, choice.key);
        letters.write(canvas, (from, row), face, choice.key, colors.muted);
        end = from - theme.points(BETWEEN);
    }
    let from = rect.x + theme.points(WORDS_AT);
    words(canvas, letters, (from, row), end - from, face, choice.words, color, None);
}

/// Where the icons are drawn: a box of [`BOX`] laid at a place of the
/// canvas, in colors that go towards the menu's fill for a line that is off.
struct Drawing<'a, 'c> {
    canvas: &'a mut Canvas<'c>,
    at: Rect,
    ground: Option<Colour>,
}

impl Drawing<'_, '_> {
    fn color(&self, color: Colour) -> Colour {
        self.ground.map_or(color, |ground| color.towards(ground, DIMMED))
    }

    /// The part of the box from (`x`, `y`), `w` by `h` of it.
    fn part(&self, (x, y, w, h): (i32, i32, i32, i32)) -> Rect {
        let scaled = |value: i32| (value * self.at.w + BOX / 2) / BOX;
        let (left, top) = (scaled(x), scaled(y));
        Rect::new(self.at.x + left, self.at.y + top, scaled(x + w) - left, scaled(y + h) - top)
    }

    /// A body of `color`: a darker line around it, and a fill that is
    /// lighter at its top.
    fn body(&mut self, part: (i32, i32, i32, i32), radius: i32, color: Colour) {
        let (rect, radius) = (self.part(part), radius * self.at.w / BOX);
        let line = (self.at.w / BOX).max(1);
        let edge = self.color(color.towards(Colour::BLACK, 120));
        let [top, bottom] = [(Colour::WHITE, 110), (Colour::BLACK, 30)]
            .map(|(to, share)| self.color(color.towards(to, share)));
        self.canvas.round(rect, all_round(radius), |_| edge);
        let (inside, within): (Rect, Radii) =
            (rect.grown(-line), all_round((radius - line).max(0)));
        let rows = (inside.h - 1).max(1);
        self.canvas.round(inside, within, |y| {
            top.towards(bottom, ((y - inside.y) * 255 / rows).clamp(0, 255) as u8)
        });
    }

    fn fill(&mut self, part: (i32, i32, i32, i32), color: Colour) {
        self.canvas.fill(self.part(part), self.color(color));
    }

    fn strokes(&mut self, strokes: &[Stroke], width: f32, color: Colour) {
        let scale = self.at.w as f32 / BOX as f32;
        let point =
            |(x, y): (f32, f32)| (self.at.x as f32 + x * scale, self.at.y as f32 + y * scale);
        let lines: Vec<Line> =
            strokes.iter().map(|(from, to)| Line { from: point(*from), to: point(*to) }).collect();
        self.canvas.stroke(&lines, width * scale, self.color(color));
    }
}

/// The bar of a disc, and what makes a plus of it.
const BAR: Stroke = ((5.0, 9.0), (13.0, 9.0));
const UPRIGHT: Stroke = ((9.0, 5.0), (9.0, 13.0));

/// The colors of the icons, which are the same in every theme, as a
/// picture's are.
const BLUE: Colour = Colour::rgb(0x2F_7FD0);
const YELLOW: Colour = Colour::rgb(0xE9_B53A);
const GREEN: Colour = Colour::rgb(0x3F_A54A);
const GRAY: Colour = Colour::rgb(0x8A_97A6);
/// The red of a disc that closes, and of a window's pin
/// ([`crate::draw`]).
pub(crate) const RED: Colour = Colour::rgb(0xD0_3A32);

/// Draws `icon` in the square box `at`, dimmed for a line that is off.
pub fn draw_icon(canvas: &mut Canvas<'_>, theme: &Theme, icon: Icon, at: Rect, off: bool) {
    let ground = off.then(|| theme.consent.pane.covering(255));
    let mut drawing = Drawing { canvas, at, ground };
    match icon {
        Icon::Layouts => {
            for part in [(1, 2, 11, 9), (6, 7, 11, 9)] {
                drawing.body(part, 2, BLUE);
                let (x, y, w, h) = part;
                drawing.fill((x + 1, y + 3, w - 2, h - 4), Colour::WHITE);
            }
        }
        Icon::Desktops => {
            drawing.body((2, 2, 8, 6), 2, YELLOW);
            drawing.body((1, 5, 16, 11), 2, YELLOW);
        }
        Icon::Screen => {
            drawing.fill((8, 12, 2, 3), GRAY);
            drawing.fill((5, 15, 8, 1), GRAY);
            drawing.body((1, 2, 16, 11), 2, BLUE);
        }
        Icon::Picture => {
            drawing.body((4, 5, 10, 8), 1, BLUE);
            for (x, along) in [(1.5, 4.0), (16.5, -4.0)] {
                for (y, down) in [(2.5, 3.5), (15.5, -3.5)] {
                    let corner = [((x, y), (x + along, y)), ((x, y), (x, y + down))];
                    drawing.strokes(&corner, 1.6, GRAY);
                }
            }
        }
        Icon::Window => {
            drawing.body((1, 2, 16, 14), 2, BLUE);
            drawing.fill((2, 6, 14, 9), Colour::WHITE);
        }
        Icon::Clock => {
            drawing.body((1, 1, 16, 16), 8, BLUE);
            drawing.body((3, 3, 12, 12), 6, Colour::WHITE);
            let hands = [((9.0, 9.0), (9.0, 5.0)), ((9.0, 9.0), (11.5, 10.5))];
            drawing.strokes(&hands, 1.4, Colour::BLACK);
        }
        Icon::Close => {
            drawing.body((1, 1, 16, 16), 8, RED);
            drawing.strokes(&[BAR], 2.6, Colour::WHITE);
        }
        Icon::More => {
            drawing.body((1, 1, 16, 16), 8, GREEN);
            drawing.strokes(&[BAR, UPRIGHT], 2.4, Colour::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at;
    use crate::letters::Fixed;
    use crate::panel;
    use crate::theme::{Chosen, Scheme, Size, Source};

    const WIDTH: i32 = 330;

    const CLOSE: Choice<'static> = Choice {
        words: "Close",
        key: "Alt+F4",
        icon: Some(Icon::Close),
        check: Check::None,
        opens: false,
        off: false,
    };

    fn entries() -> [Entry<'static>; 4] {
        let plain = Choice { words: "Restore", ..Choice::default() };
        let opens = Choice { words: "Move", icon: Some(Icon::Desktops), opens: true, ..plain };
        [Entry::Choice(plain), Entry::Choice(opens), Entry::Gap, Entry::Choice(CLOSE)]
    }

    /// The menu of `entries` with `chosen`, in `theme`, and its bounds.
    fn drawn(theme: &Theme, entries: &[Entry<'_>], chosen: Option<usize>) -> (Rect, Vec<u8>) {
        let all = panel::bounds_of(theme, WIDTH, entries);
        let mut pixels = vec![0x55; Canvas::bytes_of(&all)];
        let canvas = &mut Canvas::over(all, &mut pixels);
        panel::draw(theme, &Fixed::new(), WIDTH, entries, chosen, canvas);
        (all, pixels)
    }

    /// The pixels of `rect` that differ between two drawings.
    fn differ(one: &(Rect, Vec<u8>), other: &(Rect, Vec<u8>), rect: Rect) -> usize {
        let all = (rect.y..rect.bottom()).flat_map(|y| (rect.x..rect.right()).map(move |x| (x, y)));
        all.filter(|&(x, y)| at(&one.1, one.0, x, y) != at(&other.1, other.0, x, y)).count()
    }

    #[test]
    fn a_menu_s_lines_are_25_high_and_the_room_between_groups_9() {
        let theme = Theme::basic();
        let placed = place(&theme, WIDTH, &entries());
        let heights: Vec<i32> = placed.entries.iter().map(|rect| rect.h).collect();
        assert_eq!(heights, [25, 25, 9, 25]);
        assert!(entries()[0].can_be_chosen() && !entries()[2].can_be_chosen());
        assert!(!Entry::Choice(Choice { off: true, ..CLOSE }).can_be_chosen());
    }

    #[test]
    fn nothing_shows_through_a_menu_in_any_theme_and_its_shadow_is_soft() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            for glass in [false, true] {
                let chosen = Chosen { scheme, glass, ..Source::built_in().first() };
                let theme = Source::built_in().theme(chosen);
                let (all, pixels) = drawn(&theme, &entries(), None);
                let size = place(&theme, WIDTH, &entries()).size;
                let inside = Rect::new(0, 0, size.0, size.1).grown(-RADIUS);
                for y in inside.y..inside.bottom() {
                    for x in inside.x..inside.right() {
                        assert_eq!(at(&pixels, all, x, y)[3], 255, "({x}, {y})");
                    }
                }
                // Beside the box the shadow fades out, but in high contrast.
                let covers = |out: i32| at(&pixels, all, WIDTH + out, size.1 / 2)[3];
                if scheme == Scheme::HighContrast {
                    assert_eq!(all, Rect::new(0, 0, size.0, size.1));
                } else {
                    assert!(covers(2) > covers(6) && covers(6) > 0, "{scheme:?} {glass}");
                }
            }
        }
    }

    #[test]
    fn a_menu_s_line_lies_at_the_edge_of_its_box_and_only_its_shadow_beyond() {
        let theme = Theme::basic();
        let (all, pixels) = drawn(&theme, &entries(), None);
        let size = place(&theme, WIDTH, &entries()).size;
        assert_eq!(all, shadow(&theme).unwrap().around(Rect::new(0, 0, size.0, size.1)));
        let line = theme.consent.area_border;
        let covers = |x: i32| at(&pixels, all, x, size.1 / 2);
        assert_eq!(covers(0), [line.red, line.green, line.blue, 255]);
        assert!(covers(-1)[3] < 255 && covers(-1)[..3] == [0; 3]);
        // The canvas is large enough for all of the shadow.
        let wider = all.grown(4);
        let mut whole = vec![0; Canvas::bytes_of(&wider)];
        let canvas = &mut Canvas::over(wider, &mut whole);
        panel::draw(&theme, &Fixed::new(), WIDTH, &entries(), None, canvas);
        let beyond = (wider.y..wider.bottom())
            .flat_map(|y| (wider.x..wider.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| !all.contains(x, y));
        assert!(beyond.into_iter().all(|(x, y)| at(&whole, wider, x, y)[3] == 0));
    }

    #[test]
    fn the_lines_between_the_groups_begin_after_the_icons_column() {
        let theme = Theme::basic();
        let (all, pixels) = drawn(&theme, &entries(), None);
        let gap = place(&theme, WIDTH, &entries()).entries[2];
        let row = gap.y + gap.h / 2;
        let upright = gap.x + UPRIGHT_AT;
        let rule = at(&pixels, all, upright, row);
        assert_ne!(at(&pixels, all, upright - 2, row), rule);
        assert_ne!(at(&pixels, all, upright + 2, row), rule);
        assert_eq!(at(&pixels, all, gap.x + WORDS_AT, row), rule);
    }

    #[test]
    fn each_mark_and_icon_shows_in_its_column_and_a_line_that_is_off_is_dimmed() {
        let theme = Theme::basic();
        let bare = Choice { words: "Close", ..Choice::default() };
        let none = drawn(&theme, &[Entry::Choice(bare)], None);
        let rect = place(&theme, WIDTH, &[Entry::Choice(bare)]).entries[0];
        let column = Rect::new(rect.x, rect.y, UPRIGHT_AT, rect.h);
        let beside = Rect::new(column.right(), rect.y, rect.w - column.w, rect.h);
        let icons =
            [Icon::Layouts, Icon::Desktops, Icon::Screen, Icon::Picture, Icon::Close, Icon::More];
        let with_icon = icons.map(|icon| Choice { icon: Some(icon), ..bare });
        let checked = [Check::On, Check::One].map(|check| Choice { check, ..bare });
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for choice in with_icon.into_iter().chain(checked) {
            let with = drawn(&theme, &[Entry::Choice(choice)], None);
            assert!(differ(&none, &with, column) >= 20, "{choice:?}");
            assert_eq!(differ(&none, &with, beside), 0, "{choice:?}");
            assert!(!seen.contains(&with.1), "{choice:?} looks as another does");
            let off = drawn(&theme, &[Entry::Choice(Choice { off: true, ..choice })], None);
            assert!(differ(&with, &off, column) > 0, "{choice:?}");
            seen.push(with.1);
        }
    }

    #[test]
    fn a_triangle_shows_at_the_end_of_a_line_that_opens_another_menu() {
        let theme = Theme::basic();
        let bare = Choice { words: "Move", ..Choice::default() };
        let entries = [Entry::Choice(Choice { opens: true, ..bare })];
        let (without, with) =
            (drawn(&theme, &[Entry::Choice(bare)], None), drawn(&theme, &entries, None));
        let rect = place(&theme, WIDTH, &entries).entries[0];
        let end = rect.right() - MARGIN;
        let triangle = Rect::new(end - TRIANGLE.0, rect.y, TRIANGLE.0, rect.h);
        assert!(differ(&without, &with, triangle) >= 10);
        assert_eq!(differ(&without, &with, rect), differ(&without, &with, triangle));
    }

    #[test]
    fn the_chosen_line_is_a_plate_and_one_that_is_off_never_is() {
        let theme = Theme::basic();
        let off = [Entry::Choice(Choice { off: true, ..CLOSE })];
        assert_eq!(drawn(&theme, &off, Some(0)), drawn(&theme, &off, None));
        let on = [Entry::Choice(CLOSE)];
        let (all, pixels) = drawn(&theme, &on, Some(0));
        let rect = place(&theme, WIDTH, &on).entries[0];
        let color = |color: Colour| [color.red, color.green, color.blue, 255];
        let middle = rect.x + rect.w / 2;
        assert_eq!(at(&pixels, all, middle, rect.y), color(theme.consent.row_hover_border));
        assert_eq!(at(&pixels, all, middle, rect.y + 2), color(theme.consent.row_hover[0]));
    }

    #[test]
    fn a_menu_is_as_wide_as_its_longest_line_and_grows_with_the_text() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let long = Choice { words: "A desktop with a long name", ..Choice::default() };
        let wide = width(&theme, &letters, &[Entry::Choice(long), Entry::Gap]);
        assert!(wide > width(&theme, &letters, &entries()));
        assert_eq!(
            wide - width(
                &theme,
                &letters,
                &[Entry::Choice(Choice { words: "A desktop with a long nam", ..long })]
            ),
            letters.width(face(&theme), "e")
        );
        let sized = theme.sized(Size::Largest);
        assert!(width(&sized, &letters, &entries()) > width(&theme, &letters, &entries()));
        assert_eq!(place(&sized, 700, &entries()).entries[0].h, 42);
    }
}
