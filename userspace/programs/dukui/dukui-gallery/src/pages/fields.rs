// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Fields page.

use std::ops::RangeInclusive;

use dukui::prelude::*;
use dukui::{Edit, TextDocument};

use crate::code::LookCommand;

use super::{beside, shown};

pub struct Fields {
    name: String,
    query: String,
    password: Secret,
    count: u32,
    copies: u32,
    letter: String,
    code: String,
    address: String,
    keys: Option<Shortcut>,
    date: Option<Date>,
    time: Time,
    stay: (Date, Date),
    tags: Vec<String>,
    fruit: String,
    notes: TextDocument,
    terms: TextDocument,
    key: Option<KeyCode>,
    ink: Color,
    font: FontFamily,
    points: u32,
    picture: Option<FileRef>,
    folder: Option<FileRef>,
}

impl Default for Fields {
    fn default() -> Fields {
        Fields {
            name: "Ada".to_owned(),
            query: "notes".to_owned(),
            password: Secret::default(),
            count: 3,
            copies: 1,
            letter: "Dear reader".to_owned(),
            code: "K7QM4X".to_owned(),
            address: "192.168.1.24/24".to_owned(),
            keys: "Super+`".parse().ok(),
            date: None,
            time: Time::new(21, 41),
            stay: (some_day(8), some_day(15)),
            tags: vec!["red".to_owned(), "green".to_owned()],
            fruit: "Apple".to_owned(),
            notes: TextDocument::from("Buy flour and eggs."),
            terms: TextDocument::from("Shared notes can be read by everyone in the folder."),
            key: Some(KeyCode::Space),
            ink: Color::rgb8(0x5c, 0x8f, 0xcb),
            font: FontFamily::mono(),
            points: 13,
            picture: None,
            folder: None,
        }
    }
}

/// A day of the month the page shows.
fn some_day(day: u8) -> Date {
    Date::new(2026, 1, day).expect("a day of the calendar")
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum FieldsCommand {
    /// Sets the name.
    Name(String),
    /// Sets the words searched for.
    Query(String),
    /// Sets the password.
    #[command(internal)]
    Password(Secret),
    /// Sets the number.
    Count(u32),
    /// Sets the number of copies.
    Copies(u32),
    /// Sets the letter.
    Letter(String),
    /// Sets the invitation code.
    Code(String),
    /// Sets the address of the network.
    Address(String),
    /// Sets the keys that open the drop-down terminal.
    Keys(Option<Shortcut>),
    /// Picks a day.
    Day(Date),
    /// Sets the time.
    At(Time),
    /// Sets the first and the last day of a stay.
    Stay(RangeInclusive<Date>),
    /// Sets the tags.
    Tags(Vec<String>),
    /// Sets the fruit.
    Fruit(String),
    /// Edits the notes.
    #[command(internal)]
    Notes(Edit),
    /// Shows an unavailable field.
    Locked(String),
    /// Shows an unavailable number.
    LockedNumber(u32),
    /// Shows unavailable keys.
    LockedKeys(Option<Shortcut>),
    /// Shows an unavailable calendar.
    LockedDay(Date),
    /// Shows an unavailable time.
    LockedAt(Time),
    /// Shows an unavailable stay.
    LockedStay(RangeInclusive<Date>),
    /// Shows unavailable tags.
    LockedTags(Vec<String>),
    /// Shows an unavailable editor.
    #[command(internal)]
    LockedNotes(Edit),
    /// Sets a game's key.
    #[command(internal)]
    Key(Option<KeyCode>),
    /// Shows an unavailable key.
    #[command(internal)]
    LockedKey(Option<KeyCode>),
    /// Sets the color of the ink.
    Ink(Color),
    /// Shows an unavailable color.
    LockedInk(Color),
    /// Sets the font.
    Font(FontFamily),
    /// Sets the size of the font.
    Points(u32),
    /// Shows an unavailable font.
    LockedFont(FontFamily),
    /// Sets the picture.
    #[command(internal)]
    Picture(Option<FileRef>),
    /// Shows an unavailable picture.
    #[command(internal)]
    LockedPicture(Option<FileRef>),
    /// Sets the folder to save in.
    #[command(internal)]
    SaveIn(Option<FileRef>),
}

impl Component for Fields {
    type Command = FieldsCommand;

    fn view(&self) -> Element<FieldsCommand> {
        let day = self.date.unwrap_or_else(|| some_day(15));
        let stay = self.stay.0..=self.stay.1;
        let token = |_: &Fields, tag: &String| TokenLook::new(tag.clone());
        let fruits = |_: &Fields, _: &str| ["Apple", "Pear"].map(Suggestion::new).into();
        let editor = |document, command: fn(Edit) -> FieldsCommand| {
            text_editor(document, command)
                .accessible_name(t!("fields-editor"))
                .height(Length::Fixed(72.0))
        };
        col![
            beside(
                t!("caption-text"),
                text_field(&self.name, FieldsCommand::Name).placeholder(t!("fields-name-hint")),
                text_field(&self.name, FieldsCommand::Locked),
            ),
            beside(
                t!("caption-error"),
                text_field(&self.name, FieldsCommand::Name).error(Some(t!("fields-bad"))),
                text_field(&self.name, FieldsCommand::Locked).error(Some(t!("fields-bad"))),
            ),
            beside(
                t!("caption-note"),
                col![
                    text_field(&self.name, FieldsCommand::Name).description(t!("fields-note")),
                    text(t!("fields-note")).caption(),
                ],
                col![
                    text_field(&self.name, FieldsCommand::Locked).description(t!("fields-note")),
                    text(t!("fields-note")).caption(),
                ],
            ),
            beside(
                t!("caption-search"),
                search_field(&self.query, FieldsCommand::Query),
                search_field(&self.query, FieldsCommand::Locked),
            ),
            shown(
                t!("caption-secret"),
                password_field(&self.password, FieldsCommand::Password)
                    .accessible_name(t!("fields-secret")),
            ),
            beside(
                t!("caption-number"),
                number_field(self.count, FieldsCommand::Count).unit(t!("fields-unit")),
                number_field(self.count, FieldsCommand::LockedNumber).unit(t!("fields-unit")),
            ),
            beside(
                t!("caption-stepper"),
                stepper(self.copies, FieldsCommand::Copies),
                stepper(self.copies, FieldsCommand::LockedNumber),
            ),
            beside(
                t!("caption-area"),
                text_area(&self.letter, FieldsCommand::Letter),
                text_area(&self.letter, FieldsCommand::Locked),
            ),
            beside(
                t!("caption-code"),
                text_field(&self.code, FieldsCommand::Code).pattern(InputPattern::code(&[4, 4])),
                text_field(&self.code, FieldsCommand::Locked).pattern(InputPattern::code(&[4, 4])),
            ),
            beside(
                t!("caption-address"),
                text_field(&self.address, FieldsCommand::Address)
                    .pattern(InputPattern::IpAddressPrefix),
                text_field(&self.address, FieldsCommand::Locked)
                    .pattern(InputPattern::IpAddressPrefix),
            ),
            beside(
                t!("caption-keys"),
                shortcut_field(self.keys, FieldsCommand::Keys).taken_by(|keys| {
                    (keys.to_string() == "Super+E").then(|| Taken {
                        name: t!("fields-files"),
                        take: Some(FieldsCommand::Keys(Some(*keys))),
                    })
                }),
                shortcut_field(self.keys, FieldsCommand::LockedKeys),
            ),
            beside(
                t!("caption-date"),
                calendar(day, FieldsCommand::Day),
                calendar(day, FieldsCommand::LockedDay),
            ),
            shown(
                t!("caption-days"),
                calendar(day, FieldsCommand::Day)
                    .marked([-6, -5, -3, -2].map(|back| day.plus_days(back)))
                    .tiles(),
            ),
            beside(
                t!("caption-day"),
                date_field(day, FieldsCommand::Day),
                date_field(day, FieldsCommand::LockedDay),
            ),
            beside(
                t!("caption-time"),
                time_field(self.time, FieldsCommand::At),
                time_field(self.time, FieldsCommand::LockedAt),
            ),
            beside(
                t!("caption-day-range"),
                date_range_field(stay.clone(), FieldsCommand::Stay)
                    .shortcuts([RangeShortcut::LastDays(7), RangeShortcut::ThisMonth]),
                date_range_field(stay, FieldsCommand::LockedStay),
            ),
            beside(
                t!("caption-token"),
                token_field(&self.tags, FieldsCommand::Tags, token),
                token_field(&self.tags, FieldsCommand::LockedTags, token),
            ),
            beside(
                t!("caption-combo"),
                combo_field(&self.fruit, FieldsCommand::Fruit, fruits),
                combo_field(&self.fruit, FieldsCommand::Locked, fruits),
            ),
            beside(
                t!("caption-editor"),
                editor(&self.notes, FieldsCommand::Notes),
                editor(&self.notes, FieldsCommand::LockedNotes),
            ),
            beside(
                t!("caption-key"),
                key_field(self.key, FieldsCommand::Key)
                    .first(Some(KeyCode::Space))
                    .used_by(|key| (key == KeyCode::KeyP).then(|| t!("fields-other-key")))
                    .accessible_name(t!("fields-fire")),
                key_field(self.key, FieldsCommand::LockedKey).accessible_name(t!("fields-fire")),
            ),
            beside(
                t!("caption-color"),
                color_well(self.ink, FieldsCommand::Ink)
                    .alpha()
                    .readable_on(Token::Background)
                    .eyedropper(),
                color_well(self.ink, FieldsCommand::LockedInk),
            ),
            beside(
                t!("caption-font"),
                font_field(&self.font, FieldsCommand::Font)
                    .size(self.points, FieldsCommand::Points),
                font_field(&self.font, FieldsCommand::LockedFont),
            ),
            beside(
                t!("caption-file"),
                file_field(self.picture.clone(), FieldsCommand::Picture)
                    .kinds([FileKind::Image])
                    .clearable()
                    .accessible_name(t!("fields-photo")),
                file_field(self.picture.clone(), FieldsCommand::LockedPicture)
                    .unavailable(Some(t!("unavailable-reason")))
                    .accessible_name(t!("fields-photo")),
            ),
            shown(
                t!("caption-folder"),
                folder_field(self.folder.clone(), FieldsCommand::SaveIn)
                    .accessible_name(t!("fields-saved-in")),
            ),
            shown(
                t!("caption-read-only"),
                text_editor(&self.terms, FieldsCommand::Notes)
                    .read_only(true)
                    .accessible_name(t!("fields-terms"))
                    .height(Length::Fixed(72.0))
            ),
        ]
    }

    fn run(&mut self, command: FieldsCommand, _cx: &mut Cx<Fields>) {
        match command {
            FieldsCommand::Name(name) => self.name = name,
            FieldsCommand::Query(query) => self.query = query,
            FieldsCommand::Password(password) => self.password = password,
            FieldsCommand::Count(count) => self.count = count,
            FieldsCommand::Copies(copies) => self.copies = copies,
            FieldsCommand::Letter(letter) => self.letter = letter,
            FieldsCommand::Code(code) => self.code = code,
            FieldsCommand::Address(address) => self.address = address,
            FieldsCommand::Keys(keys) => self.keys = keys,
            FieldsCommand::Day(day) => self.date = Some(day),
            FieldsCommand::At(time) => self.time = time,
            FieldsCommand::Stay(stay) => self.stay = (*stay.start(), *stay.end()),
            FieldsCommand::Tags(tags) => self.tags = tags,
            FieldsCommand::Fruit(fruit) => self.fruit = fruit,
            // An edit of a text the person no longer sees changes nothing.
            FieldsCommand::Notes(edit) => _ = self.notes.apply(edit),
            FieldsCommand::Key(key) => self.key = key,
            FieldsCommand::Ink(ink) => self.ink = ink,
            FieldsCommand::Font(font) => self.font = font,
            FieldsCommand::Points(points) => self.points = points,
            FieldsCommand::Picture(picture) => self.picture = picture,
            FieldsCommand::SaveIn(folder) => self.folder = folder,
            FieldsCommand::Locked(_)
            | FieldsCommand::LockedNumber(_)
            | FieldsCommand::LockedKeys(_)
            | FieldsCommand::LockedDay(_)
            | FieldsCommand::LockedAt(_)
            | FieldsCommand::LockedStay(_)
            | FieldsCommand::LockedTags(_)
            | FieldsCommand::LockedNotes(_)
            | FieldsCommand::LockedKey(_)
            | FieldsCommand::LockedInk(_)
            | FieldsCommand::LockedFont(_)
            | FieldsCommand::LockedPicture(_) => {}
        }
    }

    fn command_state(&self, command: &FieldsCommand) -> CommandState {
        match command {
            FieldsCommand::Locked(_)
            | FieldsCommand::LockedNumber(_)
            | FieldsCommand::LockedKeys(_)
            | FieldsCommand::LockedDay(_)
            | FieldsCommand::LockedAt(_)
            | FieldsCommand::LockedStay(_)
            | FieldsCommand::LockedTags(_)
            | FieldsCommand::LockedNotes(_)
            | FieldsCommand::LockedKey(_)
            | FieldsCommand::LockedInk(_)
            | FieldsCommand::LockedFont(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
