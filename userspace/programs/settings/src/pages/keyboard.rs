// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: its layout, which is the computer's (keymap(1)), how a
//! held key repeats with a field to try it in, and the keys worth knowing
//! as the desktop has them now.

use std::path::Path;
use std::process::{Command, Stdio};

use desktop_keys::Table;
use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;

use super::{Group, Page};
use crate::key::Key::Windows;
use crate::rows::{Row, heading, link, note, own, slider};
use crate::store::Store;

/// The command that runs another as an administrator, elevate(8).
const ELEVATE: &str = "/system/commands/elevate";

/// The most characters of why a layout was not set that are shown.
const WHY_MOST: usize = 300;

/// How wide the list of the layouts and the field to try in are.
const LAYOUTS: f64 = 340.0;
const TRY: f64 = 460.0;

/// How wide a column of the keys is.
const COLUMN: f64 = 340.0;

/// The room between the two columns of the keys.
const BETWEEN: f64 = 48.0;

/// Makes the words for what a key does.
type Says = fn() -> Text;

/// The rows of the table that are worth knowing, with what each does.
const WORTH_KNOWING: [(&str, Says); 5] = [
    ("super_menu", || t!("key-super-menu")),
    ("switch", || t!("key-switch")),
    ("snap_left", || t!("key-half")),
    ("notices", || t!("key-notices")),
    ("lock", || t!("key-lock")),
];

pub(super) const PAGE: Page = Page {
    id: "keyboard",
    group: Group::Devices,
    title: || t!("keyboard"),
    words: || t!("keyboard-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        heading(t!("typing")),
        own("layout", [], Layout::new).label(t!("layout-label")).words(t!("layout-words")),
        slider(Windows("keyboard.repeat_delay_ms"), t!("repeat-delay"))
            .seconds()
            .ends(t!("short"), t!("long")),
        slider(Windows("keyboard.repeat_rate"), t!("repeat-rate"))
            .a_second()
            .ends(t!("slow"), t!("fast")),
        own("try", [], Try::new).label(t!("try-it")),
        heading(t!("keys-worth-knowing")),
        note(t!("super-key-note")),
        own("keys", [], Keys::new).words(t!("keys-worth-knowing")),
        link(None, t!("every-key"), "shortcuts").only_with(|_| Page::named("shortcuts").is_some()),
        heading(t!("hard-to-press")).only_with(|_| Page::named("accessibility").is_some()),
        link(Some(t!("hard-to-press-note")), t!("group-accessibility"), "accessibility")
            .only_with(|_| Page::named("accessibility").is_some()),
    ]
}

/// The layouts there are, each by its name with what it calls itself.
fn layouts() -> Vec<(String, String)> {
    let named = |name: &str| {
        let layout = keymap::load(name).ok();
        layout.map_or_else(|| name.to_owned(), |layout| layout.name)
    };
    let built = keymap::LAYOUTS.iter().map(|(name, _)| (*name).to_owned());
    let own = keymap::own().into_iter();
    let mut names: Vec<String> = built.chain(own).collect();
    names.sort();
    names.dedup();
    names.into_iter().map(|name| (name.clone(), named(&name))).collect()
}

/// Sets the computer's layout to `name` by keymap(1), which `elevate`, the
/// command at [`ELEVATE`] but in tests, asks a password for.
///
/// # Errors
///
/// Why it is not set, in words for the person.
fn set_layout(elevate: &Path, name: &str) -> Result<(), Text> {
    let done = Command::new(elevate)
        .args(["keymap", name])
        .stdin(Stdio::null())
        .output()
        .map_err(|why| t!("layout-not-asked", why = why.to_string()))?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let why = said.lines().map(str::trim).rfind(|line| !line.is_empty());
    Err(why.map_or_else(
        || t!("layout-refused"),
        |why| Text::data(&why.chars().take(WHY_MOST).collect::<String>()),
    ))
}

/// What is done with the layout.
#[derive(Clone, Debug, PartialEq)]
enum LayoutCommand {
    /// The person chose this one.
    Choose(String),
    /// It is set, or why it is not.
    Chosen(String, Result<(), Text>),
}

impl Commands for LayoutCommand {
    fn id(&self) -> &'static str {
        match self {
            LayoutCommand::Choose(_) => "layout.choose",
            LayoutCommand::Chosen(..) => "layout.chosen",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            LayoutCommand::Chosen(..) => Attributes::new().internal(),
            LayoutCommand::Choose(_) => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        matches!(self, LayoutCommand::Choose(_)).then(|| t!("layout-label"))
    }
}

impl SetsValue<String> for LayoutCommand {
    fn with_value(self, value: String) -> LayoutCommand {
        match self {
            LayoutCommand::Choose(_) => LayoutCommand::Choose(value),
            other => other,
        }
    }
}

/// The computer's layout.
struct Layout {
    of: Vec<(String, String)>,
    chosen: String,
    /// Whether the person is being asked.
    asking: bool,
    refused: Option<Text>,
}

impl Layout {
    fn new(_: Shared<Store>) -> Layout {
        let chosen = keymap::chosen().unwrap_or_else(|_| keymap::DEFAULT.to_owned());
        Layout { of: layouts(), chosen, asking: false, refused: None }
    }
}

impl Component for Layout {
    type Command = LayoutCommand;

    fn view(&self) -> Element<LayoutCommand> {
        let of = self.of.clone();
        let words = move |name: &String| {
            let its = of.iter().find(|(its, _)| its == name);
            Text::data(its.map_or(name, |(_, words)| words))
        };
        let choice = dukui::choice(self.chosen.clone(), LayoutCommand::Choose)
            .of(self.of.iter().map(|(name, _)| name.clone()))
            .label(words)
            .combo()
            .width(Length::Fixed(LAYOUTS));
        let choice = row![choice, decorative("shield")].spacing(8.0).align(Align::Center);
        let refused = self.refused.clone().map(|why| text(why).caption());
        col![choice, text(t!("layout-note")).caption(), refused].spacing(Space::Tight)
    }

    fn command_state(&self, command: &LayoutCommand) -> CommandState {
        match command {
            LayoutCommand::Choose(_) if self.asking => {
                CommandState::unavailable(t!("layout-asking"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: LayoutCommand, cx: &mut Cx<Layout>) {
        match command {
            LayoutCommand::Choose(name) if name != self.chosen && !self.asking => {
                (self.asking, self.refused) = (true, None);
                let asked = name.clone();
                cx.spawn_blocking(
                    move || set_layout(Path::new(ELEVATE), &asked),
                    move |done| LayoutCommand::Chosen(name, done),
                );
            }
            LayoutCommand::Choose(_) => {}
            LayoutCommand::Chosen(name, done) => {
                self.asking = false;
                match done {
                    Ok(()) => self.chosen = name,
                    Err(why) => self.refused = Some(why),
                }
            }
        }
    }
}

/// What is done with the field to try in.
#[derive(Clone, Debug, PartialEq)]
struct Typed(String);

impl Commands for Typed {
    fn id(&self) -> &'static str {
        "keyboard.try"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(t!("try-it"))
    }
}

impl SetsValue<String> for Typed {
    fn with_value(self, value: String) -> Typed {
        Typed(value)
    }
}

/// The field in which the person tries how a held key repeats. What is in
/// it goes nowhere.
struct Try(String);

impl Try {
    fn new(_: Shared<Store>) -> Try {
        Try(String::new())
    }
}

impl Component for Try {
    type Command = Typed;

    fn view(&self) -> Element<Typed> {
        text_field(&self.0, Typed).accessible_name(t!("try-it")).width(Length::Fixed(TRY))
    }

    fn run(&mut self, typed: Typed, _: &mut Cx<Try>) {
        self.0 = typed.0;
    }
}

/// Each of the keys worth knowing that does something, with its keys.
fn known(store: &Store) -> Vec<(Text, String)> {
    let changes = store.windows().changed_keys();
    let changes = changes.iter().map(|(id, keys)| (&id[..], &keys[..]));
    let (table, _) = Table::new(changes);
    let known = WORTH_KNOWING.iter();
    known.filter_map(|(id, does)| Some((does(), table.shown(id)?))).collect()
}

/// The list of the keys does nothing.
#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }

    fn message(&self) -> Option<Text> {
        match *self {}
    }
}

/// The keys worth knowing, in two columns.
struct Keys(Shared<Store>);

impl Keys {
    fn new(store: Shared<Store>) -> Keys {
        Keys(store)
    }
}

impl Component for Keys {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        let keys = known(&self.0.get()).into_iter().map(|(does, keys)| {
            let does = text(does).width(Length::Fill);
            let keys = text(Text::data(&keys)).caption();
            row![does, keys].align(Align::Center).width(Length::Fixed(COLUMN))
        });
        wrap(keys).spacing(BETWEEN)
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Keys>) {
        match command {}
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn a_layout_is_set_by_keymap_through_elevate_and_a_refusal_is_said() {
        let folder = Folder::with("", "");
        let elevate = folder.path().join("elevate");
        let script = "#!/bin/sh\necho \"$@\" >> \"$0.asked\"\n[ \"$2\" = de ] && exit 0\n\
                      echo 'no password' >&2; exit 1\n";
        fs::write(&elevate, script).unwrap();
        fs::set_permissions(&elevate, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(set_layout(&elevate, "de"), Ok(()));
        let why = set_layout(&elevate, "fr").unwrap_err();
        assert_eq!(why.in_english(), "no password");
        let asked = fs::read_to_string(folder.path().join("elevate.asked")).unwrap();
        assert_eq!(asked, "keymap de\nkeymap fr\n");
        assert!(set_layout(Path::new("/nowhere"), "de").is_err());
    }

    #[test]
    fn the_keys_worth_knowing_are_as_the_person_has_them_and_one_that_is_off_is_left_out() {
        let folder = Folder::with("", "");
        let files = folder.files();
        fs::write(&files.windows.1, r#"{"keys": {"changed": {"lock": "Super+Q", "notices": ""}}}"#)
            .unwrap();
        let known = known(&Store::new(files, false));
        let keys: Vec<&str> = known.iter().map(|(_, keys)| keys.as_str()).collect();
        assert_eq!(keys, ["Super", "Alt+Tab", "Super+Left", "Super+Q"]);
    }
}
