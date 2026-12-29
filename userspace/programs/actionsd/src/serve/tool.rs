// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A call of an action, as a tool of its own or through `call`: the checks
//! of its arguments, the task it may be answered with, and its end.

use std::time::Duration;

use dukui_actions_protocol::{Arguments, Target};
use manifest::bundle::actions::{Action, ActionKind, ActionOwner};
use mcp::connection::Key;
use mcp::content::Block;
use mcp::elicit::{Binding, Choice, KEY, Retry, STATE_TTL};
use mcp::protocol::{ClientCan, Reply};
use mcp::tasks::State as TaskState;
use mcp::tool::ToolResult;
use serde_json::Value;

use super::own::paced;
use super::target::{self, Wanted};
use super::{ASKED_MOST, Desk, Pending, View, Wish, arguments, result};
use crate::catalog::App;
use crate::state::{Came, Order, Wants};
use crate::told::Told;

/// The arguments DukUI adds to a component's tool.
const WINDOW: &str = "_window";
const TARGET: &str = "_target";

/// What a form asks, in English, for the client.
const FORM_MESSAGE: &str = "Which part of the window should this go to?";

/// How a call is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answering {
    /// By the request that is held.
    Held(Key),
    /// By the task of this ID.
    Task(String),
}

/// A call under way, or a task that waits for the client to choose.
#[derive(Debug)]
pub(super) struct Calling {
    pub(super) reply: Answering,
    can: ClientCan,
    /// Without a target.
    order: Order,
    /// The arguments as the client sent them, which a form is bound to.
    given: Arguments,
    wanted: Option<Wanted>,
    /// Whether it went again with a target.
    resent: bool,
    /// The sealed state and the key of the form a task waits for.
    form: Option<(String, String)>,
    /// When the form runs out.
    pub(super) expires: Option<Duration>,
    /// The targets of the form a task waits for, in words.
    listed: String,
}

impl Calling {
    pub(super) fn held(&self) -> Option<Key> {
        match self.reply {
            Answering::Held(key) => Some(key),
            Answering::Task(_) => None,
        }
    }

    /// What a form is bound to.
    fn bound(&self) -> String {
        format!("{:?}/{}", self.order.app, self.order.action)
    }
}

/// Whether the client said no to the form under `form`, or gave it up.
fn declined(responses: &serde_json::Map<String, Value>, form: &str) -> bool {
    let action = responses.get(form).and_then(|response| response.get("action"));
    matches!(action.and_then(Value::as_str), Some("decline" | "cancel"))
}

/// The order of a call of `action` of `app` with `given`, and the target it
/// names.
fn order(app: &App, action: &Action, given: &Arguments) -> Result<(Order, Option<Wanted>), String> {
    let mut clean = given.clone();
    let (mut window, mut wanted) = (None, None);
    if action.owner == ActionOwner::Component {
        if let Some(value) = clean.remove(WINDOW) {
            let number = value.as_u64().and_then(|number| u32::try_from(number).ok());
            window = Some(number.ok_or("`_window` must be a window's number, from `apps`.")?);
        }
        if let Some(value) = clean.remove(TARGET) {
            let text = value.as_str().ok_or_else(|| target::unreadable(&value.to_string()))?;
            let named = Wanted::Named(text.to_owned());
            let of = target::window(&named).ok_or_else(|| target::unreadable(text))?;
            if window.is_some_and(|window| window != of) {
                return Err("`_window` and `_target` name different windows.".into());
            }
            (window, wanted) = (Some(of), Some(named));
        }
    }
    arguments::check(action.input_schema.json(), &clean)?;
    let order = Order {
        app: app.key.clone(),
        action: action.id.clone(),
        arguments: clean,
        window,
        target: None,
    };
    Ok((order, wanted))
}

impl Desk {
    /// Calls `action` of `app`, one the client reaches, with `given`.
    pub(super) fn start(
        &mut self,
        view: &View<'_>,
        key: Key,
        (app, action): (&App, &Action),
        given: Arguments,
        can: ClientCan,
        retry: Option<&Retry>,
    ) {
        // Nothing is called again after a no: by then one target may be left,
        // which the call would take.
        if let Some(retry) = retry.filter(|retry| declined(&retry.responses, KEY)) {
            let asked = self.asked.iter().find(|(state, _)| *state == retry.state);
            let listed = asked.map_or("No target was chosen.", |(_, listed)| listed.as_str());
            let refused =
                paced(view).map_or_else(|told| result::told(&told), |()| ToolResult::error(listed));
            return self.answer(view, key, Ok(Reply::Tool(refused)));
        }
        let (order, mut wanted) = match order(app, action, &given) {
            Ok(checked) => checked,
            Err(why) => {
                let why = paced(view).err().unwrap_or(Told::Arguments(why));
                let refused = result::told(&why);
                return self.answer(view, key, Ok(Reply::Tool(refused)));
            }
        };
        let long = action.kind == ActionKind::Command && (action.long || result::returns(action));
        let mut calling = Calling {
            reply: Answering::Held(key),
            can,
            order,
            given,
            wanted: None,
            resent: false,
            form: None,
            expires: None,
            listed: String::new(),
        };
        if let Some(retry) = retry {
            wanted = self.chosen(view, &calling, KEY, retry).or(wanted);
        }
        if let Some(wanted) = &wanted {
            calling.order.window = target::window(wanted).or(calling.order.window);
        }
        calling.wanted = wanted;
        if long && can.tasks {
            // With no room for one, the request is held.
            if let Some(id) = self.new_task(view) {
                calling.reply = Answering::Task(id.clone());
                self.answer_with_task(view, key, &id);
            }
        }
        let wants = Wants::Call(calling.order.clone());
        self.want(Pending::Call(Box::new(calling)), wants);
    }

    /// The call under `number` waits, for a card or for its app: a client
    /// that takes tasks gets one for it (design 43.2).
    pub fn waits(&mut self, view: &View<'_>, number: u64) -> Vec<Wish> {
        let held = match self.pending.get(&number) {
            Some(Pending::Call(calling)) if calling.can.tasks => calling.held(),
            _ => None,
        };
        // With no room for one, the request stays held.
        if let Some(key) = held
            && let Some(id) = self.new_task(view)
            && let Some(Pending::Call(calling)) = self.pending.get_mut(&number)
        {
            calling.reply = Answering::Task(id.clone());
            self.answer_with_task(view, key, &id);
            self.wishes.push(Wish::Wants(number, Wants::Task));
        }
        std::mem::take(&mut self.wishes)
    }

    /// The target that `retry` chose, if it answers the form under `form`
    /// that was asked for this call.
    fn chosen(
        &mut self,
        view: &View<'_>,
        calling: &Calling,
        form: &str,
        retry: &Retry,
    ) -> Option<Wanted> {
        let client = format!("{:?}", view.named()?.identity);
        let tool = calling.bound();
        let binding = Binding { client: &client, tool: &tool, arguments: &calling.given };
        self.forms.as_mut()?.answer(&binding, form, retry, view.time()).map(Wanted::Token)
    }

    /// The call under `number` ended with `came`.
    pub(super) fn call_ended(
        &mut self,
        view: &View<'_>,
        number: u64,
        calling: Calling,
        came: Came,
    ) {
        let found = view
            .state
            .catalog
            .app(&calling.order.app)
            .and_then(|app| Some((app, app.action(&calling.order.action.0)?)));
        let result = match came {
            Came::Choose(targets) => return self.choose(view, number, calling, &targets),
            Came::Done { undo } => result::done(undo.as_deref()),
            Came::Told(told) => result::told(&told),
            Came::Value(value) => match found {
                Some((app, action)) => result::of(view, app, action, Ok(Some(value))),
                None => result::told(&Told::NoSuchAction),
            },
            Came::Pictured(value, png) => match found {
                Some((app, action)) => {
                    let mut result = result::of(view, app, action, Ok(Some(value)));
                    let (mime_type, bytes) = ("image/png".to_owned(), png.to_vec());
                    result.content.push(Block::Image { mime_type, bytes });
                    result
                }
                None => result::told(&Told::NoSuchAction),
            },
            _ => result::told(&Told::NotNow),
        };
        self.finish(view, &calling.reply, result);
    }

    /// Answers a call with `result`.
    pub(super) fn finish(&mut self, view: &View<'_>, reply: &Answering, result: ToolResult) {
        match reply {
            Answering::Held(key) => self.answer(view, *key, Ok(Reply::Tool(result))),
            Answering::Task(id) => self.complete_task(view, id, result),
        }
    }

    /// Several parts of windows can take the call.
    fn choose(&mut self, view: &View<'_>, number: u64, mut calling: Calling, targets: &[Target]) {
        if let Some(wanted) = calling.wanted.take()
            && !calling.resent
            && let Some(found) = target::found(&wanted, &self.salt, targets)
        {
            calling.order.target = Some(found.number);
            calling.order.window = Some(found.window);
            calling.resent = true;
            let wants = Wants::Call(calling.order.clone());
            calling.order.target = None;
            self.want(Pending::Call(Box::new(calling)), wants);
            return;
        }
        if calling.can.elicit && !calling.resent {
            match self.ask(view, number, calling, targets) {
                Ok(()) => return,
                Err(back) => calling = *back,
            }
        }
        let listed = ToolResult::error(target::listed(targets));
        self.finish(view, &calling.reply, listed);
    }

    /// Asks the client to choose, by a form: in the answer to its request,
    /// or in a task's state. Gives the call back when no form can be made.
    fn ask(
        &mut self,
        view: &View<'_>,
        number: u64,
        mut calling: Calling,
        targets: &[Target],
    ) -> Result<(), Box<Calling>> {
        if calling.can.tasks
            && let Answering::Held(key) = calling.reply
            && let Some(id) = self.new_task(view)
        {
            calling.reply = Answering::Task(id.clone());
            let waits = self.await_choice(view, &id, &mut calling, targets);
            self.answer_with_task(view, key, &id);
            if waits {
                self.pending.insert(number, Pending::Call(Box::new(calling)));
            }
            return Ok(());
        }
        match calling.reply.clone() {
            Answering::Held(key) => {
                let Some(asked) = self.form(view, &calling, KEY, targets) else {
                    return Err(Box::new(calling));
                };
                if self.asked.len() == ASKED_MOST {
                    self.asked.pop_front();
                }
                self.asked.push_back((asked.state.clone(), target::listed(targets)));
                self.answer(view, key, Ok(Reply::Input(asked)));
            }
            Answering::Task(id) => {
                if self.await_choice(view, &id, &mut calling, targets) {
                    self.pending.insert(number, Pending::Call(Box::new(calling)));
                }
            }
        }
        Ok(())
    }

    fn form(
        &self,
        view: &View<'_>,
        calling: &Calling,
        key: &str,
        targets: &[Target],
    ) -> Option<mcp::elicit::InputRequired> {
        let client = format!("{:?}", view.named()?.identity);
        let tool = calling.bound();
        let binding = Binding { client: &client, tool: &tool, arguments: &calling.given };
        let choices: Vec<Choice> = targets
            .iter()
            .map(|one| Choice { value: target::token(&self.salt, one), title: target::name(one) })
            .collect();
        self.forms.as_ref()?.ask(&binding, key, FORM_MESSAGE, &choices, view.time()).ok()
    }

    /// Puts the task `id` in wait for the choice of one of `targets`, or
    /// ends it with their list when no form can be made, and says whether
    /// it waits.
    fn await_choice(
        &mut self,
        view: &View<'_>,
        id: &str,
        calling: &mut Calling,
        targets: &[Target],
    ) -> bool {
        calling.wanted = None;
        let asked = self.tasks.next_form_key(id).and_then(|key| {
            let asked = self.form(view, calling, &key, targets)?;
            Some((key, asked))
        });
        let Some((key, asked)) = asked else {
            let listed = ToolResult::error(target::listed(targets));
            self.complete_task(view, id, listed);
            return false;
        };
        calling.form = Some((asked.state, key));
        calling.listed = target::listed(targets);
        calling.expires = Some(view.now.tick + STATE_TTL);
        self.set_task(view, id, TaskState::InputRequired(asked.requests), None);
        true
    }

    /// The client answered the form of the task `id` with `responses`.
    pub(super) fn answered_form(
        &mut self,
        view: &View<'_>,
        id: &str,
        responses: serde_json::Map<String, Value>,
    ) {
        let Some(number) = self.calling_of(id) else { return };
        let Some(Pending::Call(calling)) = self.pending.get_mut(&number) else { return };
        // An update that answers no form of this task changes nothing.
        let Some((state, key)) = calling.form.take_if(|(_, key)| responses.contains_key(key))
        else {
            return;
        };
        let Some(Pending::Call(mut calling)) = self.pending.remove(&number) else { return };
        calling.expires = None;
        if declined(&responses, &key) {
            let listed = ToolResult::error(calling.listed);
            return self.finish(view, &calling.reply, listed);
        }
        // A form that is not answered as asked is asked again, once the
        // app has said which targets there are now.
        let chosen = self.chosen(view, &calling, &key, &Retry { responses, state });
        calling.order.window = chosen.as_ref().and_then(target::window).or(calling.order.window);
        calling.wanted = chosen;
        self.set_task(view, id, TaskState::Working, None);
        let wants = Wants::Call(calling.order.clone());
        self.want(Pending::Call(calling), wants);
    }

    /// The number of the call the task `id` stands for.
    pub(super) fn calling_of(&self, id: &str) -> Option<u64> {
        let of = |pending: &Pending| match pending {
            Pending::Call(calling) => calling.reply == Answering::Task(id.to_owned()),
            _ => false,
        };
        self.pending.iter().find(|(_, pending)| of(pending)).map(|(number, _)| *number)
    }

    /// Ends the tasks whose forms ran out.
    pub(super) fn forms_ran_out(&mut self, view: &View<'_>) {
        let out: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, pending)| {
                matches!(pending, Pending::Call(calling)
                    if calling.expires.is_some_and(|at| at <= view.now.tick))
            })
            .map(|(number, _)| *number)
            .collect();
        for number in out {
            if let Some(Pending::Call(calling)) = self.pending.remove(&number) {
                self.finish(view, &calling.reply, result::told(&Told::NotAnswered));
            }
        }
    }

    /// The client gave up the task `id`.
    pub(super) fn stop_task(&mut self, id: &str) {
        let Some(number) = self.calling_of(id) else { return };
        if let Some(Pending::Call(calling)) = self.pending.remove(&number)
            && calling.expires.is_none()
        {
            self.wishes.push(Wish::Wants(number, Wants::Cancel));
        }
    }
}
