// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The description of the console's API (ADR 0545): the OpenAPI 3.1
//! document that `GET /api/1/openapi.json` answers to anyone, made from the
//! table of routes ([`routes`](super::routes)) and the actions the console
//! offers ([`actions::offered`]). A route or an action that is added to
//! either is in the document, and what it says of an action's arguments is
//! what [`actions::schema`] says, so that the description cannot differ
//! from what answers.
//!
//! A route of the table is one operation, named by its route's name in the
//! table, with its summary, its path parameters, the security it needs and
//! the errors it can give. An action is one operation, named by its ID: the
//! arguments its address holds are path parameters with the checks of their
//! fields, and the others are its request body, since a read is a `GET` and
//! takes none. The first good example of an action is the example of its
//! parameters and its body, so a tester can send it as it is.
//!
//! Each status an operation answers is listed with the error IDs it can
//! come with, from the checks that come before a route
//! ([`routes`](super::routes) says in which order), from the route's own
//! handler and, for an action, from its command: `{"error": {"id", "title",
//! "detail", ...}}` ([`errors`](super::errors)). Where the table does not
//! know the shape of what a route answers or takes, the document says so by
//! leaving it out: only an action's arguments and the `{action, args}` that
//! `POST /api/1/show` and `POST /api/1/check` take are described as a body.
//!
//! The ways to ask are the security schemes: `session`, the cookie of a
//! signed-in browser, with `csrf`, the header every change from a session
//! carries, `token`, an API token as a bearer, and `client`, an MCP
//! client's token as a bearer. An API token is for the operations tagged
//! `api` alone, and a client's for `/mcp` alone; any other route refuses
//! them.
//!
//! `/mcp` is described as what HTTP shows of it: the statuses, and that
//! a message goes in and an answer comes back. What the messages mean is
//! the Model Context Protocol's to say, and the server's own
//! `server/discover` and `tools/list` say the rest.
//!
//! When the document says something the console does not do, the unit
//! tests below check what they can, and the lab test `web-console/fuzz`
//! sends requests made from the document to a machine and fails on any
//! answer the document does not describe.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};
use spark_api::trial;

use super::actions::{self, Field, Registered, Runs, Through, containers, logs};
use super::errors::Kind;
use super::guard::{CSRF_HEADER, SESSION_COOKIE};
use super::mcp::offer::{Offer, offer};
use super::routes::{Access, Entry, Route, TABLE, Verb};
use super::scopes::Needed;
use super::serve::{HEAD_MAX, HEADERS_MAX};

/// The description of [`TABLE`]'s routes and of `actions`, in JSON.
///
/// It is written one path at a time: all of it as one [`Value`] takes some
/// seventy times the memory of its text.
///
/// # Errors
///
/// None that it is known to give: serde's, for what is not JSON.
pub fn text(actions: &[&dyn Registered]) -> serde_json::Result<Vec<u8>> {
    let mut paths = Paths { of: BTreeMap::new(), actions };
    for entry in TABLE {
        paths.of.entry(entry.path).or_default().push(Operation::Route(entry));
    }
    for action in actions {
        paths.of.entry(action.path()).or_default().push(Operation::Action(*action));
    }
    serde_json::to_vec(&Document {
        openapi: "3.1.0",
        info: info(),
        tags: tags(),
        paths,
        components: json!({ "securitySchemes": security_schemes(), "schemas": schemas() }),
    })
}

/// The same, read.
#[cfg(test)]
pub fn document(actions: &[&dyn Registered]) -> Value {
    serde_json::from_slice(&text(actions).unwrap()).unwrap()
}

/// The document, as it is written.
#[derive(Serialize)]
struct Document<'a> {
    openapi: &'static str,
    info: Value,
    tags: Value,
    paths: Paths<'a>,
    components: Value,
}

/// The operations by their paths, each path's made as it is written and
/// gone once it is.
struct Paths<'a> {
    of: BTreeMap<&'a str, Vec<Operation<'a>>>,
    /// Every action, which some routes' operations name.
    actions: &'a [&'a dyn Registered],
}

impl Serialize for Paths<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(self.of.iter().map(|(path, operations)| {
            let item: Map<String, Value> =
                operations.iter().map(|operation| operation.described(self.actions)).collect();
            (path, item)
        }))
    }
}

/// What a path answers to one method.
enum Operation<'a> {
    Route(&'a Entry),
    Action(&'a dyn Registered),
}

impl Operation<'_> {
    /// Its key in the item of its path, and what it is.
    fn described(&self, actions: &[&dyn Registered]) -> (String, Value) {
        match self {
            Operation::Route(entry) => (method(entry.verb).into(), route_operation(entry, actions)),
            Operation::Action(action) => {
                let method = if action.posts() { "post" } else { "get" };
                (method.into(), action_operation(*action))
            }
        }
    }
}

/// What it is a description of.
fn info() -> Value {
    json!({
        "title": "Dukovo Admin API",
        "version": "1",
        "description": "The API of the web console, admind(8). A request names this machine \
            in its Host header, or it is not answered (421). A request that changes \
            anything from a session must also come from the console's own origin, in its \
            Origin header, and carry the session's token in x-dukovo-csrf; one that brings \
            an API token needs neither, since a browser never sends a token by itself. A \
            request's line and headers come to at most 16 KiB and 64 headers, or it is \
            answered 431 with no body. A body is JSON, at most 64 KiB before sign-in and \
            1 MiB after. POST /mcp is the console's MCP server, for the clients an \
            administrator has let in: it takes a client's own token and nothing else.",
    })
}

/// The groups that its operations are in, by who is answered.
fn tags() -> Value {
    json!([
        { "name": "open", "description": "Answered to anyone." },
        { "name": "sign-in", "description": "Signs a browser in: at most ten requests a \
            minute from an address." },
        { "name": "session", "description": "For a signed-in session; a token is refused." },
        { "name": "api", "description": "For a signed-in session or an API token." },
        { "name": "mcp", "description": "The MCP server: for an AI client's token alone." },
    ])
}

/// The key of `verb` in a path item.
fn method(verb: Verb) -> &'static str {
    match verb {
        Verb::Get => "get",
        Verb::Post => "post",
        Verb::Head => "head",
    }
}

/// The parts of `path` that are arguments: `{name}` is `name`.
fn parameters_of(path: &str) -> impl Iterator<Item = &str> {
    path.split('/')
        .filter_map(|part| part.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')))
}

fn security_schemes() -> Value {
    json!({
        "session": {
            "type": "apiKey",
            "in": "cookie",
            "name": SESSION_COOKIE,
            "description": "The cookie a browser has once it is signed in. It is a __Host- \
                cookie, so it goes with requests to this machine's own name alone.",
        },
        "csrf": {
            "type": "apiKey",
            "in": "header",
            "name": CSRF_HEADER,
            "description": "The session's token, which a signed-in browser reads from \
                GET /api/1/session. With the cookie it makes a request that changes anything; \
                the request's Origin must be the console's own too, and Sec-Fetch-Site absent \
                or same-origin.",
        },
        "token": {
            "type": "http",
            "scheme": "bearer",
            "description": "An API token, from admin token add or the console's page for the \
                account. Its scopes name what it may do; it is never more than its owner.",
        },
        "client": {
            "type": "http",
            "scheme": "bearer",
            "description": "An AI client's token, dkc_..., from admin mcp add or the console's \
                AI clients page. It reads within the areas it was given, and what it asks to \
                change waits for an administrator's yes in the console.",
        },
    })
}

fn schemas() -> Value {
    json!({
        "Error": {
            "type": "object",
            "required": ["error"],
            "properties": {
                "error": {
                    "type": "object",
                    "required": ["id", "title", "detail"],
                    "properties": {
                        "id": {
                            "type": "string",
                            "pattern": "^[A-Z]{2,5}-[0-9]{3}$",
                            "description": "ADM-101 and on, or the ID the command gave when \
                                the action names it.",
                        },
                        "title": { "type": "string", "description": "What happened, in a few words." },
                        "detail": { "type": "string", "description": "What happened this time." },
                        "fix": { "type": "string", "description": "What a person can try." },
                        "field": {
                            "type": "string",
                            "description": "For ADM-125, the argument whose value cannot work.",
                        },
                        "command": {
                            "type": "object",
                            "description": "For a command that did not work, what ran.",
                            "required": ["argv", "status", "stderr"],
                            "properties": {
                                "argv": { "type": "array", "items": { "type": "string" } },
                                "status": { "type": "integer" },
                                "stderr": { "type": "string" },
                            },
                        },
                    },
                },
            },
        },
        "Done": {
            "type": "object",
            "required": ["done", "changed", "output"],
            "properties": {
                "done": { "const": true },
                "changed": {
                    "type": "boolean",
                    "description": "Whether the change moved anything: a change with nothing \
                        to compare always did.",
                },
                "output": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "The first lines the command printed.",
                },
                "answer": {
                    "description": "What the command answered, for one whose output is JSON \
                        that says whether it changed anything.",
                },
            },
        },
        "Started": {
            "type": "object",
            "required": ["task"],
            "properties": {
                "task": { "type": "integer", "description": "The task's number, for GET /api/1/tasks/{id}." },
            },
        },
        "McpAnswer": {
            "type": "object",
            "description": "A JSON-RPC 2.0 response: a result, or an error with its code.",
            "required": ["jsonrpc", "id"],
            "properties": {
                "jsonrpc": { "const": "2.0" },
                "id": {
                    "type": ["string", "number", "null"],
                    "description": "The request's own, or null when it could not be read.",
                },
                "result": { "type": "object" },
                "error": {
                    "type": "object",
                    "required": ["code", "message"],
                    "properties": {
                        "code": { "type": "integer" },
                        "message": { "type": "string" },
                        "data": {},
                    },
                },
            },
        },
    })
}

/// The operation of the route `entry`; `actions` are what a route that
/// takes an action's ID names.
fn route_operation(entry: &Entry, actions: &[&dyn Registered]) -> Value {
    let post = entry.verb == Verb::Post;
    let mut operation = json!({
        "operationId": format!("{:?}", entry.route),
        "summary": summary(entry.route),
        "tags": [tag(entry.access)],
        "security": security(entry.access, post),
        "responses": responses(success_of(entry.route), &route_kinds(entry), &[], &[]),
    });
    let parameters: Vec<Value> =
        parameters_of(entry.path).map(|name| id_parameter(name, entry.path)).collect();
    if !parameters.is_empty() {
        operation["parameters"] = parameters.into();
    }
    let query: &[Field] = match entry.route {
        Route::Follow => &logs::Follow::FIELDS,
        Route::ContainersFollow => &containers::Follow::FIELDS,
        _ => &[],
    };
    if !query.is_empty() {
        let query: Vec<Value> = query.iter().map(|field| parameter(field, None, "query")).collect();
        operation["parameters"] = query.into();
    }
    if matches!(entry.route, Route::Show | Route::Check) {
        operation["requestBody"] = action_and_arguments(actions);
    }
    if matches!(entry.route, Route::Once | Route::OnceHead) {
        plain_too(&mut operation["responses"]);
    }
    if entry.route == Route::Mcp {
        operation["requestBody"] = mcp_message();
        mcp_too(&mut operation["responses"]);
    }
    if entry.route == Route::ClientApprove {
        // The change runs as its own route would run it, and answers so.
        let (own, refused) = asked_errors(actions);
        let mut responses = responses(success_of(entry.route), &route_kinds(entry), &own, &refused);
        let started = json!({ "$ref": "#/components/schemas/Started" });
        responses["202"] =
            json_response("The change is long: the task that runs it has begun.", Some(started));
        operation["responses"] = responses;
    }
    operation
}

/// What approving an MCP client's request can answer besides the
/// console's own errors: the IDs that the commands of the changes a
/// client may ask for give, and the refusals of another area, as
/// [`refusals`] gives them for one action.
pub fn asked_errors(
    actions: &[&dyn Registered],
) -> (Vec<&'static str>, Vec<(&'static str, &'static str)>) {
    let asked = || actions.iter().filter(|action| offer(**action) == Ok(Offer::Ask));
    let mut own: Vec<&str> = asked().flat_map(|action| action.errors().iter().copied()).collect();
    own.sort_unstable();
    own.dedup();
    let mut refused: Vec<_> = asked().flat_map(|action| refusals(*action)).collect();
    refused.sort_unstable();
    refused.dedup();
    (own, refused)
}

/// The body `/mcp` takes: one JSON-RPC message, or a batch of them from a
/// client of the two oldest revisions.
fn mcp_message() -> Value {
    let message = json!({
        "type": "object",
        "required": ["jsonrpc", "method"],
        "properties": {
            "jsonrpc": { "const": "2.0" },
            "id": { "type": ["string", "number"] },
            "method": { "type": "string" },
            "params": { "type": "object" },
        },
    });
    let schema =
        json!({ "anyOf": [message, { "type": "array", "items": message, "minItems": 1 }] });
    json!({ "required": true, "content": { "application/json": { "schema": schema } } })
}

/// Adds what the protocol answers to the responses of `/mcp`, whose
/// refusals before a message is read are the console's as everywhere:
/// 202 with no body for a notification, 404 for a method there is none
/// of, and a 400 that is the protocol's own error.
fn mcp_too(responses: &mut Value) {
    let answer = json!({ "$ref": "#/components/schemas/McpAnswer" });
    responses["202"] = json!({
        "description": "A notification was taken. The answer has no body.",
    });
    responses["404"] = json_response(
        "The protocol's error -32601: the revision of 2026-07-28 has no such method.",
        Some(answer.clone()),
    );
    let refused = &mut responses["400"];
    let console = refused["content"]["application/json"]["schema"].take();
    refused["content"]["application/json"]["schema"] = json!({ "anyOf": [console, answer] });
    let said = format!(
        "{}. Or the protocol's error: a message that is not JSON-RPC, or whose revision, \
         envelope or headers are not right.",
        refused["description"].as_str().unwrap_or_default(),
    );
    refused["description"] = said.into();
}

/// The body of a route that takes an action and the arguments its own route
/// would take, `{action, args}`: any of `actions`, and an object the action
/// itself checks.
fn action_and_arguments(actions: &[&dyn Registered]) -> Value {
    let ids: Vec<&str> = actions.iter().map(|action| action.id()).collect();
    let mut media = json!({
        "schema": {
            "type": "object",
            "required": ["action"],
            "additionalProperties": false,
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ids,
                    "description": "The action's ID, as GET /api/1/actions lists them.",
                },
                "args": {
                    "type": "object",
                    "description": "The arguments of the action's own route, those of its \
                        address and those of its body, in one object.",
                },
            },
        },
    });
    if let Some(action) = actions.first() {
        let (good, _, _) = action.example_values();
        media["example"] = json!({ "action": action.id(), "args": good.first() });
    }
    json!({ "required": true, "content": { "application/json": media } })
}

/// The operation of `action`: its arguments in the address are its
/// parameters, and the others its body, or for a read the parameters of
/// its query.
fn action_operation(action: &dyn Registered) -> Value {
    let (good, _, _) = action.example_values();
    let example = good.first().and_then(Value::as_object);
    let in_address: Vec<&str> = parameters_of(action.path()).collect();
    let (address, body): (Vec<Field>, Vec<Field>) =
        action.fields().iter().copied().partition(|field| in_address.contains(&field.name));
    let mut operation = json!({
        "operationId": action.id(),
        "summary": action.title(),
        "description": describe(action),
        "tags": [tag(Access::Api)],
        "security": security(Access::Api, action.posts()),
        "responses": responses(
            action_success(action),
            &action_kinds(action),
            action.errors(),
            &refusals(action),
        ),
    });
    let given = |field: &Field| example.and_then(|given| given.get(field.name));
    let mut parameters: Vec<Value> =
        address.iter().map(|field| parameter(field, given(field), "path")).collect();
    if !action.posts() {
        parameters.extend(body.iter().map(|field| parameter(field, given(field), "query")));
    }
    if !parameters.is_empty() {
        operation["parameters"] = parameters.into();
    }
    if action.posts() {
        operation["requestBody"] = request_body(&body, example, &in_address);
    }
    operation
}

/// What an action does and who may ask for it, in words.
fn describe(action: &dyn Registered) -> String {
    let elevated = action.runs() == Runs::AsAdministrator;
    // A token reads as an administrator with its area's full scope alone
    // (`actions::authorize`).
    let needed = Needed { area: action.area(), changes: action.changes() || elevated };
    let does = if action.changes() { "Changes something" } else { "Reads" };
    let who = if elevated {
        "as an administrator: for an unlocked session of an administrator, or a token of one"
    } else {
        "as the person who asks"
    };
    format!("{does}, {who}. A token needs the scope {needed}.")
}

/// The parameter that `field` describes, `place` being `path` for a part
/// of an action's address, which is always there, and `query` for one of a
/// read's query, which is there when the field is required.
fn parameter(field: &Field, example: Option<&Value>, place: &str) -> Value {
    let mut schema = actions::schema(std::slice::from_ref(field))["properties"][field.name].clone();
    if let Value::Object(keywords) = &mut schema {
        keywords.remove("description");
    }
    let mut parameter = json!({
        "name": field.name,
        "in": place,
        "required": place == "path" || field.required,
        "description": field.about,
        "schema": schema,
    });
    if let Some(example) = example {
        parameter["example"] = example.clone();
    }
    parameter
}

/// The parameter `name` of a route's address, the number the console gave
/// a change, a task, a terminal, a pane or an AI client's request, or the
/// name of a trial, of an account, or of one of its sessions.
fn id_parameter(name: &str, path: &str) -> Value {
    if name == "trial" {
        let pattern = format!("^[A-Za-z0-9][A-Za-z0-9._-]{{0,{}}}$", trial::ID_MAX - 1);
        return json!({
            "name": name,
            "in": "path",
            "required": true,
            "description": "The trial's name, as Spark gives it: network, firewall, or service.NAME.",
            "schema": { "type": "string", "pattern": pattern },
        });
    }
    if name == "name" {
        return json!({
            "name": name,
            "in": "path",
            "required": true,
            "description": "The account's name, as GET /api/1/accounts lists it.",
            "schema": { "type": "string", "pattern": "^[a-z_][a-z0-9_.-]*$" },
        });
    }
    if name == "id" && path.contains("/sessions/") {
        return json!({
            "name": name,
            "in": "path",
            "required": true,
            "description": "The session's name, as the sessions of the account list it.",
            "schema": { "type": "string", "pattern": "^[0-9a-f]{16}$" },
        });
    }
    let what = if name == "pane" {
        "pane"
    } else if path.contains("/terminals/") {
        "terminal"
    } else if path.contains("/tasks/") {
        "task"
    } else if path.contains("/requests/") {
        "request"
    } else {
        "change"
    };
    json!({
        "name": name,
        "in": "path",
        "required": true,
        "description": format!("The {what}'s number, as the console gave it."),
        "schema": { "type": "integer", "minimum": 1 },
    })
}

/// The body of an action: the arguments `fields` its address does not
/// hold, and the example's, without those `in_address`.
fn request_body(
    fields: &[Field],
    example: Option<&Map<String, Value>>,
    in_address: &[&str],
) -> Value {
    let schema = actions::schema(fields);
    let mut media = json!({ "schema": schema });
    if let Some(example) = example {
        let mut rest = example.clone();
        for name in in_address {
            rest.remove(*name);
        }
        media["example"] = rest.into();
    }
    json!({
        "required": fields.iter().any(|field| field.required),
        "content": { "application/json": media },
    })
}

/// The tag of the operations of `access`.
fn tag(access: Access) -> &'static str {
    match access {
        Access::Anyone => "open",
        Access::SignIn => "sign-in",
        Access::Limited | Access::Full => "session",
        Access::Api => "api",
        Access::Client => "mcp",
    }
}

/// What an operation of `access` needs to be asked with, for a request
/// that changes something when `post`.
fn security(access: Access, post: bool) -> Value {
    let session =
        if post { json!({ "session": [], "csrf": [] }) } else { json!({ "session": [] }) };
    match access {
        Access::Anyone | Access::SignIn => json!([]),
        Access::Limited | Access::Full => json!([session]),
        Access::Api => json!([{ "token": [] }, session]),
        Access::Client => json!([{ "client": [] }]),
    }
}

/// The errors a request meets whatever its route, for a request of `access`
/// that changes something when `post`: [`routes`](super::routes)'s checks
/// before the handler.
fn access_kinds(access: Access, post: bool) -> Vec<Kind> {
    let mut kinds = vec![Kind::BadRequest, Kind::WrongHost];
    if post {
        kinds.extend([Kind::TooBig, Kind::NotJson]);
    }
    if access != Access::Client {
        // An MCP client's token is for `/mcp` alone.
        kinds.push(Kind::ClientMayNot);
    }
    let session = [Kind::SessionEnded, Kind::OutOfScope];
    match access {
        // A token is for the actions alone, on the routes that are not
        // theirs it is refused before authd is asked.
        Access::Anyone => kinds.push(Kind::OutOfScope),
        Access::SignIn => kinds.extend([Kind::OutOfScope, Kind::ForeignRequest, Kind::Wait]),
        Access::Limited => kinds.extend(session),
        Access::Full => kinds.extend(session.into_iter().chain([Kind::SecondStepOnly])),
        Access::Api => kinds.extend([
            Kind::TokenRefused,
            Kind::Wait,
            Kind::AuthdSilent,
            Kind::SessionEnded,
            Kind::SecondStepOnly,
        ]),
        // No token, one that is not a client's or one authd does not
        // take; too many wrong ones from an address.
        Access::Client => kinds.extend([Kind::ClientRefused, Kind::Wait, Kind::AuthdSilent]),
    }
    if post && access != Access::Anyone && access != Access::SignIn {
        kinds.push(Kind::ForeignRequest);
    }
    kinds
}

/// What authd's or a worker's answer can make of a request for the
/// sign-in, the session or the account.
const PERSON: &[Kind] = &[
    Kind::WrongPassword,
    Kind::WrongCode,
    Kind::PasskeyRefused,
    Kind::NotAllowed,
    Kind::Locked,
    Kind::SessionEnded,
    Kind::Refused,
    Kind::NotAdmin,
    Kind::BadValue,
    Kind::Busy,
    Kind::AuthdSilent,
    Kind::WorkerSilent,
    Kind::Internal,
];

/// What the journal and the tasks can answer with, which a put back adds
/// its command's to.
const JOURNAL: &[Kind] = &[
    Kind::NoStore,
    Kind::NotKept,
    Kind::Cannot,
    Kind::Locked,
    Kind::NotAdmin,
    Kind::OutOfScope,
    Kind::BadValue,
    Kind::CommandFailed,
    Kind::AuthdSilent,
    Kind::Internal,
];

/// What the Terminal's routes can answer with: the account may not have a
/// terminal or a root one, holds as many as it may, names one it has not,
/// or authd did not start the shell.
const TERMINAL: &[Kind] = &[
    Kind::BadValue,
    Kind::BadRequest,
    Kind::TerminalClosed,
    Kind::TooManyTerminals,
    Kind::NoTerminal,
    Kind::NotAdmin,
    Kind::Locked,
    Kind::AuthdSilent,
    Kind::Internal,
];

/// What a follow of the log can answer with (ADR 0518): a filter that
/// does not read, the whole log for a session that may not read it, too
/// many follows, and authd's silence.
const FOLLOW: &[Kind] = &[
    Kind::BadRequest,
    Kind::BadValue,
    Kind::NotAdmin,
    Kind::Locked,
    Kind::TooManyFollows,
    Kind::AuthdSilent,
    Kind::Internal,
];

/// What an account's console sessions can answer with besides (ADR 0562):
/// another account's, asked by one who is not an administrator or whose
/// session is locked.
const SIGNED_IN: &[Kind] = &[Kind::BadRequest, Kind::NotAdmin, Kind::Locked, Kind::Internal];

/// What an account's picture can answer with besides: another account's,
/// asked by one who is not an administrator, and an account with none.
const PICTURE: &[Kind] = &[Kind::BadRequest, Kind::NotAdmin, Kind::NoRoute, Kind::Internal];

/// What setting or removing an account's picture can answer with besides:
/// another account's, asked by one who is not an administrator, a locked
/// session, a picture that is none or too large, and the command's refusal.
const PICTURE_SET: &[Kind] = &[
    Kind::BadRequest,
    Kind::BadValue,
    Kind::NotAdmin,
    Kind::Locked,
    Kind::CommandFailed,
    Kind::Internal,
];

/// What ending one of them can answer with besides: the session in use,
/// which Sign out ends, and one that has ended already.
const SIGNED_IN_END: &[Kind] = &[
    Kind::BadRequest,
    Kind::NotAdmin,
    Kind::Locked,
    Kind::NotSelf,
    Kind::SessionGone,
    Kind::Internal,
];

/// What asking for a one-time link can answer with besides: a draft or a
/// hash that is not one, reportd's refusal (RPT-101 and RPT-102 as the
/// command's own), and too many links.
const PHONE: &[Kind] = &[
    Kind::BadRequest,
    Kind::BadValue,
    Kind::CommandFailed,
    Kind::WorkerSilent,
    Kind::NoProgram,
    Kind::Wait,
    Kind::Internal,
];

/// What allowing an app a permission can answer with besides (ADR 1430):
/// the machine's access, asked by one who is not an administrator, bundled's
/// refusal, as the command's own, and too many at once.
const PERMISSION: &[Kind] = &[
    Kind::BadRequest,
    Kind::WrongPassword,
    Kind::WrongCode,
    Kind::PasskeyRefused,
    Kind::NotAllowed,
    Kind::NotAdmin,
    Kind::Refused,
    Kind::CommandFailed,
    Kind::Wait,
    Kind::AuthdSilent,
    Kind::Internal,
];

/// What the routes of the page for AI clients can answer with besides
/// (ADR 0690): they are an administrator's.
const CLIENTS: &[Kind] = &[Kind::NotAdmin, Kind::Internal];

/// What answering a request of an AI client's can: it is an
/// administrator's, there is no such request that waits, or its client is
/// no more.
const CLIENT_ANSWER: &[Kind] =
    &[Kind::NotAdmin, Kind::NoRequest, Kind::AuthdSilent, Kind::Internal];

/// What approving one can answer with besides: the session is locked, and
/// what the change itself is refused or fails with, as its own route
/// answers it.
const CLIENT_APPROVE: &[Kind] = &[
    Kind::NotAdmin,
    Kind::Locked,
    Kind::NoRequest,
    Kind::AuthdSilent,
    Kind::Internal,
    Kind::BadValue,
    Kind::Refused,
    Kind::NotSelf,
    Kind::CutsOff,
    Kind::NotNamed,
    Kind::TrialRuns,
    Kind::CommandFailed,
    Kind::WorkerSilent,
    Kind::NoProgram,
    Kind::Busy,
    Kind::NoStore,
    Kind::Wait,
];

/// What the Terminal's socket can answer with besides: the opening request
/// did not come from the console's page with the session's token.
const SOCKET: &[Kind] = &[
    Kind::BadValue,
    Kind::BadRequest,
    Kind::ForeignRequest,
    Kind::TerminalClosed,
    Kind::TooManyTerminals,
    Kind::Internal,
];

/// The errors the handler of `route` can give besides those of its access.
fn own_kinds(route: Route) -> &'static [Kind] {
    match route {
        Route::File | Route::Health | Route::Fingerprint | Route::OpenApi | Route::Actions => &[],
        // What a message is answered is the protocol's, not an error of
        // the console's.
        Route::Mcp => &[],
        Route::ClientAreas | Route::ClientRequests | Route::ClientHistory => CLIENTS,
        Route::ClientRefuse => CLIENT_ANSWER,
        Route::ClientApprove => CLIENT_APPROVE,
        // A probe that does not answer makes check mode say it cannot
        // tell, not an error.
        Route::Show | Route::Check => &[Kind::BadValue, Kind::OutOfScope],
        Route::Follow | Route::ContainersFollow => FOLLOW,
        // A trial's ID that is none, and a connection opened before the
        // change or a trial that has ended (ADR 0518).
        Route::Fresh => &[Kind::BadRequest, Kind::OldConnection, Kind::NoTrial, Kind::Internal],
        Route::Terminals
        | Route::TerminalAdd
        | Route::TerminalPanes
        | Route::TerminalLayout
        | Route::TerminalRename
        | Route::TerminalEnd
        | Route::PaneEnd => TERMINAL,
        Route::TerminalSocket => SOCKET,
        Route::SignedIn => SIGNED_IN,
        Route::SignedInEnd => SIGNED_IN_END,
        Route::Picture => PICTURE,
        Route::PictureSet | Route::PictureRemove => PICTURE_SET,
        Route::Phone => PHONE,
        Route::PermissionQuestion | Route::PermissionAnswer | Route::PermissionPasskeyOptions => {
            PERMISSION
        }
        // A link used, or none, in plain words for a phone; too many tries
        // from its address.
        Route::Once | Route::OnceHead => &[Kind::OnceGone, Kind::NoRoute, Kind::Wait],
        Route::Changes
        | Route::Change
        | Route::Keep
        | Route::PutBack
        | Route::Tasks
        | Route::Task
        | Route::StopTask => JOURNAL,
        Route::SignIn
        | Route::SignInCode
        | Route::SignInNewPassword
        | Route::SignInPasskeyOptions
        | Route::SignInPasskey
        | Route::Session
        | Route::SignOut
        | Route::Unlock
        | Route::UnlockPasskeyOptions
        | Route::UnlockExtend
        | Route::Lock
        | Route::Events
        | Route::Steps
        | Route::AppBegin
        | Route::AppConfirm
        | Route::AppRemove
        | Route::PasskeyBegin
        | Route::PasskeyAdd
        | Route::PasskeyRemove
        | Route::PasskeyRename
        | Route::Codes
        | Route::TrustedForget
        | Route::TokenAdd
        | Route::TokenRemove
        | Route::Clients
        | Route::ClientAdd
        | Route::ClientRemove
        | Route::Preferences
        | Route::PreferencesChange => PERSON,
        #[cfg(feature = "lab")]
        Route::TestElevate => PERSON,
    }
}

/// The errors the route `entry` can answer with.
fn route_kinds(entry: &Entry) -> Vec<Kind> {
    let mut kinds = access_kinds(entry.access, entry.verb == Verb::Post);
    kinds.extend_from_slice(own_kinds(entry.route));
    if parameters_of(entry.path).next().is_some() {
        // An address part that is not one: a bad escape, or a `/`.
        kinds.push(Kind::NoRoute);
    }
    kinds
}

/// The errors the route of `action` can answer with.
fn action_kinds(action: &dyn Registered) -> Vec<Kind> {
    let mut kinds = access_kinds(Access::Api, action.posts());
    kinds.extend([
        Kind::BadValue,
        Kind::OutOfScope,
        Kind::CommandFailed,
        Kind::WorkerSilent,
        Kind::Busy,
        Kind::Internal,
        // The console has the action, and this machine not its program.
        Kind::NoProgram,
    ]);
    if parameters_of(action.path()).next().is_some() {
        kinds.push(Kind::NoRoute);
    }
    let elevated = action.runs() == Runs::AsAdministrator;
    if action.changes() || elevated {
        kinds.extend([Kind::Locked, Kind::NotAdmin, Kind::Refused]);
    }
    if elevated {
        // A read as an administrator is refused to another site's page,
        // as a change is.
        kinds.push(Kind::ForeignRequest);
    }
    if action.changes() {
        if action.not_self().is_some() {
            kinds.push(Kind::NotSelf);
        }
        match action.cuts_off_on() {
            Some(Through::Card(_)) => kinds.push(Kind::CutsOff),
            Some(Through::Name) => kinds.push(Kind::NotNamed),
            None => {}
        }
        if action.restarts().is_some() {
            kinds.push(Kind::TrialRuns);
        }
    }
    if action.long() {
        kinds.push(Kind::NoStore);
    }
    kinds
}

/// The refusals of `action` that admind gives with an ID of another area,
/// as ADM-128 is answered, with their titles: UPD-106 for a change that
/// restarts the machine.
pub fn refusals(action: &dyn Registered) -> Vec<(&'static str, &'static str)> {
    action.restarts().map(|_| actions::OTHER_RESTART).into_iter().collect()
}

/// The responses of an operation: its success, one for each status that
/// `kinds` give, listing the error IDs that come with it, and 431, which
/// any request may meet before a route is found. `own` are the IDs the
/// action's command can give instead of ADM-123, and `refused` those
/// admind refuses it with as it does with ADM-128 ([`refusals`]).
fn responses(
    success: (&str, Value),
    kinds: &[Kind],
    own: &[&str],
    refused: &[(&'static str, &'static str)],
) -> Value {
    let mut all = Map::new();
    all.insert(success.0.into(), success.1);
    all.insert("431".into(), head_too_large());
    let mut by_status: BTreeMap<u16, BTreeMap<&str, &str>> = BTreeMap::new();
    for kind in kinds {
        by_status.entry(kind.status()).or_default().insert(kind.id(), kind.title());
    }
    if let Some(ids) = by_status.get_mut(&Kind::CommandFailed.status()) {
        for id in own {
            ids.insert(id, "The command gave this ID");
        }
    }
    for (id, title) in refused {
        by_status.entry(Kind::Cannot.status()).or_default().insert(id, title);
    }
    for (status, ids) in &by_status {
        all.insert(status.to_string(), error_response(*status, ids));
    }
    Value::Object(all)
}

/// The answer to a request whose head is over admind's limits: the HTTP
/// server gives it before admind reads the request, so it has no body and
/// no error ID.
fn head_too_large() -> Value {
    json!({
        "description": format!(
            "The request's line and headers come to more than {} KiB, or it has more than {} \
             headers. The answer has no body.",
            HEAD_MAX >> 10,
            HEADERS_MAX,
        ),
    })
}

/// The response for `status`, which comes with one of the errors `ids`
/// (each with its title).
fn error_response(status: u16, ids: &BTreeMap<&str, &str>) -> Value {
    let words: Vec<String> = ids.iter().map(|(id, title)| format!("{id}: {title}")).collect();
    let mut response = json!({
        "description": words.join(". "),
        "content": {
            "application/json": {
                "schema": { "allOf": [
                    { "$ref": "#/components/schemas/Error" },
                    { "properties": { "error": { "properties": {
                        "id": { "enum": ids.keys().collect::<Vec<_>>() },
                    } } } },
                ] },
            },
        },
    });
    if status == Kind::Wait.status() {
        response["headers"] = json!({
            "Retry-After": {
                "description": "Seconds after which to try again.",
                "schema": { "type": "integer", "minimum": 0 },
            },
        });
    }
    response
}

/// Adds plain words to the refusals of a one-time link: it is a phone's,
/// so a link used or not kept and too many tries from an address are
/// answered in plain words that name their ID. What is refused before
/// the route, as a wrong host or a bad escape, is JSON, as everywhere.
fn plain_too(responses: &mut Value) {
    for status in [Kind::OnceGone, Kind::NoRoute, Kind::Wait].map(Kind::status) {
        if let Some(content) = responses
            .get_mut(status.to_string())
            .and_then(|response| response.get_mut("content"))
            .and_then(Value::as_object_mut)
        {
            content.insert("text/plain".into(), json!({ "schema": { "type": "string" } }));
        }
    }
}

/// A response whose body is JSON, with `schema` when the shape is known.
fn json_response(description: &str, schema: Option<Value>) -> Value {
    let mut media = Map::new();
    if let Some(schema) = schema {
        media.insert("schema".into(), schema);
    }
    json!({ "description": description, "content": { "application/json": media } })
}

/// The status and response of a request of `action` that works.
fn action_success(action: &dyn Registered) -> (&'static str, Value) {
    if !action.changes() {
        return ("200", json_response("What the command printed, which is JSON.", None));
    }
    if action.long() {
        let schema = json!({ "$ref": "#/components/schemas/Started" });
        return ("202", json_response("The task that runs the command has begun.", Some(schema)));
    }
    let schema = json!({ "$ref": "#/components/schemas/Done" });
    ("200", json_response("The command ended well.", Some(schema)))
}

/// The status and response of a request of `route` that works.
fn success_of(route: Route) -> (&'static str, Value) {
    let ok = |description, schema| ("200", json_response(description, schema));
    match route {
        Route::Health => ok(
            "The console answers.",
            Some(json!({
                "type": "object",
                "required": ["ok"],
                "properties": { "ok": { "const": true } },
            })),
        ),
        Route::Fingerprint => ok(
            "The machine's name and its certificate's SHA-256 fingerprint.",
            Some(json!({
                "type": "object",
                "required": ["host", "fingerprint"],
                "properties": { "host": { "type": "string" }, "fingerprint": { "type": "string" } },
            })),
        ),
        Route::OpenApi => ok(
            "This document.",
            Some(json!({ "type": "object", "required": ["openapi", "info", "paths"] })),
        ),
        Route::Actions => ok(
            "The actions, each with its route and the schema of its arguments.",
            Some(json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "title", "area", "changes", "method", "path", "input"],
                    "properties": {
                        "id": { "type": "string" },
                        "title": { "type": "string" },
                        "area": { "type": "string" },
                        "changes": { "type": "boolean" },
                        "method": { "enum": ["GET", "POST"] },
                        "path": { "type": "string" },
                        "input": { "type": "object" },
                    },
                },
            })),
        ),
        Route::Show => ok(
            "What the action with these arguments runs, in the forms a person copies.",
            Some(json!({
                "type": "object",
                "required": ["command", "api", "ansible", "files"],
                "properties": {
                    "command": { "type": "string" },
                    "api": { "type": "string" },
                    "ansible": { "type": "string" },
                    "files": { "type": "array", "items": { "type": "string" } },
                },
            })),
        ),
        Route::Check => ok(
            "Whether the change would change anything, and what its probe reads now.",
            Some(json!({
                "type": "object",
                "required": ["changed", "now"],
                "properties": {
                    "changed": {
                        "type": ["boolean", "null"],
                        "description": "true when a part the change compares would move, \
                            false when every part is already as it leaves it, null when the \
                            console cannot tell.",
                    },
                    "now": {
                        "type": ["string", "null"],
                        "description": "The part of the probe's output the change compares.",
                    },
                },
            })),
        ),
        Route::TerminalSocket => (
            "101",
            json!({
                "description": "The connection is handed to the Terminal's WebSocket, with the \
                    protocol dukovo-terminal-1. The opening request names the session's csrf \
                    token among its protocols, as csrf.TOKEN.",
            }),
        ),
        Route::Events => (
            "200",
            json!({
                "description": "A stream of server-sent events, which goes on until the tab \
                    closes or the session ends.",
                "content": { "text/event-stream": {} },
            }),
        ),
        Route::Follow => (
            "200",
            json!({
                "description": "A stream of server-sent events, a record of the log each, which \
                    goes on until the tab closes, the session ends or, for the whole log, locks.",
                "content": { "text/event-stream": {} },
            }),
        ),
        Route::ContainersFollow => (
            "200",
            json!({
                "description": "A stream of server-sent events: what the containers use every 5 \
                    seconds, and each line of the log of the one that is named. It goes on until \
                    the tab closes, the container ends, the session ends or, for the machine's, \
                    locks.",
                "content": { "text/event-stream": {} },
            }),
        ),
        Route::Fresh => ok(
            "The request came by a connection opened after the change took effect.",
            Some(json!({
                "type": "object",
                "required": ["fresh", "from", "via"],
                "properties": {
                    "fresh": { "const": true },
                    "from": {
                        "type": "string",
                        "description": "The address the request came from.",
                    },
                    "via": {
                        "type": ["object", "null"],
                        "description": "The address and port of this machine it came to, and \
                            the network card that holds the address.",
                    },
                },
            })),
        ),
        Route::Phone => ok(
            "The one-time link to the draft's text, for a phone.",
            Some(json!({
                "type": "object",
                "required": ["url", "expires_ms", "fingerprint_sha256"],
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "https://ADDRESS:PORT/once/TOKEN/report.txt, by an address \
                            of this machine a phone on its network reaches.",
                    },
                    "expires_ms": {
                        "type": "integer",
                        "description": "When the link ends, in milliseconds since 1970.",
                    },
                    "fingerprint_sha256": {
                        "type": "string",
                        "description": "The fingerprint of the certificate the console serves, \
                            which the phone's warning shows.",
                    },
                },
            })),
        ),
        Route::Picture => (
            "200",
            json!({
                "description": "The account's picture, as authd keeps it.",
                "content": { "image/png": {}, "image/jpeg": {} },
            }),
        ),
        Route::Once | Route::OnceHead => (
            "200",
            json!({
                "description": "The report's text, once, as a file to keep. A link used is \
                    410 and one not kept 404, each with plain words that name ADM-140.",
                "content": { "text/plain": {} },
            }),
        ),
        Route::ClientApprove => {
            ok("The change ended well.", Some(json!({ "$ref": "#/components/schemas/Done" })))
        }
        Route::Mcp => ok(
            "The answer to the message, or the answers to a batch's. An error of the \
             protocol's that a client of an older revision sent for is answered here too. A \
             tool's failure is a result as well, with isError true and the console's error as \
             structuredContent.error: ADM-146, for a client with too many requests that wait, \
             is told only there.",
            Some(json!({ "anyOf": [
                { "$ref": "#/components/schemas/McpAnswer" },
                { "type": "array", "items": { "$ref": "#/components/schemas/McpAnswer" } },
            ] })),
        ),
        _ => ok("What the route answers, as JSON.", None),
    }
}

/// What `route` is, in a line.
fn summary(route: Route) -> &'static str {
    match route {
        // The table does not hold the files, so no operation has this.
        Route::File => "A file of the console's page.",
        Route::Health => "Says that the console answers.",
        Route::Fingerprint => {
            "The machine's name and the fingerprint of the certificate the console serves."
        }
        Route::OpenApi => "This description of the API.",
        Route::SignIn => "Signs in with a name and a password: the session, or the second step.",
        Route::SignInCode => {
            "Gives an app's code or a recovery code, the second step of a sign-in."
        }
        Route::SignInNewPassword => {
            "Gives the new password an account is to choose, after the second step of a sign-in."
        }
        Route::SignInPasskeyOptions => {
            "Asks what a passkey is to answer, for a second step or a sign-in alone."
        }
        Route::SignInPasskey => "Gives a passkey's answer, a second step or the whole sign-in.",
        Route::Session => "Says who is signed in and what the page needs to go on.",
        Route::SignedIn => "Lists an account's console sessions and terminals.",
        Route::SignedInEnd => "Ends another console session of an account, as a sign-out does.",
        Route::Picture => "Gives an account's picture, a PNG or JPEG file.",
        Route::PictureSet => "Sets an account's picture from a PNG or JPEG file in base64.",
        Route::PictureRemove => "Takes an account's picture away.",
        Route::SignOut => "Ends the session.",
        Route::Unlock => "Unlocks the session with a password, a code or a passkey.",
        Route::UnlockPasskeyOptions => "Asks what a passkey is to answer, to unlock.",
        Route::UnlockExtend => "Keeps an unlocked session unlocked a while longer.",
        Route::Lock => "Locks the session again.",
        Route::PermissionQuestion => {
            "Gives what to ask a person before an app may have a permission."
        }
        Route::PermissionAnswer => {
            "Allows an app a permission, with a proof that the person is there."
        }
        Route::PermissionPasskeyOptions => {
            "Asks what a passkey is to answer, to allow an app a permission."
        }
        Route::Events => "Opens a tab's stream of events.",
        Route::Steps => "Lists the second steps the account has.",
        Route::AppBegin => "Makes a new secret for an authenticator app.",
        Route::AppConfirm => "Turns the app on with the first code of its new secret.",
        Route::AppRemove => "Removes the authenticator app.",
        Route::PasskeyBegin => "Asks what a passkey is to be made with.",
        Route::PasskeyAdd => "Adds the passkey the browser made.",
        Route::PasskeyRemove => "Removes a passkey.",
        Route::PasskeyRename => "Renames a passkey.",
        Route::Codes => "Makes new recovery codes, which replace the old.",
        Route::TrustedForget => "Forgets every browser the person trusted.",
        Route::TokenAdd => "Makes an API token, which is shown this once.",
        Route::TokenRemove => "Removes an API token.",
        Route::Clients => "Lists the person's own AI clients, with none of their secrets.",
        Route::ClientAdd => {
            "Lets an AI client in: the token of one that connects over HTTPS is shown this once."
        }
        Route::ClientRemove => "Removes one of the person's AI clients.",
        Route::ClientAreas => "Lists the areas an AI client can be given, and what each offers.",
        Route::ClientRequests => "Lists the changes AI clients asked for that wait for a yes.",
        Route::ClientApprove => {
            "Approves an AI client's request: its change runs as the administrator who approves."
        }
        Route::ClientRefuse => "Refuses an AI client's request: nothing runs.",
        Route::ClientHistory => "Lists what the AI clients did, the newest first.",
        Route::Preferences => "Says how the console looks to the person.",
        Route::PreferencesChange => "Changes the person's preferences, and answers them all.",
        Route::Actions => "Lists the actions the API offers.",
        Route::Show => "Shows what an action would run, and runs nothing.",
        Route::Check => "Says whether a change would change anything, and changes nothing.",
        Route::Terminals => "Lists the account's terminals.",
        Route::TerminalAdd => "Opens a new terminal, with its one pane.",
        Route::TerminalPanes => "Adds a pane to a terminal.",
        Route::TerminalLayout => "Lays a terminal's panes out.",
        Route::TerminalRename => "Renames a terminal.",
        Route::TerminalEnd => "Ends a terminal and its panes.",
        Route::PaneEnd => "Ends one pane of a terminal.",
        Route::TerminalSocket => "Opens the WebSocket that shows the account's terminals.",
        Route::Changes => "Lists what changed on the machine, newest first.",
        Route::Change => "One change, with a diff of each file it changed.",
        Route::Keep => "Marks a change made by hand as seen.",
        Route::PutBack => "Puts a change back.",
        Route::Tasks => "Lists the tasks that run or ran.",
        Route::Task => "One task, with its log.",
        Route::StopTask => "Asks a task to stop.",
        Route::Follow => "Follows the log as it is written, filtered, as the person may read it.",
        Route::ContainersFollow => {
            "Follows what containers use, and the log of one of them, as they are written."
        }
        Route::Fresh => {
            "Says whether the browser reaches the console by a connection opened after a tried \
             change took effect."
        }
        Route::Phone => "Makes a one-time link to a draft's text, for a phone to download.",
        Route::Once | Route::OnceHead => "Gives a report's text once, with no session.",
        Route::Mcp => "The MCP server: takes a JSON-RPC message from an AI client and answers it.",
        #[cfg(feature = "lab")]
        Route::TestElevate => "Runs a command as an administrator in an unlocked session.",
    }
}

#[cfg(test)]
mod tests;
