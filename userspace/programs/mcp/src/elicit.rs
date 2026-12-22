// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Elicitation's one form: a choice between targets, asked of a client of
//! 2026-07-28 that declares elicitation, as `input_required` (and, in a
//! task, as the task's input request). Its answer only names a target. It
//! is never consent, since it comes from the client's side.
//!
//! The server keeps nothing between the question and the answer but the
//! sealed `requestState`, which holds the client, the tool, a digest of
//! the arguments, the choices offered and an expiry [`STATE_TTL`] on. A
//! state is answered once: [`Forms`] remembers the spent ones until they
//! expire.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::seal::{NoRandom, Sealer};
use crate::skills::digest;
use crate::time::seconds;

/// The key of the one input request, and of its response.
pub const KEY: &str = "target";
/// How long a question may be answered.
pub const STATE_TTL: Duration = Duration::from_secs(60);
/// The most spent states remembered. While that many are unexpired, no
/// further answer is accepted.
pub const SPENT_MAX: usize = 1024;

/// One thing the client may choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What the answer says, which the server alone reads.
    pub value: String,
    /// What a person or a model reads.
    pub title: String,
}

/// What a question is about. An answer is accepted only for the same.
#[derive(Clone, Copy, Debug)]
pub struct Binding<'a> {
    /// The client, as the server knows it.
    pub client: &'a str,
    /// The tool called.
    pub tool: &'a str,
    /// Its arguments.
    pub arguments: &'a Map<String, Value>,
}

/// A question, ready to send as an `input_required` result.
#[derive(Clone, Debug, PartialEq)]
pub struct InputRequired {
    /// The input requests, by key.
    pub requests: Map<String, Value>,
    /// The state the client gives back.
    pub state: String,
}

/// What a retried request brings back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retry {
    /// `inputResponses`, by key.
    pub responses: Map<String, Value>,
    /// `requestState`.
    pub state: String,
}

impl Retry {
    /// What `params` bring back, when they are a retry.
    pub(crate) fn of(params: &Map<String, Value>) -> Option<Retry> {
        let responses = params.get("inputResponses").and_then(Value::as_object);
        let state = params.get("requestState").and_then(Value::as_str);
        (responses.is_some() || state.is_some()).then(|| Retry {
            responses: responses.cloned().unwrap_or_default(),
            state: state.unwrap_or_default().to_string(),
        })
    }
}

/// The request of the form that offers `choices` under `message`.
fn form(message: &str, choices: &[Choice]) -> Value {
    let offered: Vec<Value> =
        choices.iter().map(|c| json!({ "const": c.value, "title": c.title })).collect();
    json!({
        "method": "elicitation/create",
        "params": {
            "mode": "form",
            "message": message,
            "requestedSchema": {
                "type": "object",
                "properties": { KEY: { "type": "string", "oneOf": offered } },
                "required": [KEY],
            },
        },
    })
}

/// `value` with every object's members in order, so that the same
/// arguments have the same digest however they were written.
fn ordered(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let sorted: BTreeMap<&String, &Value> = fields.iter().collect();
            sorted.into_iter().map(|(name, value)| (name.clone(), ordered(value))).collect()
        }
        Value::Array(items) => items.iter().map(ordered).collect(),
        other => other.clone(),
    }
}

/// What the questions are sealed with, and which were answered.
#[derive(Debug)]
pub struct Forms {
    sealer: Sealer,
    /// The spent states, each with the second it expires.
    spent: BTreeMap<String, u64>,
}

impl Forms {
    /// With a key of its own.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn new() -> Result<Forms, NoRandom> {
        Ok(Forms { sealer: Sealer::new()?, spent: BTreeMap::new() })
    }

    /// The question that offers `choices` under `message`, asked at `now`.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn ask(
        &self,
        binding: &Binding<'_>,
        message: &str,
        choices: &[Choice],
        now: SystemTime,
    ) -> Result<InputRequired, NoRandom> {
        let arguments = ordered(&Value::Object(binding.arguments.clone()));
        let sealed = json!({
            "tool": binding.tool,
            "arguments": digest(arguments.to_string().as_bytes()),
            "choices": choices.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(),
            "expires": seconds(now) + STATE_TTL.as_secs(),
        });
        let state = self.sealer.seal(binding.client.as_bytes(), sealed.to_string().as_bytes())?;
        let mut requests = Map::new();
        requests.insert(KEY.into(), form(message, choices));
        Ok(InputRequired { requests, state })
    }

    /// The value the client chose, when `retry` answers a question asked
    /// for `binding` that has not expired or been answered, with a value
    /// that was offered. Anything else is to be asked again.
    pub fn answer(
        &mut self,
        binding: &Binding<'_>,
        retry: &Retry,
        now: SystemTime,
    ) -> Option<String> {
        let plain = self.sealer.open(binding.client.as_bytes(), &retry.state)?;
        let sealed: Value = serde_json::from_slice(&plain).ok()?;
        let expires = sealed.get("expires").and_then(Value::as_u64)?;
        let now = seconds(now);
        if now > expires {
            return None;
        }
        let arguments = ordered(&Value::Object(binding.arguments.clone()));
        if sealed.get("tool")?.as_str()? != binding.tool
            || sealed.get("arguments")?.as_str()? != digest(arguments.to_string().as_bytes())
        {
            return None;
        }
        self.spent.retain(|_, until| *until >= now);
        if self.spent.contains_key(&retry.state) || self.spent.len() >= SPENT_MAX {
            return None;
        }
        self.spent.insert(retry.state.clone(), expires);
        let response = retry.responses.get(KEY)?;
        if response.get("action")?.as_str()? != "accept" {
            return None;
        }
        let chosen = response.get("content")?.get(KEY)?.as_str()?;
        let offered = sealed.get("choices")?.as_array()?;
        offered.iter().any(|one| one == chosen).then(|| chosen.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    fn choices() -> [Choice; 2] {
        [
            Choice { value: "w1:l1".into(), title: "list 1 in window 1".into() },
            Choice { value: "w1:l2".into(), title: "list 2 in window 1".into() },
        ]
    }

    fn arguments(value: &Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    fn retry(state: &str, action: &str, chosen: &str) -> Retry {
        let params = json!({
            "inputResponses": { KEY: { "action": action, "content": { KEY: chosen } } },
            "requestState": state,
        });
        Retry::of(&arguments(&params)).expect("a retry")
    }

    #[test]
    fn the_form_offers_the_choices_by_title() {
        let forms = Forms::new().expect("random bytes");
        let given = Map::new();
        let binding = Binding { client: "c", tool: "t", arguments: &given };
        let asked = forms.ask(&binding, "Which list?", &choices(), UNIX_EPOCH).expect("asked");
        let request = &asked.requests[KEY];
        assert_eq!(request["method"], "elicitation/create");
        assert_eq!(request["params"]["mode"], "form");
        assert_eq!(
            request["params"]["requestedSchema"]["properties"][KEY]["oneOf"][1],
            json!({ "const": "w1:l2", "title": "list 2 in window 1" })
        );
    }

    #[test]
    fn an_answer_is_taken_once_from_the_same_client_for_the_same_call_in_time() {
        let mut forms = Forms::new().expect("random bytes");
        let given = arguments(&json!({ "a": 1, "b": { "c": 2 } }));
        let binding = Binding { client: "c", tool: "t", arguments: &given };
        let now = UNIX_EPOCH + Duration::from_secs(100);
        let ask = |forms: &mut Forms| {
            forms.ask(&binding, "Which?", &choices(), now).expect("asked").state
        };
        let other = arguments(&json!({ "a": 2 }));
        let state = ask(&mut forms);
        for wrong in [
            Binding { client: "d", ..binding },
            Binding { tool: "u", ..binding },
            Binding { arguments: &other, ..binding },
        ] {
            assert_eq!(forms.answer(&wrong, &retry(&state, "accept", "w1:l1"), now), None);
        }
        let late = now + STATE_TTL + Duration::from_secs(1);
        assert_eq!(forms.answer(&binding, &retry(&state, "accept", "w1:l1"), late), None);
        let chosen = forms.answer(&binding, &retry(&state, "accept", "w1:l2"), now);
        assert_eq!(chosen.as_deref(), Some("w1:l2"));
        assert_eq!(forms.answer(&binding, &retry(&state, "accept", "w1:l2"), now), None);
        // A choice that was not offered, a refusal and a changed state.
        let state = ask(&mut forms);
        assert_eq!(forms.answer(&binding, &retry(&state, "accept", "w9:l9"), now), None);
        let state = ask(&mut forms);
        assert_eq!(forms.answer(&binding, &retry(&state, "decline", "w1:l1"), now), None);
        let state = ask(&mut forms);
        let cut = &state[1..];
        assert_eq!(forms.answer(&binding, &retry(cut, "accept", "w1:l1"), now), None);
    }

    #[test]
    fn only_a_retry_has_what_one_brings_back() {
        assert_eq!(Retry::of(&Map::new()), None);
        let only = Retry::of(&arguments(&json!({ "requestState": "x" }))).expect("a retry");
        assert_eq!((only.state.as_str(), only.responses.len()), ("x", 0));
    }
}
