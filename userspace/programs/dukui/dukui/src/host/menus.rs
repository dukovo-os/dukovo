// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window knows that menus need (section 20.1 of the design):
//! which standard commands it handles and whether they can run, the
//! standard menus made of them, the menus a component's method builds,
//! and the standard command a menu item chose.
//!
//! A widget that shows a menu says after each layout what it waits for
//! (`AnyWidget::menu_ask`); `answer_menus` settles it from `reachable()`
//! (the same list the shortcuts and the palette read, seen from the focus
//! the window had before the menu took it), and the component the menu
//! belongs to for a method's menu. A standard item that runs does not
//! send a command at once: the host waits until the menu has closed and
//! the focus is back, then reaches the nearest offer from where the focus
//! is, as its key would (`run_chosen_standard`).

use std::rc::Rc;

use dukui_platform::Platform;

use super::keys::{Own, Reachable, Reached, named_path, node_at};
use super::{Common, WindowHost, surfaces};
use crate::command::AnyCommand;
use crate::controls::menu::{Ask, Group, MenuSource, Need, Spec};
use crate::element::{Act, Node};
use crate::inspector::record::Via;
use crate::log;
use crate::standard::Standard;
use crate::widget::{Event, PopupEvent};
use crate::{CommandState, Text, context};

/// What the window says of one standard command.
struct Handled {
    standard: Standard,
    state: CommandState,
    label: Option<String>,
    /// The submenu that stands in its place, if one does.
    menu: Option<Rc<dyn MenuSource>>,
}

impl Handled {
    fn new(standard: Standard, state: CommandState) -> Handled {
        Handled { standard, state, label: None, menu: None }
    }
}

/// The standard commands of the File menu, in order, with a line before
/// each group.
const FILE: [&[Standard]; 5] = [
    &[Standard::New, Standard::Open, Standard::OpenRecent],
    &[
        Standard::Save,
        Standard::SaveAs,
        Standard::Import,
        Standard::Export,
        Standard::MoveTo,
        Standard::Revert,
    ],
    &[Standard::Print, Standard::Share],
    &[Standard::NewWindow, Standard::Close],
    &[Standard::Restart, Standard::Quit],
];

/// The standard commands of the Edit menu, in order, with a line before
/// each group.
const EDIT: [&[Standard]; 4] = [
    &[Standard::Undo, Standard::Redo],
    &[Standard::Cut, Standard::Copy, Standard::Paste, Standard::PasteAsText, Standard::Delete],
    &[Standard::SelectAll, Standard::EmojiAndSymbols],
    &[Standard::Preferences],
];

/// The commands of the Find submenu.
const FIND: [Standard; 4] =
    [Standard::Find, Standard::FindNext, Standard::FindPrevious, Standard::Replace];

/// The View menu's groups.
const VIEW: [&[Standard]; 2] = [
    &[Standard::ZoomIn, Standard::ZoomOut, Standard::ZoomReset],
    &[Standard::Refresh, Standard::FullScreen, Standard::PictureInPicture],
];

impl WindowHost {
    /// Answers the menus that wait for the window. Returns whether any
    /// was answered.
    pub(super) fn answer_menus<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let mut answered = false;
        for _ in 0..4 {
            let asks = self.tree.menu_asks();
            if asks.is_empty() {
                break;
            }
            for (path, ask) in asks {
                self.answer(app, &path, &ask);
                answered = true;
            }
        }
        answered
    }

    fn answer<P: Platform>(&mut self, app: &mut Common<P>, path: &[usize], ask: &Ask) {
        let Some(view) = self.view.clone() else { return };
        let in_view = path.first().is_some_and(|first| *first < surfaces::FIRST);
        if in_view {
            ask.link.set_origin(path);
            if ask.link.owner().is_none() {
                ask.link.set_owner(Some(super::keys::owner_at(&view, self.root, path)));
            }
        }
        let owner = ask.link.owner().unwrap_or(self.root);
        let origin = ask.link.origin();
        let focus = self.menu_focus();
        let specs = match &ask.need {
            Need::Resolve(items) => items.as_ref().clone(),
            Need::Build(source) => {
                let built = app.runtime.with_component(owner, |component| source.build(component));
                match built {
                    Some(Some(built)) => built,
                    Some(None) => {
                        crate::log::bug(format_args!(
                            "a menu of {} is built by a component of another type",
                            source.owner_type()
                        ));
                        Vec::new()
                    }
                    None => {
                        crate::log::debug(format_args!(
                            "a menu of {} has no component to build it: it has ended",
                            source.owner_type()
                        ));
                        Vec::new()
                    }
                }
            }
        };
        let handled = self.handled(app, &view, &focus);
        let resolved = self.resolve(app, &view, &origin, &handled, &specs);
        self.tree.menu_give(path, tidy(resolved));
    }

    /// Where the focus was before the menus took it, in the window or in
    /// the dialog or the popover they opened from: what the standard menus
    /// are made for, and where a chosen item runs. The window itself where
    /// nothing had it.
    fn menu_focus(&self) -> Vec<usize> {
        let Some(focus) = self.tree.focus() else { return Vec::new() };
        match self.surfaces.before_menus(focus) {
            Some(before) => before.and_then(|before| self.tree.find(before)).unwrap_or_default(),
            None => focus.to_vec(),
        }
    }

    /// The standard commands the window handles from `focus`, the
    /// nearest offer of each.
    fn handled<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        focus: &[usize],
    ) -> Vec<Handled> {
        let reachable: Vec<Reachable> = self.reachable_from(app, view, focus);
        let mut found: Vec<Handled> = Vec::new();
        for Reachable { reached, .. } in reachable {
            let entry = match reached {
                Reached::Standard(standard, state) => Handled::new(standard, state),
                Reached::Act(path, act) => {
                    let Some(standard) =
                        act.command.attributes().standard.and_then(Standard::from_id)
                    else {
                        continue;
                    };
                    let state = app.runtime.act_state(self.root, view, &path, &act);
                    Handled::new(standard, state)
                }
                Reached::Keyed(to, command) => {
                    let Some(standard) = command.attributes().standard.and_then(Standard::from_id)
                    else {
                        continue;
                    };
                    let state =
                        app.runtime.state_at(to, &*command).unwrap_or_else(CommandState::available);
                    self.of_document(&*command, Handled::new(standard, state))
                }
                Reached::Own(own) => {
                    let Some(standard) = Standard::from_id(own.id()) else { continue };
                    self.own_entry(app, own, standard)
                }
            };
            let is_first = found.iter().all(|seen| seen.standard != entry.standard);
            if is_first && !entry.state.is_gone() {
                found.push(entry);
            }
        }
        found
    }

    /// `entry` as the File menu of a window with a document shows it: in the
    /// words of `command`, which the window itself runs, with the documents
    /// opened last in place of Open Recent.
    fn of_document(&self, command: &dyn AnyCommand, entry: Handled) -> Handled {
        if !crate::document::is_of_window(command) {
            return entry;
        }
        let menu = context::desk().filter(|_| entry.standard == Standard::OpenRecent);
        let menu = menu.map(|desk| desk.recent_menu());
        Handled { label: Some(self.tree.env().label(command)), menu, ..entry }
    }

    /// Undo and Redo, which the window answers itself: they read the
    /// next step's name and can run while there is one.
    fn own_entry<P: Platform>(&self, app: &Common<P>, own: Own, standard: Standard) -> Handled {
        let redo = standard == Standard::Redo;
        if standard == Standard::Undo || redo {
            let state = self.undo_state(app, redo);
            let label = Some(self.undo_label(app, redo));
            return Handled { label, ..Handled::new(standard, state) };
        }
        Handled::new(standard, self.tabs.state_of(own))
    }

    /// `specs` with the standard commands and menus settled, and each
    /// command item's state asked.
    fn resolve<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        view: &Node,
        origin: &[usize],
        handled: &[Handled],
        specs: &[Spec],
    ) -> Vec<Spec> {
        let mut out = Vec::with_capacity(specs.len());
        for spec in specs {
            match spec {
                Spec::Standard { standard, state: None, .. } => {
                    out.push(standard_item(*standard, handled, true));
                }
                Spec::Details { path: None } => {
                    // The hover card is on the element the menu wraps, or
                    // on the wrapper itself.
                    let inside = [origin, &[0]].concat();
                    let found =
                        [origin.to_vec(), inside].into_iter().find(|at| self.has_details(at));
                    if let Some(path) = found {
                        out.push(Spec::Details { path: Some(path) });
                    }
                }
                Spec::Group { group, extra } => {
                    let standard = group_items(*group, handled);
                    let own = standards_of(&standard);
                    out.extend(standard);
                    // An entry of the app's that is one of the standard
                    // items above is not shown twice.
                    let extra = self.resolve(app, view, origin, handled, extra);
                    out.extend(extra.into_iter().filter(|spec| !repeats(spec, &own)));
                }
                Spec::Submenu { label, mark, items } => {
                    let items = tidy(self.resolve(app, view, origin, handled, items));
                    let (label, items) = (label.clone(), Rc::new(items));
                    out.push(Spec::Submenu { label, mark: mark.clone(), items });
                }
                Spec::Command { act, label, check, beside, own, state: None }
                    if !origin.is_empty() =>
                {
                    let own = tidy(self.resolve(app, view, origin, handled, own));
                    let state = app.runtime.act_state(self.root, view, origin, act);
                    out.push(Spec::Command {
                        act: act.clone(),
                        label: label.clone(),
                        check: check.clone(),
                        state: Some(state),
                        beside: beside.clone(),
                        own: Rc::new(own),
                    });
                }
                other => out.push(other.clone()),
            }
        }
        out
    }

    /// Has `standard` run once the focus is where the app put it, for a
    /// component that asked with `cx.run_standard`.
    pub(super) fn choose_standard(&mut self, standard: Standard) {
        self.surfaces.chosen = Some(standard);
        self.tree.relayout_at(&[]);
    }

    /// Runs the standard command a menu item chose, if the menus have
    /// closed and the focus is back: its nearest offer, as its key would.
    pub(super) fn run_chosen_standard<P: Platform>(&mut self, app: &mut Common<P>) {
        let Some(standard) = self.surfaces.chosen else { return };
        if self.surfaces.grabbing() || self.focus_back.is_some() {
            return;
        }
        self.surfaces.chosen = None;
        let Some(view) = self.view.clone() else { return };
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let reachable = self.reachable_from(app, &view, &focus);
        let found = reachable.into_iter().find(|found| reaches(&found.reached, standard));
        if let Some(found) = found {
            app.runtime.arrives_by(Via::Menu);
            self.reach(app, &view, found.reached);
        }
    }

    /// Runs `standard` where the focus is, as the person's choice of it in a
    /// menu does.
    ///
    /// # Errors
    ///
    /// When nothing there handles it, or it cannot run now: why, in the
    /// window's language.
    #[cfg(feature = "testing")]
    pub(super) fn run_standard<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        standard: Standard,
    ) -> Result<(), String> {
        let view = self.view.clone().ok_or("the window shows nothing yet")?;
        let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
        let handled = self.handled(app, &view, &focus);
        let of_it = |found: &&Handled| found.standard == standard;
        let state = &handled.iter().find(of_it).ok_or("nothing here handles it")?.state;
        if !state.is_available() {
            let reason = state.reason().map(|reason| self.tree.env().text(reason));
            return Err(reason.unwrap_or_else(|| "it gave no reason".to_owned()));
        }
        self.surfaces.chosen = Some(standard);
        self.run_chosen_standard(app);
        Ok(())
    }

    /// Opens the hover card a menu's Show Details item chose, once the
    /// menus have closed and the focus is back, since the card takes the
    /// focus.
    pub(super) fn run_chosen_details<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.details_chosen.is_none() {
            return;
        }
        if self.surfaces.grabbing() || self.focus_back.is_some() {
            return;
        }
        if let Some(path) = self.details_chosen.take() {
            // The word an editor's card is about may still be unasked.
            self.answer_about(app);
            self.show_details(app, &path);
        }
    }

    /// Opens the menus `cx.show_menu` named, as the Menu key would, and
    /// those `cx.show_drop_menu` named where the drop was. Says whether one
    /// was asked for.
    pub(super) fn show_named_menus<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let asks = app.runtime.take_menu_asks(self.root);
        let Some(view) = self.view.clone() else { return false };
        for (instance, name, at) in &asks {
            let Some(path) = named_path(&view, self.root, *instance, name, &mut Vec::new()) else {
                log::debug(format_args!("cx.show_menu({name:?}) names nothing shown"));
                continue;
            };
            let sent = self.tree.show_menu(&path, *at);
            if !sent.handled {
                log::debug(format_args!("cx.show_menu({name:?}) names nothing with a menu"));
            }
            self.send(app, &sent.sent);
        }
        !asks.is_empty()
    }

    /// Opens the menu bar's first menu, as F10 does.
    pub(super) fn open_menu_bar<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let Some(bar) = self.tree.menu_bar_path() else { return false };
        let sent = self.tree.deliver(&[bar], &Event::Popup(PopupEvent::Pick(0)));
        self.send(app, &sent.sent);
        true
    }

    /// Asks the bar the menu `by` places along, for the menu the asker is
    /// in.
    pub(super) fn step_bar<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        asker: &[usize],
        by: isize,
    ) {
        let Some(owner) = self.surfaces.bar_of(asker) else { return };
        let sent = self.tree.deliver(&[owner], &Event::Popup(PopupEvent::Step(by)));
        self.send(app, &sent.sent);
    }
}

/// What the nearest element around the one at `path` of `view` offers for the
/// standard command that `act` is, with where it is.
pub(super) fn offered_around<'v, 'p>(
    view: &'v Node,
    path: &'p [usize],
    act: &Act,
) -> Option<(&'p [usize], &'v Act)> {
    let id = act.command.attributes().standard?;
    (0..=path.len()).rev().find_map(|depth| {
        let around = &path[..depth];
        let mut offers = node_at(view, around)?.offers.iter();
        let offer = offers.find(|offer| offer.command.attributes().standard == Some(id))?;
        Some((around, offer))
    })
}

/// Whether `reached` is the standard command `standard`.
pub(super) fn reaches(reached: &Reached, standard: Standard) -> bool {
    match reached {
        Reached::Standard(found, _) => *found == standard,
        Reached::Act(_, act) => {
            act.command.attributes().standard == Some(crate::Commands::id(&standard))
        }
        Reached::Keyed(_, command) => {
            command.attributes().standard == Some(crate::Commands::id(&standard))
        }
        Reached::Own(own) => own.id() == crate::Commands::id(&standard),
    }
}

/// The item of `standard`: the window's answer for it, or, when nothing
/// handles it and the item was asked for by name, grayed with the reason.
fn standard_item(standard: Standard, handled: &[Handled], asked: bool) -> Spec {
    match handled.iter().find(|found| found.standard == standard) {
        Some(Handled { menu: Some(source), .. }) => {
            let (label, source) = (Text::message("dukui-document-open-recent"), Rc::clone(source));
            Spec::Lazy { label, mark: None, source }
        }
        Some(found) => Spec::Standard {
            standard,
            state: Some(found.state.clone()),
            label: found.label.clone(),
        },
        None => {
            let reason = Text::message("dukui-menu-unhandled");
            let state =
                if asked { CommandState::unavailable(reason) } else { CommandState::available() };
            Spec::Standard { standard, state: Some(state), label: None }
        }
    }
}

/// The items of the standard commands `group` lists that the window
/// handles.
fn handled_of(group: &[Standard], handled: &[Handled]) -> Vec<Spec> {
    group
        .iter()
        .filter(|standard| handled.iter().any(|found| found.standard == **standard))
        .map(|standard| standard_item(*standard, handled, false))
        .collect()
}

/// `groups`, each one's handled items, a line between groups that have
/// any.
fn grouped(groups: &[&[Standard]], handled: &[Handled]) -> Vec<Spec> {
    let mut out = Vec::new();
    for group in groups {
        let items = handled_of(group, handled);
        if !items.is_empty() {
            out.push(Spec::Separator);
            out.extend(items);
        }
    }
    out
}

/// The entries of the standard menu `group`.
fn group_items(group: Group, handled: &[Handled]) -> Vec<Spec> {
    match group {
        Group::File => grouped(&FILE, handled),
        Group::Edit => {
            let mut out = grouped(&EDIT[..3], handled);
            let find = handled_of(&FIND, handled);
            if !find.is_empty() {
                out.push(Spec::Separator);
                out.push(Spec::Submenu {
                    label: Text::message("dukui-menu-find"),
                    mark: None,
                    items: Rc::new(find),
                });
            }
            out.extend(grouped(&EDIT[3..], handled));
            out
        }
        Group::View => grouped(&VIEW, handled),
        Group::Format => {
            let own: Vec<Standard> = Standard::all()
                .iter()
                .copied()
                .filter(|standard| standard.group() == crate::StandardGroup::Format)
                .collect();
            handled_of(&own, handled)
        }
        Group::Window => {
            let own: Vec<Standard> = Standard::all()
                .iter()
                .copied()
                .filter(|standard| standard.group() == crate::StandardGroup::Window)
                .collect();
            handled_of(&own, handled)
        }
        Group::Help => {
            handled_of(&[Standard::ShowShortcuts, Standard::Help, Standard::About], handled)
        }
    }
}

/// The standard commands the items `specs` hold, those in submenus too.
fn standards_of(specs: &[Spec]) -> Vec<Standard> {
    let mut found = Vec::new();
    for spec in specs {
        match spec {
            Spec::Standard { standard, .. } => found.push(*standard),
            Spec::Submenu { items, .. } => found.extend(standards_of(items)),
            _ => {}
        }
    }
    found
}

/// Whether `spec` is an item of one of the standard commands `own`: the
/// standard command itself, or a command of the app's that stands for it.
fn repeats(spec: &Spec, own: &[Standard]) -> bool {
    match spec {
        Spec::Standard { standard, .. } => own.contains(standard),
        Spec::Command { act, .. } => {
            let id = act.command.attributes().standard;
            own.iter().any(|standard| id == Some(crate::Commands::id(standard)))
        }
        _ => false,
    }
}

/// `specs` without a line at either end or two together.
fn tidy(specs: Vec<Spec>) -> Vec<Spec> {
    let mut out: Vec<Spec> = Vec::with_capacity(specs.len());
    for spec in specs {
        let line = matches!(spec, Spec::Separator);
        if line && out.last().is_none_or(|last| matches!(last, Spec::Separator)) {
            continue;
        }
        out.push(spec);
    }
    while matches!(out.last(), Some(Spec::Separator)) {
        out.pop();
    }
    out
}
