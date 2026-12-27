// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a menu is made of, as plain data (section 20.1 of the design,
//! ADR 1038): the entries a view builds, the source of a menu that is
//! built when it opens, and the link that lets the menus of one open chain
//! close together.
//!
//! An entry is a [`Spec`]. The widgets that show a menu (`widget`,
//! `opener`) read specs and make elements of them; the window host
//! resolves the specs that depend on the window's state (the standard
//! commands and the standard menus, `host/menus.rs`) and builds the menus
//! a component's method gives. When an item shows the wrong label or
//! state, read its spec here before the widget.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;
use std::time::Duration;

use super::rolls::Rolls;
use crate::command::label_message;
use crate::controls::slider::Scale;
use crate::element::Act;
use crate::i18n::Translations;
use crate::ids::InstanceId;
use crate::image::Image;
use crate::keymap::{self, Shortcut};
use crate::standard::Standard;
use crate::widget::KeyCode;
use crate::window_tree::env::Env;
use crate::{CommandState, Text};

/// What an item shows before its label.
#[derive(Clone, Debug)]
pub(crate) enum Check {
    /// Its command's icon, if it has one.
    None,
    /// This picture, in place of its command's icon.
    Picture(Image),
    /// A check mark when the value is on.
    Mark(bool),
    /// A dot when it is the choice made.
    Radio(bool),
    /// Its command's icon alone, in a row with those beside it that are so
    /// too. The label is its tooltip.
    Tile,
    /// Its command's icon, and a track at the item's end that sets a value
    /// of the command.
    Slider(Rc<Track>),
}

/// The track of an item that is a slider. The item's act is the command for
/// the value it shows.
#[derive(Clone)]
pub(crate) struct Track {
    /// The value's place on the scale.
    pub(crate) place: f64,
    pub(crate) scale: Scale,
    /// The command that sets the value at a place.
    pub(crate) make: Rc<dyn Fn(f64) -> Act>,
    /// The value at a place, as a person reads it.
    pub(crate) words: fn(f64) -> Text,
}

impl fmt::Debug for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Track").field("place", &self.place).finish_non_exhaustive()
    }
}

/// What a submenu shows before its label.
#[derive(Clone, Debug)]
pub(crate) enum Mark {
    /// The system's icon of this name.
    Icon(&'static str),
    /// This picture.
    Picture(Image),
}

/// The standard menus (`menu::file!` and the rest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    File,
    Edit,
    View,
    Format,
    Window,
    Help,
}

impl Group {
    /// The message that titles the menu.
    pub(crate) fn title(self) -> Text {
        Text::message(match self {
            Group::File => "dukui-menu-file",
            Group::Edit => "dukui-menu-edit",
            Group::View => "dukui-menu-view",
            Group::Format => "dukui-menu-format",
            Group::Window => "dukui-menu-window",
            Group::Help => "dukui-menu-help",
        })
    }
}

/// What shows at the end of an item in place of its command's shortcut.
#[derive(Clone)]
pub(crate) enum Beside {
    /// Keys, such as `Super+E`.
    Keys(Rc<str>),
    /// A key that a person chose for a game.
    Key(KeyCode),
    /// Words that tell it from others, such as the folder of a file.
    Words(Text),
}

impl Beside {
    /// The keys as a tooltip shows them, if it is keys.
    pub(crate) fn spelled(&self, env: &Env) -> Option<String> {
        self.words(env, keymap::spelled)
    }

    /// The keys as the screen reader says them, if it is keys.
    pub(crate) fn spoken(&self, env: &Env) -> Option<String> {
        self.words(env, keymap::spoken)
    }

    fn words(&self, env: &Env, written: fn(&[Shortcut]) -> String) -> Option<String> {
        match self {
            Beside::Keys(keys) => keymap::read(keys).map(|keys| written(&keys)),
            Beside::Key(code) => Some(env.text(&code.label())),
            Beside::Words(_) => None,
        }
    }
}

/// A command as the entry of a menu or a bar places it, for the tip of the
/// entry: with the label and the keys the entry has in place of the
/// command's.
pub(crate) struct Placed<'a> {
    pub(crate) act: &'a Act,
    pub(crate) label: Option<&'a Text>,
    pub(crate) keys: Option<&'a Beside>,
}

/// One entry of a menu.
#[derive(Clone)]
pub(crate) enum Spec {
    /// An item that sends a command. `state` is what the window answered
    /// for it when the menu was built; none reads the window's answers.
    /// `beside` shows in place of the command's shortcut. `own` is the menu
    /// of the item itself, or empty.
    Command {
        act: Act,
        label: Option<Text>,
        check: Check,
        state: Option<CommandState>,
        beside: Option<Beside>,
        own: Rc<Vec<Spec>>,
    },
    /// A standard command, which goes to the nearest offer. `state` and
    /// `label` are what the window answered; none while it is not asked.
    Standard { standard: Standard, state: Option<CommandState>, label: Option<String> },
    /// The standard commands of a group that the window handles, then
    /// `extra`.
    Group { group: Group, extra: Vec<Spec> },
    /// A line between groups of items.
    Separator,
    /// What the items below it are about.
    Heading(Text),
    /// A submenu built with its menu.
    Submenu { label: Text, mark: Option<Mark>, items: Rc<Vec<Spec>> },
    /// A submenu built when it opens.
    Lazy { label: Text, mark: Option<Mark>, source: Rc<dyn MenuSource> },
    /// Show Details, which a context menu holds for an element with a
    /// hover card (section 20.2): the window answers with the path of the
    /// element, or drops the item when it has no card.
    Details { path: Option<Vec<usize>> },
}

impl Spec {
    /// Whether it, or an entry inside it, waits for the window's answer: a
    /// command's state decides whether its item can be chosen, so every
    /// menu asks for it before it shows.
    pub(crate) fn unresolved(&self) -> bool {
        match self {
            Spec::Command { state, own, .. } => state.is_none() || own.iter().any(Spec::unresolved),
            Spec::Standard { state, .. } => state.is_none(),
            Spec::Details { path } => path.is_none(),
            Spec::Group { .. } => true,
            Spec::Submenu { items, .. } => items.iter().any(Spec::unresolved),
            Spec::Separator | Spec::Heading(_) | Spec::Lazy { .. } => false,
        }
    }

    /// Whether it shows its icon alone, in a row with those beside it.
    pub(crate) fn is_tile(&self) -> bool {
        matches!(self, Spec::Command { check: Check::Tile, .. })
    }

    /// The commands the entry and what it holds send, for the element that
    /// shows the menu to offer.
    pub(crate) fn acts(&self, into: &mut Vec<Act>) {
        match self {
            Spec::Command { act, own, .. } => {
                into.push(act.clone());
                own.iter().for_each(|spec| spec.acts(into));
            }
            Spec::Submenu { items, .. } => items.iter().for_each(|spec| spec.acts(into)),
            Spec::Group { extra, .. } => extra.iter().for_each(|spec| spec.acts(into)),
            Spec::Standard { .. }
            | Spec::Details { .. }
            | Spec::Separator
            | Spec::Heading(_)
            | Spec::Lazy { .. } => {}
        }
    }

    /// What the item reads as, in `t`'s language.
    pub(crate) fn label(&self, t: &Translations) -> String {
        match self {
            Spec::Command { act, label, .. } => match label {
                Some(label) => t.format(label),
                None => t.format(&label_message(&*act.command)),
            },
            Spec::Standard { standard, label, .. } => label.clone().unwrap_or_else(|| {
                t.format(&label_message(standard as &dyn crate::command::AnyCommand))
            }),
            Spec::Submenu { label, .. } | Spec::Lazy { label, .. } | Spec::Heading(label) => {
                t.format(label)
            }
            Spec::Details { .. } => t.format(&Text::message("dukui-menu-show-details")),
            Spec::Group { .. } | Spec::Separator => String::new(),
        }
    }
}

/// A menu a component's method builds when it opens, with the component's
/// type hidden.
pub(crate) trait MenuSource {
    /// The name of the component type the method belongs to, for the log.
    fn owner_type(&self) -> &'static str;

    /// The entries `owner`'s method gives; none when `owner` is another
    /// type.
    fn build(&self, owner: &dyn Any) -> Option<Vec<Spec>>;
}

/// A [`MenuSource`] that calls `method` of the component `T`.
pub(crate) struct Method<T, F> {
    pub(crate) method: F,
    pub(crate) _owner: PhantomData<fn(&T)>,
}

impl<T: 'static, F: Fn(&T) -> Vec<Spec>> MenuSource for Method<T, F> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any) -> Option<Vec<Spec>> {
        owner.downcast_ref::<T>().map(&self.method)
    }
}

/// What the menus of one open chain share: whether the chain closed (an
/// item ran), the component whose menu method builds what the chain's
/// lazy menus need, and where in the view the element that opened it is.
pub(crate) struct Link {
    closed: Cell<bool>,
    parent: Option<Rc<Link>>,
    owner: Rc<Cell<Option<InstanceId>>>,
    origin: Rc<RefCell<Vec<usize>>>,
    /// The letters typed since the last pause, and when the last came.
    typed: RefCell<(String, Duration)>,
    /// The item of this menu the pointer is on, and when it came there.
    pointed: Cell<Option<(usize, Duration)>>,
    /// How far this menu is scrolled.
    rolls: Rolls,
}

impl Link {
    /// The link of a menu opened by an element.
    pub(crate) fn new() -> Rc<Link> {
        Rc::new(Link {
            closed: Cell::new(false),
            parent: None,
            owner: Rc::default(),
            origin: Rc::default(),
            typed: RefCell::default(),
            pointed: Cell::default(),
            rolls: Rolls::default(),
        })
    }

    /// The link of a submenu of `parent`'s menu.
    pub(crate) fn child(parent: &Rc<Link>) -> Rc<Link> {
        Rc::new(Link {
            closed: Cell::new(false),
            parent: Some(Rc::clone(parent)),
            owner: Rc::clone(&parent.owner),
            origin: Rc::clone(&parent.origin),
            typed: RefCell::default(),
            pointed: Cell::default(),
            rolls: Rolls::default(),
        })
    }

    /// Whether this menu, or one it hangs from, was closed.
    pub(crate) fn closed(&self) -> bool {
        self.closed.get() || self.parent.as_ref().is_some_and(|parent| parent.closed())
    }

    /// Closes this menu and those that hang from it.
    pub(crate) fn close(&self) {
        self.closed.set(true);
    }

    /// Closes the whole chain, as running an item does.
    pub(crate) fn close_all(&self) {
        self.close();
        if let Some(parent) = &self.parent {
            parent.close_all();
        }
    }

    /// Notes that the pointer moves on the item `index` of this menu at
    /// `now`. Returns whether it was on none or on another.
    pub(crate) fn point(&self, index: usize, now: Duration) -> bool {
        self.enter();
        let came = self.pointed().is_none_or(|(on, _)| on != index);
        if came {
            self.pointed.set(Some((index, now)));
        }
        came
    }

    /// Notes that the pointer is in this menu. The items of the menus it
    /// hangs from that the pointer crossed on its way here are left, so none
    /// of them closes this menu.
    pub(crate) fn enter(&self) {
        let mut above = self.parent.as_ref();
        while let Some(link) = above {
            link.pointed.set(None);
            above = link.parent.as_ref();
        }
    }

    /// Notes that the pointer is not on the item `index` any more.
    pub(crate) fn leave(&self, index: usize) {
        if self.pointed().is_some_and(|(on, _)| on == index) {
            self.forget();
        }
    }

    /// Forgets which item the pointer is on, until it moves.
    pub(crate) fn forget(&self) {
        self.pointed.set(None);
    }

    /// A key moved the focus: the items the pointer rests on, here and in
    /// the menus above, are forgotten until it moves, so that none of them
    /// takes the focus by opening its submenu.
    pub(crate) fn keyed(&self) {
        self.enter();
        self.forget();
    }

    /// The item of this menu the pointer is on, and since when.
    pub(crate) fn pointed(&self) -> Option<(usize, Duration)> {
        self.pointed.get()
    }

    /// How far this menu is scrolled, where it is higher than its room.
    pub(super) fn rolls(&self) -> &Rolls {
        &self.rolls
    }

    /// Notes the component whose methods build the chain's lazy menus.
    pub(crate) fn set_owner(&self, owner: Option<InstanceId>) {
        if owner.is_some() {
            self.owner.set(owner);
        }
    }

    /// Adds `typed` to the letters typed in this menu, which start over
    /// after `pause` with none, and gives them all.
    pub(crate) fn type_ahead(&self, typed: &str, now: Duration, pause: Duration) -> String {
        let mut held = self.typed.borrow_mut();
        if now.saturating_sub(held.1) > pause {
            held.0.clear();
        }
        held.1 = now;
        held.0.push_str(typed);
        held.0.clone()
    }

    /// Notes the path, in the window's view, of the element that opened
    /// the chain, which the state of the commands in its menus is asked
    /// from.
    pub(crate) fn set_origin(&self, path: &[usize]) {
        let mut origin = self.origin.borrow_mut();
        if origin.is_empty() {
            origin.extend_from_slice(path);
        }
    }

    /// The path noted by [`Link::set_origin`].
    pub(crate) fn origin(&self) -> Vec<usize> {
        self.origin.borrow().clone()
    }

    /// The component noted by [`Link::set_owner`].
    pub(crate) fn owner(&self) -> Option<InstanceId> {
        self.owner.get()
    }
}

/// What an element that shows a menu asks the window for, so the menu can
/// open: the answer to the standard commands in it, or the menu a method
/// builds.
pub(crate) enum Need {
    /// These entries hold standard commands whose state the window knows.
    Resolve(Rc<Vec<Spec>>),
    /// The component's method builds the menu.
    Build(Rc<dyn MenuSource>),
}

/// A request of the window host, with the path of the element that made
/// it and the link its answer goes under.
pub(crate) struct Ask {
    pub(crate) need: Need,
    pub(crate) link: Rc<Link>,
}
