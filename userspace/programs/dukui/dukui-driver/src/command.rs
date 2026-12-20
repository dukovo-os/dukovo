// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands of the driver's command line, and what each does.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use input::abi::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use window_protocols::client::{NotSent, TestInput, TextInputSaid, WindowsSaid};
use window_protocols::test_input::Axis;

use crate::driver::{Driver, Error};
use crate::keys::{self, Chord};
use crate::tree::{self, Found};

/// How long `wait` waits if it is given no time.
const PATIENCE: Duration = Duration::from_secs(10);

/// Where a window's geometry starts on the desktop, in logical pixels:
/// x and y.
type Corner = (i32, i32);

/// How long the window server has to send a window's tree.
const TREE_PATIENCE: Duration = Duration::from_secs(10);

/// The pointer's buttons `click` knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The left button, which is the primary one.
    Left,
    /// The right button.
    Right,
    /// The middle button, the wheel's.
    Middle,
}

impl Button {
    /// The button `name` names, as `click` spells it.
    fn named(name: &str) -> Option<Button> {
        match name {
            "left" => Some(Button::Left),
            "right" => Some(Button::Right),
            "middle" => Some(Button::Middle),
            _ => None,
        }
    }

    /// The evdev code of the button.
    pub const fn code(self) -> u16 {
        match self {
            Button::Left => BTN_LEFT,
            Button::Right => BTN_RIGHT,
            Button::Middle => BTN_MIDDLE,
        }
    }
}

/// What the driver is asked to do.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// Say each window, and which has the keyboard.
    Windows,
    /// Wait for a window of the app, and say its number.
    Wait {
        /// The app ID the window has.
        app_id: String,
        /// How long to wait for it.
        patience: Duration,
    },
    /// Say each node of the windows' trees of a role and a name.
    Find {
        /// The role, as the tree spells it (`button`).
        role: String,
        /// The name, whole.
        name: String,
    },
    /// Say the role and the name of the node that has the keyboard focus
    /// in the window that has the keyboard.
    Focus,
    /// Move the pointer to the middle of the first node of a role and a
    /// name, and click it.
    ClickOn {
        /// The button to click with.
        button: Button,
        /// The role, as the tree spells it.
        role: String,
        /// The name, whole.
        name: String,
    },
    /// Press each chord in turn.
    Keys(Vec<Chord>),
    /// Type the text with the person's layout.
    Type(String),
    /// Play an input method that composes text in the window that has the
    /// keyboard.
    Compose(String),
    /// Play an input method that commits text there.
    Commit(String),
    /// Play an input method that deletes text around the cursor there.
    DeleteAround {
        /// The bytes to delete before the cursor.
        before: u32,
        /// The bytes to delete after it.
        after: u32,
    },
    /// Say what the window that has the keyboard last told of its text
    /// input, waiting for it that long if it has enabled none.
    TextInput {
        /// How long to wait for a text input to be enabled.
        patience: Duration,
    },
    /// Move the pointer to a place of the desktop.
    Pointer {
        /// Logical pixels from the left edge of the first screen.
        x: f64,
        /// Logical pixels from its top edge.
        y: f64,
    },
    /// Press and release a button.
    Click(Button),
    /// Turn a wheel by clicks.
    Scroll {
        /// The wheel.
        axis: Axis,
        /// How many clicks, up or to the right if positive.
        clicks: i32,
    },
    /// Send a line to the command socket of a `dukui-test` window.
    Tell {
        /// The window's name.
        name: String,
        /// The line, which is the words after the name joined by spaces.
        line: String,
    },
}

/// The number `word` is, for the argument named `what`.
fn number<T: std::str::FromStr>(word: &str, what: &str) -> Result<T, String> {
    word.parse().map_err(|_| format!("`{word}` is not a number for {what}"))
}

/// The time `word` is in seconds, for a wait.
fn patience(word: &str) -> Result<Duration, String> {
    let seconds = number::<f64>(word, "the seconds")?.max(0.0);
    Duration::try_from_secs_f64(seconds)
        .map_err(|_| format!("`{word}` is more seconds than a wait can last"))
}

impl Command {
    /// The command `words` ask for, the program's own name left out.
    ///
    /// # Errors
    ///
    /// What is wrong with the words, for the person who typed them.
    pub fn parse(words: &[String]) -> Result<Command, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            [] => Err("no command".to_owned()),
            ["windows"] => Ok(Command::Windows),
            ["wait", app_id] => {
                Ok(Command::Wait { app_id: (*app_id).to_owned(), patience: PATIENCE })
            }
            ["wait", app_id, seconds] => {
                Ok(Command::Wait { app_id: (*app_id).to_owned(), patience: patience(seconds)? })
            }
            ["find"] | ["find", _] => Err("`find` needs a role and a name".to_owned()),
            ["find", role, name @ ..] => {
                Ok(Command::Find { role: (*role).to_owned(), name: name.join(" ") })
            }
            ["focus"] => Ok(Command::Focus),
            ["keys"] => Err("`keys` needs at least one key".to_owned()),
            ["keys", chords @ ..] => {
                let chords = chords.iter().map(|chord| keys::chord(chord));
                Ok(Command::Keys(chords.collect::<Result<_, _>>()?))
            }
            ["type"] => Err("`type` needs the text to type".to_owned()),
            ["type", text @ ..] => Ok(Command::Type(text.join(" "))),
            ["compose"] => Err("`compose` needs the text to compose".to_owned()),
            ["compose", text @ ..] => Ok(Command::Compose(text.join(" "))),
            ["commit"] => Err("`commit` needs the text to commit".to_owned()),
            ["commit", text @ ..] => Ok(Command::Commit(text.join(" "))),
            ["delete-around", before, after] => Ok(Command::DeleteAround {
                before: number(before, "the bytes before the cursor")?,
                after: number(after, "the bytes after the cursor")?,
            }),
            ["text-input"] => Ok(Command::TextInput { patience: Duration::ZERO }),
            ["text-input", "wait", seconds] => {
                Ok(Command::TextInput { patience: patience(seconds)? })
            }
            ["pointer", x, y] => Ok(Command::Pointer {
                x: number(x, "the pointer's x")?,
                y: number(y, "the pointer's y")?,
            }),
            ["click", rest @ ..] => click(rest),
            ["scroll", direction] => scroll(direction, "1"),
            ["scroll", direction, clicks] => scroll(direction, clicks),
            ["tell", name, line @ ..] if !line.is_empty() => {
                Ok(Command::Tell { name: (*name).to_owned(), line: line.join(" ") })
            }
            ["tell", ..] => Err("`tell` needs a window's name and a line".to_owned()),
            [other, ..] => Err(format!("`{other}` is not a command, or lacks its arguments")),
        }
    }
}

/// The click `words`, which follow `click`, ask for: a button of the
/// pointer alone, or a role and a name with the button to click them with
/// before them if it is not the left one.
fn click(words: &[&str]) -> Result<Command, String> {
    match words {
        [] => Ok(Command::Click(Button::Left)),
        [button] => Button::named(button)
            .map(Command::Click)
            .ok_or_else(|| format!("`{button}` is not a button: left, right or middle")),
        [button, target @ ..] if let Some(button) = Button::named(button) => {
            click_on_node(button, target)
        }
        target => click_on_node(Button::Left, target),
    }
}

/// The click with `button` on the node of the role and the name `target`
/// gives.
fn click_on_node(button: Button, target: &[&str]) -> Result<Command, String> {
    match target {
        [role, name @ ..] if !name.is_empty() => {
            Ok(Command::ClickOn { button, role: (*role).to_owned(), name: name.join(" ") })
        }
        _ => Err("`click` on a node needs a role and a name".to_owned()),
    }
}

/// The scroll of `direction` by `clicks`: up and right turn a wheel the
/// positive way.
fn scroll(direction: &str, clicks: &str) -> Result<Command, String> {
    let clicks: i32 = number(clicks, "the clicks")?;
    let (axis, sign) = match direction {
        "up" => (Axis::Vertical, 1),
        "down" => (Axis::Vertical, -1),
        "right" => (Axis::Horizontal, 1),
        "left" => (Axis::Horizontal, -1),
        other => return Err(format!("`{other}` is not a direction: up, down, left or right")),
    };
    Ok(Command::Scroll { axis, clicks: clicks.saturating_mul(sign) })
}

/// The lines `windows` says of `said`: a number, the app ID and the
/// title for each window, `*` before the one with the keyboard. An app
/// ID of none is `-`, so that the columns hold.
pub fn window_lines(said: &WindowsSaid) -> Vec<String> {
    let line = |window: &window_protocols::client::WindowSaid| {
        let mark = if window.number == said.active { "*" } else { " " };
        let app_id = if window.app_id.is_empty() { "-" } else { window.app_id.as_str() };
        format!("{mark} {} {app_id} {}", window.number, window.title)
    };
    said.windows.iter().map(line).collect()
}

/// Where the command socket of the `dukui-test` window called `name`
/// is: in the folder XDG_RUNTIME_DIR names, or in /tmp without it.
///
/// # Errors
///
/// When `name` is no name of a window: it is empty or has a `/` in it.
pub fn socket_of(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains(['/', '\0']) || name == "." || name == ".." {
        return Err(format!("`{name}` is not a name for a window: it is empty or has a `/` in it"));
    }
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    Ok(folder.join("dukui-test").join(name))
}

/// Writes `line` to the command socket of the window called `name`.
///
/// # Errors
///
/// When the name is none, or no window listens at its socket.
fn tell(name: &str, line: &str) -> Result<(), String> {
    let place = socket_of(name)?;
    let said = |why: io::Error| {
        format!("no `dukui-test` window called {name} listens at {}: {why}", place.display())
    };
    let mut socket = UnixStream::connect(&place).map_err(said)?;
    socket.write_all(format!("{line}\n").as_bytes()).map_err(said)
}

/// Does `command`, and writes what it says to `out`. Every command but
/// `tell` connects to the window server first.
///
/// # Errors
///
/// Why the command could not be done, in words for the person who ran
/// it.
pub fn run(command: Command, out: &mut impl Write) -> Result<(), String> {
    let connect = || Driver::connect().map_err(|why| why.to_string());
    match command {
        Command::Tell { name, line } => tell(&name, &line),
        Command::Windows => {
            let lines = window_lines(&connect()?.said());
            lines.iter().try_for_each(|line| writeln!(out, "{line}")).map_err(|e| e.to_string())
        }
        Command::Wait { app_id, patience } => wait(&mut connect()?, &app_id, patience, out),
        Command::Find { role, name } => {
            let lines = find_lines(&mut connect()?, &role, &name)?;
            lines.iter().try_for_each(|line| writeln!(out, "{line}")).map_err(|e| e.to_string())
        }
        Command::Focus => {
            let line = focus_line(&mut connect()?)?;
            writeln!(out, "{line}").map_err(|e| e.to_string())
        }
        Command::ClickOn { button, role, name } => click_on(&mut connect()?, button, &role, &name),
        Command::Keys(chords) => send(&mut connect()?, |input| {
            chords
                .iter()
                .flat_map(Chord::events)
                .try_for_each(|(code, down)| input.key(code.into(), down))
        }),
        Command::Type(text) => send(&mut connect()?, |input| input.type_text(&text)),
        Command::Compose(text) => send_text(&mut connect()?, |input| input.compose(&text, -1, -1)),
        Command::Commit(text) => send_text(&mut connect()?, |input| input.commit(&text)),
        Command::DeleteAround { before, after } => {
            send_text(&mut connect()?, |input| input.delete_around(before, after))
        }
        Command::TextInput { patience } => {
            let line = text_input_line(&mut connect()?, patience)?;
            writeln!(out, "{line}").map_err(|e| e.to_string())
        }
        Command::Pointer { x, y } => send(&mut connect()?, |input| input.pointer_to(x, y)),
        Command::Click(button) => send(&mut connect()?, |input| press_and_release(input, button)),
        Command::Scroll { axis, clicks } => {
            send(&mut connect()?, |input| input.scroll(axis, clicks))
        }
    }
}

/// What `find` and `click` say when no node is of the role and name.
fn none_found(role: &str, name: &str) -> String {
    format!("no {role} called {name} in any window's tree")
}

/// The lines `find` says for the nodes of `role` and `name` in the
/// trees of the windows.
///
/// # Errors
///
/// When a tree cannot be had, or no node matches.
pub fn find_lines(driver: &mut Driver, role: &str, name: &str) -> Result<Vec<String>, String> {
    let found = found_in_windows(driver, role, name)?;
    if found.is_empty() {
        return Err(none_found(role, name));
    }
    Ok(found.iter().map(|(_, node)| node.line()).collect())
}

/// The line `focus` says: `focus`, the role and the name of the node that
/// has the keyboard focus in the tree of the window that has the keyboard.
///
/// # Errors
///
/// When no window has the keyboard or it has no tree, when the tree
/// cannot be had, or when no node of it has the focus.
pub fn focus_line(driver: &mut Driver) -> Result<String, String> {
    let said = driver.said();
    let Some(window) = said.windows.iter().find(|window| window.number == said.active) else {
        return Err("no window has the keyboard".to_owned());
    };
    let tree = driver.tree(window.number, TREE_PATIENCE).map_err(|why| why.to_string())?;
    let Some(tree) = tree else {
        return Err(format!("the window {} has no tree", window.number));
    };
    let focused =
        tree::focused(&tree.json).map_err(|why| format!("the window {}: {why}", window.number))?;
    let (role, name) = focused
        .ok_or_else(|| format!("no node of the window {}'s tree has the focus", window.number))?;
    Ok(format!("focus {role} {name}"))
}

/// Moves the pointer to the middle of the first node of `role` and
/// `name` in the trees of the windows, and clicks `button`.
///
/// # Errors
///
/// When a tree cannot be had, or no node matches.
pub fn click_on(driver: &mut Driver, button: Button, role: &str, name: &str) -> Result<(), String> {
    let found = found_in_windows(driver, role, name)?;
    let Some(((left, top), first)) = found.first() else {
        return Err(none_found(role, name));
    };
    let (x, y) = first.center();
    send(driver, |input| {
        input.pointer_to(f64::from(*left) + x, f64::from(*top) + y)?;
        press_and_release(input, button)
    })
}

/// Presses `button` and lets it go, where the pointer is.
fn press_and_release(input: &TestInput, button: Button) -> Result<(), NotSent> {
    input.button(button.code().into(), true)?;
    input.button(button.code().into(), false)
}

/// The line `text-input` says: the content purpose and hints of the text
/// input, the cursor's place in bytes and the text around it, written as
/// Rust writes a string, so that it stays on the line. The window that has
/// the keyboard is waited for `patience` to enable a text input.
///
/// # Errors
///
/// When the window server is gone, or no text input was enabled in time.
pub fn text_input_line(driver: &mut Driver, patience: Duration) -> Result<String, String> {
    let said = driver.wait_for_text_input(patience).map_err(|why| why.to_string())?;
    let said = said.ok_or_else(|| {
        format!(
            "no text input of the window that has the keyboard was enabled within {} seconds",
            patience.as_secs_f64()
        )
    })?;
    Ok(text_input_said(&said))
}

/// `said` as the line `text-input` says.
fn text_input_said(said: &TextInputSaid) -> String {
    format!(
        "text-input purpose {} hints {} cursor {} text {:?}",
        said.purpose, said.hints, said.cursor, said.surrounding
    )
}

/// Each node of a role and a name in the trees of the windows, in the
/// order of the windows, with the place of its window on the desktop.
/// A window that has no tree has no node.
fn found_in_windows(
    driver: &mut Driver,
    role: &str,
    name: &str,
) -> Result<Vec<(Corner, Found)>, String> {
    let mut all = Vec::new();
    for window in driver.said().windows {
        let tree = driver.tree(window.number, TREE_PATIENCE).map_err(|why| why.to_string())?;
        let Some(tree) = tree else { continue };
        let nodes = tree::find(&tree.json, role, name)
            .map_err(|why| format!("the window {}: {why}", window.number))?;
        all.extend(nodes.into_iter().map(|node| (tree.at, node)));
    }
    Ok(all)
}

/// Sends what `how` has the test input send, and has the window server
/// answer for it.
fn send(
    driver: &mut Driver,
    how: impl FnOnce(&TestInput) -> Result<(), NotSent>,
) -> Result<(), String> {
    how(driver.input()).map_err(|why| Error::from(why).to_string())?;
    driver.finish().map_err(|why| why.to_string())
}

/// Sends what `how` has the input method send, and has the window server
/// answer for it.
fn send_text(
    driver: &mut Driver,
    how: impl FnOnce(&TestInput) -> Result<(), NotSent>,
) -> Result<(), String> {
    how(driver.input()).map_err(|why| Error::of_text_input(why).to_string())?;
    driver.finish().map_err(|why| why.to_string())
}

/// Waits for a window of the app `app_id` for `patience`, and says its
/// number.
fn wait(
    driver: &mut Driver,
    app_id: &str,
    patience: Duration,
    out: &mut impl Write,
) -> Result<(), String> {
    let of_app = |said: &WindowsSaid| {
        said.windows.iter().find(|window| window.app_id == app_id).map(|window| window.number)
    };
    let found = driver.wait_for(patience, of_app).map_err(|why| why.to_string())?;
    let number = found.ok_or_else(|| {
        format!("no window of {app_id} showed within {} seconds", patience.as_secs_f64())
    })?;
    writeln!(out, "{number}").map_err(|why| why.to_string())
}

#[cfg(test)]
mod tests {
    use window_protocols::client::WindowSaid;

    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn parsed(line: &str) -> Result<Command, String> {
        Command::parse(&words(line))
    }

    #[test]
    fn wait_has_ten_seconds_unless_it_is_given_others() {
        let Ok(Command::Wait { app_id, patience }) = parsed("wait org.example.Notes") else {
            panic!("not a wait");
        };
        assert_eq!((app_id.as_str(), patience), ("org.example.Notes", Duration::from_secs(10)));
        let Ok(Command::Wait { patience, .. }) = parsed("wait org.example.Notes 2.5") else {
            panic!("not a wait");
        };
        assert_eq!(patience, Duration::from_millis(2500));
        assert!(parsed("wait a soon").unwrap_err().contains("`soon` is not a number"));
    }

    #[test]
    fn a_wait_that_no_time_can_hold_is_refused_and_does_not_panic() {
        for seconds in ["inf", "1e30", "1.8446744073709552e19"] {
            let refused = parsed(&format!("wait a {seconds}")).unwrap_err();
            assert!(refused.contains(&format!("`{seconds}` is more seconds")), "{refused}");
        }
        let Ok(Command::Wait { patience, .. }) = parsed("wait a -3") else { panic!("not a wait") };
        assert_eq!(patience, Duration::ZERO);
        let Ok(Command::Wait { patience, .. }) = parsed("wait a nan") else { panic!("not a wait") };
        assert_eq!(patience, Duration::ZERO);
    }

    #[test]
    fn keys_are_chords_in_the_order_given() {
        let Ok(Command::Keys(chords)) = parsed("keys a ctrl+s enter") else { panic!("not keys") };
        let keys: Vec<u16> = chords.iter().map(|chord| chord.key).collect();
        assert_eq!(keys, [input::abi::KEY_A, input::abi::KEY_S, input::abi::KEY_ENTER]);
        assert_eq!(chords[1].modifiers, [input::abi::KEY_LEFTCTRL]);
        assert!(parsed("keys").is_err());
        assert!(parsed("keys a nokey").unwrap_err().contains("`nokey`"));
    }

    #[test]
    fn typed_words_are_one_text_with_single_spaces() {
        assert_eq!(
            parsed("type hello big world").unwrap(),
            Command::Type("hello big world".into())
        );
        assert!(parsed("type").is_err());
    }

    #[test]
    fn the_pointer_takes_two_numbers_and_click_a_button_that_is_left_for_none() {
        assert_eq!(parsed("pointer 10 20.5").unwrap(), Command::Pointer { x: 10.0, y: 20.5 });
        assert!(parsed("pointer 10").is_err());
        assert!(parsed("pointer ten 10").unwrap_err().contains("`ten`"));
        assert_eq!(parsed("click").unwrap(), Command::Click(Button::Left));
        assert_eq!(parsed("click middle").unwrap(), Command::Click(Button::Middle));
        assert!(parsed("click back").unwrap_err().contains("left, right or middle"));
    }

    #[test]
    fn a_scroll_up_or_to_the_right_turns_the_wheel_the_positive_way() {
        let scrolled = |line| match parsed(line) {
            Ok(Command::Scroll { axis, clicks }) => (axis, clicks),
            other => panic!("not a scroll: {other:?}"),
        };
        assert_eq!(scrolled("scroll up"), (Axis::Vertical, 1));
        assert_eq!(scrolled("scroll down 3"), (Axis::Vertical, -3));
        assert_eq!(scrolled("scroll right 2"), (Axis::Horizontal, 2));
        assert_eq!(scrolled("scroll left"), (Axis::Horizontal, -1));
        assert!(parsed("scroll sideways").unwrap_err().contains("up, down, left or right"));
    }

    #[test]
    fn find_and_click_take_a_role_and_a_name_of_the_words_after_it() {
        let find = Command::Find { role: "button".into(), name: "Save as".into() };
        assert_eq!(parsed("find button Save as").unwrap(), find);
        let click =
            Command::ClickOn { button: Button::Left, role: "heading".into(), name: "Notes".into() };
        assert_eq!(parsed("click heading Notes").unwrap(), click);
        assert!(parsed("find button").unwrap_err().contains("a role and a name"));
        assert!(parsed("find").is_err());
    }

    #[test]
    fn a_button_before_the_role_and_name_is_the_button_the_click_is_made_with() {
        let middle = Command::ClickOn {
            button: Button::Middle,
            role: "field".into(),
            name: "Notes and more".into(),
        };
        assert_eq!(parsed("click middle field Notes and more").unwrap(), middle);
        let right =
            Command::ClickOn { button: Button::Right, role: "button".into(), name: "Save".into() };
        assert_eq!(parsed("click right button Save").unwrap(), right);
        assert!(parsed("click middle field").unwrap_err().contains("a role and a name"));
    }

    #[test]
    fn the_input_method_s_words_are_joined_into_one_text_with_single_spaces() {
        assert_eq!(parsed("compose に ほ").unwrap(), Command::Compose("に ほ".into()));
        assert_eq!(parsed("commit 日本").unwrap(), Command::Commit("日本".into()));
        assert!(parsed("compose").unwrap_err().contains("text to compose"));
        assert!(parsed("commit").unwrap_err().contains("text to commit"));
    }

    #[test]
    fn delete_around_takes_the_bytes_before_and_after_the_cursor() {
        assert_eq!(
            parsed("delete-around 3 0").unwrap(),
            Command::DeleteAround { before: 3, after: 0 }
        );
        assert!(parsed("delete-around 3").is_err());
        assert!(parsed("delete-around three 0").unwrap_err().contains("`three`"));
        assert!(parsed("delete-around -1 0").unwrap_err().contains("`-1` is not a number"));
    }

    #[test]
    fn text_input_waits_for_no_time_unless_it_is_given_seconds() {
        assert_eq!(parsed("text-input").unwrap(), Command::TextInput { patience: Duration::ZERO });
        assert_eq!(
            parsed("text-input wait 2.5").unwrap(),
            Command::TextInput { patience: Duration::from_millis(2500) }
        );
        assert!(parsed("text-input wait").is_err());
        assert!(parsed("text-input wait soon").unwrap_err().contains("`soon` is not a number"));
        assert!(parsed("text-input wait 1e30").unwrap_err().contains("more seconds"));
        assert!(parsed("text-input now").is_err());
    }

    #[test]
    fn the_text_input_is_said_on_one_line_whatever_the_text_holds() {
        let said = TextInputSaid {
            enabled: true,
            purpose: 0,
            hints: 5,
            surrounding: "café\n\"日\"".into(),
            cursor: 5,
        };
        assert_eq!(
            text_input_said(&said),
            "text-input purpose 0 hints 5 cursor 5 text \"café\\n\\\"日\\\"\""
        );
    }

    #[test]
    fn a_window_server_before_text_input_is_said_to_have_none() {
        assert!(matches!(Error::of_text_input(NotSent::Older), Error::NoTextInput));
        assert!(matches!(Error::from(NotSent::Older), Error::NoTrees));
    }

    #[test]
    fn focus_takes_no_arguments() {
        assert_eq!(parsed("focus").unwrap(), Command::Focus);
        assert!(parsed("focus button").is_err());
    }

    #[test]
    fn click_with_one_word_is_still_a_button_of_the_pointer() {
        assert_eq!(parsed("click right").unwrap(), Command::Click(Button::Right));
        assert!(parsed("click back").is_err());
    }

    #[test]
    fn tell_joins_the_rest_of_the_words_into_one_line() {
        let told = Command::Tell { name: "one".into(), line: "color 2266aa".into() };
        assert_eq!(parsed("tell one color 2266aa").unwrap(), told);
        assert!(parsed("tell one").is_err());
    }

    #[test]
    fn a_word_that_is_no_command_is_named() {
        assert!(parsed("dance").unwrap_err().contains("`dance`"));
        assert!(Command::parse(&[]).is_err());
    }

    #[test]
    fn windows_are_said_with_a_star_before_the_one_with_the_keyboard() {
        let window = |number, app_id: &str, title: &str| WindowSaid {
            number,
            app_id: app_id.into(),
            title: title.into(),
        };
        let said = WindowsSaid {
            windows: vec![
                window(1, "org.dukovo.DukuiTest", "DukUI test one"),
                window(2, "", "Plain"),
            ],
            active: 2,
            batches: 1,
        };
        assert_eq!(window_lines(&said), ["  1 org.dukovo.DukuiTest DukUI test one", "* 2 - Plain"]);
    }

    #[test]
    fn a_window_s_socket_is_in_the_runtime_folder_and_a_name_cannot_leave_it() {
        let place = socket_of("one").unwrap();
        assert_eq!(place.file_name().unwrap(), "one");
        assert_eq!(place.parent().unwrap().file_name().unwrap(), "dukui-test");
        for name in ["", "a/b", "..", "."] {
            assert!(socket_of(name).is_err(), "{name}");
        }
    }
}
