// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer and the keys do on the desktop.

use dukui::layout::{Point, Size};
use settings_file::desktop::At;
use std::sync::LazyLock;
use std::time::Instant;

use super::grid::{Grid, Placed};
use super::pointer::Held;
use super::*;

/// Six icons in two columns of three.
fn icons() -> Vec<Icon> {
    let grid = Grid::new(Size::new(1280.0, 720.0), 48);
    let names = ["Settings", "Terminal", "Help", "Mail", "Music", "Mosaic"];
    let places = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)];
    let icons = names.iter().zip(places).map(|(name, (column, row))| {
        let at = At::new(f64::from(column), f64::from(row));
        let placed = Placed { launcher: name.to_lowercase(), at, drifts: false };
        Icon { placed, name: (*name).to_owned(), rect: grid.rect(at) }
    });
    icons.collect()
}

fn time(millis: u64) -> Instant {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    *START + Duration::from_millis(millis)
}

fn wall(millis: u64) -> DateTime {
    let start: DateTime = "2026-01-01T00:00:00Z".parse().unwrap();
    start.plus(Duration::from_millis(millis))
}

const PLAIN: Held = Held { control: false, shift: false };
const CTRL: Held = Held { control: true, shift: false };
const SHIFT: Held = Held { control: false, shift: true };

fn click(surface: &mut Surface, id: Option<&str>, held: Held, now: u64) -> Option<Deed> {
    let icons = icons();
    surface.down(id, Point::new(900.0, 700.0), held, &icons);
    surface.up(id, time(now), false)
}

fn chosen(surface: &Surface) -> Vec<String> {
    surface.chosen(&icons())
}

#[test]
fn a_press_chooses_ctrl_adds_and_takes_away_and_shift_takes_the_run() {
    let mut surface = Surface::default();
    click(&mut surface, Some("terminal"), PLAIN, 0);
    assert_eq!(chosen(&surface), ["terminal"]);
    click(&mut surface, Some("music"), CTRL, 1000);
    assert_eq!(chosen(&surface), ["terminal", "music"]);
    click(&mut surface, Some("terminal"), CTRL, 2000);
    assert_eq!(chosen(&surface), ["music"]);
    click(&mut surface, Some("settings"), PLAIN, 3000);
    click(&mut surface, Some("help"), SHIFT, 4000);
    assert_eq!(chosen(&surface), ["settings", "terminal", "help"]);
    click(&mut surface, None, PLAIN, 5000);
    assert_eq!(chosen(&surface), [""; 0]);
}

#[test]
fn a_press_on_one_of_several_keeps_them_for_a_drag_and_chooses_it_alone_on_release() {
    let mut surface = Surface::default();
    click(&mut surface, Some("settings"), PLAIN, 0);
    click(&mut surface, Some("mail"), CTRL, 1000);
    let icons = icons();
    surface.down(Some("mail"), Point::new(0.0, 0.0), PLAIN, &icons);
    assert_eq!(chosen(&surface), ["settings", "mail"]);
    assert_eq!(surface.pressed(), Some("mail"));
    surface.up(Some("mail"), time(2000), false);
    assert_eq!(chosen(&surface), ["mail"]);
}

#[test]
fn a_double_press_opens_and_one_press_opens_when_it_is_set() {
    let mut surface = Surface::default();
    assert_eq!(click(&mut surface, Some("mail"), PLAIN, 0), None);
    let open = Some(Deed::Open(vec!["mail".into()]));
    assert_eq!(click(&mut surface, Some("mail"), PLAIN, 300), open);
    assert_eq!(click(&mut surface, Some("mail"), PLAIN, 5000), None, "too late is one press");
    assert_eq!(click(&mut surface, Some("music"), PLAIN, 5100), None, "another icon");
    surface.down(Some("mail"), Point::new(0.0, 0.0), PLAIN, &icons());
    assert_eq!(surface.up(Some("mail"), time(9000), true), open);
    surface.down(Some("mail"), Point::new(0.0, 0.0), PLAIN, &icons());
    assert_eq!(surface.up(None, time(9100), true), None, "let go elsewhere");
}

#[test]
fn a_frame_chooses_what_it_touches_and_adds_with_ctrl() {
    let mut surface = Surface::default();
    let icons = icons();
    surface.down(None, Point::new(200.0, 10.0), PLAIN, &icons);
    surface.moved(Point::new(150.0, 150.0), &icons);
    assert_eq!(chosen(&surface), ["mail", "music"]);
    assert!(surface.frame().is_some());
    surface.moved(Point::new(195.0, 20.0), &icons);
    assert_eq!(chosen(&surface), [""; 0], "the frame shrank");
    surface.up(None, time(0), false);
    assert_eq!(surface.frame(), None);
    click(&mut surface, Some("help"), PLAIN, 100);
    surface.down(None, Point::new(200.0, 10.0), CTRL, &icons);
    surface.moved(Point::new(150.0, 60.0), &icons);
    assert_eq!(chosen(&surface), ["help", "mail"]);
    surface.canceled();
    assert_eq!(surface.frame(), None);
}

#[test]
fn the_menu_chooses_the_icon_under_it_unless_it_is_chosen() {
    let mut surface = Surface::default();
    click(&mut surface, Some("settings"), PLAIN, 0);
    click(&mut surface, Some("mail"), CTRL, 1000);
    surface.menu_at(Some("mail"));
    assert_eq!(chosen(&surface), ["settings", "mail"]);
    surface.menu_at(Some("help"));
    assert_eq!(chosen(&surface), ["help"]);
    surface.menu_at(None);
    assert_eq!(chosen(&surface), [""; 0]);
}

fn key(surface: &mut Surface, key: &Key, now: u64) -> Option<Deed> {
    surface.key(key, false, &icons(), time(now))
}

#[test]
fn the_arrows_go_by_the_grid_and_home_and_end_to_its_ends() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    assert_eq!((surface.focus(), chosen(&surface)), (Some("settings"), vec!["settings".into()]));
    for (arrow, on) in [
        (Arrow::Down, "terminal"),
        (Arrow::Ahead, "music"),
        (Arrow::Down, "mosaic"),
        (Arrow::Down, "mosaic"),
        (Arrow::Back, "help"),
        (Arrow::Up, "terminal"),
    ] {
        key(&mut surface, &Key::Arrow(arrow), 0);
        assert_eq!(surface.focus(), Some(on), "{arrow:?}");
    }
    key(&mut surface, &Key::End, 0);
    assert_eq!(surface.focus(), Some("mosaic"));
    key(&mut surface, &Key::Home, 0);
    assert_eq!(chosen(&surface), ["settings"]);
    surface.key(&Key::Arrow(Arrow::Down), true, &icons(), time(0));
    assert_eq!(chosen(&surface), ["settings", "terminal"]);
}

#[test]
fn only_what_the_keyboard_chose_as_it_came_is_let_go_of_with_the_desktop() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    surface.leave();
    assert_eq!((surface.focus(), chosen(&surface)), (None, vec![]));
    surface.enter(&icons());
    key(&mut surface, &Key::Arrow(Arrow::Down), 0);
    surface.leave();
    assert_eq!((surface.focus(), chosen(&surface)), (Some("terminal"), vec!["terminal".into()]));
    let mut surface = Surface::default();
    surface.enter(&icons());
    key(&mut surface, &Key::All, 0);
    surface.leave();
    assert_eq!(chosen(&surface).len(), 6);
}

#[test]
fn letters_jump_to_a_name_and_space_and_ctrl_a_choose() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    key(&mut surface, &Key::Letters("m".into()), 0);
    assert_eq!(surface.focus(), Some("mail"));
    key(&mut surface, &Key::Letters("o".into()), 100);
    assert_eq!(surface.focus(), Some("mosaic"));
    key(&mut surface, &Key::Letters("m".into()), 5000);
    assert_eq!(surface.focus(), Some("mail"), "round from the end");
    key(&mut surface, &Key::Choose, 0);
    assert_eq!(chosen(&surface), [""; 0]);
    key(&mut surface, &Key::Choose, 0);
    assert_eq!(chosen(&surface), ["mail"]);
    key(&mut surface, &Key::All, 0);
    assert_eq!(chosen(&surface).len(), 6);
}

#[test]
fn the_keys_of_the_chosen_say_what_is_asked() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    let one = "settings".to_owned();
    assert_eq!(key(&mut surface, &Key::Open, 0), Some(Deed::Open(vec![one.clone()])));
    assert_eq!(key(&mut surface, &Key::Rename, 0), Some(Deed::Rename(one.clone())));
    assert_eq!(key(&mut surface, &Key::Details, 0), Some(Deed::Details(one.clone())));
    assert_eq!(key(&mut surface, &Key::Undo, 0), Some(Deed::Undo));
    assert_eq!(key(&mut surface, &Key::Delete, 0), Some(Deed::Remove(vec![one])));
    key(&mut surface, &Key::All, 0);
    assert_eq!(key(&mut surface, &Key::Rename, 0), None);
    assert_eq!(key(&mut surface, &Key::Details, 0), None);
    let Some(Deed::Open(all)) = key(&mut surface, &Key::Open, 0) else { panic!() };
    assert_eq!(all.len(), 6);
}

#[test]
fn ctrl_and_an_arrow_keep_the_choice_and_alt_moves_the_one_with_the_keyboard() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    key(&mut surface, &Key::Walk(Arrow::Down), 0);
    assert_eq!((surface.focus(), chosen(&surface)), (Some("terminal"), vec!["settings".into()]));
    let alone = Some(Deed::Move(Arrow::Ahead, vec!["terminal".into()]));
    assert_eq!(key(&mut surface, &Key::Move(Arrow::Ahead), 0), alone);
    key(&mut surface, &Key::Choose, 0);
    let both = Some(Deed::Move(Arrow::Ahead, vec!["settings".into(), "terminal".into()]));
    assert_eq!(key(&mut surface, &Key::Move(Arrow::Ahead), 0), both);
}

#[test]
fn a_name_is_kept_cut_and_an_empty_one_gives_the_app_s_own_back() {
    let own = |_: &str| "Mail".to_owned();
    let mut surface = Surface::default();
    surface.rename("mail", &icons());
    assert_eq!(surface.renaming().unwrap().text, "Mail");
    surface.typed_name(&format!("a\nb{}", "é".repeat(100)));
    let text = &surface.renaming().unwrap().text;
    assert!(text.len() <= ICON_NAME_MOST && text.starts_with("abé"), "{text}");
    surface.typed_name("  Letters ");
    let renamed = |name: Option<&str>| Some(Change::Rename("mail".into(), name.map(str::to_owned)));
    assert_eq!(surface.keep_name(own), renamed(Some("Letters")));
    for empty in ["", "   ", "Mail"] {
        surface.rename("mail", &icons());
        surface.typed_name(empty);
        assert_eq!(surface.keep_name(own), renamed(None), "{empty:?}");
    }
    surface.rename("mail", &icons());
    surface.leave_name();
    assert_eq!(surface.keep_name(own), None);
}

#[test]
fn undo_is_offered_for_ten_seconds() {
    let mut surface = Surface::default();
    let items = vec![(2, Item::new("mail"))];
    surface.took(items.clone(), icons()[3].rect, wall(0));
    surface.expire(wall(9_999));
    assert_eq!(surface.removed().map(|removed| removed.at), Some(icons()[3].rect));
    assert_eq!(surface.undo(), Some(Change::PutBack(items.clone())));
    assert_eq!(surface.undo(), None);
    surface.took(items, icons()[3].rect, wall(0));
    surface.expire(wall(10_000));
    assert_eq!(surface.removed(), None);
}

#[test]
fn what_is_gone_is_neither_chosen_nor_focused() {
    let mut surface = Surface::default();
    surface.enter(&icons());
    surface.keep(&icons()[1..]);
    assert_eq!((surface.focus(), chosen(&surface)), (None, vec![]));
}
