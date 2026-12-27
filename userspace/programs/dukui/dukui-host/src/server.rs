// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server of a stage: its windows, which of them has the
//! keyboard, and what each side is still to be told.
//!
//! It does what windowd does with the windows of one app on one screen, by
//! the same rules, and no more: there is no other program, no taskbar and
//! no snapping. `place` says where each window lies, `pointer` what the
//! pointer does. Nothing here draws: [`crate::paint`] reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::mem;
use std::time::Duration;

use dukui_platform::keys::{PRINTING, us_latin};
use dukui_platform::present::stride_of;
use dukui_platform::{
    Claim, Commit, CursorShape, Event, FrameState, FrameTiming, Hints, Key, KeyEvent, KeyPrints,
    Limits, Look, Offer, Placement, PlatformError, Role, Scheme, Size, TextInputState, Waker,
    WindowId, WindowOptions, WindowState,
};
use window_frame::{Bar, Colour, Margins, Rect, Shape, Theme, Zoom, theme};

use crate::desk::{Cursor, Dress, Field, Input, News, Placed, Room};
use crate::region::Region;
use pointer::Pointer;
use told::Told;

mod place;
mod pointer;
mod told;

/// How long a frame shows unless whoever shows the stage says otherwise.
const REFRESH: Duration = Duration::from_nanos(16_666_667);

/// How long before a refresh a frame is to be ready.
const LEAD: Duration = Duration::from_millis(2);

/// The size of the picture until its first is told: that of a preview
/// without a window to be seen in.
const ROOM: Size = Size { width: 1280, height: 800 };

/// The largest side of a picture in pixels.
pub(crate) const ROOM_MOST: u32 = 8192;

/// How much of what the app says waits to be heard at most. Whoever shows
/// the stage takes it at each turn, and one that is held up for longer hears
/// how all of it is now, but not of each link.
const NEWS_MOST: usize = 4096;

/// The last frame an app drew of a window.
pub(crate) struct Content {
    /// Its size in pixels.
    pub size: (u32, u32),
    /// Its rows, [`stride_of`] its width long.
    pub pixels: Vec<u8>,
    /// What changed since it was painted.
    pub changed: Region,
    /// The number of a frame that was not painted yet.
    waiting: Option<u64>,
}

impl Content {
    /// The rectangle of all its pixels.
    pub fn all(&self) -> Rect {
        let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        Rect::new(0, 0, side(self.size.0), side(self.size.1))
    }
}

/// A window of the app's.
pub(crate) struct Window {
    pub role: Role,
    pub title: String,
    /// The icon of the system's set it has in place of the app's own.
    pub icon: Option<String>,
    pub hints: Hints,
    pub limits: Limits,
    pub above: bool,
    /// The size of its surface in points, as it was last configured.
    pub size: Size,
    /// The size the app opened it with.
    opened: Size,
    /// The size the app last asked for, whatever the person or the room
    /// made of it.
    asked: Size,
    /// The corner of its frame in points, or of a popup from its parent's
    /// surface.
    pub at: (i32, i32),
    /// How it lies. A popup is [`Shape::Attached`].
    pub shape: Shape,
    /// Where it was before it filled the room.
    before: Option<((i32, i32), Size)>,
    /// It is the first window of a stage with no dress, and fills it
    /// without being told that it is in full screen.
    bare: bool,
    pub minimized: bool,
    /// The person put it where it is.
    moved: bool,
    resizing: bool,
    cursor: CursorShape,
    field: Option<TextInputState>,
    /// The state it was last told, and whether it was told any.
    told: WindowState,
    configured: bool,
    pub content: Option<Content>,
}

impl Window {
    /// Whether it is a menu, or anything else placed against another.
    pub fn popup(&self) -> bool {
        matches!(self.role, Role::Popup { .. })
    }

    /// The window it is placed against or a dialog of.
    pub fn parent(&self) -> Option<WindowId> {
        match self.role {
            Role::Popup { parent, .. } | Role::Dialog { parent, .. } => Some(parent),
            Role::Toplevel | Role::Panel(_) => None,
        }
    }

    /// Whether it is a modal dialog, which is fastened to its parent.
    pub fn modal(&self) -> bool {
        matches!(self.role, Role::Dialog { modal: true, .. })
    }

    fn grabs(&self) -> bool {
        matches!(self.role, Role::Popup { grab: true, .. })
    }
}

/// What the frames are drawn in.
pub(crate) struct Dressing {
    /// The theme in points.
    pub theme: Theme,
    /// The theme in the picture's pixels.
    pub themed: Theme,
    pub scheme: Scheme,
}

impl Dressing {
    fn of(look: &Look, zoom: Zoom) -> Dressing {
        let source = theme::Source::built_in();
        let scheme = match look.scheme {
            Scheme::Dark => theme::Scheme::Dark,
            Scheme::Light => theme::Scheme::Light,
            Scheme::HighContrast => theme::Scheme::HighContrast,
        };
        let [red, green, blue] = look.window_color.rgb;
        let chosen = theme::Chosen {
            scheme,
            colour: Colour { red, green, blue, cover: u8::MAX },
            intensity: look.window_color.intensity,
            glass: !look.reduce_transparency,
        };
        let theme = source.theme(chosen);
        Dressing { theme, themed: theme.zoomed(zoom), scheme: look.scheme }
    }
}

/// What is to be woken now that the lock is free.
pub(crate) struct Rings {
    /// The app's threads.
    pub wakers: [Option<Waker>; 2],
    /// Whoever holds the desk.
    pub desk: bool,
}

/// The window server.
pub(crate) struct Server {
    dress: Dress,
    room: Size,
    /// The largest room there can be, where it is made as large as the
    /// app's windows need.
    most: Option<Size>,
    zoom: Zoom,
    look: Look,
    pub dressing: Dressing,
    pub windows: BTreeMap<WindowId, Window>,
    /// The windows with a frame, from back to front.
    order: Vec<WindowId>,
    main: Option<WindowId>,
    /// The size the first window is shown in, if not the app's own.
    sized: Option<Size>,
    /// The window the person last worked in.
    front: Option<WindowId>,
    next: u32,
    /// The picture has the keyboard, and can be seen.
    focused: bool,
    seen: bool,
    refresh: Duration,
    /// The window with the keyboard.
    keys: Option<WindowId>,
    /// What the keys pressed so far print, by their codes.
    prints: KeyPrints,
    pointer: Pointer,
    reading: bool,
    /// What the UI thread, the render thread and the desk are to hear.
    events: Told,
    presented: Vec<Event>,
    news: Vec<News>,
    /// The windows of whose trees something found no room among the news.
    torn: BTreeSet<WindowId>,
    /// The picture is to be painted again.
    stale: bool,
    app: Option<Waker>,
    frames: Option<Waker>,
    /// The desk was told that there is news, and has not taken it, and that
    /// the picture is another, and has not painted it. Each is told once by
    /// itself: whoever takes the news and paints a moment later, at their
    /// screen's next refresh, is not told of the picture again.
    news_told: bool,
    stale_told: bool,
    /// What the desk was last told of what it is told of once it differs.
    said_main: Option<News>,
    said_windows: Vec<Placed>,
    said_field: Option<Field>,
    said_cursor: Cursor,
    placement_changed: bool,
}

impl Server {
    pub fn new(dress: Dress, look: Look) -> Server {
        let zoom = Zoom::ONE;
        let mut events = Told::default();
        events.push(Event::Look(look.clone()));
        Server {
            dress,
            room: ROOM,
            most: None,
            zoom,
            dressing: Dressing::of(&look, zoom),
            look,
            windows: BTreeMap::new(),
            order: Vec::new(),
            main: None,
            sized: None,
            front: None,
            next: 1,
            focused: true,
            seen: true,
            refresh: REFRESH,
            keys: None,
            prints: KeyPrints::new(),
            pointer: Pointer::default(),
            reading: false,
            events,
            presented: Vec::new(),
            news: Vec::new(),
            torn: BTreeSet::new(),
            stale: true,
            app: None,
            frames: None,
            news_told: false,
            stale_told: false,
            said_main: None,
            said_windows: Vec::new(),
            said_field: None,
            said_cursor: Cursor::Shape(CursorShape::Default),
            placement_changed: false,
        }
    }

    pub fn wake_app_with(&mut self, waker: Waker) {
        self.app = Some(waker);
    }

    pub fn wake_frames_with(&mut self, waker: Waker) {
        self.frames = Some(waker);
    }

    /// Who is to be woken for what came since this was last asked.
    pub fn rings(&mut self) -> Rings {
        self.say_what_changed();
        let news = !self.news.is_empty() && !self.news_told;
        let stale = self.stale && !self.stale_told;
        self.news_told |= news;
        self.stale_told |= stale;
        Rings {
            wakers: [
                self.app.clone().filter(|_| !self.events.is_empty()),
                self.frames.clone().filter(|_| !self.presented.is_empty()),
            ],
            desk: news || stale,
        }
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        self.events.take()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn take_presented(&mut self) -> Vec<Event> {
        mem::take(&mut self.presented)
    }

    pub fn has_presented(&self) -> bool {
        !self.presented.is_empty()
    }

    pub fn take_news(&mut self) -> Vec<News> {
        self.say_what_changed();
        self.news_told = false;
        // There is room again for all of a tree that had none.
        let asks = |window: &WindowId| Event::TreeWanted { window: *window, wanted: true };
        self.events.extend(self.torn.iter().map(asks));
        mem::take(&mut self.news)
    }

    /// Whether the picture is another than was last painted. The painter
    /// asks, and paints it.
    pub fn take_stale(&mut self) -> bool {
        self.stale_told = false;
        mem::take(&mut self.stale)
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    pub fn dress(&self) -> Dress {
        self.dress
    }

    /// The size of the room in pixels.
    pub fn room_pixels(&self) -> (i32, i32) {
        let room = self.zoom.rect(self.room_rect());
        (room.w, room.h)
    }

    /// The size, in points, no menu is larger than: the room's, once the
    /// app's first window made it one.
    pub fn screen(&self) -> Option<Size> {
        self.main.map(|_| self.room)
    }

    /// The size, in points, no window is larger than as it opens: that of
    /// the largest room. Where nobody makes the room larger, the app's first
    /// window still makes it: who shows the picture hears of its size
    /// ([`News::Main`]).
    pub fn window_most(&self) -> Option<Size> {
        self.most.or_else(|| self.screen())
    }

    /// Says what is only of use as it is now, in the place of what was said
    /// of the same before.
    fn say(&mut self, news: News) {
        let of = mem::discriminant(&news);
        self.news.retain(|said| mem::discriminant(said) != of);
        self.news.push(news);
    }

    /// Says what adds to what was said before, if there is room for it.
    fn say_more(&mut self, news: News) -> bool {
        let room = self.news.len() < NEWS_MOST;
        if room {
            self.news.push(news);
        }
        room
    }

    /// Something of the picture is another: where a window lies, or what
    /// its frame shows.
    fn moved(&mut self) {
        (self.stale, self.placement_changed) = (true, true);
    }

    pub fn window(&self, id: WindowId) -> Result<&Window, PlatformError> {
        self.windows.get(&id).ok_or(PlatformError::NoWindow(id))
    }

    /// The window that `id` is placed against or a dialog of, while that is
    /// open: an app may close it first.
    fn holder(&self, id: WindowId) -> Option<WindowId> {
        let parent = self.windows.get(&id)?.parent()?;
        self.windows.contains_key(&parent).then_some(parent)
    }

    fn window_mut(&mut self, id: WindowId) -> Result<&mut Window, PlatformError> {
        self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))
    }

    /// As [`Server::window_mut`], for what only a window of its own has.
    fn framed_mut(&mut self, id: WindowId) -> Result<&mut Window, PlatformError> {
        let window = self.window_mut(id)?;
        if window.popup() { Err(refused("a popup is no window of its own")) } else { Ok(window) }
    }

    // What the app asks.

    /// Opens a window as `options` ask.
    pub fn open(&mut self, options: &WindowOptions) -> Result<WindowId, PlatformError> {
        self.check(options.role)?;
        let id = WindowId(self.next);
        self.next += 1;
        let first = matches!(options.role, Role::Toplevel) && self.main.is_none();
        let bare = first && self.dress == Dress::Bare;
        let modal = matches!(options.role, Role::Dialog { modal: true, .. });
        let popup = matches!(options.role, Role::Popup { .. });
        let shape = match () {
            () if bare => Shape::Full,
            () if modal || popup => Shape::Attached,
            () => Shape::Normal,
        };
        let asked = self.sized.filter(|_| first).unwrap_or(options.size);
        let asked = options.limits.fit(asked);
        let size = if bare { self.room } else { asked };
        let window = Window {
            role: options.role,
            title: options.title.clone(),
            icon: None,
            hints: options.hints,
            limits: options.limits,
            above: options.above,
            size,
            opened: options.size,
            asked,
            at: (0, 0),
            shape,
            before: None,
            bare,
            minimized: false,
            moved: false,
            resizing: false,
            cursor: CursorShape::default(),
            field: None,
            told: WindowState::default(),
            configured: false,
            content: None,
        };
        self.windows.insert(id, window);
        self.events.push(Event::Timing { window: id, timing: self.timing() });
        if self.reading {
            self.events.push(Event::TreeWanted { window: id, wanted: true });
        }
        if let Role::Popup { placement, .. } = options.role {
            self.place_popup(id, &placement);
        } else {
            if first {
                self.main = Some(id);
            }
            self.fit_in(id);
            let behind = options.claim == Some(Claim::Nobody) && self.active().is_some();
            self.order.insert(if behind { 0 } else { self.order.len() }, id);
            if !behind {
                self.front = Some(id);
            }
            self.sort();
            self.configure(id);
        }
        self.refocus();
        self.moved();
        Ok(id)
    }

    /// Refuses a role windowd refuses.
    fn check(&self, role: Role) -> Result<(), PlatformError> {
        match role {
            Role::Toplevel => Ok(()),
            Role::Panel(_) => Err(PlatformError::Lacks("the desktop's panels")),
            Role::Dialog { parent, .. } if self.window(parent)?.popup() => {
                Err(refused("a dialog's parent is no window of its own"))
            }
            Role::Popup { parent, grab: true, .. }
                if self.window(parent)?.popup() && !self.window(parent)?.grabs() =>
            {
                Err(refused("a popup that grabs is placed against one that does not"))
            }
            Role::Dialog { parent, .. } | Role::Popup { parent, .. } => {
                self.window(parent).map(|_| ())
            }
        }
    }

    pub fn close(&mut self, id: WindowId) {
        if self.windows.remove(&id).is_none() {
            return;
        }
        self.order.retain(|window| *window != id);
        self.torn.remove(&id);
        self.pointer_lost(id);
        if self.main == Some(id) {
            // The next that is left stands for the app.
            let next = self.order.iter().find(|window| {
                self.windows.get(window).is_some_and(|window| matches!(window.role, Role::Toplevel))
            });
            self.main = next.copied();
        }
        self.keys = self.keys.filter(|keys| *keys != id);
        self.front = self.front.filter(|front| *front != id);
        self.stand();
        self.refocus();
        self.moved();
        self.hover();
    }

    /// Gives the window the icon `icon` of the system's set.
    pub fn set_icon(&mut self, id: WindowId, icon: &str) -> Result<(), PlatformError> {
        self.framed_mut(id)?.icon = Some(icon.to_owned());
        self.moved();
        Ok(())
    }

    pub fn set_title(&mut self, id: WindowId, title: &str) -> Result<(), PlatformError> {
        title.clone_into(&mut self.window_mut(id)?.title);
        self.moved();
        Ok(())
    }

    pub fn resize(&mut self, id: WindowId, size: Size) -> Result<(), PlatformError> {
        let window = self.framed_mut(id)?;
        let size = window.limits.fit(size);
        window.asked = size;
        self.give(id, self.within_room(id, size))
    }

    /// Makes the window `size`, which its limits allow.
    fn give(&mut self, id: WindowId, size: Size) -> Result<(), PlatformError> {
        let window = self.framed_mut(id)?;
        match &mut window.before {
            // A window that fills the room is that size once it does not.
            Some((_, before)) => *before = size,
            None if window.bare => {}
            None => window.size = size,
        }
        if !self.windows[&id].moved {
            self.put(id);
        }
        self.configure(id);
        self.moved();
        Ok(())
    }

    pub fn reposition(&mut self, id: WindowId, placement: &Placement) -> Result<(), PlatformError> {
        let Role::Popup { placement: placed, .. } = &mut self.window_mut(id)?.role else {
            return Err(refused("only a popup is placed"));
        };
        *placed = *placement;
        self.place_popup(id, placement);
        self.moved();
        Ok(())
    }

    pub fn set_limits(&mut self, id: WindowId, limits: Limits) -> Result<(), PlatformError> {
        let window = self.framed_mut(id)?;
        window.limits = limits;
        window.asked = limits.fit(window.asked);
        let within = limits.fit(window.size);
        let changes = window.before.is_none() && !window.bare && within != window.size;
        self.placement_changed = true;
        if changes { self.give(id, within) } else { Ok(()) }
    }

    pub fn set_above(&mut self, id: WindowId, above: bool) -> Result<(), PlatformError> {
        self.framed_mut(id)?.above = above;
        self.sort();
        self.tell_states();
        self.moved();
        Ok(())
    }

    pub fn set_hints(&mut self, id: WindowId, hints: Hints) -> Result<(), PlatformError> {
        self.framed_mut(id)?.hints = hints;
        self.moved();
        Ok(())
    }

    pub fn set_full_screen(&mut self, id: WindowId, full: bool) -> Result<(), PlatformError> {
        let shape = if full { Shape::Full } else { Shape::Normal };
        if self.framed_mut(id)?.shape == Shape::Attached {
            return Err(refused("a modal dialog fills no screen"));
        }
        self.fill(id, shape);
        Ok(())
    }

    /// Has the window fill the room as `shape` does, or be where it was
    /// before for [`Shape::Normal`].
    fn fill(&mut self, id: WindowId, shape: Shape) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        if window.bare || window.shape == shape {
            return;
        }
        let before = window.before.take();
        window.shape = shape;
        if shape == Shape::Normal {
            if let Some((at, size)) = before {
                (window.at, window.size) = (at, size);
            }
        } else {
            window.before = before.or(Some((window.at, window.size)));
            self.stretch(id);
        }
        self.stand();
        self.configure(id);
        self.moved();
    }

    /// Gives a window that fills the room the room's size.
    fn stretch(&mut self, id: WindowId) {
        let (theme, room) = (&self.dressing.theme, self.room);
        let Some(window) = self.windows.get_mut(&id) else { return };
        if window.shape.framed() && window.shape != Shape::Maximized {
            return;
        }
        let margins = Margins::of(theme, window.shape, Bar::Full);
        window.at = (0, 0);
        window.size = size_of(margins.within(pair(room)));
    }

    /// Brings the window forward for whom `claim` says.
    pub fn activate(&mut self, id: WindowId, claim: &Claim) -> Result<(), PlatformError> {
        self.framed_mut(id)?;
        if *claim != Claim::Nobody {
            self.raise(id);
        }
        Ok(())
    }

    pub fn set_cursor(&mut self, id: WindowId, shape: CursorShape) -> Result<(), PlatformError> {
        self.window_mut(id)?.cursor = shape;
        Ok(())
    }

    pub fn set_field(
        &mut self,
        id: WindowId,
        field: Option<&TextInputState>,
    ) -> Result<(), PlatformError> {
        self.window_mut(id)?.field = field.cloned();
        Ok(())
    }

    pub fn access(
        &mut self,
        id: WindowId,
        update: accesskit::TreeUpdate,
    ) -> Result<(), PlatformError> {
        self.window(id)?;
        let whole = update.tree.is_some();
        // What changed in a tree is of no use to one that has not all of it.
        if !self.reading || (!whole && self.torn.contains(&id)) {
            return Ok(());
        }
        if !self.say_more(News::Tree { window: id, update }) {
            self.torn.insert(id);
        } else if whole {
            self.torn.remove(&id);
        }
        Ok(())
    }

    pub fn copied(&mut self, offer: Offer) {
        self.events.push(Event::Clipboard(offer.kinds()));
        self.say(News::Copied(offer));
    }

    pub fn open_link(&mut self, url: &str) {
        self.say_more(News::Link(url.to_owned()));
    }

    // Frames.

    /// Whether a new frame of the window may be drawn: the last was
    /// painted.
    pub fn free(&self, id: WindowId) -> Result<bool, PlatformError> {
        let content = &self.window(id)?.content;
        Ok(content.as_ref().is_none_or(|content| content.waiting.is_none()))
    }

    /// Takes a frame of `size` pixels, whose rows are `pixels`, in place of
    /// the one there is.
    pub fn commit(
        &mut self,
        id: WindowId,
        size: (u32, u32),
        pixels: &[u8],
        commit: &Commit<'_>,
    ) -> Result<(), PlatformError> {
        let window = self.window_mut(id)?;
        let opened = window.content.is_none();
        let had = window.content.take().filter(|content| content.size == size);
        let same = had.is_some();
        let mut content = had.unwrap_or_else(|| Content {
            size,
            pixels: vec![0; pixels.len()],
            changed: Region::default(),
            waiting: None,
        });
        let stride = stride_of(size.0);
        let all = content.all();
        if !same || commit.damage.is_empty() {
            content.pixels.copy_from_slice(pixels);
            content.changed.add(all);
        } else {
            for part in commit.damage {
                let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
                let part = Rect::new(
                    side(part.x),
                    side(part.y),
                    side(part.width.min(size.0)),
                    side(part.height.min(size.1)),
                );
                let part = part.shared(&all);
                let rows = part.y as usize * stride..part.bottom().max(0) as usize * stride;
                content.pixels[rows.clone()].copy_from_slice(&pixels[rows]);
                content.changed.add(part);
            }
        }
        let before = content.waiting.replace(commit.number);
        window.content = Some(content);
        if let Some(frame) = before {
            self.presented.push(Event::Discarded { window: id, frame });
        }
        if opened || !same {
            self.moved();
            self.hover();
        }
        self.stale = true;
        Ok(())
    }

    /// The picture was painted at `time`: every frame that waited shows.
    pub fn painted(&mut self, time: Duration) {
        let refresh = Some(self.refresh);
        for (&window, held) in &mut self.windows {
            let Some(content) = &mut held.content else { continue };
            content.changed = Region::default();
            if let Some(frame) = content.waiting.take() {
                self.presented.push(Event::Presented { window, frame, time, refresh });
                self.presented.push(Event::Free(window));
            }
        }
    }

    fn timing(&self) -> FrameTiming {
        FrameTiming { refresh: Some(self.refresh), lead: LEAD, variable: false, screen: None }
    }

    // What the person does.

    pub fn input(&mut self, input: Input) {
        match input {
            Input::Room(room) => self.set_room(room),
            Input::Most(most) => {
                // A window with no dress has the size the app gave it.
                self.most = (self.dress == Dress::Dukovo).then_some(most);
                self.stand();
                self.moved();
            }
            Input::Size(size) => {
                self.sized = size;
                if let Some((main, own)) =
                    self.main.and_then(|main| Some((main, self.windows.get(&main)?.opened)))
                {
                    // The first window is a window of its own.
                    let _ = self.resize(main, size.unwrap_or(own));
                }
            }
            Input::Pointer { kind, x, y, modifiers } => self.point(kind, (x, y), modifiers),
            Input::Key(key) => {
                if let Some(window) = self.keys {
                    self.learn_print(&key);
                    self.events.push(Event::Key(KeyEvent { window, time: now(), ..key }));
                }
            }
            Input::Text(event) => {
                if let Some(window) = self.keys {
                    self.events.push(Event::TextInput { window, event });
                }
            }
            Input::Focus(focused) => {
                self.focused = focused;
                self.refocus();
                self.moved();
            }
            Input::Seen(seen) => {
                self.seen = seen;
                self.tell_states();
            }
            Input::Refresh(refresh) => {
                self.refresh = refresh.max(Duration::from_millis(1));
                let timing = self.timing();
                let windows: Vec<WindowId> = self.windows.keys().copied().collect();
                self.events
                    .extend(windows.into_iter().map(|window| Event::Timing { window, timing }));
            }
            Input::Look(look) => {
                self.dressing = Dressing::of(&look, self.zoom);
                self.events.push(Event::Look((*look).clone()));
                self.look = *look;
                self.moved();
            }
            Input::Clipboard(offer) => self.events.push(Event::Clipboard(offer.kinds())),
            Input::Read(wanted) => {
                self.reading = wanted;
                self.torn.clear();
                let windows: Vec<WindowId> = self.windows.keys().copied().collect();
                let wanting = |window| Event::TreeWanted { window, wanted };
                self.events.extend(windows.into_iter().map(wanting));
            }
            Input::Act { window, request } => {
                if self.windows.contains_key(&window) {
                    self.events.push(Event::Act { window, request });
                }
            }
            Input::Close => self.events.extend(self.main.map(Event::Close)),
        }
    }

    fn set_room(&mut self, room: Room) {
        let zoom = Zoom::nearest(room.scale);
        let points = |pixels: u32| {
            let points = f64::from(pixels.clamp(1, ROOM_MOST)) / zoom.number();
            (points.floor() as u32).max(1)
        };
        let size = Size { width: points(room.width), height: points(room.height) };
        let scaled = zoom != self.zoom;
        if !scaled && size == self.room {
            return;
        }
        (self.room, self.zoom) = (size, zoom);
        if scaled {
            self.dressing = Dressing::of(&self.look, zoom);
        }
        for id in self.order.clone() {
            let window = &self.windows[&id];
            let (fills, had) = (window.bare || window.before.is_some(), window.size);
            if window.bare {
                self.windows.entry(id).and_modify(|window| window.size = size);
            } else if fills {
                self.stretch(id);
            } else if window.moved {
                self.keep(id);
            } else {
                self.fit_in(id);
            }
            if fills || scaled || self.windows[&id].size != had {
                self.configure(id);
            }
        }
        let popups: Vec<(WindowId, Placement)> = self
            .windows
            .iter()
            .filter_map(|(id, window)| match window.role {
                Role::Popup { placement, .. } => Some((*id, placement)),
                _ => None,
            })
            .collect();
        for (id, placement) in popups {
            self.place_popup(id, &placement);
            if scaled {
                self.configure(id);
            }
        }
        self.moved();
    }

    // The keyboard.

    /// The window the person works in, if one shows: the one they last did,
    /// or a modal dialog that keeps them from it.
    fn active(&self) -> Option<WindowId> {
        let shows = |id: &WindowId| self.windows.contains_key(id) && !self.hidden(*id);
        let mut at = self
            .front
            .filter(shows)
            .or_else(|| self.order.iter().rev().copied().find(|id| shows(id)))?;
        let dialog = |of: WindowId| {
            let of = Some(of);
            self.order.iter().rev().copied().find(|id| {
                let window = &self.windows[id];
                window.modal() && window.parent() == of
            })
        };
        while let Some(next) = dialog(at) {
            at = next;
        }
        Some(at)
    }

    /// Tells the app what the key of `key` prints, when that is news: no
    /// system gives a program its whole layout, so each key says it as it is
    /// pressed, before the app hears of the press. A key not yet pressed has
    /// the label of a US keyboard's.
    fn learn_print(&mut self, key: &KeyEvent) {
        let Key::Character(typed) = &key.key else { return };
        let mut letters = typed.chars().flat_map(char::to_lowercase);
        let (Some(print), None) = (letters.next(), letters.next()) else { return };
        // With Shift a key types its other sign, but a letter its capital.
        let other = key.modifiers.alt_graph || (key.modifiers.shift && !print.is_alphabetic());
        if !key.pressed || other || !PRINTING.iter().any(|codes| codes.contains(&key.code)) {
            return;
        }
        let known = self.prints.get(&key.code).copied().or_else(|| us_latin(key.code));
        if known != Some(print) {
            self.prints.insert(key.code, print);
            self.events.push(Event::KeyPrints(self.prints.clone()));
        }
    }

    /// The window that is to have the keyboard.
    fn keyboard(&self) -> Option<WindowId> {
        if !self.focused {
            return None;
        }
        let grabbing = self.windows.iter().rev().find(|(_, window)| window.grabs());
        grabbing.map(|(id, _)| *id).or_else(|| self.active())
    }

    /// Gives the keyboard to the window that is to have it, and tells each
    /// window that is another now.
    fn refocus(&mut self) {
        let keys = self.keyboard();
        if keys != self.keys {
            if let Some(window) = self.keys {
                self.events.push(Event::Focus { window, focused: false });
            }
            if let Some(window) = keys {
                self.events.push(Event::Focus { window, focused: true });
            }
            self.keys = keys;
            self.moved();
        }
        self.tell_states();
    }

    /// Whether the person works in the window: it has the keyboard, or a
    /// menu or a modal dialog of its does.
    pub fn is_active(&self, id: WindowId) -> bool {
        let mut at = self.keys;
        while let Some(window) = at {
            if window == id {
                return true;
            }
            let held = &self.windows[&window];
            at = self.holder(window).filter(|_| held.popup() || held.modal());
        }
        false
    }

    fn state(&self, id: WindowId, window: &Window) -> WindowState {
        WindowState {
            active: self.is_active(id),
            maximized: window.shape == Shape::Maximized,
            fullscreen: window.shape == Shape::Full && !window.bare,
            tiled: false,
            suspended: !self.seen || self.hidden(id),
            resizing: window.resizing,
            above: window.above,
            // The frame draws every title bar whole, above the window.
            frame: FrameState::default(),
        }
    }

    /// Whether the window, or the one it belongs to, is minimized.
    fn hidden(&self, id: WindowId) -> bool {
        let mut at = Some(id);
        while let Some(window) = at.and_then(|id| self.windows.get(&id)) {
            if window.minimized {
                return true;
            }
            at = window.parent();
        }
        false
    }

    /// Tells the window its size, its state and its scale.
    fn configure(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id) else { return };
        let (size, state) = (Some(window.size), self.state(id, window));
        let scale = self.zoom.number();
        self.events.push(Event::Configure { window: id, size, state, scale, serial: None });
        self.windows.entry(id).and_modify(|window| {
            (window.told, window.configured) = (state, true);
        });
    }

    /// Tells each window of its own whose state is another than it was told.
    fn tell_states(&mut self) {
        for id in self.order.clone() {
            let window = &self.windows[&id];
            if self.state(id, window) != window.told {
                self.configure(id);
            }
        }
    }

    // What the desk is told once it differs.

    fn say_what_changed(&mut self) {
        let field = self.field();
        if field != self.said_field {
            self.said_field.clone_from(&field);
            self.say(News::Field(field));
        }
        let cursor = self.pointer_shape();
        if cursor != self.said_cursor {
            self.said_cursor = cursor;
            self.say(News::Cursor(cursor));
        }
        if !mem::take(&mut self.placement_changed) {
            return;
        }
        let main = self.main_news();
        if main != self.said_main {
            self.say(main.clone().unwrap_or(News::Empty));
            self.said_main = main;
        }
        let windows = self.placed();
        if windows != self.said_windows {
            self.said_windows.clone_from(&windows);
            self.say(News::Windows(windows));
        }
    }

    /// The field with the keyboard.
    fn field(&self) -> Option<Field> {
        let id = self.keys?;
        let state = self.windows[&id].field.clone()?;
        let caret = state.caret;
        let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        let caret = Rect::new(side(caret.x), side(caret.y), side(caret.width), side(caret.height));
        let surface = self.surface(id);
        let caret = place::area(self.zoom.rect(caret).moved(surface.x, surface.y));
        Some(Field { state, caret })
    }

    fn main_news(&self) -> Option<News> {
        let window = &self.windows[&self.main?];
        let margins = match window.shape {
            Shape::Full => Margins::of(&self.dressing.theme, Shape::Full, Bar::Full),
            _ => Margins::of(&self.dressing.theme, Shape::Normal, Bar::Full),
        };
        let size = size_of(margins.around(pair(window.asked)));
        Some(News::Main {
            title: window.title.clone(),
            size,
            room: self.most.map_or(size, |most| at_most(self.wanted(), most)),
            limits: window.limits,
            edited: window.hints.edited,
        })
    }
}

/// The longest side a window is reckoned with: longer than any screen's, and
/// short enough to add up those of every window.
const LONGEST: i32 = 1 << 20;

/// A size as the frames reckon.
fn pair(size: Size) -> (i32, i32) {
    let side = |length: u32| i32::try_from(length).unwrap_or(LONGEST).min(LONGEST);
    (side(size.width), side(size.height))
}

/// A size as a window is told it: a point each way at the least.
fn size_of((width, height): (i32, i32)) -> Size {
    Size { width: width.max(1).unsigned_abs(), height: height.max(1).unsigned_abs() }
}

/// `size`, and no longer each way than `most`.
fn at_most(size: Size, most: Size) -> Size {
    Size { width: size.width.min(most.width), height: size.height.min(most.height) }
}

/// The time on the clock events are told by.
pub(crate) fn now() -> Duration {
    Duration::from_nanos(sysapi::time::monotonic_ns())
}

/// What an app that asks wrongly is told.
fn refused(why: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()))
}

#[cfg(test)]
mod tests;
