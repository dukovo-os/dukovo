// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The display widgets and the canvas in a window tree: meters, avatars,
//! cards, status pages, key caps, the calendar, placeholders and `canvas`
//! (section 12 and sections 22.1 and 22.2 of the design): their sizes,
//! looks, events and screen reader nodes. Their golden images are in
//! `display_golden`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, KeyEvent as PlatformKey, Modifiers, Named, WindowId};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::layer::Property;
use dukui_render::painter::Painter;
use dukui_tokens::{NamedColor, Resolved};

use super::avatar::color_of;
use super::calendar::{Month, nth_weekday};
use super::canvas::{Canvas, CanvasNode, MOST_NODES, double_tap_at, pen_gesture};
use super::look::{Look, LookState, ShortcutPart, shortcut_parts};
use super::meter::{Level, Region};
use super::tests::{Cmd, click, env, near, nodes, pixel, pixels, place, shown, shown_in, token};
use super::{
    avatar, avatar_stack, calendar, canvas, card, keys_label, meter, progress, status_page, swatch,
    text,
};
use crate::access::{Action, Role, State};
use crate::command::Commands;
use crate::element::IntoElement;
use crate::format::{self, PersonName};
use crate::image::{Alpha, Image, ImageSource};
use crate::layout::Length;
use crate::style::Scheme;
use crate::testing::TestApp;
use crate::time::settings::{begin_batch, forget_batches, set_zone_for_test};
use crate::time::{Date, DateTime, TimeZone, Weekday};
use crate::widget::{
    Event, Focus, KeyEvent, KeySet, PadControl, PadEvent, PenGesture, PointerEvent, PointerKind,
    PointerPhase, ScrollDelta, ScrollPhase, pointer,
};
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};
use crate::{Attributes, CommandState, Component, CursorShape, Cx, SetsValue, Text, col, row};

/// The platform's key `named`, pressed, as the widgets get it.
pub(crate) fn named_key(named: Named) -> Event {
    held_key(named, Modifiers::default())
}

/// A key that goes down while `modifiers` are held.
pub(crate) fn held_key(named: Named, modifiers: Modifiers) -> Event {
    let platform = PlatformKey {
        window: WindowId(1),
        key: Key::Named(named),
        code: 0,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers,
        time: Duration::from_millis(5),
    };
    Event::Key(KeyEvent::new(&platform, KeySet::default()))
}

/// Sends `event` to the first widget of the window, as the focus's events
/// are, and returns the commands of group `G` it sent.
pub(crate) fn sent<G: Commands>(window: &mut WindowTree, event: &Event) -> Vec<G> {
    let dispatched = window.deliver(&[vec![0]], event);
    dispatched
        .sent
        .iter()
        .filter_map(|(_, act)| act.command.as_any().downcast_ref::<G>().cloned())
        .collect()
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::new(year, month, day).unwrap()
}

fn instant(text: &str) -> DateTime {
    text.parse().unwrap()
}

// Meters.

fn level_of(value: f64, optimum: f64) -> Option<Level> {
    meter(value, 0.0..=100.0).low(20.0).high(80.0).optimum(optimum).level()
}

#[test]
fn a_meter_is_colored_as_html_colors_its_meter() {
    // Storage used: 81 is above `high`; the best is none used.
    assert_eq!(level_of(81.0, 0.0), Some(Level::Poor));
    assert_eq!(level_of(50.0, 0.0), Some(Level::Fair));
    assert_eq!(level_of(10.0, 0.0), Some(Level::Good));
    // A battery: the best is full.
    assert_eq!(level_of(81.0, 100.0), Some(Level::Good));
    assert_eq!(level_of(10.0, 100.0), Some(Level::Poor));
    // With no optimum the middle of the range is the best.
    assert_eq!(level_of(50.0, 50.0), Some(Level::Good));
    assert_eq!(meter(5.0, 0.0..=10.0).level(), None);
}

#[test]
fn a_meter_holds_its_value_in_its_range_and_its_thresholds_in_order() {
    let held = meter(250.0, 0.0..=100.0).low(-5.0);
    assert_eq!(held.region(), Region::Middle);
    assert_eq!(meter(f64::NAN, 10.0..=20.0).region(), Region::Middle);
    // `high` is never below `low`.
    let crossed = meter(50.0, 0.0..=100.0).low(60.0).high(40.0);
    assert_eq!(crossed.region(), Region::Low);
}

#[test]
fn a_meter_reads_as_a_value_in_its_range_with_its_zone() {
    let view = col![
        meter(81.0, 0.0..=100.0)
            .low(20.0)
            .high(80.0)
            .optimum(0.0)
            .accessible_name(Text::verbatim("Storage")),
        meter(50.0, 0.0..=100.0).low(20.0).high(80.0),
        meter(3.0, 0.0..=10.0),
    ];
    let mut window = shown(&view);
    let found = nodes(&mut window);
    assert!(found.iter().all(|node| node.node.role() == Some(Role::Meter)));
    assert_eq!(found[0].node.value(), Some((81.0, 0.0..=100.0)));
    assert_eq!(found[0].node.name(), Some(&Text::verbatim("Storage")));
    assert_eq!(
        found[0].node.value_text(),
        Some(&Text::message("dukui-meter-high").arg("value", format::percent(0.81)))
    );
    assert_eq!(found[0].node.description(), Some(&Text::message("dukui-meter-poor")));
    assert_eq!(found[1].node.value_text(), Some(&format::percent(0.5)));
    assert_eq!(found[2].node.description(), None);
}

#[test]
fn a_meter_is_as_tall_as_a_bar_and_fills_in_the_color_of_its_level() {
    let tokens = Resolved::built_in();
    let fills = |value: f64, optimum: f64| {
        let view = col![
            meter(value, 0.0..=100.0)
                .low(20.0)
                .high(80.0)
                .optimum(optimum)
                .width(Length::Fixed(100.0))
        ];
        let mut window = shown_in(env(), &view, 120.0, 30.0);
        assert_eq!(place(&window, &[0]).height(), 15.0);
        let at = place(&window, &[0]);
        let data = pixels(&mut window, 120, 30);
        pixel(&data, 120, at.left() as u16 + 4, at.top() as u16 + 7)
    };
    assert!(near(fills(90.0, 0.0), token(tokens, "bad")));
    assert!(near(fills(50.0, 0.0), token(tokens, "warn")));
    assert!(near(fills(10.0, 0.0), token(tokens, "ok")));
}

#[test]
fn a_meter_runs_no_loop() {
    assert!(shown(&col![meter(3.0, 0.0..=10.0)]).loops().is_empty());
}

// Avatars.

fn ada() -> PersonName {
    PersonName::new("Ada", "Lovelace")
}

#[test]
fn a_name_has_the_same_color_every_time_and_the_colors_are_spread() {
    assert_eq!(color_of(&ada()), color_of(&PersonName::new("Ada", "Lovelace")));
    let colors: std::collections::HashSet<NamedColor> = (0..60)
        .map(|n| color_of(&PersonName::new(format!("Given{n}"), format!("Family{}", n * 7))))
        .collect();
    assert!(colors.len() >= 8, "{} colors for 60 names", colors.len());
}

#[test]
fn a_names_color_is_pinned_and_comes_from_its_given_and_family_names_alone() {
    // FNV-1a of "Ada", U+0000, "Lovelace" (and so on), taken mod 12: the
    // color of a name does not change from release to release.
    assert_eq!(color_of(&ada()), NamedColor::Yellow);
    assert_eq!(color_of(&PersonName::new("Grace", "Hopper")), NamedColor::Indigo);
    assert_eq!(color_of(&PersonName::new("Alan", "Turing")), NamedColor::Purple);
    assert_eq!(color_of(&PersonName::new("Zo\u{eb}", "Smith")), NamedColor::Green);
    // Mail, which knows no language, and Contacts, which knows one and a
    // nickname, give one person one color; so does a decomposed spelling.
    assert_eq!(color_of(&ada().language("en").nickname("Ada")), color_of(&ada()));
    assert_eq!(
        color_of(&PersonName::new("Zoe\u{308}", "Smith")),
        color_of(&PersonName::new("Zo\u{eb}", "Smith"))
    );
    // The given name and the family name are told apart.
    assert_ne!(
        color_of(&PersonName::new("AdaL", "ovelace")),
        color_of(&PersonName::new("Ada", "Lovelace"))
    );
}

#[test]
fn an_avatar_is_a_circle_of_its_names_color_read_as_an_image_with_its_presence() {
    let tokens = Resolved::built_in();
    let view = col![avatar(&ada(), None), avatar(&ada(), None).presence(crate::Presence::Away)];
    let mut window = shown_in(env(), &view, 80.0, 90.0);
    assert_eq!(place(&window, &[0]).size, Size::new(32.0, 32.0));
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 80, 90);
    let color = format!("label.{}", color_of(&ada()).number());
    // Near the circle's left edge, clear of the initials.
    let edge = pixel(&data, 80, at.left() as u16 + 3, at.top() as u16 + 16);
    assert!(near(edge, token(tokens, &color)), "{edge:?}");
    let found = nodes(&mut window);
    assert_eq!(
        (found[0].node.role(), found[0].node.name()),
        (Some(Role::Image), Some(&Text::data("Ada Lovelace")))
    );
    assert_eq!(found[0].node.description(), None);
    assert_eq!(found[1].node.description(), Some(&Text::message("dukui-presence-away")));
}

#[test]
fn an_avatar_with_a_picture_shows_it_and_a_presence_dot_is_in_its_corner() {
    let tokens = Resolved::built_in();
    let mut solid = Vec::new();
    for _ in 0..(8 * 8) {
        solid.extend_from_slice(&[255, 0, 255, 255]);
    }
    let picture = ImageSource::held(Image::new(8, 8, solid, Alpha::Straight).unwrap());
    let view = col![avatar(&ada(), picture).presence(crate::Presence::Online)];
    let mut window = shown_in(env(), &view, 60.0, 50.0);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 60, 50);
    let middle = pixel(&data, 60, at.left() as u16 + 16, at.top() as u16 + 10);
    assert!(near(middle, [255, 0, 255, 255]), "{middle:?}");
    let dot = pixel(&data, 60, at.right() as u16 - 5, at.bottom() as u16 - 5);
    assert!(near(dot, token(tokens, "ok")), "{dot:?}");
}

#[test]
fn a_stack_overlaps_its_avatars_and_counts_those_it_leaves_out() {
    let people = |count: usize| {
        (0..count).map(|n| avatar(&PersonName::new(format!("Given{n}"), "Family"), None))
    };
    let window = shown(&col![avatar_stack(people(3)), avatar_stack(people(5)).most(2)]);
    // Each next avatar sits 2/3 of a side from the one before.
    assert_eq!(place(&window, &[0]).size, Size::new(32.0 + 21.0 * 2.0, 32.0));
    assert_eq!(place(&window, &[1]).size, Size::new(32.0 + 21.0 * 2.0, 32.0));
    let mut window = shown(&col![avatar_stack(people(2)), avatar_stack(people(5)).most(2)]);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Group));
    assert_eq!(found[0].node.name(), Some(&format::list(["Given0 Family", "Given1 Family"])));
    assert_eq!(found[1].node.name(), Some(&format::list(["Given0 Family", "Given1 Family", "+3"])));
}

#[test]
fn an_avatar_grows_from_its_size_and_is_held_between_16_and_128() {
    let window = shown(&col![
        avatar(&ada(), None).size(48.0),
        avatar(&ada(), None).size(2.0),
        avatar(&ada(), None).size(900.0)
    ]);
    assert_eq!(place(&window, &[0]).width(), 48.0);
    assert_eq!(place(&window, &[1]).width(), 16.0);
    assert_eq!(place(&window, &[2]).width(), 128.0);
}

// Cards and status pages.

#[test]
fn a_card_holds_its_content_in_padding_and_reads_as_a_group() {
    let view = col![card(text(Text::verbatim("Gallery")))];
    let mut window = shown(&view);
    let content = place(&window, &[0, 0]);
    let card = place(&window, &[0]);
    assert_eq!(card.size, Size::new(content.width() + 24.0, content.height() + 24.0));
    assert_eq!(content.origin - card.origin, crate::layout::Vector::new(12.0, 12.0));
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Group));
    assert_eq!(window.node(&[0]).unwrap().state.as_ref().unwrap().focus(), Focus::None);
}

#[test]
fn a_card_with_a_command_is_one_button_and_its_buttons_stay_their_own() {
    let view = col![
        card(row![text(Text::verbatim("Notes")), super::button(Cmd::Save)])
            .on_activate(Cmd::Pin(true))
    ];
    let mut window = shown(&view);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Button));
    assert_eq!(found[0].node.name(), Some(&Text::verbatim("Notes")));
    assert!(found[0].node.actions().contains(&Action::Default));
    assert_eq!(found[0].node.value_parts().len(), 1);
    // A card that shows no text is named by its command.
    let mut blank = shown(&col![card(col![]).on_activate(Cmd::Pin(true))]);
    assert_eq!(nodes(&mut blank)[0].node.name(), Some(&Text::message("note-pin")));
    assert_eq!(window.node(&[0]).unwrap().state.as_ref().unwrap().focus(), Focus::Stop);
    // A press on the text is the card's; a press on the button is its own.
    assert_eq!(click(&mut window, &[0, 0, 0]), [Cmd::Pin(true)]);
    assert_eq!(click(&mut window, &[0, 0, 1]), [Cmd::Save]);
}

#[test]
fn a_card_takes_enter_and_a_command_that_cannot_run_makes_it_dim_and_still() {
    let mut window = shown(&col![card(text(Text::verbatim("Notes"))).on_activate(Cmd::Pin(true))]);
    assert_eq!(sent::<Cmd>(&mut window, &named_key(Named::Enter)), [Cmd::Pin(true)]);
    let mut locked =
        shown(&col![card(text(Text::verbatim("Locked"))).on_activate(Cmd::Locked(false))]);
    assert!(sent::<Cmd>(&mut locked, &named_key(Named::Enter)).is_empty());
    let found = nodes(&mut locked);
    assert_eq!(found[0].node.disabled_reason(), Some(&Text::verbatim("The note is locked")));
    assert_eq!(locked.node(&[0]).unwrap().state.as_ref().unwrap().focus(), Focus::None);
}

#[test]
fn a_card_is_drawn_in_the_pane_color_with_a_border() {
    let tokens = Resolved::built_in();
    let view = col![card(text(Text::verbatim("Gallery")))];
    let mut window = shown_in(env(), &view, 120.0, 80.0);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 120, 80);
    let ground = pixel(&data, 120, at.right() as u16 - 6, at.top() as u16 + 6);
    assert!(near(ground, token(tokens, "pane")), "{ground:?}");
    let edge = pixel(&data, 120, at.left() as u16 + 40, at.top() as u16);
    assert!(near(edge, token(tokens, "border")) || edge != ground, "{edge:?}");
}

#[test]
fn a_card_s_picture_is_as_wide_as_the_card_and_its_content_is_under_it() {
    let scene = canvas::<Cmd>(|painter: &mut Painter<'_>, view| {
        painter.fill(&Rect::new(Point::new(0.0, 0.0), view.size()), Color::hex("#FF0000"));
    });
    let scene = scene.height(Length::Fixed(40.0));
    let view = col![card(text(Text::verbatim("Best"))).picture(scene).width(Length::Fixed(90.0))];
    let mut window = shown_in(env(), &view, 120.0, 90.0);
    let (whole, words, picture) =
        (place(&window, &[0]), place(&window, &[0, 0]), place(&window, &[0, 1]));
    assert_eq!((picture.left(), picture.top()), (whole.left(), whole.top()));
    assert_eq!(picture.size, Size::new(90.0, 40.0));
    assert!(words.top() > picture.bottom() && words.bottom() < whole.bottom(), "{words:?}");
    let data = pixels(&mut window, 120, 90);
    let inside = pixel(&data, 120, whole.left() as u16 + 45, whole.top() as u16 + 20);
    assert_eq!(inside, [0xff, 0, 0, 0xff]);
    let corner = pixel(&data, 120, whole.left() as u16, whole.top() as u16);
    assert_ne!(inside, corner, "the picture has the card's corners");
}

#[test]
fn what_fills_a_card_with_a_picture_fills_what_the_picture_leaves() {
    let scene = canvas::<Cmd>(|_: &mut Painter<'_>, _| {}).height(Length::Fixed(40.0));
    let words = text(Text::verbatim("Best")).height(Length::Fill);
    let sized = card(words).picture(scene).width(Length::Fixed(90.0)).height(Length::Fixed(80.0));
    let window = shown_in(env(), &col![sized], 120.0, 90.0);
    let (whole, words) = (place(&window, &[0]), place(&window, &[0, 0]));
    assert_eq!(whole.height(), 80.0);
    assert_eq!((words.top(), words.bottom()), (whole.top() + 47.0, whole.bottom() - 9.0));
}

#[test]
fn a_card_over_a_scene_shows_a_little_of_it_unless_the_person_wants_less_transparency() {
    let view = || {
        let scene = canvas::<Cmd>(|painter: &mut Painter<'_>, view| {
            painter.fill(&Rect::new(Point::new(0.0, 0.0), view.size()), Color::hex("#FF0000"));
        });
        crate::stack![
            scene.describe(Text::verbatim("A scene")),
            card(text(Text::verbatim("Best"))).over_scene()
        ]
    };
    let inside = |env: Env| {
        let mut window = shown_in(env, &view(), 120.0, 80.0);
        let at = place(&window, &[1]);
        pixel(&pixels(&mut window, 120, 80), 120, at.right() as u16 - 6, at.top() as u16 + 6)
    };
    let mut solid = env();
    solid.reduce_transparency = true;
    assert_ne!(inside(env()), inside(solid));
}

/// The room `.padding(..)` gives is inside the card's edge, so its ground
/// goes under it, and nothing of the plate is left outside its corners.
#[test]
fn a_card_s_ground_goes_under_its_padding_and_ends_at_its_corners() {
    let view = || {
        let scene = canvas::<Cmd>(|painter: &mut Painter<'_>, view| {
            painter.fill(&Rect::new(Point::new(0.0, 0.0), view.size()), Color::hex("#FF0000"));
        });
        let plate = card(text(Text::verbatim("Best"))).over_scene().padding(10.0);
        crate::stack![scene.describe(Text::verbatim("A scene")), plate]
    };
    let mut window = shown_in(env(), &view(), 160.0, 100.0);
    let (whole, words) = (place(&window, &[1]), place(&window, &[1, 0]));
    assert_eq!(words.left() - whole.left(), 22.0, "the card's own padding and that added");
    let data = pixels(&mut window, 160, 100);
    let at = |left: f64, top: f64| pixel(&data, 160, left as u16, top as u16);
    let near = |one: [u8; 4], two: [u8; 4]| one[0].abs_diff(two[0]) <= 6;
    let ground = at(whole.left() + 16.0, whole.center().y);
    let padding = at(whole.left() + 5.0, whole.center().y);
    assert!(near(padding, ground), "{padding:?} {ground:?}");
    // Of a square corner's pixel, the shadow leaves almost all of the scene.
    let corner = at(whole.left() - 1.0, whole.top() - 1.0);
    let beside = at(whole.left() - 1.0, whole.top() - 3.0);
    assert!(near(corner, beside), "{corner:?} {beside:?}");
}

#[test]
fn a_status_page_fills_its_room_and_centers_its_message_under_a_heading() {
    let view = status_page::<Cmd>("document-save", Text::verbatim("Nothing here yet"))
        .description(Text::verbatim("Notes you make show up here."))
        .command(Cmd::Save)
        .command(Cmd::Pin(true));
    let mut window = shown_in(env(), &view.into_element(), 300.0, 200.0);
    assert_eq!(place(&window, &[]).size, Size::new(300.0, 200.0));
    let (words, icon) = (place(&window, &[0]), place(&window, &[1]));
    let middle = (icon.top() + words.bottom()) / 2.0;
    assert!((words.center().x - 150.0).abs() <= 1.0 && (middle - 100.0).abs() <= 1.0);
    assert_eq!((icon.center().x, icon.size), (150.0, Size::new(38.0, 38.0)));
    assert_eq!(words.top() - icon.bottom(), 8.0, "the icon is over the words");
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Group));
    let heading = found
        .iter()
        .flat_map(|node| node.children.iter())
        .find(|node| node.node.role() == Some(Role::Heading));
    assert!(heading.is_some(), "a heading in the page");
    // The page's buttons are its own, side by side.
    let (save, pin) = (place(&window, &[0, 2, 0]), place(&window, &[0, 2, 1]));
    assert!(save.right() < pin.left() && (save.top() - pin.top()).abs() < 0.5, "{save:?} {pin:?}");
    assert_eq!(click(&mut window, &[0, 2, 0]), [Cmd::Save]);
    assert_eq!(click(&mut window, &[0, 2, 1]), [Cmd::Pin(true)]);
}

#[test]
fn a_status_page_leaves_its_icon_out_where_the_room_is_low() {
    let view = || {
        let page = status_page::<Cmd>("document-save", Text::verbatim("Nothing here yet"));
        page.command(Cmd::Save).into_element()
    };
    for (height, has_icon) in [(200.0, true), (120.0, true), (90.0, false), (60.0, false)] {
        let window = shown_in(env(), &view(), 300.0, height);
        assert_eq!(window.node(&[1]).unwrap().laid.placed, has_icon, "in {height} px");
        let words = place(&window, &[0]);
        assert!(words.top() >= 0.0 && words.bottom() <= height, "{words:?} in {height} px");
    }
}

// Key caps.

#[test]
fn a_shortcut_is_cut_into_its_modifiers_and_its_key() {
    let parts = shortcut_parts("Ctrl+Shift+s").unwrap();
    assert_eq!(parts.iter().map(ShortcutPart::cap).collect::<Vec<_>>(), ["Ctrl", "Shift", "S"]);
    assert_eq!(
        parts.iter().map(ShortcutPart::spoken).collect::<Vec<_>>(),
        ["Control", "Shift", "S"]
    );
    assert_eq!(shortcut_parts("Ctrl++").unwrap().last(), Some(&ShortcutPart::Key("+".to_owned())));
    assert_eq!(shortcut_parts("Hyper+X"), None);
}

#[test]
fn key_caps_grow_with_the_keys_and_are_read_as_one_label_with_the_keys_spoken() {
    let mut window =
        shown(&col![keys_label("S"), keys_label("Ctrl+S"), keys_label("Ctrl+Shift+S")]);
    let widths: Vec<f64> = (0..3).map(|n| place(&window, &[n]).width()).collect();
    assert!(widths[0] < widths[1] && widths[1] < widths[2], "{widths:?}");
    let height = place(&window, &[0]).height();
    assert!(place(&window, &[0]).width() >= height, "a cap is at least square");
    let found = nodes(&mut window);
    assert!(found.iter().all(|node| node.node.role() == Some(Role::Label)));
    assert_eq!(found[2].node.name(), Some(&Text::data("Control+Shift+S")));
}

#[test]
fn a_cap_is_drawn_in_the_pane_color_with_its_text_over_it() {
    let tokens = Resolved::built_in();
    let mut window = shown_in(env(), &col![keys_label("Ctrl+S")], 100.0, 40.0);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 100, 40);
    let corner = pixel(&data, 100, at.left() as u16 + 3, at.top() as u16 + 2);
    assert!(near(corner, token(tokens, "pane")), "{corner:?}");
    let ink = (0..at.width() as u16).any(|x| {
        (0..at.height() as u16)
            .any(|y| pixel(&data, 100, at.left() as u16 + x, at.top() as u16 + y)[0] > 180)
    });
    assert!(ink, "the letters are in the text color");
}

// The calendar.

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Day {
    Show(Date),
}

impl Commands for Day {
    fn id(&self) -> &'static str {
        "clock.show-day"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl SetsValue<Date> for Day {
    fn with_value(self, value: Date) -> Day {
        Day::Show(value)
    }
}

type Days = crate::element::Element<Day>;

fn today_is(text: &str) {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    begin_batch(instant(text));
}

fn clock(chosen: Date) -> Days {
    col![calendar(chosen, Day::Show)].into_element()
}

fn shown_days(element: &Days, width: f64, height: f64) -> WindowTree {
    let mut window = WindowTree::new(env());
    window.show(&element.node);
    window.layout(Size::new(width, height));
    window
}

#[test]
fn a_month_begins_in_the_week_of_its_first_day_and_has_as_many_rows_as_it_takes() {
    let dec = Month::new(date(2026, 12, 9), Weekday::Monday);
    assert_eq!((dec.start, dec.rows), (date(2026, 11, 30), 5));
    let sunday_first = Month::new(date(2026, 12, 9), Weekday::Sunday);
    assert_eq!((sunday_first.start, sunday_first.rows), (date(2026, 11, 29), 5));
    // February 2026 starts on a Sunday and has 28 days.
    assert_eq!(Month::new(date(2026, 2, 3), Weekday::Sunday).rows, 4);
    assert_eq!(Month::new(date(2026, 2, 3), Weekday::Monday).rows, 5);
    // A long month that starts late takes six weeks.
    assert_eq!(Month::new(date(2026, 8, 1), Weekday::Monday).rows, 6);
    assert_eq!(nth_weekday(Weekday::Sunday, 1), Weekday::Monday);
    assert_eq!(nth_weekday(Weekday::Monday, 6), Weekday::Sunday);
}

#[test]
fn a_calendar_is_seven_cells_wide_and_as_tall_as_its_weeks() {
    today_is("2026-12-09T12:00:00Z");
    let window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let rows =
        Month::new(date(2026, 12, 9), crate::time::settings::time_settings().first_day()).rows;
    assert_eq!(place(&window, &[0]).size, Size::new(210.0, 30.0 + 22.0 + 26.0 * rows as f64));
}

#[test]
fn a_press_on_a_day_sends_the_command_for_it() {
    today_is("2026-12-09T12:00:00Z");
    let mut window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let at = place(&window, &[0]);
    let month = Month::new(date(2026, 12, 9), crate::time::settings::time_settings().first_day());
    let index = (0..month.rows * 7).find(|&n| month.day(n) == date(2026, 12, 15)).unwrap();
    let (row_at, column) = (index / 7, index % 7);
    let target = Point::new(
        at.left() + column as f64 * 30.0 + 15.0,
        at.top() + 30.0 + 22.0 + row_at as f64 * 26.0 + 13.0,
    );
    window.event(&pointer(PointerPhase::Move, target));
    let down = window.event(&pointer(PointerPhase::Down, target));
    let sent: Vec<Day> = down
        .sent
        .iter()
        .filter_map(|(_, act)| act.command.as_any().downcast_ref::<Day>().cloned())
        .collect();
    assert_eq!(sent, [Day::Show(date(2026, 12, 15))]);
}

#[test]
fn the_keys_move_by_day_week_and_month_and_follow_the_direction() {
    today_is("2026-12-09T12:00:00Z");
    let mut window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let moved = |window: &mut WindowTree, named| sent::<Day>(window, &named_key(named));
    assert_eq!(moved(&mut window, Named::Right), [Day::Show(date(2026, 12, 10))]);
    assert_eq!(moved(&mut window, Named::Left), [Day::Show(date(2026, 12, 8))]);
    assert_eq!(moved(&mut window, Named::Up), [Day::Show(date(2026, 12, 2))]);
    assert_eq!(moved(&mut window, Named::Down), [Day::Show(date(2026, 12, 16))]);
    assert_eq!(moved(&mut window, Named::PageDown), [Day::Show(date(2027, 1, 9))]);
    assert_eq!(moved(&mut window, Named::PageUp), [Day::Show(date(2026, 11, 9))]);
    // Home and End go to the ends of the week, from the first day the
    // person's settings name.
    let week = date(2026, 12, 9).start_of_week(crate::time::settings::time_settings().first_day());
    assert_eq!(moved(&mut window, Named::Home), [Day::Show(week)]);
    assert_eq!(moved(&mut window, Named::End), [Day::Show(week.plus_days(6))]);
    assert!(moved(&mut window, Named::Escape).is_empty());
    let right_to_left =
        super::golden::env(crate::style::Scheme::Dark, 1.0, Direction::RightToLeft, 1.0);
    let mut mirrored = WindowTree::new(right_to_left);
    mirrored.show(&clock(date(2026, 12, 9)).node);
    mirrored.layout(Size::new(300.0, 300.0));
    assert_eq!(moved(&mut mirrored, Named::Left), [Day::Show(date(2026, 12, 10))]);
}

#[test]
fn the_screen_reader_gets_the_month_and_the_chosen_day_and_may_move_by_a_day() {
    today_is("2026-12-09T12:00:00Z");
    let mut window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let found = nodes(&mut window);
    assert_eq!(found[0].node.role(), Some(Role::Grid));
    assert_eq!(found[0].node.name(), Some(&format::month_year(date(2026, 12, 9))));
    assert_eq!(
        found[0].node.value_text(),
        Some(&format::date(date(2026, 12, 9), format::DateStyle::Full))
    );
    assert_eq!(
        sent::<Day>(&mut window, &Event::Action(Action::Increment)),
        [Day::Show(date(2026, 12, 10))]
    );
    assert_eq!(
        sent::<Day>(&mut window, &Event::Action(Action::Decrement)),
        [Day::Show(date(2026, 12, 8))]
    );
}

/// The commands of group `G` in `dispatched`.
fn commands_of<G: Commands>(dispatched: &crate::window_tree::Dispatched) -> Vec<G> {
    dispatched
        .sent
        .iter()
        .filter_map(|(_, act)| act.command.as_any().downcast_ref::<G>().cloned())
        .collect()
}

/// The reader's number of `node`, as AccessKit names it.
fn reader_id(node: &crate::window_tree::access::AccessNode) -> accesskit::NodeId {
    accesskit::NodeId(u64::from(node.id))
}

#[test]
fn each_day_is_a_grid_cell_the_reader_reads_by_its_date_and_chooses_by_its_default_action() {
    today_is("2026-12-09T12:00:00Z");
    let mut window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let at = place(&window, &[0]);
    let found = nodes(&mut window);
    let grid = &found[0];
    let month = Month::new(date(2026, 12, 9), crate::time::settings::time_settings().first_day());
    assert_eq!(grid.children.len(), month.rows * 7);
    assert!(grid.children.iter().all(|cell| cell.node.role() == Some(Role::GridCell)));
    let index = (0..month.rows * 7).find(|&n| month.day(n) == date(2026, 12, 15)).unwrap();
    let fifteenth = &grid.children[index];
    assert_eq!(
        fifteenth.node.name(),
        Some(&format::date(date(2026, 12, 15), format::DateStyle::Full))
    );
    let (row_at, column) = (index / 7, index % 7);
    assert_eq!(
        fifteenth.bounds,
        Rect::new(
            Point::new(at.left() + column as f64 * 30.0, at.top() + 52.0 + row_at as f64 * 26.0),
            Size::new(30.0, 26.0)
        )
    );
    let chosen: Vec<_> =
        grid.children.iter().filter(|cell| cell.node.has_state(State::Selected)).collect();
    assert_eq!(chosen.len(), 1);
    assert_eq!(
        chosen[0].node.name(),
        Some(&format::date(date(2026, 12, 9), format::DateStyle::Full))
    );
    window.access("Clock");
    let pressed = window.act(reader_id(fifteenth), Action::Default);
    assert_eq!(commands_of::<Day>(&pressed), [Day::Show(date(2026, 12, 15))]);
    // A cell keeps its number while the month shows.
    let id = fifteenth.id;
    window.show(&clock(date(2026, 12, 10)).node);
    window.layout(Size::new(300.0, 300.0));
    assert_eq!(nodes(&mut window)[0].children[index].id, id);
}

#[test]
fn right_to_left_the_first_column_and_the_back_chevron_are_at_the_right() {
    today_is("2026-12-09T12:00:00Z");
    let right_to_left =
        super::golden::env(crate::style::Scheme::Dark, 1.0, Direction::RightToLeft, 1.0);
    let mut window = WindowTree::new(right_to_left);
    window.show(&clock(date(2026, 12, 9)).node);
    window.layout(Size::new(300.0, 300.0));
    let at = place(&window, &[0]);
    let press = |window: &mut WindowTree, target: Point| {
        window.event(&pointer(PointerPhase::Move, target));
        commands_of::<Day>(&window.event(&pointer(PointerPhase::Down, target)))
    };
    // The grid's first day is in the first column, at the right.
    let month = Month::new(date(2026, 12, 9), crate::time::settings::time_settings().first_day());
    let first = Point::new(at.right() - 15.0, at.top() + 52.0 + 13.0);
    assert_eq!(press(&mut window, first), [Day::Show(month.day(0))]);
    // The chevron at the right goes back a month, the one at the left ahead.
    let back = Point::new(at.right() - 15.0, at.top() + 15.0);
    assert_eq!(press(&mut window, back), [Day::Show(date(2026, 11, 9))]);
    let ahead = Point::new(at.left() + 15.0, at.top() + 15.0);
    assert_eq!(press(&mut window, ahead), [Day::Show(date(2027, 1, 9))]);
}

#[test]
fn weeks_start_on_the_first_day_the_person_chose() {
    today_is("2026-12-09T12:00:00Z");
    crate::time::settings::set_first_day_for_test(Weekday::Sunday);
    let mut window = shown_days(&clock(date(2026, 12, 9)), 300.0, 300.0);
    let found = nodes(&mut window);
    // December 2026 begins on a Tuesday: the grid begins on Sunday the 29th.
    assert_eq!(
        found[0].children[0].node.name(),
        Some(&format::date(date(2026, 11, 29), format::DateStyle::Full))
    );
}

#[test]
fn today_is_the_day_in_the_persons_zone() {
    let draw = |text: &str, zone: TimeZone| {
        forget_batches();
        set_zone_for_test(zone);
        begin_batch(instant(text));
        let mut window = shown_days(&clock(date(2026, 12, 1)), 220.0, 230.0);
        pixels(&mut window, 220, 230)
    };
    let helsinki = TimeZone::named("Europe/Helsinki").expect("a zone");
    // At 23:30 in UTC on the ninth it is already the tenth in Helsinki.
    let late = draw("2026-12-09T23:30:00Z", helsinki);
    assert_eq!(late, draw("2026-12-10T12:00:00Z", TimeZone::UTC));
    assert_ne!(late, draw("2026-12-09T23:30:00Z", TimeZone::UTC));
}

#[test]
fn the_marked_days_kept_are_those_the_month_can_show_however_many_are_given() {
    let chosen = date(2026, 12, 9);
    let years = (1..5000).map(|n| chosen.plus_days(-400 - n));
    let marked = calendar::<Day, Day>(chosen, Day::Show).marked(years.chain([
        date(2026, 12, 20),
        date(2026, 11, 30),
        date(2027, 3, 1),
    ]));
    assert_eq!(marked.marked_days(), [date(2026, 11, 30), date(2026, 12, 20)]);
}

#[test]
fn today_is_marked_and_the_mark_moves_when_the_view_is_built_on_another_day() {
    let draw = |today: &str, marks: &[Date]| {
        today_is(today);
        let element: Days =
            col![calendar(date(2026, 12, 1), Day::Show).marked(marks.iter().copied())]
                .into_element();
        let mut window = shown_days(&element, 220.0, 230.0);
        pixels(&mut window, 220, 230)
    };
    let on_the_ninth = draw("2026-12-09T12:00:00Z", &[]);
    let on_the_tenth = draw("2026-12-10T12:00:00Z", &[]);
    assert_ne!(on_the_ninth, on_the_tenth, "the ring moved");
    // A day in another month marks nothing in this one.
    assert_eq!(draw("2027-03-09T12:00:00Z", &[]), draw("2027-03-10T12:00:00Z", &[]));
    // A marked day has a dot.
    assert_ne!(on_the_ninth, draw("2026-12-09T12:00:00Z", &[date(2026, 12, 20)]));
    assert_eq!(
        draw("2026-12-09T12:00:00Z", &[date(2026, 12, 20), date(2026, 12, 20)]),
        draw("2026-12-09T12:00:00Z", &[date(2026, 12, 20)])
    );
}

#[test]
fn a_filled_tile_that_is_today_has_a_line_under_its_number() {
    today_is("2026-12-09T12:00:00Z");
    crate::time::settings::set_first_day_for_test(Weekday::Sunday);
    let done = [date(2026, 12, 8), date(2026, 12, 9)];
    let month = calendar(date(2026, 12, 1), Day::Show).marked(done).tiles();
    let element: Days = col![month].into_element();
    let mut window = shown_days(&element, 340.0, 300.0);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 340, 300);
    // Under the number of the tile in `column` of the second week.
    let under = |column: f64| {
        let (x, y) = (at.left() + (column + 0.5) * 47.0, at.top() + 66.0 + 2.0 * 42.0 - 10.0);
        pixel(&data, 340, x as u16, y as u16)
    };
    let line = token(Resolved::built_in(), "button.prominent.text");
    assert!(near(under(3.0), line), "today, the ninth: {:?}", under(3.0));
    assert!(!near(under(2.0), line), "the day before");
}

#[test]
fn tiles_are_pressed_where_they_are_and_the_chevrons_are_at_the_end() {
    today_is("2026-12-09T12:00:00Z");
    crate::time::settings::set_first_day_for_test(Weekday::Sunday);
    let element: Days = col![calendar(date(2026, 12, 9), Day::Show).tiles()].into_element();
    let mut window = shown_days(&element, 340.0, 300.0);
    let at = place(&window, &[0]);
    let mut press = |x: f64, y: f64| {
        let target = Point::new(at.left() + x, at.top() + y);
        window.event(&pointer(PointerPhase::Move, target));
        commands_of::<Day>(&window.event(&pointer(PointerPhase::Down, target)))
    };
    // December 2026 begins on a Tuesday, the third day of the week.
    assert_eq!(press(2.5 * 47.0, 66.0 + 21.0), [Day::Show(date(2026, 12, 1))]);
    assert_eq!(press(6.5 * 47.0, 66.0 + 4.5 * 42.0), [Day::Show(date(2027, 1, 2))]);
    let end = 7.0 * 47.0;
    assert_eq!(press(end - 45.0, 20.0), [Day::Show(date(2026, 11, 9))]);
    assert_eq!(press(end - 15.0, 20.0), [Day::Show(date(2027, 1, 9))]);
}

// Placeholders.

#[test]
fn a_placeholder_keeps_the_size_and_the_place_of_what_it_stands_for() {
    let sample = || {
        col![
            text(Text::verbatim("A long enough title")),
            swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))
        ]
    };
    let real = shown(&sample());
    let loading = shown(&sample().placeholder_while(true));
    assert_eq!(place(&real, &[]).size, place(&loading, &[]).size);
    let kept =
        shown(&col![text(Text::verbatim("x")).width(Length::Fixed(100.0)).placeholder_while(true)]);
    assert_eq!(place(&kept, &[0]).width(), 100.0);
}

#[test]
fn a_placeholder_is_one_busy_loading_node_and_its_controls_cannot_be_pressed() {
    let view = |loading: bool| {
        col![
            row![text(Text::verbatim("Notes")), super::button(Cmd::Save)]
                .placeholder_while(loading)
        ]
    };
    let mut window = shown(&view(true));
    let found = nodes(&mut window);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].node.name(), Some(&Text::message("dukui-loading")));
    assert!(found[0].node.has_state(State::Busy));
    assert!(found[0].children.is_empty());
    // Where the button is once loaded.
    let button = place(&shown(&view(false)), &[0, 0, 1]).center();
    window.event(&pointer(PointerPhase::Move, button));
    let down = window.event(&pointer(PointerPhase::Down, button));
    let up = window.event(&pointer(PointerPhase::Up, button));
    assert!(down.sent.is_empty() && up.sent.is_empty());
    // Loaded: the same window, now with its own nodes and a working button.
    let mut loaded = shown(&view(false));
    assert!(
        nodes(&mut loaded)
            .iter()
            .all(|node| node.node.name() != Some(&Text::message("dukui-loading")))
    );
    assert_eq!(click(&mut loaded, &[0, 0, 1]), [Cmd::Save]);
}

#[test]
fn a_control_that_starts_to_load_loses_the_focus_and_its_keys() {
    let view = |loading: bool| {
        col![
            row![text(Text::verbatim("Notes")), super::button(Cmd::Save)]
                .placeholder_while(loading)
        ]
    };
    let mut window = shown(&view(false));
    window.focus_first();
    assert_eq!(window.focus(), Some(&[0, 0, 1][..]));
    let serial = window.focused_serial().unwrap();
    window.show(&view(true).node);
    window.layout(Size::new(300.0, 200.0));
    window.refocus();
    assert_eq!(window.focus(), None);
    assert!(window.chain_of_serial(serial).is_empty());
    assert!(window.path_of_serial(serial).is_none());
    assert!(window.deliver_focused(&named_key(Named::Enter)).sent.is_empty());
    assert!(window.deliver_focused(&Event::Text("s".into())).sent.is_empty());
}

#[test]
fn a_placeholder_draws_soft_bars_for_text_and_blocks_for_the_rest_and_pulses() {
    let tokens = Resolved::built_in();
    let view = col![
        text(Text::verbatim("A line of words here")),
        swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))
    ]
    .placeholder_while(true);
    let real = col![
        text(Text::verbatim("A line of words here")),
        swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))
    ];
    let shape = shown_in(env(), &real, 200.0, 60.0);
    let (line, dot) = (place(&shape, &[0]), place(&shape, &[1]));
    let mut window = shown_in(env(), &view, 200.0, 60.0);
    let data = pixels(&mut window, 200, 60);
    let bar = pixel(&data, 200, line.left() as u16 + 10, (line.top() + line.height() / 2.0) as u16);
    assert!(near(bar, token(tokens, "placeholder")), "{bar:?}");
    let block = pixel(&data, 200, dot.center().x as u16, dot.center().y as u16);
    assert!(near(block, token(tokens, "placeholder")), "{block:?}");
    let loops = window.loops();
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].property, Property::Opacity);
    assert!(loops[0].to < loops[0].from && !loops[0].period.is_zero());
    // Nothing pulses once loaded.
    assert!(shown(&col![text(Text::verbatim("x")).placeholder_while(false)]).loops().is_empty());
    // While the person reduces motion the pulse holds still on its first
    // frame, the bars at full strength, and a busy bar beside it, which
    // shows work going on, still sweeps.
    let still = || {
        let mut still = env();
        still.reduce_motion = true;
        still
    };
    let mut reduced = shown_in(still(), &view, 200.0, 60.0);
    assert!(reduced.loops().is_empty());
    let busy = shown_in(still(), &col![super::progress::busy()], 200.0, 60.0).loops();
    assert_eq!(busy.len(), 1);
    assert_eq!(busy[0].property, Property::X);
    let data = pixels(&mut reduced, 200, 60);
    let bar = pixel(&data, 200, line.left() as u16 + 10, (line.top() + line.height() / 2.0) as u16);
    assert!(near(bar, token(tokens, "placeholder")), "{bar:?}");
}

#[test]
fn a_placeholder_right_to_left_draws_each_block_where_its_leaf_is() {
    let tokens = Resolved::built_in();
    let right_to_left = || {
        let mut right_to_left = env();
        right_to_left.direction = Direction::RightToLeft;
        right_to_left
    };
    let sample = || {
        row![
            text(Text::verbatim("Words")).width(Length::Fixed(80.0)),
            swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))
        ]
        .width(Length::Fixed(300.0))
    };
    let real = shown_in(right_to_left(), &col![sample()], 300.0, 60.0);
    let (words, dot) = (place(&real, &[0, 0]), place(&real, &[0, 1]));
    assert!(dot.right() <= words.left(), "the row starts at the right: {words:?} {dot:?}");
    let mut window =
        shown_in(right_to_left(), &col![sample().placeholder_while(true)], 300.0, 60.0);
    let data = pixels(&mut window, 300, 60);
    let soft = token(tokens, "placeholder");
    let middle = |rect: Rect| (rect.center().x as u16, rect.center().y as u16);
    let (x, y) = middle(dot);
    assert!(near(pixel(&data, 300, x, y), soft), "the swatch's block is where the swatch is");
    let (x, y) = (words.right() as u16 - 6, (words.top() + words.height() / 2.0) as u16);
    assert!(near(pixel(&data, 300, x, y), soft), "the bar starts at the text's right edge");
    let (x, y) = (300 - middle(dot).0, middle(dot).1);
    assert!(!near(pixel(&data, 300, x, y), soft), "nothing is drawn mirrored");
}

#[test]
fn a_texts_placeholder_has_a_bar_for_each_line_in_the_texts_own_style() {
    let tokens = Resolved::built_in();
    let title = || col![text(Text::verbatim("Title")).display().width(Length::Fixed(120.0))];
    let line = place(&shown_in(env(), &title(), 200.0, 120.0), &[0]);
    let mut window = shown_in(env(), &title().placeholder_while(true), 200.0, 120.0);
    let data = pixels(&mut window, 200, 120);
    let middle = (line.left() as u16 + 10, line.center().y as u16);
    assert!(
        near(pixel(&data, 200, middle.0, middle.1), token(tokens, "placeholder")),
        "one bar through the middle of a display text's one line"
    );
}

#[test]
fn a_placeholder_in_high_contrast_is_outlined_in_the_text_color() {
    let contrast =
        || super::golden::env(crate::style::Scheme::HighContrast, 1.0, Direction::LeftToRight, 1.0);
    let tokens = contrast().tokens().clone();
    let view = || col![swatch(Color::hex("#3FA34D"), Text::verbatim("Work"))];
    let dot = place(&shown_in(contrast(), &view(), 100.0, 60.0), &[0]);
    let mut window = shown_in(contrast(), &view().placeholder_while(true), 100.0, 60.0);
    let data = pixels(&mut window, 100, 60);
    let edge = pixel(&data, 100, dot.center().x as u16, dot.top() as u16);
    assert!(near(edge, token(&tokens, "text")), "{edge:?}");
    assert!(!near(token(&tokens, "placeholder"), token(&tokens, "text")));
}

#[test]
fn a_loaded_placeholder_wrapper_draws_its_content_as_it_is() {
    let plain = col![text(Text::verbatim("Notes"))];
    let wrapped = col![text(Text::verbatim("Notes")).placeholder_while(false)];
    let (mut one, mut two) =
        (shown_in(env(), &plain, 80.0, 30.0), shown_in(env(), &wrapped, 80.0, 30.0));
    assert_eq!(pixels(&mut one, 80, 30), pixels(&mut two, 80, 30));
}

#[test]
fn rows_of_placeholder_are_a_rows_height_and_never_more_than_fill_the_view() {
    let rows = |count| super::placeholder::rows::<Cmd>(count);
    let tall = shown_in(env(), &col![rows(3)], 200.0, 400.0);
    let one = place(&tall, &[0]).height() / 3.0;
    assert!(one > 0.0);
    let short = shown_in(env(), &col![rows(10)], 200.0, one * 2.5);
    assert_eq!(place(&short, &[0]).height(), one * 2.0);
    let mut window = shown_in(env(), &col![rows(3)], 200.0, 400.0);
    assert_eq!(nodes(&mut window)[0].node.name(), Some(&Text::message("dukui-loading")));
}

// The canvas.

fn blank() -> canvas::Canvas<Cmd> {
    canvas(|_, _| {}).describe(Text::verbatim("A drawing"))
}

fn canvas_window(view: canvas::Canvas<Cmd>) -> WindowTree {
    shown_in(
        env(),
        &col![view.width(Length::Fixed(100.0)).height(Length::Fixed(60.0))],
        200.0,
        100.0,
    )
}

#[test]
fn a_canvas_draws_with_its_own_origin_and_its_own_size_and_nothing_outside_it() {
    let view = canvas::<Cmd>(|painter: &mut Painter<'_>, view| {
        assert_eq!(view.size(), Size::new(100.0, 60.0));
        painter
            .fill(&Rect::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0)), Color::hex("#FF0000"));
        painter.fill(
            &Rect::new(Point::new(90.0, 50.0), Size::new(500.0, 500.0)),
            Color::hex("#0000FF"),
        );
    })
    .describe(Text::verbatim("Two squares"));
    let mut window = canvas_window(view);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 200, 100);
    let (x, y) = (at.left() as u16, at.top() as u16);
    assert!(near(pixel(&data, 200, x + 5, y + 5), [255, 0, 0, 255]));
    assert!(near(pixel(&data, 200, x + 95, y + 55), [0, 0, 255, 255]));
    assert!(!near(pixel(&data, 200, x + 105, y + 55), [0, 0, 255, 255]), "clipped to its place");
}

#[test]
fn a_canvas_knows_the_scheme_it_shows_in() {
    for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
        let told = Rc::new(Cell::new(None));
        let tell = told.clone();
        let view = canvas::<Cmd>(move |_, view| tell.set(Some(view.scheme())))
            .describe(Text::verbatim("A drawing"));
        let mut shown_with = env();
        shown_with.scheme = scheme;
        let mut window = shown_in(shown_with, &col![view], 100.0, 60.0);
        pixels(&mut window, 100, 60);
        assert_eq!(told.get(), Some(scheme));
    }
}

#[test]
fn a_canvas_with_a_description_is_an_image_and_one_with_nodes_is_a_group_of_them() {
    let described = nodes(&mut canvas_window(blank()));
    assert_eq!(
        (described[0].node.role(), described[0].node.name()),
        (Some(Role::Image), Some(&Text::verbatim("A drawing")))
    );
    let chart = || {
        canvas::<Cmd>(|_, _| {}).accessible([
            CanvasNode::new(Rect::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0)), Role::Button)
                .name(Text::verbatim("March"))
                .command(Cmd::Save),
            CanvasNode::new(Rect::new(Point::new(10.0, 0.0), Size::new(10.0, 20.0)), Role::Slider)
                .name(Text::verbatim("April"))
                .value(4.0, 0.0..=10.0)
                .value_text(Text::verbatim("4 downloads"))
                .states([State::Selected])
                .actions([(Action::Increment, Cmd::Pin(true))])
                .children([CanvasNode::new(
                    Rect::new(Point::new(10.0, 0.0), Size::new(10.0, 5.0)),
                    Role::Label,
                )
                .name(Text::verbatim("Peak"))]),
        ])
    };
    let mut window = canvas_window(chart());
    let at = place(&window, &[0]);
    let found = nodes(&mut window);
    let group = &found[0];
    assert_eq!(group.node.role(), Some(Role::Group));
    let [march, april] = &group.children[..] else { panic!("{} parts", group.children.len()) };
    assert_eq!(march.node.role(), Some(Role::Button));
    assert_eq!(march.node.name(), Some(&Text::verbatim("March")));
    assert_eq!(march.bounds, Rect::new(at.origin, Size::new(10.0, 10.0)));
    assert_eq!(march.node.actions(), [Action::Default]);
    assert_eq!(april.node.value(), Some((4.0, 0.0..=10.0)));
    assert_eq!(april.node.value_text(), Some(&Text::verbatim("4 downloads")));
    assert!(april.node.has_state(State::Selected));
    assert_eq!(april.bounds.origin, Point::new(at.left() + 10.0, at.top()));
    assert_eq!(april.children[0].node.name(), Some(&Text::verbatim("Peak")));
    // The reader's actions on a part send the part's commands.
    window.access("Chart");
    assert_eq!(commands_of::<Cmd>(&window.act(reader_id(march), Action::Default)), [Cmd::Save]);
    let raised = window.act(reader_id(april), Action::Increment);
    assert_eq!(commands_of::<Cmd>(&raised), [Cmd::Pin(true)]);
    assert!(window.act(reader_id(april), Action::Default).sent.is_empty(), "offered none");
    // Drawn again, the parts keep their numbers.
    let ids = [march.id, april.id, april.children[0].id];
    window.show(&col![chart().width(Length::Fixed(100.0)).height(Length::Fixed(60.0))].node);
    window.layout(Size::new(200.0, 100.0));
    let again = nodes(&mut window);
    assert_eq!([again[1].id, again[2].id, again[3].id], ids);
}

#[test]
fn a_keyed_part_keeps_its_node_and_its_command_when_a_part_appears_before_it() {
    let part = |month: &str, command: Cmd| {
        CanvasNode::new(Rect::new(Point::new(0.0, 0.0), Size::new(10.0, 10.0)), Role::Button)
            .key(month)
            .name(Text::data(month))
            .command(command)
    };
    let april = || part("April", Cmd::Save);
    let mut window = canvas_window(canvas::<Cmd>(|_, _| {}).accessible([april()]));
    let before = nodes(&mut window)[0].children[0].id;
    window.access("Chart");

    let both = [part("March", Cmd::Pin(true)), april()];
    window.show(&col![canvas::<Cmd>(|_, _| {}).accessible(both)].node);
    window.layout(Size::new(200.0, 100.0));
    let found = nodes(&mut window);
    let [march, april] = &found[0].children[..] else { panic!("two parts") };
    assert_eq!(april.id, before);
    assert_ne!(march.id, before);
    let sent = window.act(reader_id(april), Action::Default);
    assert_eq!(commands_of::<Cmd>(&sent), [Cmd::Save]);
}

#[test]
fn a_canvas_keeps_no_more_than_its_most_parts_however_they_nest() {
    let part = || {
        CanvasNode::<Cmd>::new(Rect::new(Point::new(0.0, 0.0), Size::new(1.0, 1.0)), Role::Label)
    };
    let within = (0..MOST_NODES).map(|_| part());
    let view = canvas::<Cmd>(|_, _| {}).accessible([part().children(within), part()]);
    let found = nodes(&mut canvas_window(view));
    let [outer] = &found[0].children[..] else { panic!("{} parts", found[0].children.len()) };
    assert_eq!(outer.children.len(), MOST_NODES - 1);
}

#[test]
fn a_canvas_lays_text_out_measures_it_and_draws_it_in_the_color_given() {
    let measured = std::rc::Rc::new(std::cell::RefCell::new(None));
    let kept = std::rc::Rc::clone(&measured);
    let view = canvas::<Cmd>(move |painter: &mut Painter<'_>, view| {
        let one = view.layout_text("Peak", &crate::TextStyle::body(), None);
        let wrapped = view.layout_text("Downloads by month", &crate::TextStyle::body(), Some(40.0));
        view.draw_text(painter, &one, Point::new(4.0, 4.0), Color::hex("#FF0000"));
        view.text(
            painter,
            "x",
            &crate::TextStyle::body(),
            Point::new(60.0, 4.0),
            Color::hex("#0000FF"),
        );
        *kept.borrow_mut() = Some((one, wrapped));
    })
    .describe(Text::verbatim("A label"));
    let mut window = canvas_window(view);
    let at = place(&window, &[0]);
    let data = pixels(&mut window, 200, 100);
    let (one, wrapped) = measured.borrow().clone().expect("drawn");
    assert!(one.width() > 10.0 && one.height() > 10.0 && one.baseline() < one.height());
    assert_eq!(one.line_count(), 1);
    assert!(wrapped.line_count() > 1 && wrapped.height() > one.height());
    // The second character starts where the first ends, and a caret before
    // it stands there.
    let caret = one.caret_rect(1);
    assert_eq!(one.hit_test(Point::new(caret.left() + 1.0, one.baseline() - 2.0)), Some(1));
    assert_eq!(one.hit_test(Point::new(0.5, one.baseline() - 2.0)), Some(0));
    assert_eq!(one.hit_test(Point::new(one.width() + 5.0, 1.0)), None);
    assert!((one.caret_rect(4).left() - one.width()).abs() < 0.01, "a caret at the end");
    let red = (0..one.width() as u16).any(|x| {
        (0..one.height() as u16).any(|y| {
            let [r, g, b, _] = pixel(&data, 200, at.left() as u16 + 4 + x, at.top() as u16 + 4 + y);
            r > 150 && g < 80 && b < 80
        })
    });
    assert!(red, "the text is drawn in the color given");
}

#[test]
#[should_panic(expected = "says nothing of what it shows")]
fn an_interactive_canvas_with_no_description_is_a_bug_a_debug_build_stops_on() {
    let _ = canvas_window(canvas::<Cmd>(|_, _| {}).on_pointer(|_| None::<Cmd>));
}

#[test]
fn a_pointer_a_canvas_answers_is_taken_and_one_it_does_not_goes_on_up() {
    let view = blank().on_pointer(|event| {
        (event.phase() == PointerPhase::Down).then(|| Cmd::Pin(event.position().x > 50.0))
    });
    let mut window = canvas_window(view);
    let at = place(&window, &[0]);
    let down =
        window.event(&pointer(PointerPhase::Down, Point::new(at.left() + 80.0, at.top() + 5.0)));
    assert!(down.handled);
    assert_eq!(down.sent[0].1.command.as_any().downcast_ref::<Cmd>(), Some(&Cmd::Pin(true)));
    let moved =
        window.event(&pointer(PointerPhase::Move, Point::new(at.left() + 20.0, at.top() + 5.0)));
    assert!(!moved.handled && moved.sent.is_empty());
}

#[test]
fn a_canvas_gets_a_scroll_as_an_event_of_the_pointer() {
    let view = blank().on_pointer(|event| {
        let scroll = event.scroll()?;
        assert_eq!(event.phase(), PointerPhase::Scroll);
        (scroll.delta().y > 0.0).then(|| Cmd::Pin(event.position().x > 50.0))
    });
    let mut window = canvas_window(view);
    let corner = place(&window, &[0]).origin;
    let at = Point::new(corner.x + 80.0, corner.y + 5.0);
    let by = |y| {
        let (phase, time) = (ScrollPhase::Update, Duration::ZERO);
        Event::Scroll(ScrollDelta::new(at, Vector::new(0.0, y), false, phase, time))
    };
    let down = window.event(&by(20.0));
    assert!(down.handled);
    assert_eq!(down.sent[0].1.command.as_any().downcast_ref::<Cmd>(), Some(&Cmd::Pin(true)));
    let up = window.event(&by(-20.0));
    assert!(!up.handled && up.sent.is_empty(), "what is around it scrolls");
}

#[test]
fn a_canvas_takes_the_keys_it_answers_and_hands_the_rest_to_the_shortcuts() {
    let view = blank()
        .on_key(|key| matches!(key.key(), Key::Named(Named::Space)).then_some(Cmd::Pin(true)));
    let mut window = canvas_window(view);
    let taken = window.deliver(&[vec![0]], &named_key(Named::Space));
    assert!(taken.handled);
    assert_eq!(taken.sent.len(), 1);
    let left = window.deliver(&[vec![0]], &named_key(Named::Enter));
    assert!(!left.handled && left.sent.is_empty(), "Enter goes on to the shortcuts");
    assert_eq!(window.node(&[0]).unwrap().state.as_ref().unwrap().focus(), Focus::Stop);
}

#[test]
fn a_canvas_reads_its_size_and_its_direction_of_a_pointers_event() {
    let view = blank().on_pointer(|event| {
        assert_eq!(event.direction(), Direction::LeftToRight);
        Some(Cmd::Pin(event.position().x > event.size().width / 2.0))
    });
    let mut window = canvas_window(view);
    let place = window.window_place(&[0]).unwrap();
    let mut right_half = |share: f64| {
        let at = place.origin + Vector::new(place.width() * share, 1.0);
        sent::<Cmd>(&mut window, &pointer(PointerPhase::Move, at))
    };
    assert_eq!((right_half(0.4), right_half(0.6)), (vec![Cmd::Pin(false)], vec![Cmd::Pin(true)]));
}

#[test]
fn a_canvas_hears_a_key_go_down_apart_from_its_end() {
    let Event::Key(space) = named_key(Named::Space) else { unreachable!() };
    let of = |pressed, repeat| {
        let platform = PlatformKey { pressed, repeat, ..space.to_platform() };
        KeyEvent::new(&platform, KeySet::default())
    };
    let canceled = KeyEvent::cancel(space.code(), KeySet::default(), Duration::ZERO);
    let life = [of(true, false), of(true, true), of(false, false), canceled].map(Event::Key);
    let heard = |view: Canvas<Cmd>| {
        let mut window = canvas_window(view);
        assert_eq!(window.node(&[0]).unwrap().state.as_ref().unwrap().focus(), Focus::Stop);
        life.clone().map(|event| window.deliver(&[vec![0]], &event).sent.len())
    };
    assert_eq!(heard(blank().on_key(|_| Some(Cmd::Save))), [1, 1, 0, 0]);
    assert_eq!(heard(blank().on_key_up(|_| Some(Cmd::Save))), [0, 0, 1, 1]);
}

#[test]
fn a_canvas_is_a_focus_stop_only_when_it_takes_keys_or_says_it_is_focusable() {
    let focus = |view| canvas_window(view).node(&[0]).unwrap().state.as_ref().unwrap().focus();
    assert_eq!(focus(blank()), Focus::None);
    assert_eq!(focus(blank().focusable()), Focus::Stop);
    assert_eq!(focus(blank().on_pad(|_| None::<Cmd>)), Focus::Stop);
    assert_eq!(focus(blank().on_pointer(|_| None::<Cmd>)), Focus::None);
}

#[test]
fn a_pads_events_reach_the_canvas_that_asks_for_them() {
    let view = blank().on_pad(|pad| match pad.control() {
        PadControl::Button { number: 0, pressed: true } => Some(Cmd::Save),
        PadControl::Ring { angle: Some(_), .. } => Some(Cmd::Pin(true)),
        _ => None,
    });
    let mut window = canvas_window(view);
    let pad = |control| Event::Pad(PadEvent::new(control, Duration::from_millis(3)));
    assert_eq!(
        sent::<Cmd>(&mut window, &pad(PadControl::Button { number: 0, pressed: true })),
        [Cmd::Save]
    );
    assert_eq!(
        sent::<Cmd>(&mut window, &pad(PadControl::Ring { number: 0, angle: Some(90.0) })),
        [Cmd::Pin(true)]
    );
    assert!(
        sent::<Cmd>(&mut window, &pad(PadControl::Strip { number: 0, position: None })).is_empty()
    );
}

#[test]
fn a_pens_own_gestures_and_a_double_tap_are_what_a_canvas_joins() {
    let view = blank()
        .on_gesture(pen_gesture(|gesture| (gesture == PenGesture::Squeeze).then_some(Cmd::Save)))
        .on_gesture(double_tap_at(|at| Cmd::Pin(at.x > 50.0)));
    let mut window = canvas_window(view);
    let at = place(&window, &[0]);
    let squeeze = PointerEvent::builder(
        PointerKind::Pen,
        PointerPhase::PenGesture,
        Point::new(at.left() + 5.0, at.top() + 5.0),
        Duration::from_millis(1),
    )
    .of_gesture(PenGesture::Squeeze);
    let dispatched = window.event(&Event::Pointer(squeeze));
    assert_eq!(dispatched.sent.len(), 1);
    let tap = |ms: u64, x: f64| {
        Event::Pointer(PointerEvent::builder(
            PointerKind::Mouse,
            PointerPhase::Down,
            Point::new(at.left() + x, at.top() + 5.0),
            Duration::from_millis(ms),
        ))
    };
    assert!(window.event(&tap(1000, 70.0)).sent.is_empty(), "one tap is not two");
    let second = window.event(&tap(1200, 72.0));
    assert_eq!(second.sent[0].1.command.as_any().downcast_ref::<Cmd>(), Some(&Cmd::Pin(true)));
    // Too late, or too far, is another first tap.
    assert!(window.event(&tap(2000, 10.0)).sent.is_empty());
    assert!(window.event(&tap(2900, 10.0)).sent.is_empty());
    assert!(window.event(&tap(3000, 40.0)).sent.is_empty());
}

#[test]
fn the_canvas_names_the_pointer_shape_it_wants() {
    let mut window = canvas_window(blank().cursor(CursorShape::Crosshair));
    let at = place(&window, &[0]).center();
    assert_eq!(window.event(&pointer(PointerPhase::Move, at)).cursor, Some(CursorShape::Crosshair));
}

#[test]
fn a_canvas_with_a_redraw_key_draws_again_only_when_the_key_changes() {
    let element = |key: u32| col![blank().redraw_when(&key)].into_element();
    let mut window = WindowTree::new(env());
    window.show(&element(1).node);
    window.layout(Size::new(200.0, 100.0));
    window.paint();
    window.show(&element(1).node);
    window.layout(Size::new(200.0, 100.0));
    assert!(!window.needs_paint(), "the same key keeps what it drew");
    window.show(&element(2).node);
    window.layout(Size::new(200.0, 100.0));
    assert!(window.needs_paint());
    // With no key it draws again with every view.
    let keyless = || col![blank()].into_element();
    let mut free = WindowTree::new(env());
    free.show(&keyless().node);
    free.layout(Size::new(200.0, 100.0));
    free.paint();
    free.show(&keyless().node);
    free.layout(Size::new(200.0, 100.0));
    assert!(free.needs_paint());
}

#[test]
fn the_standard_looks_are_what_the_catalog_draws() {
    // The progress bar's track, drawn by a canvas, is the bar's own.
    let track = canvas::<Cmd>(|painter, view| {
        view.control(
            painter,
            Look::ProgressTrack,
            LookState::default(),
            Rect::new(Point::new(0.0, 0.0), view.size()),
        );
    })
    .describe(Text::verbatim("A track"))
    .width(Length::Fixed(150.0))
    .height(Length::Fixed(15.0));
    let mut drawn = shown_in(env(), &col![track], 170.0, 30.0);
    let mut bar = shown_in(env(), &col![progress(0.0)], 170.0, 30.0);
    assert_eq!(pixels(&mut drawn, 170, 30), pixels(&mut bar, 170, 30));
    // Each look draws something, and a state changes it.
    let look = |look: Look, state: LookState| {
        let view = canvas::<Cmd>(move |painter, cx| {
            cx.control(
                painter,
                look,
                state,
                Rect::new(Point::new(4.0, 4.0), Size::new(60.0, 24.0)),
            );
        })
        .describe(Text::verbatim("A look"));
        let mut window = shown_in(
            env(),
            &col![view.width(Length::Fixed(70.0)).height(Length::Fixed(32.0))],
            70.0,
            32.0,
        );
        pixels(&mut window, 70, 32)
    };
    let empty = look(Look::Chip, LookState::default().disabled());
    for each in [Look::Button, Look::PrimaryButton, Look::Toggle, Look::Chip] {
        assert_ne!(look(each, LookState::default()), vec![0; 70 * 32 * 4], "{each:?} draws");
    }
    assert_ne!(
        look(Look::Button, LookState::default()),
        look(Look::Button, LookState::default().hovered())
    );
    assert_ne!(
        look(Look::Button, LookState::default()),
        look(Look::Button, LookState::default().pressed())
    );
    assert_ne!(
        look(Look::Button, LookState::default()),
        look(Look::Button, LookState::default().disabled())
    );
    assert_ne!(
        look(Look::Button, LookState::default()),
        look(Look::Button, LookState::default().focused())
    );
    assert_ne!(look(Look::Chip, LookState::default()), empty);
}

#[test]
fn the_pad_event_does_not_go_to_a_widget_that_does_not_ask_for_it() {
    let mut window = shown(&col![meter(3.0, 0.0..=10.0)]);
    let dispatched = window.deliver(
        &[vec![0]],
        &Event::Pad(PadEvent::new(PadControl::Button { number: 1, pressed: true }, Duration::ZERO)),
    );
    assert!(!dispatched.handled);
}

/// A window with a calendar on December 9, 2026, whose command the app may
/// lock, recording what it is asked to run.
struct Desk {
    locked: bool,
    ran: Rc<RefCell<Vec<Day>>>,
}

impl Component for Desk {
    type Command = Day;

    fn view(&self) -> Days {
        col![calendar(date(2026, 12, 9), Day::Show).marked([date(2026, 12, 15)])].into_element()
    }

    fn run(&mut self, command: Day, _: &mut Cx<Desk>) {
        self.ran.borrow_mut().push(command);
    }

    fn command_state(&self, _: &Day) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("The note is locked"))
        } else {
            CommandState::available()
        }
    }
}

fn desk(locked: bool) -> (TestApp, Rc<RefCell<Vec<Day>>>) {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut app = TestApp::showing(Desk { locked, ran: Rc::clone(&ran) });
    app.set_now(instant("2026-12-09T12:00:00Z"));
    app.resize(300, 300);
    app.settle();
    (app, ran)
}

#[test]
fn a_calendar_whose_command_cannot_run_reads_as_disabled_and_sends_nothing() {
    let (mut app, ran) = desk(true);
    let grid = app.find(Role::Grid, "December 2026");
    assert!(!grid.is_enabled(), "the calendar reads as enabled");
    assert_eq!(grid.reason(), "The note is locked");
    app.press("Tab");
    assert!(app.focused().is_none(), "a calendar that cannot run takes the focus");
    app.click(Role::GridCell, "Tuesday, December 15, 2026");
    app.press("Right");
    app.settle();
    assert_eq!(*ran.borrow(), []);
}

#[test]
fn today_and_a_marked_day_say_so_to_the_screen_reader() {
    let (mut app, _) = desk(false);
    let mut said = |day: &str| app.find(Role::GridCell, day).description();
    assert_eq!(said("Wednesday, December 9, 2026"), "Today");
    assert_eq!(said("Tuesday, December 15, 2026"), "Has entries");
    assert_eq!(said("Thursday, December 10, 2026"), "");
}

#[derive(Default)]
struct Labels;

impl crate::Component for Labels {
    type Command = Cmd;

    fn view(&self) -> crate::Element<Cmd> {
        crate::col![super::badge(Text::verbatim("today")).tone(super::BadgeTone::Ok)]
    }

    fn run(&mut self, _: Cmd, _: &mut crate::Cx<Labels>) {}
}

#[test]
fn a_badge_of_words_is_read_as_its_words_and_takes_no_focus() {
    let mut app = crate::testing::TestApp::showing(Labels);
    app.expect(Role::Label, "today");
    app.press("Tab");
    app.check_accessibility();
}
