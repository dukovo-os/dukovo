// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the card: where its spots lie, how it scrolls, what each
//! scheme draws and how its words are wrapped.

use std::fs;

use super::*;
use crate::canvas::PIXEL;
use crate::draw::tests::at;
use crate::letters::{Fixed, Fonts};
use crate::theme::{self, Chosen, Scheme, Source};

/// A screen with room for every card here.
const TALL: i32 = 2000;

/// And columns for any of them.
const WIDE: i32 = 4000;

const fn words(text: &str) -> Span<'_> {
    Span { text, kind: Kind::Words }
}

const fn name(text: &str) -> Span<'_> {
    Span { text, kind: Kind::Name }
}

const ROWS: &[Row<'static>] = &[
    Row { icon: Some(Icon::Note), name: "Notes", says: "Keeps your notes and lists" },
    Row { icon: Some(Icon::Key), name: "Sticky Notes", says: "Notes that stay on the desktop" },
    Row { icon: None, name: "None of these", says: "" },
];

/// Two windows side by side.
const HALVES: &[(Place, &str)] = &[
    (Place { left: 0, top: 0, right: WHOLE / 2, bottom: WHOLE }, "Groceries"),
    (Place { left: WHOLE / 2, top: 0, right: WHOLE, bottom: WHOLE }, "Letter"),
];

/// A card with a part of every kind.
const EVERY: &[Part<'static>] = &[
    Part::Who {
        icon: Icon::Person,
        words: &[words("Signed in as"), Span { text: " ops", kind: Kind::Code }],
        tag: Some("Remote"),
    },
    Part::Sentence(&[words("Let "), name("Terminal's client"), words(" use an app?")]),
    Part::Action(&[words("Move "), name("Groceries"), words(" to the trash.")]),
    Part::Text(&[words("It can read what Notes offers.")]),
    Part::Quiet(&[words("You can’t undo this.")]),
    Part::Quote { whose: "Notes says:", words: "Keeps your notes and lists." },
    Part::Line { label: "To", value: "ap@example.com" },
    Part::Flag { warns: true, words: &[words("Renamed 2 days ago.")] },
    Part::Address { before: "https://", host: "example.com", after: "/session?token=8f2c41d09e" },
    Part::Pick { rows: ROWS, picked: 0 },
    Part::Laid { places: HALVES, lines: &[] },
    Part::Picture { size: (2, 1), pixels: &[0, 0, 255, 255, 255, 0, 0, 255] },
    Part::Tick { words: "Don't ask again for this action from this client", on: true },
    Part::Details { open: true, lines: &[("Command line", "node agent.js --watch")] },
];

const BUTTONS: &[Button<'static>] =
    &[on("Allow"), on("Always allow"), on("Cancel"), on("Don't allow, and stop asking")];

/// A button that can be pressed.
const fn on(words: &str) -> Button<'_> {
    Button { words, off: false }
}

fn card<'a>(parts: &'a [Part<'a>], buttons: &'a [Button<'a>]) -> Card<'a> {
    Card {
        about: "AI client",
        locked: false,
        icon: Icon::Client,
        parts,
        buttons,
        default: 0,
        foot: Some("2 more waiting"),
        behind: 2,
        state: State::Ready,
    }
}

pub(crate) fn themes() -> [Theme; 3] {
    let source = Source::built_in();
    Scheme::ALL.map(|scheme| source.theme(Chosen { scheme, ..source.first() }))
}

/// The card, placed on a screen that leaves it `most` rows.
fn place(theme: &Theme, letters: &dyn Letters, card: &Card<'_>, most: i32) -> Placed {
    lay(theme, letters, card, (WIDE, most)).placed
}

/// The card's pixels, over the rectangle of its bounds.
fn drawn(theme: &Theme, card: &Card<'_>, most: i32, lit: Lit, scrolled: i32) -> (Placed, Vec<u8>) {
    let letters = Fixed::new();
    let laid = lay(theme, &letters, card, (WIDE, most));
    let rect = laid.placed.bounds(theme);
    let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
    let canvas = &mut Canvas::over(rect, &mut pixels);
    draw(theme, &letters, &laid, card, lit, scrolled, canvas);
    (laid.placed, pixels)
}

/// Whether more than one color is in `area`.
fn has_something(pixels: &[u8], rect: Rect, area: Rect) -> bool {
    let first = at(pixels, rect, area.x, area.y);
    (area.y..area.bottom()).any(|y| (area.x..area.right()).any(|x| at(pixels, rect, x, y) != first))
}

fn apart(spots: &[(Spot, Rect)], size: (i32, i32)) {
    let card = Rect::new(0, 0, size.0, size.1);
    for (index, (spot, rect)) in spots.iter().enumerate() {
        assert!(!rect.is_empty(), "{spot:?} {rect:?}");
        assert_eq!(rect.shared(&card), *rect, "{spot:?} is outside the card");
        for (other, with) in &spots[index + 1..] {
            assert!(rect.shared(with).is_empty(), "{spot:?} lies on {other:?}");
        }
    }
}

#[test]
fn every_spot_lies_inside_the_card_and_apart_from_the_others() {
    for theme in themes() {
        let card = card(EVERY, BUTTONS);
        let placed = place(&theme, &Fixed::new(), &card, TALL);
        let spots: Vec<Spot> = placed.spots.iter().map(|(spot, _)| *spot).collect();
        use Spot::{Button, Details, Row, Tick};
        let all =
            [Row(0), Row(1), Row(2), Tick, Details, Button(0), Button(1), Button(2), Button(3)];
        assert_eq!(spots, all);
        apart(&placed.spots, placed.size);
        let low = place(&theme, &Fixed::new(), &card, 400);
        for scrolled in 0..=low.most_scrolled() {
            apart(&low.spots_at(scrolled), low.size);
        }
    }
}

#[test]
fn the_buttons_take_another_row_and_each_row_ends_at_the_same_side() {
    let placed = place(&Theme::basic(), &Fixed::new(), &card(&[], BUTTONS), TALL);
    let rects: Vec<Rect> = placed.spots.iter().map(|(_, rect)| *rect).collect();
    assert_eq!(rects[0].y, rects[2].y);
    assert!(rects[3].y > rects[2].bottom());
    assert_eq!(rects[2].right(), rects[3].right());
    // 33 em of letters 13.5 high.
    assert_eq!(placed.size.0, 446);
}

#[test]
fn a_card_is_wider_only_where_a_button_does_not_fit() {
    let long = "Allow ".repeat(20);
    let buttons = [on(&long)];
    let placed = place(&Theme::basic(), &Fixed::new(), &card(&[], &buttons), TALL);
    let (_, button) = placed.spots[0];
    assert!(placed.size.0 > 446);
    assert!(button.w >= 120 * 8 && button.right() < placed.size.0);
    apart(&placed.spots, placed.size);
}

#[test]
fn the_largest_text_fits_a_small_screen_with_every_button_on_it() {
    use crate::theme::Size;
    let letters = Fixed::new();
    let long = "a word after another ".repeat(200);
    let spans = [words(&long)];
    let parts = [EVERY, &[Part::Text(&spans)]].concat();
    for theme in themes().map(|theme| theme.sized(Size::Largest)) {
        for screen in [(540, 960), (455, 256), (640, 360)] {
            let room = (screen.0 - 2 * theme.banner.margin, screen.1);
            let placed = lay(&theme, &letters, &card(&parts, BUTTONS), room).placed;
            let all = Rect::new(0, 0, placed.size.0, placed.size.1);
            assert!(all.w <= screen.0 && all.h <= screen.1, "{:?} on {screen:?}", placed.size);
            for scrolled in [0, placed.most_scrolled()] {
                let spots = placed.spots_at(scrolled);
                apart(&spots, placed.size);
                let buttons = spots.iter().filter(|(spot, _)| matches!(spot, Spot::Button(_)));
                assert_eq!(buttons.count(), BUTTONS.len(), "on {screen:?}");
            }
        }
    }
}

#[test]
fn a_button_wider_than_the_card_is_cut_to_it() {
    let long = "Allow ".repeat(20);
    let buttons = [on(&long), on("Cancel")];
    let placed = lay(&Theme::basic(), &Fixed::new(), &card(&[], &buttons), (300, TALL)).placed;
    assert_eq!(placed.size.0, 300);
    apart(&placed.spots, placed.size);
}

/// The fixed letters, counting what they were asked to measure.
#[derive(Debug)]
struct Counted(Fixed, std::cell::Cell<usize>);

impl Letters for Counted {
    fn width(&self, face: Face, text: &str) -> i32 {
        self.1.set(self.1.get() + 1);
        self.0.width(face, text)
    }

    fn rows(&self, face: Face) -> i32 {
        self.0.rows(face)
    }

    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32),
        face: Face,
        text: &str,
        colour: Colour,
    ) {
        self.0.write(canvas, at, face, text, colour);
    }

    fn cut(&self) -> &'static str {
        self.0.cut()
    }
}

#[test]
fn another_number_of_waiting_cards_measures_no_part_again() {
    let theme = Theme::basic();
    let letters = Counted(Fixed::new(), std::cell::Cell::new(0));
    let long = "a word after another ".repeat(200);
    let spans = [words(&long)];
    let parts = [Part::Text(&spans)];
    let mut laid = lay(&theme, &letters, &card(&parts, BUTTONS), (WIDE, 500));
    let whole = letters.1.replace(0);
    let fewer = Card { behind: 0, foot: None, ..card(&parts, BUTTONS) };
    laid.relay(&theme, &letters, &fewer, (WIDE, 500));
    assert!(letters.1.get() < 20 && whole > 800, "{} of {whole}", letters.1.get());
    assert_eq!(laid.placed, lay(&theme, &letters, &fewer, (WIDE, 500)).placed);
}

#[test]
fn the_buttons_show_at_any_height_the_screen_has() {
    let theme = Theme::basic();
    let card = card(EVERY, BUTTONS);
    for most in (0..900).step_by(7) {
        let placed = place(&theme, &Fixed::new(), &card, most);
        let buttons: Vec<Rect> = placed
            .spots
            .iter()
            .filter(|(spot, _)| matches!(spot, Spot::Button(_)))
            .map(|(_, rect)| *rect)
            .collect();
        assert_eq!(buttons.len(), BUTTONS.len(), "at {most}");
        assert!(buttons.iter().all(|rect| rect.y >= placed.view.bottom()));
        assert!(buttons.iter().all(|rect| rect.bottom() < placed.size.1));
        assert!(placed.view.h > 0);
        if most >= 300 {
            assert!(placed.size.1 <= most, "{} on a screen of {most}", placed.size.1);
        }
    }
}

#[test]
fn a_card_with_long_text_scrolls_and_its_whole_height_counts_every_part() {
    let theme = Theme::basic();
    let letters = Fixed::new();
    let long = "a word after another ".repeat(200);
    let spans = [words(&long)];
    let text = Part::Text(&spans);
    let one = [text];
    let two = [text, Part::Tick { words: "Tick", on: false }];
    let first = place(&theme, &letters, &card(&one, BUTTONS), 500);
    let second = place(&theme, &letters, &card(&two, BUTTONS), 500);
    assert!(first.whole > first.view.h);
    assert_eq!(first.size.1, 500);
    assert!(second.whole > first.whole);
    assert_eq!(second.view, first.view);
    // The box below the fold is no spot until it is scrolled to.
    assert!(!second.spots.iter().any(|(spot, _)| *spot == Spot::Tick));
    let scrolled = second.shows(Spot::Tick, 0);
    assert!(scrolled > 0 && scrolled <= second.most_scrolled());
    let spots = second.spots_at(scrolled);
    let (_, tick) = *spots.iter().find(|(spot, _)| *spot == Spot::Tick).unwrap();
    assert!(tick.y >= second.view.y && tick.bottom() <= second.view.bottom());
    assert_eq!(second.shows(Spot::Tick, scrolled), scrolled);
    assert_eq!(second.shows(Spot::Button(0), 3), 3);
    // All of it shows where the screen is tall enough.
    let all = place(&theme, &letters, &card(&two, BUTTONS), 10_000);
    assert_eq!((all.whole, all.most_scrolled()), (second.whole, 0));
    assert_eq!(all.view.h, all.whole);
}

#[test]
fn a_scrolled_card_has_a_bar_and_a_line_at_each_cut() {
    let theme = Theme::basic();
    let long = "a word after another ".repeat(200);
    let spans = [words(&long)];
    let parts = [Part::Text(&spans)];
    let card = card(&parts, BUTTONS);
    let (placed, top) = drawn(&theme, &card, 500, Lit::default(), 0);
    let (_, middle) = drawn(&theme, &card, 500, Lit::default(), placed.most_scrolled() / 2);
    let (rect, view) = (placed.bounds(&theme), placed.view);
    let control = theme.consent.control;
    let control = [control.red, control.green, control.blue, 255];
    let cut = |pixels: &[u8], y| at(pixels, rect, view.x + 20, y) == control;
    assert!(!cut(&top, view.y) && cut(&top, view.bottom() - 1));
    assert!(cut(&middle, view.y) && cut(&middle, view.bottom() - 1));
    let bar = |pixels: &[u8]| {
        (view.y + 1..view.bottom()).find(|y| at(pixels, rect, view.right() - 5, *y) == control)
    };
    assert!(bar(&top).unwrap() < view.y + 2);
    assert!(bar(&middle).unwrap() > view.y + 2);
    // Nothing of the parts is drawn over the buttons.
    for y in view.bottom()..placed.size.1 {
        for x in 0..placed.size.0 {
            assert_eq!(at(&top, rect, x, y), at(&middle, rect, x, y), "at ({x}, {y})");
        }
    }
}

#[test]
fn each_scheme_draws_something_in_each_parts_place() {
    for theme in themes() {
        let card = card(EVERY, BUTTONS);
        let (placed, pixels) = drawn(&theme, &card, TALL, Lit::default(), 0);
        let rect = placed.bounds(&theme);
        let letters = Fixed::new();
        let laid = lay(&theme, &letters, &card, (WIDE, TALL));
        assert_eq!(laid.parts.len(), EVERY.len());
        for (index, part) in laid.parts.iter().enumerate() {
            let area = part.moved(laid.column_at.0, laid.column_at.1);
            assert!(has_something(&pixels, rect, area), "part {index}");
        }
        for area in [laid.strip, laid.band, laid.icon] {
            assert!(has_something(&pixels, rect, area), "{area:?}");
        }
        for (_, spot) in &placed.spots {
            assert!(has_something(&pixels, rect, *spot), "{spot:?}");
        }
    }
}

#[test]
fn each_scheme_has_the_apps_colors_and_high_contrast_alone_has_no_shadow() {
    let [dark, light, contrast] = themes();
    assert_eq!(light.consent.instruction, Colour::rgb(0x17_3e7a));
    assert_eq!(dark.consent.instruction, Colour::rgb(0x9c_d0ff));
    assert!(contrast.consent.contrast && !dark.consent.contrast && !light.consent.contrast);
    let card = card(&[], BUTTONS);
    let under = |theme: &Theme| {
        let (placed, pixels) = drawn(theme, &Card { behind: 0, ..card }, TALL, Lit::default(), 0);
        let rect = placed.bounds(theme);
        // The rows below the card and the line around it.
        (placed.size.1 + 1..rect.bottom())
            .map(|y| at(&pixels, rect, placed.size.0 / 2, y))
            .filter(|pixel| *pixel != [0; 4])
            .count()
    };
    assert!(under(&light) > 0);
    assert_eq!(under(&contrast), 0);
    // The frame is two pixels wide in high contrast.
    let (placed, pixels) = drawn(&contrast, &card, TALL, Lit::default(), 0);
    let rect = placed.bounds(&contrast);
    let white = [255; 4];
    assert_eq!(at(&pixels, rect, 0, 60), white);
    assert_eq!(at(&pixels, rect, 1, 60), white);
    assert_ne!(at(&pixels, rect, 2, 60), white);
}

#[test]
fn the_cards_that_wait_show_below_the_card() {
    let theme = Theme::basic();
    let letters = Fixed::new();
    let size = |behind| place(&theme, &letters, &Card { behind, ..card(&[], BUTTONS) }, TALL).size;
    assert!(size(1).1 > size(0).1 && size(2).1 > size(1).1);
    assert_eq!(size(7), size(2));
    let (placed, pixels) = drawn(&theme, &card(&[], BUTTONS), TALL, Lit::default(), 0);
    let rect = placed.bounds(&theme);
    assert_ne!(at(&pixels, rect, placed.size.0 / 2, placed.size.1 - 1), [0; 4]);
}

#[test]
fn the_keyboards_ring_and_the_pointers_look_change_the_spot_they_are_on() {
    let theme = Theme::basic();
    let card = card(EVERY, BUTTONS);
    let (placed, plain) = drawn(&theme, &card, TALL, Lit::default(), 0);
    let rect = placed.bounds(&theme);
    for (spot, area) in &placed.spots {
        let keyed = Lit { hot: None, keyed: Some(*spot) };
        let (_, lit) = drawn(&theme, &card, TALL, keyed, 0);
        let around = area.grown(3);
        let changed: Vec<(i32, i32)> = (0..placed.size.1)
            .flat_map(|y| (0..placed.size.0).map(move |x| (x, y)))
            .filter(|&(x, y)| at(&plain, rect, x, y) != at(&lit, rect, x, y))
            .collect();
        assert!(!changed.is_empty(), "{spot:?} has no ring");
        assert!(changed.iter().all(|&(x, y)| around.contains(x, y)), "{spot:?}");
        // The picked row has its look whether the pointer is on it
        // or not.
        if *spot != Spot::Row(0) {
            let hot = Lit { hot: Some(*spot), keyed: None };
            assert_ne!(drawn(&theme, &card, TALL, hot, 0).1, plain, "{spot:?} is not lit");
        }
    }
}

#[test]
fn held_buttons_are_dimmed_and_dashed_in_high_contrast() {
    let [dark, _, contrast] = themes();
    let ready = card(&[], BUTTONS);
    let held = Card { state: State::Held, ..ready };
    for theme in [dark, contrast] {
        let (placed, one) = drawn(&theme, &ready, TALL, Lit::default(), 0);
        let (_, other) = drawn(&theme, &held, TALL, Lit::default(), 0);
        let (rect, (_, button)) = (placed.bounds(&theme), placed.spots[1]);
        let differ = (button.x..button.right())
            .filter(|&x| at(&one, rect, x, button.y) != at(&other, rect, x, button.y))
            .count();
        assert!(differ > 0);
        if theme.consent.contrast {
            // Dashes and the room between them.
            let lit = (button.x..button.right())
                .filter(|&x| at(&other, rect, x, button.y) != [0, 0, 0, 255])
                .count() as i32;
            assert!(lit > button.w / 4 && lit < button.w * 3 / 4, "{lit} of {}", button.w);
        }
    }
}

#[test]
fn the_buttons_stay_where_they_are_as_other_cards_come_and_go() {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    for most in [250, 500, TALL] {
        let card = card(EVERY, BUTTONS);
        let spots = |behind, foot| {
            let placed = place(&theme, &letters, &Card { behind, foot, ..card }, most);
            assert!(placed.size.1 <= most.max(400), "{} of {most}", placed.size.1);
            (placed.spots, placed.view)
        };
        let alone = spots(0, None);
        assert_eq!(alone, spots(1, Some("1 more waiting")));
        assert_eq!(alone, spots(9, Some("9 more waiting")));
    }
}

#[test]
fn tiles_stand_in_rows_and_a_yes_waits_for_what_is_above_them_alone() {
    let tile = Tile { name: "Holiday pictures", says: "org.dukovo.atlas", off: false };
    let tiles = [tile; 20];
    let parts =
        [Part::Text(&[words("It sees what you pick.")]), Part::Tiles { tiles: &tiles, picked: 20 }];
    let theme = Theme::basic();
    let laid = lay(&theme, &Fixed::new(), &card(&parts, &BUTTONS[..2]), (WIDE, 600));
    let placed = &laid.placed;
    let place = |at: usize| placed.inside[at].1;
    assert_eq!(placed.inside.len(), 20);
    assert_eq!((place(0).y, place(0).w), (place(2).y, place(2).w));
    assert!(place(3).y > place(0).bottom() && place(3).x == place(0).x);
    // The words are read long before the last of the tiles.
    assert!(
        placed.most_scrolled() > 0 && placed.read < placed.view.h && placed.read < placed.whole
    );
    // Each picture lies in its tile, and what shows of it ends at the fade.
    for scrolled in [0, 100, placed.most_scrolled()] {
        let above = if scrolled > 0 { placed.fade } else { 0 };
        for (at, (picture, shows)) in placed.pictures_at(scrolled).enumerate() {
            let tile = place(at).moved(0, -scrolled);
            assert_eq!(tile.shared(&picture), picture);
            assert!(shows.is_empty() || shows.y >= placed.view.y + above);
            assert!(shows.is_empty() || shows.bottom() <= placed.view.bottom());
        }
    }
    // A screen with few columns has fewer side by side.
    let narrow = lay(&theme, &Fixed::new(), &card(&parts, &BUTTONS[..2]), (300, 600)).placed;
    assert!(narrow.inside[1].1.y > narrow.inside[0].1.y);
}

#[test]
fn a_button_that_is_off_by_itself_looks_held_and_leaves_the_others() {
    let theme = Theme::basic();
    let some = [Button { words: "Allow", off: true }, on("Cancel")];
    let every = [on("Allow"), on("Cancel")];
    let (one, other) = (card(&[], &every), card(&[], &some));
    let (placed, all) = drawn(&theme, &one, TALL, Lit::default(), 0);
    let (_, off) = drawn(&theme, &other, TALL, Lit::default(), 0);
    let (_, held) = drawn(&theme, &Card { state: State::Held, ..one }, TALL, Lit::default(), 0);
    let bounds = placed.bounds(&theme);
    let same = |a: &[u8], b: &[u8], spot: usize| {
        let (_, rect) = placed.spots[spot];
        let row = rect.y + rect.h / 2;
        (rect.x..rect.right()).all(|x| at(a, bounds, x, row) == at(b, bounds, x, row))
    };
    assert!(same(&off, &held, 0) && !same(&off, &all, 0));
    assert!(same(&off, &all, 1) && !same(&off, &held, 1));
}

#[test]
fn a_withdrawn_card_is_faded_with_a_pill_in_its_middle() {
    let theme = Theme::basic();
    let ready = card(EVERY, BUTTONS);
    let gone = Card { state: State::Withdrawn, ..ready };
    let (placed, one) = drawn(&theme, &ready, TALL, Lit::default(), 0);
    let (_, other) = drawn(&theme, &gone, TALL, Lit::default(), 0);
    let rect = placed.bounds(&theme);
    let bright = |pixels: &[u8], area: Rect| {
        (area.y..area.bottom())
            .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
            .map(|(x, y)| at(pixels, rect, x, y)[..3].iter().map(|&part| u64::from(part)).sum())
            .max()
            .unwrap_or(0_u64)
    };
    let (_, button) = placed.spots[placed.spots.len() - 1];
    assert!(bright(&other, button) < bright(&one, button));
    let middle = Rect::new(placed.size.0 / 2 - 40, (placed.size.1 - 20) / 2 - 8, 80, 16);
    assert!(bright(&other, middle) > 600);
}

#[test]
fn a_tag_for_a_locked_session_shows_at_the_strips_end() {
    let theme = Theme::basic();
    let plain = card(&[], BUTTONS);
    let locked = Card { locked: true, ..plain };
    let (placed, one) = drawn(&theme, &plain, TALL, Lit::default(), 0);
    let (_, other) = drawn(&theme, &locked, TALL, Lit::default(), 0);
    let rect = placed.bounds(&theme);
    let end = Rect::new(placed.size.0 - 90, 4, 70, 20);
    assert!(!has_something(&one, rect, end));
    assert!(has_something(&other, rect, end));
}

/// What is written for `parts`, run by run.
fn written(parts: &[Part<'_>]) -> Vec<(Rect, String)> {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let set = Set { theme: &theme, letters: &letters };
    let column = Column::of(set, 320, parts);
    let runs = column.items.iter().filter_map(|item| match item {
        Item::Text { at, text, face, .. } => {
            let rect = Rect::new(at.0, at.1, letters.width(*face, text), letters.rows(*face));
            Some((rect, text.clone()))
        }
        _ => None,
    });
    runs.collect()
}

#[test]
fn words_wrap_and_what_no_space_parts_stays_together() {
    // 320 wide is 40 letters.
    let spans = [words("Let the client that asks for it use "), name("Notes"), words("?")];
    let runs = written(&[Part::Sentence(&spans)]);
    let said: Vec<&str> = runs.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(said, ["Let the client that asks for it use", "Notes", "?"]);
    // The name and its question mark do not fit the first line, and
    // go to the next together.
    assert!(runs[1].0.y > runs[0].0.y);
    assert_eq!((runs[2].0.y, runs[2].0.x), (runs[1].0.y, runs[1].0.right()));
}

#[test]
fn a_word_longer_than_a_line_and_an_address_are_broken_and_never_cut() {
    let long = "x".repeat(100);
    let spans = [words("see "), Span { text: &long, kind: Kind::Code }];
    let runs = written(&[Part::Text(&spans)]);
    let said: Vec<&str> = runs.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(said, ["see", &long[..40], &long[..40], &long[..20]]);
    assert!(runs.iter().all(|(rect, _)| rect.right() <= 320));

    let after = format!("/path?token={long}");
    let runs = written(&[Part::Address { before: "https://", host: "example.com", after: &after }]);
    let joined: String = runs.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(joined, format!("https://example.com{after}"));
    // Each line is full: the address does not wrap at its host.
    assert_eq!(runs[0].0.y, runs[2].0.y);
    assert!(runs.iter().all(|(rect, _)| rect.right() <= 320));
}

#[test]
fn the_host_of_an_address_is_underlined() {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let set = Set { theme: &theme, letters: &letters };
    let parts = [Part::Address { before: "https://", host: "example.com", after: "/" }];
    let column = Column::of(set, 320, &parts);
    let lines: Vec<i32> = column
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Bar { rect, .. } => Some(rect.w),
            _ => None,
        })
        .collect();
    assert_eq!(lines, [11 * 8]);
}

/// The desktop's family as far as the toolkit's test fonts have it:
/// Latin letters and Arabic ones.
fn shaping_fonts() -> Fonts {
    let folder = std::env::temp_dir().join(format!("consent-fonts-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let latin = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
    let arabic = include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");
    fs::write(folder.join("latin.ttf"), latin).unwrap();
    fs::write(folder.join("arabic.ttf"), arabic).unwrap();
    let named = theme::Fonts { family: "Noto Sans".into(), fallback: Vec::new() };
    let fonts = Fonts::load(std::slice::from_ref(&folder), &named);
    fs::remove_dir_all(&folder).unwrap();
    fonts.unwrap()
}

#[test]
fn windows_that_are_laid_out_lie_apart_on_their_screen_with_the_lines_beside_or_below() {
    let theme = Theme::basic();
    let letters = Fixed::new();
    let set = Set { theme: &theme, letters: &letters };
    let lines = [vec![words("Left: "), name("Groceries")], vec![words("Right: "), name("Letter")]];
    let part = Part::Laid { places: HALVES, lines: &lines };
    for (width, beside) in [(set.em(3000), true), (set.em(2000), false), (set.em(900), false)] {
        let column = Column::of(set, width, &[part]);
        let boxes: Vec<Rect> = column
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Box { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        let [screen, left, right] = boxes[..] else { panic!("{boxes:?}") };
        assert!(screen.right() <= width && left.right() < right.x, "{boxes:?}");
        assert_eq!([left, right].map(|window| window.shared(&screen)), [left, right]);
        let line = column.items.iter().find_map(|item| match item {
            Item::Text { at, text, .. } if text.starts_with("Left") => Some(*at),
            _ => None,
        });
        let (x, y) = line.unwrap();
        assert_eq!((x > screen.right(), y >= screen.bottom()), (beside, !beside), "{width}");
        assert!(column.height() >= screen.bottom());
    }
}

#[test]
fn a_name_written_right_to_left_stays_in_its_own_place() {
    let (theme, letters) = (Theme::basic(), shaping_fonts());
    let set = Set { theme: &theme, letters: &letters };
    let arabic = "\u{645}\u{631}\u{62d}\u{628}\u{627}";
    let spans = [words("Let "), name(arabic), words(" 2 (more)?")];
    let parts = [Part::Sentence(&spans)];
    let column = Column::of(set, 320, &parts);
    let runs: Vec<(&Item, (i32, i32), i32)> = column
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { at, text, face, .. } => Some((item, *at, letters.width(*face, text))),
            _ => None,
        })
        .collect();
    // The words before and after are written apart from the name, and
    // stand before and after it.
    assert_eq!(runs.len(), 3);
    assert!(runs[0].1.0 + runs[0].2 < runs[1].1.0 && runs[1].1.0 + runs[1].2 < runs[2].1.0);
    let rect = Rect::new(0, 0, 320, column.height());
    let mut pixels = vec![0; Canvas::bytes_of(&rect)];
    draw_item(set, runs[1].0, Lit::default(), (0, 0), &mut Canvas::over(rect, &mut pixels));
    let lit: Vec<i32> = (0..rect.w)
        .filter(|&x| (0..rect.h).any(|y| at(&pixels, rect, x, y) != [0; PIXEL]))
        .collect();
    let (from, to) = (runs[1].1.0, runs[1].1.0 + runs[1].2);
    assert!(!lit.is_empty());
    assert!(lit.iter().all(|&x| x >= from - 1 && x <= to), "{lit:?} of {from}..{to}");
}

#[test]
fn an_apps_own_icon_is_made_the_size_of_its_box_and_a_wrong_one_is_left_out() {
    let theme = Theme::basic();
    let red = [255, 0, 0, 255].repeat(4);
    let rect = Rect::new(0, 0, 8, 8);
    let shown = |size, pixels: &[u8]| {
        let mut drawn = vec![0; Canvas::bytes_of(&rect)];
        let canvas = &mut Canvas::over(rect, &mut drawn);
        icons::draw(canvas, &theme, Icon::App { size, pixels }, rect);
        drawn
    };
    assert!(shown(2, &red).as_chunks::<PIXEL>().0.iter().all(|pixel| *pixel == [0, 0, 255, 255]));
    assert!(shown(3, &red).iter().all(|&byte| byte == 0));
    // A larger picture loses none of its pixels, and what does not cover
    // leaves no color.
    let stripes = [[255, 0, 0, 255], [0, 255, 0, 0]].concat().repeat(8 * 16);
    let halves = shown(16, &stripes);
    assert!(
        halves.as_chunks::<PIXEL>().0.iter().all(|&[blue, green, red, _]| {
            (blue, green) == (0, 0) && (126..=128).contains(&red)
        })
    );
}

#[test]
fn a_picture_shows_whole_and_no_larger_than_it_is_and_one_that_is_cut_short_not_at_all() {
    let theme = Theme::basic();
    let letters = Fixed::new();
    let set = Set { theme: &theme, letters: &letters };
    let line = set.frame(1);
    let shown = |size: (i32, i32), pixels: &[u8]| {
        let column = Column::of(set, 100 + 2 * line, &[Part::Picture { size, pixels }]);
        column.items.into_iter().find_map(|item| match item {
            Item::Shown { rect, pixels } => Some(((rect.w, rect.h), pixels)),
            _ => None,
        })
    };
    // Its left half is black and its right half white.
    let halves = |(wide, high): (i32, i32)| {
        let row = |x: i32| if x < wide / 2 { [0, 0, 0, 255] } else { [255; PIXEL] };
        (0..high).flat_map(|_| (0..wide).flat_map(row)).collect::<Vec<u8>>()
    };
    let as_is = shown((40, 20), &halves((40, 20))).unwrap();
    assert_eq!(as_is, ((40, 20), halves((40, 20))));
    assert_eq!(shown((400, 200), &halves((400, 200))).unwrap(), ((100, 50), halves((100, 50))));
    assert_eq!(shown((100, 400), &halves((100, 400))).unwrap().0, (18, 75), "it is not cut");
    let thin = shown((300, 3), &[[0, 0, 0, 255], [255; 4], [0, 0, 0, 255]].concat().repeat(300));
    assert_eq!(&thin.unwrap().1[..PIXEL], [85, 85, 85, 255], "a thin line stays to be seen");
    assert!(shown((40, 20), &halves((40, 19))).is_none());
    assert!(shown((0, 0), &[]).is_none());
}
