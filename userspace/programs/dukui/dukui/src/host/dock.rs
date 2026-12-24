// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window shows at its foot and in a dialog of its own that its
//! widgets did not ask for: the bar `cx.offer_undo` and `cx.show_note`
//! show (`bar.rs`), and the question DukUI asks before a command marked
//! `confirm` runs (section 20.3 of the design).
//!
//! Both live in one element, the dock, in the root stack's place for an
//! overlay (`palette/layer.rs`), so neither moves a widget of the app's.
//!
//! The bar goes when its time ends (`system::accessibility().timeout(..)`
//! of the bar's own; it starts again while the pointer or the focus is in
//! the bar), when another is shown, when the person closes it, and when
//! they do something that records or undoes a step. The bar is a region, one stop of F6's round (`region_f6`). A command that
//! is `confirm` is held when a control sends it; yes sends it again as it
//! was, no drops it. A drop's command held so tells the drag's source
//! and the reader how the drag ended only once the person answers
//! (`host/drag.rs`). When a bar or a question looks wrong, compare
//! `Dock` with what `WindowHost::stacked` puts in the root stack.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::Platform;

use super::drag::HeldDrop;
use super::guard;
use super::notices::Told;
use super::{Common, WindowHost};
use crate::Origin;
use crate::access::Politeness;
use crate::bar::{self, BarAsk, Stands};
use crate::command::{AnyCommand, label_message};
use crate::dialog::{self, Open, Press};
use crate::element::{Element, Node};
use crate::ids::{Address, StepId};
use crate::text::Text;
use crate::window_tree::NodeRef;

/// The root stack's child the dock fills.
pub(super) const SLOT: usize = 1;

/// What the dock holds.
#[derive(Default)]
pub(super) struct Dock {
    bar: Option<Shown>,
    /// The dialog of the chooser open over the window (`runtime/chooser.rs`).
    chooser: Option<Rc<Node>>,
    /// The questions asked, the first showing; a command held while one
    /// is open waits its turn.
    confirm: VecDeque<Asked>,
    /// What DukUI tells the person of the app, in a bar of its own under
    /// the dock (`host/notices.rs`).
    pub(super) notice: Option<Told>,
    /// The app's name, while the window shows that it was updated.
    pub(super) updated: Option<String>,
    /// Where the focus was when F6 moved it into the bar.
    back: Option<Option<NodeRef>>,
}

/// The bar that shows.
struct Shown {
    text: Text,
    undo: bool,
    /// The step its Undo undoes.
    step: Option<StepId>,
    command: Option<(Address, Box<dyn AnyCommand>)>,
    /// When it goes, on the app's clock, from when the window opened.
    expires: Duration,
}

/// A command waiting for the person's answer.
struct Asked {
    open: Open,
    held: Held,
}

/// What was sent, to send again on yes: the command and where it goes,
/// settled when it was asked, since the element that sent it, a menu's
/// item as often as not, may be gone by the answer.
pub(super) struct Held {
    pub(super) to: Address,
    pub(super) command: Box<dyn AnyCommand>,
    /// The drop that sent it, whose source is told how its drag ended
    /// once the person answers.
    pub(super) drop: Option<HeldDrop>,
}

impl WindowHost {
    /// How a bar stands over `view`, what the app shows.
    fn stands(view: &Node) -> Stands {
        if bar::holds_notes(view) { Stands::InBox } else { Stands::AtFoot }
    }

    /// The time from now that the bar stays.
    fn bar_time(&self) -> Duration {
        let stands = self.view.as_deref().map_or(Stands::AtFoot, Self::stands);
        crate::system::accessibility().timeout(stands.time())
    }

    /// The dock for the root stack over `view`, when there is a bar or a
    /// question.
    pub(super) fn dock_node(&self, view: &Node) -> Option<Rc<Node>> {
        let chooser = self.dock.chooser.clone();
        if self.dock.bar.is_none() && self.dock.confirm.is_empty() && chooser.is_none() {
            return None;
        }
        let bar: Element<()> = match &self.dock.bar {
            Some(shown) => {
                let label = if shown.undo {
                    Some(Text::message("dukui-bar-undo"))
                } else {
                    shown.command.as_ref().map(|(_, command)| label_message(&**command))
                };
                let button = label.map(|label| (label, Press::Bar));
                bar::bar(shown.text.clone(), button, Self::stands(view))
            }
            None => Element::empty(),
        };
        let question =
            dialog::hosting::<()>(None, self.dock.confirm.front().map(|asked| asked.open.clone()));
        let chooser = chooser.map_or_else(Element::empty, Element::from_rc);
        Some(bar::dock(bar, question, chooser).node)
    }

    /// Takes the chooser's dialog as the runtime has it. Returns whether
    /// it changed, which the view must show.
    pub(super) fn take_chooser<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let node = app.runtime.chooser_node(self.root);
        let same = match (&self.dock.chooser, &node) {
            (Some(was), Some(now)) => Rc::ptr_eq(was, now),
            (None, None) => true,
            _ => false,
        };
        self.dock.chooser = node;
        !same
    }

    /// Shows the bar the batch asked for, and takes the bar down when the
    /// person's command recorded a step of its own. Returns whether the
    /// dock changed, which the view must show.
    pub(super) fn take_bar<P: Platform>(&mut self, app: &mut Common<P>) -> bool {
        let recorded = app.runtime.recorded_step(self.root);
        let ask = app.runtime.take_bar(self.root);
        match ask {
            Some(ask) => {
                self.show_bar(app, ask);
                true
            }
            None if recorded && self.dock.bar.is_some() => {
                self.dock.bar = None;
                true
            }
            None => false,
        }
    }

    fn show_bar<P: Platform>(&mut self, app: &mut Common<P>, ask: BarAsk) {
        let BarAsk { text, undo, step, command } = ask;
        let now = self.app_now(app);
        let words = self.tree.env().text(&text);
        self.tree.say(words, Politeness::Polite);
        let expires = now + self.bar_time();
        self.dock.bar = Some(Shown { text, undo, step, command, expires });
        self.dock.back = None;
    }

    /// What the bar shows, as a test reads it: the message, whether it
    /// offers Undo, and its button's label.
    #[cfg(feature = "testing")]
    pub(crate) fn shown_bar(&self) -> Option<(String, bool, Option<String>)> {
        let shown = self.dock.bar.as_ref()?;
        let env = self.tree.env();
        let button = if shown.undo {
            Some(env.text(&Text::message("dukui-bar-undo")))
        } else {
            shown.command.as_ref().map(|(_, command)| env.label(&**command))
        };
        Some((env.text(&shown.text), shown.undo, button))
    }

    /// Whether the pointer or the focus is in the bar.
    fn bar_held(&self) -> bool {
        let bar = [SLOT, 0];
        self.hovered().iter().any(|path| path.starts_with(&bar))
            || self.tree.focus().is_some_and(|path| path.starts_with(&bar))
    }

    /// The app's clock, from when the window opened.
    fn app_now<P: Platform>(&mut self, app: &mut Common<P>) -> Duration {
        app.runtime.time().since(self.started)
    }

    /// How long until the bar goes, unless it is held.
    pub(super) fn bar_left<P: Platform>(&mut self, app: &mut Common<P>) -> Option<Duration> {
        let expires = self.dock.bar.as_ref()?.expires;
        Some(expires.saturating_sub(self.app_now(app)))
    }

    /// Takes the bar down once its time is over; while the pointer or the
    /// focus is in it, its time starts again.
    pub(super) fn retire_bar<P: Platform>(&mut self, app: &mut Common<P>) {
        let held = self.bar_held();
        let again = self.app_now(app) + self.bar_time();
        let now = self.app_now(app);
        let Some(shown) = &mut self.dock.bar else { return };
        if held {
            shown.expires = again;
            return;
        }
        if shown.expires > now {
            return;
        }
        self.dock.bar = None;
        self.show_dock(app);
    }

    /// The person closed the bar.
    pub(super) fn close_bar<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.dock.bar.take().is_some() {
            self.show_dock(app);
        }
    }

    /// The person pressed the bar's button: Undo runs the step Ctrl+Z
    /// would, and a note's button sends its command.
    pub(super) fn press_bar<P: Platform>(&mut self, app: &mut Common<P>) {
        if self.guard.holds_back_bar((app.clock)()) {
            return guard::say_press_held_back("the bar");
        }
        let Some(shown) = self.dock.bar.take() else { return };
        self.show_dock(app);
        if shown.undo {
            // Another step may have come since, which the bar did not offer.
            if shown.step.is_some() && shown.step == app.runtime.next_undo(self.root) {
                self.replay(app, false);
            }
        } else if let Some((to, command)) = shown.command {
            self.send_to(app, to, command);
        }
    }

    /// F6: the focus goes round the window's regions (`AnyWidget::region`:
    /// the bar at the foot, later a split's panes) and the app's own place between
    /// them, which it goes back to where it was; Shift+F6 goes the other
    /// way. Returns whether the window has a region to go to.
    pub(super) fn region_f6(&mut self, back: bool) -> bool {
        let regions = self.tree.regions();
        if regions.is_empty() {
            return false;
        }
        // The app's own place is the first stop of the round.
        let held = self.tree.focus().map(<[usize]>::to_vec);
        let at = held.as_deref().and_then(|focus| {
            regions.iter().rposition(|(whole, _)| focus.starts_with(whole)).map(|at| at + 1)
        });
        let count = regions.len() + 1;
        let here = at.unwrap_or(0);
        let next = if back { (here + count - 1) % count } else { (here + 1) % count };
        if here == 0 {
            self.dock.back = Some(self.tree.focused_ref());
        }
        if next == 0 {
            match self.dock.back.take() {
                Some(Some(before)) => self.tree.return_focus(&before),
                _ => self.tree.focus_first(),
            };
        } else {
            self.tree.set_focus(Some(regions[next - 1].1.clone()));
        }
        self.tree.show_ring(true);
        true
    }

    /// Sends `command` to `to` as the person's own, a command marked
    /// `confirm` after the person says yes: the one place a command that
    /// has no control sends from, so none is run unasked.
    pub(super) fn send_to<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        to: Address,
        command: Box<dyn AnyCommand>,
    ) {
        if self.guard.holds_back_command(&*command, (app.clock)()) {
            return guard::say_held_back(&*command);
        }
        if command.attributes().confirm {
            let held = Held { to, command: command.clone_command(), drop: None };
            self.ask_confirm(app, held, &*command);
            return;
        }
        self.send_to_confirmed(app, to, command);
    }

    /// Sends `command` to `to` as the person's own and runs the batch.
    pub(super) fn send_to_confirmed<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        to: Address,
        command: Box<dyn AnyCommand>,
    ) {
        app.runtime.send(to, command, Origin::Person);
        self.run_batch(app);
    }

    /// Holds `held`, a command marked `confirm`, and asks the person
    /// about it with its message's `.confirm` attribute. One question
    /// shows at a time: one asked while another is open waits for the
    /// answer to that.
    pub(super) fn ask_confirm<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        held: Held,
        command: &dyn AnyCommand,
    ) {
        let env = self.tree.env();
        let question = match env.command_attribute(command, "confirm") {
            Some(words) => Text::data(&words),
            None => label_message(command),
        };
        let asked = Asked { open: dialog::confirm_open(question, command), held };
        self.dock.confirm.push_back(asked);
        if self.dock.confirm.len() > 1 {
            crate::log::debug(format_args!(
                "{} asks for a confirmation while another question is open; it waits",
                command.id()
            ));
            return;
        }
        self.show_dock(app);
    }

    /// The person answered the question: yes sends the held command as it
    /// was, no drops it. The next question waiting shows after.
    pub(super) fn answer_confirm<P: Platform>(&mut self, app: &mut Common<P>, yes: bool) {
        // The question goes on, for the person to answer when they have
        // seen what it is about.
        if yes
            && let Some(asked) = self.dock.confirm.front()
            && self.guard.holds_back_command(&*asked.held.command, (app.clock)())
        {
            return guard::say_held_back(&*asked.held.command);
        }
        let Some(asked) = self.dock.confirm.pop_front() else { return };
        self.show_dock(app);
        let Held { to, command, drop } = asked.held;
        match drop {
            Some(drop) => self.answer_drop(app, drop, yes, (to, command)),
            None if yes => self.send_to_confirmed(app, to, command),
            None => {}
        }
    }

    /// Shows the stack again with the dock as it is, and lays it out.
    pub(super) fn show_dock<P: Platform>(&mut self, app: &mut Common<P>) {
        self.reshow(app);
        self.lay_out(app);
    }
}
