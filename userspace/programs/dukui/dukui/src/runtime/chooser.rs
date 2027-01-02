// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The choosers the runtime has open, one for a window at most. A chooser
//! is a component DukUI makes itself: it lives beside the window's root,
//! is viewed and sent commands as any component is, and its view stands in
//! the dialog the host shows (`chooser_node`). Its answer goes to the
//! component that asked: in the chain that asked, or in a new one of the
//! person's when their own chain did. Where a control asked, as a
//! `file_field` does when it is pressed, the host hands it what was chosen
//! (`host/chooser.rs`), and it sends the app its command as for any value.
//!
//! Where docd(8) is there, the desktop's own chooser opens in its place, in
//! a window of another program over the app's (`desktop.rs`).

mod desktop;

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::{Asking, Instance, Root, Runtime};
use crate::chain::{Chain, DialogKind};
use crate::chooser::{Chooser, Cmd, Setup};
use crate::command::{AnyCommand, Commands, Route};
use crate::cx::dialog_kind;
use crate::dialog::{Open, Press, hosting};
use crate::element::{Act, Element, Kind, Node};
use crate::file::{FileKind, FileRef};
use crate::ids::{Address, InstanceId};
use crate::keep::Here;
use crate::log;
use crate::part::{AnyPart, PartNode, Reach};
use crate::system::WindowTraits;
use crate::text::Text;

pub(crate) use crate::chooser::Mode;
pub(crate) use desktop::Chosen;

/// Builds the asking component's command from the files chosen.
type Reply = Box<dyn FnOnce(Vec<FileRef>) -> Box<dyn AnyCommand>>;

/// What a chooser is asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ask {
    mode: Mode,
    title: Option<Text>,
    kinds: Vec<FileKind>,
    name: String,
    /// The file whose folder it begins in.
    beside: Option<FileRef>,
    /// Whether the app only reads what it gets, a folder.
    reads: bool,
    /// Whether it works in the folder at the folder's own path.
    in_place: bool,
}

/// Who asked, and what becomes of the answer.
pub(crate) enum By {
    /// A component, in `chain`, which is sent the command `reply` builds.
    Component { asker: Address, chain: Arc<Chain>, reply: Reply },
    /// The control with this serial, as the person used it. It hears of
    /// what they chose, and of a cancel nothing.
    Control(u64),
}

impl Ask {
    pub(crate) fn new(mode: Mode, title: Option<Text>, kinds: Vec<FileKind>, name: String) -> Ask {
        Ask { mode, title, kinds, name, beside: None, reads: false, in_place: false }
    }

    /// The ask for a chooser that begins in the folder of `file`, if there is
    /// one.
    pub(crate) fn beside(mut self, file: Option<FileRef>) -> Ask {
        self.beside = file;
        self
    }

    /// The ask of an app that changes nothing in the folder.
    pub(crate) fn only_reads(self) -> Ask {
        Ask { reads: true, ..self }
    }

    /// The ask of an app that works in the folder at the folder's own path.
    pub(crate) fn in_place(self) -> Ask {
        Ask { in_place: true, ..self }
    }

    pub(crate) fn dialog_kind(&self) -> DialogKind {
        dialog_kind(self.mode)
    }
}

impl By {
    /// The component `asker`, which asked in `chain`.
    pub(crate) fn component<C: Commands>(
        asker: Address,
        chain: Arc<Chain>,
        make: impl FnOnce(Vec<FileRef>) -> C + 'static,
    ) -> By {
        let reply: Reply = Box::new(move |files| Box::new(make(files)));
        By::Component { asker, chain, reply }
    }
}

impl fmt::Debug for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            By::Component { asker, .. } => f.debug_tuple("Component").field(asker).finish(),
            By::Control(serial) => f.debug_tuple("Control").field(serial).finish(),
        }
    }
}

/// An open chooser.
struct Shown {
    instance: InstanceId,
    mode: Mode,
    by: By,
    /// The view it was last shown from, and the node built of it.
    node: Option<(Rc<Node>, Rc<Node>)>,
}

/// The runtime's choosers and what they remember for the app's run.
#[derive(Default)]
pub(super) struct Choosers {
    /// By the root of the window each is over.
    open: HashMap<InstanceId, Shown>,
    /// The desktop's, by the same.
    away: HashMap<InstanceId, desktop::Away>,
    /// How many of the desktop's were asked for.
    asked: u64,
    /// What was chosen for controls that have not been handed it: the root
    /// of the window, the control's serial and the file.
    for_controls: Vec<(InstanceId, u64, FileRef)>,
    /// The folder the person last chose from.
    last_folder: Option<PathBuf>,
    /// The person's home, when a test or a preview gives one.
    home: Option<PathBuf>,
    /// The choosers show no folder outside of that home.
    stay_home: bool,
    /// The folder the developer last chose from in the inspector, or the one
    /// its choosers open in first.
    developers: Option<PathBuf>,
}

/// The folders a chooser begins with.
struct Folders {
    home: PathBuf,
    /// It shows none outside of this one.
    within: PathBuf,
    /// The one it opens in.
    first: PathBuf,
}

impl Choosers {
    /// The folders of a chooser of the app's.
    fn of_app(&self) -> Folders {
        let home = self.home();
        let within = if self.stay_home { home.clone() } else { PathBuf::from("/") };
        let first = self.last_folder.clone().unwrap_or_else(|| home.clone());
        Folders { home, within, first }
    }

    /// The folders of a chooser of the inspector's. What is saved there is
    /// the developer's to keep, so it is among their own files even where
    /// the app has a home that goes with it.
    fn of_developer(&self) -> Folders {
        let own = std::env::home_dir().filter(|_| self.stay_home);
        let home = own.unwrap_or_else(|| self.home());
        let first = self.developers.clone().unwrap_or_else(|| home.clone());
        Folders { home, within: PathBuf::from("/"), first }
    }

    /// The person last chose from `folder`, if one is named.
    pub(super) fn answered_in(&mut self, folder: Option<PathBuf>) {
        if folder.is_some() {
            self.last_folder = folder;
        }
    }

    fn home(&self) -> PathBuf {
        self.home.clone().unwrap_or_else(|| {
            std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
        })
    }

    /// Whether `window` has a chooser.
    fn is_open(&self, window: InstanceId) -> bool {
        self.open.contains_key(&window) || self.away.contains_key(&window)
    }
}

impl Runtime {
    /// Opens the chooser `ask` asks for over the window `window`, unless
    /// `by` asked in a chain that is the app's own and met a mark of a
    /// client or a page, or the window has one: then a component is answered
    /// with nothing at once, in the same chain.
    pub(super) fn open_chooser(&mut self, window: InstanceId, ask: Ask, by: By) {
        let outside = match &by {
            By::Component { chain, .. } => self.is_from_outside(chain),
            By::Control(_) => false,
        };
        if outside || self.choosers.is_open(window) {
            log::info(format_args!(
                "a chooser asked for {} does not open; it is answered with None",
                if outside {
                    "in a chain of the app's own that met a mark of a client or a page"
                } else {
                    "while the window has one"
                }
            ));
            let By::Component { asker, chain, reply } = by else { return };
            if outside {
                chain.note_canceled(ask.dialog_kind());
            }
            let command = chain.making(|| reply(Vec::new()));
            self.send_in(asker, command, chain);
            return;
        }
        if self.is_app_s_window(window) && self.clipboard.service().is_some() {
            self.choosers.send_away(window, ask, by);
        } else {
            self.open_own_chooser(window, ask, by);
        }
    }

    /// Opens the chooser `ask` asks for over the window `window`, for the
    /// control with the `serial`, which the person used.
    pub(crate) fn choose_for_control(&mut self, window: InstanceId, serial: u64, ask: Ask) {
        self.open_chooser(window, ask, By::Control(serial));
    }

    /// What was chosen for controls of the window `window` since this was
    /// last asked, each with its serial.
    pub(crate) fn take_chosen(&mut self, window: InstanceId) -> Vec<(u64, FileRef)> {
        let waiting = &mut self.choosers.for_controls;
        let chosen = waiting.extract_if(.., |(of, ..)| *of == window);
        chosen.map(|(_, serial, file)| (serial, file)).collect()
    }

    /// Opens DukUI's own chooser for what `ask` asks for over the window
    /// `window`, which `by` waits for.
    fn open_own_chooser(&mut self, window: InstanceId, ask: Ask, by: By) {
        let of_app = self.is_app_s_window(window);
        let folders = if of_app { self.choosers.of_app() } else { self.choosers.of_developer() };
        // What is made beside a file that docd handed over by itself would be
        // gone after the app's run.
        let beside = ask.beside.filter(FileRef::has_neighbors);
        let beside = beside.and_then(|file| file.path().parent().map(PathBuf::from));
        let beside = beside.filter(|folder| folder.starts_with(&folders.within));
        let setup = Setup {
            mode: ask.mode,
            title: ask.title,
            kinds: ask.kinds,
            name: ask.name,
            folder: beside.unwrap_or(folders.first),
            within: folders.within,
            home: folders.home,
            service: self.clipboard.service().cloned(),
        };
        let id = InstanceId::new();
        let root = Root {
            component: Box::new(Chooser::new(setup)),
            hidden: false,
            viewed: false,
            traits: WindowTraits::PLAIN,
            here: Here::default(),
            peek: false,
        };
        self.roots.insert(id, root);
        let name = std::any::type_name::<Chooser>();
        let instance = Instance::new(None, window, 0, name, TypeId::of::<Cmd>());
        self.instances.insert(id, instance);
        let shown = Shown { instance: id, mode: ask.mode, by, node: None };
        self.choosers.open.insert(window, shown);
        self.start_instance(id);
        self.view(id);
    }

    /// Ends the chooser `instance` and sends its asker the answer, `files`.
    pub(super) fn chooser_answered(
        &mut self,
        instance: InstanceId,
        files: Vec<FileRef>,
        folder: Option<PathBuf>,
    ) {
        let open = self.choosers.open.iter();
        let Some(window) =
            open.filter(|(_, shown)| shown.instance == instance).map(|(window, _)| *window).next()
        else {
            return;
        };
        if self.is_app_s_window(window) {
            self.choosers.answered_in(folder.clone());
        } else if folder.is_some() {
            self.choosers.developers.clone_from(&folder);
        }
        if let Some(by) = self.end_chooser(window) {
            self.answer_with(window, by, files, folder);
        }
        if let Some(root) = self.roots.get_mut(&window) {
            root.viewed = true;
        }
    }

    /// Answers `by`, who waited for the chooser over `window`, with `files`,
    /// which the person chose from `folder`, where that is known.
    fn answer_with(
        &mut self,
        window: InstanceId,
        by: By,
        files: Vec<FileRef>,
        folder: Option<PathBuf>,
    ) {
        match by {
            By::Component { asker, chain, reply } => {
                let command = chain.making(|| reply(files));
                self.note_answer(Asking::Files { window, folder }, asker, &*command);
                self.send_answer(asker, command, chain);
            }
            By::Control(serial) => {
                let chosen = files.into_iter().next().map(|file| (window, serial, file));
                self.choosers.for_controls.extend(chosen);
            }
        }
    }

    /// Whether `window` is one of the app's, and not the inspector's own.
    fn is_app_s_window(&self, window: InstanceId) -> bool {
        self.recorder.as_ref().is_none_or(|record| record.takes(Some(window)))
    }

    /// Ends the chooser over `window`, whether it is DukUI's own or the
    /// desktop's, and gives back who waits for it, if there is one.
    pub(super) fn take_chooser(&mut self, window: InstanceId) -> Option<By> {
        self.end_chooser(window).or_else(|| self.choosers.end_away(window))
    }

    /// Ends what the choosers have of `window`, which closes.
    pub(super) fn close_chooser(&mut self, window: InstanceId) {
        drop(self.take_chooser(window));
        self.choosers.for_controls.retain(|(of, ..)| *of != window);
    }

    /// Ends DukUI's own chooser over `window`, if there is one, and gives
    /// back who waits for it.
    fn end_chooser(&mut self, window: InstanceId) -> Option<By> {
        let shown = self.choosers.open.remove(&window)?;
        drop(self.roots.remove(&shown.instance));
        self.end_instance(shown.instance);
        Some(shown.by)
    }

    /// The dialog of the chooser open over `window`, as the host stacks it.
    /// The chooser's part stands twice: around the dialog, whose dismissal
    /// goes to the chooser, and in it, so that a key reaches the chooser's
    /// commands as it does those of any part placed in a dialog.
    pub(crate) fn chooser_node(&mut self, window: InstanceId) -> Option<Rc<Node>> {
        const PART: &str = "Chooser";
        let id = self.choosers.open.get(&window)?.instance;
        let view = Rc::clone(self.instances.get(&id)?.view.as_ref()?);
        if let Some((from, node)) = &self.choosers.open.get(&window)?.node
            && Rc::ptr_eq(from, &view)
        {
            return Some(Rc::clone(node));
        }
        let content =
            part_node(id, PART, TypeId::of::<Cmd>(), Element::from_rc(self.with_parts(&view, id)))
                .node;
        let dismissal = Act::new(Rc::new(Cmd::Cancel), Route::Own);
        let open = Open { content, dismissal: Some(Press::Act(dismissal)), step: 0 };
        let node = part_node(id, PART, TypeId::of::<Cmd>(), hosting::<()>(None, Some(open))).node;
        self.choosers.open.get_mut(&window)?.node = Some((view, Rc::clone(&node)));
        Some(node)
    }

    /// Whether the component `instance` lives.
    pub(crate) fn has_instance(&self, instance: InstanceId) -> bool {
        self.instances.contains_key(&instance)
    }

    /// The mode of the chooser open over `window`.
    pub(crate) fn chooser_mode(&self, window: InstanceId) -> Option<Mode> {
        let own = self.choosers.open.get(&window).map(|shown| shown.mode);
        own.or_else(|| Some(self.choosers.away.get(&window)?.mode()))
    }

    /// Takes `home` for the person's home, so a test lists no other folder.
    #[cfg(feature = "testing")]
    pub(crate) fn set_chooser_home(&mut self, home: PathBuf) {
        self.choosers.home = Some(home);
    }

    /// Takes `home` for the person's home, and has the choosers show nothing
    /// outside of it: a preview's is made for it.
    #[cfg(feature = "preview")]
    pub(crate) fn keep_choosers_within(&mut self, home: PathBuf) {
        self.choosers.stay_home = true;
        self.set_chooser_home(home);
    }

    /// Has the inspector's choosers open in `folder` first: the project's.
    #[cfg(feature = "preview")]
    pub(crate) fn open_developer_s_choosers_in(&mut self, folder: PathBuf) {
        self.choosers.developers = Some(folder);
    }

    /// Answers the chooser over `window` as a test does. Returns false
    /// when none is open.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn answer_chooser(&mut self, window: InstanceId, files: Vec<FileRef>) -> bool {
        if self.choosers.away.contains_key(&window) {
            self.answer_away(window, files);
            return true;
        }
        let Some(instance) = self.choosers.open.get(&window).map(|shown| shown.instance) else {
            return false;
        };
        self.chooser_answered(instance, files, None);
        true
    }
}

/// `child` as the view of the part `id` of DukUI's own, called `type_name`,
/// which commands from inside it go to.
pub(super) fn part_node(
    id: InstanceId,
    type_name: &'static str,
    group: TypeId,
    child: Element<()>,
) -> Element<()> {
    // The part is reached by its own ID, never through a holder.
    let reach: Reach = Rc::new(|_: &mut dyn std::any::Any| None::<&mut dyn AnyPart>);
    let part = PartNode { id, type_name, group, reach, on_command: None };
    Element::new(Kind::Part(part), vec![child], false)
}
