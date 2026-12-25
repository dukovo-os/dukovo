// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The choosers the runtime has open, one for a window at most. A chooser
//! is a component DukUI makes itself: it lives beside the window's root,
//! is viewed and sent commands as any component is, and its view stands in
//! the dialog the host shows (`chooser_node`). Its answer goes to the
//! component that asked: in the chain that asked, or in a new one of the
//! person's when their own chain did.
//!
//! Where docd(8) is there, the desktop's own chooser opens in its place, in
//! a window of another program over the app's (`desktop.rs`).

mod desktop;

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::{Instance, Root, Runtime};
use crate::chain::{Chain, DialogKind};
use crate::chooser::{Chooser, Cmd, Setup};
use crate::command::{AnyCommand, Commands, Route};
use crate::cx::dialog_kind;
use crate::deferred::{Idiom, SizeClass};
use crate::dialog::{Open, Press, hosting};
use crate::element::{Act, Element, Kind, Node};
use crate::file::{FileKind, FileRef};
use crate::ids::{Address, InstanceId};
use crate::keep::Here;
use crate::log;
use crate::part::{AnyPart, PartNode, Reach};
use crate::text::Text;

pub(crate) use crate::chooser::Mode;
pub(crate) use desktop::Chosen;

/// Builds the asking component's command from the files chosen.
type Reply = Box<dyn FnOnce(Vec<FileRef>) -> Box<dyn AnyCommand>>;

/// A chooser a component asked for.
pub(crate) struct Ask {
    mode: Mode,
    title: Option<Text>,
    kinds: Vec<FileKind>,
    name: String,
    by: Option<By>,
}

/// Who asked, in which chain, and what becomes of the answer.
pub(super) struct By {
    asker: Address,
    chain: Arc<Chain>,
    reply: Reply,
}

impl Ask {
    pub(crate) fn new(mode: Mode, title: Option<Text>, kinds: Vec<FileKind>, name: String) -> Ask {
        Ask { mode, title, kinds, name, by: None }
    }

    /// The ask as `asker` made it in `chain`.
    pub(crate) fn from<C: Commands>(
        mut self,
        asker: Address,
        chain: Arc<Chain>,
        make: impl FnOnce(Vec<FileRef>) -> C + 'static,
    ) -> Ask {
        let reply: Reply = Box::new(move |files| Box::new(make(files)));
        self.by = Some(By { asker, chain, reply });
        self
    }

    pub(crate) fn dialog_kind(&self) -> DialogKind {
        dialog_kind(self.mode)
    }
}

impl fmt::Debug for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ask").field("mode", &self.mode).finish_non_exhaustive()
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
    /// The folder the person last chose from.
    last_folder: Option<PathBuf>,
    /// The person's home, when a test gives one.
    home: Option<PathBuf>,
}

impl Choosers {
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
    /// its chain is the app's own and met a mark of a client or a page, or
    /// the window has one: then it is answered with nothing at once, in the
    /// same chain.
    pub(super) fn open_chooser(&mut self, window: InstanceId, mut ask: Ask) {
        let Some(by) = ask.by.take() else { return };
        let outside = self.is_from_outside(&by.chain);
        if outside || self.choosers.is_open(window) {
            if outside {
                by.chain.note_canceled(ask.dialog_kind());
            }
            log::info(format_args!(
                "a chooser asked for {} does not open; it is answered with None",
                if outside {
                    "in a chain of the app's own that met a mark of a client or a page"
                } else {
                    "while the window has one"
                }
            ));
            let command = by.chain.making(|| (by.reply)(Vec::new()));
            self.send_in(by.asker, command, by.chain);
            return;
        }
        if self.clipboard.service().is_some() {
            self.choosers.send_away(window, ask, by);
        } else {
            self.open_own_chooser(window, ask, by);
        }
    }

    /// Opens DukUI's own chooser for what `ask` asks for over the window
    /// `window`, which `by` waits for.
    fn open_own_chooser(&mut self, window: InstanceId, ask: Ask, by: By) {
        let home = self.choosers.home();
        let setup = Setup {
            mode: ask.mode,
            title: ask.title,
            kinds: ask.kinds,
            name: ask.name,
            folder: self.choosers.last_folder.clone().unwrap_or_else(|| home.clone()),
            home,
        };
        let id = InstanceId::new();
        let root = Root {
            component: Box::new(Chooser::new(setup)),
            hidden: false,
            viewed: false,
            class: (SizeClass::Regular, Idiom::Desk),
            here: Here::default(),
            peek: false,
        };
        self.roots.insert(id, root);
        let instance = Instance::new(None, window, 0, std::any::type_name::<Chooser>());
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
        if folder.is_some() {
            self.choosers.last_folder = folder;
        }
        if let Some(By { asker, chain, reply }) = self.end_chooser(window) {
            let command = chain.making(|| reply(files));
            self.send_answer(asker, command, chain);
        }
        if let Some(root) = self.roots.get_mut(&window) {
            root.viewed = true;
        }
    }

    /// Ends the choosers over `window`, which is gone.
    pub(super) fn end_choosers(&mut self, window: InstanceId) {
        drop(self.end_chooser(window));
        self.choosers.away.remove(&window);
    }

    /// Ends the chooser over `window`, if there is one, and gives back who
    /// waits for it.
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
        let id = self.choosers.open.get(&window)?.instance;
        let view = Rc::clone(self.instances.get(&id)?.view.as_ref()?);
        if let Some((from, node)) = &self.choosers.open.get(&window)?.node
            && Rc::ptr_eq(from, &view)
        {
            return Some(Rc::clone(node));
        }
        let content = part_node(id, Element::from_rc(self.with_parts(&view))).node;
        let dismissal = Act::new(Rc::new(Cmd::Cancel), Route::Own);
        let open = Open { content, dismissal: Some(Press::Act(dismissal)), step: 0 };
        let node = part_node(id, hosting::<()>(None, Some(open))).node;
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

/// `child` as the view of the part `id`, which commands from inside it go
/// to.
fn part_node(id: InstanceId, child: Element<()>) -> Element<()> {
    // The chooser is reached by its own ID, never through a holder.
    let reach: Reach = Rc::new(|_: &mut dyn std::any::Any| None::<&mut dyn AnyPart>);
    let part = PartNode { id, type_name: "Chooser", reach, on_command: None };
    Element::new(Kind::Part(part), vec![child], false)
}
