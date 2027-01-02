// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk's part in programs of the person's own: the launchers they
//! made, which are read again when their folder changes, and the Run box,
//! which starts a command and can make a launcher of it.

use std::path::PathBuf;

use launchers::own::{self, Own as Launch};
use launchers::run::Command;
use settings_file::desktop::Item;

use super::*;
use crate::desktop_icons::Id;
use crate::files::Opens;
use crate::run::{Asked, Known, Programs, Runs, Wanted};

/// The lists that a launcher can be pinned in.
const LISTS: [Pins; 2] = [Pins::SuperMenu, Pins::Taskbar];

/// A launcher that was removed, to be put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    /// What it was.
    pub own: Launch,
    /// Its place in each of the lists, where it was pinned.
    places: [Option<usize>; 2],
    /// Whether it started at a sign-in.
    starts: bool,
    /// Its icon on the desktop with its place in the list, if it had one.
    icon: Option<(usize, Item)>,
}

/// What reaches the desk of the Run box and of the launchers.
#[derive(Clone, Debug, PartialEq)]
pub enum OwnCommand {
    /// The Run box opened: the programs are listed.
    Opened,
    /// They are these.
    Programs(Arc<Programs>),
    /// Start a command.
    Run(Asked),
    /// The path that the box asked for by the request with this number is
    /// this folder's, or no folder's.
    Found(u32, Box<Asked>, Option<PathBuf>),
    /// Take a line out of the history, or every one.
    Forget(Option<String>),
    /// The launchers of the person's own are these, with what is wrong in
    /// their files.
    Listed(Vec<Launch>, Vec<String>),
    /// The history was written, or was not, and why.
    Kept(Result<(), String>),
    /// Make a launcher of a command, in the Super menu; whether it runs in a
    /// terminal.
    Add(Command, bool),
    /// It was made, under this ID, or was not, and why.
    Added(Result<String, String>),
    /// A launcher was removed, or was not, and why.
    Removed(Box<Gone>, Result<(), String>),
    /// Put it back.
    Back(Box<Gone>),
    /// It is back, under a file's name that was free and so this ID, or is
    /// not, and why.
    IsBack(Box<Gone>, Result<String, String>),
}

impl Desk {
    /// Where the launchers of the person's own are.
    fn own_folder(&self) -> PathBuf {
        self.places.home.join(own::PERSONAL)
    }

    /// The launchers of the person's own.
    #[must_use]
    pub fn own(&self) -> &[Launch] {
        &self.own
    }

    /// What there is to know of the Run box.
    #[must_use]
    pub fn runs(&self) -> &Runs {
        &self.runs
    }

    /// What the Run box offers from, with the lines `paths` for the folder
    /// that its line ends in.
    #[must_use]
    pub fn known<'a>(&'a self, paths: &'a [String]) -> Known<'a> {
        Known {
            ran: self.runs.history.ran(),
            apps: &self.apps,
            programs: self.runs.programs.as_deref(),
            paths,
            home: &self.places.home,
            language: &self.language,
        }
    }

    /// What `line` in the Run box asks for.
    #[must_use]
    pub fn wanted(&self, line: &str) -> Wanted {
        self.runs.wanted(line, &self.known(&[]))
    }

    /// The command that `line` in the Run box is, if a launcher can be made
    /// of it: with whether it runs in a terminal, and whether there is one.
    #[must_use]
    pub fn addable(&self, line: &str) -> Option<(Command, bool, bool)> {
        let Wanted::Command(command, terminal) = self.wanted(line) else { return None };
        let there = self.own.iter().any(|own| own.command == command);
        let may = !self.settings().is_fixed("super_menu.pinned");
        (there || may).then_some((command, terminal, there))
    }

    /// Has the launchers be read again, which waits for the disk.
    pub(super) fn look_at_own(&self, cx: &mut ModelCx<Desk>) {
        let folder = self.own_folder();
        let told = |(own, wrong)| DeskCommand::Own(OwnCommand::Listed(own, wrong));
        cx.spawn_blocking(move || own::read(&folder), told).latest("own");
    }

    /// The launchers are `own`: has the apps be with them if they are others.
    fn take_own(&mut self, own: Vec<Launch>, wrong: Vec<String>, cx: &mut ModelCx<Desk>) {
        self.own_listed = true;
        if wrong != self.own_wrong {
            self.own_wrong.clone_from(&wrong);
            log_all(wrong);
        }
        if own == self.own {
            return;
        }
        self.own = own;
        // Before bundled answered nobody knows which of its apps are gone.
        match self.bundles.take() {
            Some(bundles) => self.listed(bundles, cx),
            None => {
                self.join(&[]);
                self.draw_icons(&[], cx);
            }
        }
    }

    /// The request that starts `app`, or its `task`, in `folder`, which a
    /// launcher of the person's own does not take.
    pub(super) fn request(
        &self,
        app: &str,
        task: Option<String>,
        folder: Option<PathBuf>,
        how: How,
    ) -> io::Result<ShellRequest> {
        let token = self.launched;
        let launcher = app.to_owned();
        Ok(match self.apps.get(app).and_then(|app| app.own.as_ref()) {
            Some(own) => {
                let command = Arc::new(own.command.seal()?);
                ShellRequest::Run { token, command, launcher, terminal: own.terminal, how }
            }
            None => ShellRequest::Launch { token, launcher, task, folder, how },
        })
    }

    /// Starts what the Run box asks for. It is told what comes of it by
    /// [`Runs::came`].
    fn run_asked(&mut self, asked: Asked, cx: &mut ModelCx<Desk>) {
        self.launched = self.launched.wrapping_add(1);
        let token = self.launched;
        self.runs.starts(token, asked.clone());
        let Some(path) = asked.path(&self.places.home) else {
            return self.start_asked(token, &asked, cx);
        };
        // The disk says what it is, or the network, for which the thread
        // that draws does not wait.
        let look = move || path.is_dir().then_some(path);
        let told =
            move |folder| DeskCommand::Own(OwnCommand::Found(token, Box::new(asked), folder));
        cx.spawn_blocking(look, told);
    }

    /// Asks for the command `asked` to be started, by the request `token`.
    fn start_asked(&mut self, token: u32, asked: &Asked, cx: &mut ModelCx<Desk>) {
        let (terminal, how) = (asked.terminal, asked.how);
        if let Some((launcher, task)) = self.runs.launch_of(asked) {
            cx.ask_shell(ShellRequest::Launch { token, launcher, task, folder: None, how });
            return;
        }
        match asked.command.seal() {
            Ok(command) => {
                let (command, launcher) = (Arc::new(command), String::new());
                cx.ask_shell(ShellRequest::Run { token, command, launcher, terminal, how });
            }
            Err(why) => {
                self.runs.answered(token, Some(&why.to_string()), 0);
            }
        }
    }

    /// The window server answered the request `token`, with why it refused
    /// if it did. Says whether it was the Run box's.
    pub(super) fn ran(
        &mut self,
        token: u32,
        refused: Option<&str>,
        cx: &mut ModelCx<Desk>,
    ) -> bool {
        let left = self.runs.is_left(token);
        let (its, other) = self.runs.answered(token, refused, seconds(cx.now()));
        // Nothing else would say it: the box that asked is closed.
        if let Some(why) = refused.filter(|_| left) {
            self.refused(Text::data(why));
        }
        if other {
            self.keep_history(cx);
        }
        its
    }

    fn keep_history(&mut self, cx: &mut ModelCx<Desk>) {
        let save = self.runs.history.save();
        let write = || save.write().map_err(|why| why.to_string());
        cx.spawn_blocking(write, |done| DeskCommand::Own(OwnCommand::Kept(done)));
    }

    /// Has `own` be written to its folder, under a name that no file has,
    /// and `then` told of it.
    fn write_own(
        &self,
        own: Launch,
        then: impl FnOnce(Result<String, String>) -> OwnCommand + Send + 'static,
        cx: &mut ModelCx<Desk>,
    ) {
        let folder = self.own_folder();
        cx.spawn_blocking(
            move || own::write_new(&folder, &own).map(|written| written.id()),
            |done| DeskCommand::Own(then(done)),
        );
    }

    /// Removes the launcher `id` of the person's own.
    pub(super) fn remove_own(&self, id: &str, cx: &mut ModelCx<Desk>) {
        let Some(own) = self.own.iter().find(|own| own.id() == id).cloned() else { return };
        let place = |pins: Pins| pins.of(self.settings()).iter().position(|pin| pin == id);
        let starts = self.settings().session.startup.iter().any(|app| app == id);
        let icons = &self.icon_settings().items;
        let icon = icons.iter().position(|item| item.launcher == id);
        let icon = icon.map(|at| (at, icons[at].clone()));
        let gone = Box::new(Gone { places: LISTS.map(place), starts, icon, own });
        let (folder, file) = (self.own_folder(), gone.own.file.clone());
        cx.spawn_blocking(
            move || own::remove(&folder, &file),
            |done| DeskCommand::Own(OwnCommand::Removed(gone, done)),
        );
    }

    /// Does what the Run box or a launcher asks, or takes in what came of
    /// it.
    pub(super) fn own_command(&mut self, command: OwnCommand, cx: &mut ModelCx<Desk>) {
        match command {
            OwnCommand::Opened => {
                let (folders, system) =
                    (self.places.programs.clone(), self.places.commands.clone());
                let read = move || Arc::new(Programs::read(&folders, &system));
                let told = |programs| DeskCommand::Own(OwnCommand::Programs(programs));
                cx.spawn_blocking(read, told).latest("programs");
            }
            OwnCommand::Programs(programs) => self.runs.programs = Some(programs),
            OwnCommand::Run(asked) => self.run_asked(asked, cx),
            OwnCommand::Found(token, asked, None) => self.start_asked(token, &asked, cx),
            OwnCommand::Found(token, _, Some(folder)) => {
                let left = self.runs.is_left(token);
                self.ran(token, None, cx);
                // Whoever closed the box while a far folder was looked for
                // does not wait for a window any more.
                if !left {
                    self.act(Opens::Folder(folder).into(), cx);
                }
            }
            OwnCommand::Forget(line) => {
                self.runs.history.forget(line.as_deref());
                self.keep_history(cx);
            }
            OwnCommand::Listed(own, wrong) => self.take_own(own, wrong, cx),
            OwnCommand::Kept(Ok(())) => {}
            OwnCommand::Kept(Err(why)) => {
                log::say(&format!("the commands that ran are not kept: {why}"));
            }
            OwnCommand::Add(command, terminal) => {
                if self.own.len() >= own::FILES_MAX {
                    return self.refused(t!("own-full", most = own::FILES_MAX));
                }
                let own = Launch::of(command, terminal, &self.own);
                self.write_own(own, OwnCommand::Added, cx);
            }
            OwnCommand::Added(Ok(id)) => {
                self.look_at_own(cx);
                let done = self.preferences.pin(Pins::SuperMenu, &id);
                self.changed(done, cx);
            }
            OwnCommand::Removed(gone, Ok(())) => {
                self.look_at_own(cx);
                // One that is pinned for everyone stays, and is not shown.
                for (pins, place) in LISTS.into_iter().zip(gone.places) {
                    if place.is_some()
                        && let Err(why) = self.preferences.unpin(pins, &[gone.own.id()])
                    {
                        log::say(&english(&why));
                    }
                }
                if gone.starts {
                    let done = self.preferences.start_at_sign_in(&gone.own.id(), false);
                    self.changed(done, cx);
                }
                if gone.icon.is_some() {
                    let off = IconChange::Remove(vec![Id::App(gone.own.id())], Vec::new());
                    let done = self.preferences.change_icons(off);
                    self.changed(done, cx);
                }
                self.say(Said::Removed(gone));
                self.changed(Ok(()), cx);
            }
            OwnCommand::Back(gone) => {
                let own = gone.own.clone();
                self.write_own(own, |done| OwnCommand::IsBack(gone, done), cx);
            }
            OwnCommand::IsBack(gone, Ok(id)) => {
                self.look_at_own(cx);
                if gone.starts {
                    let done = self.preferences.start_at_sign_in(&id, true);
                    self.changed(done, cx);
                }
                if let Some((at, item)) = gone.icon {
                    // Its file may have got another name.
                    let back = Item { launcher: id.clone(), ..item };
                    let back = IconChange::PutBack(vec![(at, back)], Vec::new());
                    let done = self.preferences.change_icons(back);
                    self.changed(done, cx);
                }
                for (pins, place) in LISTS.into_iter().zip(gone.places) {
                    let mut list = pins.of(self.settings()).to_vec();
                    if let Some(place) = place
                        && !list.contains(&id)
                    {
                        list.insert(place.min(list.len()), id.clone());
                        let done = self.preferences.set_pins(pins, list);
                        self.changed(done, cx);
                    }
                }
            }
            OwnCommand::Added(Err(why))
            | OwnCommand::Removed(_, Err(why))
            | OwnCommand::IsBack(_, Err(why)) => self.refused(why.into()),
        }
    }
}
