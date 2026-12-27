// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop the rows are played on: the window server this program runs
//! under, the speed apps it starts there, and the keys and the pointer it
//! drives them with (`dukui-driver`'s library).
//!
//! A window is found by its app's ID and a control by its role and name, as
//! a person finds them with a screen reader. All of it is found before a row
//! is measured: asking costs the window server and the app work of its own.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dukui_driver::command::{self, Button};
use dukui_driver::keys::chord;
use dukui_driver::tree::{self, Found};
use dukui_driver::{Driver, Error};
use window_protocols::client::{FramesSaid, NotSent, TestInput, TreeSaid, WindowsSaid};
use window_protocols::test_input::Axis;
use wire_times::{Relay, Watch, server_socket};

use crate::frames::Listener;
use crate::machine;
use crate::rows::Way;
use crate::shell::{Person, Shell};

/// The folder of the apps as they ship.
pub const SHIPPED: &str = "shipped";

/// The folder of the apps of the measuring build, beside it.
pub const MEASURED: &str = "measured";

/// The window server's program, whose file the machine's processes are
/// searched for.
const WINDOW_SERVER: &str = "windowd";

/// How long an app may take to open, or to show what a row waits for: a
/// million notes are made and sorted within it, on the slowest machine.
const PATIENCE: Duration = Duration::from_mins(2);

/// The relay's socket in the home folder of a row's apps.
const RELAY: &str = "wayland";

/// Has an app of the measuring build take this program, which runs as the
/// same user, for the service that brings the calls of AI clients. As it
/// ships, it would take it for a second launch.
const CALLED_BY_OWN: &str = "DUKUI_CALLED_BY_OWN";

/// Between two looks at a window for something it does not show yet.
const LOOK_AGAIN: Duration = Duration::from_millis(250);

/// How long the window server may take to give a window's tree.
const TREE_PATIENCE: Duration = Duration::from_secs(20);

/// One of the programs the rows measure.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    /// Its file, beside this program's.
    pub file: &'static str,
    /// The app ID its windows have.
    pub app_id: &'static str,
}

/// A program that runs, and ends when this is dropped.
#[derive(Debug)]
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // It may have ended by itself, and there is nothing to kill then.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// An app that runs, and ends when this is dropped.
#[derive(Debug)]
struct App {
    program: Program,
    running: Running,
    /// Where it tells its frames, when they are timed.
    frames: Option<Listener>,
}

/// A place on the desktop, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// From the desktop's left edge.
    pub x: f64,
    /// From its top.
    pub y: f64,
}

/// A window's rectangle on the desktop, without the window server's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// Its top left corner.
    pub corner: Place,
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
}

/// The keys of Alt+Tab: Alt down, Tab down and up, Alt up.
fn alt_tab() -> Result<[(u16, bool); 4], String> {
    let events = chord("Alt+Tab")?.events();
    events.try_into().map_err(|_| "Alt+Tab is not four keys' events".to_owned())
}

/// The desktop, and the apps open on it.
#[derive(Debug)]
pub struct Stage {
    driver: Driver,
    window_server: Vec<u32>,
    programs: PathBuf,
    timed: bool,
    /// How the row that is played is measured.
    way: Way,
    /// The home folder of the row's apps.
    home: PathBuf,
    /// What passes between the row's apps and the window server, when that
    /// is what is timed.
    wire: Option<Watch>,
    /// Whether this program calls the row's apps as AI clients do.
    called: bool,
    /// The sizes the apps are told in place of their own, as `DUKUI_TUNE`
    /// has them, for a sweep.
    pub tune: Option<String>,
    /// The buttons that are down.
    held: Vec<Button>,
    /// Whether two fingers are on the touchpad.
    scrolling: bool,
    apps: Vec<App>,
    /// What works for the row's apps without a window of its own.
    services: Vec<Running>,
    /// The person whose desktop the rows have that have one.
    person: Person,
    shell: Option<Shell>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.apps.clear();
        self.services.clear();
        self.forget_home();
    }
}

impl Stage {
    /// The desktop this program runs under. The apps are started from
    /// `programs`; with `timed` they tell their frames, which only the
    /// measuring build does.
    ///
    /// # Errors
    ///
    /// When the program was not started by a window server with test input.
    pub fn new(programs: &Path, timed: bool) -> Result<Stage, String> {
        let driver = Driver::connect().map_err(|why| why.to_string())?;
        // It is several processes: the one that was started holds the screen,
        // and starts those that serve the windows.
        let window_server = machine::running(&machine::ancestor(WINDOW_SERVER)?)?;
        let programs = programs.into();
        let apps = Vec::new();
        let way = Way::Counted;
        let home = std::env::temp_dir().join(format!("dukui-speed-home-{}", std::process::id()));
        let mut stage = Stage {
            driver,
            window_server,
            programs,
            timed,
            way,
            home,
            wire: None,
            called: false,
            tune: None,
            held: Vec::new(),
            scrolling: false,
            apps,
            services: Vec::new(),
            person: Person::default(),
            shell: None,
        };
        stage.send(|input| input.want_trees(false))?;
        Ok(stage)
    }

    /// Puts the pointer where no window opens, so that a row does not find it
    /// where the one before left it: a window that opens under the pointer
    /// draws more.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn put_pointer_away(&mut self) -> Result<(), String> {
        self.point(Place { x: 1.0, y: 1.0 })
    }

    /// How the row that is played is measured.
    pub fn way(&self) -> Way {
        self.way
    }

    /// Readies the desktop for a row that is measured in the way `way`. Its
    /// apps get a new home folder, as an app comes back with what its last
    /// run kept there, such as how far down a list was.
    ///
    /// # Errors
    ///
    /// When the folder cannot be made, or the window server is gone.
    pub fn begin(&mut self, way: Way) -> Result<(), String> {
        self.way = way;
        self.services.clear();
        self.forget_home();
        std::fs::create_dir(&self.home).map_err(|why| format!("{}: {why}", self.home.display()))?;
        // The last row's relay takes its socket away, which has the same path.
        self.wire = None;
        self.called = false;
        self.person.files = 0;
        self.wire = (way == Way::Wire).then(|| self.new_wire()).transpose()?;
        self.put_pointer_away()
    }

    /// Has the apps opened from here on take calls from this program, as
    /// they do from the service of AI clients, until the row ends. Returns
    /// the socket at which `program` does.
    ///
    /// # Errors
    ///
    /// When there is no folder for the socket.
    pub fn take_calls(&mut self, program: Program) -> Result<PathBuf, String> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
        self.called = true;
        Ok(Path::new(&folder).join("dukui").join(format!("{}.sock", program.app_id)))
    }

    /// A relay for the row's apps to come through, at a socket in their home
    /// folder.
    fn new_wire(&self) -> Result<Watch, String> {
        let env = std::env::var_os;
        let server = server_socket(env("WAYLAND_DISPLAY"), env("XDG_RUNTIME_DIR"))?;
        let socket = self.home.join(RELAY);
        let relay = Relay::start(&socket, &server);
        relay.map(Watch::new).map_err(|why| format!("{}: {why}", socket.display()))
    }

    /// What passes between the row's apps and the window server.
    ///
    /// # Errors
    ///
    /// When the row is not timed by it.
    pub fn wire(&mut self) -> Result<&mut Watch, String> {
        self.wire.as_mut().ok_or_else(|| "the row's apps come through no relay".to_owned())
    }

    /// Removes the home folder of the last row's apps.
    fn forget_home(&self) {
        // There is none before the first row, and one that stays is told by
        // `begin`.
        let _ = std::fs::remove_dir_all(&self.home);
    }

    /// The home folder of the row's apps, which is new for each row.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Starts the program `file` with `args`, which works for the row's apps
    /// and ends with the row, also when they are closed before. Returns its
    /// process.
    ///
    /// # Errors
    ///
    /// When it does not start.
    pub fn serve(&mut self, file: &str, args: &[&str]) -> Result<u32, String> {
        let path = self.programs.join(file);
        let mut command = Command::new(&path);
        command.args(args).env("HOME", &self.home).stdin(Stdio::null());
        let child = command.spawn().map_err(|why| format!("{}: {why}", path.display()))?;
        let process = child.id();
        self.services.push(Running(child));
        Ok(process)
    }

    /// The window server's processes.
    pub fn window_server(&self) -> &[u32] {
        &self.window_server
    }

    /// The processes of the apps that run, in the order they were opened.
    pub fn apps(&self) -> Vec<u32> {
        self.apps.iter().map(|app| app.running.0.id()).collect()
    }

    /// Where the open apps tell their frames, if they do, and after them
    /// the desktop.
    pub fn frames(&self) -> impl Iterator<Item = &Listener> {
        let apps = self.apps.iter().filter_map(|app| app.frames.as_ref());
        apps.chain(self.shell().and_then(|shell| shell.frames.as_ref()))
    }

    /// Has `count` files on the desktops that start from here on, until the
    /// row ends.
    pub fn have_on_desktop(&mut self, count: u32) {
        self.person.files = count;
    }

    /// Starts the desktop, until the row ends: the taskbar, the Super menu
    /// and the other panels, of a person with 500 apps. Its process is there
    /// when this returns.
    ///
    /// # Errors
    ///
    /// When it does not start.
    pub fn start_shell(&mut self) -> Result<(), String> {
        self.end_shell()?;
        let shell = self.person.show_desktop(self.server()?, self.timed)?;
        self.shell = Some(shell);
        Ok(())
    }

    /// Ends the desktop before the row does.
    ///
    /// # Errors
    ///
    /// When it does not end.
    pub fn end_shell(&mut self) -> Result<(), String> {
        self.shell.take().map_or(Ok(()), Shell::end)
    }

    /// The desktop, if the row has started one.
    pub fn shell(&self) -> Option<&Shell> {
        self.shell.as_ref()
    }

    /// The file of `program`.
    pub fn file(&self, program: Program) -> PathBuf {
        self.programs.join(program.file)
    }

    /// Starts `program` with `args` and waits for its first window.
    /// Returns the window's number.
    ///
    /// # Errors
    ///
    /// When it does not start, or shows no window in time.
    pub fn open(&mut self, program: Program, args: &[&str]) -> Result<u32, String> {
        let path = self.file(program);
        self.start(&path, program, args, &[])
    }

    /// As [`open`](Stage::open), for the app of the measuring build with `env`
    /// set, also where the rows run the apps as they ship: only that build
    /// reads what `env` says.
    ///
    /// # Errors
    ///
    /// As [`open`](Stage::open).
    pub fn open_measuring(
        &mut self,
        program: Program,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<u32, String> {
        let path = self.programs.with_file_name(MEASURED).join(program.file);
        self.start(&path, program, args, env)
    }

    fn start(
        &mut self,
        path: &Path,
        program: Program,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<u32, String> {
        let before = self.windows(program);
        let mut command = self.command(path, args);
        command.envs(env.iter().copied());
        let frames = if self.timed { Some(Listener::new(program.file)?) } else { None };
        if let Some(frames) = &frames {
            command.env("DUKUI_MEASURE", frames.path());
        }
        let child = command.spawn().map_err(|why| format!("{}: {why}", path.display()))?;
        self.apps.push(App { program, running: Running(child), frames });
        self.new_window(program, &before)
    }

    /// Starts `program`, which runs, once more with `args`, as the desktop
    /// does when a person opens it again: the new process has the one that
    /// runs open a window, and ends. Returns the window's number.
    ///
    /// # Errors
    ///
    /// When it does not start, shows no window in time, or does not end.
    pub fn open_again(&mut self, program: Program, args: &[&str]) -> Result<u32, String> {
        let path = self.file(program);
        let before = self.windows(program);
        let child = self.command(&path, args).spawn();
        let mut again = Running(child.map_err(|why| format!("{}: {why}", path.display()))?);
        let window = self.new_window(program, &before)?;
        let until = Instant::now() + PATIENCE;
        while again.0.try_wait().map_err(|why| why.to_string())?.is_none() {
            if Instant::now() >= until {
                return Err(format!("{} runs twice", program.file));
            }
            std::thread::sleep(LOOK_AGAIN);
        }
        Ok(window)
    }

    /// The command that starts the app at `path` on this stage.
    fn command(&self, path: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(path);
        command.args(args).env("HOME", &self.home).stdin(Stdio::null());
        // It is set for the desktop.
        command.env_remove("DUKUI_MEASURE");
        if self.called {
            command.env(CALLED_BY_OWN, "1");
        }
        if let Some(sizes) = &self.tune {
            command.env("DUKUI_TUNE", sizes);
        }
        if self.wire.is_some() {
            // A connection handed down would go around the relay.
            command.env("WAYLAND_DISPLAY", self.home.join(RELAY)).env_remove("WAYLAND_SOCKET");
        }
        command
    }

    /// Lets go of what the row held, ends every app, and waits for their
    /// windows to go.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn close(&mut self) -> Result<(), String> {
        // A button that stays down would make the next row's click none.
        for button in self.held.clone() {
            self.button(button, false)?;
        }
        if self.scrolling {
            self.fingers(0.0)?;
        }
        let ids: Vec<&str> = self.apps.iter().map(|app| app.program.app_id).collect();
        self.apps.clear();
        self.end_shell()?;
        self.wait_until_gone(&ids)
    }

    /// Ends the app that was opened last, and waits for its windows to go.
    ///
    /// # Errors
    ///
    /// When none is open, or the window server is gone.
    pub fn close_last(&mut self) -> Result<(), String> {
        let app = self.apps.pop().ok_or("no app is open")?;
        let id = app.program.app_id;
        drop(app);
        self.wait_until_gone(&[id])
    }

    /// Waits until no window is one of the apps `ids`.
    fn wait_until_gone(&mut self, ids: &[&str]) -> Result<(), String> {
        let gone = self
            .driver
            .wait_for(PATIENCE, |said| {
                said.windows
                    .iter()
                    .all(|window| !ids.contains(&window.app_id.as_str()))
                    .then_some(())
            })
            .map_err(|why| why.to_string())?;
        gone.ok_or_else(|| "an app that ended still has a window".to_owned())
    }

    /// How the frames of the screens came since this was last asked, as the
    /// window server counts them.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn screen_frames(&mut self) -> Result<FramesSaid, String> {
        self.driver.frames().map_err(|why| why.to_string())
    }

    /// The numbers of the windows of `program` that are mapped.
    pub fn windows(&self, program: Program) -> Vec<u32> {
        let said = self.driver.said();
        let of_app = said.windows.iter().filter(|window| window.app_id == program.app_id);
        of_app.map(|window| window.number).collect()
    }

    /// Waits for a window of `program` that is not one of `before`. Returns
    /// its number.
    ///
    /// # Errors
    ///
    /// When none comes in time.
    pub fn new_window(&mut self, program: Program, before: &[u32]) -> Result<u32, String> {
        let found = self.driver.wait_for(PATIENCE, |said| {
            let new = said
                .windows
                .iter()
                .find(|window| window.app_id == program.app_id && !before.contains(&window.number));
            new.map(|window| window.number)
        });
        found.map_err(|why| why.to_string())?.ok_or_else(|| {
            format!("{} showed no window in {PATIENCE:?}: {}", program.file, self.standing())
        })
    }

    /// Waits for `window` to be gone.
    ///
    /// # Errors
    ///
    /// When it stays.
    pub fn wait_closed(&mut self, window: u32) -> Result<(), String> {
        let gone = |said: &WindowsSaid| {
            said.windows.iter().all(|other| other.number != window).then_some(())
        };
        self.driver
            .wait_for(PATIENCE, gone)
            .map_err(|why| why.to_string())?
            .ok_or_else(|| format!("a window stayed open: {}", self.standing()))
    }

    /// Brings `window`, which shows what it holds, in front of the window
    /// that has the keyboard, with Alt+Tab as a person would, and waits until
    /// it has it. A window that opens soon after what asked for it has taken
    /// the keyboard by itself; one that opens long after does not, and may be
    /// under the one that has it (windowd(1)).
    ///
    /// # Errors
    ///
    /// When it does not get it in time.
    pub fn bring_forward(&mut self, window: u32) -> Result<(), String> {
        if self.driver.said().active != window {
            self.press("Alt+Tab")?;
        }
        self.wait_active(window)
    }

    /// Waits until no window has the keyboard, as when a panel of the desktop
    /// took it.
    ///
    /// # Errors
    ///
    /// When a window keeps it.
    pub fn wait_for_panel(&mut self) -> Result<(), String> {
        let none = |said: &WindowsSaid| (said.active == 0).then_some(());
        self.driver
            .wait_for(PATIENCE, none)
            .map_err(|why| why.to_string())?
            .ok_or_else(|| format!("no panel took the keyboard: {}", self.standing()))
    }

    /// Waits for `window` to have the keyboard, which a window that opens
    /// takes.
    ///
    /// # Errors
    ///
    /// When it does not get it in time.
    pub fn wait_active(&mut self, window: u32) -> Result<(), String> {
        let active = |said: &WindowsSaid| (said.active == window).then_some(());
        self.driver.wait_for(PATIENCE, active).map_err(|why| why.to_string())?.ok_or_else(|| {
            format!("the window got no keyboard in {PATIENCE:?}: {}", self.standing())
        })
    }

    /// Minimizes `window` with Super+Down, as a person would, once it has the
    /// keyboard, and waits until it has it no more.
    ///
    /// # Errors
    ///
    /// When it keeps the keyboard, or never gets it.
    pub fn minimize(&mut self, window: u32) -> Result<(), String> {
        self.wait_active(window)?;
        self.press("Super+Down")?;
        let gone = |said: &WindowsSaid| (said.active != window).then_some(());
        self.driver
            .wait_for(PATIENCE, gone)
            .map_err(|why| why.to_string())?
            .ok_or_else(|| format!("Super+Down left the window the keyboard: {}", self.standing()))
    }

    /// Holds Alt and presses Tab `times` times, which chooses the window that
    /// far down the window server's list, until [`let_alt_go`](Stage::let_alt_go).
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn hold_alt_tab(&mut self, times: usize) -> Result<(), String> {
        let [alt, tab, tab_up, _] = alt_tab()?;
        self.send(|input| {
            input.key(alt.0.into(), alt.1)?;
            (0..times).try_for_each(|_| {
                input.key(tab.0.into(), tab.1)?;
                input.key(tab_up.0.into(), tab_up.1)
            })
        })
    }

    /// Lets Alt go, which shows the window chosen.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn let_alt_go(&mut self) -> Result<(), String> {
        let [.., (code, down)] = alt_tab()?;
        self.send(|input| input.key(code.into(), down))
    }

    /// The window server's first process, which started its others and
    /// passes a signal for them on (windowd(1), SIGNALS).
    ///
    /// # Errors
    ///
    /// When it has ended.
    pub fn server(&self) -> Result<u32, String> {
        for &process in &self.window_server {
            let parent = machine::status(process)?.parent;
            if parent.is_none_or(|parent| !self.window_server.contains(&parent)) {
                return Ok(process);
            }
        }
        Err("no process of the window server started the others".to_owned())
    }

    /// How things stand on the desktop, for the message of a row that does
    /// not go on: the windows, and what each app has done and waits for.
    fn standing(&self) -> String {
        let said = self.driver.said();
        let windows = said.windows.iter().map(|window| {
            let keyboard = if window.number == said.active { "*" } else { "" };
            format!("{keyboard}{} {:?}", window.app_id, window.title)
        });
        let apps = self.apps.iter().map(|app| {
            let threads = machine::threads(app.running.0.id()).unwrap_or_default();
            let ran = threads.iter().map(|thread| format!("{} {:?}", thread.name, thread.cpu));
            format!("{} [{}]", app.program.file, ran.collect::<Vec<_>>().join(", "))
        });
        let all: Vec<String> = windows.chain(apps).collect();
        if all.is_empty() { "nothing is open".to_owned() } else { all.join("; ") }
    }

    /// Waits for `window` to show a node of `role` and `name`. Returns
    /// the middle of the first.
    ///
    /// # Errors
    ///
    /// When it shows none in time.
    pub fn find(&mut self, window: u32, role: &str, name: &str) -> Result<Place, String> {
        let missing = format!("no {role} called {name} came in {PATIENCE:?}");
        self.look(window, &missing, |tree| {
            let found = tree::find(&tree.json, role, name)?;
            Ok(found.first().map(Found::center).map(|(x, y)| {
                let (left, top) = tree.at;
                Place { x: f64::from(left) + x, y: f64::from(top) + y }
            }))
        })
    }

    /// Where `window` is on the desktop.
    ///
    /// # Errors
    ///
    /// When its tree does not say.
    pub fn area(&mut self, window: u32) -> Result<Area, String> {
        self.look(window, "the window's tree does not say how large it is", |tree| {
            Ok(tree::root(&tree.json)?.map(|Found { at: [_, _, width, height], .. }| Area {
                corner: Place { x: f64::from(tree.at.0), y: f64::from(tree.at.1) },
                width,
                height,
            }))
        })
    }

    /// What `read` makes of the tree of `window`, once there is something,
    /// or else `missing`. The app describes its window only meanwhile: it
    /// does so for a screen reader, and without one no frame pays for it.
    fn look<T>(
        &mut self,
        window: u32,
        missing: &str,
        read: impl Fn(&TreeSaid) -> Result<Option<T>, String>,
    ) -> Result<T, String> {
        self.send(|input| input.want_trees(true))?;
        let found = self.read_tree(window, missing, read);
        self.send(|input| input.want_trees(false))?;
        found
    }

    /// What `read` makes of the tree of `window` within [`PATIENCE`], or else
    /// `missing`.
    fn read_tree<T>(
        &mut self,
        window: u32,
        missing: &str,
        read: impl Fn(&TreeSaid) -> Result<Option<T>, String>,
    ) -> Result<T, String> {
        let until = Instant::now() + PATIENCE;
        let mut came = false;
        loop {
            let tree = match self.driver.tree(window, TREE_PATIENCE) {
                // An app that is still busy with its start answers late.
                Err(Error::Silent) => None,
                answered => answered.map_err(|why| why.to_string())?,
            };
            came |= tree.is_some();
            if let Some(found) = tree.as_ref().map(&read).transpose()?.flatten() {
                return Ok(found);
            }
            if Instant::now() >= until {
                let missing = if came { missing } else { "the app described no window" };
                return Err(missing.to_owned());
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    }

    /// Waits for the text field called `name` in `window`, or the one to
    /// search in, to have the keyboard.
    ///
    /// # Errors
    ///
    /// When it does not in time.
    pub fn wait_for_field(&mut self, window: u32, name: &str) -> Result<(), String> {
        let missing = format!("the text field {name} did not take the keyboard");
        self.look(window, &missing, |tree| {
            let focused = tree::focused(&tree.json)?;
            let is_field = |role: &str| matches!(role, "field" | "search-field");
            Ok(focused.filter(|(role, of)| is_field(role) && of == name).map(drop))
        })?;
        let said = self.driver.wait_for_text_input(PATIENCE).map_err(|why| why.to_string())?;
        said.map(drop).ok_or_else(|| format!("windowd was told of no text field {name}"))
    }

    /// Presses the keys `keys` names, such as `Ctrl+N`.
    ///
    /// # Errors
    ///
    /// When there are no such keys, or the window server is gone.
    pub fn press(&mut self, keys: &str) -> Result<(), String> {
        let events = chord(keys)?.events();
        self.send(|input| {
            events.into_iter().try_for_each(|(code, down)| input.key(code.into(), down))
        })
    }

    /// Types `text`.
    ///
    /// # Errors
    ///
    /// When the window server is gone, or a character has no key.
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        self.send(|input| input.type_text(text))
    }

    /// Moves the pointer to `place`.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn point(&mut self, place: Place) -> Result<(), String> {
        self.send(|input| input.pointer_to(place.x, place.y))
    }

    /// Presses `button`, or lets it go.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn button(&mut self, button: Button, down: bool) -> Result<(), String> {
        self.held.retain(|held| *held != button);
        self.held.extend(down.then_some(button));
        self.send(|input| input.button(button.code().into(), down))
    }

    /// Clicks `button` at `place`.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn click(&mut self, button: Button, place: Place) -> Result<(), String> {
        self.point(place)?;
        self.button(button, true)?;
        self.button(button, false)
    }

    /// Turns the wheel by a click, `down` or up.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn wheel(&mut self, down: bool) -> Result<(), String> {
        self.send(|input| input.scroll(Axis::Vertical, if down { -1 } else { 1 }))
    }

    /// Two fingers on a touchpad move `down` logical pixels; 0 lifts them.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn fingers(&mut self, down: f64) -> Result<(), String> {
        self.scrolling = down != 0.0;
        command::fingers(&mut self.driver, 0.0, down)
    }

    /// Sends what `how` has the test input send, and has the window server
    /// answer for it, so that it is with the app when this returns.
    fn send(&mut self, how: impl FnOnce(&TestInput) -> Result<(), NotSent>) -> Result<(), String> {
        how(self.driver.input()).map_err(|why| Error::from(why).to_string())?;
        self.driver.finish().map_err(|why| why.to_string())
    }
}
