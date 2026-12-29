// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The six widgets in a window tree: their sizes, looks, states, events
//! and screen reader nodes. Their golden images are in `golden`.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::WindowColor;
use dukui_render::color::Color;
use dukui_render::golden;
use dukui_render::layer::Property;
use dukui_render::tiles::CallingThread;
use dukui_text::{Fonts, Options, Shaper, TextAlign, TextStyle};
use dukui_tokens::Resolved;

use super::look::{apart, data_color, readable};
use super::{Mark, button, image, progress, swatch, text, toggle};
use crate::access::{Action, Role, State};
use crate::command::AnyCommand;
use crate::element::{Element, IntoElement};
use crate::i18n::Catalog;
use crate::image::{Alpha, Image, ImageSource};
use crate::layout::{Length, Point, Rect, Size};
use crate::style::{Corner, NamedColor, Outline, Scheme, Token};
use crate::widget::{Event, PointerPhase, pointer};
use crate::window_tree::access::AccessNode;
use crate::window_tree::env::{Direction, Env, Shared};
use crate::window_tree::{Dispatched, WindowTree, paint};
use crate::{Attributes, CommandState, Commands, SetsValue, Text, col, row};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    Save,
    Locked(bool),
    Pin(bool),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Save => "editor.save",
            Cmd::Locked(_) => "editor.locked",
            Cmd::Pin(_) => "note.pin",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Save => Attributes::new().icon("document-save"),
            Cmd::Locked(_) | Cmd::Pin(_) => Attributes::new(),
        }
    }
}

impl SetsValue<bool> for Cmd {
    fn with_value(self, value: bool) -> Cmd {
        match self {
            Cmd::Pin(_) => Cmd::Pin(value),
            Cmd::Locked(_) => Cmd::Locked(value),
            other => panic!("{other:?} has no value field"),
        }
    }
}

pub(crate) type E = Element<Cmd>;

/// An environment in which `editor.locked` cannot run.
pub(crate) fn env() -> Env {
    locked(Env::for_tests())
}

/// `env`, in which `editor.locked` cannot run.
pub(crate) fn locked(mut env: Env) -> Env {
    env.set_command_states(Rc::new(|command: &dyn AnyCommand| {
        if command.id() == "editor.locked" {
            CommandState::unavailable(Text::verbatim("The note is locked"))
        } else {
            CommandState::available()
        }
    }));
    env
}

pub(crate) fn shown_in(env: Env, element: &E, width: f64, height: f64) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&element.node);
    window.layout(Size::new(width, height));
    window
}

pub(crate) fn shown(element: &E) -> WindowTree {
    shown_in(env(), element, 300.0, 200.0)
}

/// The first node of the window's accessibility tree and below it, in
/// reading order.
/// Sends `action` to the window's first widget, as a reader's action on
/// its node is sent.
pub(crate) fn act(window: &mut WindowTree, action: Action) -> Dispatched {
    window.deliver(&[vec![0], Vec::new()], &Event::Action(action))
}

pub(crate) fn nodes(window: &mut WindowTree) -> Vec<AccessNode> {
    fn flat(node: AccessNode, out: &mut Vec<AccessNode>) {
        let children = node.children.clone();
        out.push(node);
        children.into_iter().for_each(|child| flat(child, out));
    }
    let mut out = Vec::new();
    window.access_nodes().into_iter().for_each(|node| flat(node, &mut out));
    out
}

pub(crate) fn place(window: &WindowTree, path: &[usize]) -> Rect {
    window.node(path).unwrap().place
}

pub(crate) fn pixels(window: &mut WindowTree, width: u16, height: u16) -> Vec<u8> {
    let scene = window.paint();
    golden::draw(
        &scene,
        f64::from(width),
        f64::from(height),
        &golden::scalar_renderer(),
        &CallingThread,
    )
    .data
}

pub(crate) fn pixel(data: &[u8], width: u16, x: u16, y: u16) -> [u8; 4] {
    let at = (usize::from(y) * usize::from(width) + usize::from(x)) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

pub(crate) fn token(tokens: &Resolved, name: &str) -> [u8; 4] {
    let color = tokens.color_named(name).unwrap();
    [color.red, color.green, color.blue, color.alpha]
}

/// `color` as the pixels of a drawing hold it.
pub(crate) fn rgba(color: Color) -> [u8; 4] {
    let [red, green, blue] = color.srgb_channels().map(|channel| (channel * 255.0).round() as u8);
    [red, green, blue, (color.alpha() * 255.0).round() as u8]
}

pub(crate) fn near(one: [u8; 4], other: [u8; 4]) -> bool {
    one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 3)
}

pub(crate) fn inside(window: &WindowTree, path: &[usize]) -> Point {
    place(window, path).center()
}

/// Presses and lets go of the widget at `path`, and returns what it sent.
pub(crate) fn click(window: &mut WindowTree, path: &[usize]) -> Vec<Cmd> {
    let at = inside(window, path);
    window.event(&pointer(PointerPhase::Move, at));
    window.event(&pointer(PointerPhase::Down, at));
    let up = window.event(&pointer(PointerPhase::Up, at));
    up.sent
        .iter()
        .map(|(_, act)| act.command.as_any().downcast_ref::<Cmd>().cloned().unwrap())
        .collect()
}

fn shaper() -> Shaper {
    Shaper::new(Fonts::for_tests())
}

// Text.

#[test]
fn a_text_is_as_large_as_its_laid_out_words() {
    let window = shown(&col![text(Text::verbatim("Save all files"))]);
    let laid =
        shaper().layout("Save all files", &TextStyle::body(), &Options::default(), None, 1.0);
    let size = place(&window, &[0]).size;
    assert!(
        size.width >= laid.size().width && size.width - laid.size().width < 1.0,
        "to a device pixel"
    );
    assert_eq!(size.height, laid.size().height);
    assert_eq!(size.height, 19.0, "13 on 19");
}

#[test]
fn a_text_wraps_to_its_width_and_ends_with_an_ellipsis_when_asked() {
    let words = Text::verbatim("The quick brown fox jumps over the lazy dog");
    let wrapped = shown_in(env(), &col![text(words.clone())], 80.0, 200.0);
    assert!(place(&wrapped, &[0]).height() >= 38.0, "two lines at least");
    assert_eq!(
        place(&wrapped, &[0]).width(),
        80.0,
        "wrapped text takes the width its lines align in"
    );
    let cut = shown_in(env(), &col![text(words.clone()).single_line()], 80.0, 200.0);
    assert_eq!(place(&cut, &[0]).height(), 19.0);
    assert!(place(&cut, &[0]).width() <= 80.0);
    let two = shown_in(env(), &col![text(words).max_lines(2)], 80.0, 200.0);
    assert!(place(&two, &[0]).height() <= 38.0);
}

#[test]
fn lines_that_no_width_broke_take_the_width_of_the_widest() {
    let words = "budget.ods\nSpreadsheet, 48 KB\nToday";
    let widest = shaper().layout(words, &TextStyle::body(), &Options::default(), None, 1.0);
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut env = env();
        env.direction = direction;
        let window = shown_in(env, &col![text(Text::verbatim(words))], 400.0, 200.0);
        let size = place(&window, &[0]).size;
        let more = size.width - widest.size().width;
        assert!(more.abs() < 1.0, "{direction:?}: {more} wider, and not to a device pixel");
        assert_eq!(size.height, 57.0, "three lines");
    }
}

#[test]
fn the_roles_set_the_size_of_the_type() {
    let height = |element: E| place(&shown(&element), &[0]).height();
    assert_eq!(height(col![text(Text::verbatim("Title")).heading()]), 22.0);
    assert_eq!(height(col![text(Text::verbatim("Group")).group_header()]), 20.0);
    assert_eq!(height(col![text(Text::verbatim("Group")).category()]), 20.0);
    assert_eq!(height(col![text(Text::verbatim("Note")).caption()]), 16.0);
    assert_eq!(height(col![text(Text::verbatim("let x")).mono()]), 18.0);
    assert_eq!(height(col![text(Text::verbatim("10:42")).display()]), 40.0);
    assert_eq!(
        height(col![text(Text::verbatim("Mine")).style(TextStyle::body().size(20.0))]),
        f64::from(TextStyle::body().size(20.0).line_height()).round()
    );
}

#[test]
fn text_is_drawn_in_the_color_of_its_role() {
    let tokens = Resolved::built_in();
    let has_ink = |element: E, name: &str| {
        let mut window = shown_in(env(), &element, 90.0, 40.0);
        let data = pixels(&mut window, 90, 40);
        let wanted = token(tokens, name);
        data.chunks(4).any(|found| near([found[0], found[1], found[2], found[3]], wanted))
    };
    let words = || Text::verbatim("HHHH");
    assert!(has_ink(col![text(words()).style(TextStyle::body().size(30.0))], "text"));
    assert!(has_ink(col![text(words()).heading().style(TextStyle::heading().size(30.0))], "text"));
    assert!(has_ink(col![text(words()).caption()], "muted"));
    assert!(has_ink(col![text(words()).category()], "category"));
    assert!(has_ink(col![text(words()).heading()], "instruction"));
    let bold = TextStyle::body().size(30.0);
    assert!(has_ink(col![text(words()).style(bold).color(Token::Bad)], "bad"));
}

#[test]
fn a_text_reads_as_a_label_and_a_heading_as_a_heading_with_its_level() {
    let mut window = shown(&col![
        text(Text::verbatim("Note")),
        text(Text::verbatim("Title")).heading(),
        text(Text::verbatim("Part")).heading_level(3),
    ]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Label));
    assert_eq!(found[0].node.name(), Some(&Text::verbatim("Note")));
    assert_eq!(
        (found[1].node.role(), found[1].node.heading_level()),
        (Some(Role::Heading), Some(1))
    );
    assert_eq!(found[2].node.heading_level(), Some(3));
    let runs = found[0].node.text_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].text, "Note");
    assert_eq!(runs[0].character_ends.len(), 4, "a character each");
}

#[test]
fn a_changed_text_lays_out_again_and_an_equal_one_does_not() {
    let mut window = shown(&col![text(Text::verbatim("one"))]);
    let before = place(&window, &[0]);
    window.paint();
    let same: E = col![text(Text::verbatim("one"))];
    window.show(&same.node);
    assert!(!window.needs_layout());
    let longer: E = col![text(Text::verbatim("one two three"))];
    window.show(&longer.node);
    assert!(window.needs_layout());
    window.layout(Size::new(300.0, 200.0));
    assert!(place(&window, &[0]).width() > before.width());
}

#[test]
fn a_right_to_left_line_sits_at_its_own_start_edge() {
    let mut right_to_left = env();
    right_to_left.direction = Direction::RightToLeft;
    let words = Text::verbatim("Save");
    let window = shown_in(right_to_left, &col![text(words)], 200.0, 40.0);
    let node = window.node(&[0]).unwrap();
    let laid = super::text::laid(&**node.state.as_ref().unwrap()).unwrap();
    let ends = laid.runs().iter().map(|(_, at)| at.x).fold(f64::MAX, f64::min);
    assert!(ends >= 0.0 && ends < node.place.width(), "the run is inside the box: {ends}");
}

#[test]
fn a_change_of_language_formats_texts_and_labels_again() {
    let mut shared = Shared::for_tests();
    let mut catalog = Catalog::new();
    catalog.add(
        "fr",
        "plans = Les projets de la semaine\n\
         editor-save = Enregistrer la note\n\
         note-pin = \u{00C9}pingler la note du jour\n",
    );
    shared.catalog = Arc::new(catalog);
    let tokens = Rc::new(Resolved::built_in().clone());
    let view = col![text(Text::message("plans")), button(Cmd::Save), toggle(false, Cmd::Pin)];
    let english = Env::new(Scheme::Dark, Rc::clone(&tokens), &shared);
    let mut window = shown_in(english, &view, 400.0, 200.0);
    let before = [place(&window, &[1]).width(), place(&window, &[2]).width()];
    assert_eq!(nodes(&mut window)[0].node.text_runs()[0].text, "plans");

    shared.set_languages(&["fr".to_owned()]);
    window.set_env(Env::new(Scheme::Dark, tokens, &shared));
    window.layout(Size::new(400.0, 200.0));
    assert_eq!(nodes(&mut window)[0].node.text_runs()[0].text, "Les projets de la semaine");
    assert!(place(&window, &[1]).width() > before[0], "the button's label is French");
    assert!(place(&window, &[2]).width() > before[1], "the toggle's label is French");
}

#[test]
fn a_wrapped_text_reads_as_a_run_for_each_line() {
    let words = "The quick brown fox jumps over the lazy dog";
    let mut window = shown_in(env(), &col![text(Text::verbatim(words))], 80.0, 200.0);
    let found = nodes(&mut window);
    let runs = found[0].node.text_runs();
    assert!(runs.len() > 1, "{runs:?}");
    assert_eq!(runs.iter().map(|run| run.text.as_str()).collect::<String>(), words);
    assert!(runs.windows(2).all(|pair| pair[0].rect.top() < pair[1].rect.top()), "{runs:?}");
}

#[test]
fn a_right_to_left_line_in_a_wider_box_is_drawn_at_its_start_edge() {
    let mut right_to_left = env();
    right_to_left.direction = Direction::RightToLeft;
    let view = col![text(Text::verbatim("Save")).width(Length::Fill)];
    let mut window = shown_in(right_to_left, &view, 200.0, 40.0);
    let place = place(&window, &[0]);
    assert_eq!(place.width(), 200.0);
    let run = nodes(&mut window)[0].node.text_runs()[0].rect;
    assert!(
        (run.right() - place.right()).abs() < 1.0 && run.width() < 60.0,
        "{run:?} in {place:?}"
    );
}

#[test]
fn a_centered_line_in_a_wider_box_is_drawn_in_its_middle() {
    let view = col![text(Text::verbatim("Save")).text_align(TextAlign::Center).width(Length::Fill)];
    let mut window = shown_in(env(), &view, 200.0, 40.0);
    let place = place(&window, &[0]);
    let run = nodes(&mut window)[0].node.text_runs()[0].rect;
    assert!((run.center().x - place.center().x).abs() < 1.0, "{run:?} in {place:?}");
    let data = pixels(&mut window, 200, 40);
    let ground = token(Resolved::built_in(), "background");
    let inked = |x: u16| (0..20).any(|y| pixel(&data, 200, x, y) != ground);
    assert!(!inked(5) && inked(100), "the words are drawn in the middle, not at the start");
}

#[test]
fn text_that_names_no_language_is_set_in_the_person_s_first() {
    let mut shared = Shared::for_tests();
    shared.set_languages(&["ja".to_owned(), "en".to_owned()]);
    let japanese = Env::new(Scheme::Dark, Rc::new(Resolved::built_in().clone()), &shared);
    let plain = Options::default();
    let named = Options { language: Some("zh-TW".to_owned()), ..Options::default() };
    let set = |env: &Env, options: &Options| {
        super::look::text_options(env, Direction::LeftToRight, options).language
    };
    assert_eq!(set(&japanese, &plain).as_deref(), Some("ja"));
    assert_eq!(set(&japanese, &named).as_deref(), Some("zh-TW"), "the text's own wins");
    assert_eq!(set(&env(), &plain), None, "English alone names no language");
}

#[test]
#[should_panic(expected = "cuts a character")]
fn a_mark_that_cuts_a_character_is_refused_in_a_debug_build() {
    let _ = shown(&col![text(Text::verbatim("né")).marked(std::iter::once(2..3), Mark::Highlight)]);
}

#[test]
fn a_highlight_is_drawn_behind_the_marked_letters() {
    let tokens = Resolved::built_in();
    let plain = col![text(Text::verbatim("HH HH")).style(TextStyle::body().size(30.0))];
    let marked = col![
        text(Text::verbatim("HH HH"))
            .style(TextStyle::body().size(30.0))
            .marked(std::iter::once(0..2), Mark::Highlight)
    ];
    let (mut one, mut other) =
        (shown_in(env(), &plain, 120.0, 50.0), shown_in(env(), &marked, 120.0, 50.0));
    let (one, other) = (pixels(&mut one, 120, 50), pixels(&mut other, 120, 50));
    assert_eq!(pixel(&one, 120, 1, 1), token(tokens, "background"));
    assert!(near(pixel(&other, 120, 1, 1), token(tokens, "warn-soft")));
}

#[test]
fn a_line_is_drawn_under_the_underlined_letters_alone() {
    let words = || text(Text::verbatim("HH HH"));
    let (plain, marked) =
        (col![words()], col![words().marked(std::iter::once(0..2), Mark::Underline)]);
    let mut windows = [plain, marked].map(|view| shown_in(env(), &view, 120.0, 60.0));
    let [plain, marked] = windows.each_mut().map(|window| pixels(window, 120, 60));
    let changed: Vec<(u16, u16)> = (0..60)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&plain, 120, x, y) != pixel(&marked, 120, x, y))
        .collect();
    let (from, to) = (changed[0], changed[changed.len() - 1]);
    assert_eq!((from.0, from.1), (0, to.1), "one line from the first letter");
    assert!((15..25).contains(&to.0), "to the end of the second, not {}", to.0);
}

#[test]
fn a_highlight_shows_in_high_contrast_where_its_ground_is_the_windows() {
    let drawn = |mark| {
        let words = text(Text::verbatim("HH HH"));
        let high = super::golden::env(Scheme::HighContrast, 1.0, Direction::LeftToRight, 1.0);
        let view = col![words.marked(mark, Mark::Highlight)];
        pixels(&mut shown_in(high, &view, 120.0, 60.0), 120, 60)
    };
    assert_ne!(drawn(Some(0..2)), drawn(None));
}

#[test]
fn what_a_message_is_filled_in_with_has_a_color_of_its_own() {
    let words = || {
        let to = Text::message_in("test-to", "test-to = HH { $to }\n").arg("to", "HH");
        text(to).style(TextStyle::body().size(30.0))
    };
    let view = col![words().filled_in(Token::Bad)];
    let mut windows = [col![words()], view].map(|view| shown_in(env(), &view, 160.0, 50.0));
    let [plain, colored] = windows.each_mut().map(|window| pixels(window, 160, 50));
    let changed: Vec<u16> = (0..160)
        .filter(|&x| (0..50).any(|y| pixel(&plain, 160, x, y) != pixel(&colored, 160, x, y)))
        .collect();
    // The second word alone: the first ends well before the middle.
    assert!(changed[0] > 45, "from {}", changed[0]);
    let bad = token(Resolved::built_in(), "bad");
    assert!((0..160).any(|x| (0..50).any(|y| near(pixel(&colored, 160, x, y), bad))));
}

// Images.

pub(crate) fn picture(width: u16, height: u16) -> Image {
    Image::new(
        width,
        height,
        [255, 0, 0, 255].repeat(usize::from(width) * usize::from(height)),
        Alpha::Straight,
    )
    .unwrap()
}

#[test]
fn an_image_is_as_large_as_its_pixels_and_shrinks_with_its_shape() {
    let held = ImageSource::held(picture(40, 20));
    let window = shown(&col![image(held.clone(), Text::verbatim("A flag"))]);
    assert_eq!(place(&window, &[0]).size, Size::new(40.0, 20.0));
    let small = shown_in(env(), &col![image(held, Text::verbatim("A flag"))], 20.0, 200.0);
    assert_eq!(place(&small, &[0]).size, Size::new(20.0, 10.0));
}

#[test]
fn an_image_is_drawn_at_its_box() {
    let held = ImageSource::held(picture(4, 4));
    let mut window = shown_in(env(), &col![image(held, Text::verbatim("Red"))], 30.0, 30.0);
    let data = pixels(&mut window, 30, 30);
    assert!(near(pixel(&data, 30, 1, 1), [255, 0, 0, 255]));
    assert!(near(pixel(&data, 30, 3, 3), [255, 0, 0, 255]));
    assert_eq!(pixel(&data, 30, 10, 10), token(Resolved::built_in(), "background"));
}

/// Other tests show pictures meanwhile, so the count is one more at least.
#[cfg(feature = "measure")]
#[test]
fn a_picture_that_the_app_holds_is_counted_once_it_is_drawn() {
    let shown_so_far = || crate::measure::counts().pictures;
    let mut before = shown_so_far();
    let view = |held: Image| col![image(ImageSource::held(held), Text::verbatim("Red"))];
    let mut window = shown(&view(picture(4, 4)));
    for _ in 0..2 {
        window.paint();
        assert!(shown_so_far() > before);
        before = shown_so_far();
        window.show(&view(picture(4, 4)).node);
    }
}

#[test]
fn a_described_image_is_read_and_a_decorative_one_is_not() {
    let held = ImageSource::held(picture(4, 4));
    let mut window = shown(&row![
        image(held.clone(), Text::verbatim("A red flag")),
        crate::image::decorative(held)
    ]);
    let found = nodes(&mut window);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].node.role(), Some(Role::Image));
    assert_eq!(found[0].node.name(), Some(&Text::verbatim("A red flag")));
}

#[test]
fn a_clone_of_the_image_keeps_the_layout_and_another_image_lays_out_again() {
    let first = picture(4, 4);
    let view = |held: Image| col![image(held, Text::verbatim("Red"))];
    let mut window = shown(&view(first.clone()));
    window.paint();
    window.show(&view(first.clone()).node);
    assert!(!window.needs_layout() && !window.needs_paint());
    window.show(&view(picture(4, 4)).node);
    assert!(window.needs_layout());
}

// Buttons.

#[test]
fn a_button_is_24_tall_and_at_least_75_wide_with_its_label_in_it() {
    let window = shown(&col![button(Cmd::Save)]);
    let size = place(&window, &[0]).size;
    assert_eq!(size, Size::new(size.width.max(75.0), 24.0));
    assert!(size.width >= 75.0);
    let mut icon = shown(&col![button(Cmd::Save).icon_only()]);
    assert_eq!(place(&icon, &[0]).size, Size::new(24.0, 24.0));
    let drawn = pixels(&mut icon, 24, 24);
    let face = pixel(&drawn, 24, 3, 12);
    let inked = (4..20)
        .flat_map(|y| (4..20).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&drawn, 24, x, y) != face)
        .count();
    assert!(inked > 20, "the command's icon is drawn in the middle: {inked} pixels");
    let counted = shown(&col![button(Cmd::Save).badge(12)]);
    assert!(place(&counted, &[0]).width() > place(&window, &[0]).width() - 1.0);
}

#[test]
fn a_button_in_a_small_region_is_smaller_and_in_a_large_one_larger() {
    let height = |size| place(&shown(&col![button(Cmd::Save)].control_size(size)), &[0]).height();
    use crate::style::ControlSize::{Large, Regular, Small};
    assert!(height(Small) < height(Regular) && height(Regular) < height(Large));
}

#[test]
fn a_region_s_new_control_size_or_scheme_reaches_the_controls_in_it() {
    use crate::style::ControlSize::{Large, Small};
    let view = |size, scheme| col![row![button(Cmd::Save)]].control_size(size).scheme(scheme);
    let two_schemes = || {
        let mut env = env();
        env.add_scheme(Scheme::Light, Rc::new(Resolved::built_in_light().clone()));
        env
    };
    let fresh = |size, scheme| {
        let mut window = shown_in(two_schemes(), &view(size, scheme), 120.0, 60.0);
        (place(&window, &[0, 0]), pixels(&mut window, 120, 60))
    };
    let mut window = shown_in(two_schemes(), &view(Small, Scheme::Dark), 120.0, 60.0);
    let _ = pixels(&mut window, 120, 60);
    window.show(&view(Large, Scheme::Light).node);
    window.layout(Size::new(120.0, 60.0));
    let again = (place(&window, &[0, 0]), pixels(&mut window, 120, 60));
    assert_eq!(again, fresh(Large, Scheme::Light));
}

#[test]
fn a_badge_s_count_is_read_as_unread_or_as_its_label_in_the_button_s_description() {
    let waiting = button(Cmd::Save).badge(2).badge_label(Text::verbatim("2 waiting"));
    let view = col![button(Cmd::Save).badge(12), waiting, button(Cmd::Save).badge(0)];
    let mut window = shown(&view);
    let found = nodes(&mut window);
    assert_eq!(
        found[0].node.description(),
        Some(&Text::message("dukui-badge-unread").arg("count", 12_u32))
    );
    assert_eq!(found[1].node.description(), Some(&Text::verbatim("2 waiting")));
    assert_eq!(found[2].node.description(), None, "a count of 0 reads nothing");
    let plain = shown(&col![button(Cmd::Save)]);
    assert_eq!(place(&window, &[2]).width(), place(&plain, &[0]).width(), "and shows nothing");
}

#[test]
#[should_panic(expected = "`.badge_label` is for a button that `.badge` came before")]
fn a_button_s_badge_label_with_no_badge_before_it_is_a_bug() {
    let _ = button::<Cmd, Cmd>(Cmd::Save).badge_label(Text::verbatim("2 waiting"));
}

#[test]
fn a_badge_on_an_element_is_a_pill_at_its_end_edge_and_a_count_of_zero_shows_nothing() {
    let view = |count| col![text(Text::verbatim("Inbox")).badge(count)];
    let drawn = |count, direction: Direction| {
        let mut env = env();
        env.direction = direction;
        let mut window = shown_in(env, &view(count), 120.0, 40.0);
        (place(&window, &[0]), pixels(&mut window, 120, 40))
    };
    let fill = token(Resolved::built_in(), "badge.fill");
    let ground = token(Resolved::built_in(), "background");
    let (counted, at_end) = drawn(3, Direction::LeftToRight);
    let (empty, none) = drawn(0, Direction::LeftToRight);
    let y = counted.center().y as u16;
    assert!(
        counted.width() >= empty.width() + 21.0,
        "the count keeps the room of a pill and a gap"
    );
    assert_eq!(
        pixel(&at_end, 120, (counted.right() - 3.0) as u16, y),
        fill,
        "the pill is at the end"
    );
    assert_eq!(
        pixel(&none, 120, (counted.right() - 3.0) as u16, y),
        ground,
        "a count of 0 draws none"
    );
    let (counted, at_start) = drawn(3, Direction::RightToLeft);
    assert_eq!(
        pixel(&at_start, 120, (counted.left() + 3.0) as u16, y),
        fill,
        "and at the left in a right-to-left region"
    );
}

#[test]
fn a_badge_s_count_is_the_words_a_row_that_holds_it_ends_its_description_with() {
    let mut window = shown(&col![
        row![text(Text::verbatim("Inbox")).badge(3)].read_as_one(),
        row![text(Text::verbatim("Outbox")).badge(2).badge_label(Text::verbatim("2 waiting"))]
            .read_as_one(),
        row![text(Text::verbatim("Drafts")).badge(0)].read_as_one(),
    ]);
    let found = nodes(&mut window);
    let described: Vec<_> = found
        .iter()
        .filter(|found| found.node.role() == Some(Role::Group))
        .map(|found| (found.node.parts().to_vec(), found.node.description().cloned()))
        .collect();
    assert_eq!(
        described,
        [
            (
                vec![Text::verbatim("Inbox")],
                Some(Text::message("dukui-badge-unread").arg("count", 3_u32))
            ),
            (vec![Text::verbatim("Outbox")], Some(Text::verbatim("2 waiting"))),
            (vec![Text::verbatim("Drafts")], None),
        ],
        "the name stays the row's text, and a count of 0 says nothing"
    );
}

#[test]
fn a_badge_outside_a_row_is_read_as_a_label_of_its_own() {
    let mut window = shown(&col![text(Text::verbatim("Inbox")).badge(3)]);
    let found = nodes(&mut window);
    let badges: Vec<_> = found.iter().filter_map(|found| found.node.badge_words()).collect();
    assert_eq!(badges, [&Text::message("dukui-badge-unread").arg("count", 3_u32)]);
}

#[test]
#[should_panic(expected = "`.badge_label` is for an element that `.badge` came before")]
fn a_badge_label_with_no_badge_before_it_is_a_bug() {
    let _: E = text(Text::verbatim("Inbox")).badge_label(Text::verbatim("waiting"));
}

#[test]
fn a_button_is_named_by_its_command_and_acts_on_the_default_action() {
    let mut window = shown(&col![button(Cmd::Save)]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Button));
    assert_eq!(found[0].node.name(), Some(&Text::message("editor-save")));
    assert_eq!(found[0].node.actions(), [Action::Default]);
    let sent = act(&mut window, Action::Default).sent;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.command.as_any().downcast_ref::<Cmd>(), Some(&Cmd::Save));
}

#[test]
fn a_press_that_lets_go_on_the_button_sends_its_command_and_one_that_leaves_does_not() {
    let mut window = shown(&col![button(Cmd::Save)]);
    assert_eq!(click(&mut window, &[0]), [Cmd::Save]);
    let at = inside(&window, &[0]);
    window.event(&pointer(PointerPhase::Move, at));
    window.event(&pointer(PointerPhase::Down, at));
    let away = window.event(&pointer(PointerPhase::Up, Point::new(250.0, 150.0)));
    assert!(away.sent.is_empty());
}

#[test]
fn only_the_primary_button_presses_a_control() {
    use dukui_platform::{Button, PointerKind, WindowId};
    let press = |button, pressed, at: Point| {
        let kind = PointerKind::Button { button, pressed };
        let event = dukui_platform::PointerEvent {
            window: WindowId(1),
            kind,
            x: at.x,
            y: at.y,
            modifiers: dukui_platform::Modifiers::default(),
            time: Duration::ZERO,
        };
        Event::from_platform(&event, 1.0)
    };
    let mut window =
        shown_in(env(), &col![button(Cmd::Save), toggle(false, Cmd::Pin)], 120.0, 60.0);
    for path in [[0], [1]] {
        let at = inside(&window, &path);
        window.event(&pointer(PointerPhase::Move, at));
        let down = window.event(&press(Button::Secondary, true, at));
        assert!(!down.handled, "the press goes on to what holds the control");
        let up = window.event(&press(Button::Secondary, false, at));
        assert!(up.sent.is_empty(), "a secondary click sends nothing");
        let middle = window.event(&press(Button::Middle, false, at));
        assert!(middle.sent.is_empty());
    }
    let at = inside(&window, &[0]);
    window.event(&pointer(PointerPhase::Move, at));
    let hovered = pixels(&mut window, 120, 60);
    window.event(&press(Button::Secondary, true, at));
    assert_eq!(pixels(&mut window, 120, 60), hovered, "hovered, not pressed");
    window.event(&press(Button::Secondary, false, at));
    window.event(&pointer(PointerPhase::Down, at));
    assert_ne!(pixels(&mut window, 120, 60), hovered, "the primary button looks pressed");
    window.event(&pointer(PointerPhase::Up, at));
    assert_eq!(click(&mut window, &[0]), [Cmd::Save], "the primary button still presses it");
}

#[test]
fn a_press_the_system_takes_back_presses_nothing() {
    let mut window = shown(&col![button(Cmd::Save)]);
    let at = inside(&window, &[0]);
    window.event(&pointer(PointerPhase::Move, at));
    window.event(&pointer(PointerPhase::Down, at));
    window.event(&pointer(PointerPhase::Cancel, at));
    let up = window.event(&pointer(PointerPhase::Up, at));
    assert!(up.sent.is_empty(), "a canceled press does not act when the button comes up");
}

#[test]
fn space_and_enter_press_the_focused_button() {
    use dukui_platform::{Key, Modifiers, Named};
    let mut window = shown(&col![button(Cmd::Save)]);
    window.set_focus(Some(vec![0]));
    let key = |named| {
        let press = dukui_platform::KeyEvent {
            window: dukui_platform::WindowId(1),
            key: Key::Named(named),
            code: 57,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        };
        crate::widget::Event::from_platform_key(&press, crate::widget::KeySet::default())
    };
    assert_eq!(window.event(&key(Named::Space)).sent.len(), 1);
    assert_eq!(window.event(&key(Named::Enter)).sent.len(), 1);
    assert!(window.event(&key(Named::Tab)).sent.is_empty());
}

#[test]
fn a_command_that_cannot_run_is_dimmed_gives_its_reason_and_sends_nothing() {
    let mut window = shown(&col![button(Cmd::Locked(false))]);
    let found = nodes(&mut window);
    assert!(found[0].node.has_state(State::Disabled));
    assert_eq!(found[0].node.disabled_reason(), Some(&Text::verbatim("The note is locked")));
    assert!(found[0].node.actions().is_empty());
    assert!(click(&mut window, &[0]).is_empty());
    assert!(act(&mut window, Action::Default).sent.is_empty());
}

#[test]
fn what_a_prominent_button_holds_is_in_the_ink_of_its_label() {
    let words = text(Text::verbatim("HHHH")).display();
    let mut window =
        shown_in(env(), &col![button(Cmd::Save).prominent().content(words)], 160.0, 60.0);
    let data = pixels(&mut window, 160, 60);
    let ink = token(Resolved::built_in(), "button.prominent.text");
    assert!(data.chunks(4).any(|pixel| near(pixel.try_into().unwrap(), ink)));
}

#[test]
fn a_prominent_button_is_as_high_as_its_control_size_says() {
    let window = shown(&col![
        button(Cmd::Save),
        button(Cmd::Save).prominent(),
        button(Cmd::Save).prominent().control_size(crate::style::ControlSize::Scene)
    ]);
    let height = |index: usize| place(&window, &[index]).height();
    assert_eq!(height(1), height(0));
    assert!(height(2) > height(0));
}

#[test]
fn the_hover_and_pressed_looks_come_from_their_tokens() {
    let tokens = Resolved::built_in();
    let mut window = shown_in(env(), &col![button(Cmd::Save)], 120.0, 40.0);
    let left = place(&window, &[0]).left() as u16;
    let edge = |window: &mut WindowTree| pixel(&pixels(window, 120, 40), 120, left, 12);
    assert!(near(edge(&mut window), token(tokens, "button.border")), "rest border");
    let at = inside(&window, &[0]);
    window.event(&pointer(PointerPhase::Move, at));
    assert!(near(edge(&mut window), token(tokens, "button.hover.border")), "hover border");
    window.event(&pointer(PointerPhase::Down, at));
    assert!(near(edge(&mut window), token(tokens, "button.pressed.border")), "pressed border");
}

#[test]
fn the_hover_look_ends_when_the_pointer_moves_off() {
    let tokens = Resolved::built_in();
    let mut window =
        shown_in(env(), &row![button(Cmd::Save), button(Cmd::Locked(false))], 300.0, 40.0);
    let left = place(&window, &[0]).left() as u16;
    let edge = |window: &mut WindowTree| pixel(&pixels(window, 300, 40), 300, left, 12);
    window.event(&pointer(PointerPhase::Move, inside(&window, &[0])));
    assert!(near(edge(&mut window), token(tokens, "button.hover.border")));
    window.event(&pointer(PointerPhase::Move, inside(&window, &[1])));
    assert!(near(edge(&mut window), token(tokens, "button.border")));
    window.event(&pointer(PointerPhase::Move, inside(&window, &[0])));
    window.event(&pointer(PointerPhase::Leave, Point::new(-1.0, -1.0)));
    assert!(near(edge(&mut window), token(tokens, "button.border")), "the pointer left the window");
}

#[test]
fn the_default_button_is_drawn_with_the_hover_border() {
    let tokens = Resolved::built_in();
    let mut window = shown_in(env(), &col![button(Cmd::Save).primary()], 120.0, 40.0);
    let left = place(&window, &[0]).left() as u16;
    let data = pixels(&mut window, 120, 40);
    assert!(near(pixel(&data, 120, left, 12), token(tokens, "button.hover.border")));
}

#[test]
fn a_buttons_content_is_read_as_its_value_and_not_as_nodes_of_its_own() {
    let content = row![text(Text::verbatim("Calendar")), text(Text::verbatim("10:42 AM"))];
    let mut window = shown(&col![button(Cmd::Save).content(content)]);
    let found = nodes(&mut window);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].node.name(), Some(&Text::message("editor-save")));
    assert_eq!(
        found[0].node.value_parts(),
        [Text::verbatim("Calendar"), Text::verbatim("10:42 AM")]
    );
    let size = place(&window, &[0]).size;
    assert_eq!(size.height, 24.0);
}

#[test]
fn a_button_that_shows_and_hides_something_says_whether_it_shows() {
    let view = col![button(Cmd::Save).expanded(true), button(Cmd::Save).expanded(false)];
    let mut window = shown(&col![view, button(Cmd::Save)]);
    let found = nodes(&mut window);
    assert!(found[0].node.has_state(State::Expanded));
    assert!(found[1].node.has_state(State::Collapsed));
    let plain = &found[2].node;
    assert!(!plain.has_state(State::Expanded) && !plain.has_state(State::Collapsed));
}

// Toggles.

#[test]
fn a_toggle_sends_the_other_value_and_reads_as_checked_when_it_is_on() {
    let mut window = shown(&col![toggle(true, Cmd::Pin)]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::CheckBox));
    assert!(found[0].node.has_state(State::Checked));
    assert_eq!(found[0].node.name(), Some(&Text::message("note-pin")));
    assert_eq!(click(&mut window, &[0]), [Cmd::Pin(false)]);
    let mut off = shown(&col![toggle(false, Cmd::Pin)]);
    assert!(!nodes(&mut off)[0].node.has_state(State::Checked));
    assert_eq!(click(&mut off, &[0]), [Cmd::Pin(true)]);
}

#[test]
fn a_switch_and_a_toggle_button_have_roles_of_their_own() {
    let mut window =
        shown(&col![toggle(true, Cmd::Pin).switch(), toggle(false, Cmd::Pin).as_button()]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Switch));
    assert_eq!(found[1].node.role(), Some(Role::ToggleButton));
    assert!(found[0].node.has_state(State::Checked) && !found[1].node.has_state(State::Checked));
    assert_eq!(place(&window, &[1]).height(), 24.0);
    assert_eq!(click(&mut window, &[0]), [Cmd::Pin(false)]);
}

#[test]
fn a_wrapped_label_takes_the_lines_it_needs_and_the_box_stays_at_the_first() {
    let long = |wrapped: bool| {
        let one = toggle(true, Cmd::Pin);
        if wrapped { one.wrapped() } else { one }.width(Length::Fixed(60.0))
    };
    let mut window = shown(&col![long(false), long(true)]);
    let (cut, whole) = (place(&window, &[0]), place(&window, &[1]));
    assert!(whole.height() > cut.height(), "{whole:?} {cut:?}");
    // All of it is the label's to press, below the first line too.
    assert_eq!(click(&mut window, &[1]), [Cmd::Pin(false)]);
}

#[test]
fn a_bare_toggle_shows_no_label_and_keeps_it_as_its_name() {
    let mut window = shown(&col![
        toggle(true, Cmd::Pin).bare(),
        toggle(false, Cmd::Pin).bare().accessible_name(Text::verbatim("Pin the letter")),
        toggle(false, Cmd::Pin).switch().bare(),
    ]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::CheckBox));
    assert_eq!(found[0].node.name(), Some(&Text::message("note-pin")));
    assert_eq!(found[1].node.name(), Some(&Text::verbatim("Pin the letter")));
    // A finger hits it beside the box too.
    let box_ = place(&window, &[0]);
    assert_eq!((box_.width(), box_.height()), (24.0, 24.0));
    assert_eq!(place(&window, &[2]).width(), 31.0);
    assert_eq!(click(&mut window, &[0]), [Cmd::Pin(false)]);
}

#[test]
#[should_panic(expected = "does more than place its argument")]
fn a_make_that_does_more_than_place_the_value_is_refused_in_a_debug_build() {
    let _ =
        toggle::<Cmd, Cmd>(false, |value| if value { Cmd::Pin(true) } else { Cmd::Locked(false) });
}

#[test]
fn a_toggle_whose_command_cannot_run_does_not_change_and_says_why() {
    let mut window = shown(&col![toggle(false, Cmd::Locked).switch()]);
    let found = nodes(&mut window);
    assert!(found[0].node.has_state(State::Disabled));
    assert_eq!(found[0].node.disabled_reason(), Some(&Text::verbatim("The note is locked")));
    assert!(click(&mut window, &[0]).is_empty());
}

#[test]
fn a_toggle_button_keeps_the_pressed_colors_while_it_is_on() {
    let tokens = Resolved::built_in();
    let mut on = shown_in(env(), &col![toggle(true, Cmd::Pin).as_button()], 120.0, 40.0);
    let mut off = shown_in(env(), &col![toggle(false, Cmd::Pin).as_button()], 120.0, 40.0);
    let left = place(&on, &[0]).left() as u16;
    assert!(near(
        pixel(&pixels(&mut on, 120, 40), 120, left, 12),
        token(tokens, "button.pressed.border")
    ));
    assert!(near(pixel(&pixels(&mut off, 120, 40), 120, left, 12), token(tokens, "button.border")));
}

#[test]
fn an_option_is_lower_than_a_button_round_at_its_ends_and_filled_while_it_is_on() {
    let tokens = Resolved::built_in();
    let view = |on| col![toggle(on, Cmd::Pin).as_option()];
    let mut on = shown_in(env(), &view(true), 120.0, 40.0);
    let mut off = shown_in(env(), &view(false), 120.0, 40.0);
    let found = nodes(&mut on);
    assert_eq!(found[0].node.role(), Some(Role::ToggleButton));
    assert!(found[0].node.has_state(State::Checked));
    let place = place(&on, &[0]);
    assert_eq!(place.height(), 20.0);
    let (left, top) = (place.left() as u16, place.top() as u16);
    let (on, off) = (pixels(&mut on, 120, 40), pixels(&mut off, 120, 40));
    let at = |data: &[u8], x, y| pixel(data, 120, left + x, top + y);
    let middle = (place.width() / 2.0) as u16;
    assert!(near(at(&on, middle, 0), token(tokens, "item.selected.border")));
    assert!(near(at(&off, middle, 0), token(tokens, "border")));
    assert!(near(at(&off, 5, 10), token(tokens, "pane")));
    assert_eq!(at(&on, 0, 0), at(&off, 0, 0), "nothing is drawn at the corner");
}

#[test]
fn a_press_on_an_option_sends_the_other_value_and_a_locked_one_says_why() {
    let mut window =
        shown(&col![toggle(true, Cmd::Pin).as_option(), toggle(false, Cmd::Locked).as_option()]);
    assert_eq!(click(&mut window, &[0]), [Cmd::Pin(false)]);
    assert!(click(&mut window, &[1]).is_empty());
    let found = nodes(&mut window);
    assert_eq!(found[1].node.disabled_reason(), Some(&Text::verbatim("The note is locked")));
}

/// The switch of a toggle 120 px wide in a window 140 by 30, drawn.
fn switch_pixels(value: bool, direction: Direction) -> (Rect, Vec<u8>) {
    let view = col![toggle(value, Cmd::Pin).switch().width(crate::layout::Length::Fixed(120.0))];
    let mut env = env();
    env.direction = direction;
    let mut window = shown_in(env, &view, 140.0, 30.0);
    let place = place(&window, &[0]);
    (place, pixels(&mut window, 140, 30))
}

#[test]
fn a_switch_is_a_31_by_17_track_with_its_thumb_at_the_end_when_on() {
    let tokens = Resolved::built_in();
    let (place, on) = switch_pixels(true, Direction::LeftToRight);
    let (_, off) = switch_pixels(false, Direction::LeftToRight);
    let y = (place.top() + place.height() / 2.0) as u16;
    let (track_start, track_end) = (place.right() as u16 - 31 + 8, place.right() as u16 - 9);
    let fill = token(tokens, "slider.fill.1");
    let blue = pixel(&on, 140, track_start, y);
    assert!(
        blue[2] > 180 && blue[0] < 160,
        "the fill is the slider's blue: {blue:?} near {fill:?}"
    );
    let thumb = pixel(&on, 140, track_end, y);
    assert!(thumb[0] > 190 && thumb[1] > 190 && thumb[2] > 190, "a light thumb: {thumb:?}");
    let sunken = pixel(&off, 140, track_end, y);
    assert!(sunken.iter().take(3).all(|c| *c < 80), "an off track is dark: {sunken:?}");
    let off_thumb = pixel(&off, 140, track_start, y);
    assert_ne!(off_thumb, sunken, "the thumb of an off switch is at the start");
}

#[test]
fn a_switch_mirrors_in_a_right_to_left_region() {
    let (place, on) = switch_pixels(true, Direction::RightToLeft);
    let y = (place.top() + place.height() / 2.0) as u16;
    let thumb = pixel(&on, 140, place.left() as u16 + 8, y);
    assert!(
        thumb[0] > 190 && thumb[2] > 190,
        "the thumb of an on switch is at its end, on the left: {thumb:?}"
    );
    let blue = pixel(&on, 140, place.left() as u16 + 24, y);
    assert!(blue[2] > 180 && blue[0] < 160, "{blue:?}");
}

#[test]
fn a_toggle_buttons_content_is_its_value() {
    let mut window =
        shown(&col![toggle(true, Cmd::Pin).as_button().content(text(Text::verbatim("Pinned")))]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.value_parts(), [Text::verbatim("Pinned")]);
}

// Progress.

#[test]
fn a_bar_is_15_tall_and_fills_to_its_fraction() {
    let tokens = Resolved::built_in();
    let view = col![progress(0.4).width(crate::layout::Length::Fixed(100.0))];
    let mut window = shown_in(env(), &view, 120.0, 30.0);
    assert_eq!(place(&window, &[0]).height(), 15.0);
    let left = place(&window, &[0]).left();
    let top = place(&window, &[0]).top() as u16 + 7;
    let data = pixels(&mut window, 120, 30);
    let fill = pixel(&data, 120, left as u16 + 20, top);
    let track = pixel(&data, 120, left as u16 + 80, top);
    assert!(fill[1] > fill[0] && fill[1] > fill[2], "a green fill: {fill:?}");
    assert!(near(track, token(tokens, "progress.track")), "{track:?}");
}

#[test]
fn a_fraction_outside_zero_to_one_is_held_inside_it_and_not_a_number_is_zero() {
    let value = |fraction| {
        let mut window = shown(&col![progress(fraction)]);
        nodes(&mut window)[0].node.value().unwrap().0
    };
    assert_eq!((value(0.25), value(2.0), value(-1.0), value(f64::NAN)), (0.25, 1.0, 0.0, 0.0));
}

#[test]
fn a_bar_reads_as_a_progress_bar_with_its_value_and_a_busy_one_as_busy() {
    let mut window = shown(&col![progress(0.5), progress::busy(), progress::ring()]);
    let found = nodes(&mut window);
    assert!(found.iter().all(|node| node.node.role() == Some(Role::ProgressBar)));
    assert_eq!(found[0].node.value(), Some((0.5, 0.0..=1.0)));
    assert!(found[1].node.has_state(State::Busy) && found[1].node.value().is_none());
    assert!(found[2].node.has_state(State::Busy));
}

#[test]
fn a_ring_is_16_square() {
    let window = shown(&col![progress::ring()]);
    assert_eq!(place(&window, &[0]).size, Size::new(16.0, 16.0));
}

#[test]
fn a_ring_turns_and_stands_for_a_person_who_has_less_motion() {
    let view = col![progress::ring()];
    let mut window = shown_in(env(), &view, 40.0, 40.0);
    let before = pixels(&mut window, 40, 40);
    assert_eq!(window.widgets_due(), Some(Duration::ZERO));
    assert!(!window.tick_widgets(Duration::from_secs(1)), "it begins");
    assert_eq!(pixels(&mut window, 40, 40), before);
    let next = window.widgets_due().expect("it goes on");
    assert!(next > Duration::from_secs(1) && next < Duration::from_millis(1200), "{next:?}");
    assert!(window.tick_widgets(next));
    assert_ne!(pixels(&mut window, 40, 40), before, "it is a step on");
    let mut still = env();
    still.reduce_motion = true;
    assert_eq!(shown_in(still, &view, 40.0, 40.0).widgets_due(), None);
    assert_eq!(shown(&col![progress(0.5)]).widgets_due(), None);
}

#[test]
fn a_busy_bar_sweeps_by_the_window_s_clock_also_for_a_person_who_has_less_motion() {
    let view = col![progress::busy().width(crate::layout::Length::Fixed(100.0))];
    let mut less = env();
    less.reduce_motion = true;
    for env in [env(), less] {
        let mut window = shown_in(env, &view, 120.0, 30.0);
        let start = pixels(&mut window, 120, 30);
        assert_eq!(window.widgets_due(), Some(Duration::ZERO));
        let begun = Duration::from_secs(1);
        assert!(!window.tick_widgets(begun), "it begins");
        assert_eq!(pixels(&mut window, 120, 30), start);
        let next = window.widgets_due().expect("it goes on");
        assert!(next > begun && next < begun + Duration::from_millis(50), "{next:?}");
        assert!(window.tick_widgets(begun + Duration::from_millis(700)));
        assert_ne!(pixels(&mut window, 120, 30), start, "it is half a round on");
        assert!(window.tick_widgets(begun + Duration::from_millis(2 * 1400)));
        assert_eq!(pixels(&mut window, 120, 30), start, "each round is as the first");
    }
}

#[test]
fn a_busy_bar_sweeps_the_way_the_person_reads_and_has_a_place_also_where_it_has_no_width() {
    let bar = |width| col![progress::busy().width(crate::layout::Length::Fixed(width))];
    let mut window = shown_in(env(), &bar(100.0), 100.0, 14.0);
    let mut mirrored = env();
    mirrored.direction = Direction::RightToLeft;
    let mut other = shown_in(mirrored, &bar(100.0), 100.0, 14.0);
    let (ours, theirs) = (pixels(&mut window, 100, 14), pixels(&mut other, 100, 14));
    for x in 0..100 {
        let (one, two) = (pixel(&ours, 100, x, 7), pixel(&theirs, 100, 99 - x, 7));
        assert!(
            one.iter().zip(two).all(|(one, two)| one.abs_diff(two) < 4),
            "{x}: {one:?} {two:?}"
        );
    }
    let mut none = shown_in(env(), &bar(0.0), 100.0, 14.0);
    pixels(&mut none, 100, 14);
    assert!(none.loops().iter().all(|sweep| sweep.part.left().is_finite()));
}

#[test]
fn a_busy_bar_runs_a_loop_on_the_render_thread_and_the_others_run_none() {
    let window = shown(&col![progress(0.5), progress::busy(), progress::ring()]);
    let loops = window.loops();
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].property, Property::X);
    assert!(loops[0].to > loops[0].from);
    assert!(loops.iter().all(|motion| !motion.period.is_zero()));
}

#[test]
fn a_busy_bar_draws_its_shine_at_the_start_of_its_round() {
    let tokens = Resolved::built_in();
    let view = col![progress::busy().width(crate::layout::Length::Fixed(100.0))];
    let mut window = shown_in(env(), &view, 120.0, 30.0);
    let bar = place(&window, &[0]);
    let data = pixels(&mut window, 120, 30);
    let y = bar.top() as u16 + 7;
    let in_shine = pixel(&data, 120, bar.left() as u16 + 44, y);
    let outside = pixel(&data, 120, bar.left() as u16 + 90, y);
    assert!(in_shine[1] > outside[1], "{in_shine:?} over {outside:?}");
    assert!(near(outside, token(tokens, "progress.track")));
}

// Swatches.

#[test]
fn a_swatch_is_a_12_pixel_dot_read_as_an_image() {
    let mut window = shown(&col![swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))]);
    assert_eq!(place(&window, &[0]).size, Size::new(12.0, 12.0));
    let found = nodes(&mut window);
    assert_eq!(
        (found[0].node.role(), found[0].node.name()),
        (Some(Role::Image), Some(&Text::verbatim("Work")))
    );
}

#[test]
fn a_swatch_is_a_dot_by_default_and_a_chip_when_asked() {
    let draw = |element: E| {
        let mut window = shown_in(env(), &element, 30.0, 30.0);
        let data = pixels(&mut window, 30, 30);
        pixel(&data, 30, 1, 1)
    };
    let green = Color::hex("#3FA34D");
    let dot = draw(col![swatch(green, Text::verbatim("Work"))]);
    let chip =
        draw(col![swatch(green, Text::verbatim("Work")).shape(Outline::Rounded(Corner::Button))]);
    assert_ne!(dot, chip, "a chip covers more of its corner than a dot does");
}

#[test]
fn a_color_keeps_its_hue_and_gets_the_lightness_that_3_to_1_needs() {
    let white = Color::hex("#FFFFFF");
    let black = Color::hex("#000000");
    let yellow = Color::hex("#E9C53A");
    assert!(yellow.contrast(white) < 3.0);
    let shifted = data_color(yellow, white);
    assert!(shifted.contrast(white) >= 3.0, "{}", shifted.contrast(white));
    let [red, green, blue] = shifted.srgb_channels();
    assert!(red > blue && green > blue, "still yellow");
    let navy = Color::hex("#102060");
    assert!(navy.contrast(black) < 3.0);
    assert!(data_color(navy, black).contrast(black) >= 3.0);
    let blue = Color::hex("#2C7FD4");
    assert_eq!(data_color(blue, Color::hex("#101A28")), blue, "a color that is clear is left");
    let sky = Color::hex("#9CC8F0");
    let ground = apart(sky, white, 4.5);
    assert!(ground.contrast(white) >= 4.5, "white words are read on {ground:?}");
}

#[test]
fn the_color_of_words_on_a_ground_is_the_same_whatever_was_asked_for_before() {
    let grounds = ["#0B62C4", "#FFFFFF", "#101A28"].map(Color::hex);
    let words: Vec<Color> = (0..12).map(|step| Color::rgb8(20 * step, 90, 160)).collect();
    // Twice through more than are kept, then each at once again.
    for _ in 0..2 {
        for (ground, words) in
            grounds.iter().flat_map(|ground| words.iter().map(move |w| (ground, w)))
        {
            for _ in 0..2 {
                assert_eq!(readable(*words, *ground), apart(*words, *ground, 4.5));
            }
        }
    }
}

#[test]
fn in_high_contrast_each_color_wears_a_pattern_and_the_same_color_the_same() {
    let colors =
        ["#E5484D", "#F08C2E", "#E9C53A", "#3FA34D", "#3CC4A8", "#2A9DB0", "#2C7FD4", "#5B5BD6"];
    let patterns: Vec<u32> =
        colors.iter().map(|hex| super::swatch::pattern(Color::hex(hex))).collect();
    assert!(patterns.iter().all(|pattern| *pattern < 4));
    assert!(patterns.iter().collect::<std::collections::BTreeSet<_>>().len() >= 3, "{patterns:?}");
    assert_eq!(
        super::swatch::pattern(Color::hex("#3FA34D")),
        super::swatch::pattern(Color::hex("#3FA34D"))
    );
    let mut high = Env::for_tests();
    high.scheme = Scheme::HighContrast;
    let view = |hex| col![swatch(Color::hex(hex), Text::verbatim("x"))];
    let mut one = shown_in(high, &view("#E5484D"), 30.0, 30.0);
    let mut plain = shown_in(env(), &view("#E5484D"), 30.0, 30.0);
    assert_ne!(pixels(&mut one, 30, 30), pixels(&mut plain, 30, 30));
}

#[test]
fn a_named_color_is_drawn_in_the_look_its_scheme_gives_it() {
    let middle = |scheme: Scheme, tokens: &Resolved| {
        let env = Env::new(scheme, Rc::new(tokens.clone()), &Shared::for_tests());
        let view = col![swatch(NamedColor::Yellow, Text::verbatim("Work"))];
        let mut window = shown_in(env, &view, 30.0, 30.0);
        let data = pixels(&mut window, 30, 30);
        pixel(&data, 30, 6, 6)
    };
    let mut drawn = Vec::new();
    for (scheme, tokens) in
        [(Scheme::Dark, Resolved::built_in()), (Scheme::Light, Resolved::built_in_light())]
    {
        let yellow = paint::color(tokens.color(Token::Label(NamedColor::Yellow)));
        let ground = paint::color(tokens.color(Token::Background));
        let at = middle(scheme, tokens);
        assert!(near(at, rgba(data_color(yellow, ground))), "{scheme:?}: {at:?}");
        drawn.push(at);
    }
    assert_ne!(drawn[0], drawn[1], "yellow darkens in light");
}

#[test]
fn a_marker_is_a_bar_of_its_color_along_the_start_edge() {
    let row = || col![text(Text::verbatim("Work")).padding(8.0).marker(NamedColor::Blue)];
    let drawn = |direction: Direction| {
        let mut env = env();
        env.direction = direction;
        let mut window = shown_in(env, &row(), 100.0, 40.0);
        (place(&window, &[0]), pixels(&mut window, 100, 40))
    };
    let tokens = Resolved::built_in();
    let blue = paint::color(tokens.color(Token::Label(NamedColor::Blue)));
    let bar = rgba(data_color(blue, paint::color(tokens.color(Token::Background))));
    let ground = token(tokens, "background");
    let (place, left_to_right) = drawn(Direction::LeftToRight);
    let y = place.center().y as u16;
    let (left, right) = (place.left() as u16, (place.right() - 1.0) as u16);
    assert!(near(pixel(&left_to_right, 100, left + 1, y), bar), "the bar is at the left");
    assert_eq!(pixel(&left_to_right, 100, right, y), ground, "and only there");
    let (place, right_to_left) = drawn(Direction::RightToLeft);
    let (left, right) = (place.left() as u16, (place.right() - 2.0) as u16);
    assert!(near(pixel(&right_to_left, 100, right, y), bar), "the bar is at the right");
    assert_eq!(pixel(&right_to_left, 100, left, y), ground, "and only there");
    let mut plain = shown_in(env(), &col![text(Text::verbatim("Work")).padding(8.0)], 100.0, 40.0);
    assert_eq!(pixel(&pixels(&mut plain, 100, 40), 100, 1, y), ground, "no marker, no bar");
}

#[test]
fn the_environment_names_a_command_with_no_message_by_its_id_and_reads_its_state() {
    let env = env();
    let pin = Cmd::Pin(true);
    assert_eq!(env.label(&pin), "note-pin");
    assert_eq!(env.text(&Text::verbatim("Plans")), "Plans");
    assert_eq!(env.command_attribute(&pin, ".tooltip"), None);
    assert!(env.command_state(&Cmd::Save).is_available());
    assert_eq!(
        env.command_state(&Cmd::Locked(false)).reason(),
        Some(&Text::verbatim("The note is locked"))
    );
    assert!(
        Env::for_tests().command_state(&Cmd::Locked(false)).is_available(),
        "no states: all run"
    );
}

#[test]
fn a_flat_button_is_as_high_as_its_content_and_lies_flat_until_it_is_chosen() {
    let content = || text(Text::verbatim("Free space")).into_element().min_height(34.0);
    let place = |view: E| {
        let window = shown(&col![view]);
        window.node(&[0]).expect("the button").place.height()
    };
    assert_eq!(place(button(Cmd::Save).content(content()).into_element()), 24.0);
    assert_eq!(place(button(Cmd::Save).content(content()).flat().into_element()), 34.0);
    // At its side, where the words do not reach.
    let side = |view: E| {
        let mut window = shown_in(env(), &view.width(Length::Fixed(200.0)), 200.0, 40.0);
        pixel(&pixels(&mut window, 200, 40), 200, 4, 6)
    };
    let flat = side(button(Cmd::Save).content(content()).flat().into_element());
    assert_eq!(flat, side(content()), "nothing is drawn under it");
    let chosen = side(button(Cmd::Save).content(content()).flat().primary().into_element());
    assert_ne!(chosen, flat);
}

#[test]
fn a_ground_that_extends_the_glass_takes_the_window_color_as_the_frame_does() {
    let ground = |change: fn(&mut Env)| {
        let mut env = env();
        change(&mut env);
        let view: E = Element::empty().width(Length::Fixed(20.0)).height(Length::Fixed(20.0));
        let mut window = shown_in(env, &view.extend_glass(), 20.0, 20.0);
        pixel(&pixels(&mut window, 20, 20), 20, 10, 10)
    };
    let built = ground(|_| {});
    let [plain, reduced] = [
        ground(|env| env.window_color.intensity = 0),
        ground(|env| env.reduce_transparency = true),
    ];
    let tinted = ground(|env| env.window_color = WindowColor { rgb: [200, 20, 20], intensity: 60 });
    assert_ne!(built, plain, "twilight tints it");
    assert_eq!(reduced, plain);
    assert!(tinted.contains(&255) && tinted != built, "it is solid and red");
}
