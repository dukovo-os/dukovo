// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the bars in the 12 variants, as the other controls'
//! are (see `controls::golden`): the four kinds of info bar of sheet 6
//! of the mockups, with and without a button and on two lines, and a
//! status bar with its lines and an item at its end.

use super::{InfoKind, info_bar};
use crate::controls::golden::sheets;
use crate::controls::tests::{Cmd, E};
use crate::element::IntoElement;
use crate::layout::{Size, spacer};
use crate::{Text, col, status_bar, text};

#[test]
fn info_bars_in_their_variants() {
    let words = |words: &'static str| Text::verbatim(words);
    let view: E = col![
        info_bar(
            InfoKind::Info,
            words("This file is open in another window. Changes here are saved together.")
        ),
        info_bar(InfoKind::Success, words("Backup finished. 214 files were copied."))
            .command(Cmd::Save),
        info_bar(InfoKind::Warning, words("Backup disk is almost full.")),
        info_bar(InfoKind::Error, words("Could not connect. Check the network and try again."))
            .command(Cmd::Save),
    ]
    .padding(8.0)
    .spacing(8.0)
    .into_element();
    sheets("info-bar", Size::new(300.0, 240.0), &view);
}

#[test]
fn info_bars_in_a_narrow_room_in_their_variants() {
    let view: E = col![
        info_bar(InfoKind::Error, Text::verbatim("Could not connect. Check the network."))
            .command(Cmd::Save),
        info_bar(InfoKind::Warning, Text::verbatim("Backup disk is almost full.")),
    ]
    .padding(8.0)
    .spacing(8.0)
    .into_element();
    sheets("info-bar-narrow", Size::new(180.0, 150.0), &view);
}

#[test]
fn a_status_bar_in_its_variants() {
    let view: E = status_bar![
        text(Text::verbatim("24 items")).caption(),
        text(Text::verbatim("3 selected, 1.2 MB")).caption(),
        spacer::<Cmd>(),
        text(Text::verbatim("Syncing")).caption(),
        text(Text::verbatim("100%")).caption(),
    ];
    sheets("status-bar", Size::new(380.0, 28.0), &view);
}
