// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app host: an app's windows on one loop (section 7.4).
//!
//! Each of the platform's events goes to the window it names, or to the
//! window whose surface it names; the person's look goes to every window,
//! and a global shortcut to the window the person used last. One batch of the
//! runtime runs a turn for every window, and each window then shows what
//! it changed of its view. The windows the app's components open, focus
//! and close are carried out once the batch has run, and a window that
//! closes takes the windows it owns with it. What a turn's end leaves for
//! the next one, such as the Quit a menu chose as it was laid out, has the
//! loop start that turn at once ([`AppHost::behind`]): when something
//! shows only after the pointer moves, look there.

use std::io;
use std::mem;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dukui_platform::{
    Area, Claim, DragEnd, DragEvent, Event, EventLoop, HintKind, Hints, Key, Limits, Modifiers,
    Named, PicturePlace, Platform, PlatformError, Presenter, VerifyResult, WindowId, WindowOptions,
};

use super::clock::ClockWatch;
use super::connection::a_share;
use super::drag::{AppDrag, Whose};
use super::inspecting::Machine;
use super::memory::Unseen;
use super::network::{self, NetworkWatch};
use super::notices::Notices;
use super::power::ChargeWatch;
use super::saving::{Returning, Saving};
use super::service::Service;
use super::session::Session;
use super::strain::{self, Strain};
use super::taskbar;
use super::{AppHost, Common, WindowHost, lock, look};
use crate::Text;
use crate::context;
use crate::find_window::WindowAsk;
use crate::ids::{Address, InstanceId};
use crate::inspector::Switches;
use crate::inspector::record::SystemValue;
use crate::keep;
use crate::log;
use crate::origin::Origin;
use crate::recording::batch::OwnKind;
use crate::render::{RenderThread, Report};
use crate::runtime::Runtime;
#[cfg(feature = "testing")]
use crate::runtime::frames::FramePace;
use crate::system::{self, Feature};
use crate::system_event::SystemEvent;
#[cfg(feature = "testing")]
use crate::time::FrameTime;
use crate::time::settings::LOCALTIME;
use crate::verify::Verified;
use crate::window::{WindowCall, WindowId as PublicId, WindowKind, WindowSpec, claim_of};
use crate::window_tree::env::Shared;
use crate::window_tree::window_mods::window_mods;

/// How often a hidden window's view is read for what it says of the
/// window, its title, edited mark and progress, at the most (section 7.3).
const PEEK: Duration = Duration::from_secs(1);

/// What one of the app's windows asked of the app as a whole.
pub(crate) enum AppAsk {
    /// Opens another window of the app's first kind (`app.new-window`).
    NewWindow,
    /// Opens another beside the window, as a tab of its frame
    /// (`window.new-tab`).
    NewTab(PublicId),
    /// Opens the app's Preferences window, or brings it forward
    /// (`app.preferences`).
    Preferences,
    /// Opens the app's About window, or brings it forward (`app.about`).
    About,
    /// Closes every window as the person's close does, which ends the app
    /// unless one asks first and stays (`app.quit`).
    Quit,
    /// Opens the windows that a restore that did not end was to open
    /// (section 21.3).
    Restore,
    /// Restarts the app for the update installed (section 18.2).
    Restart,
    /// Opens the inspector on the window `from`, to pick an element there
    /// if `pick` (section 24.1).
    Inspect { from: PublicId, pick: bool },
}

/// How a window comes to open.
#[derive(Default)]
pub(super) struct Opening {
    /// The root of the window it belongs to, for an `.owned()` one.
    pub(super) owner: Option<InstanceId>,
    /// What it was as the app's last run ended, for a window that opens
    /// again.
    pub(super) returning: Option<Returning>,
    /// On whose behalf it comes forward; with none the window server
    /// shows it as a program's first.
    pub(super) claim: Option<Claim>,
    /// The platform's window that it opens as the tab after.
    pub(super) beside: Option<WindowId>,
}

impl Opening {
    /// One on behalf of whom `claim` says.
    pub(super) fn by(claim: Option<Claim>) -> Opening {
        Opening { claim, ..Opening::default() }
    }
}

impl<P: Platform> Common<P> {
    /// Runs a batch of the app's runtime. Each window then asks its
    /// commands' states again, whichever window's event ran it.
    pub(super) fn run_batch(&mut self) {
        if self.runtime.run_batch() {
            self.batch_ran_something();
        }
    }

    /// Counts a batch that ran a command, and notes it if one was a
    /// client's.
    pub(super) fn batch_ran_something(&mut self) {
        self.batches += 1;
        if let Some(views) = self.runtime.take_by_client() {
            self.client_ran = self.batches;
            if views {
                self.client_viewed = self.batches;
            }
        }
    }
}

impl<P: Platform> AppHost<P> {
    /// Starts an app on `platform`: its runtime, the text and pictures
    /// `shared` holds, one render thread for all its windows, and time
    /// read from `clock`. Each window opens with `options`, the app's ID
    /// and its opening title.
    ///
    /// # Errors
    ///
    /// When the render thread or the loop's pipe cannot be made.
    pub(crate) fn start(
        mut platform: P,
        mut runtime: Runtime,
        mut shared: Shared,
        options: WindowOptions,
        clock: fn() -> u64,
    ) -> Result<AppHost<P>, PlatformError> {
        let event_loop = EventLoop::new()?;
        platform.wake_with(event_loop.waker());
        let (render, reports) = render_with(platform.presenter()?, &event_loop)?;
        system::report(Feature::PointerLock, platform.holds_pointers());
        crate::controls::color::report_eyedropper(platform.picks_colors());
        runtime.wake_with(event_loop.waker());
        runtime.measure_by(clock);
        shared.pictures.attach(event_loop.waker());
        runtime.attach_clipboard(platform.clipboard());
        runtime.set_app_name(options.title.clone());
        // Without it the first window would open in the built-in theme, which
        // takes long to read, and the look would come before it is drawn.
        let look = platform.look().cloned().unwrap_or_default();
        look::without_windows(&look, &mut shared);
        let app = Common {
            platform,
            runtime,
            event_loop,
            look,
            shared,
            render,
            reports,
            clock,
            asks: Vec::new(),
            batches: 0,
            client_ran: 0,
            client_viewed: 0,
            outbox: None,
            notices: Notices::default(),
            drag: None,
            open_windows: 0,
            new_window: false,
            preferences: false,
            inspector: None,
            past: None,
            switches: Switches::default(),
            machine: Machine::default(),
            #[cfg(feature = "testing")]
            drag_told: None,
            #[cfg(feature = "testing")]
            feedback: Vec::new(),
        };
        Ok(AppHost {
            app,
            windows: Vec::new(),
            told_taskbar: taskbar::Told::default(),
            options,
            own: None,
            desktop: None,
            saving: Saving::default(),
            away: None,
            clock: ClockWatch::default(),
            charge: ChargeWatch::default(),
            strain: Strain::default(),
            network: NetworkWatch::default(),
            unseen: Unseen::default(),
            session: Session::default(),
            leaving: None,
            serving: None,
            waiting: Vec::new(),
            service: Service::default(),
            wanted: Vec::new(),
            first: None,
            inspecting: None,
            beside: None,
            past_played: None,
            peeked: 0,
            #[cfg(feature = "testing")]
            selected: None,
            #[cfg(feature = "testing")]
            motion_clock: None,
            #[cfg(feature = "testing")]
            closed: Vec::new(),
        })
    }

    /// Starts an app as [`AppHost::start`] does, with one window that
    /// shows `root` as `options` ask, for the host's own tests.
    #[cfg(test)]
    pub(crate) fn open_for_test(
        platform: P,
        runtime: Runtime,
        root: InstanceId,
        options: WindowOptions,
        shared: Shared,
        clock: fn() -> u64,
    ) -> Result<AppHost<P>, PlatformError> {
        let mut host = AppHost::start(platform, runtime, shared, options, clock)?;
        host.open_window(PublicId::new(), root, &WindowSpec::default(), Opening::default())?;
        Ok(host)
    }

    /// Opens the window `public` showing `root`, as `spec` asks, owned by
    /// the window whose root is `owner` if it is open, and shows its first
    /// view, as it was left in the app's last run if it is `returning`
    /// from it. The window closes its root's components if it cannot open.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(super) fn open_window(
        &mut self,
        public: PublicId,
        root: InstanceId,
        spec: &WindowSpec,
        Opening { owner, returning, claim, beside }: Opening,
    ) -> Result<(), PlatformError> {
        let back = returning.is_some();
        let (lasting, place, here) = self.lasting(root, spec, returning);
        let named = self.window_name(&lasting);
        let owner = owner
            .and_then(|owner| self.windows.iter().find(|window| window.root == owner))
            .map(|window| (window.public, window.id));
        self.windows_changed();
        let tabs = self.tab_group(root, spec, owner.is_some(), beside);
        let base = WindowOptions { name: named, claim, tabs, ..self.options.clone() };
        let full = spec.opens_full(place.full_screen, back);
        let opened = WindowHost::open(&mut self.app, public, root, owner, (&base, spec), full);
        let mut window = match opened {
            Ok(window) => window,
            Err(error) => {
                self.app.runtime.note_close(root);
                self.app.runtime.close_root(root);
                context::window_gone(public);
                self.windows_changed();
                return Err(error);
            }
        };
        #[cfg(feature = "testing")]
        {
            window.motion_clock = self.motion_clock;
        }
        #[cfg(feature = "testing")]
        if let Some(first) = self.windows.first() {
            // A test's clock and direction hold in every window.
            window.motion_clock = first.motion_clock;
            window.direction = first.direction;
            if window.direction.is_some() {
                window.retheme(&mut self.app);
            }
        }
        self.app.runtime.set_window_tables(root, here.clone());
        window.tree.return_to(place);
        window.here = here;
        window.lasting = lasting;
        self.app.run_batch();
        window.enter();
        window.after_batch(&mut self.app);
        if self.app.switches != Switches::default() {
            window.retheme(&mut self.app);
        }
        self.windows.push(window);
        self.app.open_windows = self.open_count();
        Ok(())
    }

    /// The app's open windows changed: the views that read whether a
    /// window is open are built again.
    fn windows_changed(&mut self) {
        if context::take_windows_read() {
            self.app.runtime.rebuild_every_view(SystemValue::Windows);
        }
    }

    /// How many batches ran a command.
    #[cfg(feature = "testing")]
    pub(crate) fn batches(&self) -> u64 {
        self.app.batches
    }

    /// Whether a component of a window that can be seen draws an animation
    /// of its own now.
    #[cfg(feature = "testing")]
    pub(crate) fn wants_frames(&self) -> bool {
        let wants =
            |window: &WindowHost| self.app.runtime.frame_pace(window.root) != FramePace::None;
        self.windows.iter().any(|window| window.open && wants(window))
    }

    /// How long until a drag in hand has something to do by itself: a ring
    /// to fill, a folder to open, or a list to scroll.
    #[cfg(feature = "testing")]
    pub(crate) fn drag_wakes_in(&mut self) -> Option<Duration> {
        let app = &mut self.app;
        let wakes = self.windows.iter_mut().filter_map(|window| {
            let now = window.tip_now(app);
            window.drag_due().map(|due| Duration::from_nanos(due.saturating_sub(now)))
        });
        wakes.min()
    }

    /// Has those components draw the frame shown at the `frame`th refresh
    /// of a test's animation clock, 60 of them a second and `refresh`
    /// nanoseconds each, unless they show fewer frames than that.
    #[cfg(feature = "testing")]
    pub(crate) fn queue_frames(&mut self, frame: u64, refresh: u64) {
        let slower = crate::system::power().frame_rate().map_or(1, |most| u64::from(60 / most));
        let runtime = &mut self.app.runtime;
        for window in self.windows.iter().filter(|window| window.is_in_sight()) {
            let by_itself = runtime.frame_pace(window.root) == FramePace::ByItself;
            if !by_itself || frame.is_multiple_of(slower) {
                runtime.queue_frame(window.root, FrameTime::at(frame * refresh));
            }
        }
    }

    /// Whether something waits for a turn that no event brings: work that
    /// came up as the last turn ended, such as the command of a menu's
    /// item, a view to build, or a window that closed.
    pub(crate) fn behind(&self) -> bool {
        let settled = |window: &WindowHost| window.open && window.asked == self.app.batches;
        !self.app.asks.is_empty()
            || self.app.runtime.windows_wait()
            || !self.windows.iter().all(settled)
    }

    /// Whether the time of a widget has come where the clock stands, as of
    /// one that asked to be told again at once.
    #[cfg(feature = "testing")]
    pub(crate) fn has_widget_due(&mut self) -> bool {
        let app = &mut self.app;
        self.windows.iter_mut().any(|window| {
            window.enter();
            window.widgets_due_in(app) == Some(Duration::ZERO)
        })
    }

    /// Follows the machine's clock, the person's time zone, the battery's
    /// charge and the network from now on, as a test's host does not.
    pub(crate) fn follow_machine(&mut self) {
        self.clock = ClockWatch::new(Path::new(LOCALTIME));
        self.charge = ChargeWatch::new(supplies::POWER_SUPPLY, supplies::CHANGES);
        self.tell_charge();
        self.strain = Strain::new(strain::ZONES, strain::MEMINFO);
        self.network = NetworkWatch::new(Path::new(network::STATE));
        self.network_is(self.network.network());
    }

    /// Gives memory back when the machine runs short of it, and has the app
    /// hear how hot it runs.
    fn look_at_strain(&mut self, now: u64) {
        if let Some(level) = self.strain.look(now, a_share) {
            self.trim(level);
        }
        if let Some(heat) = self.strain.turn(now) {
            self.power_is(self.app.machine.power.heated(heat));
        }
    }

    /// Has the app hear the battery's charge as its watch tells it.
    fn tell_charge(&mut self) {
        self.power_is(self.app.machine.power.charged(self.charge.step()));
    }

    /// Runs the app until its last window closes and `App::stays_while` keeps
    /// it no longer, or clients need one no more that was started for them,
    /// then lets its last writes end. The
    /// desktop runs until the window server ends.
    ///
    /// # Errors
    ///
    /// When there is no window server for too long, or the render thread
    /// fails.
    pub(crate) fn run(&mut self) -> Result<(), PlatformError> {
        self.run_with(|_| true)
    }

    /// Runs the app as [`AppHost::run`] does, and calls `before` before each
    /// wait, which says whether the app goes on.
    ///
    /// # Errors
    ///
    /// As [`AppHost::run`]'s.
    pub(crate) fn run_with(
        &mut self,
        mut before: impl FnMut(&mut Self) -> bool,
    ) -> Result<(), PlatformError> {
        while before(self) && (self.open_count() > 0 || self.goes_on_unseen() || self.is_desktop())
        {
            let left = self.wake_in();
            self.wait(Instant::now() + left)?;
            self.turn()?;
        }
        if self.leaving.is_none() {
            self.save_at_quit();
        }
        self.finish()
    }

    /// What wakes the app's loop, for a thread that has something for it.
    pub(crate) fn waker(&self) -> dukui_platform::Waker {
        self.app.event_loop.waker()
    }

    /// Reads the app's words anew, from `catalog`, and its pictures from
    /// their files, and shows both.
    pub(crate) fn read_again(&mut self, catalog: crate::i18n::Catalog) {
        self.app.shared.read_again(catalog);
        for window in &mut self.windows {
            window.enter();
            window.retheme(&mut self.app);
            window.carry_out_effects(&mut self.app);
        }
        self.app.runtime.rebuild_every_view(SystemValue::Look);
    }

    /// How long the loop may sleep: not at all while the last turn left
    /// work, else until a window needs a batch with no event to bring one,
    /// the copy expires, a moving picture's next frame is due, a hidden
    /// window's view may be read again, or the person's day ends.
    pub(crate) fn wake_in(&mut self) -> Duration {
        if self.behind() || self.app.runtime.has_input() {
            return Duration::ZERO;
        }
        let now = (self.app.clock)();
        let mut left = self.app.runtime.midnight_in();
        for window in &mut self.windows {
            window.enter();
            if let Some(sooner) = window.wake_in(&mut self.app, now) {
                left = left.min(sooner);
            }
        }
        let animation = self.app.shared.pictures.next_frame_in();
        let stored = self.app.runtime.store().wake_in(now);
        let expires = self.app.runtime.clipboard_expires_in();
        let notified = self.app.runtime.notification_due_in();
        let timer = self.app.runtime.timer_in();
        let own = self.saving_due().into_iter().chain(self.connection_due());
        let own = own.chain(self.charge.due()).chain(self.trim_due());
        let own = own.chain(self.strain.due());
        let own = own.chain(self.leaving_due()).chain(self.inspector_due());
        let own = own.chain(self.service_due());
        let own = own.map(|due| Duration::from_nanos(due.saturating_sub(now)));
        let others = [animation, expires, notified, stored, timer].into_iter().flatten();
        for sooner in others.chain(own) {
            left = left.min(sooner);
        }
        if self.peek_waits() {
            let peek = self.peeked.saturating_add(nanos(PEEK));
            left = left.min(Duration::from_nanos(peek.saturating_sub(now)));
        }
        left
    }

    /// Handles everything that came, runs the batch, carries out the
    /// windows the app asked for, builds each window's frame if it is due,
    /// and tells the service what became of its calls.
    ///
    /// # Errors
    ///
    /// When there is no window server for too long, or the render thread
    /// failed.
    pub(crate) fn turn(&mut self) -> Result<(), PlatformError> {
        let woke = (self.app.clock)();
        for window in &mut self.windows {
            window.begin_turn(&mut self.app, woke);
        }
        for event in self.app.platform.events() {
            match event {
                Event::Connected => self.connected()?,
                event => self.route(event),
            }
            // A key that follows Quit is not for the windows it closed.
            self.carry_out_asks();
        }
        self.answer_launches();
        self.hear_service();
        self.hear_notifications();
        self.app.runtime.answer_captured();
        self.open_panes();
        if self.charge.turn(woke) {
            self.tell_charge();
        }
        self.look_at_strain(woke);
        self.read_reports()?;
        for window in &mut self.windows {
            window.enter();
            window.before_batch(&mut self.app);
        }
        self.deliver_pictures();
        self.peek_hidden(woke);
        self.turn_memory(woke);
        self.run_first_batch();
        self.run_wanted();
        self.settle_windows();
        context::set_ending(false);
        self.hold_frames();
        let now = (self.app.clock)();
        self.turn_connection(now)?;
        self.turn_saving(now);
        self.app.runtime.turn_stored(now);
        self.show_notices();
        self.follow_frames();
        self.tell_taskbar();
        for window in &mut self.windows {
            window.enter();
            window.end_turn(&mut self.app, now);
        }
        self.turn_inspector(now);
        self.app.runtime.answer_pages();
        self.answer_service(now);
        self.turn_first_frame(now);
        self.turn_closing();
        self.turn_quiet(now);
        self.turn_leaving(now);
        Ok(())
    }

    /// Runs a batch, shows what it changed in every window, and carries
    /// out what their widgets asked.
    pub(super) fn run_batch(&mut self) {
        self.app.run_batch();
        self.batch_ran();
    }

    /// Shows what a batch changed in every window, and carries out what
    /// their widgets asked.
    pub(super) fn batch_ran(&mut self) {
        self.post_notifications();
        self.ask_for_sign_in();
        for window in &mut self.windows {
            window.enter();
            window.after_batch(&mut self.app);
        }
    }

    /// Asks the window server about the windows of other programs.
    fn ask_of_windows(&mut self) {
        let platform = &mut self.app.platform;
        for ask in self.app.runtime.windows_asked() {
            let asked = match ask {
                WindowAsk::Find(process, answer) => platform.find_window(process, answer),
                WindowAsk::Show(process) => platform.show_window_of(process),
            };
            if let Err(error) = asked {
                log::info(format_args!("another program's window is not to be had: {error}"));
            }
        }
    }

    /// Carries out what was asked of the app's windows, and lets those
    /// that closed go, until nothing more of the windows is to change:
    /// a window that opens may ask for another, and one that closes takes
    /// those it owns.
    fn settle_windows(&mut self) {
        loop {
            self.carry_out_asks();
            self.ask_shell();
            self.ask_of_windows();
            for (from, call) in self.app.runtime.take_window_calls() {
                self.carry_out(from, call);
            }
            self.retire_closed();
            self.open_links_of_no_window();
            if !self.behind() {
                return;
            }
            self.run_batch();
        }
    }

    /// Runs what the streams that just started give at once, before the
    /// windows build their frames ([`hold_frame`]).
    ///
    /// [`hold_frame`]: crate::Subscription::hold_frame
    fn hold_frames(&mut self) {
        loop {
            let windows = &self.windows;
            let shown = |root| windows.iter().any(|it| it.root == root && it.drawn.is_some());
            let Some(until) = self.app.runtime.frame_held(shown) else { return };
            let told = self.app.runtime.wait_for_tasks(until);
            if told {
                self.run_batch();
                self.settle_windows();
            }
            // Other tasks may have more to tell without an end.
            if !told || Instant::now() >= until {
                return self.app.runtime.release_frames();
            }
        }
    }

    /// Opens the addresses asked for while no window was open, as an app that
    /// runs for a client alone has none.
    fn open_links_of_no_window(&mut self) {
        for (link, by) in self.app.runtime.take_links(None) {
            // No window is there to tell the person if nothing opens it.
            if !self.app.platform.open_link(link.as_str())
                && self.app.ask_to_open(&link, &by).is_none()
            {
                log::info(format_args!("no app opens web links, and {} stays closed", link.host()));
            }
        }
    }

    /// The person went from the window of `root` to another: a document that
    /// it shows may be saved now.
    fn document_left(&mut self, root: InstanceId) {
        let Some(desk) = context::desk() else { return };
        let left = self.app.runtime.with_component(root, |component| desk.left(component));
        if let Some(command) = left.flatten() {
            self.app.runtime.send(Address::Instance(root), command, Origin::App);
        }
    }

    /// The person pressed the title of `window`, which is at `at`: the
    /// document that it shows says more of itself there.
    fn covered_changed(&mut self, window: WindowId, area: Area) {
        let Some(index) = self.index_showing(window) else { return };
        // A dialog or a popup has its own corner: what is covered of it says
        // nothing of the window it belongs to.
        if self.windows[index].id == window {
            self.windows[index].cover(&mut self.app, area);
        }
    }

    fn title_pressed(&mut self, window: WindowId, at: Area) {
        let Some(desk) = context::desk() else { return };
        let Some(shown) = self.windows.iter().find(|shown| shown.id == window) else { return };
        let text_size = shown.tree.env().text_size;
        let start = f64::from(at.x) / text_size;
        let root = shown.root;
        let sheet = self.app.runtime.with_component(root, |root| desk.title_pressed(root, start));
        if let Some(command) = sheet.flatten() {
            self.app.runtime.person_input();
            self.app.runtime.send(Address::Instance(root), command, Origin::App);
        }
    }

    /// Sends `event` to the window it is for.
    fn route(&mut self, event: Event) {
        match event {
            Event::Look(look) => {
                self.app.look = look;
                if self.windows.is_empty() {
                    look::without_windows(&self.app.look, &mut self.app.shared);
                }
                for window in &mut self.windows {
                    window.enter();
                    window.retheme(&mut self.app);
                    window.carry_out_effects(&mut self.app);
                }
                self.tell_look();
            }
            Event::TitlePressed { window, at } => self.title_pressed(window, at),
            Event::Covered { window, area } => self.covered_changed(window, area),
            Event::KeyPrints(prints) => {
                if crate::widget::hold_key_prints(&prints) {
                    // A view may show a key's label.
                    self.app.runtime.system_changed(SystemValue::Look);
                }
            }
            Event::Clipboard(mimes) => self.app.runtime.clipboard_changed(mimes),
            Event::Drag { window, event } => self.drag_over(window, event),
            // A drop on a window of the app's came first, to that window.
            Event::DragEnded(end) => self.drag_ended(end),
            Event::Key(key) if self.app.drags() => self.key_in_drag(key),
            Event::Key(key) => {
                if let Some(index) = self.index_hearing(&key) {
                    self.handle_at(index, Event::Key(key));
                }
            }
            Event::Focus { window, focused } => {
                if let Some(index) = self.index_showing(window) {
                    let root = self.windows[index].root;
                    if focused && self.app.inspector != Some(root) {
                        self.app.runtime.window_used(root);
                    }
                    let public = self.windows[index].public;
                    let returned = focused && context::person_is_elsewhere();
                    let left = !focused && context::is_active(public);
                    context::window_active(public, focused);
                    if left {
                        self.app.runtime.tell_of_system(SystemEvent::Left);
                    }
                    if returned {
                        // The person may have been in another program of the
                        // app's meanwhile, such as its command in a terminal.
                        self.app.runtime.store().look();
                        self.app.runtime.tell_of_system(SystemEvent::Returned);
                    }
                    self.handle_at(index, event);
                    if !focused {
                        self.document_left(root);
                    }
                }
            }
            Event::Shortcut(told) => self.global_shortcut(told),
            Event::Permission(told) => self.permission_told(told),
            Event::SigningOut { serial, forced } => self.signing_out(serial, forced),
            Event::SignOutCanceled { serial } => self.sign_out_canceled(serial),
            Event::Verified { id, result } => {
                let said = match result {
                    VerifyResult::Yes => Verified::Yes,
                    VerifyResult::Canceled => Verified::Canceled,
                    VerifyResult::Unavailable(why) => Verified::Unavailable(Text::data(&why)),
                };
                self.app.runtime.verified(id, said);
            }
            Event::Capture { id, told } => {
                let waker = self.app.shared.pictures.waker();
                self.app.runtime.capture_told(id, told, waker);
            }
            Event::Pane { pane, told } => self.pane_told(pane, told),
            Event::ColorPicked { id, color } => {
                for window in &mut self.windows {
                    window.color_told(&mut self.app, id, color);
                }
            }
            Event::Updated { version } => {
                if self.app.notices.updated(version.clone()) {
                    self.app.runtime.tell_of_system(SystemEvent::Updated(version));
                }
            }
            Event::Power { on_battery, saving } => {
                self.power_is(self.app.machine.power.powered(on_battery, saving));
            }
            Event::Shell(event) => self.shell_told(event),
            Event::Sleep => self.app.runtime.tell_of_system(SystemEvent::Sleep),
            Event::Wake => self.app.runtime.tell_of_system(SystemEvent::Wake),
            Event::ScreensChanged => {
                self.app.runtime.tell_of_system(SystemEvent::ScreensChanged);
            }
            event => {
                let Some(window) = window_of(&event) else { return };
                if let Some(index) = self.index_showing(window) {
                    self.handle_at(index, event);
                }
            }
        }
    }

    /// Has the window at `index` handle `event`.
    fn handle_at(&mut self, index: usize, event: Event) {
        let window = &mut self.windows[index];
        window.enter();
        window.handle(&mut self.app, event);
    }

    /// The open window that shows the platform's window `id`, as its own
    /// or as one of its surfaces, by its place.
    fn index_showing(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|window| window.open && window.shows_window(id))
    }

    /// The open window `key` goes to, by its place. A key that closed the
    /// popup it was typed in may come up before the window server hears
    /// that the popup is gone: the window that holds the key down hears
    /// it, which would else take its next press for one still held.
    fn index_hearing(&self, key: &dukui_platform::KeyEvent) -> Option<usize> {
        let holds = |window: &WindowHost| window.open && window.holds_key(key.code);
        self.index_showing(key.window)
            .or_else(|| if key.pressed { None } else { self.windows.iter().position(holds) })
    }

    /// The open window the person used last, else the first open: one of
    /// the app's own, not the inspector's.
    pub(super) fn used_last(&self) -> Option<usize> {
        let used = self.app.runtime.used_last();
        let open = |window: &WindowHost| window.open && self.app.inspector != Some(window.root);
        used.and_then(|root| self.windows.iter().position(|w| w.open && w.root == root))
            .or_else(|| self.windows.iter().position(open))
    }

    /// How many of the app's windows are open.
    pub(super) fn open_count(&self) -> usize {
        self.windows.iter().filter(|window| window.open).count()
    }

    /// Carries out what the windows asked of the app.
    fn carry_out_asks(&mut self) {
        for ask in mem::take(&mut self.app.asks) {
            match ask {
                AppAsk::Quit => self.close_every_window(),
                AppAsk::NewWindow => {
                    or_logged(self.open_own(OwnKind::First, Some(Claim::Person)));
                }
                AppAsk::NewTab(beside) => self.open_tab(beside),
                AppAsk::Preferences => {
                    or_logged(self.open_own(OwnKind::Preferences, Some(Claim::Person)));
                }
                AppAsk::About => {
                    or_logged(self.open_own(OwnKind::About, Some(Claim::Person)));
                }
                AppAsk::Restore => self.restore_held(),
                AppAsk::Restart => self.restart(),
                AppAsk::Inspect { from, pick } => self.inspect(from, pick),
            }
        }
    }

    /// Opens, brings forward or closes a window as `call` asks, from a
    /// component of the window whose root is `from`, or from a model.
    pub(super) fn carry_out(&mut self, from: Option<InstanceId>, call: WindowCall) {
        match call {
            WindowCall::Open { id, make, spec, origin } => {
                self.app.runtime.note_open_asked();
                self.wake_quiet_for_window();
                let root = make(&mut self.app.runtime);
                let owner = from.filter(|_| spec.owned);
                let claim = Some(claim_of(&origin));
                let opening = Opening { owner, ..Opening::by(claim) };
                or_logged(self.open_window(id, root, &spec, opening));
            }
            WindowCall::Focus { id, origin } => self.bring_forward(id, claim_of(&origin)),
            WindowCall::TakeKeyboard { origin } => {
                if let Some(id) =
                    self.windows.iter().find(|w| Some(w.root) == from).map(|w| w.public)
                {
                    self.bring_forward(id, claim_of(&origin));
                }
            }
            WindowCall::Palette => {
                if let Some(window) =
                    self.windows.iter_mut().find(|w| w.open && Some(w.root) == from)
                {
                    window.enter();
                    window.open_palette(&mut self.app);
                }
            }
            WindowCall::Rekey(key) => {
                let Some(index) = self.windows.iter().position(|w| w.open && Some(w.root) == from)
                else {
                    return;
                };
                context::rekey_window(self.windows[index].public, key.clone());
                self.is_now_of(index, key);
            }
            WindowCall::Undo => {
                if let Some(window) =
                    self.windows.iter_mut().find(|w| w.open && Some(w.root) == from)
                {
                    window.enter();
                    window.replay(&mut self.app, false);
                }
            }
            WindowCall::Standard(standard) => {
                if let Some(window) =
                    self.windows.iter_mut().find(|w| w.open && Some(w.root) == from)
                {
                    window.choose_standard(standard);
                }
            }
            WindowCall::Close(None) => {
                if let Some(window) =
                    self.windows.iter_mut().find(|w| w.open && Some(w.root) == from)
                {
                    window.enter();
                    // The app does so by itself when a recording is played.
                    window.end(&mut self.app);
                }
            }
            WindowCall::Close(Some(id)) => {
                if let Some(window) = self.windows.iter_mut().find(|w| w.open && w.public == id) {
                    window.enter();
                    window.ask_close(&mut self.app);
                }
            }
        }
    }

    /// The drag that windowd carries does `event` over the app's `surface`:
    /// the window there has the drag until it goes elsewhere.
    fn drag_over(&mut self, surface: WindowId, mut event: DragEvent) {
        if let DragEvent::Enter { from, .. } = &mut event
            && let Some(incoming) = from.take()
        {
            // Nothing of an earlier one is left.
            self.drag_ended(DragEnd::Nowhere);
            self.app.drag = Some(AppDrag::brought(incoming));
        }
        let ends = matches!(event, DragEvent::Leave | DragEvent::Drop { .. });
        match event {
            DragEvent::Held(held) => self.held_in_drag(held),
            DragEvent::Picture(place) => self.picture_in_drag(place),
            event => self.drag_at(surface, &event),
        }
        // Another program's drag that comes back is told of anew.
        if ends && !self.app.drags() {
            self.drag_ended(DragEnd::Nowhere);
        }
    }

    /// The drag windowd carries comes to a place on the app's `surface`,
    /// leaves it or is dropped there, as `event` says.
    fn drag_at(&mut self, surface: WindowId, event: &DragEvent) {
        let Some(index) = self.index_showing(surface) else { return };
        let takes = self.windows[index].takes_drag(surface);
        self.recall_drag(|window| takes && window.shows_window(surface));
        if takes {
            self.windows[index].enter();
            self.windows[index].drag_carried(&mut self.app, event);
        } else if matches!(event, DragEvent::Drop { .. }) {
            self.drag_ended(DragEnd::Nowhere);
        } else {
            self.app.platform.set_drop(None);
        }
    }

    /// Takes the drag windowd carries back from the window that has it,
    /// unless `keeps` says that one keeps it: it is over none of the
    /// app's windows until windowd says so.
    fn recall_drag(&mut self, keeps: impl Fn(&WindowHost) -> bool) {
        if self.app.drag.is_none() {
            return;
        }
        for window in self.windows.iter_mut().filter(|window| !keeps(window)) {
            window.enter();
            let given = window.give_drag(&mut self.app);
            if let Some(drag) = self.app.drag.as_mut()
                && given.is_some()
            {
                drag.session = given;
            }
        }
    }

    /// The drag windowd carries ended as `end` says. One of the app's that
    /// was dropped on one of its windows told its source already; any other
    /// tells it, in the window it began in, what another program did with
    /// it, or that nothing was dropped. Another program hears it as what it
    /// brought is let go of.
    pub(super) fn drag_ended(&mut self, end: DragEnd) {
        self.recall_drag(|_| false);
        let Some(AppDrag { from: Whose::Own(from), session: Some(session), .. }) =
            self.app.drag.take()
        else {
            return;
        };
        // With that window closed there is no one to tell.
        if let Some(index) = self.index_showing(from) {
            self.windows[index].enter();
            self.windows[index].carried_away(&mut self.app, session, end);
        }
    }

    /// The person holds the modifiers `held` while windowd carries a drag:
    /// the window that has the drag asks its target again.
    fn held_in_drag(&mut self, held: Modifiers) {
        if let Some(drag) = &mut self.app.drag
            && mem::replace(&mut drag.modifiers, held) != held
        {
            for window in &mut self.windows {
                window.enter();
                window.drag_modifiers(&mut self.app, held);
            }
        }
    }

    /// The picture of another program's drag lies at `place` from the
    /// pointer now.
    fn picture_in_drag(&mut self, place: PicturePlace) {
        let Some(AppDrag { from: Whose::Theirs(incoming), .. }) = &mut self.app.drag else {
            return;
        };
        incoming.picture = place;
        for window in &mut self.windows {
            window.beside_changed(&self.app);
        }
    }

    /// The window with the keyboard hears `key` while windowd carries a
    /// drag of the app's: the window that has the drag asks its target again with the
    /// modifiers now held, and Escape ends the drag, for a window server
    /// that does not itself.
    fn key_in_drag(&mut self, key: dukui_platform::KeyEvent) {
        if key.pressed && key.key == Key::Named(Named::Escape) {
            self.app.platform.end_drag();
            return self.drag_ended(DragEnd::Nowhere);
        }
        self.held_in_drag(key.modifiers);
        if let Some(index) = self.index_hearing(&key) {
            self.handle_at(index, Event::Key(key));
        }
    }

    /// Brings the open window `id` in front of the others, on behalf of
    /// whom `claim` says.
    pub(super) fn bring_forward(&mut self, id: PublicId, claim: Claim) {
        let Some(window) = self.windows.iter().find(|w| w.open && w.public == id) else { return };
        if let Err(error) = self.app.platform.activate(window.id, claim) {
            log::debug(format_args!("the window could not be brought forward: {error}"));
        }
    }

    /// Lets the windows that closed go, with the windows they own, and
    /// rebuilds the views that read whether a window is open.
    pub(super) fn retire_closed(&mut self) {
        loop {
            let open: Vec<PublicId> =
                self.windows.iter().filter(|w| w.open).map(|w| w.public).collect();
            let orphans: Vec<usize> = (0..self.windows.len())
                .filter(|&index| {
                    let window = &self.windows[index];
                    window.open && window.owner.is_some_and(|owner| !open.contains(&owner))
                })
                .collect();
            if orphans.is_empty() {
                break;
            }
            for index in orphans {
                let window = &mut self.windows[index];
                window.enter();
                window.close(&mut self.app);
            }
        }
        let closed: Vec<WindowHost> = self.windows.extract_if(.., |window| !window.open).collect();
        if closed.is_empty() {
            return;
        }
        for mut window in closed {
            self.keep_place(&mut window);
            context::window_gone(window.public);
            if let Some(AppDrag { from: Whose::Own(from), .. }) = &self.app.drag
                && window.shows_window(*from)
            {
                // The drag's source is gone, and what it dragged with it.
                self.app.platform.end_drag();
                self.drag_ended(DragEnd::Nowhere);
            }
            #[cfg(feature = "testing")]
            self.closed.push(window);
        }
        // What they announced as they closed is one of the others' to say.
        for window in &mut self.windows {
            window.enter();
            window.say_announced(&mut self.app);
        }
        self.app.open_windows = self.open_count();
        self.windows_changed();
    }

    /// Reads what the render thread reported, for the window each report
    /// names.
    ///
    /// # Errors
    ///
    /// When the render thread failed.
    fn read_reports(&mut self) -> Result<(), PlatformError> {
        let reports = mem::take(&mut *lock(&self.app.reports));
        for report in reports {
            let window = match &report {
                Report::Gone => {
                    self.connection_ended(&PlatformError::Gone);
                    return Ok(());
                }
                Report::Weighed(weights) => {
                    self.weighed(weights.clone());
                    continue;
                }
                Report::Failed(None, why) => {
                    return Err(PlatformError::Io(io::Error::other(format!(
                        "the render thread failed: {why}"
                    ))));
                }
                Report::Failed(Some(window), _)
                | Report::Settled { window, .. }
                | Report::Wants(window, _)
                | Report::Sent(window, _)
                | Report::Drawn(window, _)
                | Report::Spare(window, _) => *window,
            };
            if let Some(index) = self.index_showing(window) {
                let window = &mut self.windows[index];
                window.enter();
                window.reported(&mut self.app, report);
            }
        }
        Ok(())
    }

    /// Has the windows lay out the pictures that were decoded and draw
    /// the frames of moving pictures that are due, and withdraws the
    /// decodes no window shows any more.
    fn deliver_pictures(&mut self) {
        let pictures = std::rc::Rc::clone(&self.app.shared.pictures);
        let arrived = pictures.arrived();
        for window in &mut self.windows {
            window.pictures_arrived(&arrived, &pictures);
        }
        if pictures.pending() > 0 {
            let windows = &self.windows;
            pictures.withdraw_unless(|serial| windows.iter().any(|w| w.shows_serial(serial)));
        }
    }

    /// Has each hidden window build its changed views again, once a second
    /// at most, when one of them says something of the window, so that its
    /// title, edited mark and progress reach the taskbar (section 7.3).
    fn peek_hidden(&mut self, now: u64) {
        if now.saturating_sub(self.peeked) < nanos(PEEK) || !self.peek_waits() {
            return;
        }
        self.peeked = now;
        let peeked: Vec<InstanceId> =
            self.windows.iter().filter(|window| self.peeks(window)).map(|w| w.root).collect();
        for root in peeked {
            self.app.runtime.peek(root);
        }
    }

    /// Whether a hidden window has a changed view that says something of
    /// the window.
    fn peek_waits(&self) -> bool {
        self.windows.iter().any(|window| self.peeks(window))
    }

    /// Whether `window` is hidden with a changed view that says something
    /// of it.
    fn peeks(&self, window: &WindowHost) -> bool {
        window.open && window.state.suspended && self.app.runtime.peek_wanted(window.root)
    }
}

/// The render thread that draws with `presenter`, and what it reports, each
/// report waking `event_loop`.
///
/// # Errors
///
/// When the thread or its wake-up pipe cannot be made.
pub(super) fn render_with(
    presenter: Box<dyn Presenter>,
    event_loop: &EventLoop,
) -> io::Result<(RenderThread, Arc<Mutex<Vec<Report>>>)> {
    let reports: Arc<Mutex<Vec<Report>>> = Arc::default();
    let (told, waker) = (Arc::clone(&reports), event_loop.waker());
    let tell = move |report| {
        lock(&told).push(report);
        waker.wake();
    };
    Ok((RenderThread::start(presenter, Box::new(tell))?, reports))
}

/// Says in the app's log that a window could not open, if it could not:
/// the app goes on without it.
pub(super) fn or_logged(opened: Result<(), PlatformError>) {
    if let Err(error) = opened {
        log::info(format_args!("a window could not open: {error}"));
    }
}

impl WindowHost {
    /// Puts what the window is to its views, and what it keeps of its
    /// views' arrangement, in place for what it builds or handles next.
    pub(super) fn enter(&self) {
        crate::system::enter_window(self.traits);
        keep::enter(&self.here);
    }

    /// Runs a batch of the app's runtime and shows what it changed of the
    /// window. The app's other windows show their part at the turn's end.
    pub(super) fn run_batch<P: Platform>(&mut self, app: &mut Common<P>) {
        app.run_batch();
        // The batch built views of every window, each in its own class.
        self.enter();
        self.show_view(app);
    }

    /// The person asked to close the window: the app's Close command
    /// decides, as one that asks to save the window's changes does, and
    /// with none the window closes, unless it is a panel that stays on its
    /// screen, as the taskbar does.
    pub(super) fn ask_close<P: Platform>(&mut self, app: &mut Common<P>) {
        if app.past_in(self.root).is_some() {
            // The app's code runs no more.
            return self.close(app);
        }
        if let Some(view) = self.view.clone() {
            let focus = self.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec);
            let reachable = self.reachable_from(app, &view, &focus);
            let close = reachable.into_iter().find(|found| {
                !matches!(found.reached, super::keys::Reached::Own(_))
                    && super::menus::reaches(&found.reached, crate::Standard::Close)
            });
            if let Some(found) = close {
                self.reach(app, &view, found.reached);
                return;
            }
        }
        // A flow with something to lose asks before the window goes.
        if let Some(guard) = self.tree.close_guard() {
            return self.send(app, &[guard]);
        }
        if self.panel.is_none_or(|placed| placed.panel.dismiss) {
            self.close(app);
        }
    }

    /// Takes the window in or out of full screen, as F11 and the View
    /// menu's Full Screen do: through the app's `.full_screen` command
    /// when its view holds one, else on windowd alone.
    pub(super) fn toggle_full_screen<P: Platform>(&mut self, app: &mut Common<P>) {
        if let (Some((_, act)), Some(path)) =
            (self.mods.full_screen.clone(), self.mods.full_screen_at.clone())
        {
            self.send(app, &[(path, act)]);
            return;
        }
        self.set_full_screen(app, !self.full_screen);
    }

    /// Asks windowd to show the window full screen, or not.
    fn set_full_screen<P: Platform>(&mut self, app: &mut Common<P>, full: bool) {
        if full == self.full_screen {
            return;
        }
        match app.platform.set_full_screen(self.id, full) {
            Ok(()) => {
                self.full_screen = full;
                self.sync_window_traits(app);
            }
            Err(error) => log::info(format_args!("full screen could not change: {error}")),
        }
    }

    /// The keyboard on the screen lies over `area` of the window now: what
    /// reads `system::insets()` is built again, and the next layout gives
    /// the content the room that is left.
    pub(super) fn cover<P: Platform>(&mut self, app: &mut Common<P>, area: Area) {
        self.covered = area;
        self.sync_window_traits(app);
        self.run_batch(app);
    }

    /// The person or windowd took the window in or out of full screen:
    /// an app that keeps the state with `.full_screen` is sent its
    /// command, so that its state follows.
    pub(super) fn full_screen_changed<P: Platform>(&mut self, app: &mut Common<P>, full: bool) {
        if full == self.full_screen {
            return;
        }
        self.full_screen = full;
        self.sync_window_traits(app);
        self.full_screen_follows(app);
    }

    /// Sends the app that keeps the window's full screen with
    /// `.full_screen` its command when its state is not the window's, so
    /// that its state follows the window's.
    fn full_screen_follows<P: Platform>(&mut self, app: &mut Common<P>) {
        if let (Some((value, act)), Some(path)) =
            (self.mods.full_screen.clone(), self.mods.full_screen_at.clone())
            && value != self.full_screen
        {
            self.send(app, &[(path, act)]);
        }
    }

    /// Tells windowd what the window's view now says of the window
    /// (section 7.3): its title, whether it has changes not saved, where it
    /// lies if it is a panel of the desktop's, and whether the app keeps it
    /// full screen. Of two panes that each say
    /// it, the one with the focus is heard, so it is told again when the
    /// focus moves too. The `first` time follows how the window opened.
    pub(super) fn apply_mods<P: Platform>(&mut self, app: &mut Common<P>, first: bool) {
        let Some(view) = &self.view else { return };
        let mods = window_mods(view, self.tree.focus());
        let retitle = mods.title != self.mods.title;
        let progressed = mods.progress != self.mods.progress;
        let hints = Hints { edited: mods.edited, opens: mods.title_opens, ..self.hints };
        let full = mods.full_screen.as_ref().map(|(full, _)| *full);
        self.mods = mods;
        self.tell_title_and_hints(app, retitle, hints);
        if progressed {
            taskbar::said(app.platform.set_progress(self.id, self.mods.progress));
        }
        self.tell_place(app);
        self.tell_manner(app);
        let Some(full) = full else { return };
        if first {
            // The window opened as its kind has it, a game's full screen:
            // the app's state follows, as when the person changes it.
            self.full_screen_follows(app);
        } else {
            self.set_full_screen(app, full);
        }
    }

    /// Tells windowd the window's title and hints, if they changed.
    fn tell_title_and_hints<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        retitle: bool,
        hints: Hints,
    ) {
        if retitle {
            self.retitle(app);
        }
        if hints != self.hints {
            match app.platform.set_hints(self.id, hints) {
                Ok(()) | Err(PlatformError::Lacks(_)) => {}
                Err(error) => log::info(format_args!("windowd could not be told: {error}")),
            }
            self.hints = hints;
        }
    }

    /// The text size changed, or the room: windowd is told the limits in the
    /// points they now are. A window windowd has yet to size, as one that
    /// opened before the look came, takes its first size anew.
    pub(super) fn size_again<P: Platform>(&mut self, app: &mut Common<P>) {
        let limits = self.limits_now();
        if limits != Limits::default()
            && let Err(error) = app.platform.set_limits(self.id, limits)
        {
            log::info(format_args!("the window's limits could not be told: {error}"));
        }
        self.take_first_size(app);
    }

    /// Gives the window, which windowd has yet to size, the size that it
    /// opens at.
    pub(super) fn take_first_size<P: Platform>(&mut self, app: &mut Common<P>) {
        let text_size = self.tree.env().text_size;
        if !self.configured {
            self.size = self.sizes.first(text_size, app.platform.window_most());
            self.unfilled = self.size;
        }
    }

    /// Lays out the pictures that were decoded, `arrived`, wherever the
    /// window shows them, and draws again the moving pictures whose next
    /// frame is due.
    fn pictures_arrived(&mut self, arrived: &[u64], pictures: &crate::image::Pictures) {
        if !self.open {
            return;
        }
        for &serial in arrived {
            self.tree.relayout_serial(serial);
        }
        for serial in pictures.frames_due(self.tree.time()) {
            self.tree.repaint_serial(serial);
        }
    }

    /// Whether the window shows the element whose widget's serial is
    /// `serial`.
    fn shows_serial(&self, serial: u64) -> bool {
        self.open && self.tree.path_of_serial(serial).is_some()
    }
}

/// What windowd is told of a window of `spec` as it opens.
pub(super) fn hints_of(spec: &WindowSpec) -> Hints {
    Hints {
        private: spec.private,
        edited: false,
        opens: false,
        glass: spec.extend_glass,
        kind: match spec.kind {
            WindowKind::Normal => HintKind::Normal,
            WindowKind::Utility => HintKind::Utility,
            WindowKind::Document => HintKind::Document,
            WindowKind::Game => HintKind::Game,
        },
    }
}

/// The platform's window an event is for, if it names one.
fn window_of(event: &Event) -> Option<WindowId> {
    match event {
        Event::Configure { window, .. }
        | Event::Room { window, .. }
        | Event::TitlePressed { window, .. }
        | Event::Covered { window, .. }
        | Event::Placed { window, .. }
        | Event::Dismissed { window }
        | Event::Focus { window, .. }
        | Event::TextInput { window, .. }
        | Event::Timing { window, .. }
        | Event::Presented { window, .. }
        | Event::Discarded { window, .. }
        | Event::TreeWanted { window, .. }
        | Event::Act { window, .. }
        | Event::Exported { window, .. }
        | Event::Drag { window, .. }
        | Event::Tabs { window, .. }
        | Event::PointerHold { window, .. } => Some(*window),
        Event::Close(window)
        | Event::Free(window)
        | Event::NewTab(window)
        | Event::AboutToShow(window)
        | Event::ShowCanceled(window) => Some(*window),
        Event::Pointer(pointer) => Some(pointer.window),
        Event::Motion(motion) => Some(motion.window),
        Event::Key(key) => Some(key.window),
        Event::Connected
        | Event::Look(_)
        | Event::KeyPrints(_)
        | Event::Clipboard(_)
        | Event::Shortcut(_)
        | Event::Permission(_)
        | Event::DragEnded(_)
        | Event::SigningOut { .. }
        | Event::SignOutCanceled { .. }
        | Event::Updated { .. }
        | Event::Verified { .. }
        | Event::Capture { .. }
        | Event::Pane { .. }
        | Event::ColorPicked { .. }
        | Event::Power { .. }
        | Event::Sleep
        | Event::Wake
        | Event::ScreensChanged
        | Event::Shell(_) => None,
    }
}

/// Nanoseconds of `time`, as many as a `u64` holds.
pub(super) fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// How many points of a window `height` points high `area` covers at its foot.
/// An area that does not reach the foot covers none of it: a keyboard that
/// floats hides what the person can move it off.
pub(super) fn covered_at_foot(area: Area, height: u32) -> u32 {
    let top = u32::try_from(area.y).unwrap_or_default();
    let reaches = area.width > 0 && top.saturating_add(area.height) >= height;
    if reaches && area.height > 0 { height.saturating_sub(top) } else { 0 }
}
