// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window host: one window of an app on any platform, windowd's or the
//! one with no screen that tests drive, from the platform's events to the
//! frames the render thread draws (section 35.1 of the design).
//!
//! The host handles the platform's events one at a time (`input`): a
//! pointer's goes to the widgets under it, or to those its press went to;
//! a key goes to the widget with the focus, then to a command shown in
//! the window whose shortcut it is; the input method's text goes to the
//! focused text control (`text_input`). When an event's widgets send
//! commands, a batch of the runtime runs them before the next event is
//! looked at, and the window's view is shown again, laid out before the
//! next pointer event is hit-tested; so a second click lands on what the
//! first left in place. What a widget asked beyond its commands, such as
//! a copy or a paste, is carried out after its event (`effects`).
//!
//! Then, once for everything that came, a frame is planned (`plan`): at
//! once after input when no frame waits to show, else a latch lead before
//! the next refresh. The frame is the view laid out at the window's size,
//! painted into one scene with the damage the window tree counted, and
//! handed to the render thread with the configure it answers.
//!
//! The person's look becomes the window's environment (`look`). The
//! host's clock is given to it, and nothing in it knows which platform it
//! has, so `TestApp` runs an app through it on the platform with no screen,
//! the same each time. When a window shows something wrong, compare the
//! window tree's places with its view; when frames come late, read the
//! render thread's frame timeline beside `plan`.

mod deferred;
mod dock;
mod drag;
mod effects;
mod emoji;
mod input;
mod keys;
#[cfg(test)]
mod list_coast_tests;
mod lists;
mod look;
mod menus;
#[cfg(test)]
mod motion_tests;
mod palette;
mod plan;
mod popup;
#[cfg(test)]
mod scroll_tests;
mod shortcuts;
mod spots;
mod surfaces;
#[cfg(test)]
mod tests;
mod text_input;
mod tips;
mod waits;

use std::io;
use std::mem;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dukui_platform::{
    CursorShape, Event, EventLoop, Look, Platform, PlatformError, PointerKind, Size, WindowId,
    WindowOptions, WindowState,
};
use dukui_render::damage::Damage;
use dukui_render::geometry::{self, Rect};
#[cfg(feature = "testing")]
use dukui_render::scene::Scene;
use dukui_render::tiles::PixelRect;

use crate::access::Politeness;
use crate::app;
use crate::element::{Act, Kind, Node};
#[cfg(feature = "testing")]
use crate::feedback::Feedback;
use crate::ids::InstanceId;
use crate::log;
#[cfg(feature = "testing")]
use crate::render::Record;
use crate::render::{Frame, Layering, Note, RenderThread, Report};
use crate::runtime::Runtime;
use crate::window_tree::WindowTree;
#[cfg(feature = "testing")]
use crate::window_tree::env::Direction;
use crate::window_tree::env::{CommandStates, Shared};
use crate::{CommandState, DateTime};
use plan::Planner;

#[cfg(test)]
pub(crate) use deferred::REBUILDS;
#[cfg(feature = "testing")]
pub(crate) use drag::START as DRAG_START;

/// The size a window asks for when its app names none, in points.
const DEFAULT_SIZE: Size = Size { width: 640, height: 480 };

/// One window of an app, on the platform `P`.
pub(crate) struct WindowHost<P: Platform> {
    platform: P,
    runtime: Runtime,
    event_loop: EventLoop,
    id: WindowId,
    /// The window's root component.
    root: InstanceId,
    tree: WindowTree,
    /// The window's whole view as last shown: the window tree's paths are
    /// its paths.
    view: Option<Rc<Node>>,
    /// The commands the view holds, each with what its `command_state`
    /// answered when last asked.
    states: Rc<Vec<(Act, CommandState)>>,
    /// What the render thread holds of the lists' layers.
    layering: Layering,
    /// Whether the window's lists draw into layers of their own, which the
    /// render thread composes.
    layered: bool,
    /// The selections typing to find made in the window's lists, each with
    /// its list's path, which the next layout sends.
    found: Vec<(Vec<usize>, Act)>,
    look: Look,
    shared: Shared,
    /// The window's size in points and its scale, as last configured.
    size: Size,
    scale: f64,
    state: WindowState,
    /// Whether the window server configured the window yet: xdg-shell
    /// lets no frame be committed before the first configure, which also
    /// gives the window its size (section 39.1).
    configured: bool,
    /// The size changed since the last frame.
    resized: bool,
    /// The configure the next frame answers.
    configure: Option<u32>,
    /// The window's title, which its tree gives the screen reader too.
    title: String,
    /// The title the window opened with, which it keeps while the app's
    /// messages do not name the app in the person's languages.
    opened_title: String,
    /// Whether a screen reader listens to the window's tree.
    reader: bool,
    pointer: input::Pointer,
    keys: keys::Keys,
    /// The command palette and the shortcuts window, while one is open.
    palette: palette::Palette,
    /// The tooltips and hover cards, and the details a card opens.
    tips: tips::Tips,
    /// The emoji and symbols picker, while it is open.
    emoji: emoji::Emoji,
    /// The surfaces of their own the window's widgets show.
    surfaces: surfaces::Surfaces,
    /// Where the focus goes back to once a surface that took it closed:
    /// nowhere when it was nowhere.
    focus_back: Option<Option<Vec<usize>>>,
    /// The element whose hover card a menu's Show Details chose, to open
    /// once the menus have closed.
    details_chosen: Option<Vec<usize>>,
    /// The root's child whose surface the pointer event being handled is
    /// over, if it is over one.
    pointer_layer: Option<usize>,
    /// What is typed into the focused control other than by its keys.
    typing: text_input::Typing,
    /// Where the platform was last told the focus and the text cursor
    /// are, for a magnifier, and on which of the window's surfaces.
    spots: (WindowId, dukui_platform::Spots),
    /// The pastes the widgets asked for that are still being read.
    pastes: Vec<effects::Paste>,
    /// The drag under way, and the drops waiting for their data.
    drag: drag::Drag,
    /// The bar at the window's foot and the question a `confirm` command
    /// asks.
    dock: dock::Dock,
    /// The focus is placed once the view next lays out: on the first stop
    /// when this is true, as the window first shows.
    focus_due: Option<bool>,
    /// The page stacks that showed another page, which move the focus
    /// into it once the view next lays out (`Effect::FocusPage`).
    pages_due: Vec<effects::PageShown>,
    render: RenderThread,
    /// What the render thread reported, which the UI thread reads.
    reports: Arc<Mutex<Vec<Report>>>,
    planner: Planner,
    /// When the next frame starts to be built, once one is wanted.
    due: Option<u64>,
    /// When the earliest input the next frame answers came.
    input: Option<u64>,
    /// The monotonic clock, in nanoseconds.
    clock: fn() -> u64,
    /// When the window opened, on the app's clock, from which the time a
    /// widget's event carries is counted.
    started: DateTime,
    open: bool,
    /// The reading direction a test sets over the one the person's first
    /// language gives.
    #[cfg(feature = "testing")]
    direction: Option<Direction>,
    /// The scene of the last frame handed over, which `TestApp` draws
    /// again on the scalar path for its golden images, and when it was
    /// built, by which `TestApp` times it.
    #[cfg(feature = "testing")]
    last_frame: Option<(Arc<Scene>, (u64, u64))>,
    /// The animation clock a test sets, which element motions are drawn
    /// at in place of the frames' clock.
    #[cfg(feature = "testing")]
    motion_clock: Option<u64>,
    /// The frames handed over, each with the window or surface it is of,
    /// while a test keeps them to hand to a render thread of its own.
    #[cfg(test)]
    handed: Option<Vec<(WindowId, Frame)>>,
    /// The sounds and haptics the app asked for, in order, which
    /// `TestApp` reads.
    #[cfg(feature = "testing")]
    feedback: Vec<Feedback>,
}

impl<P: Platform> WindowHost<P> {
    /// Opens a window on `platform` showing the component `root` of
    /// `runtime`, as `options` ask, at a default size if they name none:
    /// the first frame is drawn once the window server configures it.
    /// Text is laid out, translated and drawn with `shared`'s shaper,
    /// catalog and icons, and time read from `clock`.
    ///
    /// # Errors
    ///
    /// When the window server is gone or lacks what a window needs, or
    /// the render thread or the loop's pipe cannot be made.
    pub(crate) fn open(
        mut platform: P,
        mut runtime: Runtime,
        root: InstanceId,
        options: WindowOptions,
        mut shared: Shared,
        clock: fn() -> u64,
    ) -> Result<WindowHost<P>, PlatformError> {
        let event_loop = EventLoop::new()?;
        let reports: Arc<Mutex<Vec<Report>>> = Arc::default();
        let render = {
            let (reports, waker) = (Arc::clone(&reports), event_loop.waker());
            let tell = move |report| {
                lock(&reports).push(report);
                waker.wake();
            };
            RenderThread::start(platform.presenter()?, Box::new(tell))?
        };
        runtime.wake_with(event_loop.waker());
        shared.pictures.attach(event_loop.waker());
        runtime.attach_clipboard(platform.clipboard());
        let started = runtime.time();
        let size = if options.size == Size::default() { DEFAULT_SIZE } else { options.size };
        let title = options.title.clone();
        let id = platform.open(&WindowOptions { size, ..options })?;
        let look = Look::default();
        let tree = WindowTree::new(look::env(&look, 1.0, &mut shared));
        let mut host = WindowHost {
            platform,
            runtime,
            event_loop,
            id,
            root,
            tree,
            view: None,
            states: Rc::default(),
            layering: Layering::default(),
            layered: true,
            found: Vec::new(),
            look,
            shared,
            size,
            scale: 1.0,
            state: WindowState::default(),
            configured: false,
            resized: true,
            configure: None,
            opened_title: title.clone(),
            title,
            reader: false,
            pointer: input::Pointer::default(),
            keys: keys::Keys::default(),
            palette: palette::Palette::default(),
            tips: tips::Tips::default(),
            emoji: emoji::Emoji::default(),
            surfaces: surfaces::Surfaces::default(),
            focus_back: None,
            details_chosen: None,
            pointer_layer: None,
            typing: text_input::Typing::default(),
            spots: (id, dukui_platform::Spots::default()),
            pastes: Vec::new(),
            drag: drag::Drag::default(),
            dock: dock::Dock::default(),
            focus_due: None,
            pages_due: Vec::new(),
            render,
            reports,
            planner: Planner::default(),
            due: None,
            input: None,
            clock,
            started,
            open: true,
            #[cfg(feature = "testing")]
            direction: None,
            #[cfg(feature = "testing")]
            last_frame: None,
            #[cfg(feature = "testing")]
            motion_clock: None,
            #[cfg(test)]
            handed: None,
            #[cfg(feature = "testing")]
            feedback: Vec::new(),
        };
        let ran = host.runtime.run_batch();
        host.show_view(ran);
        Ok(host)
    }

    /// Runs the window until it closes, then lets the app's last writes
    /// end.
    ///
    /// # Errors
    ///
    /// When the window server goes, or the render thread fails.
    pub(crate) fn run(&mut self) -> Result<(), PlatformError> {
        while self.open {
            let left = self.wake_in();
            let timer = self.event_loop.at(Instant::now() + left);
            self.event_loop.wait_with(&mut self.platform, &mut [])?;
            self.event_loop.cancel(timer);
            self.turn()?;
        }
        self.runtime.quit();
        // The pastes still being read have no window to go to.
        self.pastes.clear();
        while self.runtime.tasks_left() > 0 {
            self.event_loop.wait(&mut [], None)?;
            self.runtime.run_batch();
        }
        Ok(())
    }

    /// How long the loop may sleep: until the next frame is due, the copy
    /// expires, a slow click renames a list's row, a tooltip shows or
    /// hides, the bar at the window's foot goes, a moving picture's next
    /// frame is due, or the person's day ends, which each need a batch to
    /// run with no event to bring one.
    pub(crate) fn wake_in(&mut self) -> Duration {
        let now = (self.clock)();
        let until = |due: u64| Duration::from_nanos(due.saturating_sub(now));
        let frame = self.due.map(until);
        let slow_click = self.slow_click_due().map(until);
        let tipped = self.tip_now();
        let tip = self.tips_due().map(|due| Duration::from_nanos(due.saturating_sub(tipped)));
        let bar = self.bar_left();
        let drag = self.drag_due().map(|due| Duration::from_nanos(due.saturating_sub(tipped)));
        let widgets = self.widgets_due_in();
        let animation = self.shared.pictures.next_frame_in();
        let mut left = self.runtime.midnight_in();
        for sooner in frame
            .into_iter()
            .chain(slow_click)
            .chain(tip)
            .chain(drag)
            .chain(bar)
            .chain(widgets)
            .chain(animation)
            .chain(self.runtime.clipboard_expires_in())
        {
            left = left.min(sooner);
        }
        left
    }

    /// Handles everything that came, then builds the frame if it is due.
    ///
    /// # Errors
    ///
    /// When the render thread found the window server gone, or failed.
    pub(crate) fn turn(&mut self) -> Result<(), PlatformError> {
        self.tree.set_time(self.runtime.time().since(self.started));
        // A view this turn shows starts its changes from what shows now,
        // not from the time of the last frame, which in an idle window may
        // be long ago.
        let woke = (self.clock)();
        self.tree.set_motion_time(self.motion_time(woke));
        for event in self.platform.events() {
            self.handle(event);
        }
        self.keyboard_settled();
        self.read_reports()?;
        if self.open {
            self.deliver_pastes();
            self.deliver_drops();
            self.deliver_pictures();
            let ran = self.runtime.run_batch();
            self.show_view(ran);
            // A widget given a new view may ask the reader to say something.
            self.carry_out_effects();
        }
        let now = (self.clock)();
        self.rename_slow_clicks(now);
        let tipped = self.tip_now();
        self.tick_tips(tipped);
        self.tick_drag(tipped);
        self.tick_widgets();
        self.retire_bar();
        // A list or a scroll the render thread moves is followed at each
        // frame, which lays it out again where the motion has it.
        self.tree.follow_lists(now);
        self.tree.follow_scrolls(now);
        // An element's motion drawn on the UI thread is drawn again at
        // each frame until it arrives.
        self.tree.set_motion_time(self.motion_time(now));
        self.plan_frame(now);
        if self.due.is_some_and(|due| due <= now) {
            self.draw(now);
            // Laying the frame out puts the focus where a new view asked,
            // and what the focus leaving a widget ends may change the view
            // again.
            self.focus_moved();
            self.plan_frame(now);
        }
        if self.due.is_none() {
            // Input that changed nothing is answered by no frame.
            self.input = None;
        }
        self.describe();
        self.tell_text_input();
        self.tell_spots();
        Ok(())
    }

    /// Plans the next frame, from `now`, if the window wants one and none
    /// is planned.
    fn plan_frame(&mut self, now: u64) {
        if self.due.is_none() && self.wants_frame() {
            self.planner.heard(&self.render.timeline(self.id));
            self.due = Some(self.planner.start(now));
        }
    }

    /// Handles one of the platform's events for the window, then what its
    /// widgets asked beyond their commands, and what the focus leaving a
    /// widget ends.
    fn handle(&mut self, event: Event) {
        if let Some(event) = self.surface_event(event) {
            self.handle_event(event);
        }
        self.pointer_layer = None;
        self.carry_out_effects();
        self.focus_moved();
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Look(look) => {
                self.look = look;
                self.retheme();
            }
            Event::Configure { size, state, scale, serial, .. } => {
                self.configured(size, state, scale, serial);
            }
            Event::Close(_) => self.close(),
            Event::Key(key) => {
                self.input.get_or_insert(nanos(key.time));
                if key.pressed {
                    self.runtime.person_input();
                }
                self.key(&key);
            }
            Event::Pointer(pointer) => {
                self.input.get_or_insert(nanos(pointer.time));
                if matches!(pointer.kind, PointerKind::Button { pressed: true, .. }) {
                    self.runtime.person_input();
                }
                self.pointer(&pointer);
            }
            Event::Clipboard(mimes) => self.runtime.clipboard_changed(mimes),
            Event::Shortcut(told) => self.global_shortcut(told),
            Event::Timing { timing, .. } => {
                self.planner.timed(&timing);
                self.pointer.lead = timing.lead;
                self.render.note(Note::Timing(self.id, timing));
            }
            Event::TreeWanted { wanted, .. } => {
                self.reader = wanted;
                if wanted {
                    self.tree.restart_access();
                }
            }
            Event::Act { request, .. } => {
                self.runtime.person_input();
                self.lay_out();
                let dispatched = self.tree.perform(&request);
                self.send(&dispatched.sent);
            }
            Event::TextInput { event, .. } => {
                self.runtime.person_input();
                self.text_input(event);
            }
            Event::AboutToShow(_) => self.render.note(Note::AboutToShow(self.id)),
            Event::ShowCanceled(_) => self.render.note(Note::ShowCanceled(self.id)),
            // The frames' presentation and buffers go to the render
            // thread, which took the presenter.
            Event::Focus { focused: false, .. } => self.keyboard_left(),
            Event::Focus { focused: true, .. }
            | Event::Presented { .. }
            | Event::Discarded { .. }
            | Event::Free(_)
            | Event::Placed { .. }
            | Event::Dismissed { .. } => {}
        }
    }

    /// The window server has the window be `size`, `state` and `scale`.
    fn configured(
        &mut self,
        size: Option<Size>,
        state: WindowState,
        scale: f64,
        serial: Option<u32>,
    ) {
        self.configured = true;
        if let Some(size) = size
            && size != self.size
        {
            self.size = size;
            self.resized = true;
            self.sync_window_class();
        }
        if scale != self.scale {
            self.scale = scale;
            self.retheme();
        }
        if self.pixels().is_none() {
            let Size { width, height } = self.size.pixels(scale);
            log::info(format_args!("a window of {width} by {height} pixels cannot be drawn"));
        }
        if state.suspended != self.state.suspended {
            self.runtime.set_hidden(self.root, state.suspended);
            self.tree.set_hidden(state.suspended);
        }
        self.state = state;
        self.render.note(Note::State(self.id, state, serial));
        // A hidden window's configure is answered by the render thread at
        // once, since no frame is drawn for it.
        if !state.suspended {
            self.configure = serial.or(self.configure);
        }
    }

    /// Gives the window tree the environment of the look and the scale.
    fn retheme(&mut self) {
        let translations = Rc::clone(&self.shared.translations);
        let settings = crate::system::accessibility();
        let mut env = look::env(&self.look, self.scale, &mut self.shared);
        if !Rc::ptr_eq(&translations, &self.shared.translations)
            || settings != crate::system::accessibility()
        {
            // A view may have read `system::locale()` or
            // `system::accessibility()`.
            self.runtime.rebuild_every_view();
        }
        #[cfg(feature = "testing")]
        {
            env.direction = self.direction.unwrap_or(env.direction);
        }
        env.set_command_states(answers(&self.states));
        self.tree.set_env(env);
        self.sync_window_class();
        // The new environment has no access keys, and the labels they
        // come from may read differently in the person's languages.
        self.keys.access_due = true;
        self.retitle();
    }

    /// Titles the window with the app's name in the person's languages,
    /// which the look gives, or as it opened when they do not name it.
    fn retitle(&mut self) {
        let title =
            app::name_in(&self.shared.translations).unwrap_or_else(|| self.opened_title.clone());
        if title == self.title {
            return;
        }
        if let Err(error) = self.platform.set_title(self.id, &title) {
            log::info(format_args!("the window could not be titled {title}: {error}"));
        }
        self.title = title;
    }

    /// The person closed the window: it and its components end.
    fn close(&mut self) {
        self.close_surfaces();
        self.runtime.close_root(self.root);
        self.platform.close(self.id);
        self.render.note(Note::Closed(self.id));
        self.open = false;
        self.due = None;
    }

    /// Shows the window's view again if a component of it was viewed, or
    /// if a command it holds answers `command_state` otherwise than when
    /// last asked, so that its control shows the answer (section 9.3).
    /// The commands are asked only when a component was viewed or a
    /// batch `ran` something, as nothing else changes their answers.
    fn show_view(&mut self, ran: bool) {
        self.show_rebuilt(ran);
        // A list or a scroll `cx.reveal` and `cx.scroll_to` name may be one
        // only the build of a deferred view after the layout makes: they
        // wait for that layout, which this asks for.
        if self.runtime.scrolls_asked(self.root) {
            self.tree.relayout_at(&[]);
        }
        self.edit_rows();
        self.open_emoji_asks();
    }

    /// Shows the views the batch rebuilt, if any, with what they ask
    /// of the window.
    fn show_rebuilt(&mut self, ran: bool) {
        self.propose_shortcuts();
        // The speakers and the haptic actuators play these from Phases 32
        // and 31; until then a test is the only one that reads them.
        let feedback = self.runtime.take_feedback();
        #[cfg(feature = "testing")]
        self.feedback.extend(feedback);
        #[cfg(not(feature = "testing"))]
        drop(feedback);
        for text in self.runtime.take_announcements(self.root) {
            let words = self.tree.env().text(&text);
            self.tree.say(words, Politeness::Polite);
        }
        let dock_changed = self.take_bar();
        let taken = self.runtime.take_window_view(self.root);
        if taken.is_none() && !ran && !dock_changed {
            return;
        }
        let Some(app) = taken.clone().or_else(|| self.app_view()) else { return };
        let states = self.ask_states(&app);
        if taken.is_none() && !dock_changed && same_states(&states, &self.states) {
            return;
        }
        self.states = Rc::new(states);
        self.tree.set_command_states(answers(&self.states));
        let framed = self.frame(&app);
        let built = self.fill_deferred(&framed, false);
        let view = self.fill_rows(&built, true);
        self.tree.show(&view);
        self.keys.access_due = true;
        let first = self.view.is_none();
        self.view = Some(view);
        self.focus_due = Some(self.focus_due.unwrap_or(false) || first);
    }

    /// What `command_state` answers now for each command `view` holds.
    fn ask_states(&mut self, view: &Node) -> Vec<(Act, CommandState)> {
        let mut held = Vec::new();
        held_commands(view, &mut Vec::new(), &mut held);
        held.into_iter()
            .map(|(path, act)| {
                let state = self.runtime.act_state(self.root, view, &path, &act);
                (act, state)
            })
            .collect()
    }

    /// Lays the window out, if something changed its layout or its size.
    fn lay_out(&mut self) {
        let text_size = self.tree.env().text_size;
        let logical = |points: u32| f64::from(points) / text_size;
        let size = geometry::Size::new(logical(self.size.width), logical(self.size.height));
        self.find_in_lists();
        let mut relaid = self.tree.layout(size);
        // Deferred views whose room changed their class are built again
        // before their lists are filled; only a layout that ran gives one
        // another room.
        if relaid {
            self.rebuild_deferred(size);
        }
        self.reveal_rows();
        self.scroll_named();
        // Lists scrolled to rows they lack are filled and laid out again,
        // and the commands they send run, before the frame shows.
        for _ in 0..lists::REFILLS {
            if self.tree.lists_ask()
                && let Some(view) = self.view.clone()
            {
                let filled = self.fill_rows(&view, false);
                self.tree.show(&filled);
                self.view = Some(filled);
            }
            self.send_list_commands();
            if !self.tree.needs_layout() {
                break;
            }
            relaid |= self.tree.layout(size);
        }
        // A row whose renaming began has its field once it is filled.
        self.focus_fields();
        // Menus that wait for the window's answer to their standard
        // commands, or for a component's method, get it.
        if self.answer_menus() {
            relaid |= self.tree.layout(size);
        }
        // Fields that list suggestions get the component's method's answer.
        if self.answer_suggestions() {
            relaid |= self.tree.layout(size);
        }
        // A surface a widget shows is laid out in the window to learn its
        // size, then opened.
        if self.sync_surfaces() {
            relaid |= self.tree.layout(size);
        }
        self.open_surfaces();
        self.give_focus_back();
        self.run_chosen_standard();
        self.run_chosen_details();
        // What shows may have changed, and access keys go only to the
        // buttons that show.
        if (relaid || std::mem::take(&mut self.keys.access_due))
            && let Some(view) = self.view.clone()
        {
            self.keys.access_due = false;
            self.assign_access_keys(&view);
        }
        if let Some(first) = self.focus_due.take() {
            self.place_focus(first);
        }
        // A page's controls take the focus once they are laid out.
        self.focus_pages();
    }

    /// The window's size in device pixels, if a frame of it can be drawn:
    /// none is empty, nor wider or taller than the renderer's 65,535.
    fn pixels(&self) -> Option<(u16, u16)> {
        let pixels = self.size.pixels(self.scale);
        let side = |pixels: u32| u16::try_from(pixels).ok().filter(|side| *side > 0);
        Some((side(pixels.width)?, side(pixels.height)?))
    }

    /// Whether the window looks different from its last frame, or a
    /// configure waits for an answer, once it was configured.
    fn wants_frame(&self) -> bool {
        self.open
            && self.configured
            && !self.state.suspended
            && self.pixels().is_some()
            && (self.resized
                || self.configure.is_some()
                || self.tree.needs_layout()
                || self.tree.needs_paint()
                || self.surfaces_due()
                || self.motion_runs())
    }

    /// The time the window's element motions are drawn for, from the
    /// frames' clock at `now`: a test's animation clock in its place, while
    /// a test sets one.
    #[cfg_attr(
        not(feature = "testing"),
        expect(clippy::unused_self, reason = "a test's animation clock is a field of the host")
    )]
    fn motion_time(&self, now: u64) -> u64 {
        #[cfg(feature = "testing")]
        if let Some(time) = self.motion_clock {
            return time;
        }
        now
    }

    /// Whether an element that moves at the window's top level is lifted
    /// into a layer of its own, which the render thread moves: while the
    /// render thread composes the window's layers, and not while a test's
    /// animation clock draws motions flat.
    fn lifting(&self) -> bool {
        #[cfg(feature = "testing")]
        if self.motion_clock.is_some() {
            return false;
        }
        self.layered
    }

    /// Whether an element's motion runs on its own, so the window draws
    /// it at each refresh: a lifted element's layer the render thread
    /// moves alone. A test's animation clock moves only when the test
    /// moves it.
    fn motion_runs(&self) -> bool {
        #[cfg(feature = "testing")]
        if self.motion_clock.is_some() {
            return false;
        }
        self.tree.moving()
    }

    /// Builds the window's frame, begun at `start`, and hands it to the
    /// render thread.
    fn draw(&mut self, start: u64) {
        self.due = None;
        let Some((width, height)) = self.pixels() else { return };
        // Each frame shows its motions at the time it is to show.
        self.tree.set_motion_time(self.motion_time(self.planner.shows(start)));
        self.lay_out();
        self.tree.set_layered(self.layered);
        self.tree.set_lifting(self.lifting());
        let scene = Arc::new(self.tree.paint());
        // Taken after the paint, which counts where an element left the
        // window's scene for a layer of its own or came back to it.
        let damaged = self.tree.take_damage();
        let scale = self.tree.env().device_scale();
        let damage = damaged.window().map(|rects| device_damage(&rects, scale));
        let changes =
            self.layering.changes(self.tree.take_scroll_layers(), self.tree.take_element_layers());
        let end = (self.clock)();
        #[cfg(feature = "testing")]
        {
            self.last_frame = Some((Arc::clone(&scene), (start, end)));
        }
        let mut frame = Frame::new((width, height), self.scale, (start, end));
        frame.base = Some((scene, damage));
        frame.changes = changes;
        frame.configure = self.configure.take();
        frame.input = self.input.take();
        frame.serial = self.layering.frame();
        #[cfg(test)]
        if let Some(handed) = &mut self.handed {
            handed.push((self.id, frame.clone()));
        }
        self.resized = false;
        self.render.put(self.id, frame);
        self.draw_surfaces((start, end), &damaged);
        self.planner.built((start, end));
    }

    /// Hands the screen reader what changed of the window's tree, while
    /// one listens: the whole tree first. The tree is described as last
    /// laid out, so a window waiting for its frame is described once that
    /// frame is built.
    fn describe(&mut self) {
        if !self.open || self.tree.needs_layout() {
            return;
        }
        self.read_layers();
        if self.reader
            && let Some(update) = self.tree.access(&self.title)
            && let Err(error) = self.platform.access(self.id, update)
        {
            log::info(format_args!("the screen reader could not be told of the window: {error}"));
        }
        self.describe_dialogs();
    }

    /// Reads what the render thread reported.
    fn read_reports(&mut self) -> Result<(), PlatformError> {
        let reports = mem::take(&mut *lock(&self.reports));
        for report in reports {
            match report {
                Report::Gone => return Err(PlatformError::Gone),
                Report::Failed(None, why) => {
                    return Err(PlatformError::Io(io::Error::other(format!(
                        "the render thread failed: {why}"
                    ))));
                }
                Report::Failed(Some(_), why) => {
                    log::info(format_args!("the window's frame could not be drawn: {why}"));
                }
                Report::Settled { frame, arrived, .. } => {
                    for arrived in arrived {
                        self.scroll_settled(arrived, frame);
                        // An element's layer that arrived is painted flat
                        // again in the frame that removes it.
                        if let Some(serial) =
                            self.layering.element_arrived(arrived.layer, arrived.property, frame)
                        {
                            self.tree.element_arrived(serial);
                        }
                    }
                }
                Report::Wants(_, wanted) => {
                    for (layer, _) in wanted {
                        self.scroll_wants(layer);
                    }
                }
                // No hidden window waits on its spare buffer.
                Report::Spare(..) => {}
            }
        }
        Ok(())
    }

    /// Has the pointer show as `shape` over the window, or over the
    /// surface it is over.
    fn set_cursor(&mut self, shape: CursorShape) {
        let window = self.pointer_window();
        if self.pointer.cursor.replace((window, shape)) == Some((window, shape)) {
            return;
        }
        if let Err(error) = self.platform.set_cursor(window, shape) {
            log::info(format_args!("the pointer's shape could not be set: {error}"));
        }
    }
}

/// What `TestApp` reads of the window it drives, and the little it sets
/// that no platform event carries: everything else reaches the window
/// through the platform's events and [`WindowHost::turn`], as it does on
/// windowd.
#[cfg(feature = "testing")]
impl<P: Platform> WindowHost<P> {
    /// The platform, which a test pushes events into and reads the screen
    /// reader's tree from.
    pub(crate) fn platform(&self) -> &P {
        &self.platform
    }

    /// The platform, to push the person's input and the system's changes
    /// into as its events.
    pub(crate) fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    /// The window's ID on the platform.
    pub(crate) fn window(&self) -> WindowId {
        self.id
    }

    /// The window's root component.
    pub(crate) fn root(&self) -> InstanceId {
        self.root
    }

    /// The app's runtime, which a test asks whether work is left.
    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// The work still going on off the UI thread that the window will
    /// hear of: the app's tasks, the pastes being read and the pictures
    /// being decoded.
    pub(crate) fn tasks_left(&self) -> usize {
        self.runtime.tasks_left()
            + self.pastes_left()
            + self.drag.waiting()
            + self.shared.pictures.pending()
    }

    /// The app's runtime, which a test's `run` sends a command through.
    pub(crate) fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.runtime
    }

    /// The window's widgets, as last laid out.
    pub(crate) fn tree(&self) -> &WindowTree {
        &self.tree
    }

    /// The window's tree, for a test that reads what it would tell the
    /// screen reader.
    #[cfg(feature = "testing")]
    pub(crate) fn tree_mut(&mut self) -> &mut WindowTree {
        &mut self.tree
    }

    /// The window's view as last shown, whose paths are the tree's.
    pub(crate) fn view(&self) -> Option<&Rc<Node>> {
        self.view.as_ref()
    }

    /// The window's size in points, as last configured.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Whether the window is still open.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Draws the window's next frame with the lists' rows in it rather than
    /// in layers of their own, which a test's picture shows, or back in
    /// layers.
    #[cfg(feature = "testing")]
    pub(crate) fn draw_flat(&mut self, flat: bool) {
        self.layered = !flat;
        self.tree.repaint_window();
        let now = (self.clock)();
        self.draw(now);
    }

    /// When the next frame starts to be built, if one is wanted.
    pub(crate) fn due(&self) -> Option<u64> {
        self.due
    }

    /// Keeps the frames handed to the render thread from now on, the
    /// window's and its surfaces', for a test to draw on a render rig.
    #[cfg(test)]
    pub(crate) fn keep_frames(&mut self) {
        self.handed = Some(Vec::new());
    }

    /// The frames kept since [`WindowHost::keep_frames`] or the last look,
    /// each with the window or surface it is of, oldest first.
    #[cfg(test)]
    pub(crate) fn kept_frames(&mut self) -> Vec<(WindowId, Frame)> {
        self.handed.as_mut().map_or_else(Vec::new, std::mem::take)
    }

    /// Has element motions drawn at `time`, a test's animation clock in
    /// nanoseconds, rather than at the frames' clock.
    pub(crate) fn set_motion_clock(&mut self, time: u64) {
        self.motion_clock = Some(time);
    }

    /// The scene of the last frame handed to the render thread.
    pub(crate) fn scene(&self) -> Option<&Arc<Scene>> {
        self.last_frame.as_ref().map(|(scene, _)| scene)
    }

    /// When the last frame handed to the render thread started and
    /// finished being built, on the frames' clock.
    pub(crate) fn last_built(&self) -> Option<(u64, u64)> {
        self.last_frame.as_ref().map(|(_, built)| *built)
    }

    /// The sounds and haptics the app asked for so far, in order.
    #[cfg(feature = "testing")]
    pub(crate) fn feedback(&self) -> &[Feedback] {
        &self.feedback
    }

    /// Wakes the render thread to read its presenter: the platform with
    /// no screen shows a frame without a wake of its own.
    pub(crate) fn wake_render(&self) {
        self.render.waker().wake();
    }

    /// The window's recent frames, as the render thread recorded them.
    pub(crate) fn timeline(&self) -> Vec<Record> {
        self.render.timeline(self.id)
    }

    /// Lays the window out right to left or left to right whatever the
    /// person's languages say, or as they say with `None`.
    pub(crate) fn set_direction(&mut self, direction: Option<Direction>) {
        self.direction = direction;
        self.retheme();
    }

    /// Waits until something wakes the loop: the platform, a task's result
    /// or the render thread, or `until` passes.
    ///
    /// # Errors
    ///
    /// When the loop cannot wait.
    pub(crate) fn wait(&mut self, until: Instant) -> Result<(), PlatformError> {
        let timer = self.event_loop.at(until);
        let waited = self.event_loop.wait_with(&mut self.platform, &mut []);
        self.event_loop.cancel(timer);
        waited.map(|_| ())
    }
}

/// Each command `node`'s subtree, at `path`, holds, with the path of its
/// element: a control's own, and those an element offers.
fn held_commands(node: &Node, path: &mut Vec<usize>, into: &mut Vec<(Vec<usize>, Act)>) {
    let own = match &node.kind {
        Kind::Widget(kind) => kind.command(),
        Kind::Empty | Kind::Part(_) => None,
    };
    for act in own.into_iter().chain(&node.offers) {
        into.push((path.clone(), act.clone()));
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        held_commands(child, path, into);
        path.pop();
    }
}

/// Whether `asked` are the commands of `kept` in the same order, each
/// with the same answer.
fn same_states(asked: &[(Act, CommandState)], kept: &[(Act, CommandState)]) -> bool {
    asked.len() == kept.len()
        && asked
            .iter()
            .zip(kept)
            .all(|((asked, now), (kept, then))| now == then && asked.command.same(&*kept.command))
}

/// The widgets' answer to whether a command can run: the one asked for
/// the command in `states`, and yes for any other.
fn answers(states: &Rc<Vec<(Act, CommandState)>>) -> CommandStates {
    let states = Rc::clone(states);
    Rc::new(move |command| {
        states
            .iter()
            .find(|(act, _)| act.command.same(command))
            .map_or_else(CommandState::available, |(_, state)| state.clone())
    })
}

/// `rects`, in logical pixels, as the device pixels they touch at
/// `scale`.
fn device_damage(rects: &[Rect], scale: f64) -> Damage {
    let mut damage = Damage::new();
    for rect in rects {
        damage.add(device_pixels(*rect, scale));
    }
    damage
}

/// The device pixels `rect`, in logical pixels at `scale` device pixels
/// each, touches.
fn device_pixels(rect: Rect, scale: f64) -> PixelRect {
    // Device pixels of a window fit an i64 many times over.
    let edge = |logical: f64, round: fn(f64) -> f64| round(logical * scale) as i64;
    PixelRect::spanning(
        edge(rect.left(), f64::floor),
        edge(rect.top(), f64::floor),
        edge(rect.right(), f64::ceil),
        edge(rect.bottom(), f64::ceil),
    )
}

/// Nanoseconds of `time`, as many as a `u64` holds.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// The reports, whole after any panic: each change to them is one push.
fn lock(reports: &Mutex<Vec<Report>>) -> std::sync::MutexGuard<'_, Vec<Report>> {
    reports.lock().unwrap_or_else(PoisonError::into_inner)
}
