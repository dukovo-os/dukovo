// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: its layout, which is the computer's (keymap(1)), how a
//! held key repeats with a field to try it in, and the keys worth knowing
//! as the desktop has them now.

use std::time::Duration;

use dukui::Attributes;
use dukui::command::uses;
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::subscription::every;

use super::shortcuts::cap::{Shows, cap};
use super::{Group, Page};
use crate::ai::Ai;
use crate::computer::{self, Outcome};
use crate::key::Key::Windows;
use crate::look::Ground;
use crate::rows::{Row, heading, link, note, own, slider};
use crate::store::Store;
use crate::whole::{self, Changing, layout_in};

/// How wide the list of the layouts and the field to try in are.
const LAYOUTS: f64 = 240.0;
const TRY: f64 = 362.0;

/// How wide a column of the keys is, and how high one of its lines.
const COLUMN: f64 = 303.0;
const LINE: f64 = 27.0;

/// The room between the two columns of the keys.
const BETWEEN: f64 = 34.0;

/// The element that says why the layout was not changed.
const REFUSED: &str = "layout-refused";

/// Makes the words for what a key does.
type Says = fn() -> Text;

/// The rows of the table that are worth knowing, with what each does.
const WORTH_KNOWING: [(&str, Says); 8] = [
    ("super_menu", || t!("key-super-menu")),
    ("switch", || t!("key-switch")),
    ("spread", || t!("key-every-window")),
    ("overview", || t!("key-desktops")),
    ("clipboard", || t!("key-clipboard")),
    ("center", || t!("key-center")),
    ("snap_left", || t!("key-half")),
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
        own("layout", [], Layout::new)
            .label(t!("layout-label"))
            .words(t!("layout-words"))
            .ai(Ai::Read)
            .reads()
            .for_everyone("keyboard.layout", t!("whole-layout"), whole::layouts_can(), None),
        slider(Windows("keyboard.repeat_delay_ms"), t!("repeat-delay"))
            .seconds()
            .ends(t!("short"), t!("long"))
            .ai(Ai::Change),
        slider(Windows("keyboard.repeat_rate"), t!("repeat-rate"))
            .a_second()
            .ends(t!("slow"), t!("fast"))
            .ai(Ai::Change),
        own("try", [], Try::new).label(t!("try-it")).ai(Ai::Read),
        heading(t!("keys-worth-knowing")),
        note(t!("super-key-note")),
        own("keys", [], Keys::new).words(t!("keys-worth-knowing")).ai(Ai::Read),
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

/// What is done with the layout.
#[derive(Clone, Debug, PartialEq)]
enum LayoutCommand {
    /// The person chose this one.
    Choose(String),
    /// It is set, or why it is not.
    Chosen(String, Outcome),
    /// The time to read what is set, which others change too.
    Look,
}

impl Commands for LayoutCommand {
    fn id(&self) -> &'static str {
        match self {
            LayoutCommand::Choose(_) => "layout.choose",
            LayoutCommand::Chosen(..) => "layout.chosen",
            LayoutCommand::Look => "layout.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            LayoutCommand::Chosen(..) | LayoutCommand::Look => Attributes::new().internal(),
            LayoutCommand::Choose(_) => Attributes::new().uses(&[uses::SYSTEM_ELEVATE]),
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

/// How often the page reads what is set while it shows.
const LOOKS: Duration = Duration::from_secs(3);

/// The computer's layout.
struct Layout {
    of: Vec<(String, String)>,
    chosen: String,
    store: Shared<Store>,
    /// Whether the person is being asked.
    asking: bool,
    refused: Option<Text>,
}

impl Layout {
    fn new(store: Shared<Store>) -> Layout {
        let chosen = layout_in(&store.get().computer().keyboard);
        Layout { of: layouts(), chosen, store, asking: false, refused: None }
    }
}

impl Component for Layout {
    type Command = LayoutCommand;

    fn subscriptions(&self) -> Subscriptions<LayoutCommand> {
        subscriptions![Some(every(LOOKS, |_| LayoutCommand::Look))]
    }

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
        let refused = self
            .refused
            .clone()
            .map(|why| text(t!("not-changed", why = why)).caption().into_element().id(REFUSED));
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
            // Against what is set by now, which may not be what shows.
            LayoutCommand::Choose(name)
                if !self.asking && name != layout_in(&self.store.get().computer().keyboard) =>
            {
                (self.asking, self.refused) = (true, None);
                let elevate = self.store.get().computer().elevate.clone();
                let words = ["keymap".to_owned(), name.clone()];
                let sets = [("keyboard.layout".to_owned(), name.clone())];
                let changing = Changing::by_administrator(&self.store.get(), sets);
                cx.spawn_blocking(
                    move || changing.made_by(|| computer::as_administrator(&elevate, &words)),
                    move |done| LayoutCommand::Chosen(name, done),
                );
            }
            LayoutCommand::Choose(_) | LayoutCommand::Look => {
                if !self.asking {
                    self.chosen = layout_in(&self.store.get().computer().keyboard);
                }
            }
            LayoutCommand::Chosen(name, done) => {
                self.asking = false;
                match done {
                    Outcome::Done => self.chosen = name,
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => {
                        cx.announce(t!("not-changed", why = why.clone()));
                        cx.scroll_into_sight(REFUSED);
                        self.refused = Some(why);
                    }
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
    let table = store.windows().key_table();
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
            let line = row![does, cap(Text::data(&keys), Shows::Plain)];
            let line = line.align(Align::Center).min_height(LINE).width(Length::Fixed(COLUMN));
            Ground::Line.under(line)
        });
        wrap(keys).spacing(BETWEEN).line_spacing(0.0)
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Keys>) {
        match command {}
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn the_keys_worth_knowing_are_as_the_person_has_them_and_one_that_is_off_is_left_out() {
        let folder = Folder::with("", "");
        let files = folder.files();
        fs::write(&files.windows.1, r#"{"keys": {"changed": {"lock": "Super+Q", "center": ""}}}"#)
            .unwrap();
        let known = known(&Store::new(files, false));
        let keys: Vec<&str> = known.iter().map(|(_, keys)| keys.as_str()).collect();
        let left = ["Super", "Alt+Tab", "Super+W", "Super+Tab", "Super+V", "Super+Left", "Super+Q"];
        assert_eq!(keys, left);
    }
}
