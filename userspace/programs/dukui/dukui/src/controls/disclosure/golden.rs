// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a disclosure in the 12 variants, as the other
//! controls' are (see `controls::golden`): closed, and open over its
//! details, as sheet 6 of the mockups draws them.

use super::disclosure;
use super::tests::Cmd;
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::{Text, col, text};

fn view(open: bool) -> Element<Cmd> {
    let title = if open { "Hide details" } else { "Show details" };
    col![disclosure(Text::verbatim(title), open, Cmd::Open, || {
        col![
            text(Text::verbatim("Publisher: Dukovo project (verified)")).caption(),
            text(Text::verbatim("Version: 1.4.2")).caption(),
            text(Text::verbatim("Installed for: everyone on this computer")).caption(),
        ]
        .padding(4.0)
        .into_element()
    })]
    .padding(8.0)
    .into_element()
}

#[test]
fn a_closed_disclosure_in_its_variants() {
    sheets("disclosure", Size::new(200.0, 40.0), &view(false));
}

#[test]
fn an_open_disclosure_in_its_variants() {
    sheets("disclosure-open", Size::new(260.0, 110.0), &view(true));
}
