// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The connection to windowd and its test input: binding the global,
//! sending input and waiting for the windows to be as a test wants.

use std::fmt;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use sysapi::desktop;
use sysapi::poll::wait_readable;
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle};
use window_protocols::client::{
    FramesSaid, Global, NotSent, TestInput, TextInputSaid, TreeSaid, WindowsSaid,
};

/// Why the driver cannot go on.
#[derive(Debug)]
pub enum Error {
    /// There is no window server to connect to.
    NoServer(String),
    /// The window server does not offer the test input: it is the one
    /// of a release image.
    NoTestInput,
    /// The window server's test input is of version 1, which cannot
    /// give a window's tree.
    NoTrees,
    /// The window server's test input is older than version 3, which
    /// plays no input method.
    NoTextInput,
    /// The window server's test input is older than version 4, which says
    /// nothing of the machine's power.
    NoPower,
    /// The window server's test input is older than version 5, which has
    /// no touchpad.
    NoFingers,
    /// The window server's test input is older than version 6, which counts
    /// no frames.
    NoFrames,
    /// The window server's test input is older than version 7, which has no
    /// mouse.
    NoMouse,
    /// The window server gave no answer in time.
    Silent,
    /// The window server is gone.
    Gone,
    /// The window server ended the connection, with this reason.
    Refused(String),
    /// Reading or writing the connection failed.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoServer(why) => write!(
                f,
                "cannot connect to the window server: {why} (WAYLAND_DISPLAY names its socket \
                 in XDG_RUNTIME_DIR; without it, you have to be signed in at the screen)"
            ),
            Error::NoTestInput => f.write_str(
                "the window server offers no test input: only the windowd of a test image does",
            ),
            Error::NoTrees => f.write_str(
                "the window server's test input is of version 1, which gives no window's tree",
            ),
            Error::NoTextInput => f.write_str(
                "the window server's test input is older than version 3, which has no text input",
            ),
            Error::NoPower => f.write_str(
                "the window server's test input is older than version 4, which has no power",
            ),
            Error::NoFingers => f.write_str(
                "the window server's test input is older than version 5, which has no fingers",
            ),
            Error::NoFrames => f.write_str(
                "the window server's test input is older than version 6, which counts no frames",
            ),
            Error::NoMouse => f.write_str(
                "the window server's test input is older than version 7, which has no mouse",
            ),
            Error::Silent => f.write_str("the window server did not answer in time"),
            Error::Gone => f.write_str("the window server is gone"),
            Error::Refused(why) => write!(f, "the window server refused: {why}"),
            Error::Io(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Why a request of the input method was not sent: a window server of
    /// a version before text input says so, where `From` names the tree.
    pub fn of_text_input(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoTextInput,
            other => Error::from(other),
        }
    }

    /// Why the power was not sent: a window server of a version before it
    /// says so.
    pub fn of_power(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoPower,
            other => Error::from(other),
        }
    }

    /// Why the fingers were not sent: a window server of a version before
    /// them says so.
    pub fn of_fingers(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoFingers,
            other => Error::from(other),
        }
    }

    /// Why the mouse was not moved: a window server of a version before it
    /// says so.
    pub fn of_mouse(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoMouse,
            other => Error::from(other),
        }
    }

    /// Why the frames were not asked for: a window server of a version
    /// before them says so.
    pub fn of_frames(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoFrames,
            other => Error::from(other),
        }
    }
}

impl From<NotSent> for Error {
    fn from(why: NotSent) -> Error {
        match why {
            NotSent::Older => Error::NoTrees,
            _ => Error::Gone,
        }
    }
}

/// What the window server's registry offered.
#[derive(Debug, Default)]
struct Offered {
    test_input: Option<Global>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Offered {
    fn event(
        offered: &mut Offered,
        _registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Offered>,
    ) {
        let wl_registry::Event::Global { name, interface, version } = event else { return };
        if interface == window_protocols::test_input::TEST_INPUT.name {
            offered.test_input = Some((name, version));
        }
    }
}

/// What a lost connection is said to be.
fn gone(error: WaylandError) -> Error {
    use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
    match error {
        WaylandError::Io(error)
            if matches!(
                error.kind(),
                BrokenPipe | ConnectionAborted | ConnectionReset | UnexpectedEof
            ) =>
        {
            Error::Gone
        }
        WaylandError::Io(error) => Error::Io(error),
        WaylandError::Protocol(error) => Error::Refused(error.message),
    }
}

fn dispatching(error: DispatchError) -> Error {
    match error {
        DispatchError::Backend(error) => gone(error),
        DispatchError::BadMessage { .. } => Error::Gone,
    }
}

/// A test program's connection to the window server, with the test
/// input bound.
#[derive(Debug)]
pub struct Driver {
    connection: Connection,
    queue: EventQueue<Offered>,
    offered: Offered,
    input: TestInput,
}

impl Driver {
    /// Connects to the window server the environment names
    /// (`WAYLAND_DISPLAY`), or else to that of the newest desktop the
    /// person is signed in to, binds the test input and takes in the
    /// first batch of events: the windows that are mapped.
    ///
    /// # Errors
    ///
    /// When there is no window server, or it offers no test input.
    pub fn connect() -> Result<Driver, Error> {
        let named = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
        if !named && let Some(stream) = desktop::connect_newest(desktop::WINDOW_SERVER_SOCKET) {
            return Driver::from_socket(stream);
        }
        let connection =
            Connection::connect_to_env().map_err(|why| Error::NoServer(why.to_string()))?;
        Driver::start(connection)
    }

    /// Takes the window server on the other end of `stream`: the
    /// connection a test makes without an environment.
    ///
    /// # Errors
    ///
    /// When the window server offers no test input.
    pub fn from_socket(stream: UnixStream) -> Result<Driver, Error> {
        let connection = Connection::from_socket(stream).map_err(|_| Error::Gone)?;
        Driver::start(connection)
    }

    fn start(connection: Connection) -> Result<Driver, Error> {
        let mut queue = connection.new_event_queue();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let mut offered = Offered::default();
        queue.roundtrip(&mut offered).map_err(dispatching)?;
        let global = offered.test_input.ok_or(Error::NoTestInput)?;
        let input = TestInput::bind(&connection.backend(), &registry.id(), global)?;
        let mut driver = Driver { connection, queue, offered, input };
        // The window server answers the bind with the first batch, a
        // moment after it answers the first request for a reply.
        driver.finish()?;
        Ok(driver)
    }

    /// The test input, to press keys and move the pointer with.
    pub fn input(&self) -> &TestInput {
        &self.input
    }

    /// What the window server said of the windows, as of the last batch
    /// it ended with `done`.
    pub fn said(&self) -> WindowsSaid {
        self.input.said()
    }

    /// Has what was asked for go to the window server now, and waits for no
    /// answer.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn flush(&self) -> Result<(), Error> {
        self.connection.flush().map_err(|_| Error::Gone)
    }

    /// Has the window server read all that was sent and refuse what it
    /// does not take. It answers two requests for a reply in turn, as
    /// the first is answered before the input it follows is done, and a
    /// refusal of that input, such as a character no key types, comes
    /// before the second's answer.
    ///
    /// # Errors
    ///
    /// The window server's reason, if it ended the connection.
    pub fn finish(&mut self) -> Result<(), Error> {
        for _ in 0..2 {
            self.queue.roundtrip(&mut self.offered).map_err(dispatching)?;
        }
        Ok(())
    }

    /// The tree of the window `number`, as its program last described
    /// it, or none if the window has none. Waits for the answer for at
    /// most `patience`.
    ///
    /// # Errors
    ///
    /// When the window server is gone, refuses, speaks version 1 of the
    /// test input or does not answer in time.
    pub fn tree(&mut self, number: u32, patience: Duration) -> Result<Option<TreeSaid>, Error> {
        self.input.ask_tree(number)?;
        let until = Instant::now() + patience;
        loop {
            if let Some(answer) = self.input.take_tree(number) {
                return Ok(answer);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Silent);
            }
            self.listen(left)?;
        }
    }

    /// How the screens' frames came since a test last asked.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or its test input is older than
    /// version 6.
    pub fn frames(&mut self) -> Result<FramesSaid, Error> {
        self.input.ask_frames().map_err(Error::of_frames)?;
        self.finish()?;
        self.input.take_frames().ok_or(Error::Silent)
    }

    /// Waits until `found` is given something of what the window server
    /// said of the windows, for at most `patience`. Returns what it
    /// found, or none if the time passed.
    ///
    /// # Errors
    ///
    /// When the window server is gone or refuses.
    pub fn wait_for<T>(
        &mut self,
        patience: Duration,
        mut found: impl FnMut(&WindowsSaid) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        self.wait_until(patience, |input| found(&input.said()))
    }

    /// What the window server says of the text input of the window that
    /// has the keyboard, once that window's program has enabled one:
    /// waits for it for at most `patience`, and returns none if the time
    /// passed.
    ///
    /// # Errors
    ///
    /// When the window server is gone or refuses.
    pub fn wait_for_text_input(
        &mut self,
        patience: Duration,
    ) -> Result<Option<TextInputSaid>, Error> {
        self.wait_until(patience, |input| Some(input.text_input()).filter(|said| said.enabled))
    }

    /// Looks at what the window server said, then waits for more and looks
    /// again, until `found` gives something or `patience` is over.
    fn wait_until<T>(
        &mut self,
        patience: Duration,
        mut found: impl FnMut(&TestInput) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        let until = Instant::now() + patience;
        loop {
            if let Some(found) = found(&self.input) {
                return Ok(Some(found));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.listen(left)?;
        }
    }

    /// Sends what is waiting to go, then takes in what the window server
    /// sent, waiting for at most `patience` for something to come.
    fn listen(&mut self, patience: Duration) -> Result<(), Error> {
        self.queue.dispatch_pending(&mut self.offered).map_err(dispatching)?;
        let Some(reading) = self.queue.prepare_read() else { return Ok(()) };
        self.send_waiting()?;
        if wait_readable(self.connection.as_fd(), patience).map_err(Error::Io)? {
            read(reading)?;
            self.queue.dispatch_pending(&mut self.offered).map_err(dispatching)?;
        }
        Ok(())
    }

    /// Sends the requests that wait in the connection's buffer.
    fn send_waiting(&self) -> Result<(), Error> {
        match self.connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            other => other.map_err(gone),
        }
    }
}

/// Reads what the window server sent. Nothing to read is no failure:
/// another reader of the descriptor took it.
fn read(reading: ReadEventsGuard) -> Result<(), Error> {
    match reading.read() {
        Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
        other => other.map(drop).map_err(gone),
    }
}
