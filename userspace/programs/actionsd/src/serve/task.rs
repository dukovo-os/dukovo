// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Tasks extension for one connection. A task lives with its
//! connection: design 43.2 also lets a client with a lasting identity poll
//! after it reconnects, which is not served.

use mcp::connection::Key;
use mcp::protocol::{Era, Reply};
use mcp::server::Failure;
use mcp::tasks::{Served, State, TaskRequest};
use mcp::tool::ToolResult;

use super::lists::Serving;
use super::result::clean;
use super::{Desk, View};

/// Every task of a connection is its client's alone.
pub(super) const OWNER: &str = "client";

impl Desk {
    /// A new working task, when there is room for one.
    pub(super) fn new_task(&mut self, view: &View<'_>) -> Option<String> {
        self.tasks.create(OWNER, view.time()).ok().map(|task| task.id().to_owned())
    }

    /// Whether the task `id` is here.
    pub(super) fn has_task(&self, id: &str) -> bool {
        self.tasks.get(OWNER, id).is_some()
    }

    /// Answers the request `key` with the task `id`.
    pub(super) fn answer_with_task(&mut self, view: &View<'_>, key: Key, id: &str) {
        if let Some(task) = self.tasks.get(OWNER, id) {
            let task = Box::new(task.clone());
            self.answer(view, key, Ok(Reply::Task(task)));
        }
    }

    /// Moves the task `id` to `state`, and tells who listens for it.
    pub(super) fn set_task(
        &mut self,
        view: &View<'_>,
        id: &str,
        state: State,
        message: Option<String>,
    ) {
        if let Some(task) = self.tasks.set(id, state, message, view.time()) {
            self.connection.task_changed(task);
        }
    }

    /// Ends the task `id` with the result a held request would have had.
    pub(super) fn complete_task(&mut self, view: &View<'_>, id: &str, result: ToolResult) {
        let serving = Serving::new(view, self.sealer.as_ref());
        let value = mcp::protocol::shape(Era::Stateless, &serving, &Reply::Tool(result));
        self.set_task(view, id, State::Completed(value), None);
    }

    /// The task `id` is at work on what `text` says.
    pub(super) fn task_progress(&mut self, view: &View<'_>, id: &str, text: &str) {
        self.set_task(view, id, State::Working, Some(clean(text)));
    }

    /// A request about a task.
    pub(super) fn task(&mut self, view: &View<'_>, key: Key, request: &TaskRequest) {
        let served = self.tasks.serve(OWNER, request, view.time());
        let id = match request {
            TaskRequest::Get(id) | TaskRequest::Update(id, _) | TaskRequest::Cancel(id) => id,
        };
        match served {
            Err(error) => self.answer(view, key, Err(Failure::Params(error.message))),
            Ok(served) => {
                let responses = match &served {
                    Served::Updated(responses) => Some(responses.clone()),
                    _ => None,
                };
                let stopped = matches!(served, Served::Canceled { stopped: true });
                self.answer(view, key, Ok(Reply::Served(served)));
                if let Some(responses) = responses {
                    self.answered_form(view, id, responses);
                }
                if stopped {
                    self.stop_task(id);
                    if let Some(task) = self.tasks.get(OWNER, id) {
                        self.connection.task_changed(task);
                    }
                }
            }
        }
    }
}
