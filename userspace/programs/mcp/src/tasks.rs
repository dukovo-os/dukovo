// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Tasks extension (`io.modelcontextprotocol/tasks`, SEP-2663): a
//! call that will wait is answered at once with a task, which the client
//! reads with `tasks/get`, answers with `tasks/update`, ends with
//! `tasks/cancel`, and hears of through `subscriptions/listen`. It is
//! defined for revision 2026-07-28.
//!
//! [`Tasks`] is the server's store of them, apart from any connection, so
//! that a client with a lasting identity may poll after it reconnects. It
//! holds at most [`TASKS_MAX`], keeps one for [`KEPT`] after it ends, and
//! shows a task only to the client that made it.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::rpc::Error;
use crate::seal::{NoRandom, random};
use crate::skills::hex;
use crate::time::iso_8601;

/// The extension's identifier, in capabilities.
pub const EXTENSION: &str = "io.modelcontextprotocol/tasks";
/// The most tasks the store holds, ended ones included.
pub const TASKS_MAX: usize = 64;
/// How long a task and its answer are kept after it ends.
pub const KEPT: Duration = Duration::from_secs(600);
/// How often a client is asked to poll, in milliseconds.
pub const POLL_INTERVAL_MS: u64 = 1000;

/// Where a task stands.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Under way.
    Working,
    /// Waiting for the client's answers to these requests, by key.
    InputRequired(Map<String, Value>),
    /// Done, with the result the held request would have had.
    Completed(Value),
    /// Failed with a JSON-RPC error.
    Failed(Value),
    /// Stopped by the client.
    Canceled,
}

impl State {
    /// Whether nothing comes after it.
    fn is_final(&self) -> bool {
        matches!(self, State::Completed(_) | State::Failed(_) | State::Canceled)
    }

    /// The name of the status.
    fn status(&self) -> &'static str {
        match self {
            State::Working => "working",
            State::InputRequired(_) => "input_required",
            State::Completed(_) => "completed",
            State::Failed(_) => "failed",
            State::Canceled => "cancelled",
        }
    }
}

/// A task.
#[derive(Clone, Debug)]
pub struct Task {
    id: String,
    owner: String,
    state: State,
    message: Option<String>,
    created: SystemTime,
    updated: SystemTime,
}

impl Task {
    /// Its ID, which cannot be guessed.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Where it stands.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The task and what its status carries, as `tasks/get` and
    /// `notifications/tasks` write it.
    pub(crate) fn json(&self) -> Value {
        let mut task = self.brief();
        match &self.state {
            State::InputRequired(requests) => task["inputRequests"] = requests.clone().into(),
            State::Completed(result) => task["result"] = result.clone(),
            State::Failed(error) => task["error"] = error.clone(),
            State::Working | State::Canceled => {}
        }
        task
    }

    /// The task as the answer that creates it writes it.
    pub(crate) fn brief(&self) -> Value {
        // The time to live runs from the creation, and is unknown until
        // the task ends.
        let ttl = self.state.is_final().then(|| {
            let ran = self.updated.duration_since(self.created).unwrap_or_default();
            u64::try_from((ran + KEPT).as_millis()).unwrap_or(u64::MAX)
        });
        let mut task = json!({
            "taskId": self.id,
            "status": self.state.status(),
            "createdAt": iso_8601(self.created),
            "lastUpdatedAt": iso_8601(self.updated),
            "ttlMs": ttl,
            "pollIntervalMs": POLL_INTERVAL_MS,
        });
        if let Some(message) = &self.message {
            task["statusMessage"] = message.as_str().into();
        }
        task
    }

    /// Whether it ended long enough ago to be let go of at `now`.
    fn is_old(&self, now: SystemTime) -> bool {
        self.state.is_final() && now.duration_since(self.updated).is_ok_and(|since| since > KEPT)
    }
}

/// Why no task was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    /// The store holds [`TASKS_MAX`] tasks that are not old.
    Tasks,
    /// The system gave no random bytes for an ID.
    Random,
}

impl From<NoRandom> for Full {
    fn from(_: NoRandom) -> Full {
        Full::Random
    }
}

/// What a client's request about a task asks.
#[derive(Clone, Debug, PartialEq)]
pub enum TaskRequest {
    /// `tasks/get`.
    Get(String),
    /// `tasks/update`, with the responses by key.
    Update(String, Map<String, Value>),
    /// `tasks/cancel`.
    Cancel(String),
}

/// What serving a [`TaskRequest`] came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Served {
    /// The task, for `tasks/get`.
    State(Value),
    /// An acknowledgment of `tasks/update`, with the responses to the
    /// requests that were outstanding, which the server then acts on.
    Updated(Map<String, Value>),
    /// An acknowledgment of `tasks/cancel`; `stopped` when the task was
    /// still going, so the server stops its work.
    Canceled {
        /// The task was still going.
        stopped: bool,
    },
}

/// The tasks.
#[derive(Debug, Default)]
pub struct Tasks {
    all: BTreeMap<String, Task>,
}

impl Tasks {
    /// A new working task of the client `owner`.
    ///
    /// # Errors
    ///
    /// When the store is full or the system gives no random bytes.
    pub fn create(&mut self, owner: &str, now: SystemTime) -> Result<&Task, Full> {
        self.sweep(now);
        if self.all.len() >= TASKS_MAX {
            return Err(Full::Tasks);
        }
        let id = hex(&random::<16>()?);
        let task = Task {
            id: id.clone(),
            owner: owner.to_string(),
            state: State::Working,
            message: None,
            created: now,
            updated: now,
        };
        Ok(self.all.entry(id).or_insert(task))
    }

    /// Lets go of the tasks that ended longer than [`KEPT`] before `now`.
    pub fn sweep(&mut self, now: SystemTime) {
        self.all.retain(|_, task| !task.is_old(now));
    }

    /// The task `id` of the client `owner`.
    pub fn get(&self, owner: &str, id: &str) -> Option<&Task> {
        self.all.get(id).filter(|task| task.owner == owner)
    }

    /// Moves the task `id` to `state`, saying `message`, and gives it for
    /// a notice. A task that has ended stays as it ended.
    pub fn set(
        &mut self,
        id: &str,
        state: State,
        message: Option<String>,
        now: SystemTime,
    ) -> Option<&Task> {
        let task = self.all.get_mut(id).filter(|task| !task.state.is_final())?;
        task.state = state;
        task.message = message;
        task.updated = now;
        Some(task)
    }

    /// Serves a request of the client `owner`.
    ///
    /// # Errors
    ///
    /// Invalid parameters for a task there is none of, which includes
    /// another client's and one that was let go of.
    pub fn serve(
        &mut self,
        owner: &str,
        request: &TaskRequest,
        now: SystemTime,
    ) -> Result<Served, Error> {
        self.sweep(now);
        let id = match request {
            TaskRequest::Get(id) | TaskRequest::Update(id, _) | TaskRequest::Cancel(id) => id,
        };
        let task = self
            .all
            .get_mut(id)
            .filter(|task| task.owner == owner)
            .ok_or_else(|| Error::params("there is no such task"))?;
        Ok(match request {
            TaskRequest::Get(_) => Served::State(task.json()),
            TaskRequest::Update(_, responses) => {
                let mut answered = Map::new();
                if let State::InputRequired(outstanding) = &mut task.state {
                    for (key, response) in responses {
                        if outstanding.remove(key).is_some() {
                            answered.insert(key.clone(), response.clone());
                        }
                    }
                    if outstanding.is_empty() {
                        task.state = State::Working;
                    }
                    task.updated = now;
                }
                Served::Updated(answered)
            }
            TaskRequest::Cancel(_) => {
                let stopped = !task.state.is_final();
                if stopped {
                    task.state = State::Canceled;
                    task.updated = now;
                }
                Served::Canceled { stopped }
            }
        })
    }
}

/// The request that `params` of the method `method` make.
///
/// # Errors
///
/// Parameters that name no task, or an update with no responses.
pub(crate) fn request(method: &str, params: &Map<String, Value>) -> Result<TaskRequest, Error> {
    let Some(Value::String(id)) = params.get("taskId") else {
        return Err(Error::params("the request names no task"));
    };
    let id = id.clone();
    Ok(match method {
        "tasks/get" => TaskRequest::Get(id),
        "tasks/cancel" => TaskRequest::Cancel(id),
        _ => match params.get("inputResponses") {
            Some(Value::Object(responses)) => TaskRequest::Update(id, responses.clone()),
            _ => return Err(Error::params("the update has no inputResponses")),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
    }

    fn made(tasks: &mut Tasks, now: SystemTime) -> String {
        tasks.create("c", now).expect("room").id().to_string()
    }

    fn get(tasks: &mut Tasks, owner: &str, id: &str, now: SystemTime) -> Result<Value, Error> {
        match tasks.serve(owner, &TaskRequest::Get(id.into()), now)? {
            Served::State(task) => Ok(task),
            other => panic!("not a state: {other:?}"),
        }
    }

    #[test]
    fn a_task_goes_from_working_through_input_to_its_result() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        assert_eq!(id.len(), 32);
        let working = get(&mut tasks, "c", &id, at(1)).expect("the task");
        assert_eq!(working["status"], "working");
        assert_eq!(working["ttlMs"], Value::Null);
        assert_eq!(working["pollIntervalMs"], 1000);
        let mut requests = Map::new();
        requests.insert("target".into(), json!({ "method": "elicitation/create" }));
        tasks.set(&id, State::InputRequired(requests), None, at(2));
        let waiting = get(&mut tasks, "c", &id, at(2)).expect("the task");
        assert_eq!(waiting["inputRequests"]["target"]["method"], "elicitation/create");

        let mut responses = Map::new();
        responses.insert("target".into(), json!({ "action": "accept" }));
        responses.insert("never-asked".into(), json!({}));
        let update = TaskRequest::Update(id.clone(), responses);
        let Ok(Served::Updated(answered)) = tasks.serve("c", &update, at(3)) else {
            panic!("not an update");
        };
        assert_eq!(answered.keys().collect::<Vec<_>>(), ["target"]);
        // A second answer to the same key is ignored.
        let Ok(Served::Updated(again)) = tasks.serve("c", &update, at(4)) else {
            panic!("not an update");
        };
        assert!(again.is_empty());

        let result = json!({ "content": [] });
        tasks.set(&id, State::Completed(result.clone()), Some("done".into()), at(5));
        let done = get(&mut tasks, "c", &id, at(6)).expect("the task");
        assert_eq!((&done["status"], &done["result"]), (&json!("completed"), &result));
        assert_eq!(done["ttlMs"], 605_000);
        assert_eq!(done["statusMessage"], "done");
        // What has ended stays as it ended.
        assert!(tasks.set(&id, State::Working, None, at(7)).is_none());
    }

    #[test]
    fn a_cancel_stops_a_task_once_and_a_failure_keeps_its_error() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        let cancel = TaskRequest::Cancel(id.clone());
        assert_eq!(tasks.serve("c", &cancel, at(1)), Ok(Served::Canceled { stopped: true }));
        assert_eq!(tasks.serve("c", &cancel, at(2)), Ok(Served::Canceled { stopped: false }));
        assert_eq!(get(&mut tasks, "c", &id, at(2)).expect("the task")["status"], "cancelled");

        let id = made(&mut tasks, at(3));
        let error = json!({ "code": -32603, "message": "broken" });
        tasks.set(&id, State::Failed(error.clone()), None, at(4));
        let failed = get(&mut tasks, "c", &id, at(5)).expect("the task");
        assert_eq!((&failed["status"], &failed["error"]), (&json!("failed"), &error));
    }

    #[test]
    fn another_client_s_task_is_not_there() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        for request in [
            TaskRequest::Get(id.clone()),
            TaskRequest::Cancel(id.clone()),
            TaskRequest::Update(id.clone(), Map::new()),
        ] {
            let error = tasks.serve("d", &request, at(1)).expect_err("not d's");
            assert_eq!(error.code, crate::rpc::PARAMS);
        }
        assert!(tasks.get("d", &id).is_none() && tasks.get("c", &id).is_some());
    }

    #[test]
    fn a_task_is_kept_ten_minutes_after_it_ends_and_the_store_has_a_most() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        tasks.set(&id, State::Canceled, None, at(10));
        assert!(get(&mut tasks, "c", &id, at(610)).is_ok());
        assert!(get(&mut tasks, "c", &id, at(611)).is_err());
        for _ in 0..TASKS_MAX {
            made(&mut tasks, at(700));
        }
        assert_eq!(tasks.create("c", at(9000)).err(), Some(Full::Tasks));
    }

    #[test]
    fn a_request_names_its_task_and_an_update_has_responses() {
        let params = |value: Value| value.as_object().expect("an object").clone();
        assert_eq!(
            request("tasks/get", &params(json!({ "taskId": "a" }))),
            Ok(TaskRequest::Get("a".into()))
        );
        assert!(request("tasks/get", &params(json!({}))).is_err());
        assert!(request("tasks/update", &params(json!({ "taskId": "a" }))).is_err());
    }
}
