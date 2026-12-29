// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `actions` section of a manifest (manifest.json(5), ADR 1044): the
//! commands, queries and prompts an app offers AI clients, the programs of
//! its own that act as clients, and the skills it ships for them.
//!
//! The bundle build writes the section from the app's commands folder
//! (`dkv::actions`), and actionsd offers what it holds. A signed bundle may
//! be anybody's, and actionsd trusts this reader, so [`Actions::problems`]
//! holds a section to every limit the build does and to what its own marks
//! imply: a `view` action that sends, a `read` action that could carry a
//! client's text out, or an app that says it sends nothing while its
//! permissions let it, is refused here whoever signed it. A schema holds
//! only the keywords the build writes, so nothing in one reaches a client's
//! model or its validator unread. Each refusal is a line of `bundle check`.

mod schema;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer};

#[cfg(feature = "schema")]
use alloc::borrow::Cow;
#[cfg(feature = "schema")]
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

use super::locate::Step::{self, Index, Key};
use super::{Manifest, Map, Name, RunsWith, SocketRef, check_bundle_path};
use crate::service;
use crate::unseen::hides_characters;

pub use self::schema::{PATTERNS, QUOTED, ValueSchema, pattern};

/// The version that brought `actions`, `short_name` and
/// `arguments_reach_data`.
pub const ACTIONS_VERSION: u32 = 2;

/// The longest description of an app's, in characters.
pub const APP_DESCRIPTION_MAX: usize = 500;
/// The longest description of an action, an argument or a skill.
pub const DESCRIPTION_MAX: usize = 1000;

/// The longest tool name with the app's short name in front. actionsd may
/// put up to four characters more on the short name, and gives no name
/// longer than 48, since clients put a prefix of their own before it and
/// many providers stop at 64.
pub const TOOL_NAME_MAX: usize = 44;

/// The most files of one skill, and the most bytes of one skill and of
/// all of one app's.
pub const SKILL_FILES_MAX: usize = 64;
/// See [`SKILL_FILES_MAX`].
pub const SKILL_BYTES_MAX: u64 = 1 << 20;
/// See [`SKILL_FILES_MAX`].
pub const SKILLS_BYTES_MAX: u64 = 4 << 20;

/// The tools of actionsd's own, which no action's name may be.
pub const OWN_TOOLS: [&str; 3] = ["apps", "request_access", "call"];

/// The property that holds an answer that is no object.
pub const VALUE: &str = "value";

/// What the label of a standard command begins with, before its group and
/// its name in kebab case.
pub const STANDARD_LABEL: &str = "dukui-standard-";

/// The standard commands that scripts and clients may send, besides the
/// media ones: they do what the app's own commands do. The others belong to
/// the person's hands, such as Paste, or to their window, such as Close.
const STANDARD_OFFERED: [&str; 7] = [
    "file-new",
    "file-save",
    "file-revert",
    "edit-delete",
    "edit-duplicate",
    "edit-rename",
    "view-refresh",
];

/// The media commands a client may not send: one opens a menu, and two
/// carry items that the app's own control makes.
const MEDIA_KEPT: [&str; 3] = ["media-choose-output", "media-set-queue", "media-insert-in-queue"];

/// The folder of a bundle that holds its skills.
pub const SKILLS: &str = "skills";
/// The file of a skill that says what it is.
pub const SKILL_FILE: &str = "SKILL.md";

/// The identifiers of `uses` that send data out of the app.
pub const SENDING: [&str; 7] = [
    "network.outbound",
    "network.local",
    "share",
    "print",
    "mail.send",
    "messages.send",
    "link.open",
];

/// The identifiers of `uses` whose every call by a client is asked about,
/// on a card the person cannot relax.
pub const ALWAYS_ASKED: [&str; 5] =
    ["device.camera", "device.microphone", "location", "screen.capture", "system.elevate"];

/// The permissions that let an app send data out: those of [`SENDING`],
/// and those that give it the network, or everything its person reaches,
/// some other way.
const SENDING_PERMISSIONS: [&str; 10] = [
    "network.outbound",
    "network.local",
    "network.listen",
    "network.raw",
    "share",
    "print",
    "mail.send",
    "messages.send",
    "runs-with-your-access",
    // A debugger makes another program do its sending.
    "processes.debug",
];

/// The most problems of a section that are said, so that a manifest made
/// to be wrong throughout costs its reader little.
const PROBLEMS_MAX: usize = 20;

/// Whether the permission `name` lets an app send data out.
#[must_use]
pub fn permission_sends(name: &str) -> bool {
    SENDING_PERMISSIONS.contains(&name)
}

/// Whether scripts and clients may send the standard command `command`,
/// its group and its name as its label has them, such as `edit-delete`.
#[must_use]
pub fn client_may_send_standard(command: &str) -> bool {
    STANDARD_OFFERED.contains(&command)
        || command.starts_with("media-") && !MEDIA_KEPT.contains(&command)
}

/// Checks a description a client's model reads: one line, not empty, at
/// most `max` characters, and no hidden character.
///
/// # Errors
///
/// What is wrong with it.
pub fn check_description(text: &str, max: usize) -> Result<(), String> {
    let count = text.chars().count();
    if text.trim().is_empty() {
        Err("the description is empty: write it, or leave it out".into())
    } else if hides_characters(text) {
        Err("the description holds a line's end or another character that does not show: write \
             it as one line of plain text"
            .into())
    } else if count > max {
        Err(format!("the description has {count} characters, and at most {max} fit"))
    } else {
        Ok(())
    }
}

/// Whether `name` is words of lowercase letters and digits joined by `-`,
/// starting with a letter, as the commands folder writes its names.
#[must_use]
pub fn is_kebab(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn check_short_name(name: &str) -> Result<(), String> {
    let fits = (1..=32).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a short name: it has 1 to 32 lowercase letters and digits, and nothing \
             else, so that a tool's name can start with it and `_`",
            name.escape_debug()
        ))
    }
}

fn check_action_id(id: &str) -> Result<(), String> {
    match id.split_once('.') {
        Some((group, name)) if is_kebab(group) && is_kebab(name) => Ok(()),
        _ => Err(format!(
            "`{}` is not an action's ID: write its group and its name in kebab case, such as \
             note.set-pinned",
            id.escape_debug()
        )),
    }
}

fn check_tool_name(name: &str) -> Result<(), String> {
    let fits = !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a tool's name: it has lowercase letters, digits and `_`",
            name.escape_debug()
        ))
    }
}

fn check_message_id(id: &str) -> Result<(), String> {
    let fits = id.len() <= 200
        && id.starts_with(|c: char| c.is_ascii_alphabetic())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    if fits {
        Ok(())
    } else {
        Err(format!("`{}` is not the ID of a Fluent message", id.escape_debug()))
    }
}

fn check_identifier(name: &str) -> Result<(), String> {
    if SENDING.contains(&name) || ALWAYS_ASKED.contains(&name) {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not an identifier `uses` may name: {} send data out, and {} are always asked \
             about",
            name.escape_debug(),
            SENDING.join(", "),
            ALWAYS_ASKED.join(", ")
        ))
    }
}

/// Checks an origin a page is served from, such as
/// `https://learn.example.org`: `https`, a host, and a port when it is not
/// 443, in the one spelling a browser gives it.
fn check_origin(origin: &str) -> Result<(), String> {
    let host_and_port = origin.strip_prefix("https://").unwrap_or_default();
    let (host, port) =
        host_and_port.rsplit_once(':').map_or((host_and_port, None), |(h, p)| (h, Some(p)));
    let label = |l: &str| {
        !l.is_empty()
            && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let fits = host.split('.').all(label)
        && port
            .is_none_or(|p| !p.starts_with(['0', '+']) && p != "443" && p.parse::<u16>().is_ok());
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a site's origin: write one such as https://learn.example.org, without \
             a path",
            origin.escape_debug()
        ))
    }
}

fn check_skill_name(name: &str) -> Result<(), String> {
    if name.len() <= 64 && is_kebab(name) {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a skill's name: at most 64 lowercase letters, digits and single `-`",
            name.escape_debug()
        ))
    }
}

fn check_skill_path(path: &str) -> Result<(), String> {
    if hides_characters(path) {
        Err(format!("`{}` holds a character that does not show", path.escape_debug()))
    } else {
        check_bundle_path(path)
    }
}

fn check_digest(digest: &str) -> Result<(), String> {
    if digest.len() == 64 && digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(format!("`{}` is not a SHA-256 in lowercase hex", digest.escape_debug()))
    }
}

text!(
    /// What an app's tool names start with: lowercase letters and digits
    /// only, such as `notes`.
    ShortName,
    "An app's short name, which its tool names start with: lowercase letters and digits only",
    @pattern "^[a-z0-9]{1,32}$",
    check_short_name
);

text!(
    /// An action's ID: its group's prefix and its name, such as
    /// `note.set-pinned`.
    ActionId,
    "An action's ID: its group and its name in kebab case, such as note.set-pinned",
    @pattern "^[a-z][a-z0-9-]*\\.[a-z][a-z0-9-]*$",
    check_action_id
);

text!(
    /// An action's name for MCP, without the app's prefix, which actionsd
    /// puts before it: `note_set_pinned`.
    ToolName,
    "An action's name for MCP without the app's prefix, such as note_set_pinned",
    @pattern "^[a-z0-9_]+$",
    check_tool_name
);

text!(
    /// What an app offers, in its own words, on the card that asks the
    /// person to grant it.
    AppDescription,
    "What the app offers, in its own words: one line, at most 500 characters",
    |text| check_description(text, APP_DESCRIPTION_MAX)
);

text!(
    /// What an action or a skill does, in English, for a client's model.
    Description,
    "What it does, in English: one line, at most 1000 characters",
    |text| check_description(text, DESCRIPTION_MAX)
);

text!(
    /// The ID of the Fluent message that holds an action's label.
    MessageId,
    "The ID of the Fluent message that holds its label",
    @pattern "^[A-Za-z][A-Za-z0-9_-]*$",
    check_message_id
);

text!(
    /// An identifier of what an action's work relies on, one of
    /// [`SENDING`] or [`ALWAYS_ASKED`].
    Identifier,
    "What its work relies on, such as network.outbound",
    check_identifier
);

text!(
    /// The origin of a site whose pages may send a command.
    Origin,
    "A site's origin, such as https://learn.example.org",
    @pattern "^https://[a-z0-9.-]+(:[1-9][0-9]*)?$",
    check_origin
);

text!(
    /// A skill's name, which is its folder's.
    SkillName,
    "A skill's name, which is its folder's: the app's short name, - and words joined by -",
    @pattern "^[a-z][a-z0-9-]{0,63}$",
    check_skill_name
);

text!(
    /// A file of a skill, by its path in the skill's folder.
    SkillPath,
    "A file of the skill, by its path in the skill's folder, such as SKILL.md",
    check_skill_path
);

text!(
    /// The SHA-256 of a file, in lowercase hex.
    Digest,
    "The SHA-256 of the file, in lowercase hex",
    @pattern "^[0-9a-f]{64}$",
    check_digest
);

words!(
    /// A kind of app, by which a client asks for one it cannot name.
    AppKind,
    "kinds",
    [
        /// Mail.
        Mail = "mail",
        /// Notes.
        Notes = "notes",
        /// Calendars.
        Calendar = "calendar",
        /// People and how to reach them.
        Contacts = "contacts",
        /// Photos.
        Photos = "photos",
        /// Music.
        Music = "music",
        /// Films and other video.
        Video = "video",
        /// Files and folders.
        Files = "files",
        /// The web.
        Browser = "browser",
        /// Messages.
        Chat = "chat",
        /// Things to do.
        Tasks = "tasks",
        /// Texts, sheets and slides.
        Documents = "documents",
        /// Maps.
        Maps = "maps",
        /// The computer's settings.
        Settings = "settings",
    ]
);

words!(
    /// What an action is.
    ActionKind,
    "kind",
    [
        /// A command, which may change something.
        Command = "command",
        /// A query, which reads.
        Query = "query",
        /// A prompt, which a person picks in their client.
        Prompt = "prompt",
    ]
);

words!(
    /// What runs an action.
    ActionOwner,
    "owner",
    [
        /// A model, which a client reaches with no window open.
        Model = "model",
        /// A component, reached in a window.
        Component = "component",
        /// A document type, reached through an open document.
        Document = "document",
    ]
);

words!(
    /// What a client's call can do, in the order of how much: the card
    /// that asks the person follows it.
    Risk,
    "risk",
    [
        /// It reads what the app offers any client it was granted to.
        Read = "read",
        /// It changes only what a window shows.
        View = "view",
        /// It reads the person's own content, which they are asked about.
        Sensitive = "sensitive",
        /// It changes something, or could carry a client's text out.
        Change = "change",
        /// The app itself asks about it.
        Confirm = "confirm",
        /// It loses something for good.
        Destructive = "destructive",
    ]
);

impl Risk {
    /// The stricter of the two.
    #[must_use]
    pub fn at_least(self, other: Risk) -> Risk {
        if other as u8 > self as u8 { other } else { self }
    }
}

/// What a client's call of an action costs the person: which card there is,
/// and whether they may choose not to see it again (actionsd(8)). It is
/// found from the marks that an action has ([`Action::class`]), and no
/// manifest writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// It shows, or tells nothing of the person: no card once the app is
    /// granted.
    Looks,
    /// It reads what is the person's own: a card each time, which they may
    /// choose not to see again.
    Reads,
    /// It changes something: the same.
    Changes,
    /// A card each time, whatever the person would choose.
    AlwaysAsked,
    /// No client learns that it exists.
    NeverOffered,
}

/// A manifest's `actions`: what a bundle offers AI clients, and which of
/// its programs are clients themselves.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Actions {
    /// What the app offers, in its own words, for the card that asks the
    /// person to grant it.
    #[serde(default)]
    pub description: Option<AppDescription>,
    /// What kinds of app it is, by which a client may ask for one.
    #[serde(default)]
    pub kinds: Vec<AppKind>,
    /// The programs of the bundle that act as AI clients. A declared
    /// client vouches for what it runs as itself: one that runs code from
    /// others starts `actions mcp --as-plugin NAME` for it.
    #[serde(default)]
    pub client: Vec<Name>,
    /// Whether the app can send data out of itself.
    #[serde(default)]
    pub sends_out: bool,
    /// The names in the schemas' `$defs` that are the app's IDs.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Each command, query and prompt that is neither internal nor
    /// private.
    #[serde(default)]
    pub list: Vec<Action>,
    /// The skills in the bundle's `skills` folder.
    #[serde(default)]
    pub skills: Vec<Skill>,
}

/// A command, a query or a prompt an app offers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// Its ID, which names it in key bindings, scripts and tests too.
    pub id: ActionId,
    /// What it is.
    pub kind: ActionKind,
    /// What runs it.
    pub owner: ActionOwner,
    /// Its name for MCP without the app's prefix: [`tool_name`] of its ID.
    pub name: ToolName,
    /// What it does, in English.
    #[serde(default)]
    pub description: Option<Description>,
    /// The Fluent message of its label, in the bundle's own messages, or
    /// DukUI's for a standard command (`dukui-standard-`).
    pub label: MessageId,
    /// The name of its icon in the system's set.
    #[serde(default)]
    pub icon: Option<Name>,
    /// The JSON Schema of its arguments.
    pub input_schema: ValueSchema,
    /// The JSON Schema of its answer, which a prompt has none of.
    #[serde(default)]
    pub output_schema: Option<ValueSchema>,
    /// Whether its answer is no object, and so is in the property
    /// [`VALUE`] of the one `output_schema` has.
    #[serde(default)]
    pub output_wrapped: bool,
    /// What a call of it can do.
    pub risk: Risk,
    /// Whether scripts and clients may call it; one they may not is here so
    /// that the person can see it.
    pub scriptable: bool,
    /// Whether every client's call is asked about, on a card that cannot be
    /// relaxed.
    #[serde(default)]
    pub always_ask: bool,
    /// Whether a call waits for the tasks the command starts.
    #[serde(default)]
    pub long: bool,
    /// Whether its work never sends data out, which DukUI holds it to.
    #[serde(default)]
    pub local: bool,
    /// Whether running it twice leaves what running it once does.
    #[serde(default)]
    pub idempotent: bool,
    /// What its work relies on.
    #[serde(default)]
    pub uses: Vec<Identifier>,
    /// The query that lists what an argument may be now, by the argument.
    #[serde(default)]
    pub choices: Map<String, ActionId>,
    /// The sites whose pages may send it, for a command a page may send.
    #[serde(default)]
    pub bridge: Option<Vec<Origin>>,
}

/// A skill the bundle ships: a folder of `skills` with a `SKILL.md`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Skill {
    /// Its folder's name, which starts with the app's short name and `-`.
    pub name: SkillName,
    /// What it is for, as its `SKILL.md` says.
    pub description: Description,
    /// Its files.
    pub files: Vec<SkillFile>,
}

/// A file of a skill.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SkillFile {
    /// Its path in the skill's folder.
    pub path: SkillPath,
    /// Its SHA-256.
    pub sha256: Digest,
    /// Its size in bytes.
    pub size: u64,
}

impl Skill {
    /// The path in the bundle of `file`, one of its files.
    #[must_use]
    pub fn path_of(&self, file: &SkillFile) -> String {
        format!("{SKILLS}/{}/{}", self.name, file.path)
    }
}

/// The name for MCP of the action `id` of the app whose short name is
/// `short`, without the prefix actionsd puts before it: `.` and `-` turn
/// into `_`, and a group named as the app is left out, so that Viewer's
/// `viewer.find-duplicates` is `viewer_find_duplicates` and not
/// `viewer_viewer_find_duplicates`.
#[must_use]
pub fn tool_name(short: &str, id: &str) -> String {
    let named = id.strip_prefix(short).and_then(|rest| rest.strip_prefix('.')).unwrap_or(id);
    named.replace(['.', '-'], "_")
}

/// A clash of the names of two actions, by their places in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameClash {
    /// Both have the same name.
    Same(usize, usize),
    /// The first one's name is the app's short name, `_` and the second
    /// one's, so that a client that names the first could mean either.
    TwoWays(usize, usize),
}

/// The clashes among `names`, the names for MCP of the actions of the app
/// whose short name is `short`.
#[must_use]
pub fn name_clashes(short: &str, names: &[&str]) -> Vec<NameClash> {
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut clashes = Vec::new();
    for (i, name) in names.iter().enumerate() {
        if let Some(earlier) = places.insert(name, i) {
            clashes.push(NameClash::Same(earlier, i));
        }
    }
    for (name, i) in &places {
        let rest = name.strip_prefix(short).and_then(|rest| rest.strip_prefix('_'));
        if let Some(other) = rest.and_then(|rest| places.get(rest)) {
            clashes.push(NameClash::TwoWays(*i, *other));
        }
    }
    clashes
}

impl Manifest {
    /// What the app's tool names start with: its `short_name`, or else the
    /// last part of its ID when that is letters and digits alone.
    #[must_use]
    pub fn short_name(&self) -> Option<&str> {
        match &self.short_name {
            Some(given) => Some(&given.0),
            None => self.id.0.rsplit('.').next().filter(|last| check_short_name(last).is_ok()),
        }
    }

    /// Whether something besides its actions lets the app send data out: a
    /// permission, a command that runs outside its sandbox, or a socket of
    /// another bundle. An action adds to that what its `uses` names
    /// (`sends_out`).
    #[must_use]
    pub fn may_send(&self) -> bool {
        // Another bundle's service may have the network, and sends what
        // it is handed.
        let of_another =
            |used: &SocketRef| used.0.split_once('/').is_none_or(|(bundle, _)| bundle != self.id.0);
        self.permissions.iter().any(|(name, _)| permission_sends(name))
            || self.commands.iter().any(|command| command.runs_with == RunsWith::YourAccess)
            || self.uses.iter().filter_map(|used| used.socket.as_ref()).any(of_another)
    }
}

impl Action {
    /// Its risk for a reader that does not take the app's word that it is
    /// `local`: a `change` when only that word makes it less, and else
    /// [`risk`](Action::risk). actionsd takes the word of the sealed
    /// image and of the Dukovo catalog alone (ADR 1044). `actions` is the
    /// section it is in.
    #[must_use]
    pub fn risk_unless_vouched(&self, actions: &Actions) -> Risk {
        let below = self.risk.at_least(Risk::Change) != self.risk;
        let carries_out = self.sends_what_it_takes(actions, &actions.id_types())
            || self.opens_a_link_from_a_view();
        if self.local && below && carries_out { Risk::Change } else { self.risk }
    }

    /// The class of its calls, as the app says it.
    #[must_use]
    pub fn class(&self) -> Class {
        self.class_at(self.risk)
    }

    /// The class of a call that can do `risk`, for a reader that counts it
    /// as more than the manifest says.
    #[must_use]
    pub fn class_at(&self, risk: Risk) -> Class {
        if !self.scriptable {
            return Class::NeverOffered;
        }
        if self.always_ask || self.uses_any(&ALWAYS_ASKED) {
            return Class::AlwaysAsked;
        }
        match risk {
            Risk::Read | Risk::View => Class::Looks,
            Risk::Sensitive => Class::Reads,
            Risk::Change => Class::Changes,
            Risk::Confirm | Risk::Destructive => Class::AlwaysAsked,
        }
    }

    /// Whether its answer has texts that somebody else wrote ([`QUOTED`]),
    /// which reach a client's model apart from the rest.
    #[must_use]
    pub fn quotes(&self) -> bool {
        self.output_schema.as_ref().is_some_and(ValueSchema::quotes)
    }

    /// Whether what a client puts in its arguments could leave the app,
    /// were its work not `local`.
    fn sends_what_it_takes(&self, actions: &Actions, ids: &BTreeSet<&str>) -> bool {
        actions.sends_out && self.kind != ActionKind::Prompt && self.input_schema.carries_data(ids)
    }

    /// Whether it is `view` and takes a link, which opening sends out.
    fn opens_a_link_from_a_view(&self) -> bool {
        self.risk == Risk::View && self.input_schema.takes_link()
    }

    /// Whether its `uses` names one of `identifiers`.
    fn uses_any(&self, identifiers: &[&str]) -> bool {
        self.uses.iter().any(|used| identifiers.contains(&used.0.as_str()))
    }

    /// Whether what it names lets the app send data out: any identifier
    /// that needs a permission to send, and for one a client may call, a
    /// link, which needs none.
    fn sends(&self) -> bool {
        self.uses_any(&SENDING)
            && (self.scriptable || self.uses.iter().any(|used| used.0 != "link.open"))
    }
}

/// Where a problem of a section is said: the steps from the section to the
/// field, and what is wrong.
type Fail<'a> = dyn FnMut(&[Step<'_>], String) + 'a;

impl Actions {
    fn id_types(&self) -> BTreeSet<&str> {
        self.ids.iter().map(String::as_str).collect()
    }

    /// The checks of the whole section, for the manifest it is of: each
    /// problem, with the path of the field it is about.
    pub(super) fn problems(&self, manifest: &Manifest, said: &mut dyn FnMut(&[Step<'_>], String)) {
        let mut count = 0;
        let mut fail = |path: &[Step<'_>], message: String| {
            count += 1;
            if count <= PROBLEMS_MAX {
                let mut whole = Vec::from([Key("actions")]);
                whole.extend_from_slice(path);
                said(&whole, message);
            }
        };
        self.check_client(manifest, &mut fail);
        self.check_ids(&mut fail);
        if !self.sends_out && (manifest.may_send() || self.list.iter().any(Action::sends)) {
            fail(
                &[Key("sends_out")],
                "sends_out is false, but the bundle's permissions or its actions' uses let it \
                 send data out: make it true"
                    .into(),
            );
        }
        for (i, kind) in self.kinds.iter().enumerate() {
            if self.kinds[..i].contains(kind) {
                fail(&[Key("kinds"), Index(i)], format!("kinds names {kind} twice"));
            }
        }
        if self.list.is_empty() && self.skills.is_empty() {
            return;
        }
        let Some(short) = manifest.short_name() else {
            fail(
                &[],
                format!(
                    "the last part of {} is not letters and digits alone, which the names of \
                     its actions start with: add \"short_name\"",
                    manifest.id
                ),
            );
            return;
        };
        self.check_names(short, &mut fail);
        let ids = self.id_types();
        let queries: BTreeSet<&str> = self
            .list
            .iter()
            .filter(|action| action.kind == ActionKind::Query)
            .map(|action| action.id.0.as_str())
            .collect();
        for (i, action) in self.list.iter().enumerate() {
            action.problems(self, &ids, &queries, &mut |path, message| {
                let mut whole = Vec::from([Key("list"), Index(i)]);
                whole.extend_from_slice(path);
                fail(&whole, format!("{}: {message}", action.id));
            });
        }
        self.check_skills(short, &mut fail);
    }

    fn check_client(&self, manifest: &Manifest, fail: &mut Fail<'_>) {
        // Each name is compared with all before it, so a list longer than
        // any that fits is not read.
        let programs = manifest.programs.len();
        if self.client.len() > programs {
            let names = self.client.len();
            fail(
                &[Key("client")],
                format!("client has {names} names, more than the {programs} of programs"),
            );
            return;
        }
        for (i, program) in self.client.iter().enumerate() {
            if manifest.programs.get(program).is_none() {
                fail(
                    &[Key("client"), Index(i)],
                    format!("client names {program}, which programs does not name"),
                );
            }
            if self.client[..i].contains(program) {
                fail(&[Key("client"), Index(i)], format!("client names {program} twice"));
            }
        }
    }

    /// Checks that each name of `ids` is a type's, and is an ID's in every
    /// schema that has it: an integer. A text passed off as an ID would be
    /// one a client may fill without the person seeing it.
    fn check_ids(&self, fail: &mut Fail<'_>) {
        for (i, id) in self.ids.iter().enumerate() {
            if !is_kebab(id) {
                fail(&[Key("ids"), Index(i)], format!("`{id}` is not a type's name"));
            }
        }
        let ids: BTreeSet<&str> = self.ids.iter().map(String::as_str).collect();
        for (i, action) in self.list.iter().enumerate() {
            let schemas = [("input_schema", Some(&action.input_schema))]
                .into_iter()
                .chain([("output_schema", action.output_schema.as_ref())]);
            for (field, schema) in schemas.filter_map(|(f, s)| Some((f, s?))) {
                if let Some(name) = schema.id_that_is_no_integer(&ids) {
                    fail(
                        &[Key("list"), Index(i), Key(field)],
                        format!("{}: ids names {name}, which here is no integer", action.id),
                    );
                }
            }
        }
    }

    fn check_names(&self, short: &str, fail: &mut Fail<'_>) {
        let mut seen = BTreeSet::new();
        for (i, action) in self.list.iter().enumerate() {
            let at = [Key("list"), Index(i), Key("name")];
            let id = &action.id;
            if !seen.insert(id.0.as_str()) {
                fail(&[Key("list"), Index(i)], format!("{id} is in the list twice"));
            }
            let name = tool_name(short, &id.0);
            if action.name.0 != name {
                fail(&at, format!("the name of {id} is {name}, not {}", action.name));
            }
            let whole = format!("{short}_{name}");
            if OWN_TOOLS.contains(&whole.as_str()) {
                fail(&at, format!("{whole} is the name of a tool of actionsd's own"));
            }
            let length = whole.len();
            if length > TOOL_NAME_MAX {
                fail(
                    &at,
                    format!("{whole} has {length} characters, and at most {TOOL_NAME_MAX} fit"),
                );
            }
        }
        let names: Vec<&str> = self.list.iter().map(|action| action.name.0.as_str()).collect();
        for clash in name_clashes(short, &names) {
            let id = |i: usize| self.list.get(i).map_or_default(|a| a.id.to_string());
            let (at, message) = match clash {
                NameClash::Same(a, b) if id(a) == id(b) => continue,
                NameClash::Same(a, b) => {
                    (b, format!("{} and {} have the same name for MCP", id(a), id(b)))
                }
                NameClash::TwoWays(a, b) => (
                    a,
                    format!(
                        "the name of {} is {short}_ and the name of {}, so a client's call could \
                         mean either",
                        id(a),
                        id(b)
                    ),
                ),
            };
            fail(&[Key("list"), Index(at), Key("name")], message);
        }
    }

    fn check_skills(&self, short: &str, fail: &mut Fail<'_>) {
        let mut all = 0_u64;
        for (i, skill) in self.skills.iter().enumerate() {
            let name = &skill.name;
            let at = [Key("skills"), Index(i)];
            if self.skills[..i].iter().any(|other| other.name == *name) {
                fail(&at, format!("skill {name} is in the list twice"));
            }
            if !name.0.strip_prefix(short).is_some_and(|rest| rest.starts_with('-')) {
                fail(&at, format!("skill {name} does not start with {short}-, the app's name"));
            }
            if !skill.files.iter().any(|file| file.path.0 == SKILL_FILE) {
                fail(&at, format!("skill {name} has no {SKILL_FILE}"));
            }
            if skill.files.len() > SKILL_FILES_MAX {
                fail(&at, format!("skill {name} has more than {SKILL_FILES_MAX} files"));
            }
            let paths: BTreeSet<&str> = skill.files.iter().map(|f| f.path.0.as_str()).collect();
            if paths.len() < skill.files.len() {
                fail(&at, format!("skill {name} names a file twice"));
            }
            let bytes = skill.files.iter().fold(0_u64, |sum, f| sum.saturating_add(f.size));
            if bytes > SKILL_BYTES_MAX {
                fail(&at, format!("skill {name} has {bytes} bytes, more than {SKILL_BYTES_MAX}"));
            }
            all = all.saturating_add(bytes);
        }
        if all > SKILLS_BYTES_MAX {
            fail(
                &[Key("skills")],
                format!("the skills have {all} bytes together, more than {SKILLS_BYTES_MAX}"),
            );
        }
    }
}

impl Action {
    fn problems(
        &self,
        actions: &Actions,
        ids: &BTreeSet<&str>,
        queries: &BTreeSet<&str>,
        fail: &mut Fail<'_>,
    ) {
        self.check_kind(fail);
        self.check_risk(actions, ids, fail);
        self.check_offer(fail);
        let arguments = self.input_schema.properties();
        for (argument, query) in self.choices.iter() {
            if !arguments.contains(&argument.as_str()) {
                fail(
                    &[Key("choices")],
                    format!("choices names {argument}, which it does not take"),
                );
            }
            if !queries.contains(query.0.as_str()) {
                fail(
                    &[Key("choices")],
                    format!("choices names {query}, which is no query of the list"),
                );
            }
        }
        if self.bridge.is_some() && (self.kind != ActionKind::Command || !self.scriptable) {
            fail(&[Key("bridge")], "a page may send only a command that clients may call".into());
        }
    }

    /// What its kind and its owner ask of the other fields.
    fn check_kind(&self, fail: &mut Fail<'_>) {
        let (fits, risks) = match self.kind {
            ActionKind::Command => (
                matches!(self.risk, Risk::View | Risk::Change | Risk::Confirm | Risk::Destructive),
                "view, change, confirm or destructive",
            ),
            ActionKind::Query => (
                matches!(self.risk, Risk::Read | Risk::Sensitive | Risk::Change),
                "read, sensitive or change",
            ),
            ActionKind::Prompt => (self.risk == Risk::Read, "read"),
        };
        if !fits {
            fail(
                &[Key("risk")],
                format!("the risk of a {} is {risks}, not {}", self.kind, self.risk),
            );
        }
        if self.output_schema.is_some() == (self.kind == ActionKind::Prompt) {
            fail(
                &[Key("output_schema")],
                "a command and a query have an output_schema, and a prompt has none".into(),
            );
        }
        let wraps = |schema: &ValueSchema| {
            schema.properties() == [VALUE]
                && schema.json().get("required").is_some_and(|names| names[0] == VALUE)
        };
        if self.output_wrapped && !self.output_schema.as_ref().is_some_and(wraps) {
            fail(
                &[Key("output_wrapped")],
                "output_wrapped is true, so output_schema has one property, value, and requires \
                 it"
                .into(),
            );
        }
        if self.owner == ActionOwner::Document {
            let sensitive = self.kind != ActionKind::Query || self.risk != Risk::Read;
            if self.kind == ActionKind::Command
                || !sensitive
                || !self.input_schema.properties().contains(&"document")
            {
                fail(
                    &[Key("owner")],
                    "a document has queries and prompts alone, each with a document argument, \
                     and each of its queries is sensitive"
                        .into(),
                );
            }
        }
        if let Err(why) = self.input_schema.check_root(true) {
            fail(&[Key("input_schema")], why);
        }
        if let Some(Err(why)) = self.output_schema.as_ref().map(|s| s.check_root(false)) {
            fail(&[Key("output_schema")], why);
        }
    }

    /// Whether it offers a command that no client may send, or marks one
    /// that loses work as less.
    fn check_offer(&self, fail: &mut Fail<'_>) {
        if self.kind != ActionKind::Command {
            return;
        }
        if self.scriptable && self.input_schema.takes_the_persons() {
            fail(
                &[Key("scriptable")],
                "it takes what only the person can give, so scriptable is false".into(),
            );
        }
        let Some(standard) = self.label.0.strip_prefix(STANDARD_LABEL) else { return };
        if self.scriptable && !client_may_send_standard(standard) {
            fail(
                &[Key("scriptable")],
                "its label is that of a standard command that is the person's alone, so \
                 scriptable is false"
                    .into(),
            );
        }
        if standard == "file-revert" && self.risk != Risk::Destructive {
            fail(
                &[Key("risk")],
                format!("Revert loses unsaved work, so its risk is destructive, not {}", self.risk),
            );
        }
    }

    /// Whether its marks say less than its own `uses` and arguments do.
    fn check_risk(&self, actions: &Actions, ids: &BTreeSet<&str>, fail: &mut Fail<'_>) {
        if !self.always_ask && self.uses_any(&ALWAYS_ASKED) {
            fail(
                &[Key("always_ask")],
                "its uses names what is always asked about, so always_ask is true".into(),
            );
        }
        if self.local && self.uses_any(&SENDING) {
            fail(&[Key("local")], "it is local, but its uses names what sends data out".into());
        }
        if self.risk == Risk::View && self.uses_any(&SENDING) {
            fail(
                &[Key("risk")],
                "its uses names what sends data out, so its risk is change, not view".into(),
            );
        }
        if !self.local && self.opens_a_link_from_a_view() {
            fail(
                &[Key("risk")],
                "it takes a link, and opening one sends data out, so its risk is change unless \
                 it is local"
                    .into(),
            );
        }
        if !self.local
            && self.risk.at_least(Risk::Change) != self.risk
            && self.sends_what_it_takes(actions, ids)
        {
            fail(
                &[Key("risk")],
                format!(
                    "it takes data from a client, and the app can send data out, so its risk is \
                     change, not {}, unless it is local",
                    self.risk
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests;
