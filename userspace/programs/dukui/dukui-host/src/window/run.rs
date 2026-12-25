// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop of the window: what the system tells goes to the stage, and
//! what the stage has to say goes to the system.

use std::io;

use dukui_platform::{Look, PointerKind, Scheme};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use super::clipboard::Clipboard;
use super::error::{self, ShowError, said};
use super::keys::{Keys, Stroke, pastes};
use super::pointer::Pointer;
use super::reader::Reader;
use super::typing::Typing;
use super::view::{self, View};
use super::{On, Show, System, links, scheme};
use crate::desk::{Desk, Dress, Field, Input, News};

/// What wakes the loop from another thread.
#[derive(Clone, Copy, Debug)]
pub(super) enum Wake {
    /// The stage has news, or another picture.
    Stage,
    /// The app's thread ended.
    Ended,
    /// The reader with this number came, or the one there was went.
    Reader(Option<u64>),
    /// The desktop is light or dark now, which macOS and Windows tell the
    /// window.
    #[cfg(target_os = "linux")]
    Scheme(Scheme),
}

/// Starts the app's thread.
pub(super) type Start = Box<dyn FnOnce() -> io::Result<()>>;

/// The loop, on this thread, and the look the app begins in.
pub(super) fn begin(show: &Show, on: On) -> Result<(EventLoop<Wake>, Look), ShowError> {
    error::check()?;
    let mut builder = EventLoop::<Wake>::with_user_event();
    // winit wants the program's first thread unless it is told.
    #[cfg(target_os = "linux")]
    winit::platform::wayland::EventLoopBuilderExtWayland::with_any_thread(
        &mut builder,
        on == On::Second,
    );
    #[cfg(windows)]
    winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(
        &mut builder,
        on == On::Second,
    );
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        let On::First = on;
        // Its Quit would end the program with the app in the middle of its
        // work.
        builder.with_default_menu(false);
    }
    let events = builder.build().map_err(|error| error::beginning(&error))?;
    #[cfg(target_os = "linux")]
    if show.follow {
        let wakes = events.create_proxy();
        let said = scheme::follow(move |scheme| wakes.send_event(Wake::Scheme(scheme)).is_ok());
        if let Some(scheme) = said {
            return Ok((events, scheme::look_in(&show.look, scheme)));
        }
    }
    Ok((events, show.look.clone()))
}

/// Runs the loop until the app ended.
pub(super) fn run(
    events: EventLoop<Wake>,
    show: Show,
    desk: Desk,
    start: Start,
) -> Result<(), ShowError> {
    let clipboard = Clipboard::new(desk.clone()).map_err(ShowError::Thread)?;
    let mut program = Program {
        wakes: events.create_proxy(),
        show,
        desk,
        start: Some(start),
        clipboard,
        keys: Keys::new(System::HERE),
        pointer: Pointer::default(),
        typing: Typing::default(),
        shown: None,
        failed: None,
    };
    let ran = events.run_app(&mut program);
    match (program.failed, ran) {
        (Some(error), _) => Err(error),
        (None, Err(error)) => Err(ShowError::Lost(said(&error))),
        (None, Ok(())) => Ok(()),
    }
}

struct Program {
    wakes: EventLoopProxy<Wake>,
    show: Show,
    desk: Desk,
    start: Option<Start>,
    clipboard: Clipboard,
    keys: Keys,
    pointer: Pointer,
    typing: Typing,
    /// The window, once there is one.
    shown: Option<Shown>,
    failed: Option<ShowError>,
}

/// The window, and what reads it.
struct Shown {
    view: View,
    reader: Reader,
}

impl Program {
    /// Makes the window, and begins the app.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), ShowError> {
        let Some(start) = self.start.take() else { return Ok(()) };
        let window = view::window(event_loop, &self.show)?;
        let mut reader = Reader::new(event_loop, &window, &self.desk, &self.wakes);
        let theme = window.theme().filter(|_| self.show.follow);
        let (dress, kit) = (self.show.dress, &self.show.kit);
        let view = View::new(event_loop, window, self.desk.clone(), dress, kit)?;
        let (size, zoom) = view.picture();
        reader.set_picture(size, zoom);
        // The stage tells of a field once there is one.
        option_types(&view, &mut self.keys, None);
        self.shown = Some(Shown { view, reader });
        if let Some(theme) = theme {
            self.follow(scheme::scheme_of(theme));
        }
        let wakes = self.wakes.clone();
        self.desk.on_change(move || {
            // Once the loop is over, nobody shows the stage.
            let _ = wakes.send_event(Wake::Stage);
        });
        start().map_err(ShowError::Thread)
    }

    /// Ends the loop over what cannot be mended.
    fn check(&mut self, event_loop: &ActiveEventLoop, done: Result<(), ShowError>) {
        if let Err(error) = done {
            self.failed.get_or_insert(error);
            event_loop.exit();
        }
    }

    /// The system is in this scheme now, and the app with it.
    fn follow(&mut self, scheme: Scheme) {
        let look = scheme::look_in(&self.show.look, scheme);
        if look != self.show.look {
            self.show.look = look.clone();
            self.desk.input(Input::Look(Box::new(look)));
        }
    }

    /// Tells the system what is new on the stage.
    fn hear(&mut self) {
        let Some(Shown { view, reader }) = &mut self.shown else { return };
        for news in self.desk.news() {
            match news {
                News::Main { title, size, room, limits, edited } => {
                    view.name(&title, edited);
                    view.adopt(size, room, limits);
                    reader.set_title(&title);
                }
                News::Empty => view.open(false),
                News::Minimized(minimized) => {
                    // On the wallpaper there is a way back.
                    if minimized && self.show.dress == Dress::Bare {
                        view.window.set_minimized(true);
                    }
                }
                News::Cursor(cursor) => view.point(cursor),
                News::Field(field) => {
                    view.type_as(self.typing.field(field.as_ref()));
                    option_types(view, &mut self.keys, field.as_ref());
                }
                News::Windows(windows) => {
                    if !windows.is_empty() {
                        view.open(true);
                    }
                    reader.place(windows);
                }
                News::Tree { window, update } => reader.hear(window, update),
                News::Copied(offer) => self.clipboard.copy(offer),
                News::Link(address) => {
                    if let Err(error) = links::open(&address) {
                        eprintln!("A link was not opened: {error}.");
                    }
                }
            }
        }
        let (size, zoom) = view.picture();
        reader.set_picture(size, zoom);
        reader.tell();
        view.changed();
    }

    /// The window has the keyboard, or lost it.
    fn focus(&mut self, focused: bool) {
        if focused {
            self.clipboard.read();
        } else {
            // The app lets go of its keys itself as it hears of the loss: a
            // release told before would press the button that Space holds.
            self.keys.forget();
            let told = self.pointer.taken_away(System::HERE);
            self.point(told);
        }
        self.desk.input(Input::Focus(focused));
        if let Some(Shown { view, .. }) = &mut self.shown {
            view.set_focused(focused);
            view.screen();
        }
    }

    /// Asks the app to close, as the system or the person does. The keys
    /// that did it are done with: Alt let go after Alt+F4 would open a menu
    /// over what the app asks of changes not saved.
    fn close(&mut self) {
        if self.keys.silence() {
            self.desk.input(Input::Focus(false));
            self.desk.input(Input::Focus(true));
        }
        self.desk.input(Input::Close);
    }

    fn key(&mut self, event: &KeyEvent) {
        let stroke = Stroke::from(event);
        if self.keys.quits(&stroke) {
            return self.close();
        }
        let Some(key) = self.keys.stroke(&stroke) else { return };
        if pastes(&key) {
            self.clipboard.read_now();
        }
        self.desk.input(Input::Key(key));
    }

    fn button(&mut self, button: MouseButton, pressed: bool) {
        if pressed {
            self.interrupt();
        }
        // A Mac's mouse may have one button.
        let second = System::HERE == System::Mac && self.keys.holds_control();
        if pressed && (second || button == MouseButton::Right) {
            // The menu it opens may paste.
            self.clipboard.read();
        }
        let told = self.pointer.button(button, pressed, second);
        self.point(told);
    }

    /// Gives up what the input method composes, as the press may go
    /// elsewhere than to the text around it.
    fn interrupt(&mut self) {
        let Some(given_up) = self.typing.interrupted() else { return };
        if let Some(Shown { view, .. }) = &self.shown {
            let [off, on] = self.typing.anew();
            view.type_as(off);
            view.type_as(on);
        }
        self.desk.input(Input::Text(given_up));
    }

    fn point(&self, kinds: impl IntoIterator<Item = PointerKind>) {
        let ((x, y), modifiers) = (self.pointer.at, self.keys.modifiers());
        for kind in kinds {
            self.desk.input(Input::Pointer { kind, x, y, modifiers });
        }
    }

    /// What the person does with the keyboard and the pointer.
    fn input(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::ModifiersChanged(held) => self.keys.set_modifiers(held.state()),
            // Nobody presses these: they say what is down as the window gets
            // the keyboard, and let go of it all as it loses it.
            WindowEvent::KeyboardInput { event, is_synthetic: true, .. } => {
                if event.state == ElementState::Pressed {
                    self.keys.was_down(event.physical_key);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => self.key(&event),
            WindowEvent::Ime(ime) => {
                if let Some(text) = self.typing.typed(ime) {
                    self.desk.input(Input::Text(text));
                }
            }
            WindowEvent::CursorEntered { .. } => self.pointer.entered(),
            WindowEvent::CursorMoved { position, .. } => {
                let kind = self.pointer.moved(position.into());
                self.point(kind);
            }
            WindowEvent::CursorLeft { .. } => {
                let told = self.pointer.left();
                self.point(told);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.button(button, state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let zoom = self.shown.as_ref().map_or(1.0, |shown| shown.view.picture().1);
                let told = self.pointer.wheel(delta, phase, zoom);
                self.point(told);
            }
            _ => {}
        }
    }
}

/// Has a Mac's Option key type accents and signs in a field, and be Alt
/// everywhere else.
fn option_types(view: &View, keys: &mut Keys, field: Option<&Field>) {
    let types = field.is_some();
    keys.set_option_types(types);
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{OptionAsAlt, WindowExtMacOS};
        let alt = if types { OptionAsAlt::None } else { OptionAsAlt::Both };
        view.window.set_option_as_alt(alt);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = view;
}

impl ApplicationHandler<Wake> for Program {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        let opened = self.open(event_loop);
        self.check(event_loop, opened);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Stage => self.hear(),
            Wake::Ended => event_loop.exit(),
            Wake::Reader(number) => {
                let Some(Shown { reader, .. }) = &mut self.shown else { return };
                if let Some(wanted) = reader.meet(number) {
                    self.desk.input(Input::Read(wanted));
                }
                reader.tell();
            }
            #[cfg(target_os = "linux")]
            Wake::Scheme(scheme) => self.follow(scheme),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(Shown { view, reader }) = &mut self.shown else { return };
        reader.event(&view.window, &event);
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                view.sized();
                view.screen();
            }
            WindowEvent::Moved(_) => view.screen(),
            WindowEvent::Occluded(covered) => view.set_covered(covered),
            WindowEvent::RedrawRequested => {
                let painted = view.redraw(event_loop);
                self.check(event_loop, painted);
            }
            WindowEvent::Focused(focused) => self.focus(focused),
            WindowEvent::ThemeChanged(theme) if self.show.follow => {
                self.follow(scheme::scheme_of(theme));
            }
            input => self.input(input),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(Shown { view, .. }) = &mut self.shown else { return };
        let mut flow = ControlFlow::Wait;
        match view.next() {
            Some(Some(at)) if at > std::time::Instant::now() => flow = ControlFlow::WaitUntil(at),
            Some(_) => {
                let painted = view.paint(event_loop);
                self.check(event_loop, painted);
            }
            None => {}
        }
        event_loop.set_control_flow(flow);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // The window goes before the system's connection does.
        if let Some(Shown { view, reader }) = self.shown.take() {
            drop(reader);
            view.close();
        }
    }
}
