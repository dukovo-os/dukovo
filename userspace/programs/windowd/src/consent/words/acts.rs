// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop would do for an AI client, in words of windowd's own
//! (ADR 1271).
//!
//! desktopd and the client say which windows and desktops an act is for, and
//! windowd says what those are: [`Shell::said`] looks up a window's title,
//! its app and a desktop's name as the card is made, and again when one of
//! them changed, so that what a card says is so when the person reads it. The
//! act is for the window. A title is its program's to choose, so the app
//! stands beside it, from the system's own records, and a program that is no
//! app is named as one that calls itself something.

use consent::{Act, Desktop, Layout};

use super::{Part, Words, Writes, short};
use crate::desktop::for_client::{layout_of, place_of};
use crate::shell::Shell;
use crate::shell_protocol::belongs::Belongs;
use crate::windows::Framed;

/// Whose a window is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The app of this name.
    App(String),
    /// A program that is no app and calls itself this, or nothing.
    Program(String),
}

/// A window, as a card names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its title, or nothing.
    pub title: String,
    pub whose: Whose,
    /// Where it is, if another window has the same title and app.
    pub on: Option<String>,
}

/// An act, with the names of what it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Show(Named),
    Minimize(Named),
    /// To the desktop of this name.
    Move(Named, String),
    /// On the desktop of this name.
    Arrange(String, Layout, Vec<Named>),
    /// On the screen of this name, if there are several.
    NewDesktop(Option<String>),
    Switch(String),
    /// The desktop of this name gets that one.
    Name(String, String),
    /// The app of this name.
    Open(String),
    Lock,
    Close(Named),
    SignOut,
    Restart,
    ShutDown,
    /// Why, in the client's words.
    Picture(String),
    /// The text.
    Clipboard(String),
}

/// What a yes to a picture leads to.
const PICTURE: &str = "You pick a window or a part of the screen, look at the picture, and send \
                       it or not. Nothing is sent before.";

/// What is left out of every picture for a client.
const NEVER_IN_IT: &str = "Never in the picture: a private window or an administrator's, one \
                           where you are typing a password, and the questions of the system.";

impl Shell {
    fn named(&self, framed: &Framed) -> Named {
        let whose = |framed: &Framed| {
            let Some(toplevel) = framed.window.toplevel() else {
                return Whose::Program(String::new());
            };
            match self.desktopd.owners.of_window(toplevel.wl_surface()) {
                Belongs::Launcher(id) => {
                    let name = self.desktopd.owners.launchers.told(&id);
                    Whose::App(name.unwrap_or_else(|| id.clone()))
                }
                Belongs::Program { application, .. } => Whose::Program(application.clone()),
            }
        };
        let (title, its) = (framed.title().to_owned(), whose(framed));
        let alike = |other: &&Framed| other.title() == title && whose(other) == its;
        let on = (self.windows.opened().iter().filter(alike).count() > 1)
            .then(|| self.desktop_named(framed.screen(), framed.desk()));
        Named { title, whose: its, on }
    }

    /// What the person calls the desktop at `desk` of the screen named
    /// `screen`, and which screen that is if there are several.
    fn desktop_named(&self, screen: &str, desk: usize) -> String {
        let name = self.windows.desks().name(screen, desk);
        match self.screen_named(screen) {
            Some(screen) => format!("{name}, {screen}"),
            None => name,
        }
    }

    /// What the person calls the screen named `screen`, if there are several.
    fn screen_named(&self, screen: &str) -> Option<String> {
        let screens = self.windows.screens();
        let at = screens.iter().position(|(name, _)| name == screen)?;
        (screens.len() > 1).then(|| format!("screen {}", at + 1))
    }

    /// `act` with the names of what it is for. It is one that the system
    /// allows, so what it is for is there.
    pub fn said(&self, act: &Act) -> Said {
        let window = |number: &u64| match self.windows.for_client(*number) {
            Some(framed) => self.named(framed),
            None => Named { title: String::new(), whose: Whose::Program(String::new()), on: None },
        };
        let desktop = |desktop: &Desktop| {
            let place = place_of(&self.windows, desktop).unwrap_or(0);
            self.desktop_named(&desktop.screen, place)
        };
        match act {
            Act::Show { window: number } => Said::Show(window(number)),
            Act::Minimize { window: number } => Said::Minimize(window(number)),
            Act::Close { window: number } => Said::Close(window(number)),
            Act::MoveToDesktop { window: number, to } => Said::Move(window(number), desktop(to)),
            Act::Arrange { screen, layout, windows } => {
                let shown = self.windows.desks().row(screen).shown();
                let on = self.desktop_named(screen, shown);
                Said::Arrange(on, *layout, windows.iter().map(window).collect())
            }
            Act::NewDesktop { screen } => Said::NewDesktop(self.screen_named(screen)),
            Act::SwitchDesktop { to } => Said::Switch(desktop(to)),
            Act::NameDesktop { desktop: which, name } => Said::Name(desktop(which), name.clone()),
            Act::OpenApp { launcher } => {
                let name = self.desktopd.owners.launchers.told(launcher);
                Said::Open(name.unwrap_or_else(|| launcher.clone()))
            }
            Act::Lock => Said::Lock,
            Act::SignOut => Said::SignOut,
            Act::Restart => Said::Restart,
            Act::ShutDown => Said::ShutDown,
            Act::ChoosePicture { reason } => Said::Picture(reason.clone()),
            Act::PutOnClipboard { text } => Said::Clipboard(text.clone()),
        }
    }
}

/// How the places of `layout` are told of.
fn laid(layout: Layout) -> &'static str {
    match layout {
        Layout::Halves => "in two halves",
        Layout::TwoThirds => "in two thirds and one third",
        Layout::Columns => "in three columns",
        Layout::Quarters => "in four quarters",
        Layout::Stacked => "one large and two small",
        Layout::Middle => "in a quarter, a half and a quarter",
    }
}

/// What each place of `layout` is called.
fn places(layout: Layout) -> &'static [&'static str] {
    match layout {
        Layout::Halves => &["Left", "Right"],
        Layout::TwoThirds => &["Large", "Small"],
        Layout::Columns | Layout::Middle => &["Left", "Middle", "Right"],
        Layout::Quarters => &["Top left", "Top right", "Bottom left", "Bottom right"],
        Layout::Stacked => &["Large", "Top", "Below"],
    }
}

/// `count` characters, with a comma between thousands.
fn characters(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{grouped} characters")
}

/// How many line breaks `text` has, if any, which the card shows as spaces: in
/// a terminal each may run what stands before it.
fn line_breaks(text: &str) -> Option<String> {
    let count = text.matches(['\n', '\r']).count() - text.matches("\r\n").count();
    match count {
        0 => None,
        1 => Some("with 1 line break".to_owned()),
        _ => Some(format!("with {count} line breaks")),
    }
}

/// `count` windows.
fn windows(count: usize) -> String {
    if count == 1 { "1 window".to_owned() } else { format!("{count} windows") }
}

impl Writes {
    /// The name of a window, whole under Details if it is long.
    fn window(&mut self, words: Words, window: &Named) -> Words {
        let words = if window.title.is_empty() {
            words.say("a window with no title")
        } else {
            words.name(self.short("A window's title", &window.title))
        };
        let words = match &window.whose {
            Whose::App(app) => words.say(" in ").name(short(app)),
            Whose::Program(name) if name.is_empty() => words.say(" in a program with no name"),
            Whose::Program(name) => words.say(" in a program that calls itself ").name(short(name)),
        };
        match &window.on {
            Some(on) => words.say(", the one on ").name(short(on)),
            None => words,
        }
    }

    /// What `said` does, after `words`, as in "wants to close".
    fn act(&mut self, words: Words, said: &Said) -> Words {
        match said {
            Said::Show(window) => self.window(words.say("show "), window),
            Said::Minimize(window) => self.window(words.say("minimize "), window),
            Said::Close(window) => self.window(words.say("close "), window),
            Said::Move(window, to) => {
                self.window(words.say("move "), window).say(" to ").name(short(to))
            }
            Said::Arrange(on, layout, laid_out) => {
                let words = words.say(format!("arrange {} on ", windows(laid_out.len())));
                let mut words = words.name(short(on)).say(format!(", {}: ", laid(*layout)));
                for (at, window) in laid_out.iter().enumerate() {
                    words = self.window(if at > 0 { words.say("; ") } else { words }, window);
                }
                words
            }
            Said::NewDesktop(None) => words.say("make a new desktop"),
            Said::NewDesktop(Some(screen)) => {
                words.say("make a new desktop on ").name(short(screen))
            }
            Said::Switch(to) => words.say("go to ").name(short(to)),
            Said::Name(which, name) if name.is_empty() => {
                words.say("take the name off ").name(short(which))
            }
            Said::Name(which, name) => {
                words.say("give ").name(short(which)).say(" the name ").name(short(name))
            }
            Said::Open(app) => words.say("open ").name(short(app)),
            Said::Lock => words.say("lock the screen"),
            Said::SignOut => words.say("sign you out"),
            Said::Restart => words.say("restart this computer"),
            Said::ShutDown => words.say("shut down this computer"),
            Said::Picture(_) => words.say("have a picture of the screen that you choose"),
            Said::Clipboard(_) => words.say("put a text on your clipboard"),
        }
    }

    /// What the card says of a picture that `asker` asks the person for, for
    /// the reason `why`: that they choose it themselves and see it before it
    /// goes, and what cannot be in it.
    fn picture(&mut self, asker: &Words, why: &str) -> Vec<Part> {
        let text = |words: &str| Words::new().say(words);
        vec![
            Part::Sentence(asker.clone().say(" asks to be shown something.")),
            Part::Quote { whose: text("Why it asks:"), words: self.short("Why it asks", why) },
            Part::Text(text(PICTURE)),
            Part::Quiet(text(NEVER_IN_IT)),
        ]
    }

    /// What the card says of the acts `said`, which `asker` wants.
    pub(super) fn acts(&mut self, asker: &Words, said: &[Said]) -> Vec<Part> {
        if let [Said::Picture(why)] = said {
            return self.picture(asker, why);
        }
        let [one] = said else {
            let asks = format!(" wants to do {} things on your desktop:", said.len());
            let mut parts = vec![Part::Sentence(asker.clone().say(asks))];
            parts.extend(said.iter().enumerate().map(|(at, act)| {
                Part::Text(self.act(Words::new().say(format!("{}. ", at + 1)), act))
            }));
            return parts;
        };
        let wants = asker.clone().say(" wants to ");
        if let Said::Arrange(on, layout, laid_out) = one {
            return self.arranges(wants, on, *layout, laid_out);
        }
        let mut parts = vec![Part::Sentence(self.act(wants, one).say("."))];
        let more = match one {
            Said::Close(_) => Some("An app with unsaved work can ask you about it first."),
            Said::SignOut | Said::Restart | Said::ShutDown => {
                Some("Your apps close. You are asked first about unsaved work.")
            }
            _ => None,
        };
        parts.extend(more.map(|more| Part::Text(Words::new().say(more))));
        if let Said::Clipboard(text) = one {
            let folded = self.whole.len();
            let words = self.short("The text", text);
            // How much there is beside what shows, before anybody opens
            // Details: a text that is pasted can run.
            let breaks = line_breaks(text);
            let whose = if self.whole.len() > folded {
                let breaks = breaks.map_or_default(|breaks| format!(" {breaks}"));
                let characters = characters(text.chars().count());
                format!("The text, {characters}{breaks}, all under Details:")
            } else {
                breaks.map_or_else(|| "The text:".into(), |breaks| format!("The text, {breaks}:"))
            };
            parts.push(Part::Quote { whose: Words::new().say(whose), words });
        }
        parts
    }

    /// What the card says of one arrangement, with a small picture of it.
    fn arranges(&mut self, wants: Words, on: &str, layout: Layout, all: &[Named]) -> Vec<Part> {
        let asks = wants.say(format!("arrange {}", windows(all.len())));
        let on = Words::new().say("On ").name(short(on)).say(format!(", {}:", laid(layout)));
        let places = layout_of(layout).parts().into_iter().zip(places(layout)).zip(all);
        let laid = places.map(|((place, called), window)| {
            let name = match (&window.title, &window.whose) {
                (title, _) if !title.is_empty() => short(title),
                (_, Whose::App(app)) => short(app),
                (_, Whose::Program(_)) => "No title".to_owned(),
            };
            (place, name, self.window(Words::new().say(format!("{called}: ")), window))
        });
        let laid = Part::Laid(laid.collect());
        vec![Part::Sentence(asks), Part::Text(on), laid]
    }
}

/// What the box says that spares the person the next card for `said`.
pub(super) fn tick(said: &[Said]) -> &'static str {
    let [one] = said else { return "Don't ask again for these from this client" };
    match one {
        Said::Show(_) => "Don't ask again when it shows a window",
        Said::Minimize(_) => "Don't ask again when it minimizes a window",
        Said::Move(..) => "Don't ask again when it moves a window to a desktop",
        Said::Arrange(..) => "Don't ask again when it arranges windows",
        Said::NewDesktop(_) => "Don't ask again when it makes a desktop",
        Said::Switch(_) => "Don't ask again when it goes to a desktop",
        Said::Name(..) => "Don't ask again when it names a desktop",
        Said::Open(_) => "Don't ask again when it opens an app",
        Said::Lock => "Don't ask again when it locks the screen",
        Said::Clipboard(_) => "Don't ask again when it puts text on the clipboard",
        // A card that relaxes has none of these.
        Said::Close(_) | Said::SignOut | Said::Restart | Said::ShutDown | Said::Picture(_) => "",
    }
}

/// The button that says yes to `said`: a picture is not given with it, only
/// chosen.
pub(super) fn yes(said: &[Said]) -> &'static str {
    if matches!(said, [Said::Picture(_)]) { "Choose what to show\u{2026}" } else { "Allow" }
}

/// Whether `said` ends something, which the card's sign warns of.
pub(super) fn ends(said: &[Said]) -> bool {
    let ends =
        |act: &Said| matches!(act, Said::Close(_) | Said::SignOut | Said::Restart | Said::ShutDown);
    said.iter().any(ends)
}
