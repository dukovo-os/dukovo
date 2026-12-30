// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd's side of `dukovo_shell_v1` (ADR 1202): its panels, the list
//! of the windows, the keys that are the desktop's own, the notification
//! area, the pictures behind the windows, and starting apps.
//!
//! What the window server says is kept as it comes, wherever the
//! connection is read, for the program to take after each read. The
//! windows are kept as a list that is whole ([`Windows::list`]): what
//! changed shows in it once the window server has said `done`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Connection, Global, NotSent, bind_with, long, request, string, text};
pub use crate::shell::held::{
    Capturing, Caret, Copy, Desktops, Lies, List, PictureOf, Pictured, SceneTold, Sees, Session,
    ShotChoice, ShotChoices, ShotTaken, Target, Window,
};
use crate::shell::{
    Acted, Backdrop, Belongs, CAPTURING_MOST, CopyState, DESTROY, FOLDER_MOST, How, ICON_SIDE_MOST,
    ID_MOST, Key, Keyboard, LEFT_OUT_MOST, Layer, Layout, MANAGER, MOVE_MOST_MS, NAME_MOST,
    PICTURES_MOST, PRESS_MOST, Pasted, Phase, Progress, SAID_MOST, SceneKind, ScreenId, Shot,
    TITLE_MOST, WHOLE, WINDOWS_MOST, When, area, keys, manager, scene, session, shots, surface,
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
    /// How what was asked about with [`Shell::open_for`] or
    /// [`Shell::open_here`] opens.
    OpensFor {
        /// The request's token.
        token: u32,
        /// Whether a press of the person's in that program, or in the desktop,
        /// led to it.
        pressed: bool,
        /// The activation token for the program that is started. Empty where
        /// no press in the desktop led to it.
        activation: String,
    },
    /// What came of a [`Shell::act`].
    Acted {
        /// The serial of the request.
        serial: u32,
        /// What came of it.
        outcome: Acted,
    },
    /// The AI clients' calls to the desktop come over this connection, and no
    /// more over the one given before.
    Calls(Connection),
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
                manager::OPENS_FOR,
                [Argument::Uint(token), Argument::Uint(pressed), Argument::Str(Some(activation))],
            ) => Some(Told::OpensFor {
                token: *token,
                pressed: *pressed != 0,
                activation: string(activation),
            }),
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
            (manager::ACTED, &[Argument::Uint(serial), Argument::Uint(outcome)]) => {
                Some(Told::Acted { serial, outcome: Acted::of(outcome) })
            }
            (manager::CALLS, [Argument::Fd(connection)]) => {
                Some(Told::Calls(Connection::of(connection)))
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

    /// Asks for the notification area. One such object lives at a time.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn area(&self) -> Result<Area, NotSent> {
        let heard = Arc::new(Heard::default());
        let args = [Argument::NewId(ObjectId::null())];
        let makes =
            Some(Arc::new(AreaData(heard.clone(), Mutex::default())) as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, manager::GET_AREA, args, makes, None)?;
        Ok(Area { backend: self.backend.clone(), object, heard })
    }

    /// Asks for the bar of the pictures of the screen. One such object lives
    /// at a time.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn shots(&self) -> Result<Shots, NotSent> {
        let heard = Arc::new(Heard::default());
        let args = [Argument::NewId(ObjectId::null())];
        let makes = Some(heard.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, manager::GET_SHOTS, args, makes, None)?;
        Ok(Shots { backend: self.backend.clone(), object, heard })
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
    /// empty for none, for the input event of `serial`. A program of the
    /// system's starts in `folder`, if that is not empty. The answer in
    /// [`Shell::told`] carries `token`.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when an ID is over [`ID_MOST`] bytes or the
    /// folder over [`FOLDER_MOST`], and [`NotSent::Gone`] when the
    /// connection is gone.
    pub fn launch(
        &self,
        token: u32,
        launcher: &str,
        task: &str,
        folder: &str,
        how: How,
        serial: u32,
    ) -> Result<(), NotSent> {
        if launcher.len().max(task.len()) > ID_MOST || folder.len() > FOLDER_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [
            Argument::Uint(token),
            text(launcher),
            text(task),
            text(folder),
            Argument::Uint(how as u32),
            Argument::Uint(serial),
        ];
        self.send(manager::LAUNCH, args)
    }

    /// Asks how the launcher `launcher` opens, which the desktop starts for
    /// the confined app `app`, or for a program outside a sandbox if that is
    /// empty, by the activation token `press`, if one came.
    /// [`Told::OpensFor`] with `token` answers.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when an ID is over [`ID_MOST`] bytes or the token
    /// over [`PRESS_MOST`], and [`NotSent::Gone`] when the connection is gone.
    pub fn open_for(
        &self,
        token: u32,
        launcher: &str,
        app: &str,
        press: &str,
    ) -> Result<(), NotSent> {
        if launcher.len().max(app.len()) > ID_MOST || press.len() > PRESS_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [Argument::Uint(token), text(launcher), text(app), text(press)];
        self.send(manager::OPEN_FOR, args)
    }

    /// Asks how `launcher` opens, which the desktop is about to start itself
    /// for the person's `serial`. [`Told::OpensFor`] with `token` answers.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the ID is over [`ID_MOST`] bytes, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn open_here(&self, token: u32, launcher: &str, serial: u32) -> Result<(), NotSent> {
        if launcher.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [Argument::Uint(token), text(launcher), Argument::Uint(serial)];
        self.send(manager::OPEN_HERE, args)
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

    /// Makes a scene of the kind `kind` on the screen `output`, which has
    /// one at a time. It moves nothing before its first
    /// [`Scene::commit`].
    ///
    /// # Errors
    ///
    /// When an object is gone.
    pub fn scene(&self, output: &ObjectId, kind: SceneKind) -> Result<Scene, NotSent> {
        let heard = Arc::new(Heard::default());
        let args = [
            Argument::NewId(ObjectId::null()),
            Argument::Object(output.clone()),
            Argument::Uint(kind as u32),
        ];
        let makes = Some(heard.clone() as Arc<dyn ObjectData>);
        let object = request(&self.backend, &self.object, manager::GET_SCENE, args, makes, None)?;
        Ok(Scene { backend: self.backend.clone(), object, heard })
    }

    /// Answers [`Told::Ping`].
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn pong(&self, serial: u32) -> Result<(), NotSent> {
        self.send(manager::PONG, [Argument::Uint(serial)])
    }

    /// Has the screen reader say `words`, whatever has the keyboard: after
    /// what it is saying, or `now`, in place of what waits. Of more than
    /// [`SAID_MOST`] bytes it says the first, and a control character is a
    /// space.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn say(&self, words: &str, now: bool) -> Result<(), NotSent> {
        self.send(manager::SAY, [text(&cut(words, SAID_MOST)), Argument::Uint(now.into())])
    }

    /// Has a picture of the screen taken, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn take_picture(&self, of: Shot, serial: u32) -> Result<(), NotSent> {
        self.send(manager::TAKE_PICTURE, [Argument::Uint(of as u32), Argument::Uint(serial)])
    }

    /// Has the window server do what the person said yes to for an AI client
    /// under `serial`, which came with the client's call. [`Told::Acted`]
    /// answers.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn act(&self, serial: u32) -> Result<(), NotSent> {
        self.send(manager::ACT, [Argument::Uint(serial)])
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

/// The first `most` bytes of `words`, or less to end on a character's edge,
/// with a space for each control character.
fn cut(words: &str, most: usize) -> String {
    let mut words = words.replace(char::is_control, " ");
    words.truncate(words.floor_char_boundary(most));
    words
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

    /// Shows `pictures` on the surface from its next commit, over what is
    /// drawn there and in place of those that it showed: the first
    /// [`PICTURES_MOST`] of them.
    ///
    /// # Errors
    ///
    /// When the object is gone. A window that is gone has no picture.
    pub fn show(&self, pictures: &[Pictured], windows: &Windows) -> Result<(), NotSent> {
        self.send(surface::CLEAR_PICTURES, [])?;
        for pictured in pictures.iter().take(PICTURES_MOST) {
            let (opcode, of) = match pictured.of {
                PictureOf::Window(id) => match windows.object(id) {
                    Some(object) => (surface::ADD_PICTURE, Argument::Object(object)),
                    None => continue,
                },
                PictureOf::Desktop(number) => {
                    (surface::ADD_DESKTOP_PICTURE, Argument::Uint(number))
                }
            };
            self.send(opcode, [of].into_iter().chain(boxed(pictured.place, pictured.strength)))?;
        }
        Ok(())
    }

    /// Leaves `boxes` of the surface out of pictures from its next commit, in
    /// place of those that were: each a place of the surface, and when. All
    /// of them are sent, as a surface with more than there may be is left
    /// out whole.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn leave_out(&self, boxes: &[(Boxed, When)]) -> Result<(), NotSent> {
        self.send(surface::CLEAR_LEFT_OUT, [])?;
        for ((x, y, width, height), when) in boxes.iter().take(LEFT_OUT_MOST + 1) {
            let (at, size) = ([*x, *y].map(Argument::Int), [*width, *height].map(Argument::Uint));
            let when = [Argument::Uint(*when as u32)];
            self.send(surface::LEAVE_OUT, at.into_iter().chain(size).chain(when))?;
        }
        Ok(())
    }

    /// What answers the surface's configure events, for a thread that draws
    /// it beside the one that has it.
    pub fn acks(&self) -> SurfaceAcks {
        SurfaceAcks { backend: self.backend.clone(), object: self.object.clone() }
    }
}

/// A box of a surface: its place, and its width and height.
pub type Boxed = (i32, i32, u32, u32);

/// The box `place` and a `strength`, as the requests that take both have
/// them.
fn boxed((x, y, width, height): Boxed, strength: u32) -> [Arg; 5] {
    let uint = Argument::Uint;
    let strength = strength.min(WHOLE);
    [Argument::Int(x), Argument::Int(y), uint(width), uint(height), uint(strength)]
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

/// What the window server told of the notification area.
#[derive(Debug)]
pub enum AreaTold {
    /// A connection to notifyd(8) that speaks for the account.
    Notifications(OwnedFd),
    /// There is none for now.
    NoNotifications,
    /// These AI clients act for the person, the one that began last first.
    Acting {
        /// Their names, as many as the event holds.
        names: Vec<String>,
        /// How many more do.
        more: u32,
    },
    /// These apps see a screen or a window, the one that began first first.
    Captures(Vec<Capturing>),
}

/// What hears an [`Area`]'s events: one of them hands over a descriptor. The
/// apps that capture are gathered until the window server said that those are
/// all.
struct AreaData(Arc<Heard<AreaTold>>, Mutex<Vec<Capturing>>);

impl ObjectData for AreaData {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut args = event.args.into_iter();
        let told = match (event.opcode, args.next(), args.next()) {
            (area::NOTIFICATIONS, Some(Argument::Fd(connection)), None) => {
                AreaTold::Notifications(connection)
            }
            (area::NO_NOTIFICATIONS, None, None) => AreaTold::NoNotifications,
            (area::ACTING, Some(Argument::Str(Some(names))), Some(Argument::Uint(more))) => {
                AreaTold::Acting { names: string(&names).lines().map(Into::into).collect(), more }
            }
            (area::CAPTURE, Some(Argument::Str(Some(app))), Some(Argument::Str(Some(name)))) => {
                if let (
                    Some(Argument::Uint(kind)),
                    Some(Argument::Uint(number)),
                    Some(Argument::Str(Some(title))),
                ) = (args.next(), args.next(), args.next())
                    && let Some(sees) = Sees::of(kind, number, string(&title))
                {
                    let mut apps = locked(&self.1);
                    if apps.len() < CAPTURING_MOST {
                        apps.push(Capturing { app: string(&app), name: string(&name), sees });
                    }
                }
                return None;
            }
            (area::CAPTURES, None, None) => {
                AreaTold::Captures(core::mem::take(&mut *locked(&self.1)))
            }
            _ => return None,
        };
        locked(&self.0.0).push(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The notification area. Dropping it has the window server show the
/// notifications and the AI clients' mark again.
#[derive(Debug)]
pub struct Area {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<AreaTold>>,
}

impl Area {
    /// What the window server told since this was last asked, in its order.
    pub fn told(&self) -> Vec<AreaTold> {
        self.heard.take()
    }

    /// Asks for a connection to notifyd(8), which [`Area::told`] has once it
    /// comes.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn get_notifications(&self) -> Result<(), NotSent> {
        self.send(area::GET_NOTIFICATIONS, [])
    }

    /// Says that the AI clients' mark shows on the shell surfaces of the name
    /// `name`, or on none when it is empty.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the name is over [`NAME_MOST`] bytes, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn set_mark(&self, name: &str) -> Result<(), NotSent> {
        if name.len() > NAME_MOST {
            return Err(NotSent::TooLong);
        }
        self.send(area::SET_MARK, [text(name)])
    }

    /// Opens the list of what the AI clients do, for the input event of
    /// `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn show_clients(&self, serial: u32) -> Result<(), NotSent> {
        self.send(area::SHOW_CLIENTS, [Argument::Uint(serial)])
    }

    /// Ends all that the app `app` captures, for the input event of
    /// `serial`.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the ID is over [`ID_MOST`] bytes, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn stop_capture(&self, app: &str, serial: u32) -> Result<(), NotSent> {
        if app.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        self.send(area::STOP_CAPTURE, [text(app), Argument::Uint(serial)])
    }

    fn send<const N: usize>(&self, opcode: u16, args: [Arg; N]) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }
}

impl Drop for Area {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = self.send(DESTROY, []);
    }
}

/// What the window server told of a picture of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShotsTold {
    /// The person marks one, with these choices: the bar shows on this
    /// screen.
    Bar(ScreenId, ShotChoices),
    /// They mark no more.
    NoBar,
    /// This one was taken, to be shown small.
    Taken(ShotTaken),
    /// The file of the picture with this number is at this path, or could
    /// not be written.
    Saved(u32, Option<String>),
    /// The one with this number shows no more.
    PutAway(u32),
}

/// The bytes that the sealed memory file `file` holds, if they can be read.
fn held_in(file: &OwnedFd) -> Option<Arc<Vec<u8>>> {
    let mut file = File::from(file.try_clone().ok()?);
    let mut bytes = Vec::new();
    // The window server may have read it, on the descriptor that both share.
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_to_end(&mut bytes).ok()?;
    Some(Arc::new(bytes))
}

/// The picture that the event `taken` with `args` tells of.
fn taken_of(args: &[Argument<ObjectId, OwnedFd>]) -> Option<ShotTaken> {
    let [
        Argument::Uint(number),
        Argument::Object(output),
        Argument::Uint(width),
        Argument::Uint(height),
        Argument::Fd(small),
        Argument::Fd(picture),
        Argument::Str(Some(path)),
    ] = args
    else {
        return None;
    };
    Some(ShotTaken {
        number: *number,
        screen: output.into(),
        size: (*width, *height),
        small: held_in(small)?,
        png: held_in(picture)?,
        path: string(path),
    })
}

impl Hears for ShotsTold {
    fn of(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<ShotsTold> {
        match (opcode, args) {
            (
                shots::BAR,
                [
                    Argument::Object(output),
                    Argument::Uint(of),
                    Argument::Uint(delay),
                    Argument::Uint(pointer),
                    Argument::Uint(shadow),
                    Argument::Uint(stays),
                ],
            ) => {
                let (of, delay) = (Shot::of(*of)?, *delay);
                let [pointer, shadow, stays] = [pointer, shadow, stays].map(|is| *is != 0);
                let choices = ShotChoices { of, delay, pointer, shadow, stays };
                Some(ShotsTold::Bar(output.into(), choices))
            }
            (shots::NO_BAR, []) => Some(ShotsTold::NoBar),
            (shots::TAKEN, args) => taken_of(args).map(ShotsTold::Taken),
            (shots::SAVED, [Argument::Uint(number), Argument::Str(Some(path))]) => {
                let path = Some(string(path)).filter(|path| !path.is_empty());
                Some(ShotsTold::Saved(*number, path))
            }
            (shots::PUT_AWAY, [Argument::Uint(number)]) => Some(ShotsTold::PutAway(*number)),
            _ => None,
        }
    }
}

/// The bar of the pictures of the screen. Dropping it has the window server
/// draw its own.
#[derive(Debug)]
pub struct Shots {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<ShotsTold>>,
}

impl Shots {
    /// What the window server told since this was last asked, in its order.
    pub fn told(&self) -> Vec<ShotsTold> {
        self.heard.take()
    }

    /// Chooses `choice` for the picture, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn choose(&self, choice: ShotChoice, serial: u32) -> Result<(), NotSent> {
        let (choice, value) = choice.written();
        self.send(shots::CHOOSE, [choice, value, serial].map(Argument::Uint))
    }

    /// Takes the picture, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn take(&self, serial: u32) -> Result<(), NotSent> {
        self.send(shots::TAKE, [Argument::Uint(serial)])
    }

    /// Takes none, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn leave(&self, serial: u32) -> Result<(), NotSent> {
        self.send(shots::LEAVE, [Argument::Uint(serial)])
    }

    /// Has the file of the picture `number` written now, for the input event
    /// of `serial`: [`ShotsTold::Saved`] answers.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn save(&self, number: u32, serial: u32) -> Result<(), NotSent> {
        self.send(shots::SAVE, [number, serial].map(Argument::Uint))
    }

    fn send<const N: usize>(&self, opcode: u16, args: [Arg; N]) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }
}

impl Drop for Shots {
    fn drop(&mut self) {
        // A connection that is gone took the object with it.
        let _ = self.send(DESTROY, []);
    }
}

impl Hears for SceneTold {
    fn of(opcode: u16, _args: &[Argument<ObjectId, OwnedFd>]) -> Option<SceneTold> {
        match opcode {
            scene::ARRIVED => Some(SceneTold::Arrived),
            scene::LEFT => Some(SceneTold::Left),
            scene::CLOSED => Some(SceneTold::Closed),
            _ => None,
        }
    }
}

/// A view of the windows of a screen. Dropping it has them in their places
/// at once.
#[derive(Debug)]
pub struct Scene {
    backend: Backend,
    object: ObjectId,
    heard: Arc<Heard<SceneTold>>,
}

impl Scene {
    fn send(&self, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// What the window server told since this was last asked, in the
    /// order it was told.
    pub fn told(&self) -> Vec<SceneTold> {
        self.heard.take()
    }

    /// Has a window go to `target` with the next commit.
    ///
    /// # Errors
    ///
    /// When the scene or the window is gone.
    pub fn set_target(&self, target: Target, windows: &Windows) -> Result<(), NotSent> {
        let object = Argument::Object(windows.object(target.window).ok_or(NotSent::Gone)?);
        let args = [object].into_iter().chain(boxed(target.place, target.strength));
        self.send(scene::SET_TARGET, args)
    }

    /// Has the window `id` show no more from the next commit.
    ///
    /// # Errors
    ///
    /// As [`Scene::set_target`].
    pub fn unset_target(&self, id: u64, windows: &Windows) -> Result<(), NotSent> {
        let object = windows.object(id).ok_or(NotSent::Gone)?;
        self.send(scene::UNSET_TARGET, [Argument::Object(object)])
    }

    /// Has the window `id` over the others from the next commit.
    ///
    /// # Errors
    ///
    /// As [`Scene::set_target`].
    pub fn set_front(&self, id: u64, windows: &Windows) -> Result<(), NotSent> {
        let object = windows.object(id).ok_or(NotSent::Gone)?;
        self.send(scene::SET_FRONT, [Argument::Object(object)])
    }

    /// Has `strength` of [`WHOLE`] show of the picture behind the windows
    /// from the next commit.
    ///
    /// # Errors
    ///
    /// When the scene is gone.
    pub fn set_ground(&self, strength: u32) -> Result<(), NotSent> {
        self.send(scene::SET_GROUND, [Argument::Uint(strength.min(WHOLE))])
    }

    /// Moves the windows to their targets in `duration_ms` milliseconds.
    ///
    /// # Errors
    ///
    /// When the scene is gone.
    pub fn commit(&self, duration_ms: u32) -> Result<(), NotSent> {
        self.send(scene::COMMIT, [Argument::Uint(duration_ms.min(MOVE_MOST_MS))])
    }

    /// Moves the windows back to their places in `duration_ms`
    /// milliseconds, which [`SceneTold::Left`] answers.
    ///
    /// # Errors
    ///
    /// When the scene is gone.
    pub fn leave(&self, duration_ms: u32) -> Result<(), NotSent> {
        self.send(scene::LEAVE, [Argument::Uint(duration_ms.min(MOVE_MOST_MS))])
    }
}

impl Drop for Scene {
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
    /// What became of it.
    pub phase: Phase,
    /// The number of the taskbar's button, the place of one of the person's
    /// own in their list, for a key that chooses how many steps on the first
    /// choice is, or 0.
    pub number: i32,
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
                    Argument::Uint(phase),
                    Argument::Int(number),
                    Argument::Uint(serial),
                    Argument::Object(output),
                ],
            ) => Key::of(*kind).zip(Phase::of(*phase)).map(|(key, phase)| Pressed {
                key,
                phase,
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

impl Window {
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
            (window::GROUP, &[Argument::Uint(group)]) => self.group = group,
            (window::PROGRESS, &[Argument::Uint(kind), Argument::Uint(done)]) => {
                self.progress = (Progress::of(kind).unwrap_or_default(), done.min(WHOLE));
            }
            (window::BADGE, &[Argument::Uint(count)]) => self.badge = count,
            (window::NUMBER, &[Argument::Uint(high), Argument::Uint(low)]) => {
                self.number = long(high, low);
            }
            _ => {}
        }
    }
}

/// An icon that the window server asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconWanted {
    /// The ID of the app's launcher.
    pub app: String,
    /// How many pixels it is wide and high, from 1 to [`ICON_SIDE_MOST`].
    pub side: u32,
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
    /// The icons that were asked for since the program last took them.
    icons: Vec<IconWanted>,
}

impl Saying {
    fn hear(&mut self, opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) {
        match (opcode, args) {
            (
                windows::DESKTOPS,
                [Argument::Object(output), Argument::Array(row), Argument::Uint(shown)],
            ) => {
                let (numbers, _) = row.as_chunks::<4>();
                let row = numbers.iter().map(|number| u32::from_ne_bytes(*number)).collect();
                let screen = ScreenId::from(output);
                match self.desktops.iter_mut().find(|known| known.screen == screen) {
                    Some(known) => (known.row, known.shown) = (row, *shown),
                    None => {
                        self.desktops.push(Desktops {
                            screen,
                            row,
                            shown: *shown,
                            arranged: false,
                            layouts: Vec::new(),
                        });
                    }
                }
            }
            (
                windows::ARRANGED,
                [Argument::Object(output), Argument::Uint(arranged), Argument::Uint(layouts)],
            ) => {
                let screen = ScreenId::from(output);
                let known = self.desktops.iter_mut().find(|known| known.screen == screen);
                if let Some(known) = known {
                    known.arranged = *arranged != 0;
                    known.layouts = Layout::held(*layouts).collect();
                }
            }
            (windows::DONE, []) => {
                let windows = self.windows.values().map(|(_, window)| window.clone()).collect();
                self.whole = Arc::new(List { windows, desktops: self.desktops.clone() });
                self.batches += 1;
            }
            (windows::ICON_WANTED, [Argument::Str(Some(app)), Argument::Uint(side)])
                if (1..=ICON_SIDE_MOST).contains(side) =>
            {
                self.icons.push(IconWanted { app: string(app), side: *side });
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

    /// The object of the window `id`: a window that is gone has none.
    fn object(&self, id: u64) -> Option<ObjectId> {
        locked(&self.kept.0).windows.get(&id).map(|(object, _)| object.clone())
    }

    /// Sends a request of the window `id`.
    fn of(&self, id: u64, opcode: u16, args: impl IntoIterator<Item = Arg>) -> Result<(), NotSent> {
        let object = self.object(id).ok_or(NotSent::Gone)?;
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

    /// The icons that were asked for since this was last asked, for
    /// [`Windows::set_icon`] or [`Windows::no_icon`].
    pub fn icons_wanted(&self) -> Vec<IconWanted> {
        core::mem::take(&mut locked(&self.kept.0).icons)
    }

    /// Gives the icon of the app of the launcher `app`, which is `side`
    /// pixels wide and high: `file` is a sealed memory file that begins
    /// with its rows, of pixels `0xAARRGGBB` with the colors multiplied by
    /// the alpha.
    ///
    /// # Errors
    ///
    /// [`NotSent::TooLong`] when the ID is over [`ID_MOST`] bytes, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn set_icon(&self, app: &str, side: u32, file: BorrowedFd<'_>) -> Result<(), NotSent> {
        if app.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        let args = [text(app), Argument::Uint(side), Argument::Fd(file.as_raw_fd())];
        self.send(windows::SET_ICON, args)
    }

    /// Says that the app of the launcher `app` has no icon.
    ///
    /// # Errors
    ///
    /// As [`Windows::set_icon`].
    pub fn no_icon(&self, app: &str) -> Result<(), NotSent> {
        if app.len() > ID_MOST {
            return Err(NotSent::TooLong);
        }
        self.send(windows::NO_ICON, [text(app)])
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

    /// Has the window `id` show in its place with the others of its screen
    /// as outlines, or no more.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn peek(&self, id: u64, on: bool) -> Result<(), NotSent> {
        self.of(id, window::PEEK, [Argument::Uint(u32::from(on))])
    }

    /// Opens the menu of the window `id` at the place `at` of the screen
    /// `output`, for the input event of `serial`.
    ///
    /// # Errors
    ///
    /// As [`Windows::activate`].
    pub fn open_menu(
        &self,
        id: u64,
        output: &ObjectId,
        at: (i32, i32),
        serial: u32,
    ) -> Result<(), NotSent> {
        let args = [
            Argument::Object(output.clone()),
            Argument::Int(at.0),
            Argument::Int(at.1),
            Argument::Uint(serial),
        ];
        self.of(id, window::OPEN_MENU, args)
    }

    /// Has one more desktop on the screen `output`, behind its last one.
    ///
    /// # Errors
    ///
    /// When an object is gone, as for the requests below.
    pub fn add_desktop(&self, output: &ObjectId) -> Result<(), NotSent> {
        self.send(windows::ADD_DESKTOP, [Argument::Object(output.clone())])
    }

    /// Closes `desktop` of the screen `output`.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn close_desktop(&self, output: &ObjectId, desktop: u32) -> Result<(), NotSent> {
        let args = [Argument::Object(output.clone()), Argument::Uint(desktop)];
        self.send(windows::CLOSE_DESKTOP, args)
    }

    /// Puts `desktop` of the screen `output` at the place `to` of the row.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn move_desktop(&self, output: &ObjectId, desktop: u32, to: u32) -> Result<(), NotSent> {
        let args = [Argument::Object(output.clone()), Argument::Uint(desktop), Argument::Uint(to)];
        self.send(windows::MOVE_DESKTOP, args)
    }

    /// Calls `desktop` of the screen `output` by `name`, or by its number
    /// for none. Of more than [`NAME_MOST`] bytes it is sent the first, and
    /// a control character is a space.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn name_desktop(&self, output: &ObjectId, desktop: u32, name: &str) -> Result<(), NotSent> {
        let args = [
            Argument::Object(output.clone()),
            Argument::Uint(desktop),
            text(&cut(name, NAME_MOST)),
        ];
        self.send(windows::NAME_DESKTOP, args)
    }

    /// Lays the windows of the screen `output` into `layout`, or with none
    /// puts them back.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn arrange(&self, output: &ObjectId, layout: Option<Layout>) -> Result<(), NotSent> {
        let number = layout.map_or(0, |layout| layout as u32);
        let args = [Argument::Object(output.clone()), Argument::Uint(number)];
        self.send(windows::ARRANGE, args)
    }

    /// Shows the windows of `group` ([`Window::group`]) for the input event
    /// of `serial`.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn show_group(&self, group: u32, serial: u32) -> Result<(), NotSent> {
        self.send(windows::SHOW_GROUP, [Argument::Uint(group), Argument::Uint(serial)])
    }

    /// Has every window of the screen `output` show as an outline, or no
    /// more.
    ///
    /// # Errors
    ///
    /// As [`Windows::add_desktop`].
    pub fn look_through(&self, output: &ObjectId, through: bool) -> Result<(), NotSent> {
        let args = [Argument::Object(output.clone()), Argument::Uint(u32::from(through))];
        self.send(windows::LOOK_THROUGH, args)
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
    use crate::shell::state;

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
    fn what_came_of_a_clients_acts_is_told_and_a_later_outcome_is_a_refusal() {
        let (backend, _theirs) = connected();
        let heard = Arc::new(Heard::<Told>::default());
        for args in [[7, 0], [8, 3], [9, 77]] {
            heard.clone().event(&backend, event(manager::ACTED, uints(&args)));
        }
        let acted = |serial, outcome| Told::Acted { serial, outcome };
        assert_eq!(
            heard.take(),
            [acted(7, Acted::Done), acted(8, Acted::NotOpened), acted(9, Acted::Refused)]
        );
        let (ours, _theirs) = UnixStream::pair().unwrap();
        heard.clone().event(&backend, event(manager::CALLS, vec![Argument::Fd(ours.into())]));
        let [Told::Calls(calls)] = &heard.take()[..] else { panic!("no connection") };
        assert!(calls.take().is_some() && calls.take().is_none());
    }

    #[test]
    fn a_key_the_desktop_does_not_know_is_passed_over() {
        let key = |kind: u32, phase: u32, number: i32| {
            let args = vec![
                Argument::Uint(kind),
                Argument::Uint(phase),
                Argument::Int(number),
                Argument::Uint(9),
                Argument::Object(ObjectId::null()),
            ];
            let pressed = Pressed::of(keys::KEY, &args)?;
            Some((pressed.key, pressed.phase, pressed.number, pressed.serial))
        };
        assert_eq!(key(Key::App as u32, 0, 3), Some((Key::App, Phase::Pressed, 3, 9)));
        assert_eq!(key(Key::Switch as u32, 1, -1), Some((Key::Switch, Phase::Held, -1, 9)));
        assert_eq!((key(99, 0, 3), key(Key::App as u32, 99, 3)), (None, None));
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
    fn a_window_says_its_group_its_progress_and_what_waits_in_its_app() {
        let mut one = Window::default();
        one.hear(window::GROUP, &uints(&[4]));
        one.hear(window::PROGRESS, &uints(&[Progress::Normal as u32, 420]));
        one.hear(window::BADGE, &uints(&[12]));
        one.hear(window::NUMBER, &uints(&[1, 2]));
        assert_eq!(one.number, (1 << 32) + 2);
        assert_eq!((one.group, one.progress, one.badge), (4, (Progress::Normal, 420), 12));
        one.hear(window::PROGRESS, &uints(&[99, 7000]));
        assert_eq!(one.progress, (Progress::None, WHOLE));
    }

    #[test]
    fn the_desktops_of_a_screen_come_in_their_order_with_the_numbers_they_keep() {
        let mut saying = Saying::default();
        let screen = || Argument::Object(ObjectId::null());
        let row = |numbers: &[u32]| {
            Argument::Array(Box::new(numbers.iter().flat_map(|n| n.to_ne_bytes()).collect()))
        };
        let offered = Layout::Halves.bit() | Layout::Middle.bit() | 1 | 1 << 31;
        let arranged = || [screen(), Argument::Uint(1), Argument::Uint(offered)];
        saying.hear(windows::ARRANGED, &arranged());
        assert_eq!(saying.desktops, [], "a screen is named by its desktops first");
        saying.hear(windows::DESKTOPS, &[screen(), row(&[3, 1]), Argument::Uint(1)]);
        saying.hear(windows::ARRANGED, &arranged());
        saying.hear(windows::DESKTOPS, &[screen(), row(&[1, 3, 4]), Argument::Uint(0)]);
        let [known] = &saying.desktops[..] else { panic!("{:?}", saying.desktops) };
        assert_eq!((&known.row[..], known.shown, known.arranged), (&[1, 3, 4][..], 0, true));
        assert_eq!(known.layouts, [Layout::Halves, Layout::Middle], "a bit of none is passed over");
        assert_eq!(known.count(), 3);
    }

    #[test]
    fn what_is_too_long_or_of_a_window_that_is_gone_is_not_sent() {
        let (backend, _theirs) = connected();
        let object = ObjectId::null();
        let shell = Shell { backend, object: object.clone(), heard: Arc::default() };
        let long = "x".repeat(ID_MOST + 1);
        assert_eq!(shell.launch(1, &long, "", "", How::Person, 1), Err(NotSent::TooLong));
        assert_eq!(shell.launch(1, "help", &long, "", How::Person, 1), Err(NotSent::TooLong));
        let deep = "/x".repeat(FOLDER_MOST / 2 + 1);
        assert_eq!(shell.launch(1, "help", "", &deep, How::Person, 1), Err(NotSent::TooLong));
        let named = shell.surface(&object, &object, Layer::Panel, &"x".repeat(NAME_MOST + 1));
        assert_eq!(named.err(), Some(NotSent::TooLong));
        assert_eq!(shell.pong(1), Err(NotSent::Gone));
        let windows = Windows { backend: shell.backend.clone(), object, kept: Arc::default() };
        assert_eq!(windows.activate(1, 1), Err(NotSent::Gone));
        assert_eq!(windows.no_icon(&long), Err(NotSent::TooLong));
        assert_eq!(windows.no_icon("help"), Err(NotSent::Gone));
    }

    #[test]
    fn the_icons_asked_for_are_taken_once_and_one_of_no_size_is_passed_over() {
        let kept = Arc::new(Kept::default());
        let ask = |app: &str, side| {
            let app = Argument::Str(Some(Box::new(CString::new(app).unwrap())));
            locked(&kept.0).hear(windows::ICON_WANTED, &[app, Argument::Uint(side)]);
        };
        ask("atlas", 16);
        ask("atlas", 0);
        ask("atlas", ICON_SIDE_MOST + 1);
        ask("org.dukovo.mosaic/main", ICON_SIDE_MOST);
        let (backend, _theirs) = connected();
        let windows = Windows { backend, object: ObjectId::null(), kept: kept.clone() };
        let wanted = |app: &str, side| IconWanted { app: app.into(), side };
        let both = [wanted("atlas", 16), wanted("org.dukovo.mosaic/main", ICON_SIDE_MOST)];
        assert_eq!(windows.icons_wanted(), both);
        assert_eq!(windows.icons_wanted(), []);
    }
}
