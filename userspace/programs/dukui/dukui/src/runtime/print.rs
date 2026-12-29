// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheets of Print the runtime has open, one for a window at most. As a
//! chooser (`chooser.rs`), a sheet is a component DukUI makes itself, whose
//! view stands in the dialog the host shows, and its answer goes to the
//! component that asked. The chooser it saves with opens over it.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use super::chooser::part_node;
use super::noting::Asking;
use super::{Instance, Root, Runtime};
use crate::chain::{Chain, DialogKind};
use crate::command::{AnyCommand, Commands, Route};
use crate::component::AnyComponent;
use crate::dialog::{Open, Press, hosting};
use crate::element::{Act, Element, Node};
use crate::file::service::Service;
use crate::ids::{Address, InstanceId};
use crate::keep::Here;
use crate::log;
use crate::print::dialog::{Cmd, Sheet};
use crate::print::{PrintJob, PrintOutcome};
use crate::system::WindowTraits;

/// Builds the asking component's command from how the sheet ended.
type Reply = Box<dyn FnOnce(PrintOutcome) -> Box<dyn AnyCommand>>;

/// Makes the sheet for a job, over the files service of the app.
type MakeSheet = fn(Box<dyn PrintJob>, Option<Arc<Service>>) -> Box<dyn AnyComponent>;

/// A job a component asked to print.
pub(crate) struct Ask {
    job: Box<dyn PrintJob>,
    by: By,
    /// Taken where an app prints and nowhere else, so that the program of an
    /// app that does not is linked without the sheet and the writer of PDFs,
    /// 4 MB.
    sheet: MakeSheet,
}

/// Who asked, in which chain, and what becomes of the answer.
struct By {
    asker: Address,
    chain: Arc<Chain>,
    reply: Reply,
}

impl Ask {
    pub(crate) fn new<C: Commands>(
        job: Box<dyn PrintJob>,
        asker: Address,
        chain: Arc<Chain>,
        make: impl FnOnce(PrintOutcome) -> C + 'static,
    ) -> Ask {
        let reply: Reply = Box::new(move |outcome| Box::new(make(outcome)));
        let sheet: MakeSheet = |job, service| Box::new(Sheet::new(job, service));
        Ask { job, by: By { asker, chain, reply }, sheet }
    }
}

impl fmt::Debug for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ask").field("name", &self.job.name()).finish_non_exhaustive()
    }
}

/// An open sheet.
struct Shown {
    instance: InstanceId,
    by: By,
    /// The view it was last shown from, and the node built of it.
    node: Option<(Rc<Node>, Rc<Node>)>,
}

/// The runtime's sheets of Print, by the root of the window each is over.
#[derive(Default)]
pub(super) struct Prints(HashMap<InstanceId, Shown>);

impl Runtime {
    /// Opens the sheet for what `ask` prints over the window `window`,
    /// unless its chain is the app's own and met a mark of a client or a
    /// page, or the window has one: then `Canceled` answers it at once, in
    /// the same chain.
    pub(super) fn open_print(&mut self, window: InstanceId, ask: Ask) {
        let Ask { job, by, sheet } = ask;
        let outside = self.is_from_outside(&by.chain);
        if outside || self.prints.0.contains_key(&window) {
            if outside {
                by.chain.note_canceled(DialogKind::Print);
            }
            log::info(format_args!(
                "the sheet of Print asked for {} does not open; Canceled is the answer",
                if outside {
                    "in a chain of the app's own that met a mark of a client or a page"
                } else {
                    "while the window has one"
                }
            ));
            let command = by.chain.making(|| (by.reply)(PrintOutcome::Canceled));
            self.send_in(by.asker, command, by.chain);
            return;
        }
        let id = InstanceId::new();
        let root = Root {
            component: sheet(job, self.service().cloned()),
            hidden: false,
            viewed: false,
            traits: WindowTraits::PLAIN,
            here: Here::default(),
            peek: false,
        };
        self.roots.insert(id, root);
        let instance =
            Instance::new(None, window, 0, std::any::type_name::<Sheet>(), TypeId::of::<Cmd>());
        self.instances.insert(id, instance);
        self.prints.0.insert(window, Shown { instance: id, by, node: None });
        self.start_instance(id);
        self.view(id);
    }

    /// Ends the sheet `instance` and sends its asker `outcome`.
    pub(super) fn print_answered(&mut self, instance: InstanceId, outcome: PrintOutcome) {
        let mut open = self.prints.0.iter();
        let Some(window) =
            open.find(|(_, shown)| shown.instance == instance).map(|(window, _)| *window)
        else {
            return;
        };
        if let Some(By { asker, chain, reply }) = self.end_print(window) {
            let command = chain.making(|| reply(outcome));
            self.note_answer(Asking::Print { window }, asker, &*command);
            self.send_answer(asker, command, chain);
        }
        if let Some(root) = self.roots.get_mut(&window) {
            root.viewed = true;
        }
    }

    /// Ends the sheet over `window`, if there is one.
    pub(super) fn close_print(&mut self, window: InstanceId) {
        drop(self.end_print(window));
    }

    /// Ends the sheet over `window`, and gives who waits for its answer and
    /// in which chain.
    pub(super) fn take_print(&mut self, window: InstanceId) -> Option<(Address, Arc<Chain>)> {
        self.end_print(window).map(|by| (by.asker, by.chain))
    }

    /// Ends the sheet over `window` and gives back who waits for it.
    fn end_print(&mut self, window: InstanceId) -> Option<By> {
        let shown = self.prints.0.remove(&window)?;
        drop(self.roots.remove(&shown.instance));
        self.end_instance(shown.instance);
        Some(shown.by)
    }

    /// The dialog of the sheet open over `window`, whose title is `title`, as
    /// the host stacks it: its part stands around the dialog and in it, as a
    /// chooser's does.
    pub(crate) fn print_node(&mut self, window: InstanceId, title: &str) -> Option<Rc<Node>> {
        const PART: &str = "Print";
        let id = self.prints.0.get(&window)?.instance;
        let component = self.roots.get_mut(&id)?.component.as_any_mut();
        if let Some(sheet) = component.downcast_mut::<Sheet>() {
            sheet.over_window(title);
        }
        let view = Rc::clone(self.instances.get(&id)?.view.as_ref()?);
        if let Some((from, node)) = &self.prints.0.get(&window)?.node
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
        self.prints.0.get_mut(&window)?.node = Some((view, Rc::clone(&node)));
        Some(node)
    }

    /// Whether the sheet of Print is open over `window`.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn prints(&self, window: InstanceId) -> bool {
        self.prints.0.contains_key(&window)
    }

    /// The job on the sheet over `window`, as the sheet shares it.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn printed_job(&self, window: InstanceId) -> Option<crate::print::dialog::Job> {
        let instance = self.prints.0.get(&window)?.instance;
        let sheet = self.roots.get(&instance)?.component.as_any().downcast_ref::<Sheet>()?;
        Some(sheet.job())
    }

    /// Answers the sheet over `window` as a test does. Returns false when
    /// none is open.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn answer_print(&mut self, window: InstanceId, outcome: PrintOutcome) -> bool {
        let Some(instance) = self.prints.0.get(&window).map(|shown| shown.instance) else {
            return false;
        };
        self.print_answered(instance, outcome);
        true
    }
}
