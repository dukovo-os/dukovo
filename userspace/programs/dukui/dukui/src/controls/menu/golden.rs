// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a menu in the 12 variants, as the other controls'
//! are (see `controls::golden`): items with a shortcut, marks, a
//! submenu's chevron, a separator and an item that cannot run.

use super::spec::Link;
use super::widget::content;
use crate::controls::golden::sheets;
use crate::controls::tests::{Cmd, E};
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
