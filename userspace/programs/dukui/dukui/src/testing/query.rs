// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's queries by their IDs (section 23.2 of the design), asked as a
//! client asks them and read back as the type the query answers with.

use std::time::Duration;

use serde::de::{Deserialize, Deserializer};
use serde_json::{Map, Value as Json};

use super::TestApp;
use crate::actions::Answer;
use crate::encoding::Value;
use crate::task::Making;

/// How long a test waits for an answer that comes later, as a client does.
const ANSWER_MOST: Duration = Duration::from_secs(10);

/// An answer read back as its type.
struct Read<T>(T);

impl<'de, T: Value> Deserialize<'de> for Read<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Read<T>, D::Error> {
        T::read(from).map(Read)
    }
}

impl TestApp {
    /// Asks the app the query `id` with `arguments`, an object written with
    /// [`json!`](crate::testing::json) as a client sends it, and reads the
    /// answer as a `T`.
    ///
    /// ```
    /// # use dukui::testing::{TestApp, json};
    /// # fn ask(app: &mut TestApp) {
    /// let titles = app.query_id::<Vec<String>>("note.titles", json!({}));
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// What a client would read: the query's own error, or why the app
    /// could not answer.
    ///
    /// # Panics
    ///
    /// When `arguments` is no object, or the answer is no `T`.
    pub fn query_id<T: Value>(&mut self, id: &str, arguments: Json) -> Result<T, String> {
        self.settle();
        let Json::Object(arguments) = arguments else {
            panic!("the arguments of {id} are an object, such as `json!({{}})`");
        };
        let runtime = self.engine_mut().host.runtime_mut();
        let Some(owner) = runtime.query_owner(id) else {
            return Err(format!("the app has no query `{id}`"));
        };
        let answer = match runtime.ask(owner, id, &arguments)? {
            Answer::Now(answer) => answer?,
            Answer::Later(task) => waited(task)?,
        };
        let read = Read::<T>::deserialize(answer.clone());
        match read {
            Ok(Read(value)) => Ok(value),
            Err(why) => panic!("{id} answered {answer}, which is not what the test reads: {why}"),
        }
    }

    /// The answer of each query that takes no argument and answers at once,
    /// a line each, which undoing a change must bring back.
    pub(super) fn plain_answers(&mut self) -> String {
        let runtime = self.engine_mut().host.runtime_mut();
        let mut answers = String::new();
        for owner in runtime.owners() {
            let Some(offered) = runtime.offering_of(owner).and_then(|offering| offering.queries)
            else {
                continue;
            };
            for query in (offered.schemas)(&mut crate::folder::Types::default()) {
                if !query.args.is_empty() {
                    continue;
                }
                let id = format!("{}.{}", offered.prefix, query.name);
                if let Ok(Answer::Now(answer)) = runtime.ask(owner, &id, &Map::new()) {
                    answers.push_str(&format!("{id} {answer:?}\n"));
                }
            }
        }
        answers
    }
}

/// Waits for an answer a task makes.
fn waited(making: Making<Result<Json, String>>) -> Result<Json, String> {
    let task = match making {
        Making::Awaits(task) => task,
        Making::Blocks(work) => return work(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|why| panic!("the test could not make a runtime to wait in: {why}"));
    runtime
        .block_on(async { tokio::time::timeout(ANSWER_MOST, task).await })
        .unwrap_or_else(|_| Err("The app took too long to answer.".to_owned()))
}

#[cfg(test)]
impl TestApp {
    /// The running app and its window's root, for a test of what reads an
    /// owner's commands and queries.
    pub(crate) fn runtime(&mut self) -> (&mut crate::runtime::Runtime, crate::ids::Address) {
        self.settle();
        let host = &mut self.engine_mut().host;
        let root = host.shown().root();
        (host.runtime_mut(), crate::ids::Address::Instance(root))
    }
}
