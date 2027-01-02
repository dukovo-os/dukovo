// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a menu in the 12 variants, as the other controls'
//! are (see `controls::golden`): items with a shortcut, marks, a
//! submenu's chevron, a separator and an item that cannot run.

use super::spec::Link;
use super::widget::content;
use crate::controls::golden::sheets;
use crate::controls::tests::{Cmd, E, env, picture, pixel, pixels, shown_in};
use crate::i18n::Translations;
use crate::layout::Size;
use crate::{Text, menu};

#[test]
fn a_menu_in_its_variants() {
    let menu = menu::Menu::<Cmd>::untitled(|entries| {
        entries.push(menu::item(Cmd::Save));
        entries.push(menu::check_item(true, Cmd::Pin));
        entries.push(menu::check_item(false, Cmd::Pin));
        entries.push(menu::separator());
        entries.push(menu::item(Cmd::Locked(true)));
        entries.push(menu::submenu_of(Text::verbatim("More"), |more| {
            more.push(menu::item(Cmd::Save));
        }));
    });
    let node = content(&menu.specs, &Link::new(), &Translations::english(), true);
    sheets("menu", Size::new(200.0, 190.0), &E::from_rc(node));
}

#[test]
fn a_menu_with_a_row_of_icons_and_a_submenus_icon_in_its_variants() {
    let menu = menu::Menu::<Cmd>::untitled(|entries| {
        entries.push(menu::icon_row([Cmd::Save, Cmd::Save, Cmd::Save, Cmd::Save]));
        entries.push(menu::item(Cmd::Save));
        entries.push(menu::radio_item(true, Cmd::Pin(true)));
        let more = menu::submenu_of(Text::verbatim("More"), |more| {
            more.push(menu::item(Cmd::Save));
        });
        entries.push(more.icon("document-save"));
    });
    let node = content(&menu.specs, &Link::new(), &Translations::english(), true);
    sheets("menu-icon-row", Size::new(200.0, 150.0), &E::from_rc(node));
}

#[derive(Clone, Debug, PartialEq)]
struct Volume(u8);

impl crate::Commands for Volume {
    fn attributes(&self) -> crate::Attributes {
        crate::Attributes::new()
    }

    fn id(&self) -> &'static str {
        "test.volume"
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Volume"))
    }
}

#[test]
fn a_menu_with_a_slider_in_its_variants() {
    let menu = menu::Menu::<Volume>::untitled(|entries| {
        entries.push(menu::item(Volume(0)));
        entries.push(menu::slider_item(70_u8, 0..=100, Volume));
    });
    let node = content(&menu.specs, &Link::new(), &Translations::english(), true);
    sheets("menu-slider", Size::new(320.0, 70.0), &E::from_rc(node));
}

#[test]
fn a_picture_stands_where_the_icon_would_and_a_check_mark_stays() {
    let red = picture(4, 4);
    let shown = |entry: menu::Entry<Cmd>| {
        let menu = menu::Menu::<Cmd>::untitled(|entries| entries.push(entry));
        let node = content(&menu.specs, &Link::new(), &Translations::english(), true);
        let mut window = shown_in(env(), &E::from_rc(node), 200.0, 40.0);
        pixels(&mut window, 200, 40)
    };
    // The middle of the room before the label.
    let middle = |data: &[u8]| pixel(data, 200, 20, 16);
    assert_eq!(middle(&shown(menu::item(Cmd::Save).picture(&red))), [255, 0, 0, 255]);
    let marked = shown(menu::check_item(true, Cmd::Pin).picture(&red));
    assert_eq!(marked, shown(menu::check_item(true, Cmd::Pin)));
    let under = menu::submenu_of(Text::verbatim("More"), |more| more.push(menu::item(Cmd::Save)));
    assert_eq!(middle(&shown(under.picture(&red))), [255, 0, 0, 255]);
}
