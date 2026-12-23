// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's side of `dukovo_shell_v1` (ADR 1202): its panels, the list
//! of the windows, the keys that are the desktop's own, the pictures
//! behind the windows, and starting apps.
//!
//! What the window server says is kept as it comes, wherever the
//! connection is read, for the program to take after each read. The
//! windows are kept as a list that is whole ([`Windows::list`]): what
//! changed shows in it once the window server has said `done`.

use std::collections::BTreeMap;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind_with, request, string, text};
use crate::shell::{
    Backdrop, Belongs, CopyState, DESTROY, How, ID_MOST, Key, Keyboard, Layer, MANAGER, NAME_MOST,
    Pasted, SAID_MOST, ScreenId, TITLE_MOST, WINDOWS_MOST, keys, manager, session, state, surface,
    window, windows,
};

/// An argument of a request.
type Arg = Argument<ObjectId, RawFd>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl From<&ObjectId> for ScreenId {
    /// The screen whose `wl_output` is `output`.
    fn from(output: &ObjectId) -> ScreenId {
        ScreenId(output.protocol_id())
    }
}

/// What an object heard since it was last asked.
#[derive(Debug)]
struct Heard<T>(Mutex<Vec<T>>);

impl<T> Default for Heard<T> {
    fn default() -> Heard<T> {
        Heard(Mutex::new(Vec::new()))
    }
}

impl<T> Heard<T> {
    fn take(&self) -> Vec<T> {
        core::mem::take(&mut *locked(&self.0))
    }
}

/// An object that hears events which make no other object.
trait Hears: Sized {
    /// What the event `opcode` with `args` says, if it is one this knows.
    fn of(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<Self>;
}

impl<T: Hears + Send + 'static> ObjectData for Heard<T> {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        locked(&self.0).extend(T::of(event.opcode, &event.args));
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// What the window server told the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// It asks whether the desktop runs: [`Shell::pong`] is to answer at
    /// once, with this serial.
    Ping(u32),
    /// How the session is.
    Session(Session),
    /// The app of the request with this token was started.
    Launched(u32),
    /// The app of a request was not started.
    NotLaunched {
        /// The request's token.
        token: u32,
        /// Why, for the person.
        why: String,
    },
    /// What a program copied last.
    Copy(Copy),
    /// What became of a [`Shell::paste`].
    Pasted(Pasted),
    /// Where the person types, before the key that opens the copies.
    Caret(Option<Caret>),
}

/// What a program copied last, as the desktop is told of it: never what
/// is in it, and of a secret not even what it could be read as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copy {
    /// How it is.
    pub state: CopyState,
    /// Its number, which [`Shell::read_copy`] names it by, or 0.
    pub number: u32,
    /// The ID of the launcher of the app that made it, or empty.
    pub app: String,
    /// What it can be read as, the bits of [`copied`](crate::shell::copied).
    pub kinds: u32,
}

/// The place of the text cursor on a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    /// Its corner.
    pub at: (i32, i32),
    /// Its size.
    pub size: (u32, u32),
}

/// How the session is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The screen is locked.
    pub locked: bool,
    /// The session has the machine's screens.
    pub front: bool,
    /// The person signed in, and the window server did not start again
    /// in a session that went on.
    pub new: bool,
    /// The session signs out: told before any window is asked to close,
    /// whoever asked for it, and taken back when the sign-out is canceled.
    pub signing_out: bool,
}

impl Hears for Told {
    fn of(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<Told> {
        match (opcode, args) {
            (manager::PING, &[Argument::Uint(serial)]) => Some(Told::Ping(serial)),
            (manager::SESSION, &[Argument::Uint(bits)]) => Some(Told::Session(Session {
                locked: bits & session::LOCKED != 0,
                front: bits & session::FRONT != 0,
                new: bits & session::NEW != 0,
                signing_out: bits & session::SIGNING_OUT != 0,
            })),
            (manager::LAUNCHED, &[Argument::Uint(token)]) => Some(Told::Launched(token)),
            (manager::NOT_LAUNCHED, [Argument::Uint(token), Argument::Str(Some(words))]) => {
                Some(Told::NotLaunched { token: *token, why: string(words) })
            }
            (
                manager::COPY,
                [
                    Argument::Uint(state),
                    Argument::Uint(number),
                    Argument::Str(Some(app)),
                    Argument::Uint(kinds),
                ],
            ) => {
                let state = CopyState::of(*state)?;
                Some(Told::Copy(Copy { state, number: *number, app: string(app), kinds: *kinds }))
            }
            (manager::PASTED, &[Argument::Uint(outcome)]) => Pasted::of(outcome).map(Told::Pasted),
            (
                manager::CARET,
                &[
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Uint(width),
                    Argument::Uint(height),
                ],
            ) => {
                let caret = Caret { at: (x, y), size: (width, height) };
                Some(Told::Caret((height > 0).then_some(caret)))
            }
            _ => None,
        }
    }
}

/// The desktop's object, bound once. Dropping it lets it go; what was
/// made from it stays.
#[derive(Debug)]
pub struct Shell {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<Told>>,
}

/// A command of the person's own to start.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    /// The sealed memory file that holds it.
    pub command: BorrowedFd<'a>,
    /// The ID of the person's own launcher its window belongs to, or empty.
    pub launcher: &'a str,
    /// Whether it runs in a terminal that stays once it ended.
    pub terminal: bool,
    /// Whose it is.
    pub how: How,
}

/// Where a surface lies, as its next commit has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lies {
    /// Its size, 0 for from one edge to the other.
    pub size: (u32, u32),
    /// The edges it lies at, the bits of [`edge`](crate::shell::edge).
    pub edges: u32,
    /// How far it keeps off them: top, right, bottom, left.
    pub margin: [i32; 4],
    /// How much of the screen it keeps free of windows.
    pub reserve: u32,
}

/// The pixels of a picture for [`Shell::set_wallpaper`].
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    /// The sealed memory file they are in.
    pub file: BorrowedFd<'a>,
    /// Its size, the screen's in the pixels it is drawn in.
    pub size: (u32, u32),
    /// The bytes from a row to the next.
    pub stride: u32,
}

impl Shell {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(backend: &Backend, registry: &ObjectId, global: Global) -> Result<Shell, NotSent> {
        let heard = Arc::new(Heard::default());
        let object = bind_with(backend, registry, global, &MANAGER, heard.clone())?;
        Ok(Shell { backend: backend.clone(), object, heard })
    }

    fn send(&self, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<Told> {
        self.heard.take()
    }

    /// Makes `wl_surface` a surface of the desktop's own on the screen
    /// `output`, named `name` in the log.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the name is over [`NAME_MOST`] bytes, and
    /// [`NotSent::Gone`] when an object is gone.
    pub fn surface(
        &self,
        wl_surface: &ObjectId,
        output: &ObjectId,
        layer: Layer,
        name: &str,
    ) -> Result<Surface, NotSent> {
        if name.len() > NAME_MOST {
            return Err(NotSent::TooLong);
        }
        let heard = Arc::new(Heard::default());
        let args = [
            Argument::NewId(ObjectId::null()),
            Argument::Object(wl_surface.clone()),
            Argument::Object(output.clone()),
            Argument::Uint(layer as u32),
            text(name),
        ];
        let makes = Some(heard.clone() as Arc<dyn ObjectData>);
        let opcode = manager::GET_SHELL_SURFACE;
        let object = request(&self.backend, &self.object, opcode, args, makes, None)?;
        Ok(Surface { backend: self.backend.clone(), object, heard })
    }

    /// Asks to be told of the windows. One such object lives at a time.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn windows(&self) -> Result<Windows, NotSent> {
        let kept = Arc::new(Kept::default());
        let args = [Argument::NewId(ObjectId::null())];
        let makes = Some(kept.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, manager::GET_WINDOWS, args, makes, None)?;
        Ok(Windows { backend: self.backend.clone(), object, kept })
    }

    /// Asks for the desktop's own keys. One such object lives at a time.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn keys(&self) -> Result<Keys, NotSent> {
        let heard = Arc::new(Heard::default());
        let args = [Argument::NewId(ObjectId::null())];
        let makes = Some(heard.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, manager::GET_KEYS, args, makes, None)?;
        Ok(Keys { backend: self.backend.clone(), object, heard })
    }

    /// Gives the picture behind the windows on `desktop` of the screen
    /// `output`, or on [`EVERY_DESKTOP`](crate::shell::EVERY_DESKTOP) of
    /// it, which comes over `fade_ms` milliseconds.
    ///
    /// # Errors
    ///
    /// When an object is gone.
    pub fn set_wallpaper(
        &self,
        output: &ObjectId,
        desktop: u32,
        picture: Picture<'_>,
        fade_ms: u32,
    ) -> Result<(), NotSent> {
        let args = [
            Argument::Object(output.clone()),
            Argument::Uint(desktop),
            Argument::Fd(picture.file.as_raw_fd()),
            Argument::Uint(picture.size.0),
            Argument::Uint(picture.size.1),
            Argument::Uint(picture.stride),
            Argument::Uint(fade_ms),
        ];
        self.send(manager::SET_WALLPAPER, args)
    }

    /// Has the launcher `launcher` started, or its task `task`, which is
    /// empty for none, for the input event of `serial`. The answer in
    /// [`Shell::told`] carries `token`.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when an ID is over [`ID_MOST`] bytes, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn launch(
        &self,
        token: u32,
        launcher: &str,
        task: &str,
        how: How,
        serial: u32,
    ) -> Result<(), NotSent> {
        if launcher.len().max(task.len()) > ID_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [
            Argument::Uint(token),
            text(launcher),
            text(task),
            Argument::Uint(how as u32),
            Argument::Uint(serial),
        ];
        self.send(manager::LAUNCH, args)
    }

    /// Has `run`, a command of the person's own, started for the person's
    /// `serial`. What [`Shell::told`] says of it carries `token`.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the launcher's ID is over [`ID_MOST`] bytes,
    /// and [`NotSent::Gone`] when the connection is gone.
    pub fn run(&self, token: u32, run: Run<'_>, serial: u32) -> Result<(), NotSent> {
        if run.launcher.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [
            Argument::Uint(token),
            Argument::Fd(run.command.as_raw_fd()),
            text(run.launcher),
            Argument::Uint(u32::from(run.terminal)),
            Argument::Uint(run.how as u32),
            Argument::Uint(serial),
        ];
        self.send(manager::RUN, args)
    }

    /// Answers [`Told::Ping`].
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn pong(&self, serial: u32) -> Result<(), NotSent> {
        self.send(manager::PONG, [Argument::Uint(serial)])
    }

    /// Has the screen reader say `words`, whatever has the keyboard. Of
    /// more than [`SAID_MOST`] bytes it says the first, and a control
    /// character is a space.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn say(&self, words: &str) -> Result<(), NotSent> {
        let mut words = words.replace(char::is_control, " ");
        words.truncate(words.floor_char_boundary(SAID_MOST));
        self.send(manager::SAY, [text(&words)])
    }

    /// Has the copy `number` written into `pipe` as the one `kind`, a bit
    /// of [`copied`](crate::shell::copied). The pipe is closed with nothing
    /// in it when that copy is not there to be read.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn read_copy(&self, number: u32, kind: u32, pipe: BorrowedFd<'_>) -> Result<(), NotSent> {
        let args = [Argument::Uint(number), Argument::Uint(kind), Argument::Fd(pipe.as_raw_fd())];
        self.send(manager::READ_COPY, args)
    }

    /// Makes the `wl_data_source` `source` what was copied last: in the
    /// place of the copy `instead`, whose program ended, or for the
    /// person's `serial` where that is none.
    ///
    /// # Errors
    ///
    /// When an object is gone.
    pub fn offer_copy(
        &self,
        source: &ObjectId,
        instead: Option<u32>,
        serial: u32,
    ) -> Result<(), NotSent> {
        let instead = Argument::Uint(instead.unwrap_or(0));
        let args = [Argument::Object(source.clone()), instead, Argument::Uint(serial)];
        self.send(manager::OFFER_COPY, args)
    }

    /// Makes the `wl_data_source` `source` what was copied last and gives
    /// the window the person works in one press of the Paste key, for the
    /// person's `serial`. [`Told::Pasted`] answers it.
    ///
    /// # Errors
    ///
    /// When an object is gone.
    pub fn paste(&self, source: &ObjectId, serial: u32) -> Result<(), NotSent> {
        self.send(manager::PASTE, [Argument::Object(source.clone()), Argument::Uint(serial)])
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = self.send(DESTROY, []);
    }
}

/// What the window server told a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceTold {
    /// The size it has now, for [`Surface::ack`] with the serial and then
    /// a commit that is drawn at that size.
    Configure {
        /// The event's serial.
        serial: u32,
        /// The size.
        size: (u32, u32),
    },
    /// Whether nobody sees it.
    Suspended(bool),
    /// The person is done with it.
    Dismissed,
    /// Its screen is gone, and it shows no more.
    Closed,
}

impl Hears for SurfaceTold {
    fn of(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<SurfaceTold> {
        match (opcode, args) {
            (
                surface::CONFIGURE,
                &[Argument::Uint(serial), Argument::Uint(width), Argument::Uint(height)],
            ) => Some(SurfaceTold::Configure { serial, size: (width, height) }),
            (surface::SUSPENDED, &[Argument::Uint(on)]) => Some(SurfaceTold::Suspended(on != 0)),
            (surface::DISMISSED, []) => Some(SurfaceTold::Dismissed),
            (surface::CLOSED, []) => Some(SurfaceTold::Closed),
            _ => None,
        }
    }
}

/// A surface of the desktop's own. Dropping it takes it away.
#[derive(Debug)]
pub struct Surface {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<SurfaceTold>>,
}

impl Surface {
    fn send(&self, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<SurfaceTold> {
        self.heard.take()
    }

    /// Says where the surface lies from its next commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn lie(&self, lies: Lies) -> Result<(), NotSent> {
        let (width, height) = lies.size;
        self.send(surface::SET_SIZE, [Argument::Uint(width), Argument::Uint(height)])?;
        self.send(surface::SET_ANCHOR, [Argument::Uint(lies.edges)])?;
        self.send(surface::SET_MARGIN, lies.margin.map(Argument::Int))?;
        self.send(surface::SET_RESERVE, [Argument::Uint(lies.reserve)])
    }

    /// Says from its next commit whether it can have the keyboard, how
    /// what lies behind it shows, and whether it is told to close.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn behave(
        &self,
        keyboard: Keyboard,
        backdrop: Backdrop,
        dismiss: bool,
    ) -> Result<(), NotSent> {
        self.send(surface::SET_KEYBOARD, [Argument::Uint(keyboard as u32)])?;
        self.send(surface::SET_BACKDROP, [Argument::Uint(backdrop as u32)])?;
        self.send(surface::SET_DISMISS, [Argument::Uint(u32::from(dismiss))])
    }

    /// Says from its next commit how much of its glass's blur there is, in
    /// thousandths, and whether it slides away while nobody needs it.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn manner(&self, blur: u32, hides: bool) -> Result<(), NotSent> {
        self.send(surface::SET_BLUR, [Argument::Uint(blur)])?;
        self.send(surface::SET_AUTO_HIDE, [Argument::Uint(u32::from(hides))])
    }

    /// Has the keyboard, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn take_keyboard(&self, serial: u32) -> Result<(), NotSent> {
        self.send(surface::TAKE_KEYBOARD, [Argument::Uint(serial)])
    }

    /// Gives the keyboard back, if the surface has it, to the window the
    /// person works in.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn leave_keyboard(&self) -> Result<(), NotSent> {
        self.send(surface::LEAVE_KEYBOARD, [])
    }

    /// Makes the surface the parent of `popup`, an xdg_popup made with no
    /// parent and not committed yet.
    ///
    /// # Errors
    ///
    /// When an object is gone.
    pub fn get_popup(&self, popup: &ObjectId) -> Result<(), NotSent> {
        self.send(surface::GET_POPUP, [Argument::Object(popup.clone())])
    }

    /// What answers the surface's configure events, for a thread that draws
    /// it beside the one that has it.
    pub fn acks(&self) -> SurfaceAcks {
        SurfaceAcks { backend: self.backend.clone(), object: self.object.clone() }
    }
}

/// Answers the configure events of a [`Surface`], and does nothing once it
/// is dropped.
#[derive(Clone, Debug)]
pub struct SurfaceAcks {
    backend: Backend,
    object: ObjectId,
}

impl SurfaceAcks {
    /// Says that the next commit is drawn for the configure event of
    /// `serial`.
    ///
    /// # Errors
    ///
    /// When the surface is gone.
    pub fn ack(&self, serial: u32) -> Result<(), NotSent> {
        let args = [Argument::Uint(serial)];
        request(&self.backend, &self.object, surface::ACK_CONFIGURE, args, None, None).map(|_| ())
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = self.send(DESTROY, []);
    }
}

/// A key of the desktop's that was pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pressed {
    /// Which it is.
    pub key: Key,
    /// The number of the taskbar's button, or 0.
    pub number: u32,
    /// The press's serial, good for one request.
    pub serial: u32,
    /// The screen the person works on.
    pub screen: ScreenId,
}

impl Hears for Pressed {
    fn of(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<Pressed> {
        match (opcode, args) {
            (
                keys::KEY,
                [
                    Argument::Uint(kind),
                    Argument::Uint(number),
                    Argument::Uint(serial),
                    Argument::Object(output),
                ],
            ) => Key::of(*kind).map(|key| Pressed {
                key,
                number: *number,
                serial: *serial,
                screen: output.into(),
            }),
            _ => None,
        }
    }
}

/// The desktop's own keys. Dropping it gives them back to the window
/// server.
#[derive(Debug)]
pub struct Keys {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<Pressed>>,
}

impl Keys {
    /// The keys pressed since this was last asked, in their order.
    pub fn pressed(&self) -> Vec<Pressed> {
        self.heard.take()
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = request(&self.backend, &self.object, DESTROY, [], None, None);
    }
}

/// A window as the window server last said it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Its number, which no other window has while the list lasts.
    pub id: u64,
    /// The app it belongs to: a launcher's ID, or none for a program with
    /// no launcher.
    pub launcher: Option<String>,
    /// For a program with no launcher, the application ID it gave itself,
    /// which proves nothing.
    pub program: String,
    /// It is a program's that runs as the administrator.
    pub elevated: bool,
    /// Its title.
    pub title: String,
    /// How it is, the bits of [`state`].
    pub state: u32,
    /// Its screen, once it was said.
    pub screen: Option<ScreenId>,
    /// The number of its desktop, from 0.
    pub desktop: u32,
    /// Its place on the screen: x, y, width, height.
    pub place: (i32, i32, u32, u32),
    /// A number that is larger the later it had the keyboard.
    pub used: u32,
}

impl Window {
    /// Whether it has all of `bits` of [`state`].
    #[must_use]
    pub fn is(&self, bits: u32) -> bool {
        self.state & bits == bits
    }

    /// Whether it is the one the person works in: it has the keyboard.
    #[must_use]
    pub fn active(&self) -> bool {
        self.is(state::ACTIVE)
    }

    /// Takes in the event `opcode` with `args`.
    fn hear(&mut self, opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) {
        match (opcode, args) {
            (
                window::IDENTITY,
                [Argument::Uint(kind), Argument::Str(Some(app)), Argument::Uint(elevated)],
            ) => {
                let app = string(app);
                // A kind of a later version proves nothing here.
                (self.launcher, self.program) = match Belongs::of(*kind) {
                    Some(Belongs::Launcher) => (Some(app), String::new()),
                    Some(Belongs::Program) | None => (None, app),
                };
                self.elevated = *elevated != 0;
            }
            (window::TITLE, [Argument::Str(Some(title))]) => {
                self.title = string(title);
                self.title.truncate(self.title.floor_char_boundary(TITLE_MOST));
            }
            (window::STATE, &[Argument::Uint(state)]) => self.state = state,
            (
                window::PLACE,
                [
                    Argument::Object(output),
                    Argument::Uint(desktop),
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Uint(width),
                    Argument::Uint(height),
                ],
            ) => {
                self.screen = Some(output.into());
                self.desktop = *desktop;
                self.place = (*x, *y, *width, *height);
            }
            (window::USED, &[Argument::Uint(order)]) => self.used = order,
            _ => {}
        }
    }
}

/// The desktops of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktops {
    /// The screen.
    pub screen: ScreenId,
    /// How many it has.
    pub count: u32,
    /// The number of the one that shows, from 0.
    pub shown: u32,
}

/// The windows and the desktops, as of the last `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// The windows, in the order they opened.
    pub windows: Vec<Window>,
    /// Each screen's desktops.
    pub desktops: Vec<Desktops>,
}

/// The windows as they are said, and as they last were whole.
#[derive(Debug, Default)]
struct Kept(Mutex<Saying>);

#[derive(Debug, Default)]
struct Saying {
    /// The number the last window got.
    last: u64,
    /// Each window's object and what was said of it, by its number.
    windows: BTreeMap<u64, (ObjectId, Window)>,
    desktops: Vec<Desktops>,
    /// The list as of the last `done`, and how many there were.
    whole: Arc<List>,
    batches: u64,
}

impl Saying {
    fn hear(&mut self, opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) {
        match (opcode, args) {
            (
                windows::DESKTOPS,
                [Argument::Object(output), Argument::Uint(count), Argument::Uint(shown)],
            ) => {
                let said = Desktops { screen: output.into(), count: *count, shown: *shown };
                match self.desktops.iter_mut().find(|known| known.screen == said.screen) {
                    Some(known) => *known = said,
                    None => self.desktops.push(said),
                }
            }
            (windows::DONE, []) => {
                let windows = self.windows.values().map(|(_, window)| window.clone()).collect();
                self.whole = Arc::new(List { windows, desktops: self.desktops.clone() });
                self.batches += 1;
            }
            _ => {}
        }
    }
}

/// What hears the events of one window.
#[derive(Debug)]
struct One {
    kept: Arc<Kept>,
    id: u64,
}

impl ObjectData for Kept {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut saying = locked(&self.0);
        if let (windows::WINDOW, [Argument::NewId(object)]) = (event.opcode, &event.args[..]) {
            saying.last += 1;
            let id = saying.last;
            // One past the bound is heard to its end and not listed.
            if saying.windows.len() < WINDOWS_MOST {
                saying.windows.insert(id, (object.clone(), Window { id, ..Window::default() }));
            }
            drop(saying);
            return Some(Arc::new(One { kept: self, id }));
        }
        saying.hear(event.opcode, &event.args);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

impl ObjectData for One {
    fn event(
        self: Arc<Self>,
        backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut saying = locked(&self.kept.0);
        if event.opcode == window::CLOSED {
            saying.windows.remove(&self.id);
            drop(saying);
            // The window server keeps the number until this side lets it
            // go. A connection that is gone took the object with it.
            let _ = request(backend, &event.sender_id, DESTROY, [], None, None);
        } else if let Some((_, window)) = saying.windows.get_mut(&self.id) {
            window.hear(event.opcode, &event.args);
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The windows of the session. Dropping it ends the telling.
#[derive(Debug)]
pub struct Windows {
    backend: Backend,
    object: ObjectId,
    kept: Arc<Kept>,
}

impl Windows {
    fn send(&self, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Sends a request of the window `id`: a window that is gone has none.
    fn of(&self, id: u64, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        let object = locked(&self.kept.0).windows.get(&id).map(|(object, _)| object.clone());
        let object = object.ok_or(NotSent::Gone)?;
        request(&self.backend, &object, opcode, args, None, None).map(|_| ())
    }

    /// The windows as of the last time what was said was whole.
    pub fn list(&self) -> Arc<List> {
        locked(&self.kept.0).whole.clone()
    }

    /// How many times what was said was whole: a program that looks after
    /// each read takes [`Windows::list`] only when this changed.
    pub fn batches(&self) -> u64 {
        locked(&self.kept.0).batches
    }

    /// Shows the window `id` and gives it the keyboard, for the input
    /// event of `serial`.
    ///
    /// # Errors
    ///
    /// When the window is gone, as for every request of one below.
    pub fn activate(&self, id: u64, serial: u32) -> Result<(), NotSent> {
        self.of(id, window::ACTIVATE, [Argument::Uint(serial)])
    }

    /// Minimizes the window `id`.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn minimize(&self, id: u64) -> Result<(), NotSent> {
        self.of(id, window::MINIMIZE, [])
    }

    /// Maximizes the window `id`, or puts it back.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn maximize(&self, id: u64, maximized: bool) -> Result<(), NotSent> {
        self.of(id, window::MAXIMIZE, [Argument::Uint(u32::from(maximized))])
    }

    /// Asks the window `id` to close, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn close(&self, id: u64, serial: u32) -> Result<(), NotSent> {
        self.of(id, window::CLOSE, [Argument::Uint(serial)])
    }

    /// Moves the window `id` to `desktop` of the screen `output`.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn move_to(&self, id: u64, output: &ObjectId, desktop: u32) -> Result<(), NotSent> {
        self.of(id, window::MOVE_TO, [Argument::Object(output.clone()), Argument::Uint(desktop)])
    }

    /// Has the window `id` on all desktops of its screen, or on one.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn show_everywhere(&self, id: u64, everywhere: bool) -> Result<(), NotSent> {
        self.of(id, window::SHOW_EVERYWHERE, [Argument::Uint(u32::from(everywhere))])
    }

    /// Clears the desk of windows, or brings back what the last one took,
    /// for the input of the person's that `serial` names.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn clear(&self, serial: u32) -> Result<(), NotSent> {
        self.send(windows::CLEAR, [Argument::Uint(serial)])
    }

    /// Goes to `desktop` of the screen `output`, for the input of the
    /// person's that `serial` names.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn show_desktop(
        &self,
        output: &ObjectId,
        desktop: u32,
        serial: u32,
    ) -> Result<(), NotSent> {
        let args =
            [Argument::Object(output.clone()), Argument::Uint(desktop), Argument::Uint(serial)];
        self.send(windows::SHOW_DESKTOP, args)
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        // The windows' objects go first: the list's own says no more of
        // them. A connection that is gone took them all with it.
        let objects: Vec<ObjectId> =
            locked(&self.kept.0).windows.values().map(|(object, _)| object.clone()).collect();
        for object in objects {
            let _ = request(&self.backend, &object, DESTROY, [], None, None);
        }
        let _ = self.send(DESTROY, []);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::os::unix::net::UnixStream;

    use super::*;

    type Event = Argument<ObjectId, OwnedFd>;

    fn event(opcode: u16, args: Vec<Event>) -> Message<ObjectId, OwnedFd> {
        Message { sender_id: ObjectId::null(), opcode, args: args.into_iter().collect() }
    }

    fn uints(values: &[u32]) -> Vec<Event> {
        values.iter().map(|&value| Argument::Uint(value)).collect()
    }

    fn words(text: &str) -> Event {
        Argument::Str(Some(Box::new(CString::new(text).unwrap())))
    }

    fn connected() -> (Backend, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (Backend::connect(ours).unwrap(), theirs)
    }

    #[test]
    fn what_the_desktop_and_a_surface_are_told_comes_in_its_order() {
        let (backend, _theirs) = connected();
        let heard = Arc::new(Heard::<Told>::default());
        let copy = |state| {
            let mut args = uints(&[state, 5]);
            args.extend([words("org.dukovo.notes/main"), Argument::Uint(3)]);
            args
        };
        let caret = |height| {
            let mut args = vec![Argument::Int(40), Argument::Int(-6)];
            args.extend(uints(&[1, height]));
            args
        };
        for event in [
            event(manager::PING, uints(&[7])),
            event(manager::SESSION, uints(&[session::FRONT | session::NEW | session::SIGNING_OUT])),
            event(manager::LAUNCHED, uints(&[1])),
            event(manager::NOT_LAUNCHED, vec![Argument::Uint(2), words("no such app")]),
            event(manager::COPY, copy(CopyState::Held as u32)),
            // A state of a later version says nothing here.
            event(manager::COPY, copy(4)),
            event(manager::PASTED, uints(&[Pasted::Elevated as u32])),
            event(manager::CARET, caret(16)),
            event(manager::CARET, caret(0)),
            // A message of another shape is no event of this object.
            event(manager::PING, uints(&[1, 2])),
        ] {
            assert!(heard.clone().event(&backend, event).is_none());
        }
        let session = Session { locked: false, front: true, new: true, signing_out: true };
        assert_eq!(
            heard.take(),
            [
                Told::Ping(7),
                Told::Session(session),
                Told::Launched(1),
                Told::NotLaunched { token: 2, why: "no such app".into() },
                Told::Copy(Copy {
                    state: CopyState::Held,
                    number: 5,
                    app: "org.dukovo.notes/main".into(),
                    kinds: 3,
                }),
                Told::Pasted(Pasted::Elevated),
                Told::Caret(Some(Caret { at: (40, -6), size: (1, 16) })),
                Told::Caret(None),
            ]
        );
        assert_eq!(heard.take(), []);
        let heard = Arc::new(Heard::<SurfaceTold>::default());
        for event in [
            event(surface::CONFIGURE, uints(&[3, 1920, 40])),
            event(surface::SUSPENDED, uints(&[1])),
            event(surface::DISMISSED, Vec::new()),
            event(surface::CLOSED, Vec::new()),
        ] {
            heard.clone().event(&backend, event);
        }
        assert_eq!(
            heard.take(),
            [
                SurfaceTold::Configure { serial: 3, size: (1920, 40) },
                SurfaceTold::Suspended(true),
                SurfaceTold::Dismissed,
                SurfaceTold::Closed,
            ]
        );
    }

    #[test]
    fn a_key_the_desktop_does_not_know_is_passed_over() {
        let key = |kind: u32| {
            let mut args = uints(&[kind, 3, 9]);
            args.push(Argument::Object(ObjectId::null()));
            Pressed::of(keys::KEY, &args)
                .map(|pressed| (pressed.key, pressed.number, pressed.serial))
        };
        assert_eq!(key(Key::App as u32), Some((Key::App, 3, 9)));
        assert_eq!(key(99), None);
    }

    #[test]
    fn the_list_of_the_windows_changes_only_when_what_was_said_is_whole() {
        let (backend, _theirs) = connected();
        let kept = Arc::new(Kept::default());
        let made = |kept: &Arc<Kept>| {
            let event = event(windows::WINDOW, vec![Argument::NewId(ObjectId::null())]);
            kept.clone().event(&backend, event).unwrap()
        };
        let say = |to: &Arc<dyn ObjectData>, opcode, args| {
            to.clone().event(&backend, event(opcode, args));
        };
        let done = |kept: &Arc<Kept>| {
            kept.clone().event(&backend, event(windows::DONE, Vec::new()));
            locked(&kept.0).whole.clone()
        };
        let (first, second) = (made(&kept), made(&kept));
        let mosaic = vec![Argument::Uint(1), words("org.dukovo.mosaic/main"), Argument::Uint(0)];
        say(&first, window::IDENTITY, mosaic);
        say(&first, window::TITLE, vec![words("Mine Mosaic")]);
        say(&first, window::STATE, uints(&[state::ACTIVE | state::MAXIMIZED]));
        let other = vec![Argument::Uint(0), words("org.dukovo.mosaic"), Argument::Uint(1)];
        say(&second, window::IDENTITY, other);
        assert_eq!(locked(&kept.0).whole.windows, [], "nothing is whole yet");
        let list = done(&kept);
        let [mosaic, other] = &list.windows[..] else { panic!("{list:?}") };
        assert_eq!(mosaic.launcher.as_deref(), Some("org.dukovo.mosaic/main"));
        assert!(mosaic.active() && mosaic.is(state::MAXIMIZED) && !mosaic.is(state::MINIMIZED));
        // One that only calls itself an app is none.
        assert_eq!((&other.launcher, &*other.program), (&None, "org.dukovo.mosaic"));
        assert!(other.elevated);
        say(&first, window::CLOSED, Vec::new());
        assert_eq!(locked(&kept.0).whole.windows.len(), 2);
        assert_eq!(done(&kept).windows, std::slice::from_ref(other));
        // A number is not given again.
        let last = made(&kept);
        assert_eq!(done(&kept).windows.last().unwrap().id, 3);
        // A title is cut to what one may have, between two characters.
        say(&last, window::TITLE, vec![words(&"é".repeat(TITLE_MOST))]);
        assert_eq!(done(&kept).windows.last().unwrap().title, "é".repeat(TITLE_MOST / 2));
        let more: Vec<_> = (0..WINDOWS_MOST).map(|_| made(&kept)).collect();
        assert_eq!(done(&kept).windows.len(), WINDOWS_MOST);
        say(more.last().unwrap(), window::CLOSED, Vec::new());
        assert_eq!(done(&kept).windows.len(), WINDOWS_MOST);
        say(&last, window::CLOSED, Vec::new());
        assert_eq!(done(&kept).windows.len(), WINDOWS_MOST - 1);
    }

    #[test]
    fn what_is_too_long_or_of_a_window_that_is_gone_is_not_sent() {
        let (backend, _theirs) = connected();
        let object = ObjectId::null();
        let shell = Shell { backend, object: object.clone(), heard: Arc::default() };
        let long = "x".repeat(ID_MOST + 1);
        assert_eq!(shell.launch(1, &long, "", How::Person, 1), Err(NotSent::TooLong));
        assert_eq!(shell.launch(1, "help", &long, How::Person, 1), Err(NotSent::TooLong));
        let named = shell.surface(&object, &object, Layer::Panel, &"x".repeat(NAME_MOST + 1));
        assert_eq!(named.err(), Some(NotSent::TooLong));
        assert_eq!(shell.pong(1), Err(NotSent::Gone));
        let windows = Windows { backend: shell.backend.clone(), object, kept: Arc::default() };
        assert_eq!(windows.activate(1, 1), Err(NotSent::Gone));
    }
}
