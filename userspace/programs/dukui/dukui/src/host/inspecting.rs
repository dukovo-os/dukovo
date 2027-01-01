// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The host's side of the inspector (`inspector.rs`, section 24.1 of the
//! design): it opens the inspector's window, carries out what its controls
//! ask, looks at the app for the panel that shows, and marks the app's
//! window.
//!
//! The host looks at the end of a turn, once every window is laid out, and
//! only when there is something new to see: the runtime recorded something,
//! the person chose something, or for a panel of what changes by itself,
//! half a second went by. It sends the inspector's component what it saw,
//! as a command, only where that differs from what it saw before, so an
//! app at rest rests with its inspector open.
//!
//! An inspector that shows nothing: look here at [`AppHost::look`]. One
//! that never rests: something the look itself does is recorded, or changes
//! what it sees.

use std::collections::VecDeque;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;

use accesskit::NodeId;
use dukui_platform::{Claim, Platform, PointerEvent, PointerKind};
use dukui_render::damage::Damage;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::tiles::PixelRect;
use reading::tree::Tree;

use super::opening::MadeWindow;
use super::surfaces::FIRST;
use super::windows::{Opening, or_logged};
use super::{AppHost, Beside, Common, News, WindowHost, look};
use crate::controls::look::same_act;
use crate::element::Act;
use crate::file::within::write_for_developer;
use crate::ids::{Address, InstanceId};
use crate::inspector::check::Window as Checked;
use crate::inspector::record::{Recorder, SystemValue};
use crate::inspector::seen::{Ask, Asks, Can, Key, Look, Panel, Seen, message};
use crate::inspector::steps::key_of;
use crate::inspector::{self, Around, Cache, Cmd, Inspector, LEVELS, Weight, Weights};
use crate::network::Network;
use crate::power::Power;
use crate::render::Note;
use crate::window::WindowId as PublicId;
use crate::window_tree::inspected::Marks;
use crate::{FileRef, Origin, Text, gates, system};

/// How long the host waits between two looks at an app that keeps doing
/// something, and between two looks at what changes by itself, in
/// nanoseconds.
const AFTER_NEWS: u64 = 100_000_000;
const BY_ITSELF: u64 = 500_000_000;

/// A second, in nanoseconds.
const SECOND: u64 = 1_000_000_000;

/// How long the pixels a frame drew flash, in nanoseconds.
const FLASH: u64 = 120_000_000;

/// The machine's power and network as they are, under what the inspector's
/// switches make of them.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Machine {
    pub(super) power: Power,
    pub(super) network: Network,
}

/// The inspector that is open.
pub(super) struct Inspecting {
    /// What its window asks.
    asks: Rc<Asks>,
    /// Its window, and that window's root.
    public: PublicId,
    root: InstanceId,
    /// The window it shows.
    of: PublicId,
    panel: Panel,
    chosen: Option<Key>,
    /// A line to bring into view, which the person picked in the window.
    reveal: Option<Key>,
    picking: bool,
    flashing: bool,
    /// What it was last sent.
    seen: Arc<Seen>,
    /// When the host last looked, and how many things were recorded then.
    looked: u64,
    news: u64,
    /// The person asked for something since.
    asked: bool,
    /// What the render thread holds, and whether that is new since.
    weights: Weights,
    weighed: bool,
    announced: Announced,
    /// The step whose app the second window shows, or is about to.
    beside: Option<usize>,
    /// What went wrong with it, or as a recording was saved.
    trouble: Option<Text>,
}

/// What the app's windows had the screen reader say while the inspector
/// was open.
#[derive(Debug, Default)]
struct Announced {
    /// How many announcements the windows had made when last counted.
    before: u64,
    count: u64,
    /// When the last second's came, on the frames' clock.
    lately: VecDeque<u64>,
    /// The most that came within a second.
    most: usize,
}

impl Announced {
    /// The windows have made `now` announcements in all, at `at`. Returns
    /// whether some are new.
    fn count(&mut self, now: u64, at: u64) -> bool {
        // A window that closed took its own with it.
        let new = now.saturating_sub(mem::replace(&mut self.before, now));
        self.count += new;
        self.lately.retain(|came| at.saturating_sub(*came) < SECOND);
        self.lately.extend((0..new).map(|_| at));
        self.most = self.most.max(self.lately.len());
        new > 0
    }

    /// What the Accessibility panel says of them, with a warning where
    /// they came faster than a reader reads them.
    fn says(&self) -> impl Iterator<Item = Text> {
        let often = (self.most > 1).then(|| message("announced-often").arg("most", self.most));
        std::iter::once(message("announced").arg("count", self.count)).chain(often)
    }
}

impl Inspecting {
    /// When the host is to look again, if `news` things were recorded by
    /// now.
    fn due(&self, news: u64) -> Option<u64> {
        if self.asked || self.weighed {
            return Some(0);
        }
        let by_itself = self.panel.runs_by_itself().then_some(BY_ITSELF);
        let after = if news == self.news { by_itself } else { Some(AFTER_NEWS) };
        after.map(|after| self.looked.saturating_add(after))
    }
}

/// What the inspector has one of the app's windows do.
#[derive(Debug, Default)]
pub(super) struct Inspected {
    /// The next press picks the element under the pointer.
    picking: bool,
    /// The button that picked is still down, and its release is not the
    /// app's either.
    releasing: bool,
    /// How the pick ended, until the host takes it.
    picked: Option<Picked>,
    /// Each frame flashes the pixels it drew.
    flashing: bool,
    /// When the flash that shows ends, on the frames' clock.
    flash_ends: Option<u64>,
}

/// How a pick ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picked {
    /// With the element of this serial.
    Element(u64),
    /// With none: the person thought better of it, or pressed where there
    /// is none.
    Nothing,
}

impl Inspected {
    /// Whether a press in the window is the inspector's.
    pub(super) fn takes_press(&self) -> bool {
        self.picking || self.releasing
    }
}

impl<P: Platform> Common<P> {
    /// Whether the window whose root is `root` is the inspector's own,
    /// which shows the system as it is.
    fn is_inspectors(&self, root: InstanceId) -> bool {
        self.inspector == Some(root)
    }
}

impl<P: Platform> AppHost<P> {
    /// `beside` shows the app as it was, for the inspector's line of time.
    pub(crate) fn shows_beside(&mut self, beside: impl Beside + 'static) {
        self.beside = Some(Box::new(beside));
    }

    /// Opens the inspector on the window `from`, or for one that is open
    /// has it show that window, and picks an element there when `pick`.
    /// Asked for in the inspector's own window, it closes instead.
    pub(super) fn inspect(&mut self, from: PublicId, pick: bool) {
        if self.inspecting.is_none() && !self.open_inspector(from) {
            return;
        }
        let Some(inspecting) = &mut self.inspecting else { return };
        let (own, mine) = (inspecting.public, inspecting.public == from);
        inspecting.asked = true;
        if !mine && inspecting.of != from {
            inspecting.show(from);
        }
        if pick {
            inspecting.panel = Panel::Elements;
            inspecting.picking = true;
            let of = inspecting.of;
            if mine {
                self.bring_forward(of, Claim::Person);
            }
        } else if mine {
            if let Some(window) = self.windows.iter_mut().find(|window| window.public == own) {
                window.enter();
                window.close(&mut self.app);
            }
        } else {
            self.bring_forward(own, Claim::Person);
        }
    }

    /// Has the inspector show the element `serial` of the window `of`: the
    /// one that is open, or else a new one.
    pub(super) fn inspect_element(&mut self, of: PublicId, serial: u64) {
        if self.inspecting.is_none() && !self.open_inspector(of) {
            return;
        }
        let Some(inspecting) = &mut self.inspecting else { return };
        inspecting.show_element(of, serial);
        inspecting.asked = true;
        let own = inspecting.public;
        self.bring_forward(own, Claim::Person);
    }

    /// Opens the inspector's window. Returns whether it could.
    fn open_inspector(&mut self, of: PublicId) -> bool {
        let asks = Rc::new(Asks::default());
        let made = MadeWindow::of(Inspector::window(Rc::clone(&asks)));
        let before = self.windows.len();
        or_logged(self.open_made(made, Opening::by(Some(Claim::Person)), None).map(drop));
        let Some(window) = self.windows.get(before) else { return false };
        let root = window.root;
        let public = window.public;
        or_logged(self.app.platform.set_icon(window.id, "edit-find"));
        let announced = self.announced(root);
        self.inspecting = Some(Inspecting {
            asks,
            public,
            root,
            of,
            panel: Panel::default(),
            chosen: None,
            reveal: None,
            picking: false,
            flashing: false,
            seen: Arc::default(),
            looked: 0,
            news: 0,
            asked: true,
            weights: Weights::default(),
            weighed: false,
            announced: Announced { before: announced, ..Announced::default() },
            beside: None,
            trouble: None,
        });
        self.app.inspector = Some(root);
        self.app.runtime.start_recording(root);
        self.app.runtime.sends().listen(true);
        true
    }

    /// When the inspector is to look at the app again, on the frames'
    /// clock. One that nobody sees looks at nothing.
    pub(super) fn inspector_due(&self) -> Option<u64> {
        let inspecting = self.inspecting.as_ref()?;
        let news = self.app.runtime.recorder().map_or(0, Recorder::news);
        let own = self.windows.iter().find(|window| window.root == inspecting.root)?;
        inspecting.due(news).filter(|_| !own.state.suspended)
    }

    /// Carries out what the inspector's window asked, and sends it what the
    /// app is now, if it is time to look, at `now`. The inspector closes
    /// with the last of the app's other windows.
    pub(super) fn turn_inspector(&mut self, now: u64) {
        let Some(mut inspecting) = self.inspecting.take() else { return };
        let own = |window: &&mut WindowHost| window.root == inspecting.root;
        if !self.windows.iter().any(|w| w.open && w.root != inspecting.root) {
            if let Some(window) = self.windows.iter_mut().find(own) {
                window.enter();
                window.close(&mut self.app);
            }
            return self.stop_inspecting();
        }
        if !self.windows.iter().any(|w| w.open && w.root == inspecting.root) {
            return self.stop_inspecting();
        }
        if !self.windows.iter().any(|w| w.open && w.public == inspecting.of)
            && let Some(other) = self.used_last()
        {
            inspecting.show(self.windows[other].public);
            inspecting.asked = true;
        }
        for ask in inspecting.asks.take() {
            inspecting.asked = true;
            self.carry_out_ask(ask, &mut inspecting);
        }
        self.hear_of_past(&mut inspecting);
        for window in &mut self.windows {
            let Some(picked) = window.inspected.picked.take() else { continue };
            (inspecting.picking, inspecting.asked) = (false, true);
            if let Picked::Element(serial) = picked {
                inspecting.show_element(window.public, serial);
            }
        }
        let announced = self.announced(inspecting.root);
        inspecting.asked |=
            inspecting.announced.count(announced, now) && inspecting.panel == Panel::Accessibility;
        self.inspecting = Some(inspecting);
        if self.inspector_due().is_some_and(|due| due <= now)
            && let Some(mut inspecting) = self.inspecting.take()
        {
            self.look(&mut inspecting, now);
            self.inspecting = Some(inspecting);
        }
    }

    fn carry_out_ask(&mut self, ask: Ask, inspecting: &mut Inspecting) {
        match ask {
            Ask::Show(panel) => (inspecting.panel, inspecting.chosen) = (panel, None),
            Ask::Inspect(place) => {
                if let Some(window) = self.inspectable(inspecting.root).nth(place as usize) {
                    inspecting.show(window.public);
                }
            }
            Ask::Choose(chosen) => inspecting.chosen = chosen,
            Ask::Pick(picking) => {
                inspecting.picking = picking;
                if picking {
                    self.bring_forward(inspecting.of, Claim::Person);
                }
            }
            Ask::Flash(flashing) => inspecting.flashing = flashing,
            Ask::Clear => {
                if let Some(record) = self.app.runtime.recorder_mut() {
                    record.clear();
                }
            }
            Ask::Trim(level) => {
                if let Some((_, level)) = LEVELS.get(level as usize) {
                    self.trim(*level);
                }
            }
            Ask::Switch(switch, option) => {
                self.app.switches.turn(switch, option);
                self.switches_turned();
            }
            Ask::Go(step) => {
                (inspecting.beside, inspecting.trouble) = (step, None);
                // The inspector's window chooses the step's row as well.
                inspecting.chosen = step.map(key_of);
                self.show_beside(step);
            }
            Ask::MakeTest(step) => {
                if let Some(recording) = self.recording()
                    && let Some(beside) = &mut self.beside
                {
                    inspecting.trouble = beside.make_test(&recording.up_to(step), step).err();
                }
            }
            Ask::Save(file, step) => inspecting.trouble = self.save_recording(&file, step).err(),
        }
    }

    /// Shows the app as it was after the step `step` in the second window,
    /// or closes that.
    fn show_beside(&mut self, step: Option<usize>) {
        let recording = step.and_then(|_| self.recording());
        let Some(beside) = &mut self.beside else { return };
        match (step, recording) {
            (Some(step), Some(recording)) => beside.go(&recording, step),
            _ => beside.end(),
        }
    }

    /// Takes in what came of the second window.
    fn hear_of_past(&mut self, inspecting: &mut Inspecting) {
        let Some(beside) = &mut self.beside else { return };
        for news in beside.news() {
            inspecting.asked = true;
            match news {
                News::Shown { trouble } => inspecting.trouble = trouble,
                News::Closed => inspecting.back_to_now(),
                News::Failed(why) => {
                    inspecting.back_to_now();
                    inspecting.trouble = Some(why);
                }
            }
        }
    }

    /// Writes the app's recording into `file`, up to the step `step` or all
    /// of it.
    ///
    /// # Errors
    ///
    /// When it could not be written: what to tell the developer.
    fn save_recording(&mut self, file: &FileRef, step: Option<usize>) -> Result<(), Text> {
        let failed = |why: String| message("save-failed").arg("why", why);
        let Some(recording) = self.recording() else { return Err(message("not-recorded")) };
        let recording = match step {
            Some(step) => recording.up_to(step),
            None => recording,
        };
        let text = recording.text().map_err(|error| failed(error.to_string()))?;
        write_for_developer(file, text.as_bytes()).map_err(failed)
    }

    /// How many announcements the app's windows have made, but for the
    /// inspector's `own`.
    fn announced(&self, own: InstanceId) -> u64 {
        self.inspectable(own).map(|window| window.tree.announced()).sum()
    }

    /// The windows the inspector shows one of, in the order they opened.
    fn inspectable(&self, own: InstanceId) -> impl Iterator<Item = &WindowHost> {
        self.windows.iter().filter(move |window| window.open && window.root != own)
    }

    /// The inspector closed: the app is as if there had been none.
    fn stop_inspecting(&mut self) {
        self.app.runtime.stop_recording();
        self.app.runtime.sends().listen(false);
        self.app.inspector = None;
        // The second window is of the inspector's line of time.
        self.show_beside(None);
        for window in &mut self.windows {
            window.inspected = Inspected::default();
            window.tree.mark(Marks::default());
        }
        if self.app.switches != inspector::Switches::default() {
            self.app.switches = inspector::Switches::default();
            self.switches_turned();
        }
    }

    /// Shows the app as the inspector's switches now have it.
    fn switches_turned(&mut self) {
        system::switch_features(self.app.switches.features());
        gates::run_as(self.app.switches.version());
        self.power_is(self.app.machine.power);
        self.network_is(self.app.machine.network);
        for window in &mut self.windows {
            window.enter();
            window.retheme(&mut self.app);
            window.carry_out_effects(&mut self.app);
        }
        self.app.runtime.rebuild_every_view(SystemValue::Look);
    }

    /// The machine's power is `power` now, which the app hears as the
    /// inspector's switches make of it.
    pub(crate) fn power_is(&mut self, power: Power) {
        self.app.machine.power = power;
        self.app.runtime.power_changed(self.app.switches.power(power));
    }

    /// The app's pictures, which a test gives the bytes of those from the
    /// web.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn pictures(&self) -> &crate::image::Pictures {
        &self.app.shared.pictures
    }

    /// The machine's network is `network` now, as [`AppHost::power_is`]
    /// takes its power.
    pub(crate) fn network_is(&mut self, network: Network) {
        self.app.machine.network = network;
        self.app.runtime.network_changed(self.app.switches.network(network));
    }

    /// The render thread holds what `weights` says.
    pub(super) fn weighed(&mut self, weights: Weights) {
        if let Some(inspecting) = &mut self.inspecting {
            inspecting.weighed |= inspecting.weights != weights;
            inspecting.weights = weights;
        }
    }

    /// Looks at the app at `now`, for the panel that shows, marks its
    /// windows, and sends the inspector what it saw if that is new.
    fn look(&mut self, inspecting: &mut Inspecting, now: u64) {
        let news = self.app.runtime.recorder().map_or(0, Recorder::news);
        let since = mem::take(&mut inspecting.asked) || inspecting.news != news;
        (inspecting.looked, inspecting.news, inspecting.weighed) = (now, news, false);
        // What the render thread answers is looked at, and not asked for
        // again: showing it changes what is held.
        if since && inspecting.panel == Panel::Memory {
            self.app.render.note(Note::Weigh);
        }
        let Some(at) = self.windows.iter().position(|w| w.open && w.public == inspecting.of) else {
            return;
        };
        self.mark(inspecting, at);
        let seen = self.see(inspecting, at);
        let to = Address::Instance(inspecting.root);
        if seen != *inspecting.seen {
            inspecting.seen = Arc::new(seen);
            let seen = Cmd::Seen(Look(Arc::clone(&inspecting.seen)));
            self.app.runtime.send(to, Box::new(seen), Origin::App);
        }
        if let Some(line) = inspecting.reveal.take() {
            self.app.runtime.send(to, Box::new(Cmd::Reveal(line)), Origin::App);
            self.bring_forward(inspecting.public, Claim::Person);
        }
    }

    /// Has the windows outline the line that is chosen of the one at `at`,
    /// pick an element, and flash what they draw, as the inspector is set.
    fn mark(&mut self, inspecting: &Inspecting, at: usize) {
        for (index, window) in self.windows.iter_mut().enumerate() {
            let app = window.root != inspecting.root;
            window.inspected.flashing = app && inspecting.flashing;
            window.inspected.picking = app && inspecting.picking;
            if window.inspected.picking {
                // The outline goes where the pointer does.
                continue;
            }
            let chosen = inspecting.chosen.filter(|_| index == at);
            let chosen = chosen.and_then(|line| window.element_of(inspecting.panel, line));
            window.tree.mark(Marks { chosen, ..window.tree.marks().clone() });
        }
    }

    /// What the inspector shows of the app, whose window at `at` it is on.
    fn see(&mut self, inspecting: &Inspecting, at: usize) -> Seen {
        let chosen = inspecting.chosen;
        let mut seen = Seen { chosen, ..self.around(inspecting) };
        let window = &mut self.windows[at];
        window.enter();
        let recorder = self.app.runtime.recorder();
        match inspecting.panel {
            Panel::Elements => {
                let component = self.app.runtime.type_name(Address::Instance(window.root));
                let env = window.tree.env();
                let (focus, hovered) = (window.tree.focused_path(), window.tree.hovered());
                if let (Some(view), Some(root)) = (&window.view, window.tree.root()) {
                    let around = Around { component, env, focus, hovered };
                    (seen.outline, seen.facts) = inspector::elements(view, root, chosen, around);
                }
            }
            Panel::Accessibility => {
                let tree = window.read_whole();
                let window = Checked {
                    tree: &tree,
                    text_size: window.tree.env().text_size,
                    reachable: &window.tree.focusable_numbers(),
                    parts: &window.tree.numbers_of_focusable_parts(),
                    in_lines: &window.tree.numbers_of_parts_in_lines(),
                    rooms: &window.tree.rooms_for_a_finger(),
                    given: &window.tree.given_names(),
                    alike: &window.controls_alike(&self.app),
                    rows: &window.tree.row_numbers(),
                    undescribed: &window.tree.numbers_of_undescribed_drawings(),
                    twinless: window.drags_without_twin(&mut self.app),
                    gestures: window.gestures_alone(&mut self.app),
                };
                (seen.outline, seen.summary, seen.facts) = inspector::accessibility(window, chosen);
                seen.summary.extend(inspecting.announced.says());
            }
            Panel::Commands => {
                if let Some(record) = recorder {
                    let past = self.app.runtime.kept_past();
                    let beside = inspecting.beside;
                    (seen.rows, seen.facts, seen.line) =
                        inspector::steps(record, past, chosen, beside);
                }
            }
            Panel::Frames => {
                let frames = recorder.into_iter().flat_map(Recorder::frames);
                let built: Vec<_> =
                    frames.filter(|frame| frame.window == window.root).copied().collect();
                let records = self.app.render.timeline(window.id);
                let shown = inspector::frames(&records, &built, window.planner.refresh(), chosen);
                (seen.outline, seen.summary, seen.facts) =
                    (shown.outline, shown.summary, shown.facts);
                seen.chart = Some(shown.chart);
            }
            Panel::State => {
                (seen.outline, seen.facts) = self.app.runtime.state_seen(inspecting.root, chosen);
            }
            Panel::Memory => {
                let held = self.held(inspecting);
                (seen.outline, seen.summary, seen.facts) = inspector::memory(&held, chosen);
            }
            Panel::Network => {
                (seen.outline, seen.facts) = inspector::network(self.app.runtime.sends(), chosen);
            }
            Panel::Switches => {}
        }
        seen
    }

    /// What the inspector's own controls show.
    fn around(&self, inspecting: &Inspecting) -> Seen {
        let windows = || self.inspectable(inspecting.root);
        let place = windows().position(|window| window.public == inspecting.of);
        Seen {
            windows: windows().map(|window| Text::data(&window.title)).collect(),
            window: place.and_then(|place| u32::try_from(place).ok()).unwrap_or_default(),
            panel: inspecting.panel,
            picking: inspecting.picking,
            flashing: inspecting.flashing,
            switches: self.app.switches.clone(),
            recording: self.app.runtime.kept_past().is_some(),
            beside: Can {
                go: self.beside.is_some(),
                make_tests: self.beside.as_ref().is_some_and(|beside| beside.can_make_tests()),
            },
            trouble: inspecting.trouble.clone(),
            ..Seen::default()
        }
    }

    /// What DukUI keeps for the app and could make again, and what a trim
    /// would free of it, but for the inspector's own window's.
    fn held(&self, inspecting: &Inspecting) -> Vec<(Text, Cache)> {
        let own = self.windows.iter().find(|window| window.root == inspecting.root);
        let mut shown = Weight::default();
        for (window, weight) in &inspecting.weights.windows {
            if !own.is_some_and(|own| own.shows_window(*window)) {
                shown.buffers += weight.buffers;
                shown.layers += weight.layers;
            }
        }
        let shared = &self.app.shared;
        let (text, unshown) = shared.shaper.cached_bytes();
        let glyphs = inspecting.weights.glyphs;
        vec![
            (message("pictures"), Cache::alike(shared.pictures.used(), shared.pictures.unseen())),
            (message("text"), Cache::alike(text, unshown)),
            (message("glyphs"), Cache::alike(glyphs, glyphs)),
            (message("layers"), shown.layers),
            (message("buffers"), shown.buffers),
        ]
    }
}

impl Inspecting {
    /// Shows the window `of` from now on.
    fn show(&mut self, of: PublicId) {
        if mem::replace(&mut self.of, of) != of {
            self.chosen = None;
        }
    }

    /// Shows the element `serial` of the window `of`.
    fn show_element(&mut self, of: PublicId, serial: u64) {
        self.show(of);
        self.panel = Panel::Elements;
        (self.chosen, self.reveal) = (Some(serial), Some(serial));
    }

    /// The second window is no more: neither is its step the chosen one.
    fn back_to_now(&mut self) {
        let step = self.beside.take();
        if self.chosen == step.map(key_of) {
            self.chosen = None;
        }
    }
}

impl WindowHost {
    /// The window's environment, as the inspector's switches have it unless
    /// the window is the inspector's own.
    pub(super) fn env_now<P: Platform>(&self, app: &mut Common<P>) -> crate::window_tree::env::Env {
        let switched = app.switches.look(&app.look);
        if !app.is_inspectors(self.root) {
            return look::env(&switched, self.scale, &mut app.shared);
        }
        let env = look::env(&app.look, self.scale, &mut app.shared);
        // The languages and what the person asks of motion are the whole
        // thread's: they stay those of the app's windows.
        look::hold(&switched, &mut app.shared);
        env
    }

    /// The switches that are turned for the window: none are for the
    /// inspector's own.
    pub(super) fn switched<'a, P: Platform>(
        &self,
        app: &'a Common<P>,
    ) -> Option<&'a inspector::Switches> {
        (!app.is_inspectors(self.root)).then_some(&app.switches)
    }

    /// The element the line `line` of `panel` is of, by its serial.
    fn element_of(&self, panel: Panel, line: Key) -> Option<u64> {
        match panel {
            Panel::Elements => Some(line),
            Panel::Accessibility => {
                let path = self.tree.path_of(NodeId(line))?;
                self.tree.serial_at(&path)
            }
            _ => None,
        }
    }

    /// The numbers of the controls that send one command to one component
    /// or model, those of each command together: such as Save in a bar and
    /// at the foot of a page.
    pub(super) fn controls_alike<P: Platform>(&self, app: &Common<P>) -> Vec<Vec<u32>> {
        let Some(view) = &self.view else { return Vec::new() };
        let mut found: Vec<(Act, Address, Vec<u32>)> = Vec::new();
        for (number, path, act) in self.tree.senders() {
            let Some(to) = app.runtime.address_of(self.root, view, &path, &act) else { continue };
            let same = found.iter_mut().find(|(other, at, _)| *at == to && same_act(other, &act));
            match same {
                Some((_, _, numbers)) => numbers.push(number),
                None => found.push((act, to, vec![number])),
            }
        }
        found.into_iter().map(|(_, _, numbers)| numbers).collect()
    }

    /// The tree a screen reader has of the window, or of the dialog over
    /// it that keeps input from it.
    fn read_whole(&mut self) -> Tree {
        self.read_layers();
        let dialog = self.surfaces.modal().map(|index| (FIRST + index, self.popups_of(index)));
        let dialog = dialog.as_ref().map(|(layer, popups)| (*layer, popups.as_slice()));
        let update = self.tree.access_whole(&self.title, dialog);
        update.map_or_else(Tree::default, dukui_platform::as_read)
    }

    /// Whether the pointer's `event` is the inspector's: while an element
    /// is to be picked, the one under the pointer is outlined, and a press
    /// picks it. A scroll still goes to the window, to reach what is not in
    /// view.
    pub(super) fn picks<P: Platform>(&mut self, app: &mut Common<P>, event: &PointerEvent) -> bool {
        let pressed = match event.kind {
            PointerKind::Button { pressed, .. } => Some(pressed),
            PointerKind::Scroll { .. } | PointerKind::Leave => return false,
            _ => None,
        };
        if pressed == Some(false) && mem::take(&mut self.inspected.releasing) {
            return true;
        }
        // What the app had the press of goes on to be the app's until its
        // release.
        if !self.inspected.picking || self.pointer.holds_press() {
            return false;
        }
        self.lay_out(app);
        let text_size = self.tree.env().text_size;
        let at = Point::new(event.x / text_size, event.y / text_size);
        let under = self.hit_at(at).first().and_then(|path| self.tree.serial_at(path));
        self.tree.mark(Marks { chosen: under, ..self.tree.marks().clone() });
        if pressed == Some(true) {
            self.inspected.picking = false;
            self.inspected.releasing = true;
            self.inspected.picked = Some(under.map_or(Picked::Nothing, Picked::Element));
        }
        true
    }

    /// Escape while an element is to be picked picks none. Returns whether
    /// it did.
    pub(super) fn picks_none(&mut self) -> bool {
        let picked = mem::take(&mut self.inspected.picking);
        if picked {
            self.inspected.picked = Some(Picked::Nothing);
        }
        picked
    }

    /// Opens the inspector at Ctrl+Shift+I, or has the person pick an
    /// element at Ctrl+Shift+C, where the app may be inspected and nothing
    /// in its window took the key. Returns whether the key was one of them.
    pub(super) fn inspector_key<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        key: &dukui_platform::KeyEvent,
    ) -> bool {
        let Some(pick) = inspector::key(key).filter(|_| inspector::allowed()) else { return false };
        app.asks.push(super::windows::AppAsk::Inspect { from: self.public, pick });
        true
    }

    /// Whether the pixels each frame draws flash. A window that draws
    /// everything into one scene has no layer to flash in, whose every frame
    /// would flash the last flash.
    pub(super) fn flashes(&self) -> bool {
        self.inspected.flashing && self.layered
    }

    /// The window drew the device pixels `damage`, or all of them with none,
    /// in the frame it handed over at `now`: they flash from the next frame
    /// on.
    pub(super) fn flash(&mut self, damage: Option<&Damage>, now: u64) {
        let scale = self.tree.env().device_scale();
        let place = |rect: &PixelRect| {
            let corner = Point::new(f64::from(rect.x) / scale, f64::from(rect.y) / scale);
            let size = Size::new(f64::from(rect.width) / scale, f64::from(rect.height) / scale);
            Rect::new(corner, size)
        };
        let drawn = match damage {
            Some(damage) => damage.rects().iter().map(place).collect(),
            None => vec![Rect::new(Point::default(), self.logical_size())],
        };
        if !drawn.is_empty() {
            self.tree.mark(Marks { drawn, ..self.tree.marks().clone() });
            self.inspected.flash_ends = Some(now.saturating_add(FLASH));
        }
    }

    /// Ends the flash that is due by `now`.
    pub(super) fn end_flash(&mut self, now: u64) {
        if self.inspected.flash_ends.take_if(|ends| *ends <= now).is_some() {
            self.tree.mark(Marks { drawn: Vec::new(), ..self.tree.marks().clone() });
        }
    }

    /// When the flash that shows ends, on the frames' clock.
    pub(super) fn flash_due(&self) -> Option<u64> {
        self.inspected.flash_ends
    }
}
