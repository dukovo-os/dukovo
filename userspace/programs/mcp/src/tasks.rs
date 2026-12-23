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
//! shows a task only to the client that made it, and keeps one for
//! [`KEPT`] after it ends. It holds at most [`TASKS_EACH`] of one client,
//! so that none keeps another from getting any, and [`TASKS_MAX`] in all.
//! Past either, the client's own ended task that is the oldest makes room.
//! When it has none, [`Tasks::create`] says [`Full::Tasks`], and the server
//! holds the request open, as it does for a client without the extension.
//! What the ended tasks of one client hold is bounded too, by [`HELD_MAX`]:
//! past it the oldest ended one goes before its time.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::elicit::KEY;
use crate::rpc::Error;
use crate::seal::{NoRandom, random};
use crate::skills::hex;
use crate::time::iso_8601;

/// The extension's identifier, in capabilities.
pub const EXTENSION: &str = "io.modelcontextprotocol/tasks";
/// The most tasks the store holds of one client, ended ones included.
pub const TASKS_EACH: usize = 64;
/// The most tasks the store holds of all clients together.
pub const TASKS_MAX: usize = 512;
/// The most bytes the answers of one client's ended tasks hold together,
/// the last one that ended aside: a few of the largest.
pub const HELD_MAX: usize = 16 << 20;
/// How long a task and its answer are kept after it ends, while its client
/// has room for them.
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
    /// How many forms it has asked.
    forms: u32,
    /// Its place among those that ended, and the bytes its answer holds.
    ended: u64,
    held: usize,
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

/// Roughly the bytes `value` holds in memory: a long list of small numbers
/// takes many times its length as JSON.
fn weight(value: &Value) -> usize {
    size_of::<Value>()
        + match value {
            Value::String(text) => text.len(),
            Value::Array(items) => items.iter().map(weight).sum(),
            Value::Object(members) => {
                members.iter().map(|(name, value)| name.len() + weight(value)).sum()
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => 0,
        }
}

/// Why no task was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    /// The client has [`TASKS_EACH`] tasks or the store [`TASKS_MAX`], and
    /// none of the client's has ended. The server holds the request open
    /// in place of a task.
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
    /// How many have ended.
    ended: u64,
}

impl Tasks {
    /// A new working task of the client `owner`.
    ///
    /// # Errors
    ///
    /// When there is no room for it or the system gives no random bytes.
    pub fn create(&mut self, owner: &str, now: SystemTime) -> Result<&Task, Full> {
        self.sweep(now);
        let id = hex(&random::<16>()?);
        let own = self.all.values().filter(|task| task.owner == owner);
        if self.all.len() >= TASKS_MAX || own.clone().count() >= TASKS_EACH {
            let ended = own.filter(|task| task.state.is_final());
            let oldest = ended.min_by_key(|task| task.updated).ok_or(Full::Tasks)?.id.clone();
            self.all.remove(&oldest);
        }
        let task = Task {
            id: id.clone(),
            owner: owner.to_string(),
            state: State::Working,
            message: None,
            created: now,
            updated: now,
            forms: 0,
            ended: 0,
            held: 0,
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

    /// The key of the next form that the task `id` asks: [`KEY`], then
    /// `target-2`, `target-3` and so on, none twice while the task lives.
    /// The extension wants it so, since a client passes over a key it has
    /// seen. Nothing for a task that has ended or is not there.
    pub fn next_form_key(&mut self, id: &str) -> Option<String> {
        let task = self.all.get_mut(id).filter(|task| !task.state.is_final())?;
        task.forms += 1;
        Some(if task.forms == 1 { KEY.into() } else { format!("{KEY}-{}", task.forms) })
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
        if state.is_final() {
            self.ended += 1;
            task.ended = self.ended;
            task.held = match &state {
                State::Completed(value) | State::Failed(value) => weight(value),
                _ => 0,
            };
        }
        task.state = state;
        task.message = message;
        task.updated = now;
        let owner = task.owner.clone();
        self.make_room(&owner, id);
        self.all.get(id)
    }

    /// Lets the oldest ended tasks of `owner` go, `keep` aside, until the
    /// others hold no more than [`HELD_MAX`].
    fn make_room(&mut self, owner: &str, keep: &str) {
        loop {
            let ended =
                || self.all.values().filter(|one| one.owner == owner && one.state.is_final());
            if ended().map(|one| one.held).sum::<usize>() <= HELD_MAX {
                return;
            }
            let others = ended().filter(|one| one.id != keep);
            let Some(oldest) = others.min_by_key(|one| one.ended).map(|one| one.id.clone()) else {
                return;
            };
            self.all.remove(&oldest);
        }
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
    fn ended_tasks_hold_no_more_than_their_bound_and_the_oldest_goes_first() {
        let mut tasks = Tasks::default();
        let working = made(&mut tasks, at(0));
        let answer = || State::Completed(json!({ "text": "x".repeat(HELD_MAX / 3) }));
        let ended: Vec<String> = (1..=4)
            .map(|second| {
                let id = made(&mut tasks, at(second));
                tasks.set(&id, answer(), None, at(second)).expect("it ends");
                id
            })
            .collect();
        let there: Vec<bool> = ended.iter().map(|id| tasks.get("c", id).is_some()).collect();
        assert_eq!(there, [false, false, true, true]);
        assert!(tasks.get("c", &working).is_some(), "one that goes on stays");
        // Small numbers take far more memory than their length as JSON.
        let numbers = State::Completed(vec![1; HELD_MAX / 16].into());
        tasks.set(&working, numbers, None, at(5)).expect("it ends");
        assert!(tasks.get("c", &working).is_some(), "the last to end is kept");
        assert!(ended.iter().all(|id| tasks.get("c", id).is_none()));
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
    fn a_task_is_kept_ten_minutes_after_it_ends() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        tasks.set(&id, State::Canceled, None, at(10));
        assert!(get(&mut tasks, "c", &id, at(610)).is_ok());
        assert!(get(&mut tasks, "c", &id, at(611)).is_err());
    }

    #[test]
    fn a_client_with_no_room_loses_its_oldest_ended_task_and_no_other_client_s() {
        let mut tasks = Tasks::default();
        let other = tasks.create("d", at(0)).expect("room").id().to_string();
        tasks.set(&other, State::Canceled, None, at(0));
        let all: Vec<String> = (0..TASKS_EACH).map(|_| made(&mut tasks, at(1))).collect();
        assert_eq!(tasks.create("c", at(2)).err(), Some(Full::Tasks));
        assert!(tasks.create("e", at(2)).is_ok());

        tasks.set(&all[1], State::Canceled, None, at(3));
        tasks.set(&all[0], State::Canceled, None, at(4));
        made(&mut tasks, at(5));
        assert!(tasks.get("c", &all[1]).is_none(), "the one that ended first");
        assert!(tasks.get("c", &all[0]).is_some());
        made(&mut tasks, at(5));
        assert!(tasks.get("c", &all[0]).is_none());
        assert_eq!(tasks.create("c", at(6)).err(), Some(Full::Tasks));
        assert!(tasks.get("d", &other).is_some());
    }

    #[test]
    fn the_tasks_of_all_clients_have_a_most() {
        let mut tasks = Tasks::default();
        let own = tasks.create("c", at(0)).expect("room").id().to_string();
        for n in 1..TASKS_MAX {
            tasks.create(&format!("client {}", n / 8), at(0)).expect("room");
        }
        assert_eq!(tasks.create("new", at(1)).err(), Some(Full::Tasks));
        tasks.set(&own, State::Canceled, None, at(1));
        assert_eq!(tasks.create("new", at(1)).err(), Some(Full::Tasks), "none of its own ended");
        assert!(tasks.create("c", at(1)).is_ok());
        assert_eq!(tasks.all.len(), TASKS_MAX);
    }

    #[test]
    fn each_form_of_a_task_has_a_key_of_its_own() {
        let mut tasks = Tasks::default();
        let id = made(&mut tasks, at(0));
        let requests = |tasks: &mut Tasks| {
            let key = tasks.next_form_key(&id).expect("a key");
            let mut requests = Map::new();
            requests.insert(key.clone(), json!({ "method": "elicitation/create" }));
            tasks.set(&id, State::InputRequired(requests), None, at(1));
            key
        };
        assert_eq!(requests(&mut tasks), "target");
        assert_eq!(requests(&mut tasks), "target-2");
        // An answer to the first form is none to the second.
        let update = |tasks: &mut Tasks, key: &str| {
            let mut responses = Map::new();
            responses.insert(key.into(), json!({ "action": "accept" }));
            match tasks.serve("c", &TaskRequest::Update(id.clone(), responses), at(2)) {
                Ok(Served::Updated(answered)) => answered.len(),
                other => panic!("not an update: {other:?}"),
            }
        };
        assert_eq!(update(&mut tasks, "target"), 0);
        assert_eq!(update(&mut tasks, "target-2"), 1);
        assert_eq!(tasks.next_form_key(&id).as_deref(), Some("target-3"));
        tasks.set(&id, State::Canceled, None, at(3));
        assert_eq!(tasks.next_form_key(&id), None);
        assert_eq!(tasks.next_form_key("none"), None);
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
