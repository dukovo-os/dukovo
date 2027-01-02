// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.print` (section 20.8 of the design), and the call by which the sheet
//! of Print hands back how it ended.

use std::sync::Arc;

use super::{Cx, UiCall};
use crate::chain::DialogKind;
use crate::command::uses;
use crate::component::Component;
use crate::log;
use crate::print::{PrintJob, PrintOutcome};
use crate::runtime::PrintAsk;

impl<T: Component> Cx<T> {
    /// Opens the sheet of Print over this component's window, once the batch
    /// is done, and sends the command `make` builds from how it ended. The
    /// person sees the pages of `job` there, chooses the paper and what is on
    /// it, and saves them as a PDF. The command that calls it names `print`
    /// in its `uses`; one marked `standard = Print` carries it unwritten.
    ///
    /// The sheet is the person's own: in a chain begun by a client or a web
    /// page it never opens and `make(PrintOutcome::Canceled)` runs at once,
    /// and so it does while the window has one open. Its answer begins a new
    /// chain of the person's when their own command asked, and otherwise
    /// goes on in the chain that asked.
    ///
    /// ```
    /// use dukui::prelude::*;
    /// use dukui::TextDocument;
    ///
    /// #[derive(Commands)]
    /// enum EditorCommand {
    ///     /// Prints the document.
    ///     #[command(standard = Print)]
    ///     Print,
    ///     #[command(internal)]
    ///     Printed(PrintOutcome),
    /// }
    ///
    /// struct Editor {
    ///     document: TextDocument,
    /// }
    ///
    /// impl Component for Editor {
    ///     type Command = EditorCommand;
    ///
    ///     fn view(&self) -> Element<EditorCommand> {
    ///         button(EditorCommand::Print).into_element()
    ///     }
    ///
    ///     fn run(&mut self, command: EditorCommand, cx: &mut Cx<Editor>) {
    ///         match command {
    ///             EditorCommand::Print => {
    ///                 cx.print(print::Text::new(&self.document), EditorCommand::Printed);
    ///             }
    ///             EditorCommand::Printed(outcome) => {
    ///                 if outcome == PrintOutcome::Printed {
    ///                     cx.show_note(Text::data("Printed"));
    ///                 }
    ///             }
    ///         }
    ///     }
    /// }
    /// ```
    pub fn print(
        &mut self,
        job: impl PrintJob,
        make: impl FnOnce(PrintOutcome) -> T::Command + 'static,
    ) {
        let chain = &self.core.chain;
        if chain.is_outside() {
            let origin = chain.origin().clone();
            log::info(format_args!(
                "{} asked to print in a chain begun by {origin:?}; the sheet does not open and \
                 Canceled is the answer",
                self.core.what()
            ));
            chain.note_canceled(DialogKind::Print);
            self.run_next(make(PrintOutcome::Canceled));
            return;
        }
        let ask = PrintAsk::new(Box::new(job), self.core.me, Arc::clone(chain), make);
        self.core.ui.push(UiCall::Print(Box::new(ask)));
    }

    /// Closes the sheet of Print this component is, which ended with
    /// `outcome`.
    pub(crate) fn print_done(&mut self, outcome: PrintOutcome) {
        self.core.ui.push(UiCall::PrintDone(outcome));
    }
}

impl UiCall {
    /// What the call uses of `dukui::command::uses`, which the command that
    /// made it answers for.
    pub(crate) fn uses(&self) -> Option<&'static str> {
        match self {
            UiCall::Print(_) => Some(uses::PRINT),
            UiCall::Capture(_) => Some(uses::SCREEN_CAPTURE),
            _ => None,
        }
    }
}
