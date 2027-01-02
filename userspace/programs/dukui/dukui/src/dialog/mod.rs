// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dialogs and task dialogs (section 20.3 of the design): `dialog(element)`,
//! `task_dialog(main_instruction)` and the modifier `.dialog(Option<Dialog>)`
//! that shows one over an element.
//!
//! A dialog is described in `view` and shown on a surface of its own
//! (`SurfaceKind::Dialog`), attached to its window. This module builds what
//! the surface shows: the buttons ordered by the desktop style (section
//! 15.4) with DukUI's own Cancel, the default button and the destructive
//! rule, the parts of a task dialog, and the question a `confirm` command
//! asks (`confirm`). `host` is the widget that shows the surface, `frame`
//! draws the dialog's own edge and where Enter goes, and `parts` holds the
//! controls only a dialog has.
//!
//! When a dialog's buttons are in the wrong order, compare `order` with
//! `Env::style.default_button_last()`; when the focus lands wrong, compare
//! `WindowTree::focus_dialog` with the frame's `default`.

mod frame;
mod host;
mod parts;

pub use crate::file::Files;

use std::rc::Rc;

use crate::SetsValue;
use crate::command::{AnyCommand, Commands, Uses, label_message};
use crate::controls::look::Emphasis;
use crate::controls::{button, text, toggle};
use crate::element::{Act, Element, IntoElement};
use crate::layout::{Arrangement, Length, Space, arrange};
use crate::log;
use crate::text::Text;

pub(crate) use frame::{FrameKind, default_of, framed};
pub(crate) use host::{Open, hosting, open_of, showing, shows_dialog};
pub(crate) use parts::{Press, own_button};

/// How wide a dialog's content is until `.width` says another, in logical
/// pixels, where its window has room: a measure its text reads well at. In
/// a narrower window it is as wide as the window lets the dialog be
/// (`host::surfaces`).
const WIDTH: f64 = 380.0;

/// A button of a dialog, as the app listed it.
struct Choice<C> {
    command: Rc<dyn AnyCommand>,
    /// What pressing it sends, which Enter sends when it is the default.
    act: Act,
    /// Marked `.primary()`.
    primary: bool,
    /// What it does cannot be taken back, as its command or
    /// `.destructive()` says.
    destructive: bool,
    /// Makes the button.
    make: MakesButton<C>,
}

/// Makes a button that stands out as it is told to.
type MakesButton<C> = Rc<dyn Fn(Emphasis) -> Element<C>>;

/// A dialog or a task dialog, as `dialog(element)` and `task_dialog(text)`
/// make it. `C` is the commands of the component whose view holds it.
pub struct Dialog<C> {
    picture: Option<Element<C>>,
    main: Option<Text>,
    task: bool,
    content: Option<Text>,
    filled_in_strong: bool,
    body: Option<Element<C>>,
    buttons: Vec<Choice<C>>,
    links: Vec<Element<C>>,
    verification: Option<Element<C>>,
    details: Option<Text>,
    footer: Option<Text>,
    cancel: Option<Act>,
    cancel_words: Option<Text>,
    cancel_by_default: bool,
    led_by_content: bool,
    width: f64,
    step: u64,
}

/// Makes a dialog that holds any `content`, usually a part kept in an `Option`
/// while the dialog is open. It takes the same `.button(..)`, `.primary()`
/// and `.on_cancel(..)` as a task dialog, laid out by the same rule. The
/// content is as wide as the dialog, unless it says how wide it is.
pub fn dialog<C>(content: impl IntoElement<C>) -> Dialog<C> {
    let mut content = content.into_element();
    if content.node.modifiers.width == Length::Shrink {
        content = content.width(Length::Fill);
    }
    Dialog { body: Some(content), ..Dialog::empty() }
}

/// Makes a task dialog, which asks a question: `main_instruction`, then
/// `.content(text)`, buttons or `.command_link(command)`s, an optional
/// `.verification(..)`, `.details(text)` and `.footer(text)`.
pub fn task_dialog<C>(main_instruction: impl Into<Text>) -> Dialog<C> {
    Dialog { main: Some(main_instruction.into()), task: true, ..Dialog::empty() }
}

impl<C> Dialog<C> {
    fn empty() -> Dialog<C> {
        Dialog {
            picture: None,
            main: None,
            task: false,
            content: None,
            filled_in_strong: false,
            body: None,
            buttons: Vec::new(),
            links: Vec::new(),
            verification: None,
            details: None,
            footer: None,
            cancel: None,
            cancel_words: None,
            cancel_by_default: false,
            led_by_content: false,
            width: WIDTH,
            step: 0,
        }
    }

    /// A button that sends `command`. The first button is the default
    /// button, which Enter presses, unless another is marked `.primary()`;
    /// an app lists its buttons in the order of importance, and DukUI
    /// orders them by the desktop style, Cancel included.
    #[must_use]
    pub fn button<G: Commands>(mut self, command: G) -> Dialog<C>
    where
        C: Uses<G> + 'static,
    {
        let held: Rc<dyn AnyCommand> = Rc::new(command.clone());
        let act = Act::new(Rc::clone(&held), C::route());
        let make: MakesButton<C> = Rc::new(move |emphasis| {
            let made = button::<C, G>(command.clone());
            match emphasis {
                Emphasis::Primary => made.primary().into_element(),
                Emphasis::Destructive => made.destructive().into_element(),
                Emphasis::Plain | Emphasis::Prominent | Emphasis::Warning => made.into_element(),
            }
        });
        self.push(held, act, make);
        self
    }

    /// Adds a button that sends `command` and says `words`: for an answer
    /// that names what it is about, such as "Open with Notes", which the
    /// label of a command cannot.
    #[must_use]
    pub fn answer<G: Commands>(mut self, words: impl Into<Text>, command: G) -> Dialog<C>
    where
        C: Uses<G> + 'static,
    {
        let held: Rc<dyn AnyCommand> = Rc::new(command);
        let act = Act::new(Rc::clone(&held), C::route());
        let (words, press) = (words.into(), Press::Act(act.clone()));
        let make = move |emphasis| parts::own_button(words.clone(), press.clone(), emphasis);
        self.push(held, act, Rc::new(make));
        self
    }

    fn push(&mut self, command: Rc<dyn AnyCommand>, act: Act, make: MakesButton<C>) {
        let destructive = command.attributes().destructive;
        self.buttons.push(Choice { command, act, primary: false, destructive, make });
    }

    /// Marks the button added last as one for what cannot be taken back, as
    /// `destructive` marks a command: it is red, and never the default
    /// button.
    #[must_use]
    pub fn destructive(mut self) -> Dialog<C> {
        match self.buttons.last_mut() {
            Some(last) => last.destructive = true,
            None => log::bug(format_args!("`.destructive()` came before any button")),
        }
        self
    }

    /// Marks the button added last as the default button, in place of the
    /// first. A command marked `destructive` is never the default button,
    /// even when marked.
    #[must_use]
    pub fn primary(mut self) -> Dialog<C> {
        match self.buttons.last_mut() {
            Some(last) => last.primary = true,
            None => log::bug(format_args!("`.primary()` came before any `.button(..)`")),
        }
        self
    }

    /// The command Escape, the dialog's close button and DukUI's own Cancel
    /// send. It may be an internal command, since the control that sends it
    /// is DukUI's own. A dialog with none has no Cancel, and one with a
    /// button that sends the same command has none beside it: Escape then
    /// does what that button says.
    #[must_use]
    pub fn on_cancel<G: Commands>(mut self, command: G) -> Dialog<C>
    where
        C: Uses<G>,
    {
        self.cancel = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// Makes that button the default one, which Enter presses, in place of
    /// the first: for a dialog that a person reads before they do anything,
    /// such as what a program from elsewhere is.
    #[must_use]
    pub fn cancel_by_default(mut self) -> Dialog<C> {
        self.cancel_by_default = true;
        self
    }

    /// Leaves what Enter does to the content, whose first control has the
    /// focus at the start: for a sheet of DukUI's whose own buttons do what it is
    /// for, so that Cancel is there and is not what Enter presses.
    #[must_use]
    pub(crate) fn led_by_its_content(mut self) -> Dialog<C> {
        self.led_by_content = true;
        self
    }

    /// What the button says that DukUI adds for [`Dialog::on_cancel`], in
    /// place of Cancel: Close, where there is nothing to call off, or what
    /// stays as it is, such as "Keep it".
    #[must_use]
    pub fn cancel_words(mut self, words: impl Into<Text>) -> Dialog<C> {
        self.cancel_words = Some(words.into());
        self
    }

    /// How wide the content is, in logical pixels, where the window has room:
    /// for a dialog with a list or a table in it, whose rows need more than
    /// text does.
    #[must_use]
    pub fn width(mut self, width: f64) -> Dialog<C> {
        self.width = width;
        self
    }

    /// The picture at the start of the dialog that shows what it is about,
    /// by its name in the system's set of icons. The words say it too, so a
    /// screen reader passes over it.
    #[must_use]
    pub fn icon(self, name: &'static str) -> Dialog<C> {
        self.picture(crate::icon::decorative(name))
    }

    /// The picture at the start of the dialog where it is none of the
    /// system's icons, such as that of the app that a question is about. It
    /// is as large as an icon there.
    #[must_use]
    pub fn picture(mut self, picture: impl IntoElement<C>) -> Dialog<C> {
        self.picture = Some(picture.into_element());
        self
    }

    /// The text under a task dialog's main instruction.
    #[must_use]
    pub fn content(mut self, words: impl Into<Text>) -> Dialog<C> {
        self.content = Some(words.into());
        self
    }

    /// Draws what the content is filled in with in bold, as the names that a
    /// person checks before they answer.
    #[must_use]
    pub fn filled_in_strong(mut self) -> Dialog<C> {
        self.filled_in_strong = true;
        self
    }

    /// A choice shown as a command link: a button with the command's
    /// `.tooltip` under its label.
    #[must_use]
    pub fn command_link<G: Commands>(mut self, command: G) -> Dialog<C>
    where
        C: Uses<G>,
    {
        let act = Act::new(Rc::new(command), C::route());
        self.links.push(Element::new(
            crate::element::Kind::Widget(Rc::new(parts::LinkKind { act })),
            Vec::new(),
            false,
        ));
        self
    }

    /// A check box under the content, such as "Don't ask me again": it
    /// shows `value`, and its change sends the command `make` gives.
    #[must_use]
    pub fn verification<G>(mut self, value: bool, make: impl Fn(bool) -> G) -> Dialog<C>
    where
        C: Uses<G>,
        G: Commands + SetsValue<bool>,
    {
        self.verification = Some(toggle::<C, G>(value, make).into_element());
        self
    }

    /// What the dialog is at, for one that asks or says several things, one
    /// after the other. With another step the focus goes where it goes in a
    /// dialog that opens. Without one it goes to what took the place of what
    /// had it, and Enter could press a button that the person never saw.
    #[must_use]
    pub fn step(mut self, step: u64) -> Dialog<C> {
        self.step = step;
        self
    }

    /// Text behind a "Show details" line.
    #[must_use]
    pub fn details(mut self, words: impl Into<Text>) -> Dialog<C> {
        self.details = Some(words.into());
        self
    }

    /// A line at the dialog's foot.
    #[must_use]
    pub fn footer(mut self, words: impl Into<Text>) -> Dialog<C> {
        self.footer = Some(words.into());
        self
    }

    /// What stands under the words of a task dialog that asks for more than a
    /// button.
    pub(crate) fn fields(mut self, fields: Element<C>) -> Dialog<C> {
        self.body = Some(fields.width(Length::Fill));
        self
    }

    /// What the dialog shows and what its dismissal does.
    pub(crate) fn into_open(self) -> Open {
        let dismissal = self.cancel.clone().map(Press::Act);
        let cancel_at = self.cancel.as_ref().and_then(|cancel| {
            self.buttons.iter().position(|choice| choice.command.same(&*cancel.command))
        });
        let own_cancel = self.cancel.filter(|_| cancel_at.is_none());
        let mut order = order(
            self.buttons.iter().map(|choice| (choice.destructive, choice.primary)),
            own_cancel.is_some(),
        );
        if self.cancel_by_default && dismissal.is_some() {
            order = Order {
                listed: (0..self.buttons.len()).collect(),
                default: cancel_at.map_or(Default::Cancel, Default::Button),
            };
        }
        if self.led_by_content && order.default == Default::Cancel {
            order.default = Default::None;
        }
        let mut buttons: Vec<Element<C>> = Vec::new();
        for index in &order.listed {
            let choice = &self.buttons[*index];
            let emphasis = match order.default {
                _ if choice.destructive => Emphasis::Destructive,
                Default::Button(default) if default == *index => Emphasis::Primary,
                _ => Emphasis::Plain,
            };
            buttons.push((choice.make)(emphasis));
        }
        if let Some(cancel) = &own_cancel {
            buttons.push(parts::own_button(
                self.cancel_words.unwrap_or_else(|| Text::message("dukui-dialog-cancel")),
                Press::Act(cancel.clone()),
                if order.default == Default::Cancel { Emphasis::Primary } else { Emphasis::Plain },
            ));
        }
        let (enter, in_row) = match order.default {
            Default::Button(index) => {
                let at = order.listed.iter().position(|listed| *listed == index);
                (Some(Press::Act(self.buttons[index].act.clone())), at)
            }
            Default::Cancel => (own_cancel.map(Press::Act), Some(buttons.len() - 1)),
            Default::None => (None, None),
        };
        let name = self.main.clone();
        let task = self.task;
        let mut shown: Vec<Element<C>> = Vec::new();
        if let Some(main) = self.main {
            shown.push(text(main).heading().into_element());
        }
        if let Some(content) = self.content {
            let words = text(content);
            let words = if self.filled_in_strong { words.filled_in_strong() } else { words };
            shown.push(words.into_element());
        }
        shown.extend(self.body);
        shown.extend(self.links);
        shown.extend(self.verification);
        if let Some(details) = self.details {
            shown.push(Element::new(
                crate::element::Kind::Widget(Rc::new(parts::DetailsKind { text: details })),
                Vec::new(),
                false,
            ));
        }
        if let Some(picture) = self.picture {
            shown = vec![parts::beside_picture(picture, shown)];
        }
        let mut foot = vec![arrange(Arrangement::ButtonRow, buttons).width(Length::Fill)];
        if let Some(footer) = self.footer {
            foot.push(text(footer).caption().into_element());
        }
        let default = in_row.map(|at| vec![1, 0, at]);
        let kind = frame::FrameKind {
            name,
            task,
            enter,
            width: Some(self.width),
            default,
            to_edges: false,
        };
        Open { content: over(kind, shown, foot).node, dismissal, step: self.step }
    }
}

/// Makes the view of a window that is a dialog of another program's
/// ([`Window::over`](crate::Window::over)): `content` on the ground of a
/// dialog, with its edge and its grip. The screen reader calls it `name`.
///
/// Unlike a [`dialog`], it has the buttons that are in `content` and no
/// others, and as much room as its window.
pub fn sheet<C>(name: impl Into<Text>, content: impl IntoElement<C>) -> Element<C> {
    let kind = frame::FrameKind {
        name: Some(name.into()),
        task: false,
        enter: None,
        width: None,
        default: None,
        to_edges: false,
    };
    frame::framed(kind, content.into_element())
}

/// Which button is the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Default {
    /// The app's button of this index.
    Button(usize),
    /// DukUI's own Cancel.
    Cancel,
    /// There is none.
    None,
}

/// The dialog `kind` that shows `shown` over `foot`, each part under the one
/// before it.
fn over<C>(kind: frame::FrameKind, shown: Vec<Element<C>>, foot: Vec<Element<C>>) -> Element<C> {
    let stacked = |parts| arrange(Arrangement::Col, parts).spacing(Space::Unrelated);
    frame::framed_over(kind, stacked(shown).width(Length::Fill), stacked(foot).width(Length::Fill))
}

/// How a dialog's buttons are listed and which is the default: the
/// default first, then the others as the app wrote them. The row puts
/// them in the desktop style's order and Cancel after them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) listed: Vec<usize>,
    pub(crate) default: Default,
}

/// Orders buttons given as whether each is destructive and whether it is
/// marked `.primary()`. A destructive one is never the default, even when
/// marked, and says so in a debug build; a dialog whose only choices are
/// destructive has Cancel as its default, when it has one.
pub(crate) fn order(buttons: impl Iterator<Item = (bool, bool)>, has_cancel: bool) -> Order {
    let buttons: Vec<(bool, bool)> = buttons.collect();
    let mut chosen = None;
    for (index, (destructive, primary)) in buttons.iter().enumerate() {
        if *primary && *destructive {
            log::bug(format_args!(
                "button {index} of a dialog is marked `.primary()` and its command is \
                 destructive: a destructive command is never the default button"
            ));
        } else if *primary && chosen.is_none() {
            chosen = Some(index);
        }
    }
    let first_safe = buttons.iter().position(|(destructive, _)| !destructive);
    let default = match chosen.or(first_safe) {
        Some(index) => Default::Button(index),
        None if has_cancel => Default::Cancel,
        None => Default::None,
    };
    let mut listed: Vec<usize> = (0..buttons.len()).collect();
    if let Default::Button(index) = default {
        listed.retain(|listed| *listed != index);
        listed.insert(0, index);
    }
    Order { listed, default }
}

/// The question a command marked `confirm` asks: a task dialog whose main
/// instruction is the message's `.confirm` attribute, a button named for
/// what the command does, which stands out by `emphasis`, and Cancel as the
/// default button, so a stray Enter never runs it (section 9.1).
pub(crate) fn confirm_open(question: Text, command: &dyn AnyCommand, emphasis: Emphasis) -> Open {
    let yes = parts::own_button::<()>(label_message(command), Press::Confirm(true), emphasis);
    let cancel = Text::message("dukui-dialog-cancel");
    let no = parts::own_button::<()>(cancel, Press::Confirm(false), Emphasis::Primary);
    let name = Some(question.clone());
    let shown: Vec<Element<()>> = vec![text(question).heading().into_element()];
    let foot = vec![arrange(Arrangement::ButtonRow, vec![yes, no]).width(Length::Fill)];
    let kind = frame::FrameKind {
        name,
        task: true,
        enter: Some(Press::Confirm(false)),
        width: Some(WIDTH),
        default: Some(vec![1, 0, 1]),
        to_edges: false,
    };
    let dismissal = Some(Press::Confirm(false));
    Open { content: over(kind, shown, foot).node, dismissal, step: 0 }
}

/// The element that shows `dialog` over `inner` while it is `Some`.
pub(crate) fn attach<C>(inner: Element<C>, dialog: Option<Dialog<C>>) -> Element<C> {
    hosting(Some(inner), dialog.map(Dialog::into_open))
}
