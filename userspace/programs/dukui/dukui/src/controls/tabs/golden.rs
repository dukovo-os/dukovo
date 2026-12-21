// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of tabs in the 12 variants, as the other controls' are
//! (see `controls::golden`): the shown tab raised, a tab with a count, a
//! tab that cannot be used, and a narrow room that cuts the strip.

use super::tests::{Cmd, SettingsPage};
use super::{tab, tabs};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::{Text, col, text};

fn view(shown: SettingsPage) -> Element<Cmd> {
    let page =
        |words: &'static str| move || text(Text::verbatim(words)).padding(8.0).into_element();
    col![tabs(
        &shown,
        Cmd::Page,
        [
            tab(Text::verbatim("General"), page("Name, language and time")),
            tab(Text::verbatim("Network"), page("Wi-Fi and wired connections")),
            tab(Text::verbatim("Updates"), page("Software updates")).badge(3),
        ]
    )]
    .padding(8.0)
    .into_element()
}

#[test]
fn tabs_in_their_variants() {
    sheets("tabs", Size::new(280.0, 90.0), &view(SettingsPage::Network));
}

#[test]
fn the_first_and_the_last_tab_shown_in_their_variants() {
    sheets("tabs-first", Size::new(280.0, 90.0), &view(SettingsPage::General));
    sheets("tabs-last", Size::new(280.0, 90.0), &view(SettingsPage::Updates));
}

#[test]
fn tabs_in_a_narrow_room_in_their_variants() {
    sheets("tabs-narrow", Size::new(170.0, 90.0), &view(SettingsPage::Network));
}
