// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader says of a screen.
//!
//! [`page`] is the page whole, as it is read when it appears; [`control`]
//! is one control, as it is read when the focus moves to it. Both are
//! built from the [`View`], which holds a password field's number of
//! characters and nothing else of them, so no string made here can
//! hold a character of a password: a field is read as its label and
//! its count. The words match what [`crate::draw`] shows.

use crate::draw::{KEEP_WORDS, NEW_PASSWORD_HEADING, PROMPT_FOOT, SECURE_KEY_WORDS, button_words};
use crate::view::{
    Button, Control, DriveKey, Entry, Field, FieldText, FieldView, Line, Mark, Page, Prompt,
    Purpose, View,
};

/// The page whole: what it is, who it is for, each control with its
/// state, the lines under them and the notice, one on each line.
pub fn page(view: &View) -> String {
    let mut said = Vec::new();
    match &view.page {
        Page::People(_) => said.push("Choose who signs in".to_owned()),
        Page::Panel(panel) => {
            said.push(
                match panel.purpose {
                    Purpose::SignIn => "Sign in",
                    Purpose::Unlock => "Locked",
                }
                .to_owned(),
            );
            if let Some(person) = &panel.person {
                said.push(format!("{}, account {}", person.shown, person.account));
            }
            if panel.needs_secure_key {
                said.push(SECURE_KEY_WORDS.to_owned());
            }
            if panel.checking {
                said.push("Checking".to_owned());
            }
        }
        Page::NewPassword(new) => {
            said.push(NEW_PASSWORD_HEADING.to_owned());
            said.push(format!("{}, account {}", new.person.shown, new.person.account));
            if new.checking {
                said.push("Checking".to_owned());
            }
        }
        Page::Secure(secure) => {
            said.push("The system's own screen".to_owned());
            said.push(match &secure.signed_in_as {
                Some(who) => format!("Signed in as {who}"),
                None => "No one is signed in here".to_owned(),
            });
        }
        Page::ChangePassword(change) => {
            said.push(Button::ChangePassword.words().to_owned());
            said.push(format!("{}, account {}", change.person.shown, change.person.account));
            if change.checking {
                said.push("Checking".to_owned());
            }
        }
        Page::PowerCheck(check) => {
            said.push(check.heading.clone());
            said.push(check.words.clone());
            if check.checking {
                said.push("Checking".to_owned());
            }
        }
        Page::Note(note) => said.push(note.words.clone()),
        Page::Unfinished(page) => {
            said.push(page.heading.clone());
            said.extend(page.percent.map(|percent| format!("{percent} percent done")));
            said.push(page.words.clone());
        }
        Page::Prompt(prompt) => {
            said.push(prompt.heading.clone());
            said.extend(prompt.command.iter().map(|command| command.shown.clone()));
            if let Some(files) = &prompt.files {
                said.extend(files.names.iter().chain(&files.places).cloned());
                said.extend(files.warnings.iter().map(|words| format!("Warning: {words}")));
            }
            said.extend(prompt.asked_by.iter().cloned());
            said.push(if prompt.warning {
                format!("Warning: {}", prompt.words)
            } else {
                prompt.words.clone()
            });
        }
    }
    said.extend(
        view.controls().into_iter().filter(|&at| on_the_page(at)).map(|at| control(view, at)),
    );
    said.extend(lines(&view.page).iter().map(line_words));
    if let Page::Prompt(prompt) = &view.page {
        if prompt.checking {
            said.push("Checking".to_owned());
        }
        said.push(PROMPT_FOOT.to_owned());
    }
    said.extend(view.notice.iter().cloned());
    said.join("\n")
}

/// One control, as it is read when the focus is on it: its name, its
/// state if it has one, and what kind of control it is.
pub fn control(view: &View, control: Control) -> String {
    match control {
        Control::Tile(at) => match tile(view, at) {
            Some((shown, Some(under))) => format!("{shown}, {}, button", under.to_lowercase()),
            Some((shown, None)) => format!("{shown}, button"),
            None => "Person, button".to_owned(),
        },
        Control::TilesBefore => "Earlier people, button".to_owned(),
        Control::TilesAfter => "Later people, button".to_owned(),
        Control::Field(field) => field_words(field, field_view(view, field)),
        Control::Go => match &view.page {
            Page::Panel(panel) if panel.purpose == Purpose::Unlock => "Unlock, button".to_owned(),
            Page::Prompt(prompt) => {
                format!("{}, button", prompt.choices.first().map_or("Go", |first| first.words()))
            }
            _ => "Sign in, button".to_owned(),
        },
        Control::Keep => {
            let kept = matches!(
                &view.page,
                Page::Prompt(Prompt { key: Some(DriveKey { keep: Some(true), .. }), .. })
            );
            let state = if kept { "ticked" } else { "not ticked" };
            format!("{KEEP_WORDS}, {state}, tick box")
        }
        Control::Button(button) => format!("{}, button", button_words(view, button)),
        Control::Aids => "Accessibility, button".to_owned(),
        Control::Aid(aid) => {
            let on = view.corners.aids.is_some_and(|aids| aids[aid.index()]);
            format!("{}, {}, switch", aid.words(), if on { "on" } else { "off" })
        }
        Control::Layout => format!("Keyboard layout {}, button", view.corners.layout),
        Control::Battery => match &view.corners.battery {
            Some(battery) => battery.words.clone(),
            None => "Battery".to_owned(),
        },
        Control::Power => "Power, button".to_owned(),
        Control::Sleep => "Sleep, menu item".to_owned(),
        Control::PowerItem(item) => format!("{}, menu item", item.words()),
    }
}

/// Whether the control is the page's own, not one of the corners'.
fn on_the_page(control: Control) -> bool {
    !matches!(
        control,
        Control::Aids
            | Control::Aid(_)
            | Control::Layout
            | Control::Battery
            | Control::Power
            | Control::Sleep
            | Control::PowerItem(_)
    )
}

/// The name and the line under it, of tile `at`.
fn tile(view: &View, at: usize) -> Option<(&str, Option<&'static str>)> {
    let Page::People(people) = &view.page else { return None };
    people.tiles.get(at).map(|tile| (tile.shown.as_str(), tile.under()))
}

/// The field the page shows as `field`.
fn field_view(view: &View, field: Field) -> Option<&FieldView> {
    let found = |candidate: &&FieldView| candidate.field == field;
    match &view.page {
        Page::Panel(panel) => panel.name.iter().chain(password_of(&panel.password)).find(found),
        Page::NewPassword(new) => [&new.new, &new.again].into_iter().find(found),
        Page::ChangePassword(change) => change.fields.iter().find(found),
        Page::PowerCheck(check) => check.administrator.iter().flatten().find(found),
        Page::Prompt(prompt) => prompt.password.iter().find(found),
        Page::People(_) | Page::Secure(_) | Page::Note(_) | Page::Unfinished(_) => None,
    }
}

/// The field of a panel's entry, if it is one.
fn password_of(entry: &Entry) -> Option<&FieldView> {
    match entry {
        Entry::Field(field) => Some(field),
        Entry::Button | Entry::AskForTime => None,
    }
}

/// What a field is read as: its label, how much it holds, and that it
/// is a field. A hidden field holds characters that are counted and
/// never read.
fn field_words(field: Field, view: Option<&FieldView>) -> String {
    let label = field.label();
    let held = match view.map(|view| &view.text) {
        None => "empty".to_owned(),
        Some(FieldText::Hidden(0)) => "empty".to_owned(),
        Some(FieldText::Hidden(1)) => "1 character".to_owned(),
        Some(FieldText::Hidden(count)) => format!("{count} characters"),
        Some(FieldText::Shown(text)) if text.is_empty() => "empty".to_owned(),
        Some(FieldText::Shown(text)) => text.clone(),
    };
    format!("{label}, {held}, field")
}

/// The lines under the page's fields.
fn lines(page: &Page) -> &[Line] {
    match page {
        Page::Panel(panel) => &panel.lines,
        Page::NewPassword(new) => &new.lines,
        Page::ChangePassword(change) => &change.lines,
        Page::PowerCheck(check) => &check.lines,
        Page::Prompt(prompt) => &prompt.lines,
        Page::People(_) | Page::Secure(_) | Page::Note(_) | Page::Unfinished(_) => &[],
    }
}

/// A line as it is read: a warning says so before its words.
fn line_words(line: &Line) -> String {
    match line.mark {
        Mark::Warning => format!("Warning, {}", line.words),
        Mark::Plain | Mark::Wrong | Mark::Wait => line.words.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;
    use crate::view::{
        Aid, ChangePassword, Command, Corners, Files, Leaving, NewPassword, Note, Panel, People,
        Person, PowerCheck, PowerItem, Secure, TileView, Unfinished,
    };

    fn person() -> Person {
        Person { shown: "Ana Lima".into(), account: "ana".into(), picture: None }
    }

    fn hidden(field: Field, count: usize) -> FieldView {
        FieldView { field, text: FieldText::Hidden(count) }
    }

    fn view(page: Page) -> View {
        View {
            time: "9:41".into(),
            date: "Friday, December 11".into(),
            page,
            corners: Corners { layout: "EN".into(), aids: None, power_menu: false, battery: None },
            focus: None,
            notice: None,
            level: None,
        }
    }

    fn panel(count: usize) -> Page {
        Page::Panel(Panel {
            purpose: Purpose::SignIn,
            person: Some(person()),
            name: None,
            password: Entry::Field(hidden(Field::Password, count)),
            lines: vec![Line { mark: Mark::Warning, words: "Caps Lock is on".into() }],
            other_way: None,
            needs_secure_key: false,
            checking: false,
            back: true,
        })
    }

    fn prompt(count: usize) -> Prompt {
        Prompt {
            heading: "Terminal wants to run a command as administrator".into(),
            command: Some(Command { shown: "service restart sshd \u{2026}".into(), cut: true }),
            files: None,
            asked_by: Some("Asked by elevate, started in Terminal by ana".into()),
            words: "Type ana's password to allow it.".into(),
            warning: false,
            password: Some(hidden(Field::Password, count)),
            key: None,
            other_way: None,
            lines: Vec::new(),
            choices: vec![Button::Allow, Button::Cancel],
            checking: false,
            keyboard: None,
        }
    }

    #[test]
    fn a_tile_is_read_with_whether_the_person_is_signed_in() {
        let tiles = ["Ana Lima", "Ben Ortiz"].map(|shown| TileView {
            shown: shown.into(),
            account: "x".into(),
            signed_in: shown == "Ana Lima",
            picture: None,
            guest: None,
        });
        let screen = view(Page::People(People { tiles: tiles.to_vec(), first: 0 }));
        assert_eq!(control(&screen, Control::Tile(0)), "Ana Lima, signed in, button");
        assert_eq!(control(&screen, Control::Tile(1)), "Ben Ortiz, button");
        let said = page(&screen);
        assert!(said.contains("Choose who signs in") && said.contains("Ben Ortiz, button"));
    }

    #[test]
    fn a_password_field_is_read_as_its_label_and_its_count() {
        let field = Control::Field(Field::Password);
        assert_eq!(control(&view(panel(9)), field), "Password, 9 characters, field");
        assert_eq!(control(&view(panel(1)), field), "Password, 1 character, field");
        assert_eq!(control(&view(panel(0)), field), "Password, empty, field");
    }

    #[test]
    fn the_corners_are_read_with_the_state_of_each_switch() {
        let mut screen = view(panel(0));
        screen.corners.aids = Some([false, true, false, false, false]);
        assert_eq!(control(&screen, Control::Aid(Aid::ScreenReader)), "Screen reader, off, switch");
        assert_eq!(control(&screen, Control::Aid(Aid::Magnifier)), "Magnifier, on, switch");
        assert_eq!(control(&screen, Control::Layout), "Keyboard layout EN, button");
        screen.corners.battery = Some(crate::view::Battery {
            percent: 72,
            charging: false,
            words: "72%, about 3 h 10 min left".into(),
        });
        assert_eq!(control(&screen, Control::Battery), "72%, about 3 h 10 min left");
        assert_eq!(control(&screen, Control::PowerItem(PowerItem::Restart)), "Restart, menu item");
        assert_eq!(control(&screen, Control::Button(Button::Back)), "Back, button");
        assert!(
            Aid::ALL.iter().all(|&aid| control(&screen, Control::Aid(aid)).ends_with("switch"))
        );
    }

    #[test]
    fn a_page_is_read_whole_with_its_lines_and_its_notice() {
        let mut screen = view(panel(3));
        screen.notice = Some("This is the system's own screen.".into());
        let said = page(&screen);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], "Sign in");
        assert_eq!(lines[1], "Ana Lima, account ana");
        assert!(lines.contains(&"Password, 3 characters, field"));
        assert!(lines.contains(&"Warning, Caps Lock is on"));
        assert_eq!(lines.last(), Some(&"This is the system's own screen."));
    }

    /// Every kind of page with a password field that holds `count`
    /// characters.
    fn pages_with_passwords(count: usize) -> Vec<Page> {
        let name =
            FieldView { field: Field::AdministratorName, text: FieldText::Shown("ana".into()) };
        vec![
            panel(count),
            Page::NewPassword(NewPassword {
                person: person(),
                new: hidden(Field::New, count),
                again: hidden(Field::Again, count),
                lines: Vec::new(),
                checking: false,
            }),
            Page::ChangePassword(ChangePassword {
                person: person(),
                fields: [
                    hidden(Field::Current, count),
                    hidden(Field::New, count),
                    hidden(Field::Again, count),
                ],
                lines: Vec::new(),
                checking: false,
            }),
            Page::PowerCheck(PowerCheck {
                action: PowerItem::ShutDown,
                heading: "2 other people are signed in".into(),
                words: "They may lose work that is not saved.".into(),
                administrator: Some([name, hidden(Field::AdministratorPassword, count)]),
                lines: Vec::new(),
                checking: false,
            }),
            Page::Secure(Secure {
                signed_in_as: Some("Ana Lima (ana)".into()),
                choices: vec![Button::Lock, Button::Cancel],
            }),
            Page::Note(Note { words: "The desktop is starting.".into(), button: None }),
            Page::Prompt(prompt(count)),
        ]
    }

    #[test]
    fn no_character_of_a_password_is_ever_said() {
        let mut secret = Secret::new();
        let typed = "\u{df}\u{2603}\u{a7}\u{416}";
        assert!(typed.chars().all(|letter| secret.push(letter)));
        for page_of in pages_with_passwords(secret.chars()) {
            let mut screen = view(page_of);
            screen.corners.aids = Some([true; 5]);
            screen.corners.power_menu = true;
            let mut said = vec![page(&screen)];
            said.extend(screen.controls().into_iter().map(|at| control(&screen, at)));
            for words in said {
                assert!(
                    typed.chars().all(|letter| !words.contains(letter)),
                    "a password character in {words:?}"
                );
            }
        }
        let screen = view(panel(secret.chars()));
        assert_eq!(
            control(&screen, Control::Field(Field::Password)),
            "Password, 4 characters, field"
        );
    }

    #[test]
    fn a_name_is_read_as_typed_and_a_page_that_waits_says_so() {
        let mut waiting = view(panel(2));
        let Page::Panel(panel) = &mut waiting.page else { unreachable!() };
        panel.checking = true;
        panel.needs_secure_key = true;
        let said = page(&waiting);
        assert!(said.contains("Checking") && said.contains(SECURE_KEY_WORDS));
        let administrator = view(pages_with_passwords(0).remove(3));
        assert_eq!(
            control(&administrator, Control::Field(Field::AdministratorName)),
            "Administrator, ana, field"
        );
    }

    #[test]
    fn a_prompt_is_read_whole_from_its_heading_to_the_foot() {
        let screen = view(Page::Prompt(prompt(5)));
        let said = page(&screen);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(
            lines,
            [
                "Terminal wants to run a command as administrator",
                "service restart sshd \u{2026}",
                "Asked by elevate, started in Terminal by ana",
                "Type ana's password to allow it.",
                "Show all, button",
                "Password, 5 characters, field",
                "Allow, button",
                "Allow, button",
                "Cancel, button",
                PROMPT_FOOT,
            ]
        );
    }

    #[test]
    fn a_prompt_about_files_reads_each_of_them_and_every_warning() {
        let mut asked = prompt(0);
        (asked.command, asked.asked_by) = (None, None);
        asked.heading = "Copy 2 files into the system's settings?".into();
        asked.files = Some(Files {
            names: vec!["fonts.conf, 3 KB".into(), "local.conf, 1 KB".into()],
            places: vec!["from Downloads to /system/settings/fonts".into()],
            warnings: vec!["This changes how Dukovo works for everyone here.".into()],
        });
        let said = page(&view(Page::Prompt(asked)));
        let lines: Vec<&str> = said.lines().take(6).collect();
        assert_eq!(
            lines,
            [
                "Copy 2 files into the system's settings?",
                "fonts.conf, 3 KB",
                "local.conf, 1 KB",
                "from Downloads to /system/settings/fonts",
                "Warning: This changes how Dukovo works for everyone here.",
                "Type ana's password to allow it.",
            ]
        );
    }

    #[test]
    fn running_work_is_read_with_how_much_is_done_and_each_answer() {
        let said = page(&view(Page::Unfinished(Unfinished {
            heading: "Copying 214 files is not finished".into(),
            words: "Dukovo can restart when it is done.".into(),
            percent: Some(64),
            leaving: Leaving::Restart,
        })));
        assert_eq!(
            said.lines().collect::<Vec<_>>(),
            [
                "Copying 214 files is not finished",
                "64 percent done",
                "Dukovo can restart when it is done.",
                "Stop it and restart, button",
                "Stay, button",
                "Restart when done, button",
            ]
        );
    }

    #[test]
    fn a_warning_is_read_as_one_and_a_prompt_that_waits_says_so() {
        let mut waiting = prompt(0);
        waiting.warning = true;
        waiting.checking = true;
        waiting.command = None;
        let screen = view(Page::Prompt(waiting));
        let said = page(&screen);
        assert!(said.contains("Warning: Type ana's password to allow it."));
        let lines: Vec<&str> = said.lines().collect();
        let checking = lines.iter().position(|&line| line == "Checking").unwrap();
        assert_eq!(lines[checking + 1], PROMPT_FOOT);
        assert!(!said.contains("Allow, button"));
    }

    #[test]
    fn the_go_arrow_of_a_prompt_says_what_the_first_choice_does() {
        let screen = view(Page::Prompt(prompt(0)));
        assert_eq!(control(&screen, Control::Go), "Allow, button");
        assert_eq!(control(&screen, Control::Button(Button::ShowAll)), "Show all, button");
        assert_eq!(control(&screen, Control::Field(Field::Password)), "Password, empty, field");
    }

    #[test]
    fn a_locked_drives_prompt_is_read_with_its_tick_box() {
        let drive = Prompt {
            heading: "Unlock Old laptop".into(),
            command: None,
            asked_by: None,
            words: "465 GB, locked with BitLocker.".into(),
            password: Some(hidden(Field::DrivePassword, 2)),
            key: Some(DriveKey { keep: Some(true), instead: Some(Button::UseRecoveryKey) }),
            choices: vec![Button::Unlock, Button::Cancel],
            ..prompt(0)
        };
        let said = page(&view(Page::Prompt(drive)));
        let controls = "Password, 2 characters, field\nUnlock, button\nKeep it in my keyring, \
                        ticked, tick box\nUse the recovery key instead, button\nUnlock, button\n\
                        Cancel, button";
        assert!(said.contains(controls), "{said}");
    }
}
