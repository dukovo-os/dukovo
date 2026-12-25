// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for the keys and the swipes that drive desktopd's
//! views ([`crate::drives`]).
//!
//! The models there say what is to be done, and this does it: it sends
//! desktopd the keys, has what is typed wait for its panel, and moves the
//! windows with the fingers. What of it needs the time is done as the desktop
//! is stepped ([`Desktop::drives_step`]), which it is as soon as something of
//! it is due.

use dukui_tokens::script::reads_from_the_right;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::desktop::Window;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::SERIAL_COUNTER;
use sysapi::time::monotonic_ns;
use touchpad::{Phase, Toward};
use window_protocols::shell::{Key, Phase as Pressed, SceneKind};

use super::{Desktop, Kept};
use crate::constraints::{Held, Kind};
use crate::drives::HeldBy;
use crate::drives::swiping::{self, Found};
use crate::drives::switching;
use crate::keys::{self, Ask};
use crate::link::Link;
use crate::shell_protocol::HANGS_NS;
use crate::shell_protocol::keys::Own;
use crate::windows::zones::Fills;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Whether the window the person works in fills its screen and has the
    /// pointer to itself, as a game does: no view of the desktop's opens over
    /// it then, neither for a key nor for the fingers.
    pub(super) fn a_window_has_all(&self) -> bool {
        let locked = matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }));
        let fills = |window| self.shell.windows.fills(window) == Fills::Screen;
        locked && self.shell.active().is_some_and(fills)
    }

    /// Whether nobody sees the desktop: nothing opens on it.
    pub(super) fn is_unseen(&self) -> bool {
        self.locked || !self.screens.front()
    }

    /// `key` is pressed at `now_ns` for a switch between the windows, which
    /// `by` holds, `steps` on from the present one.
    fn switch_begins(&mut self, (key, by): (Key, Option<HeldBy>), steps: i32, now_ns: u64) {
        self.finish_switch();
        let listed = self.shell.switched(key == Key::SwitchApp);
        let mirrored = self.languages().first().is_some_and(|first| reads_from_the_right(first));
        self.shell.drives.switch.reads_from_the_right(mirrored);
        self.shell.drives.switch.begin((key, by), listed, steps, now_ns);
    }

    /// How things are for the keys that are desktopd's, if it has any, which
    /// it `does` or, as it hangs, does not.
    pub(super) fn desktop_keys(&self, does: bool) -> Option<DesktopKeys> {
        let has_keys = !self.locked && self.shell.desktopd.has_keys();
        has_keys.then(|| {
            let rests = does && self.shell.active().is_none();
            DesktopKeys { does, rests, has_all: self.a_window_has_all() }
        })
    }

    /// The key `key`, which is desktopd's, is pressed at `now_ns` with the
    /// modifiers `held`, for the screen `output` if desktopd takes keys: a
    /// switch between the windows is held from here, and the others are sent.
    pub(super) fn desktop_key(
        &mut self,
        key: (Key, i32),
        held: &ModifiersState,
        output: Option<ObjectId>,
        now_ns: u64,
    ) {
        match key {
            (key @ (Key::Switch | Key::SwitchApp), steps) => {
                let by = HeldBy::keys(held);
                self.switch_begins((key, by), steps, now_ns);
                if by.is_none() {
                    // Nothing is let go of that would end it. windowd's list
                    // stays until a window is chosen, as desktopd's panel,
                    // which has no key for that, could not.
                    let done = self.shell.drives.switch.list();
                    self.do_switch(done, now_ns);
                }
            }
            // A view would move the windows from under the pointer that has
            // hold of one.
            (key, _) if is_view(key) && self.manager.drags() => {}
            (key, number) => {
                self.shell.drives.swipe.asked_otherwise();
                self.send_key((key, number), own_of(key), output, now_ns);
            }
        }
    }

    /// The key of `code` went down, or up if not `pressed`, at `now_ns`, and
    /// `held` is what is down since: what only lasts while a key is held ends
    /// as that is let go of.
    pub(super) fn end_held(
        &mut self,
        held: ModifiersState,
        (code, pressed): (u16, bool),
        now_ns: u64,
    ) {
        self.manager.keys_let_go(&mut self.shell, &held);
        let by = self.shell.drives.switch.held_by();
        if by.is_some_and(|by| !by.holds(&held)) {
            let done = self.shell.drives.switch.let_go();
            self.do_switch(done, now_ns);
        }
        if !self.shell.drives.look.stays(&held, code, pressed) {
            self.end_look();
        }
    }

    /// Does `what` of a switch at `now_ns`.
    pub(super) fn do_switch(&mut self, what: Vec<switching::Do<Window>>, now_ns: u64) {
        for what in what {
            match what {
                switching::Do::Hold(key, steps) => self.hold_switch(key, steps, now_ns),
                switching::Do::LetGo(key, window) => {
                    let own = Some(Own::Show(window.clone()));
                    if self.send_switch((key, Pressed::LetGo, 0), own, now_ns) {
                        self.shell.hold_keys_for_window(now_ns);
                    } else {
                        self.cancel_switch(key);
                        self.show_chosen(&window);
                    }
                }
                switching::Do::Cancel(key) => self.cancel_switch(key),
                switching::Do::Show(window) => self.show_chosen(&window),
                switching::Do::List(windows, at, by) => {
                    let pointer = self.shell.pointer_at();
                    self.shell.end_popups(None);
                    self.manager.put_away_offer(&mut self.shell);
                    self.manager.list_of(&mut self.shell, pointer, (windows, at), by);
                }
            }
        }
    }

    /// Asks desktopd at `now_ns` for the panel of `key` with the choice
    /// `steps` on, or tells it where the choice is in the one that shows.
    /// What is typed from now on is the panel's.
    fn hold_switch(&mut self, key: Key, steps: i32, now_ns: u64) {
        if !self.shell.switcher_has_keys() {
            // What was held for something else before goes there.
            self.give_held();
            self.shell.end_popups(None);
            self.manager.put_away_offer(&mut self.shell);
            self.shell.hold_keys_for_switch();
        }
        if !self.send_switch((key, Pressed::Held, steps), None, now_ns) {
            let done = self.shell.drives.switch.lost();
            self.do_switch(done, now_ns);
        }
    }

    /// Sends desktopd at `now_ns` the key of a switch, with its number.
    /// `own` is what windowd does if desktopd does not. Returns whether
    /// desktopd takes keys.
    fn send_switch(&mut self, key: (Key, Pressed, i32), own: Option<Own>, now_ns: u64) -> bool {
        let program = self.shell.desktopd.program().cloned();
        let to = self.desktop_takes_keys(now_ns).zip(program);
        let Some((output, program)) = to else { return false };
        let serial = SERIAL_COUNTER.next_serial().into();
        self.shell.clipboard.inputs.sent(&program, serial, true, monotonic_ns());
        self.shell.desktopd.send_key(key, (serial, output), own, now_ns);
        true
    }

    /// Nothing is to come of the switch that desktopd was sent `key` for: its
    /// panel has the keyboard no more, nor gets it if it comes yet.
    fn cancel_switch(&mut self, key: Key) {
        self.shell.spend_switched();
        self.drop_held();
        self.shell.switcher_is_done();
        if let Some(output) = self.key_output() {
            self.shell.desktopd.cancel_key(key, output);
        }
    }

    /// Shows `window`, which a switch chose.
    fn show_chosen(&mut self, window: &Window) {
        self.shell.end_popups(None);
        self.manager.put_away_offer(&mut self.shell);
        self.manager.show(&mut self.shell, window);
    }

    /// The person goes on: the window that desktopd was to show for a switch
    /// of before, and did not yet, shows now, and desktopd shows it no more.
    pub(super) fn finish_switch(&mut self) {
        if let Some(window) = self.shell.desktopd.keys.take_shows() {
            self.show_switched(&window);
        }
    }

    /// Shows `window`, which desktopd was to and may no more.
    pub(super) fn show_switched(&mut self, window: &Window) {
        self.shell.spend_switched();
        self.show_chosen(window);
    }

    /// A button goes down: what the person does with it is not to be undone
    /// by a switch of before, and one whose panel does not show is over.
    pub(super) fn press_ends_switch(&mut self) {
        if self.shell.desktopd.keys.take_shows().is_some() {
            self.shell.spend_switched();
            self.shell.held_keys_go();
        }
        if !self.shell.switcher_has_keys() {
            self.end_switch();
        }
    }

    /// The switch that is held is over, with nothing to come of it.
    fn end_switch(&mut self) {
        if let Some(key) = self.shell.drives.switch.cancel() {
            self.cancel_switch(key);
        }
    }

    /// Nothing that the hands are in the middle of at `now_ns` goes on: the
    /// session is locked, or something else has the machine's screens.
    pub(super) fn end_drives(&mut self, now_ns: u64) {
        self.end_switch();
        if self.shell.desktopd.keys.take_shows().is_some() {
            self.shell.spend_switched();
        }
        let done = self.shell.drives.swipe.stop(now_ns);
        self.do_swipe(done, now_ns);
        self.end_look();
    }

    /// Every key and button but those that went down since counts as let go
    /// at `now_ns`, which leaves the modifiers `held` held, and so do the
    /// fingers.
    pub(super) fn drives_let_go(&mut self, held: &ModifiersState, now_ns: u64) {
        let by = self.shell.drives.switch.held_by();
        if by.is_none_or(|by| by == HeldBy::Fingers || !by.holds(held)) {
            self.end_switch();
        }
        let done = self.shell.drives.swipe.forget(now_ns);
        self.do_swipe(done, now_ns);
        self.end_look();
    }

    /// Keeps the switch to the windows that are there, and ends it once its
    /// panel lost the keyboard: the person closed that, or went elsewhere.
    /// One whose desktopd is gone with the panel goes on in windowd's list,
    /// at [`Desktop::drives_step`].
    pub(super) fn settle_drives(&mut self) {
        let Desktop { shell, .. } = self;
        let windows = &shell.windows;
        let over = shell.drives.switch.keep(|window| windows.framed(window).is_some());
        if let Some(key) = over {
            self.cancel_switch(key);
        }
        let lost_keys = self.shell.switcher_lost_keys() && !self.shell.desktopd.keys.is_gone();
        if self.shell.drives.switch.is_for_panel() && lost_keys {
            self.end_switch();
        }
    }

    /// When something of what the hands drive is due, on the monotonic
    /// clock: at 0 where something came about that it is to go on with.
    pub(super) fn drives_due(&self) -> Option<u64> {
        let (drives, desktopd) = (&self.shell.drives, &self.shell.desktopd);
        let mut due = drives.due();
        let mut at = |when: Option<u64>| due = [due, when].into_iter().flatten().min();
        if self.is_unseen() && drives.goes_on() {
            at(Some(0));
        }
        if drives.switch.is_for_panel() {
            at(desktopd.owes_since().map(|since| since.saturating_add(HANGS_NS)));
            let there = drives.switch.waits_for_panel() && self.shell.switcher_has_keys();
            if there || desktopd.keys.is_gone() {
                at(Some(0));
            }
        }
        due
    }

    /// It is `now_ns`: what the hands drive goes on.
    pub(super) fn drives_step(&mut self, now_ns: u64) {
        let gone = self.shell.desktopd.keys.take_gone();
        if self.is_unseen() && self.shell.drives.goes_on() {
            self.end_drives(now_ns);
            return self.settle();
        }
        let is_for_panel = self.shell.drives.switch.is_for_panel();
        let done = if is_for_panel && (gone || !self.shell.desktopd.takes_keys(now_ns)) {
            self.shell.drives.switch.lost()
        } else if self.shell.drives.switch.waits_for_panel() && self.shell.switcher_has_keys() {
            // The keys that were held for it come before what is told of them.
            self.give_held();
            self.shell.drives.switch.shows()
        } else {
            self.shell.drives.switch.tick(now_ns)
        };
        let goes_on = !done.is_empty();
        self.do_switch(done, now_ns);
        let looks = self.shell.drives.look.begins(now_ns);
        if looks {
            self.look_through(true);
        }
        let viewed = self.views_meet_fingers(now_ns);
        if goes_on || looks || viewed {
            self.manager.hint(&self.shell, now_ns);
            self.settle();
        }
    }

    /// Has every window of every screen show as an outline, or `on` not, as
    /// itself.
    fn look_through(&mut self, on: bool) {
        for screen in self.screens.outputs() {
            self.shell.windows.look_through(&screen.name(), on);
        }
        self.shell.changed.windows = true;
    }

    /// A key that the look through the windows was held by was let go.
    pub(super) fn end_look(&mut self) {
        if self.shell.drives.look.end() {
            self.look_through(false);
        }
    }

    /// desktopd's object of the screen a key is for.
    fn key_output(&self) -> Option<ObjectId> {
        self.shell.desktopd.output_of(self.key_screen()?)
    }
}

/// What fingers that swipe do.
impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// `fingers` fingers have gone `share` of the way that arms a swipe
    /// `toward` a side at `time_ns`.
    pub fn swipe_moved(&mut self, time_ns: u64, fingers: usize, toward: Toward, share: f64) {
        let found = match self.shell.drives.swipe.goes() {
            Some(_) => Found::default(),
            None => self.found(time_ns),
        };
        let done = self.shell.drives.swipe.moved((fingers, toward), share, || found);
        if !done.is_empty() {
            self.do_swipe(done, time_ns);
            self.settle();
        }
    }

    /// The swipe that goes on ended at `time_ns`, `share` of that way along
    /// and at `speed`, or for none without that the fingers lifted.
    pub fn swipe_ended(&mut self, time_ns: u64, share: f64, speed: Option<f64>) {
        let done = self.shell.drives.swipe.ended(share, speed, time_ns);
        if !done.is_empty() {
            self.do_swipe(done, time_ns);
            self.settle();
        }
    }

    /// The desktop as a swipe begins on it at `now_ns`.
    fn found(&self, now_ns: u64) -> Found {
        let (shell, manager) = (&self.shell, &self.manager);
        let screen = shell.windows.screen_name_at(shell.pointer_at()).unwrap_or_default();
        let shows = |window: &Window| shell.windows.showing(window);
        Found {
            takes: self.desktop_takes_keys(now_ns).is_some()
                && (!manager.takes_pointer() || manager.offers()),
            kept: shell.desktopd.has_keys() && self.a_window_has_all(),
            switches: shell.drives.switch.is_held(),
            // Three fingers clear the desk in another way without desktopd.
            cleared: shell.windows.views.cleared.any_off() || !self.to_bring_back().is_empty(),
            view: shell.open_view(),
            still: shell.windows.still,
            windows: shell.windows.listed().iter().any(|framed| shows(&framed.window)),
            viewed: shell.windows.views.scenes.lives(&screen),
            screen,
        }
    }

    /// Does `what` of a swipe at `now_ns`.
    fn do_swipe(&mut self, what: Vec<swiping::Do>, now_ns: u64) {
        use swiping::Do::{Clear, FollowDesks, LetGoOfDesks, Uncover};
        for what in what {
            // What is offered is for the windows as they lie, which these move.
            if matches!(what, Clear | Uncover | FollowDesks(..) | LetGoOfDesks(..)) {
                self.manager.put_away_offer(&mut self.shell);
            }
            match what {
                swiping::Do::Send { key, answered } => {
                    let own = own_of(key).filter(|_| answered);
                    let output = self.desktop_takes_keys(now_ns);
                    self.send_key((key, 0), own, output, now_ns);
                }
                swiping::Do::Await(key) => {
                    if let Some(own) = own_of(key) {
                        self.shell.desktopd.wait_for(own, now_ns);
                    }
                }
                swiping::Do::Follow(kind, comes, at) => self.follow_views((kind, comes, at)),
                swiping::Do::LetGo(kind, on) => {
                    let ways =
                        [true, false].map(|comes| self.shell.views_on_their_way(kind, comes));
                    for screen in ways.iter().flatten() {
                        self.shell.let_go_of_scene(screen, on);
                    }
                }
                swiping::Do::Clear => {
                    self.shell.clear_windows();
                }
                swiping::Do::Uncover => {
                    self.bring_back();
                    self.shell.uncover_desk();
                }
                swiping::Do::FollowDesks(screen, share) => self.shell.follow_desks(&screen, share),
                swiping::Do::LetGoOfDesks(screen, on) => self.shell.let_go_of_desks(&screen, on),
                swiping::Do::StepDesk { back } => {
                    let at = self.shell.pointer_at();
                    self.ask(Ask::DeskStep { back, along: false }, at, None);
                }
            }
        }
    }

    /// Has the windows of the view of `kind` that the fingers drive, which
    /// `comes` or goes, be as far as they are, on each screen where they are
    /// on their way.
    fn follow_views(&mut self, (kind, comes, at): (SceneKind, bool, f64)) {
        for screen in self.shell.views_on_their_way(kind, comes) {
            self.shell.follow_scene(&screen, at);
            self.shell.drives.swipe.meets();
        }
    }

    /// The windows of a view that set off by themselves follow the fingers
    /// that drive it, and those of one that the fingers took back before go
    /// back. Returns whether any did.
    fn views_meet_fingers(&mut self, now_ns: u64) -> bool {
        let shell = &self.shell;
        let runs = |kind, comes| {
            let screens = shell.views_on_their_way(kind, comes);
            screens.iter().any(|screen| shell.windows.views.runs_on(screen))
        };
        let follows = shell.drives.swipe.follows().filter(|(kind, comes, _)| runs(*kind, *comes));
        let late = shell.drives.swipe.late(now_ns).filter(|(kind, comes)| runs(*kind, *comes));
        if let Some(follows) = follows {
            self.follow_views(follows);
        } else if let Some((kind, comes)) = late {
            // Fingers have hold of it where it sets off, and let go there.
            for screen in self.shell.views_on_their_way(kind, comes) {
                self.shell.follow_scene(&screen, 0.0);
            }
            let done = self.shell.drives.swipe.takes_back();
            self.do_swipe(done, now_ns);
        }
        follows.is_some() || late.is_some()
    }

    /// The step `phase` of a swipe `toward` a side that goes through the
    /// windows, at `now_ns`: resting holds the choice, lifting takes it, and
    /// coming back changes nothing. It chose one already if it `began`.
    pub(super) fn swipe_switches(
        &mut self,
        (toward, phase): (Toward, Phase),
        began: bool,
        now_ns: u64,
    ) {
        let on = if toward == Toward::Right { 1 } else { -1 };
        let begin = |desktop: &mut Desktop<L>| {
            desktop.switch_begins((Key::Switch, Some(HeldBy::Fingers)), on, now_ns);
            desktop.shell.drives.swipe.chose();
        };
        let held =
            |desktop: &Desktop<L>| desktop.shell.drives.switch.held_by() == Some(HeldBy::Fingers);
        let done = match phase {
            Phase::Armed => {
                begin(self);
                self.shell.drives.switch.ask(now_ns)
            }
            Phase::Step { back } if held(self) => {
                self.shell.drives.switch.step(if back { -on } else { on }, now_ns)
            }
            Phase::Step { .. } => Vec::new(),
            Phase::Done => {
                // A swipe fast enough acts without having held anything.
                if !began {
                    begin(self);
                }
                if held(self) { self.shell.drives.switch.let_go() } else { Vec::new() }
            }
            Phase::Canceled => {
                if held(self) {
                    self.end_switch();
                }
                Vec::new()
            }
        };
        self.do_switch(done, now_ns);
    }
}

/// What windowd does itself for a key that opens a view, if desktopd does
/// not.
pub(super) fn own_of(key: Key) -> Option<Own> {
    matches!(key, Key::Menu | Key::Spread).then_some(Own::Ask(Ask::List))
}

/// Whether `key` opens or closes a view that moves the windows.
pub(super) fn is_view(key: Key) -> bool {
    matches!(key, Key::Spread | Key::SpreadApp | Key::Overview)
}

/// How things are for the keys that are desktopd's, as one is pressed.
#[derive(Clone, Copy, Debug)]
pub(super) struct DesktopKeys {
    /// Whether desktopd is asked for what they do. It has them if it hangs
    /// too: they are nobody's then, but for the list.
    does: bool,
    /// Whether no window has the keyboard: more keys are its then.
    rests: bool,
    /// Whether the window the person works in has all to itself.
    has_all: bool,
}

impl DesktopKeys {
    /// What becomes of the key of `code`, pressed with `held` down, if it is
    /// one of them in `table`.
    pub(super) fn kept(
        self,
        table: &keys::Table,
        held: &ModifiersState,
        code: u16,
    ) -> Option<Kept> {
        match table.desktop(held, code, self.rests) {
            Some(key) => self.becomes(key),
            None if table.looks(held, code) && (self.has_all || !self.does) => Some(Kept::Nobody),
            None if table.looks(held, code) => Some(Kept::Look),
            None => None,
        }
    }

    /// What becomes of `key`, which is one of them, with its number.
    pub(super) fn becomes(self, (key, number): (Key, i32)) -> Option<Kept> {
        match key {
            key if self.has_all && is_view(key) => Some(Kept::Nobody),
            key if self.does => Some(Kept::Desktop(key, number)),
            Key::Spread => Some(Kept::Ask(Ask::List)),
            key if is_view(key) => Some(Kept::Nobody),
            _ => None,
        }
    }
}
