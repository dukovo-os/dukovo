// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test access`: a window that says what it holds, for the
//! boot test of the desktop's screen reader (ADRs 0880 to 0885).
//!
//! The window holds two buttons, a list of two files, and a field for
//! a passphrase. The field is protected: a reader says that it is
//! there, and never what it holds. The program draws none of them. It
//! tells the window server of them once a reader listens
//! (dukovo-accessibility(7)), and keeps a focus of its own among them:
//!
//! | Key | The program |
//! |---|---|
//! | Tab | moves its focus to the next thing, and from the last to the first |
//! | Enter | presses the thing its focus is on |
//! | Escape | closes its window, and passes |
//!
//! What a reader asks of a thing is done as a program does it: the
//! focus goes to a thing that is to have it, and a button that is
//! pressed has the reader say so (`say`).
//!
//! A person starts the program in a terminal of their desktop, so its
//! output is that terminal's, which a reader reads. It says its lines
//! in the system's log ([`crate::say_in_log`]):
//!
//! | Line | When |
//! |---|---|
//! | `step shown.` | its window shows and has the keys |
//! | `step described.` | a reader listens, and was sent all the window holds |
//! | `step focus-N.` | its focus came to the thing of the number N |
//! | `step asked-WHAT-N.` | a reader asked WHAT (`focus`, `press` or `show`) of the thing N |

use std::time::Duration;

use display_pattern::said::Said;
use reading::tree::{Node, Role, Say, State, Update};
use window_protocols::accessibility::Action;
use window_test::{Asked, Client, Heard, Open, Outcome};

use crate::{PATIENCE, say, say_in_log};

/// What the kernel starts each of the program's lines in the log with.
const THREAD: &str = "desktop-reader";

/// The window's title, the size of its own pixels where the window
/// server leaves that to the program, and the seed of its picture.
const TITLE: &str = "Reader test";
const OWN: (u32, u32) = (320, 240);
const SEED: u32 = 5;

/// The Linux codes of the keys the window takes.
const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;

/// The numbers of the things the window holds.
const WINDOW: u32 = 1;
const SAVE: u32 = 2;
const CANCEL: u32 = 3;
const FILES: u32 = 4;
const FIRST: u32 = 5;
const SECOND: u32 = 6;
const PASSPHRASE: u32 = 7;

/// The things the focus goes through, in their order.
const ORDER: [u32; 5] = [SAVE, CANCEL, FIRST, SECOND, PASSPHRASE];

/// What the protected field holds. The boot test finds it nowhere in
/// the log, where the reader's every word is.
const SECRET: &str = "never-said-8841";

/// How long the program waits for the window server to say something.
/// Everything it acts on comes from there, so nothing is lost by
/// waiting long.
const PAUSE: Duration = Duration::from_secs(5);

/// Everything the window holds.
fn nodes() -> Vec<Node> {
    let node = |id, role, name: &str| Node { id, role, name: name.to_owned(), ..Node::default() };
    vec![
        Node {
            children: vec![SAVE, CANCEL, FILES, PASSPHRASE],
            ..node(WINDOW, Role::Window, TITLE)
        },
        node(SAVE, Role::Button, "Save"),
        node(CANCEL, Role::Button, "Cancel"),
        Node { children: vec![FIRST, SECOND], ..node(FILES, Role::List, "Files") },
        node(FIRST, Role::Item, "a.txt"),
        node(SECOND, Role::Item, "b.txt"),
        Node {
            states: vec![State::Protected],
            value: SECRET.to_owned(),
            ..node(PASSPHRASE, Role::Field, "Passphrase")
        },
    ]
}

/// What the program keeps of its window for a reader.
#[derive(Debug)]
struct Held {
    /// The thing its focus is on.
    focus: u32,
    /// Whether a reader was sent all the window holds, and the focus
    /// it was last told.
    sent: bool,
    told: u32,
    /// Words the reader is to say that it was not sent yet.
    owed: Vec<Say>,
}

impl Held {
    fn new() -> Held {
        Held { focus: SAVE, sent: false, told: SAVE, owed: Vec::new() }
    }

    /// Moves the focus to the thing after the one it is on.
    fn step(&mut self) {
        let at = ORDER.iter().position(|id| *id == self.focus).unwrap_or(0);
        self.focus = ORDER[(at + 1) % ORDER.len()];
    }

    /// Presses the thing `id`: a button says that it was.
    fn press(&mut self, id: u32) {
        let pressed = nodes().into_iter().find(|node| node.id == id && node.role == Role::Button);
        if let Some(button) = pressed {
            self.owed.push(Say { text: format!("{} pressed", button.name), now: false });
        }
    }

    /// Does what a reader asked of the thing `id`.
    fn asked(&mut self, id: u32, action: Action) {
        match action {
            Action::Focus if ORDER.contains(&id) => self.focus = id,
            Action::Press => self.press(id),
            // Nothing is drawn, so nothing scrolls into sight, and
            // nothing here takes a value or has children to show.
            _ => {}
        }
    }

    /// What a reader is to be sent now, where `wanted` says whether
    /// one listens: all the window holds the first time, and from then
    /// on where the focus is and what is to be said.
    fn update(&mut self, wanted: bool) -> Option<Update> {
        if !wanted {
            // Whoever listens next is sent everything, and none of
            // what was to be said to the one before.
            (self.sent, self.owed) = (false, Vec::new());
            return None;
        }
        let say = std::mem::take(&mut self.owed);
        let whole = !std::mem::replace(&mut self.sent, true);
        let moved = whole || self.focus != self.told;
        self.told = self.focus;
        if !moved && say.is_empty() {
            return None;
        }
        Some(Update {
            root: whole.then_some(WINDOW),
            focus: moved.then_some(self.focus),
            nodes: if whole { nodes() } else { Vec::new() },
            say,
        })
    }
}

/// The side the window's own pixels have, where the window server asks
/// for `asked` and 0 leaves the side to the program.
fn side(asked: i32, own: u32) -> u32 {
    u32::try_from(asked).ok().filter(|side| *side > 0).unwrap_or(own)
}

/// What the lines in the log call `action`.
fn named(action: Action) -> &'static str {
    match action {
        Action::Focus => "focus",
        Action::Press => "press",
        Action::Show => "show",
        Action::SetValue => "set-value",
        Action::Increment => "increment",
        Action::Decrement => "decrement",
        Action::Expand => "expand",
        Action::Collapse => "collapse",
        Action::SetSelection => "set-selection",
        Action::ShowMenu => "show-menu",
        Action::Run => "run",
    }
}

/// Shows the window and serves it until Escape or its close button.
pub fn run() -> Outcome {
    say_in_log(THREAD)?;
    let mut client = Client::of_environment()?;
    client.open(Open::default())?;
    client.title(TITLE)?;
    let (width, height, _) = client.asked();
    client.show((side(width, OWN.0), side(height, OWN.1)), SEED)?;
    client.wait(PATIENCE, |heard| (*heard == Heard::Keyboard(true)).then_some(()))?;
    client.describe()?;
    say(&Said::Step("shown".to_owned()));
    let mut held = Held::new();
    loop {
        let before = held.focus;
        for heard in client.take_heard() {
            match heard {
                Heard::Size { width, height, .. } => {
                    client.show((side(width, OWN.0), side(height, OWN.1)), SEED)?;
                }
                Heard::Key { code: KEY_TAB, pressed: true } => held.step(),
                Heard::Key { code: KEY_ENTER, pressed: true } => held.press(held.focus),
                Heard::Key { code: KEY_ESC, pressed: true } | Heard::Close => return Ok(()),
                _ => {}
            }
        }
        let (wanted, asked) = client.described_now()?;
        for Asked { node: id, action, .. } in asked {
            say(&Said::Step(format!("asked-{}-{id}", named(action))));
            held.asked(id, action);
        }
        if held.focus != before {
            say(&Said::Step(format!("focus-{}", held.focus)));
        }
        let whole = wanted && !held.sent;
        if let Some(update) = held.update(wanted) {
            let update = String::from_utf8(update.written());
            client.update(&update.map_err(|err| format!("the update: {err}"))?, None)?;
        }
        if whole {
            say(&Said::Step("described".to_owned()));
        }
        client.listen(PAUSE)?;
    }
}

#[cfg(test)]
mod tests {
    use reading::tree::Tree;

    use super::*;

    #[test]
    fn a_reader_is_sent_everything_once_and_then_the_focus_and_what_to_say() {
        let mut held = Held::new();
        // Nobody listens: nothing is built, whatever happens.
        held.step();
        held.press(CANCEL);
        assert_eq!(held.update(false), None);
        let whole = held.update(true).unwrap();
        assert_eq!((whole.root, whole.focus, whole.nodes.len()), (Some(WINDOW), Some(CANCEL), 7));
        // What was pressed before the reader listened is not said.
        assert!(whole.say.is_empty());
        assert_eq!(held.update(true), None);
        held.step();
        let moved = held.update(true).unwrap();
        assert_eq!((moved.root, moved.focus, moved.nodes.len()), (None, Some(FIRST), 0));
        held.press(SAVE);
        let said = held.update(true).unwrap();
        assert_eq!(said.focus, None);
        assert_eq!(said.say, [Say { text: "Save pressed".to_owned(), now: false }]);
        // Another reader is sent everything again.
        assert_eq!(held.update(false), None);
        assert_eq!(held.update(true).unwrap().nodes.len(), 7);
    }

    #[test]
    fn the_focus_goes_around_the_things_and_where_a_reader_asks() {
        let mut held = Held::new();
        let mut went = Vec::new();
        for _ in 0..ORDER.len() {
            held.step();
            went.push(held.focus);
        }
        assert_eq!(went, [CANCEL, FIRST, SECOND, PASSPHRASE, SAVE]);
        held.asked(SECOND, Action::Focus);
        assert_eq!(held.focus, SECOND);
        // The list and the window take no focus, and nothing scrolls.
        held.asked(FILES, Action::Focus);
        held.asked(SAVE, Action::Show);
        assert_eq!((held.focus, held.owed.len()), (SECOND, 0));
        // A button says it was pressed, and a file does not.
        held.asked(CANCEL, Action::Press);
        held.asked(FIRST, Action::Press);
        assert_eq!(held.owed, [Say { text: "Cancel pressed".to_owned(), now: false }]);
    }

    #[test]
    fn the_window_is_a_tree_a_reader_reads_with_the_field_protected() {
        let mut tree = Tree::default();
        let update = Update::read(&Held::new().update(true).unwrap().written()).unwrap();
        tree.apply(update);
        assert_eq!(tree.order(), [WINDOW, SAVE, CANCEL, FILES, FIRST, SECOND, PASSPHRASE]);
        assert_eq!(tree.focus().map(|node| node.name.as_str()), Some("Save"));
        let said = reading::says::of(&tree, PASSPHRASE);
        assert!(said.contains("Passphrase") && !said.contains(SECRET), "{said}");
    }
}
