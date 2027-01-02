// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys to a window (section 16.2). A key goes to the widgets on the
//! focus path first, the focused one first; then to the shortcuts of the
//! commands nearest the focus: those held on the focus path from the
//! focused element out, then the rest of the window in view order, then
//! the commands the components on the focus path and the models answer
//! to with no offer; then to DukUI's own commands; then to the window,
//! whose Tab and arrows move the focus.
//!
//! The nearest command a key reaches is the one it runs: when that one
//! cannot run, the window says why, and the key goes no further, so a
//! key never runs a command further from the focus than the person
//! expects. The first chord of a sequence (`Ctrl+K Ctrl+C`) is kept until
//! the next key, which only finishes a sequence.
//!
//! A focused text control is nearer still: the edit commands it handles
//! (Cut, Copy, Paste, Undo and the rest) come before any command of the
//! app's, and the text of a key no widget or shortcut took is typed into
//! it. Its Undo is the window's where the app keeps what is typed among the
//! window's steps, and as long as the person changed nothing in it. A command
//! that is `not_while_typing` has no key while one has the focus.
//! A dead key's accent waits at its caret for the letter it goes on
//! (`text_input.rs`).
//!
//! F6 moves the focus from region to region (`dock.rs`) before any widget
//! hears of it, unless a command of the app's that can run has the key.
//!
//! While a modal dialog or a popup that grabs has the keyboard, a key
//! reaches only the commands in it: the window behind a modal dialog
//! takes no input (section 20.3), so neither its shortcuts, its access
//! keys nor DukUI's own commands that act on it (Undo, Redo, Quit) run,
//! and its access keys do not show. The palette and the shortcuts window
//! still open, and list what the keys reach there. Nor does a key that was
//! down as a dialog opened or closed do more by repeating: holding the
//! shortcut that asks a question does not answer it, and holding the key by
//! which a game's loop pauses does not go on from the pause.
//!
//! A widget that waits for the keys something is to have
//! (`AnyWidget::holds_keys`) is before all of this: while it has the focus
//! each key goes to it alone, whatever it does elsewhere, and the window
//! server gives the window its own keys too.
//!
//! A game's view with the focus (`AnyWidget::captures`) comes before all of
//! this too, but the window server keeps its keys, and F11 stays the
//! window's.
//!
//! Escape first ends what the pointer drags, and does nothing else then.
//! Else it hides the tooltip that shows, and is taken by that unless a
//! menu is open. Else it takes back a composition the focused control
//! shows, then goes to the focus path like any key, and only when no widget
//! took it closes the last surface opened that takes input (`surfaces.rs`):
//! a field in a popover clears its search or drops its draft before the
//! popover closes. A surface that has the keyboard while the focus is not in
//! it closes first.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, KeyEvent as PlatformKey, Named, Platform, TabAct, WindowId};

use super::input::Lent;
use super::windows::AppAsk;
use super::{Common, WindowHost};
use crate::access::{Action, Politeness};
use crate::access_keys;
use crate::command::{AnyCommand, ErasedMake, Route};
use crate::document::EditKind;
use crate::element::{Act, Kind, Node};
use crate::holders::{Holders, component_in};
use crate::ids::{Address, InstanceId};
use crate::inspector::record::Via;
use crate::key::ElementKey;
use crate::keymap::{self, Keymap, Shortcut};
use crate::layout::Stride;
use crate::runtime::{StepName, Undone};
use crate::standard::Standard;
use crate::widget::{Event, KeyCode, KeyEvent, KeySet, PopupEvent};
use crate::window_tree::WindowTree;
use crate::window_tree::focus::Step;
use crate::{CommandState, Text};

/// The keyboard as a window sees it.
#[derive(Debug, Default)]
pub(super) struct Keys {
    /// The keys held down.
    pub(super) down: KeySet,
    /// The first chord of a sequence the person began.
    pending: Option<Shortcut>,
    /// The keys down that a sequence or a dead key took, whose release no
    /// widget is sent either, as none was sent their press.
    pub(super) taken: Vec<KeyCode>,
    /// The keys down whose cancel went to the widget that lost the focus
    /// while they were held: their release goes to no widget, as the one
    /// with the focus now was not sent their press.
    pub(super) canceled: Vec<KeyCode>,
    /// The key that went down last, the one that repeats, and what had it.
    begun: Option<(KeyCode, Front)>,
    /// When the last key went, which a key canceled when the window lost
    /// the keyboard, or the widget the focus, is stamped with.
    pub(super) last: Duration,
    /// Whether the last press was a key's, and not a pointer's or a
    /// finger's.
    pub(super) used: bool,
    /// Alt was pressed with no other key held, and nothing else since, so
    /// letting go opens the menu bar.
    pub(super) alt_alone: bool,
    /// The buttons' access keys: each with the path of the first button
    /// of its command in the window's view that shows.
    access: Vec<(char, Vec<usize>)>,
    /// The view or the languages changed, so the access keys are given
    /// again once the view is laid out.
    pub(super) access_due: bool,
    /// The window or surface whose focused widget has the desktop's keys
    /// too, as the platform was last told.
    pub(super) held_in: Option<WindowId>,
}

/// What has the keys before the rest of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Front {
    /// The modal dialog that is open, by its number.
    dialog: Option<u64>,
    /// Whether a game's view takes the key before the window does.
    game: bool,
}

/// What a key reaches.
pub(super) enum Reached {
    /// An edit command the focused widget handles, as it can run now.
    Standard(Standard, CommandState),
    /// A command held in the view, by the element at the path.
    Act(Vec<usize>, Act),
    /// A command a component or a model answers to with no offer, to it.
    Keyed(Address, Box<dyn AnyCommand>),
    /// One of DukUI's own.
    Own(Own),
}

impl Reached {
    /// Whether its key does nothing while the focus is in a text control
    /// ([`Attributes::not_while_typing`](crate::Attributes::not_while_typing)).
    fn waits_for_typing(&self) -> bool {
        match self {
            Reached::Act(_, act) => act.command.attributes().not_while_typing,
            Reached::Keyed(_, command) => command.attributes().not_while_typing,
            Reached::Standard(..) | Reached::Own(_) => false,
        }
    }
}

/// DukUI's own commands, which a key reaches when no command of the app
/// takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Own {
    Undo,
    Redo,
    Palette,
    ShowShortcuts,
    Help,
    Quit,
    NewWindow,
    Preferences,
    About,
    Close,
    FullScreen,
    /// Offered once a newer version is installed.
    Restart,
    NewTab,
    ShowNextTab,
    ShowPreviousTab,
    MoveTab,
    MergeWindows,
}

impl Own {
    const ALL: [(Own, &'static str); 17] = [
        (Own::Undo, "edit.undo"),
        (Own::Redo, "edit.redo"),
        (Own::Palette, keymap::PALETTE),
        (Own::ShowShortcuts, "app.show-shortcuts"),
        (Own::Help, "app.help"),
        (Own::Quit, "app.quit"),
        (Own::NewWindow, "app.new-window"),
        (Own::Preferences, "app.preferences"),
        (Own::About, "app.about"),
        (Own::Close, "app.close"),
        (Own::FullScreen, "view.full-screen"),
        (Own::Restart, "app.restart"),
        (Own::NewTab, "window.new-tab"),
        (Own::ShowNextTab, "window.show-next-tab"),
        (Own::ShowPreviousTab, "window.show-previous-tab"),
        (Own::MoveTab, "window.move-tab-to-new-window"),
        (Own::MergeWindows, "window.merge-all-windows"),
    ];

    /// The ID of the command in the keymap.
    pub(super) fn id(self) -> &'static str {
        Own::ALL.iter().find(|(own, _)| *own == self).map_or("", |(_, id)| id)
    }
}

/// A command a key may reach, with every sequence that reaches it.
pub(super) struct Reachable {
    pub(super) keys: Vec<Vec<Shortcut>>,
    /// Whether the person chose the keys.
    pub(super) given: bool,
    pub(super) reached: Reached,
}

impl Keys {
    /// Whether the press of `key` was used before, so that this event of it
    /// goes nowhere. A key a sequence took is its own until it comes up, the
    /// palette it may have opened notwithstanding, and one that was down as
    /// a modal dialog opened or closed, or as a game's view lost the keyboard
    /// that had taken it, does not repeat in what came: `front` has the keys
    /// now.
    fn is_spent(&mut self, key: &PlatformKey, code: KeyCode, front: Front) -> bool {
        if key.pressed && !key.repeat {
            self.begun = Some((code, front));
        } else if key.pressed
            && let Some((begun, had)) = self.begun
            && begun == code
            && (had.dialog != front.dialog || (had.game && !front.game))
        {
            return true;
        }
        if let Some(at) = self.taken.iter().position(|taken| *taken == code) {
            if !key.pressed {
                self.taken.swap_remove(at);
            }
            return true;
        }
        let canceled = self.canceled.iter().position(|canceled| *canceled == code);
        if !key.pressed
            && let Some(at) = canceled
        {
            self.canceled.swap_remove(at);
            return true;
        }
        false
    }
}

impl WindowHost {
    /// Sends `key` where section 16.2 says, and runs what it reaches.
    pub(super) fn key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) {
        self.find_before_key(app, key);
        self.lay_out(app);
        let escape = key.pressed && key.key == Key::Named(Named::Escape);
        if escape {
            let event = Event::from_platform_key(key, self.keys.down.clone());
            if self.drag_escape(app) || self.cancel_pan(app) || self.held_escape(app, &event) {
                return;
            }
        }
        // Ctrl and Shift held or let go change what a drag offers, with the
        // pointer still.
        if app.drag.is_none() {
            self.drag_modifiers(app, key.modifiers);
        }
        self.keys.last = key.time;
        self.keys.used |= key.pressed;
        let code = KeyCode::from_evdev(key.code);
        // The release of a key that was canceled when the window lost the
        // keyboard, let go after it has it again.
        let stray = !key.pressed && !self.keys.down.contains(code);
        if key.pressed {
            self.keys.down.press(code);
        } else {
            self.keys.down.release(code);
        }
        if self.tree.focus_holds_keys() {
            self.held_key(app, key, code);
            return;
        }
        if self.tree.focus_captures(key) {
            if !stray {
                self.captured_key(app, key, code);
            }
            return;
        }
        self.key_of_window(app, key, code);
    }

    /// Does with `key` what the window does with one that the widget numbered
    /// `serial` captured and had no use for, if that has the focus still.
    pub(super) fn key_back<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        serial: u64,
        key: &PlatformKey,
    ) {
        if self.tree.focused_serial() == Some(serial) {
            let key = PlatformKey { window: self.id, ..key.clone() };
            self.key_of_window(app, &key, KeyCode::from_evdev(key.code));
        }
    }

    /// Sends `key`, which no widget captured, on its way through the window.
    fn key_of_window<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
        code: KeyCode,
    ) {
        let escape = key.pressed && key.key == Key::Named(Named::Escape);
        let alt =
            self.keys.down.contains(KeyCode::AltLeft) || self.keys.down.contains(KeyCode::AltRight);
        let mut paths: Vec<Vec<usize>> =
            self.keys.access.iter().map(|(_, path)| path.clone()).collect();
        // The menus' items and the menu bar's titles show their access keys
        // too: those in reach.
        let from = self.surfaces.key_scope().unwrap_or(0);
        paths.extend(
            self.surfaces.roots().into_iter().filter(|root| *root >= from).map(|root| vec![root]),
        );
        if from == 0 {
            paths.extend(self.tree.menu_bar_path());
        }
        self.tree.show_access_keys(alt, &paths);
        if self.menu_bar_key(app, key, code) {
            return;
        }
        if self.keys.is_spent(key, code, self.front(false)) {
            return;
        }
        if self.palette_key(app, key) || self.emoji_key(app, key) {
            return;
        }
        if escape && self.picks_none() {
            self.keys.taken.push(code);
            return;
        }
        // An Escape that hid a tooltip did what the person saw it do.
        if escape && self.tip_escaped(app) {
            self.keys.taken.push(code);
            return;
        }
        if escape && !self.escape_reaches_focus() && self.escape_surface(app) {
            self.keys.taken.push(code);
            return;
        }
        let begins = key.pressed && !is_modifier(&key.key);
        if begins {
            self.tip_typed(app);
            self.let_lists_go(self.tree.focus().map(<[usize]>::to_vec).as_deref());
        }
        let plain = !(key.modifiers.control || key.modifiers.alt || key.modifiers.logo);
        if key.pressed
            && plain
            && key.key == Key::Named(Named::F(6))
            && !self.is_the_apps(app, key)
            && self.region_f6(key.modifiers.shift)
        {
            self.keys.taken.push(code);
            return;
        }
        if begins && self.keys.pending.is_some() {
            // The key after a sequence's first chord only finishes one. A
            // repeat of the first chord, whose press the widgets were
            // sent, is not taken.
            self.shortcut(app, key);
            if !key.repeat {
                self.keys.taken.push(code);
            }
            return;
        }
        if self.dead_key(app, key) || self.composition_escaped(app, key) {
            self.keys.taken.push(code);
            return;
        }
        let dispatched = self.tree.event(&Event::from_platform_key(key, self.keys.down.clone()));
        self.send(app, &dispatched.sent);
        if dispatched.handled {
            // Arrows a list or a group took move the keyboard's place, which
            // the ring then shows, however the focus came there (16.1).
            if begins && moves_the_place(&key.key) {
                self.tree.note_led();
            }
            return;
        }
        // An Escape the focused widget and those around it left closes the
        // popover it is in, or the last surface opened that takes input.
        if escape && self.escape_closes_surface() {
            self.take_sent_key(app, code);
            self.escape_surface(app);
            return;
        }
        // An Escape for a part of the window, before the window's own.
        if escape && let Some(part) = self.tree.escape_command() {
            self.take_sent_key(app, code);
            self.send(app, &[part]);
            return;
        }
        // An Escape nothing else took leaves full screen (section 7.3).
        if escape && self.full_screen {
            self.take_sent_key(app, code);
            self.toggle_full_screen(app);
            return;
        }
        // Nor one that a menu of the desktop's own left: it closes, as when
        // the person presses elsewhere.
        if escape && self.panel.is_some_and(|placed| placed.panel.dismiss) {
            self.take_sent_key(app, code);
            self.ask_close(app);
            return;
        }
        // And one that a panel that stays left gives the keyboard back.
        if escape && self.panel.is_some() {
            self.take_sent_key(app, code);
            self.leave_keyboard(app);
            return;
        }
        if !begins {
            return;
        }
        self.tree.show_ring(true);
        // A key that types, with no Ctrl, Alt or Super held, goes into a
        // focused control that takes text before any shortcut, so a
        // shortcut of a bare letter, Space or `?` never keeps the person
        // from typing it there.
        let held = key.modifiers;
        let types_first =
            !(held.control || held.alt || held.logo) && self.tree.focused_text_input().is_some();
        let taken = (types_first && self.typed(app, key))
            || self.part_key(app, key, code)
            || self.shortcut(app, key)
            || (!types_first && self.typed(app, key))
            || self.access_key(app, key)
            || self.inspector_key(app, key);
        if !taken {
            self.window_key(app, key);
        }
    }

    /// Sends `key` to the focused widget alone, which holds every key. The
    /// key it waited for is its own until it comes up, though the widget
    /// waits no longer by then.
    fn held_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey, code: KeyCode) {
        self.keys.alt_alone = false;
        if self.keys.is_spent(key, code, self.front(false)) {
            return;
        }
        if key.pressed && !key.repeat && !is_modifier(&key.key) {
            self.keys.taken.push(code);
        }
        let event = Event::from_platform_key(key, self.keys.down.clone());
        let dispatched = self.tree.deliver_focused(&event);
        self.send(app, &dispatched.sent);
    }

    /// Sends `key` to the focused widget alone, a game's view, which takes it
    /// before the window does and hears of its release too.
    fn captured_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey, code: KeyCode) {
        self.keys.alt_alone = false;
        if self.keys.is_spent(key, code, self.front(true)) {
            return;
        }
        // An accent waits for its letter, which only a text field has a use
        // for.
        if self.dead_key(app, key) || self.composition_escaped(app, key) {
            self.keys.taken.push(code);
            return;
        }
        let event = Event::from_platform_key(key, self.keys.down.clone());
        let dispatched = self.tree.deliver_focused(&event);
        self.send(app, &dispatched.sent);
    }

    /// What has the keys now, a `game`'s view or not.
    fn front(&self, game: bool) -> Front {
        Front { dialog: self.surfaces.modal_dialog(), game }
    }

    /// Tells the platform whether the widget with the focus holds every key,
    /// when that changed.
    pub(super) fn tell_held_keys<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open {
            return;
        }
        let holds = self.tree.focus_holds_keys().then(|| self.focus_surface().0);
        if holds == self.keys.held_in {
            return;
        }
        let tell = [(self.keys.held_in.take(), false), (holds, true)];
        for (window, holds) in tell {
            let Some(window) = window else { continue };
            if let Err(error) = app.platform.hold_keys(window, holds) {
                crate::log::info(format_args!("the desktop's keys were not asked for: {error}"));
            }
        }
        self.keys.held_in = holds;
    }

    /// F10, and Alt pressed and let go alone, open the menu bar's first
    /// menu (section 16.2). Returns whether the key was taken.
    fn menu_bar_key<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
        code: KeyCode,
    ) -> bool {
        let alt = key.key == Key::Named(Named::Alt);
        let held = key.modifiers;
        if key.pressed {
            if alt && !key.repeat {
                // Ctrl and Alt begin chords of the desktop's, whose other
                // key this window is not told of.
                self.keys.alt_alone = !(held.control || held.logo || held.shift);
            } else if !alt {
                self.keys.alt_alone = false;
            }
            let plain = !(held.control || held.alt || held.logo || held.shift);
            if key.key == Key::Named(Named::F(10))
                && plain
                && !key.repeat
                && !self.surfaces.takes_input()
                && self.open_menu_bar_over_tips(app)
            {
                self.keys.taken.push(code);
                return true;
            }
            return false;
        }
        alt && std::mem::take(&mut self.keys.alt_alone)
            && !self.surfaces.takes_input()
            && self.open_menu_bar_over_tips(app)
    }

    /// Opens the menu bar's first menu, first hiding the tip that shows,
    /// which takes no input and so keeps no key from the bar. Returns
    /// whether the window has a menu bar.
    fn open_menu_bar_over_tips<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        if self.tree.menu_bar_path().is_none() {
            return false;
        }
        self.tip_pressed(app);
        self.open_menu_bar(app)
    }

    /// Types the text of `key`, which no widget took, into the widget with
    /// the focus. Returns whether that widget took it.
    fn typed<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        let Some(text) = key.text.clone().filter(|text| !text.is_empty()) else { return false };
        let dispatched = self.tree.deliver_focused(&Event::Text(text));
        self.send(app, &dispatched.sent);
        dispatched.handled
    }

    /// Gives each button of `view` the access key it shows, so no two
    /// buttons of the window share one, and keeps which button each
    /// presses. Two buttons of one command share the command's key.
    pub(super) fn assign_access_keys(&mut self, view: &Node) {
        let mut buttons = access_keys::buttons(view);
        // A key never presses a button the person cannot see, nor one that
        // a modal dialog, a menu or a cover keeps the keys from.
        let tree = &self.tree;
        let scope = self.surfaces.key_scope();
        buttons.retain(|(path, _)| {
            scope.is_none_or(|scope| path.first() == Some(&scope))
                && (0..=path.len()).all(|depth| shown(tree, &path[..depth]))
                && !tree.is_covered(path)
        });
        let mut seen = Vec::new();
        buttons.retain(|(_, act)| {
            let new = !seen.contains(&act.command.id());
            seen.push(act.command.id());
            new
        });
        let env = self.tree.env();
        let words: Vec<String> = buttons.iter().map(|(_, act)| env.label(&*act.command)).collect();
        let written: Vec<Option<String>> = buttons
            .iter()
            .map(|(_, act)| env.command_attribute(&*act.command, "access-key"))
            .collect();
        let labels: Vec<access_keys::Label<'_>> = words
            .iter()
            .zip(&written)
            .map(|(words, written)| access_keys::Label { words, written: written.as_deref() })
            .collect();
        let assigned = access_keys::assign(&labels);
        let mut shown = HashMap::new();
        self.keys.access.clear();
        for ((path, act), key) in buttons.into_iter().zip(assigned) {
            if let Some(key) = key {
                self.keys.access.push((key.key, path));
                shown.insert(act.command.id(), key);
            }
        }
        let paths: Vec<Vec<usize>> =
            self.keys.access.iter().map(|(_, path)| path.clone()).collect();
        self.tree.set_access_keys(shown, &paths);
    }

    /// Presses the button whose access key `key` is, when Alt is held
    /// with it alone, saying why when its command cannot run. Returns
    /// whether the key was taken.
    fn access_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        let held = key.modifiers;
        if !held.alt || held.control || held.logo || held.shift {
            return false;
        }
        let typed = match &key.key {
            Key::Character(typed) => typed.chars().next().or(key.latin),
            _ => key.latin,
        };
        let Some(typed) = typed.map(|typed| typed.to_lowercase().next().unwrap_or(typed)) else {
            return false;
        };
        if self.menu_title_key(app, typed) {
            return true;
        }
        let Some(path) =
            self.keys.access.iter().find(|(key, _)| *key == typed).map(|(_, p)| p.clone())
        else {
            return false;
        };
        let Some(view) = self.view.clone() else { return false };
        let Some(act) = node_at(&view, &path).and_then(|node| match &node.kind {
            Kind::Widget(kind) => kind.command().cloned(),
            Kind::Empty | Kind::Part(_) => None,
        }) else {
            return false;
        };
        app.runtime.arrives_by(Via::Shortcut);
        self.reach(app, &view, Reached::Act(path, act));
        true
    }

    /// Opens the menu of the menu bar whose title has `letter` as its
    /// access key. Returns whether one did.
    fn menu_title_key<P: Platform>(&mut self, app: &mut Common<P>, letter: char) -> bool {
        if self.surfaces.takes_input() {
            return false;
        }
        let Some(bar) = self.tree.menu_bar_path() else { return false };
        let sent = self.tree.deliver(&[bar], &Event::Popup(PopupEvent::AccessKey(letter)));
        self.send(app, &sent.sent);
        sent.handled
    }

    /// The app's windows lost the keyboard: each key held is canceled to
    /// the widgets, which then act on none of them, a sequence begun ends,
    /// and so does a dead key's accent waiting for its letter; the access
    /// keys Alt showed go, and Alt let go elsewhere opens no menu.
    pub(super) fn keyboard_left<P: Platform>(&mut self, app: &mut Common<P>) {
        self.keyboard.left();
        self.cancel_pan(app);
        self.keys.pending = None;
        self.keys.alt_alone = false;
        self.pointer_lock.person_left();
        if matches!(self.pointer.lent, Lent::Used(_)) {
            self.pointer.lent = Lent::No;
        }
        let mut paths: Vec<Vec<usize>> =
            self.keys.access.iter().map(|(_, path)| path.clone()).collect();
        paths.extend(self.surfaces.roots().into_iter().map(|root| vec![root]));
        paths.extend(self.tree.menu_bar_path());
        self.tree.show_access_keys(false, &paths);
        let taken = std::mem::take(&mut self.keys.taken);
        let canceled = std::mem::take(&mut self.keys.canceled);
        self.end_composition(app);
        let held: Vec<KeyCode> = self.keys.down.iter().collect();
        let mut sent = Vec::new();
        for code in held {
            self.keys.down.release(code);
            // A key the widgets were not sent, or were sent the cancel
            // of, has no cancel owed.
            if taken.contains(&code) || canceled.contains(&code) {
                continue;
            }
            let cancel = KeyEvent::cancel(code, self.keys.down.clone(), self.keys.last);
            sent.extend(self.tree.event(&Event::Key(cancel)).sent);
        }
        self.send(app, &sent);
    }

    /// Whether the key `code` went down in the window and has not come up.
    pub(super) fn holds_key(&self, code: u32) -> bool {
        self.keys.down.contains(KeyCode::from_evdev(code))
    }

    /// The widget whose serial is `serial` lost the focus: each key held
    /// that it was sent the press of is canceled to it and the widgets
    /// above it, which act on none of them, and their releases go to no
    /// widget (section 16.2).
    pub(super) fn cancel_keys_to<P: Platform>(&mut self, app: &mut Common<P>, serial: u64) {
        let held: Vec<KeyCode> = self.keys.down.iter().collect();
        let chain = self.tree.chain_of_serial(serial);
        let mut sent = Vec::new();
        for code in held {
            if self.keys.taken.contains(&code) || self.keys.canceled.contains(&code) {
                continue;
            }
            self.keys.canceled.push(code);
            if chain.is_empty() {
                continue;
            }
            let cancel = KeyEvent::cancel(code, self.keys.down.clone(), self.keys.last);
            sent.extend(self.tree.deliver(&chain, &Event::Key(cancel)).sent);
        }
        self.send(app, &sent);
    }

    /// Takes the key at `code`, whose press the widgets on the focus path
    /// were sent and left, for the window itself: they are sent its
    /// cancel, since its repeats and its release go to no widget.
    fn take_sent_key<P: Platform>(&mut self, app: &mut Common<P>, code: KeyCode) {
        let chain =
            self.tree.focused_serial().map_or_else(Vec::new, |at| self.tree.chain_of_serial(at));
        if !chain.is_empty() {
            let cancel = KeyEvent::cancel(code, self.keys.down.clone(), self.keys.last);
            let sent = self.tree.deliver(&chain, &Event::Key(cancel)).sent;
            self.send(app, &sent);
        }
        self.keys.taken.push(code);
    }

    /// Sends the command of the part of the window that hears the key at
    /// `code` for an action of a game. Returns whether there is one, which
    /// has the key until it comes up, so holding it sends one command, and
    /// none when it went down before the part was there to hear it.
    fn part_key<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &PlatformKey,
        code: KeyCode,
    ) -> bool {
        let held = key.modifiers;
        if held.control || held.alt || held.logo {
            return false;
        }
        let Some(part) = self.tree.key_command(code) else { return false };
        self.take_sent_key(app, code);
        if !key.repeat {
            self.send(app, &[part]);
        }
        true
    }

    /// Runs the nearest command whose shortcut `key` is, or keeps `key` as
    /// a sequence's first chord. Returns whether the key was taken.
    fn shortcut<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        let Some(view) = self.view.clone() else { return false };
        let mut reachable = self.reachable(app, &view);
        // A key that the person gave a command is that one's, however near
        // another is that the app gave the same. What is typed into keeps the
        // keys that edit it.
        let first =
            |found: &Reachable| found.given || matches!(found.reached, Reached::Standard(..));
        reachable.sort_by_key(|found| !first(found));
        let Some(begun) = self.keys.pending.take() else {
            // The Paste key is every key that pastes, whatever the person
            // bound to that.
            let paste = Standard::Paste.id();
            let pasting =
                if key.pastes() { self.tree.env().keymap.style_keys(paste) } else { Vec::new() };
            // The nearest command the key runs, or whose sequence it
            // begins, has it.
            let nearest = reachable.into_iter().find_map(|found| {
                found
                    .keys
                    .iter()
                    .find_map(|sequence| match sequence.as_slice() {
                        _ if pasting.contains(sequence) => Some(Ok(())),
                        [only] if keymap::matches(only, key) => Some(Ok(())),
                        [first, _] if keymap::matches(first, key) => Some(Err(*first)),
                        _ => None,
                    })
                    .map(|took| (took, found.reached))
            });
            return match nearest {
                Some((Ok(()), reached)) => {
                    if self.tree.focused_text_input().is_some() && reached.waits_for_typing() {
                        let why = Text::message("dukui-keys-while-typing");
                        self.refused(&CommandState::unavailable(why));
                        return true;
                    }
                    app.runtime.arrives_by(Via::Shortcut);
                    self.reach(app, &view, reached);
                    true
                }
                Some((Err(first), _)) => {
                    self.keys.pending = Some(first);
                    true
                }
                None => false,
            };
        };
        // The first chord held down repeats, and the sequence waits on.
        if key.repeat && keymap::matches(&begun, key) {
            self.keys.pending = Some(begun);
            return true;
        }
        let finishes = |sequence: &[Shortcut]| matches!(sequence, [first, then] if *first == begun && keymap::matches(then, key));
        if let Some(found) =
            reachable.into_iter().find(|found| found.keys.iter().any(|keys| finishes(keys)))
        {
            app.runtime.arrives_by(Via::Shortcut);
            self.reach(app, &view, found.reached);
        }
        // A sequence the person began takes the key that follows, whether
        // it finishes one or not.
        true
    }

    /// Whether a command of the app's has `key` and can run now: one that
    /// DukUI has a use for itself is then the app's.
    fn is_the_apps<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) -> bool {
        let Some(view) = self.view.clone() else { return false };
        let has =
            |keys: &Vec<Shortcut>| matches!(keys.as_slice(), [only] if keymap::matches(only, key));
        let reachable = self.reachable(app, &view);
        let mut found = reachable.iter().filter(|found| found.keys.iter().any(has));
        found.any(|found| match &found.reached {
            Reached::Act(path, act) => {
                app.runtime.act_state(self.root, &view, path, act).is_available()
            }
            Reached::Keyed(to, command) => keyed_state(app, *to, &**command).is_available(),
            Reached::Standard(..) | Reached::Own(_) => false,
        })
    }

    /// The commands a key may reach now, the nearest first: those in the
    /// surface that holds the keys while one has the keyboard.
    pub(super) fn reachable<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
    ) -> Vec<Reachable> {
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let scope = self.surfaces.key_scope().or_else(|| self.surfaces.scope_of(&focus));
        self.reachable_within(app, view, &focus, scope)
    }

    /// The commands reachable as if the focus were at `focus`, the
    /// nearest first: what the menus list while they have the focus.
    pub(super) fn reachable_from<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        focus: &[usize],
    ) -> Vec<Reachable> {
        let scope = self.surfaces.scope_of(focus);
        self.reachable_within(app, view, focus, scope)
    }

    /// The commands reachable as if the focus were at `focus`, the
    /// nearest first, in the root's child `scope` alone when there is
    /// one: a modal dialog's or a popup's that grabs.
    fn reachable_within<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        focus: &[usize],
        scope: Option<usize>,
    ) -> Vec<Reachable> {
        let keymap = &self.tree.env().keymap;
        let within = |path: &[usize]| scope.is_none_or(|scope| path.first() == Some(&scope));
        // The focused widget's edit commands are the nearest offers of
        // all.
        let mut standards = if within(focus) { self.tree.standards_at(focus) } else { Vec::new() };
        if let Some((control, is_changed)) = self.tree.sends_edits(focus) {
            standards.retain(|(standard, state)| {
                let redo = match standard {
                    Standard::Undo => false,
                    Standard::Redo => true,
                    _ => return true,
                };
                let is_the_windows = match app.runtime.next_edited(self.root, redo) {
                    Some(Some(edited)) => edited == control || !state.is_available(),
                    Some(None) => !is_changed,
                    None => false,
                };
                !is_the_windows
            });
        }
        let mut reachable: Vec<Reachable> = standards
            .into_iter()
            .map(|(standard, state)| Reachable {
                keys: keymap.style_keys(standard.id()),
                given: keymap.is_given(standard.id(), None),
                reached: Reached::Standard(standard, state),
            })
            .collect();
        let mut held = Vec::new();
        for depth in (0..=focus.len()).rev() {
            let path = &focus[..depth];
            if let Some(node) = node_at(view, path)
                && shown(&self.tree, path)
                && !path.is_empty()
                && within(path)
            {
                held_by(node, path, &mut held);
            }
        }
        if scope.is_none()
            && let Some(node) = node_at(view, &[])
        {
            held_by(node, &[], &mut held);
        }
        match scope {
            Some(scope) => {
                if let Some(node) = view.children.get(scope) {
                    shown_rest(node, &self.tree, focus, &mut vec![scope], &mut held);
                }
            }
            None => shown_rest(view, &self.tree, focus, &mut Vec::new(), &mut held),
        }
        reachable.extend(held.iter().map(|(path, act)| Reachable {
            keys: command_keys(keymap, &*act.command, act.command.attributes().shortcuts),
            given: is_given(keymap, &*act.command),
            reached: Reached::Act(path.clone(), act.clone()),
        }));
        // In a surface that holds the keys, the components and models
        // whose elements are in it answer, and not the window's.
        let inside = scope.map(|scope| answering_within(view, focus, scope));
        let keyed = app.runtime.keyed_along(self.root, view, focus);
        let keyed = keyed
            .into_iter()
            .filter(|(to, _)| inside.as_ref().is_none_or(|inside| inside.contains(to)));
        for (to, keyed) in keyed {
            let reached = match keyed.make {
                ErasedMake::Whole(command) => {
                    let (keys, given) = if keyed.keys == command.attributes().shortcuts {
                        let keys = command_keys(keymap, &*command, keyed.keys);
                        (keys, is_given(keymap, &*command))
                    } else {
                        (written(keyed.keys), false)
                    };
                    reachable.push(Reachable {
                        keys,
                        given,
                        reached: Reached::Keyed(to, command.clone_command()),
                    });
                    continue;
                }
                ErasedMake::Rebind { id, rebind } => {
                    held.iter().find(|(_, act)| act.command.id() == id).and_then(|(path, act)| {
                        let command: Rc<dyn AnyCommand> = Rc::from(rebind(&*act.command)?);
                        Some(Reached::Act(path.clone(), Act::new(command, act.route)))
                    })
                }
            };
            if let Some(reached) = reached {
                reachable.push(Reachable { keys: written(keyed.keys), given: false, reached });
            }
        }
        let dialog = scope.is_some_and(|scope| self.surfaces.is_dialog(scope));
        for (own, id) in Own::ALL {
            // The window's own act on the window, which a modal dialog or
            // a menu keeps the keys from; the palette and the shortcuts
            // window list what the keys reach in a dialog. A new window
            // is the app's first kind, which a single-window app has one
            // of at most, and not every app has a Preferences window.
            let reaches = match own {
                // A panel of the desktop's is no window to work in: it has
                // no palette and no full screen, and the app it is of is
                // not one that the person quits.
                Own::Undo | Own::Redo | Own::Close if self.panel.is_some() => scope.is_none(),
                _ if self.panel.is_some() => false,
                Own::Palette | Own::ShowShortcuts => scope.is_none() || dialog,
                Own::Help => (scope.is_none() || dialog) && self.help_page().is_some(),
                Own::NewWindow => scope.is_none() && app.new_window,
                Own::Preferences => scope.is_none() && app.preferences,
                Own::Restart => scope.is_none() && app.notices.installed(),
                Own::NewTab => scope.is_none() && self.tabs.makes(),
                Own::ShowNextTab | Own::ShowPreviousTab | Own::MoveTab | Own::MergeWindows => {
                    scope.is_none() && self.tabs.may_share(app.new_window)
                }
                Own::Undo | Own::Redo | Own::Quit | Own::About | Own::Close | Own::FullScreen => {
                    scope.is_none()
                }
            };
            if reaches {
                let (keys, given) = (keymap.style_keys(id), keymap.is_given(id, None));
                reachable.push(Reachable { keys, given, reached: Reached::Own(own) });
            }
        }
        reachable
    }

    /// Runs `reached`, or says why it cannot run.
    pub(super) fn reach<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        reached: Reached,
    ) {
        app.runtime.window_used(self.root);
        match reached {
            Reached::Standard(standard, state) => {
                if self.refused(&state) {
                    return;
                }
                if standard == Standard::EmojiAndSymbols {
                    self.open_emoji_to_type(app);
                    return;
                }
                let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
                let Some(offer) = self.tree.standard_offer(&focus, standard) else { return };
                let dispatched = self.tree.deliver(&[offer], &Event::Standard(standard));
                self.send(app, &dispatched.sent);
            }
            Reached::Act(path, act) => {
                let state = app.runtime.act_state(self.root, view, &path, &act);
                if !self.refused(&state) {
                    self.send(app, &[(path, act)]);
                }
            }
            Reached::Keyed(to, command) => {
                if !self.refused(&keyed_state(app, to, &*command)) {
                    self.send_to(app, to, command);
                }
            }
            Reached::Own(own) if self.refused(&self.tabs.state_of(own)) => {}
            Reached::Own(Own::Undo) => self.replay(app, false),
            Reached::Own(Own::Redo) => self.replay(app, true),
            Reached::Own(Own::Palette) => self.open_palette(app),
            Reached::Own(Own::ShowShortcuts) => self.show_shortcuts(app),
            Reached::Own(Own::Help) => self.open_help(app),
            Reached::Own(Own::Quit) => app.asks.push(AppAsk::Quit),
            Reached::Own(Own::NewWindow) => app.asks.push(AppAsk::NewWindow),
            Reached::Own(Own::Preferences) => app.asks.push(AppAsk::Preferences),
            Reached::Own(Own::About) => app.asks.push(AppAsk::About),
            Reached::Own(Own::Close) => self.ask_close(app),
            Reached::Own(Own::FullScreen) => self.toggle_full_screen(app),
            Reached::Own(Own::Restart) => app.asks.push(AppAsk::Restart),
            Reached::Own(Own::NewTab) => app.asks.push(AppAsk::NewTab(self.public)),
            Reached::Own(Own::ShowNextTab) => self.act_on_tabs(app, TabAct::ShowNext),
            Reached::Own(Own::ShowPreviousTab) => self.act_on_tabs(app, TabAct::ShowPrevious),
            Reached::Own(Own::MoveTab) => self.act_on_tabs(app, TabAct::MoveOut),
            Reached::Own(Own::MergeWindows) => self.act_on_tabs(app, TabAct::MergeAll),
        }
    }

    /// Undoes the window's last step, or redoes the last undone when
    /// `redo`: a step whose inverse can no longer run is dropped, and the
    /// person told so; one that cannot run yet stays, and the person is
    /// told why (section 9.10). An inverse is asked when its turn comes, so
    /// either may show only as the step runs.
    pub(super) fn replay<P: Platform>(&mut self, app: &mut Common<P>, redo: bool) {
        let root = Some(self.root);
        let done = if redo { app.runtime.redo(root) } else { app.runtime.undo(root) };
        let done = match done {
            Undone::Ran => {
                self.run_batch(app);
                app.runtime.take_fell_short().unwrap_or(Undone::Ran)
            }
            other => other,
        };
        match done {
            Undone::Ran => {}
            Undone::Nothing => {
                let words = self.tree.env().text(&crate::text::nothing_to_undo(redo));
                self.tree.say(words, Politeness::Polite);
            }
            Undone::Refused(state) => {
                self.refused(&state);
            }
            Undone::Gone { lead, edit, reason } => {
                let step = lead.as_deref().map_or_else(String::new, |lead| {
                    step_name(self.tree.env(), StepName { lead, edit, by: None })
                });
                let told = Text::message("dukui-undo-gone").arg("step", step).arg("reason", reason);
                let words = self.tree.env().text(&told);
                self.tree.say(words, Politeness::Polite);
            }
        }
    }

    /// The names of the window's undo steps, or of its redo steps when
    /// `redo`, the next first, as the Undo and Redo items name them.
    pub(crate) fn undo_names<P: Platform>(&self, app: &Common<P>, redo: bool) -> Vec<String> {
        let env = self.tree.env();
        let id = if redo { "dukui-redo-named" } else { "dukui-undo-named" };
        app.runtime
            .steps(Some(self.root), redo)
            .into_iter()
            .map(|step| env.text(&Text::message(id).arg("step", step_name(env, step))))
            .collect()
    }

    /// Whether Undo can run, or Redo when `redo`: while there is a step.
    pub(crate) fn undo_state<P: Platform>(&self, app: &Common<P>, redo: bool) -> CommandState {
        if app.runtime.steps(Some(self.root), redo).is_empty() {
            CommandState::unavailable(crate::text::nothing_to_undo(redo))
        } else {
            CommandState::available()
        }
    }

    /// What the Undo item reads, or the Redo item when `redo`: the next
    /// step's name, or the command's own label when there is none.
    pub(crate) fn undo_label<P: Platform>(&self, app: &Common<P>, redo: bool) -> String {
        self.undo_names(app, redo).into_iter().next().unwrap_or_else(|| {
            let standard = if redo { Standard::Redo } else { Standard::Undo };
            self.tree.env().label(&standard)
        })
    }

    /// Whether `state` keeps a command from running: the window then says
    /// why, as the control showing it would.
    pub(super) fn refused(&mut self, state: &CommandState) -> bool {
        if state.is_available() {
            return false;
        }
        if let Some(reason) = state.reason() {
            let words = self.tree.env().text(reason);
            self.tree.say(words, Politeness::Polite);
        }
        true
    }

    /// The window's own keys: Tab and Shift+Tab move the focus from stop
    /// to stop, and the arrows within the group around it. What is left of
    /// the keys that scroll does.
    fn window_key<P: Platform>(&mut self, app: &mut Common<P>, key: &PlatformKey) {
        let held = key.modifiers;
        if held.control || held.alt || held.logo {
            return;
        }
        let Some(step) = self.focus_step(key) else {
            if let Key::Named(named @ (Named::Left | Named::Right)) = key.key
                && !held.shift
            {
                self.tree.step_column(named == Named::Right);
            }
            let in_text = self.tree.focused_text_input().is_some();
            if let Some(stride) = Stride::of(&key.key, held.shift, in_text) {
                self.tree.scroll_by(stride, super::surfaces::FIRST);
            }
            return;
        };
        // An arrow that reaches an item of a radio group chooses it, as a
        // press on it would.
        if let Some(moved) = self.tree.move_focus(step)
            && moved.chooses
            && let Some(item) = moved.to
        {
            let chosen = self.tree.deliver(&[item], &Event::Action(Action::Default));
            self.send(app, &chosen.sent);
        }
    }

    /// The move of the focus `key` asks for: Tab's, or an arrow's inside a
    /// group.
    pub(super) fn focus_step(&self, key: &PlatformKey) -> Option<Step> {
        let shift = key.modifiers.shift;
        match &key.key {
            Key::Named(Named::F(6)) if self.tree.focus_keeps_tab() => {
                Some(if shift { Step::Previous } else { Step::Next })
            }
            Key::Named(Named::Tab) => Some(if shift { Step::Previous } else { Step::Next }),
            Key::Named(_) if shift => None,
            Key::Named(Named::Right) => self.tree.arrow_step(true, true),
            Key::Named(Named::Left) => self.tree.arrow_step(false, true),
            Key::Named(Named::Down) => self.tree.arrow_step(true, false),
            Key::Named(Named::Up) => self.tree.arrow_step(false, false),
            _ => None,
        }
    }

    /// Finds the focus again in the view that shows now. Where nothing in
    /// the window is left that takes it, the next that comes does.
    pub(super) fn refocus(&mut self) {
        let Some(moved) = self.tree.refocus() else { return };
        let was_in_window = moved.from.is_some_and(|path| !in_surface(&path));
        self.focus_waits |= was_in_window && moved.to.is_none();
    }

    /// Puts the focus where the window's view now wants it: on the first
    /// stop when the window first shows one, else where it was, followed to
    /// the element that took the place of one that went; then on each
    /// element `cx.focus` named, the last one asked winning.
    pub(super) fn place_focus<P: Platform>(&mut self, app: &mut Common<P>, first: bool) {
        let in_surface = self.tree.focus().is_some_and(in_surface);
        let waited = std::mem::take(&mut self.focus_waits) && self.tree.focus().is_none();
        if first && in_surface {
            // A dialog open as the window first shows took its own initial
            // focus (`focus_dialog`), which the window's first stop must
            // not override.
        } else if first || waited {
            self.tree.focus_first();
            self.focus_waits = self.tree.focus().is_none();
        } else {
            self.refocus();
        }
        let Some(view) = self.view.clone() else { return };
        for (instance, name) in app.runtime.take_focus_asks(self.root) {
            match named_path(&view, self.root, instance, &name, &mut Vec::new()) {
                Some(path) => {
                    if let Some(stop) = self.tree.asked_within(&path)
                        && !self.overlay_restores_focus(&stop)
                    {
                        self.ask_focus(stop);
                    }
                }
                None => crate::log::debug(format_args!("cx.focus({name:?}) names nothing shown")),
            }
        }
    }
}

/// Whether the widget at `path` is in a surface over the window.
fn in_surface(path: &[usize]) -> bool {
    path.first().is_some_and(|layer| *layer >= super::surfaces::FIRST)
}

/// Whether `command` can run now, which a component or a model answers to
/// with no offer, `to`.
fn keyed_state<P: Platform>(
    app: &mut Common<P>,
    to: Address,
    command: &dyn AnyCommand,
) -> CommandState {
    if command.attributes().internal {
        return CommandState::available();
    }
    app.runtime.state_at(to, command).unwrap_or_else(CommandState::available)
}

/// The name of `step` (section 9.10): for a step a text control's
/// internal command began, the kind of its first edit ("Typing"); else
/// its command's `.undo` attribute, or its label. One that a client's call
/// left names the client too ("Delete, by Terminal's client").
pub(super) fn step_name(env: &crate::window_tree::env::Env, step: StepName<'_>) -> String {
    let StepName { lead, edit, by } = step;
    let name = match edit {
        // What an editor of code does to whole lines is a command's, whose
        // name says it.
        Some(EditKind::Format(standard))
            if lead.attributes().internal && names_its_edit(standard) =>
        {
            env.label(&standard)
        }
        Some(kind) if lead.attributes().internal => {
            env.text(&Text::message(format!("dukui-undo-edit-{}", edit_key(kind))))
        }
        _ => env.command_attribute(lead, "undo").unwrap_or_else(|| env.label(lead)),
    };
    match by {
        Some(client) => {
            env.text(&Text::message("dukui-undo-by-client").arg("step", name).arg("client", client))
        }
        None => name,
    }
}

/// Whether the edit `standard` makes is named after it.
fn names_its_edit(standard: Standard) -> bool {
    matches!(
        standard,
        Standard::Duplicate
            | Standard::Indent
            | Standard::Outdent
            | Standard::MoveLineUp
            | Standard::MoveLineDown
            | Standard::DeleteLine
            | Standard::ToggleComment
    )
}

/// The name a step of `kind` has among the `dukui-undo-edit-*` messages:
/// a format command of any kind is "Formatting"; an input method's text,
/// which a dead key and the emoji picker commit too, is "Typing", as the
/// person typed it; and dictation's is "Input".
fn edit_key(kind: EditKind) -> &'static str {
    match kind {
        EditKind::Typing | EditKind::InputMethod => "typing",
        EditKind::Delete => "delete",
        EditKind::Paste => "paste",
        EditKind::Cut => "cut",
        EditKind::Drop => "drop",
        EditKind::Format(_) => "formatting",
        EditKind::Replace => "replace",
        EditKind::Completion => "completion",
        EditKind::Check => "check",
        EditKind::Dictation => "input",
    }
}

/// Whether `key` moves the keyboard's place within a widget: an arrow,
/// Home, End or a page key.
fn moves_the_place(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            Named::Up
                | Named::Down
                | Named::Left
                | Named::Right
                | Named::Home
                | Named::End
                | Named::PageUp
                | Named::PageDown
        )
    )
}

pub(crate) fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            Named::Shift
                | Named::Control
                | Named::Alt
                | Named::AltGraph
                | Named::Super
                | Named::CapsLock
        )
    )
}

/// Whether the person chose the keys of `command`.
fn is_given(keymap: &Keymap, command: &dyn AnyCommand) -> bool {
    keymap.is_given(command.id(), command.attributes().standard)
}

/// The keys that reach `command`, whose own shortcuts are `own`.
pub(super) fn command_keys(
    keymap: &Keymap,
    command: &dyn AnyCommand,
    own: &[&'static str],
) -> Vec<Vec<Shortcut>> {
    keymap.keys(command.id(), command.attributes().standard, own)
}

/// The sequences `keys` are written as; the derive refused any that does
/// not read.
fn written(keys: &[&'static str]) -> Vec<Vec<Shortcut>> {
    keys.iter().filter_map(|written| keymap::written::parse_sequence(written).ok()).collect()
}

/// The commands `node`, at `path`, holds: a control's own, then those it
/// offers.
pub(super) fn held_by(node: &Node, path: &[usize], into: &mut Vec<(Vec<usize>, Act)>) {
    let own = match &node.kind {
        Kind::Widget(kind) => kind.command(),
        Kind::Empty | Kind::Part(_) => None,
    };
    // A button of a standard command is no offer of it, but sends one.
    let own = own.filter(|act| act.route != Route::Standard);
    for act in own.into_iter().chain(&node.offers) {
        into.push((path.to_vec(), act.clone()));
    }
}

/// The components and the models that answer to keys from the elements
/// on the focus path `focus` within the root's child `scope` of `view`.
pub(super) fn answering_within(view: &Node, focus: &[usize], scope: usize) -> Vec<Address> {
    let mut found = Vec::new();
    if focus.first() != Some(&scope) {
        return found;
    }
    let mut node = view;
    for (depth, &index) in focus.iter().enumerate() {
        let Some(child) = node.children.get(index) else { break };
        if depth > 0
            && let Kind::Part(part) = &node.kind
        {
            found.push(Address::Instance(part.id));
        }
        node = child;
        found.extend(node.models.iter().map(|route| Address::Model(route.id)));
    }
    if let Kind::Part(part) = &node.kind {
        found.push(Address::Instance(part.id));
    }
    found
}

/// The commands held in `node`'s subtree, at `path`, that is shown, in
/// view order, but for those of the elements on the focus path `focus`.
fn shown_rest(
    node: &Node,
    tree: &WindowTree,
    focus: &[usize],
    path: &mut Vec<usize>,
    into: &mut Vec<(Vec<usize>, Act)>,
) {
    if !shown(tree, path) {
        return;
    }
    if !focus.starts_with(path) {
        held_by(node, path, into);
    }
    if node.modifiers.still {
        return;
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        shown_rest(child, tree, focus, path, into);
        path.pop();
    }
}

/// Whether the element at `path` shows. One of a window that has not been
/// laid out yet counts, so that a window asked to close before its first
/// frame still runs its Close command.
fn shown(tree: &WindowTree, path: &[usize]) -> bool {
    tree.node(path).is_some_and(|node| node.laid.placed || !tree.is_laid_out())
}

/// The node at `path` under `node`.
pub(super) fn node_at<'a>(node: &'a Node, path: &[usize]) -> Option<&'a Node> {
    path.iter().try_fold(node, |node, &index| node.children.get(index).map(|child| &**child))
}

/// The component whose view holds the element at `path` of `node`, the
/// window's view of `root`.
pub(super) fn owner_at(node: &Node, root: InstanceId, path: &[usize]) -> InstanceId {
    Holders::along(root, node, path).0.component()
}

/// The path, under `node` at `path`, of the element named `name` in the
/// view of the component `instance`, where `owner` viewed `node`.
pub(super) fn named_path(
    node: &Node,
    owner: InstanceId,
    instance: InstanceId,
    name: &ElementKey,
    path: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    if owner == instance && node.name.as_ref() == Some(name) {
        return Some(path.clone());
    }
    let owner = component_in(node, owner);
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        let found = named_path(child, owner, instance, name, path);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}

#[cfg(all(test, feature = "testing"))]
mod mail_tests;
#[cfg(all(test, feature = "testing"))]
mod tests;
#[cfg(all(test, feature = "testing"))]
mod undo_tests;
