// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card for each permission, held to its picture ([`crate::cards::golden`]).

use super::*;
use crate::cards::golden::are_as_their_pictures;

#[test]
fn the_card_of_each_permission_is_as_its_picture() {
    let mut sheets = Vec::new();
    for (kind, picture, name, bundle, reason) in [
        (
            Kind::ScreenCapture,
            "permission-screen",
            "Meeting",
            "org.lantern.meeting",
            "To share your slides in a call.",
        ),
        (
            Kind::InputControl,
            "permission-control",
            "Remote help",
            "org.lantern.help",
            "So that Dana can show you where to press.",
        ),
        (
            Kind::GitSettings,
            "permission-git-settings",
            "Changes",
            "org.lantern.changes",
            "To put your name on your commits",
        ),
        (
            Kind::Terminal,
            "permission-terminal",
            "Changes",
            "org.lantern.changes",
            "For a shell in the folder you have open",
        ),
        (
            Kind::Fonts,
            "permission-fonts",
            "Poster",
            "org.lantern.poster",
            "To offer your own fonts for a headline.",
        ),
    ] {
        let asked = Asked {
            card: None,
            shown: false,
            object: ObjectId::null(),
            process: 0,
            bundle: bundle.into(),
            kind,
            name: name.into(),
            reason: reason.into(),
        };
        sheets.push((picture, asked.sheet()));
    }
    are_as_their_pictures(&sheets);
}
