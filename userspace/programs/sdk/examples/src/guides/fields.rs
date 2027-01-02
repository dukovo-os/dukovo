// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to fields for dates, colors, fonts and files, by the invitation
//! to a party.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: fields
struct Invitation {
    day: Date,
    ink: Color,
    font: FontFamily,
    picture: Option<FileRef>,
}

#[derive(Commands)]
enum InvitationCommand {
    /// Sets the day of the party.
    Day(Date),
    /// Sets the color of the words.
    Ink(Color),
    /// Sets the font of the words.
    Font(FontFamily),
    /// Sets the picture at the top.
    #[command(internal)]
    Picture(Option<FileRef>),
}

impl Component for Invitation {
    type Command = InvitationCommand;

    fn view(&self) -> Element<InvitationCommand> {
        let first = Date::new(2026, 1, 1).expect("the first day of a year");
        form![
            date_field(self.day, InvitationCommand::Day).range(first..=first.plus_months(24)),
            color_well(self.ink, InvitationCommand::Ink).readable_on(Token::Background),
            font_field(&self.font, InvitationCommand::Font),
            file_field(self.picture.clone(), InvitationCommand::Picture)
                .kinds([FileKind::Image])
                .clearable()
                .accessible_name(t!("invitation-photo")),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: InvitationCommand, _cx: &mut Cx<Self>) {
        match command {
            InvitationCommand::Day(day) => self.day = day,
            InvitationCommand::Ink(ink) => self.ink = ink,
            InvitationCommand::Font(font) => self.font = font,
            InvitationCommand::Picture(picture) => self.picture = picture,
        }
    }
}
// ANCHOR_END: fields

fn invitation() -> Invitation {
    Invitation {
        day: Date::new(2026, 6, 12).expect("a day of June"),
        ink: Color::rgb8(0x5c, 0x8f, 0xcb),
        font: FontFamily::new("Noto Sans"),
        picture: None,
    }
}

#[dukui::preview]
fn invitation_picture() -> App {
    shown(invitation, 420.0, 200.0)
}

#[test]
fn the_day_is_stepped_by_the_keys() {
    let mut app = TestApp::showing(invitation());
    app.click(Role::DateField, "Day");
    app.press("Home");
    let before = app.find(Role::DateField, "Day").value();
    app.press("Up");
    assert_ne!(app.find(Role::DateField, "Day").value(), before);
}
