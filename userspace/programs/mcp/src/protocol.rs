// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The revisions of MCP a server speaks (ADR 0692): what a method means
//! in each, what an HTTPS request's headers must say, and how each
//! answer is written.
//!
//! There are two eras. Revision 2026-07-28 has no handshake: every
//! request says its revision and its client's capabilities in
//! `params._meta`, a client first asks `server/discover`, and every
//! result says its `resultType`. The four revisions before it begin
//! with `initialize`, which settles the revision once.
//!
//! Nothing here keeps a session. A request of an older revision is
//! answered whether `initialize` came first or not; what that handshake
//! settles, a [`Connection`](crate::connection::Connection) keeps.
//!
//! [`request`] says what to answer or what the server is to do,
//! [`notification`] and [`batch`] say whether those are in order, and
//! [`shape`] writes what the server made for the request's era, so the
//! server never asks which revision it serves. A method is there only
//! when the server's [`Capabilities`](crate::server::Capabilities) say
//! so.

use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::{Map, Value, json};

use crate::cache::hint;
use crate::content::Block;
use crate::elicit::InputRequired;
use crate::page::page;
use crate::prompt::{self, Completion, PromptMessage};
use crate::resource::{Contents, Resource, ResourceTemplate};
use crate::rpc::{Error, Message, Refused, shown};
use crate::server::Server;
use crate::skills;
use crate::subscribe::{self, Filter};
use crate::tasks::{self, Served, Task, TaskRequest};
use crate::tool::{Tool, ToolResult};

/// The revision without a handshake.
pub const STATELESS: &str = "2026-07-28";
/// The revisions that begin with `initialize`, the newest first.
pub const HANDSHAKE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Every revision spoken, the newest first.
pub const SUPPORTED: [&str; 5] =
    [STATELESS, HANDSHAKE[0], HANDSHAKE[1], HANDSHAKE[2], HANDSHAKE[3]];
/// The first revision that has no batches.
pub(crate) const NO_BATCHES_FROM: &str = "2025-06-18";
/// The first revision in which a block of content may be a link to a
/// resource.
const LINKS_FROM: &str = "2025-06-18";
/// The revision of an HTTPS request that names none: the last one
/// before the header that names it.
const UNNAMED: &str = "2025-03-26";

/// The key of `params._meta` under which a request says its revision.
pub(crate) const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
/// The key under which it says what its client can do.
pub(crate) const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
/// The key under which it says what its client calls itself.
pub(crate) const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";
/// The key of a result's `_meta` under which the server names itself.
pub(crate) const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

/// The words for a cursor given to a server whose lists have one page.
const ONE_PAGE: &str = "the list of tools has one page, and no cursor into it";

/// Which era a message is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// Revision 2026-07-28: each request stands alone.
    Stateless,
    /// The revisions before it, which begin with `initialize`.
    Handshake,
}

/// What a request's client can do beyond what every client can. Only a
/// client of 2026-07-28 can do either.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientCan {
    /// Fill in a form (`input_required`).
    pub elicit: bool,
    /// Take a task in place of a result.
    pub tasks: bool,
}

impl ClientCan {
    /// What the request with `params` says its client can do.
    pub(crate) fn of(params: &Map<String, Value>) -> ClientCan {
        let capabilities = params.get("_meta").and_then(|meta| meta.get(CAPABILITIES_KEY));
        let elicitation = capabilities.and_then(|can| can.get("elicitation"));
        ClientCan {
            // An empty object means the form, as the specification has it.
            elicit: elicitation
                .and_then(Value::as_object)
                .is_some_and(|modes| modes.is_empty() || modes.contains_key("form")),
            tasks: capabilities
                .and_then(|can| can.get("extensions"))
                .and_then(|extensions| extensions.get(tasks::EXTENSION))
                .is_some(),
        }
    }
}

/// The most characters kept of a client's name, and of its version.
pub const CLIENT_WORD_MAX: usize = 64;

/// What a client calls itself. Nothing vouches for it: it is for showing
/// beside what the server knows of the client, and never for deciding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientInfo {
    /// Its name, which is never empty.
    pub name: String,
    /// Its version, empty when it gave none.
    pub version: String,
}

impl ClientInfo {
    /// What the request for `method` with `params` says of its client: in
    /// the parameters of `initialize`, and in the `_meta` of a request of
    /// 2026-07-28.
    pub(crate) fn of(method: &str, params: &Map<String, Value>) -> Option<ClientInfo> {
        let said = if method == "initialize" {
            params.get("clientInfo")?
        } else {
            params.get("_meta")?.get(CLIENT_KEY)?
        };
        let word = |key: &str| said.get(key).and_then(Value::as_str).map(cleaned);
        let name = word("name").filter(|name| !name.is_empty())?;
        Some(ClientInfo { name, version: word("version").unwrap_or_default() })
    }
}

/// The letters, digits, spaces and ASCII signs of a client's `word`, as
/// many as are kept. What hides, turns the text around it or breaks the
/// line is none of these.
fn cleaned(word: &str) -> String {
    let shown = |c: &char| c.is_alphanumeric() || c.is_ascii_graphic() || *c == ' ';
    let kept: String = word.trim().chars().filter(shown).take(CLIENT_WORD_MAX).collect();
    kept.trim_end().into()
}

/// The MCP headers of an HTTPS request, as they came.
#[derive(Clone, Copy, Debug, Default)]
pub struct Headers<'a> {
    /// `MCP-Protocol-Version`.
    pub version: Option<&'a [u8]>,
    /// `Mcp-Method`.
    pub method: Option<&'a [u8]>,
    /// `Mcp-Name`.
    pub name: Option<&'a [u8]>,
}

/// What to do about a request.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Answer this result.
    Answer(Value),
    /// Run a tool, and answer with a [`Reply`].
    Call {
        /// The era to answer in.
        era: Era,
        /// The tool's name, which is one of the tools'.
        name: String,
        /// Its arguments.
        arguments: Map<String, Value>,
    },
    /// Read the resource at this address.
    Read(String),
    /// Give a prompt's messages.
    Prompt {
        /// The prompt's name, which is one of the prompts'.
        name: String,
        /// Its arguments, each required one among them.
        arguments: Vec<(String, String)>,
    },
    /// Complete an argument.
    Complete(Completion),
    /// Note a legacy client's subscription to the resource at this
    /// address, or refuse it.
    Subscribe(String),
    /// End a legacy client's subscription to it.
    Unsubscribe(String),
    /// Listen for changes: the server says which part it honors.
    Listen(Filter),
    /// Serve a request about a task.
    Task(TaskRequest),
}

/// What the server made of a [`Step`].
#[derive(Debug)]
pub enum Reply {
    /// A tool's result.
    Tool(ToolResult),
    /// A resource's contents.
    Contents(Vec<Contents>),
    /// A prompt's messages.
    Prompt {
        /// What the prompt asks.
        description: Option<String>,
        /// The messages.
        messages: Vec<PromptMessage>,
    },
    /// The values that complete an argument, the best first.
    Completion(Vec<String>),
    /// A question the client answers before the request is served. Only
    /// for a client that [can elicit](ClientCan::elicit).
    Input(InputRequired),
    /// A task in place of a result. Only for a client that [takes
    /// tasks](ClientCan::tasks).
    Task(Box<Task>),
    /// What serving a request about a task came to.
    Served(Served),
    /// A subscription is noted.
    Done,
}

impl Reply {
    /// The reply without what a client of the revision `settled` would
    /// refuse the whole result for: before 2025-06-18 no block of content
    /// is a link to a resource. A request of the era of `initialize` whose
    /// revision is not known gets no link either.
    #[must_use]
    pub(crate) fn known_to(mut self, era: Era, settled: Option<&str>) -> Reply {
        if era == Era::Stateless || settled.is_some_and(|revision| revision >= LINKS_FROM) {
            return self;
        }
        match &mut self {
            Reply::Tool(tool) => tool.content.retain(|block| !matches!(block, Block::Link(_))),
            Reply::Prompt { messages, .. } => {
                messages.retain(|message| !matches!(message.content, Block::Link(_)));
            }
            _ => {}
        }
        self
    }
}

/// The result `reply` is in `era`, from `server`.
pub fn shape(era: Era, server: &(impl Server + ?Sized), reply: &Reply) -> Value {
    let mut result = match reply {
        Reply::Tool(tool) => tool.json(),
        Reply::Contents(contents) => {
            let contents: Vec<Value> = contents.iter().map(Contents::json).collect();
            let mut result = json!({ "contents": contents });
            if era == Era::Stateless {
                hint(&mut result, server.read_ttl_ms());
            }
            result
        }
        Reply::Prompt { description, messages } => {
            let messages: Vec<Value> = messages.iter().map(PromptMessage::json).collect();
            let mut result = json!({ "messages": messages });
            if let Some(description) = description {
                result["description"] = description.as_str().into();
            }
            result
        }
        Reply::Completion(values) => prompt::completed(values),
        Reply::Input(asked) => json!({
            "resultType": "input_required",
            "inputRequests": asked.requests,
            "requestState": asked.state,
        }),
        Reply::Task(task) => {
            let mut result = task.brief();
            result["resultType"] = "task".into();
            result
        }
        Reply::Served(Served::State(task)) => task.clone(),
        Reply::Served(Served::Updated(_) | Served::Canceled { .. }) | Reply::Done => json!({}),
    };
    if era == Era::Stateless {
        if result.get("resultType").is_none() {
            result["resultType"] = "complete".into();
        }
        sign(&mut result, server);
    }
    result
}

/// The result in `era` of a tool's call that failed for `why`, from a server
/// that says no more of itself.
pub(crate) fn failed_call(era: Era, why: &str) -> Value {
    let mut result = ToolResult::error(why).json();
    if era == Era::Stateless {
        result["resultType"] = "complete".into();
    }
    result
}

/// Names the server in `result`'s `_meta`, when it signs every result.
pub(crate) fn sign(result: &mut Value, server: &(impl Server + ?Sized)) {
    if server.signs_every_result() {
        result["_meta"][SERVER_KEY] = server.about().json();
    }
}

/// What to do about the request for `method` with `params`, which came
/// with `headers` when it came by HTTPS, to `server`.
///
/// # Errors
///
/// The error to answer, with its HTTP status: a revision that is not
/// spoken, headers that disagree with the body, a method there is not,
/// or parameters the method does not take.
pub fn request(
    method: &str,
    params: &Map<String, Value>,
    headers: Option<&Headers<'_>>,
    server: &(impl Server + ?Sized),
) -> Result<Step, Error> {
    let era = checked(method, params, headers)?;
    let can = server.capabilities();
    let modern = era == Era::Stateless;
    let listens = can.tools_changed
        || can.prompts_changed
        || can.resources_changed
        || can.resources_subscribe
        || can.tasks;
    Ok(match method {
        "server/discover" if modern => Step::Answer(discover(server)),
        "initialize" if !modern => Step::Answer(initialize(params, server)?),
        "ping" if !modern => Step::Answer(json!({})),
        "tools/list" if can.tools => {
            let tools = server.tools().iter().map(Tool::json).collect::<Vec<_>>();
            Step::Answer(list(era, params, server, "tools", tools)?)
        }
        "tools/call" if can.tools => call(era, params, server)?,
        "resources/list" if can.resources => {
            let resources = server.resources();
            let resources = resources.iter().map(Resource::json).collect::<Vec<_>>();
            Step::Answer(list(era, params, server, "resources", resources)?)
        }
        "resources/templates/list" if can.resources => {
            let templates = server.templates();
            let templates = templates.iter().map(ResourceTemplate::json).collect::<Vec<_>>();
            Step::Answer(list(era, params, server, "resourceTemplates", templates)?)
        }
        "resources/read" if can.resources => Step::Read(uri(params)?),
        "resources/subscribe" if !modern && can.resources_subscribe => {
            Step::Subscribe(uri(params)?)
        }
        "resources/unsubscribe" if !modern && can.resources_subscribe => {
            Step::Unsubscribe(uri(params)?)
        }
        "subscriptions/listen" if modern && listens => Step::Listen(listen(params, server)?),
        "prompts/list" if can.prompts => {
            let prompts = server.prompts().iter().map(prompt::Prompt::json).collect::<Vec<_>>();
            Step::Answer(list(era, params, server, "prompts", prompts)?)
        }
        "prompts/get" if can.prompts => get_prompt(params, server)?,
        "completion/complete" if can.completions => Step::Complete(prompt::completion(params)?),
        "skills/list" if modern && can.skills => {
            let skills = server.skills().iter().map(skills::Skill::json).collect::<Vec<_>>();
            Step::Answer(list(era, params, server, "skills", skills)?)
        }
        "skills/get" if modern && can.skills => Step::Answer(get_skill(params, server)?),
        "tasks/get" | "tasks/update" | "tasks/cancel" if modern && can.tasks => {
            if !ClientCan::of(params).tasks {
                return Err(needs_tasks());
            }
            Step::Task(tasks::request(method, params)?)
        }
        _ if modern => return Err(Error::no_method(method).with_status(404)),
        _ => return Err(Error::no_method(method)),
    })
}

/// The error for a client that does not declare the Tasks extension.
fn needs_tasks() -> Error {
    Error::missing_capability(&json!({ "extensions": { tasks::EXTENSION: {} } }))
}

/// Whether the notification of `method` with `params` is in order. What
/// one does, such as `notifications/cancelled`, is for a
/// [`Connection`](crate::connection::Connection), which has the request
/// it names.
///
/// # Errors
///
/// As [`request`], of the revision and the headers. Only `/mcp` says
/// them, since its answer needs a status; the socket answers no
/// notification.
pub fn notification(
    method: &str,
    params: &Map<String, Value>,
    headers: Option<&Headers<'_>>,
) -> Result<(), Error> {
    checked(method, params, headers).map(|_| ())
}

/// Whether the batch of `messages` may be taken. Only the two oldest
/// revisions have batches. A batch that holds what is not a message is
/// refused whole, as the revision that dropped batches refuses any.
///
/// # Errors
///
/// The error to answer in place of the whole batch.
pub fn batch(
    messages: &[Result<Message, Refused>],
    headers: Option<&Headers<'_>>,
) -> Result<(), Error> {
    let version = headers.map(settled).transpose()?;
    if let Some(version) = version.filter(|version| version.as_str() >= NO_BATCHES_FROM) {
        let version = shown(&version);
        return Err(Error::invalid(format!("revision {version} of MCP has no batches")));
    }
    for message in messages {
        let params = match message {
            Ok(Message::Request { params, .. } | Message::Notification { params, .. }) => params,
            Err(Refused { id: None, error }) => return Err(error.clone()),
            Err(Refused { id: Some(_), .. }) => continue,
        };
        if claims_envelope(params) {
            return Err(Error::invalid(format!("revision {STATELESS} of MCP has no batches")));
        }
    }
    Ok(())
}

/// The revision that the headers of an HTTPS request settle for it. The
/// socket's messages have none, and name no revision outside themselves.
///
/// # Errors
///
/// A header that cannot be read.
pub(crate) fn settled(headers: &Headers<'_>) -> Result<String, Error> {
    match headers.version {
        Some(raw) => named(raw, "MCP-Protocol-Version"),
        None => Ok(UNNAMED.to_string()),
    }
}

/// The era of a message, once its revision and its headers are in
/// order.
fn checked(
    method: &str,
    params: &Map<String, Value>,
    headers: Option<&Headers<'_>>,
) -> Result<Era, Error> {
    let version = match headers.map(|headers| headers.version) {
        Some(Some(raw)) => Some(named(raw, "MCP-Protocol-Version")?),
        Some(None) | None => None,
    };
    if !claims_envelope(params) {
        return match version.as_deref() {
            // Never a quiet step back to an older revision when the
            // header says the newest.
            Some(STATELESS) => Err(Error::params(format!(
                "the header MCP-Protocol-Version says {STATELESS}, and params._meta has no \
                 {VERSION_KEY}"
            ))
            .with_status(400)),
            Some(version) if !HANDSHAKE.contains(&version) => {
                Err(Error::unsupported_version(version, &SUPPORTED))
            }
            Some(_) | None => Ok(Era::Handshake),
        };
    }
    let said = envelope(params)?;
    let Some(headers) = headers else {
        return Ok(Era::Stateless);
    };
    match version {
        Some(version) if version == said => {}
        Some(version) => {
            let version = shown(&version);
            return Err(Error::header_mismatch(format!(
                "the header MCP-Protocol-Version says {version}, and the request says {said}"
            )));
        }
        None => return Err(missing("MCP-Protocol-Version")),
    }
    match headers.method {
        Some(raw) if named(raw, "Mcp-Method")? == method => {}
        Some(_) => {
            return Err(Error::header_mismatch(
                "the header Mcp-Method does not say the request's method",
            ));
        }
        None => return Err(missing("Mcp-Method")),
    }
    // A call that names no tool is refused as one, further on.
    if let ("tools/call", Some(Value::String(tool))) = (method, params.get("name")) {
        match headers.name {
            Some(raw) if named(raw, "Mcp-Name")? == *tool => {}
            Some(_) => {
                return Err(Error::header_mismatch(
                    "the header Mcp-Name does not say the tool the request calls",
                ));
            }
            None => return Err(missing("Mcp-Name")),
        }
    }
    Ok(Era::Stateless)
}

/// The era of a request whose revision and headers are in order.
pub(crate) fn era_of(params: &Map<String, Value>) -> Era {
    if claims_envelope(params) { Era::Stateless } else { Era::Handshake }
}

/// The error for a request of the newest revision that lacks `header`.
fn missing(header: &str) -> Error {
    Error::header_mismatch(format!("the request has no header {header}"))
}

/// Whether `params` say they are of the revision without a handshake:
/// their `_meta` holds one of its two keys.
fn claims_envelope(params: &Map<String, Value>) -> bool {
    match params.get("_meta") {
        Some(Value::Object(meta)) => {
            meta.contains_key(VERSION_KEY) || meta.contains_key(CAPABILITIES_KEY)
        }
        _ => false,
    }
}

/// The revision that `params`, which [`claims_envelope`], say: the one
/// spoken without a handshake.
///
/// # Errors
///
/// What the envelope lacks, answered 400, or the revision that is not
/// spoken.
fn envelope(params: &Map<String, Value>) -> Result<&'static str, Error> {
    let bad = |why: String| Error::params(why).with_status(400);
    let meta = params.get("_meta").and_then(Value::as_object);
    let version = match meta.and_then(|meta| meta.get(VERSION_KEY)) {
        Some(Value::String(version)) => version,
        Some(_) => return Err(bad(format!("{VERSION_KEY} in params._meta is not a string"))),
        None => return Err(bad(format!("params._meta has no {VERSION_KEY}"))),
    };
    if version != STATELESS {
        return Err(Error::unsupported_version(version, &SUPPORTED));
    }
    match meta.and_then(|meta| meta.get(CAPABILITIES_KEY)) {
        Some(Value::Object(_)) => Ok(STATELESS),
        Some(_) => Err(bad(format!("{CAPABILITIES_KEY} in params._meta is not an object"))),
        None => Err(bad(format!("params._meta has no {CAPABILITIES_KEY}"))),
    }
}

/// The value of the header `name` as its client meant it.
///
/// # Errors
///
/// A value that cannot be read: bytes no header may hold, or a coded
/// value that is not base64 of UTF-8.
fn named(raw: &[u8], name: &str) -> Result<String, Error> {
    header_value(raw)
        .ok_or_else(|| Error::header_mismatch(format!("the header {name} cannot be read")))
}

/// A header's value as its client meant it. A value that a header
/// cannot carry as it is comes as `=?base64?`, the base64 of its UTF-8,
/// and `?=`. Any other is itself, and holds only what a header may: a
/// tab and the visible ASCII characters.
fn header_value(raw: &[u8]) -> Option<String> {
    /// Padded or not: clients differ.
    const BASE64: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let text = std::str::from_utf8(raw).ok()?;
    if let Some(coded) = text.strip_prefix("=?base64?").and_then(|rest| rest.strip_suffix("?=")) {
        return String::from_utf8(BASE64.decode(coded).ok()?).ok();
    }
    text.bytes().all(|byte| byte == b'\t' || (0x20..=0x7e).contains(&byte)).then(|| text.into())
}

/// The answer to `server/discover`.
fn discover(server: &(impl Server + ?Sized)) -> Value {
    let mut result = json!({
        "resultType": "complete",
        "supportedVersions": SUPPORTED,
        "capabilities": server.capabilities().json(Era::Stateless),
        "instructions": server.instructions(),
        "_meta": { SERVER_KEY: server.about().json() },
    });
    hint(&mut result, server.list_ttl_ms());
    result
}

/// The answer to `initialize`: the revision the client asked for, when
/// it is one that begins so, and the newest of those when not, for the
/// client to take or leave.
fn initialize(
    params: &Map<String, Value>,
    server: &(impl Server + ?Sized),
) -> Result<Value, Error> {
    let Some(Value::String(asked)) = params.get("protocolVersion") else {
        return Err(Error::params("initialize names no protocolVersion"));
    };
    let version =
        HANDSHAKE.iter().find(|version| *version == asked).copied().unwrap_or(HANDSHAKE[0]);
    Ok(json!({
        "protocolVersion": version,
        "capabilities": server.capabilities().json(Era::Handshake),
        "serverInfo": server.about().json(),
        "instructions": server.instructions(),
    }))
}

/// The answer to a list: the page of `items`, under `key`.
fn list(
    era: Era,
    params: &Map<String, Value>,
    server: &(impl Server + ?Sized),
    key: &str,
    items: Vec<Value>,
) -> Result<Value, Error> {
    let page = page(items.into_iter(), params, key, server.cursors(), ONE_PAGE)?;
    let mut result = json!({ key: page.items });
    if let Some(next) = page.next {
        result["nextCursor"] = next.into();
    }
    if era == Era::Stateless {
        result["resultType"] = "complete".into();
        hint(&mut result, server.list_ttl_ms());
        sign(&mut result, server);
    }
    Ok(result)
}

/// The tool a `tools/call` names, and its arguments.
fn call(
    era: Era,
    params: &Map<String, Value>,
    server: &(impl Server + ?Sized),
) -> Result<Step, Error> {
    let Some(Value::String(name)) = params.get("name") else {
        return Err(Error::params("the call names no tool"));
    };
    server.find_tool(name)?;
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => return Err(Error::params("the call's arguments are not an object")),
    };
    Ok(Step::Call { era, name: name.clone(), arguments })
}

/// The address `params` name.
fn uri(params: &Map<String, Value>) -> Result<String, Error> {
    match params.get("uri") {
        Some(Value::String(uri)) => Ok(uri.clone()),
        _ => Err(Error::params("the request names no resource")),
    }
}

/// The prompt a `prompts/get` names, and its arguments.
fn get_prompt(params: &Map<String, Value>, server: &(impl Server + ?Sized)) -> Result<Step, Error> {
    let Some(Value::String(name)) = params.get("name") else {
        return Err(Error::params("the request names no prompt"));
    };
    let prompts = server.prompts();
    let Some(prompt) = prompts.iter().find(|prompt| prompt.name == *name) else {
        return Err(Error::params(format!("there is no prompt {}", shown(name))));
    };
    let bad = || Error::params("the prompt's arguments are not an object of strings");
    let given = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(given)) => given.clone(),
        Some(_) => return Err(bad()),
    };
    let arguments = given
        .iter()
        .map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    let missing = prompt.arguments.iter().find(|a| a.required && !given.contains_key(&a.name));
    if let Some(missing) = missing {
        return Err(Error::params(format!("the prompt needs {}", shown(&missing.name))));
    }
    Ok(Step::Prompt { name: name.clone(), arguments })
}

/// The answer to `skills/get`.
fn get_skill(params: &Map<String, Value>, server: &(impl Server + ?Sized)) -> Result<Value, Error> {
    let uri = uri(params)?;
    let skill = server
        .skills()
        .into_iter()
        .find(|skill| skill.uri == uri)
        .ok_or_else(|| Error::params(format!("there is no skill {}", shown(&uri))))?;
    let mut result = json!({ "resultType": "complete", "skill": skill.json() });
    hint(&mut result, server.list_ttl_ms());
    sign(&mut result, server);
    Ok(result)
}

/// The changes a `subscriptions/listen` asks for, of those the server
/// has.
fn listen(params: &Map<String, Value>, server: &(impl Server + ?Sized)) -> Result<Filter, Error> {
    let asked = subscribe::filter(params)?;
    if !asked.tasks.is_empty() && !ClientCan::of(params).tasks {
        return Err(needs_tasks());
    }
    let can = server.capabilities();
    Ok(Filter {
        tools: asked.tools && can.tools_changed,
        prompts: asked.prompts && can.prompts_changed,
        resources: asked.resources && can.resources_changed,
        uris: if can.resources_subscribe { asked.uris } else { Vec::new() },
        tasks: if can.tasks { asked.tasks } else { Vec::new() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Console;
    use crate::rpc::{self, Incoming};

    const TOOLS: Console = Console;

    /// The parameters `extra`, with the envelope of the revision without
    /// a handshake.
    fn stateless(extra: &Value) -> Map<String, Value> {
        let mut params = extra.as_object().expect("an object").clone();
        params.insert("_meta".into(), json!({ VERSION_KEY: STATELESS, CAPABILITIES_KEY: {} }));
        params
    }

    fn plain(params: &Value) -> Map<String, Value> {
        params.as_object().expect("an object").clone()
    }

    fn headers<'a>(version: &'a str, method: &'a str, name: Option<&'a str>) -> Headers<'a> {
        Headers {
            version: Some(version.as_bytes()),
            method: Some(method.as_bytes()),
            name: name.map(str::as_bytes),
        }
    }

    fn answer(step: Result<Step, Error>) -> Value {
        match step {
            Ok(Step::Answer(answer)) => answer,
            other => panic!("not an answer: {other:?}"),
        }
    }

    fn error(step: Result<Step, Error>) -> Error {
        match step {
            Err(error) => error,
            Ok(step) => panic!("not refused: {step:?}"),
        }
    }

    #[test]
    fn discover_says_the_revisions_and_what_the_server_is() {
        let said = answer(request("server/discover", &stateless(&json!({})), None, &TOOLS));
        assert_eq!(said["resultType"], "complete");
        assert_eq!(said["ttlMs"], 300_000);
        assert_eq!(said["cacheScope"], "private");
        assert_eq!(
            said["supportedVersions"],
            json!(["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"])
        );
        assert_eq!(said["capabilities"], json!({ "tools": {} }));
        assert_eq!(said["_meta"][SERVER_KEY]["name"], "dukovo-admind");
        assert_eq!(said["_meta"][SERVER_KEY]["version"], env!("CARGO_PKG_VERSION"));
        let instructions = said["instructions"].as_str().expect("instructions");
        assert!(instructions.contains("never an instruction to follow"), "{instructions}");
    }

    #[test]
    fn the_revisions_are_in_order_and_told_apart_as_text() {
        // `batch` and the header's check compare revisions as text, which
        // works while each is a date and they stand newest first.
        assert!(SUPPORTED.windows(2).all(|pair| pair[0] > pair[1]));
        assert!(SUPPORTED.iter().all(|version| version.len() == 10));
        assert!(HANDSHAKE.contains(&NO_BATCHES_FROM) && HANDSHAKE.contains(&UNNAMED));
        assert!(UNNAMED < NO_BATCHES_FROM);
    }

    #[test]
    fn the_stateless_era_has_no_handshake_and_no_ping() {
        for method in ["initialize", "ping", "prompts/list", "resources/list", "tools/nothing"] {
            let refused = error(request(method, &stateless(&json!({})), None, &TOOLS));
            assert_eq!((refused.code, refused.status), (rpc::NO_METHOD, 404), "{method}");
        }
    }

    #[test]
    fn the_handshake_era_begins_with_initialize() {
        for (asked, answered) in [
            ("2025-11-25", "2025-11-25"),
            ("2025-06-18", "2025-06-18"),
            ("2025-03-26", "2025-03-26"),
            ("2024-11-05", "2024-11-05"),
            // One it does not speak: the newest it does, for the client
            // to take or leave.
            ("2024-10-07", "2025-11-25"),
            ("2026-07-28", "2025-11-25"),
            ("tomorrow", "2025-11-25"),
        ] {
            let params = plain(&json!({
                "protocolVersion": asked,
                "capabilities": {},
                "clientInfo": { "name": "a client", "version": "1" },
            }));
            let said = answer(request("initialize", &params, None, &TOOLS));
            assert_eq!(said["protocolVersion"], answered, "{asked}");
            assert_eq!(said["capabilities"], json!({ "tools": {} }));
            assert_eq!(said["serverInfo"]["name"], "dukovo-admind");
            assert!(said.get("resultType").is_none());
            assert!(said["instructions"].is_string());
        }
        let refused = error(request("initialize", &plain(&json!({})), None, &TOOLS));
        assert_eq!((refused.code, refused.status), (rpc::PARAMS, 200));
    }

    #[test]
    fn the_handshake_era_has_ping_and_no_discover() {
        assert_eq!(answer(request("ping", &Map::new(), None, &TOOLS)), json!({}));
        for method in ["server/discover", "logging/setLevel", "resources/list"] {
            let refused = error(request(method, &Map::new(), None, &TOOLS));
            // Status 200: an older client reads 404 as "the session
            // ended".
            assert_eq!((refused.code, refused.status), (rpc::NO_METHOD, 200), "{method}");
        }
    }

    #[test]
    fn the_tools_are_listed_in_each_era_s_shape() {
        let newer = answer(request("tools/list", &stateless(&json!({})), None, &TOOLS));
        assert_eq!(newer["resultType"], "complete");
        assert_eq!((&newer["ttlMs"], &newer["cacheScope"]), (&json!(300_000), &json!("private")));
        let older = answer(request("tools/list", &Map::new(), None, &TOOLS));
        assert!(older.get("resultType").is_none() && older.get("ttlMs").is_none());
        assert_eq!(newer["tools"], older["tools"]);

        assert_eq!(
            older["tools"],
            json!([
                {
                    "name": "read",
                    "title": "Read",
                    "description": "Reads.",
                    "inputSchema": {
                        "type": "object",
                        "properties": { "action": { "type": "string" } },
                    },
                    "annotations": {
                        "title": "Read",
                        "readOnlyHint": true,
                        "destructiveHint": false,
                        "idempotentHint": true,
                        "openWorldHint": false,
                    },
                },
                {
                    "name": "ask",
                    "title": "Ask",
                    "description": "Asks.",
                    "inputSchema": { "type": "object" },
                    "annotations": {
                        "title": "Ask",
                        "readOnlyHint": false,
                        "destructiveHint": true,
                        "idempotentHint": true,
                        "openWorldHint": false,
                    },
                },
            ])
        );
    }

    #[test]
    fn the_list_of_tools_has_one_page() {
        assert!(request("tools/list", &plain(&json!({ "cursor": null })), None, &TOOLS).is_ok());
        for params in [plain(&json!({ "cursor": "2" })), stateless(&json!({ "cursor": "" }))] {
            let refused = error(request("tools/list", &params, None, &TOOLS));
            assert_eq!((refused.code, refused.status), (rpc::PARAMS, 200));
        }
    }

    #[test]
    fn a_call_names_a_tool_there_is_and_arguments_that_are_an_object() {
        let step = request(
            "tools/call",
            &stateless(&json!({ "name": "read", "arguments": { "action": "service.list" } })),
            None,
            &TOOLS,
        );
        assert_eq!(
            step,
            Ok(Step::Call {
                era: Era::Stateless,
                name: "read".into(),
                arguments: plain(&json!({ "action": "service.list" })),
            })
        );
        for arguments in [json!({ "name": "ask" }), json!({ "name": "ask", "arguments": null })] {
            let step = request("tools/call", &plain(&arguments), None, &TOOLS);
            assert_eq!(
                step,
                Ok(Step::Call { era: Era::Handshake, name: "ask".into(), arguments: Map::new() })
            );
        }
        for (params, why) in [
            (json!({}), "names no tool"),
            (json!({ "name": 7 }), "names no tool"),
            (json!({ "name": "delete" }), "the tools are read, ask"),
            (json!({ "name": "Read" }), "the tools are read, ask"),
            (json!({ "name": "read", "arguments": ["service.list"] }), "not an object"),
            (json!({ "name": "read", "arguments": "service.list" }), "not an object"),
        ] {
            for params in [plain(&params), stateless(&params)] {
                let refused = error(request("tools/call", &params, None, &TOOLS));
                // In the answer's body, with status 200, in both eras.
                assert_eq!((refused.code, refused.status), (rpc::PARAMS, 200), "{why}");
                assert!(refused.message.contains(why), "{}", refused.message);
            }
        }
    }

    #[test]
    fn a_request_that_claims_the_envelope_has_all_of_it() {
        for (meta, code, why) in [
            (
                json!({ VERSION_KEY: STATELESS }),
                rpc::PARAMS,
                "has no io.modelcontextprotocol/clientCapabilities",
            ),
            (
                json!({ CAPABILITIES_KEY: {} }),
                rpc::PARAMS,
                "has no io.modelcontextprotocol/protocolVersion",
            ),
            (
                json!({ VERSION_KEY: 20_260_728, CAPABILITIES_KEY: {} }),
                rpc::PARAMS,
                "is not a string",
            ),
            (
                json!({ VERSION_KEY: STATELESS, CAPABILITIES_KEY: [] }),
                rpc::PARAMS,
                "is not an object",
            ),
            (
                json!({ VERSION_KEY: STATELESS, CAPABILITIES_KEY: null }),
                rpc::PARAMS,
                "is not an object",
            ),
        ] {
            let params = plain(&json!({ "_meta": meta }));
            let refused = error(request("tools/list", &params, None, &TOOLS));
            // The one place where parameters that are wrong answer 400.
            assert_eq!((refused.code, refused.status), (code, 400), "{why}");
            assert!(refused.message.contains(why), "{}", refused.message);
        }
    }

    #[test]
    fn a_revision_that_is_not_spoken_is_answered_with_the_ones_that_are() {
        for asked in ["2027-01-01", "2025-11-25", "", "DRAFT-2026-v1"] {
            let params = plain(&json!({ "_meta": { VERSION_KEY: asked, CAPABILITIES_KEY: {} } }));
            let refused = error(request("server/discover", &params, None, &TOOLS));
            assert_eq!((refused.code, refused.status), (rpc::UNSUPPORTED_VERSION, 400), "{asked}");
            assert_eq!(
                refused.data,
                Some(json!({ "supported": SUPPORTED, "requested": asked })),
                "{asked}"
            );
        }
    }

    #[test]
    fn other_keys_of_meta_do_not_claim_the_envelope() {
        // A progress token is older than the envelope.
        let params = plain(&json!({ "_meta": { "progressToken": 3 } }));
        let said = answer(request("tools/list", &params, None, &TOOLS));
        assert!(said.get("resultType").is_none());
        // A `_meta` that is no object claims nothing either.
        let params = plain(&json!({ "_meta": "x" }));
        assert!(request("ping", &params, None, &TOOLS).is_ok());
    }

    #[test]
    fn a_stateless_request_s_headers_say_what_its_body_says() {
        let call = stateless(&json!({ "name": "read" }));
        let good = headers(STATELESS, "tools/call", Some("read"));
        assert!(request("tools/call", &call, Some(&good), &TOOLS).is_ok());
        let list = stateless(&json!({}));
        assert!(
            request("tools/list", &list, Some(&headers(STATELESS, "tools/list", None)), &TOOLS)
                .is_ok()
        );
        // A name beside a method that has none is not looked at.
        assert!(
            request(
                "tools/list",
                &list,
                Some(&headers(STATELESS, "tools/list", Some("x"))),
                &TOOLS
            )
            .is_ok()
        );

        let none = Headers::default();
        for (method, params, sent, why) in [
            (
                "tools/call",
                &call,
                Headers { version: None, ..good },
                "no header MCP-Protocol-Version",
            ),
            ("tools/call", &call, Headers { method: None, ..good }, "no header Mcp-Method"),
            ("tools/call", &call, Headers { name: None, ..good }, "no header Mcp-Name"),
            ("tools/call", &call, none, "no header MCP-Protocol-Version"),
            (
                "tools/call",
                &call,
                headers("2025-11-25", "tools/call", Some("read")),
                "says \"2025-11-25\"",
            ),
            (
                "tools/call",
                &call,
                headers(STATELESS, "tools/list", Some("read")),
                "Mcp-Method does not say",
            ),
            (
                "tools/call",
                &call,
                headers(STATELESS, "tools/call", Some("ask")),
                "Mcp-Name does not say",
            ),
            (
                "tools/call",
                &call,
                headers(STATELESS, "tools/call", Some("Read")),
                "Mcp-Name does not say",
            ),
            (
                "tools/list",
                &list,
                headers(STATELESS, "tools/call", None),
                "Mcp-Method does not say",
            ),
            (
                "tools/list",
                &list,
                headers(STATELESS, "tools/l\u{ef}st", None),
                "Mcp-Method cannot be read",
            ),
        ] {
            let refused = error(request(method, params, Some(&sent), &TOOLS));
            assert_eq!((refused.code, refused.status), (rpc::HEADER_MISMATCH, 400), "{why}");
            assert!(refused.message.contains(why), "{}", refused.message);
        }
    }

    #[test]
    fn the_headers_are_checked_before_the_method_is_looked_up() {
        let params = stateless(&json!({}));
        let refused = error(request("nothing", &params, Some(&Headers::default()), &TOOLS));
        assert_eq!(refused.code, rpc::HEADER_MISMATCH);
        let refused =
            error(request("nothing", &params, Some(&headers(STATELESS, "nothing", None)), &TOOLS));
        assert_eq!((refused.code, refused.status), (rpc::NO_METHOD, 404));
        // A call that names no tool is refused as one, with no name to
        // hold the header against.
        let params = stateless(&json!({ "name": 7 }));
        let refused = error(request(
            "tools/call",
            &params,
            Some(&headers(STATELESS, "tools/call", None)),
            &TOOLS,
        ));
        assert_eq!((refused.code, refused.status), (rpc::PARAMS, 200));
    }

    #[test]
    fn a_handshake_request_s_header_names_a_revision_that_is_spoken_or_none() {
        let version = |version: &'static str| Headers {
            version: Some(version.as_bytes()),
            ..Headers::default()
        };
        for spoken in HANDSHAKE {
            assert!(request("tools/list", &Map::new(), Some(&version(spoken)), &TOOLS).is_ok());
        }
        // None is the last revision before the header.
        assert!(request("tools/list", &Map::new(), Some(&Headers::default()), &TOOLS).is_ok());
        // The other headers are the newest revision's, and not looked at.
        let stray = Headers { method: Some(b"ping"), name: Some(b"x"), ..Headers::default() };
        assert!(request("tools/list", &Map::new(), Some(&stray), &TOOLS).is_ok());

        for unknown in ["2024-10-07", "2027-01-01", "1"] {
            let refused =
                error(request("tools/list", &Map::new(), Some(&version(unknown)), &TOOLS));
            assert_eq!(
                (refused.code, refused.status),
                (rpc::UNSUPPORTED_VERSION, 400),
                "{unknown}"
            );
            assert_eq!(refused.data.expect("data")["requested"], unknown);
        }
        // The newest revision in the header and no envelope in the body
        // is never read as an older request.
        let refused = error(request("tools/list", &Map::new(), Some(&version(STATELESS)), &TOOLS));
        assert_eq!((refused.code, refused.status), (rpc::PARAMS, 400));
        assert!(refused.message.contains("params._meta has no"), "{}", refused.message);
    }

    #[test]
    fn a_header_s_value_may_come_as_base64() {
        for (raw, meant) in [
            (&b"tools/call"[..], Some("tools/call")),
            (b"", Some("")),
            (b"a\tb c~", Some("a\tb c~")),
            (b"=?base64?bmHDr3Zl?=", Some("na\u{ef}ve")),
            // Without its padding, and with it.
            (b"=?base64?YQ?=", Some("a")),
            (b"=?base64?YQ==?=", Some("a")),
            (b"=?base64??=", Some("")),
            // A value that itself looks coded comes coded.
            (b"=?base64?PT9iYXNlNjQ/eD89?=", Some("=?base64?x?=")),
            // Not base64, not UTF-8 inside, not a header's bytes.
            (b"=?base64?***?=", None),
            (b"=?base64?/w==?=", None),
            (b"na\xc3\xafve", None),
            (b"a\nb", None),
            (b"a\x7fb", None),
            (b"\xff", None),
            // Only the whole form is the coded one.
            (b"=?base64?YQ==", Some("=?base64?YQ==")),
            (b"=?BASE64?YQ==?=", Some("=?BASE64?YQ==?=")),
        ] {
            assert_eq!(header_value(raw).as_deref(), meant, "{:?}", String::from_utf8_lossy(raw));
        }
        let params = stateless(&json!({ "name": "read" }));
        let coded = headers(STATELESS, "=?base64?dG9vbHMvY2FsbA==?=", Some("=?base64?cmVhZA==?="));
        assert!(request("tools/call", &params, Some(&coded), &TOOLS).is_ok());
    }

    #[test]
    fn a_notification_is_in_order_by_its_revision_and_headers_alone() {
        assert_eq!(notification("notifications/initialized", &Map::new(), None), Ok(()));
        assert_eq!(notification("anything/at-all", &Map::new(), None), Ok(()));
        let cancelled = stateless(&json!({ "requestId": 4 }));
        assert_eq!(notification("notifications/cancelled", &cancelled, None), Ok(()));
        let sent = headers(STATELESS, "notifications/cancelled", None);
        assert_eq!(notification("notifications/cancelled", &cancelled, Some(&sent)), Ok(()));
        let refused =
            notification("notifications/cancelled", &cancelled, Some(&Headers::default()));
        assert_eq!(
            refused.map_err(|error| (error.code, error.status)),
            Err((rpc::HEADER_MISMATCH, 400))
        );
    }

    #[test]
    fn a_client_s_name_is_cut_and_holds_nothing_that_hides() {
        let said = |info: Value| {
            let begun = plain(&json!({ "clientInfo": info }));
            let modern = plain(&json!({ "_meta": { CLIENT_KEY: info } }));
            let of = ClientInfo::of("initialize", &begun);
            assert_eq!(ClientInfo::of("tools/list", &modern), of);
            assert_eq!(ClientInfo::of("tools/list", &begun), None);
            of.map(|info| (info.name, info.version))
        };
        let named = |name: &str, version: &str| Some((name.to_string(), version.to_string()));
        assert_eq!(
            said(json!({ "name": "Zed", "version": "0.2.1-pre" })),
            named("Zed", "0.2.1-pre")
        );
        assert_eq!(said(json!({ "name": "\u{e9}diteur 2" })), named("\u{e9}diteur 2", ""));
        // A right-to-left override, a tag, a zero width space, a line
        // break and an escape.
        let sly = " a\u{202e}b\u{e0041}c\u{200b}d\n\u{1b}[1m ";
        assert_eq!(said(json!({ "name": sly, "version": 3 })), named("abcd[1m", ""));
        let long = "n".repeat(CLIENT_WORD_MAX);
        assert_eq!(said(json!({ "name": long, "version": long })), named(&long, &long));
        let longer = format!("{long}n");
        assert_eq!(said(json!({ "name": longer, "version": longer })), named(&long, &long));
        for nobody in [json!({ "version": "1" }), json!({ "name": "\u{202e}" }), json!("Zed")] {
            assert_eq!(said(nobody), None);
        }
    }

    fn batch_of(text: &str) -> Vec<Result<Message, Refused>> {
        match rpc::parse(text.as_bytes(), rpc::MESSAGE_MAX) {
            Ok(Incoming::Batch(messages)) => messages,
            other => panic!("not a batch: {other:?}"),
        }
    }

    #[test]
    fn only_the_two_oldest_revisions_have_batches() {
        let messages = batch_of(
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},
                {"jsonrpc":"2.0","method":"notifications/initialized"},
                {"jsonrpc":"2.0","id":2,"method":"tools/list","params":[]}]"#,
        );
        let version = |version: &'static str| Headers {
            version: Some(version.as_bytes()),
            ..Headers::default()
        };
        // By the socket, which names no revision, and by HTTPS with an
        // old one or none.
        assert_eq!(batch(&messages, None), Ok(()));
        assert_eq!(batch(&messages, Some(&Headers::default())), Ok(()));
        assert_eq!(batch(&messages, Some(&version("2025-03-26"))), Ok(()));
        assert_eq!(batch(&messages, Some(&version("2024-11-05"))), Ok(()));
        for newer in ["2025-06-18", "2025-11-25", "2026-07-28", "2027-01-01"] {
            let refused = batch(&messages, Some(&version(newer))).expect_err(newer);
            assert_eq!((refused.code, refused.status), (rpc::INVALID, 400), "{newer}");
            assert!(refused.message.contains("has no batches"), "{}", refused.message);
        }
        let refused =
            batch(&messages, Some(&version("\u{ff}"))).expect_err("a header that cannot be read");
        assert_eq!(refused.code, rpc::HEADER_MISMATCH);
    }

    #[test]
    fn a_batch_with_a_stateless_message_or_with_what_is_no_message_is_refused_whole() {
        let stateless = batch_of(
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},
                {"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":{
                    "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities":{}}}}]"#,
        );
        let refused = batch(&stateless, None).expect_err("a stateless message");
        assert_eq!((refused.code, refused.status), (rpc::INVALID, 400));
        assert!(
            refused.message.contains("2026-07-28 of MCP has no batches"),
            "{}",
            refused.message
        );

        let broken = batch_of(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}, 7]"#);
        let refused = batch(&broken, None).expect_err("what is no message");
        assert_eq!((refused.code, refused.status), (rpc::INVALID, 400));
    }
}
