// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Change notices: what a client listens for, and the notice each change
//! is. A legacy client gets the `list_changed` notices on its connection
//! and `updated` for each URI it named in `resources/subscribe`; a client
//! of 2026-07-28 opens `subscriptions/listen` with a [`Filter`] and gets
//! only what the server acknowledged, each notice tagged with the
//! request's ID.

use serde_json::{Map, Value, json};

use crate::rpc::Error;

/// The most `subscriptions/listen` requests open at once.
pub const SUBSCRIPTIONS_MAX: usize = 16;
/// The most resources one connection subscribes to, over all its
/// subscriptions.
pub const URIS_MAX: usize = 256;

/// The key of a notice's `_meta` that names its subscription.
pub(crate) const SUBSCRIPTION_KEY: &str = "io.modelcontextprotocol/subscriptionId";

/// Something that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The list of tools.
    Tools,
    /// The list of prompts.
    Prompts,
    /// The list of resources.
    Resources,
    /// The content of the resource at this address.
    Resource(String),
}

impl Change {
    /// The notification's method.
    pub(crate) fn method(&self) -> &'static str {
        match self {
            Change::Tools => "notifications/tools/list_changed",
            Change::Prompts => "notifications/prompts/list_changed",
            Change::Resources => "notifications/resources/list_changed",
            Change::Resource(_) => "notifications/resources/updated",
        }
    }

    /// The notification's parameters, without its `_meta`.
    pub(crate) fn params(&self) -> Value {
        match self {
            Change::Resource(uri) => json!({ "uri": uri }),
            Change::Tools | Change::Prompts | Change::Resources => json!({}),
        }
    }
}

/// What a `subscriptions/listen` asks for, or what the server agrees to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Changes of the list of tools.
    pub tools: bool,
    /// Changes of the list of prompts.
    pub prompts: bool,
    /// Changes of the list of resources.
    pub resources: bool,
    /// Changes of these resources.
    pub uris: Vec<String>,
    /// The state of these tasks, under the Tasks extension.
    pub tasks: Vec<String>,
}

impl Filter {
    /// Whether `change` is one this asks for.
    pub(crate) fn wants(&self, change: &Change) -> bool {
        match change {
            Change::Tools => self.tools,
            Change::Prompts => self.prompts,
            Change::Resources => self.resources,
            Change::Resource(uri) => self.uris.contains(uri),
        }
    }

    /// The part of this that `honored` agrees to: nothing is sent that
    /// was not asked for.
    pub(crate) fn within(&self, honored: &Filter) -> Filter {
        let both = |asked: &[String], agreed: &[String]| {
            asked.iter().filter(|one| agreed.contains(one)).cloned().collect()
        };
        Filter {
            tools: self.tools && honored.tools,
            prompts: self.prompts && honored.prompts,
            resources: self.resources && honored.resources,
            uris: both(&self.uris, &honored.uris),
            tasks: both(&self.tasks, &honored.tasks),
        }
    }

    /// The filter as an acknowledgment writes it: what is not agreed to
    /// is left out.
    pub(crate) fn json(&self) -> Value {
        let mut object = json!({});
        for (key, on) in [
            ("toolsListChanged", self.tools),
            ("promptsListChanged", self.prompts),
            ("resourcesListChanged", self.resources),
        ] {
            if on {
                object[key] = true.into();
            }
        }
        if !self.uris.is_empty() {
            object["resourceSubscriptions"] = self.uris.clone().into();
        }
        if !self.tasks.is_empty() {
            object["taskIds"] = self.tasks.clone().into();
        }
        object
    }
}

/// The filter that `params` of a `subscriptions/listen` ask for.
///
/// # Errors
///
/// Parameters with no filter, one of the wrong shape, or more addresses
/// or tasks than a filter may name.
pub(crate) fn filter(params: &Map<String, Value>) -> Result<Filter, Error> {
    let Some(Value::Object(asked)) = params.get("notifications") else {
        return Err(Error::params("the request has no notifications to listen for"));
    };
    let flag = |key: &str| match asked.get(key) {
        None => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(Error::params(format!("{key} is not true or false"))),
    };
    let names = |key: &str| {
        let Some(given) = asked.get(key) else {
            return Ok(Vec::new());
        };
        let bad = || Error::params(format!("{key} is not a list of strings"));
        let list = given.as_array().ok_or_else(bad)?;
        if list.len() > URIS_MAX {
            return Err(Error::params(format!("{key} names more than {URIS_MAX}")));
        }
        list.iter().map(|one| one.as_str().map(str::to_string).ok_or_else(bad)).collect()
    };
    Ok(Filter {
        tools: flag("toolsListChanged")?,
        prompts: flag("promptsListChanged")?,
        resources: flag("resourcesListChanged")?,
        uris: names("resourceSubscriptions")?,
        tasks: names("taskIds")?,
    })
}

/// The notification of `method` with `params`, tagged with the
/// subscription `id` when it is one's.
pub(crate) fn notification(method: &str, mut params: Value, id: Option<Value>) -> Value {
    if let Some(id) = id {
        params["_meta"] = json!({ SUBSCRIPTION_KEY: id });
    }
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(value: &Value) -> Map<String, Value> {
        value.as_object().expect("an object").clone()
    }

    #[test]
    fn a_filter_is_read_and_cut_to_what_the_server_agrees_to() {
        let asked = filter(&params(&json!({ "notifications": {
            "toolsListChanged": true,
            "resourceSubscriptions": ["a:1", "a:2"],
        } })))
        .expect("a filter");
        assert!(asked.wants(&Change::Tools) && !asked.wants(&Change::Prompts));
        assert!(asked.wants(&Change::Resource("a:2".into())));
        let honored = Filter {
            tools: true,
            prompts: true,
            uris: vec!["a:2".into(), "a:3".into()],
            ..Filter::default()
        };
        assert_eq!(
            asked.within(&honored).json(),
            json!({ "toolsListChanged": true, "resourceSubscriptions": ["a:2"] })
        );
    }

    #[test]
    fn a_filter_of_the_wrong_shape_is_refused() {
        let many: Vec<String> = (0..=URIS_MAX).map(|n| n.to_string()).collect();
        for wrong in [
            json!({}),
            json!({ "notifications": [] }),
            json!({ "notifications": { "toolsListChanged": 1 } }),
            json!({ "notifications": { "resourceSubscriptions": "a" } }),
            json!({ "notifications": { "taskIds": [1] } }),
            json!({ "notifications": { "resourceSubscriptions": many } }),
        ] {
            assert!(filter(&params(&wrong)).is_err(), "{wrong}");
        }
    }
}
