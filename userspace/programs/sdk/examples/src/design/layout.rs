// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layout and spacing: room that says what belongs together.

use dukui::prelude::*;

struct Contact {
    wrong: bool,
}

#[derive(Commands)]
enum ContactCommand {
    /// Types the name.
    #[command(view)]
    Name(String),
    /// Types the mail address.
    #[command(view)]
    Mail(String),
    /// Types the street.
    #[command(view)]
    Street(String),
    /// Types the town.
    #[command(view)]
    Town(String),
    /// Saves the contact.
    Save,
    /// Leaves the contact as it was.
    Cancel,
}

impl Contact {
    fn page(&self) -> Element<ContactCommand> {
        let name = || text_field("Mara Silva", ContactCommand::Name);
        let mail = || text_field("mara@example.org", ContactCommand::Mail);
        let street = || text_field("Rua das Flores 12", ContactCommand::Street);
        let town = || text_field("Porto", ContactCommand::Town);
        if self.wrong {
            return col![
                text(t!("contact-name")),
                name(),
                text(t!("contact-mail")),
                mail(),
                text(t!("contact-street")),
                street(),
                text(t!("contact-town")),
                town(),
                row![button(ContactCommand::Save), button(ContactCommand::Cancel)],
            ]
            .into_element();
        }
        col![
            form![
                section![t!("contact-person"), name(), mail()],
                section![t!("contact-address"), street(), town()],
            ],
            button_row![button(ContactCommand::Save).primary(), button(ContactCommand::Cancel),],
        ]
        .spacing(Space::Section)
        .padding(Space::Margin)
    }
}

impl Component for Contact {
    type Command = ContactCommand;

    fn view(&self) -> Element<ContactCommand> {
        self.page().window_title(t!("contact-window"))
    }

    fn run(&mut self, _command: ContactCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.layout").window(move || Window::new(Contact { wrong }).size(340.0, 250.0))
}

#[dukui::preview]
pub(super) fn layout_right() -> App {
    picture(false)
}

#[dukui::preview]
fn layout_wrong() -> App {
    picture(true)
}
