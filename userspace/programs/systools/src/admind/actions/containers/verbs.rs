// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Containers page reads and changes: one [`Verb`] for each
//! command of containers(1), which [`Mine`](super::Mine) and
//! [`Machine`](super::Machine) make the person's action and the machine's.
//!
//! A name is checked as `containers` checks it, and a request to run a
//! container is read as `containers run` reads it, so that a wrong one is
//! refused under its field before anything runs. The rules that need the
//! caller or the machine, such as which folders a container may be given,
//! are the command's own.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Id, Kind, Names, Verb, names};
use crate::admind::actions::containers::NAME_PATTERN;
use crate::admind::actions::secret::{SHOWN, Secret};
use crate::admind::actions::{Ansible, Args, Bad, DOCUMENT_MAX, Examples, Field, Nothing, Undo};
use crate::containers::cli::{LINES_MAX, TERM_MAX};
use crate::containers::rules::{NAME_MAX, PATH_MAX, REFERENCE_MAX, check_image, is_image_id};
use crate::containers::{rules, spec};

/// What an image's ID matches, as `containers` checks it.
const ID_PATTERN: &str = "^[0-9a-f]{12,64}$";

/// What an image's full name is made of; [`check_image`] knows its form.
const IMAGE_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9._:/@-]*$";

/// What a search looks for: a part of an image's name.
const TERM_PATTERN: &str = "^[A-Za-z0-9][A-Za-z0-9._:/-]*$";

/// What a file's name or path matches: one line with no NUL.
const FILE_PATTERN: &str = "^[^\n\r\0]*$";

/// The fewest and most characters of an image's ID.
const ID_MIN: usize = 12;
const ID_MAX: usize = 64;

/// The container most examples name.
const WEB: &str = "web";

/// The image the examples name by its ID.
const IMAGE_ID: &str = "0123456789ab";

/// `parts` as a command's words.
fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

/// `parts` as a command's words, and each of `flags` that is asked for.
fn flagged(parts: &[&str], flags: &[(&str, Option<bool>)]) -> Vec<String> {
    let mut words = words(parts);
    words.extend(
        flags.iter().filter(|(_, on)| *on == Some(true)).map(|(flag, _)| (*flag).to_string()),
    );
    words
}

/// The field `field`, which names a `what` for `about`.
const fn name_field(field: &'static str, about: &'static str) -> Field {
    Field::text(field, about, 1, NAME_MAX, Some(NAME_PATTERN))
}

/// The field of the container something is done to.
const CONTAINER: Field = name_field("name", "The container's name.");

/// The field of an image's ID.
const IMAGE: Field = Field::text(
    "id",
    "The image's ID: its first 12 hex digits, or more.",
    ID_MIN,
    ID_MAX,
    Some(ID_PATTERN),
);

/// The field of whether connections come along.
const TCP: Field =
    Field::flag("tcp_established", "Whether its open connections come along.").optional();

/// Checks that `name`, in `field`, can name a `what`.
fn check_name(field: &'static str, what: &str, name: &str) -> Result<(), Bad> {
    rules::check_name(what, name).map_err(|_| Bad {
        field,
        why: format!(
            "The name of a {what} has 1 to {NAME_MAX} letters, digits, dots, hyphens and \
             underscores, and starts with a letter or a digit. Nothing was done."
        ),
    })
}

/// Checks that `id` can be an image's ID.
fn check_id(id: &str) -> Result<(), Bad> {
    if is_image_id(id) {
        return Ok(());
    }
    Err(Bad {
        field: "id",
        why: "An image's ID is 12 to 64 hex digits in small letters. Nothing was done.".into(),
    })
}

/// Declares arguments that are one name.
macro_rules! one_name {
    ($(#[$doc:meta])* $args:ident, $field:ident, $what:literal, $about:expr) => {
        $(#[$doc])*
        #[derive(Debug, Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct $args {
            /// Its name.
            pub $field: String,
        }

        impl Args for $args {
            const FIELDS: &'static [Field] = &[name_field(stringify!($field), $about)];

            fn check(&self) -> Result<(), Bad> {
                check_name(stringify!($field), $what, &self.$field)
            }
        }
    };
}

one_name! {
    /// A container.
    Named, name, "container", "The container's name."
}

one_name! {
    /// A Compose project.
    Project, project, "project", "The Compose project's name."
}

one_name! {
    /// A network.
    Network, network, "network", "The network's name."
}

one_name! {
    /// A volume.
    Volume, volume, "volume", "The volume's name."
}

one_name! {
    /// A secret of Podman's.
    PodmanSecret, secret, "secret", "The secret's name."
}

/// A container, and how much of its log.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Logged {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
}

impl Args for Logged {
    const FIELDS: &'static [Field] = &[
        CONTAINER,
        Field::number("lines", "How many of the last lines, 200 if not said.", 0, LINES_MAX as i64)
            .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)?;
        if self.lines.is_some_and(|lines| lines > LINES_MAX) {
            let why = format!("A log is read at most {LINES_MAX} lines back.");
            return Err(Bad { field: "lines", why });
        }
        Ok(())
    }
}

/// A container to remove, and what goes with it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Removed {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volumes: Option<bool>,
}

impl Args for Removed {
    const FIELDS: &'static [Field] = &[
        CONTAINER,
        Field::flag("force", "Whether it is stopped first if it runs.").optional(),
        Field::flag("volumes", "Whether its volumes without a name go too, with their data.")
            .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)
    }
}

/// A container and its new name.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Renamed {
    pub name: String,
    pub new: String,
}

impl Args for Renamed {
    const FIELDS: &'static [Field] =
        &[CONTAINER, name_field("new", "Its new name, which no container has.")];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)?;
        check_name("new", "container", &self.new)
    }
}

/// A container and a network.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Joined {
    pub name: String,
    pub network: String,
}

impl Args for Joined {
    const FIELDS: &'static [Field] = &[CONTAINER, name_field("network", "The network's name.")];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)?;
        check_name("network", "network", &self.network)
    }
}

/// A container to checkpoint, and how.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leave_running: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_established: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_file: Option<bool>,
}

impl Args for Saved {
    const FIELDS: &'static [Field] = &[
        CONTAINER,
        Field::flag("leave_running", "Whether it goes on running after.").optional(),
        TCP,
        Field::flag(
            "to_file",
            "Whether the checkpoint is a file in the checkpoints folder, which holds the \
             container's memory with any passwords in it.",
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)
    }
}

/// A container to restore from its last checkpoint.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Restored {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_established: Option<bool>,
}

impl Args for Restored {
    const FIELDS: &'static [Field] = &[CONTAINER, TCP];

    fn check(&self) -> Result<(), Bad> {
        check_name("name", "container", &self.name)
    }
}

/// A checkpoint file to restore a container from.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RestoredFile {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_established: Option<bool>,
}

impl Args for RestoredFile {
    const FIELDS: &'static [Field] = &[
        Field::text(
            "file",
            "The file, by its name in the checkpoints folder.",
            1,
            PATH_MAX,
            Some(FILE_PATTERN),
        ),
        name_field("name", "The container's name, its old one if not said.").optional(),
        TCP,
    ];

    fn check(&self) -> Result<(), Bad> {
        let one_line = !self.file.contains(['\n', '\r', '\0']);
        if self.file.is_empty() || self.file.chars().count() > PATH_MAX || !one_line {
            let why = "Name a file of the checkpoints folder. Nothing was restored.".into();
            return Err(Bad { field: "file", why });
        }
        self.name.as_deref().map_or(Ok(()), |name| check_name("name", "container", name))
    }
}

/// An image, by its ID.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub id: String,
}

impl Args for Image {
    const FIELDS: &'static [Field] = &[IMAGE];

    fn check(&self) -> Result<(), Bad> {
        check_id(&self.id)
    }
}

/// An image to remove.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RemovedImage {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

impl Args for RemovedImage {
    const FIELDS: &'static [Field] = &[
        IMAGE,
        Field::flag("force", "Whether the containers made from it go too, running or not.")
            .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_id(&self.id)
    }
}

/// Which unused images to remove.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pruned {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
}

impl Args for Pruned {
    const FIELDS: &'static [Field] = &[Field::flag(
        "all",
        "Whether every image no container uses goes, and not only those without a name.",
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        Ok(())
    }
}

/// An image to fetch.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pulled {
    pub image: String,
}

impl Args for Pulled {
    const FIELDS: &'static [Field] = &[Field::text(
        "image",
        "The image's full name, with its registry: docker.io/library/nginx:1.29.3.",
        1,
        REFERENCE_MAX,
        Some(IMAGE_PATTERN),
    )];

    fn check(&self) -> Result<(), Bad> {
        check_image(&self.image, false)
            .map_err(|refused| Bad { field: "image", why: refused.message })
    }
}

/// What to look for in the registries.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sought {
    pub term: String,
}

impl Args for Sought {
    const FIELDS: &'static [Field] = &[Field::text(
        "term",
        "A part of the image's name, with its registry first to look in that one alone.",
        1,
        TERM_MAX,
        Some(TERM_PATTERN),
    )];

    fn check(&self) -> Result<(), Bad> {
        let mut chars = self.term.chars();
        let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
        let rest = chars.all(|c| c.is_ascii_alphanumeric() || "._:/-".contains(c));
        if first && rest && self.term.len() <= TERM_MAX {
            return Ok(());
        }
        Err(Bad {
            field: "term",
            why: "Search for one word of letters, digits, dots, colons, slashes, hyphens and \
                  underscores, which starts with a letter or a digit."
                .into(),
        })
    }
}

/// The field of a request that `containers` reads as one argument of JSON.
const fn spec_field(about: &'static str) -> Field {
    Field::text("spec", about, 2, spec::SPEC_MAX, None)
}

/// A container to run: the request `containers run --spec` takes, and the
/// values of the variables its `secret_names` names.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub spec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Secret>,
}

impl Asked {
    /// The secrets by their names, or None when none are given or they are
    /// not an object of texts. What does not read is not said, as it may
    /// hold a secret.
    fn secrets(&self) -> Option<BTreeMap<String, Secret>> {
        serde_json::from_slice(self.secrets.as_ref()?.bytes()).ok()
    }
}

impl Args for Asked {
    const FIELDS: &'static [Field] = &[
        spec_field("The request, as JSON: see containers(1), RUNNING A CONTAINER."),
        Field::secret_document(
            "secrets",
            "The values of the spec's secret_names, as a JSON object of each name and its value.",
            DOCUMENT_MAX,
        )
        .optional(),
    ];

    fn check(&self) -> Result<(), Bad> {
        let spec = spec::parse(&self.spec)
            .and_then(|spec| spec::check_alone(&spec).map(|()| spec))
            .map_err(|refused| Bad { field: "spec", why: refused.message })?;
        // The command is shown with `(secret)` in place of what is given.
        if self.secrets.as_ref().is_some_and(|secrets| secrets.bytes() == SHOWN.as_bytes()) {
            return Ok(());
        }
        let bad = |why: &str| Err(Bad { field: "secrets", why: format!("{why} Nothing was run.") });
        let given = match (&self.secrets, self.secrets()) {
            (Some(_), None) => {
                return bad("The secrets are a JSON object of each name and its value, as text.");
            }
            (_, given) => given.unwrap_or_default(),
        };
        let named: BTreeSet<&String> = spec.secret_names.iter().collect();
        if named != given.keys().collect() {
            return bad("Give a value for each of the spec's secret_names, and for no other.");
        }
        if given.values().any(|value| value.bytes().contains(&0)) {
            return bad("A secret's value has no NUL in it.");
        }
        Ok(())
    }
}

/// A network to make: the request `containers network create --spec` takes.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub spec: String,
}

impl Args for Made {
    const FIELDS: &'static [Field] =
        &[spec_field("The request, as JSON: see containers(1), NETWORKS.")];

    fn check(&self) -> Result<(), Bad> {
        // Whether the kind of network is for root alone is the command's
        // to say, which runs as the person or as root.
        crate::containers::resources::read_network_spec(&self.spec)
            .map(drop)
            .map_err(|refused| Bad { field: "spec", why: refused.message })
    }
}

/// Declares a [`Verb`]: `NAME(ARGS): KIND "verb" at "/address", "Title",
/// errors [...]`, the words after `containers`, then its examples.
/// `errors` are the IDs it can give besides those every command of
/// `containers` can.
macro_rules! verb {
    (
        $(#[$doc:meta])*
        $name:ident($args:ident): $kind:ident $verb:literal at $path:literal, $title:literal,
        errors [$($error:literal),*],
        words $words:expr,
        subject $subject:expr,
        good [$($good:expr),+], bad [$($bad:tt),*]
        $(, undo $undo:ident $undone:tt)?
        $(, { $($more:tt)* })?
    ) => {
        $(#[$doc])*
        pub struct $name;

        impl Verb for $name {
            const NAMES: Names = names!($verb, $path, $title);
            const KIND: Kind = Kind::$kind;
            const ERRORS: &'static [&'static str] =
                &["CTR-101", "CTR-102", "CTR-103", "CTR-113", "CTR-114", $($error),*];
            type Args = $args;

            fn words(args: &$args) -> Vec<String> {
                let words: fn(&$args) -> Vec<String> = $words;
                words(args)
            }

            fn subject(args: &$args) -> Option<String> {
                let subject: fn(&$args) -> Option<&str> = $subject;
                subject(args).map(String::from)
            }

            fn examples(_id: Id) -> Examples<$args> {
                let undo: &[Undo] =
                    &[$(Undo { action: _id(&$undo::NAMES), args: json!($undone) })?];
                Examples {
                    good: vec![$($good),+],
                    bad: vec![$(json!($bad)),*],
                    undo: undo.first().cloned(),
                }
            }

            $($($more)*)?
        }
    };
}

/// The container most examples name.
fn web() -> Named {
    Named { name: WEB.into() }
}

/// The subject of what is done to nothing by name.
const NO_ONE: fn(&Nothing) -> Option<&str> = |_| None;

verb! {
    /// `containers list`: every container.
    List(Nothing): Read "list" at "", "List the containers",
    errors [],
    words |_| words(&["list"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "all": true }]
}

verb! {
    /// `containers stats`: what the running containers use now.
    Stats(Nothing): Read "stats" at "/stats", "Show what containers use",
    errors [],
    words |_| words(&["stats"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "name": "web" }]
}

verb! {
    /// `containers inspect NAME`: one container.
    Inspect(Named): Read "inspect" at "/container/{name}", "Show a container",
    errors [],
    words |args| words(&["inspect", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "" }, { "name": "-web" }, { "name": "../web" }, {}]
}

verb! {
    /// `containers env NAME`: the values of a container's environment,
    /// which may hold passwords. So the answer is a secret's: to a `POST`,
    /// and never offered over MCP.
    Env(Named): Read "env" at "/container/{name}/env", "Show a container's environment",
    errors [],
    words |args| words(&["env", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "a b" }],
    { const SECRET_ANSWER: bool = true; }
}

verb! {
    /// `containers processes NAME`: what runs in a container.
    Processes(Named): Read "processes" at "/container/{name}/processes", "Show a container's processes",
    errors [],
    words |args| words(&["processes", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }]
}

verb! {
    /// `containers logs NAME`: the end of a container's log.
    Logs(Logged): Read "logs" at "/container/{name}/logs", "Show a container's log",
    errors [],
    words |args| {
        let mut words = words(&["logs", &args.name]);
        words.extend(args.lines.into_iter().flat_map(|n| ["--lines".into(), n.to_string()]));
        words
    },
    subject |args| Some(&args.name),
    good [Logged { name: WEB.into(), lines: None }, Logged { name: WEB.into(), lines: Some(50) }],
    bad [{ "name": "web", "lines": 5001 }, { "name": "web", "lines": -1 }, { "name": "-web" }]
}

verb! {
    /// `containers images`: the images that are here.
    Images(Nothing): Read "images" at "/images", "List the images",
    errors [],
    words |_| words(&["images"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "all": true }]
}

verb! {
    /// `containers image flaws ID --kept`: an image's known flaws, by the
    /// advisories the machine keeps, whatever their age, since a read may
    /// not wait for new ones: [`ImageCheck`] fetches them.
    ImageFlaws(Image): Read "image-flaws" at "/image/{id}/flaws", "Show an image's known flaws",
    errors [],
    words |args| words(&["image", "flaws", &args.id, "--kept"]),
    subject |args| Some(&args.id),
    good [Image { id: IMAGE_ID.into() }], bad [{ "id": "nginx" }, { "id": "0123456789AB" }]
}

verb! {
    /// `containers search TERM`: images in the registries.
    Search(Sought): Read "search" at "/search", "Search the registries for an image",
    errors [],
    words |args| words(&["search", &args.term]),
    subject |args| Some(&args.term),
    good [Sought { term: "docker.io/nginx".into() }],
    bad [{ "term": "" }, { "term": "--limit" }, { "term": "a b" }]
}

verb! {
    /// `containers networks`.
    Networks(Nothing): Read "networks" at "/networks", "List the networks",
    errors [],
    words |_| words(&["networks"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "name": "lan" }]
}

verb! {
    /// `containers volumes`.
    Volumes(Nothing): Read "volumes" at "/volumes", "List the volumes",
    errors [],
    words |_| words(&["volumes"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "name": "data" }]
}

verb! {
    /// `containers secrets`: the secrets' names, never their values.
    Secrets(Nothing): Read "secrets" at "/secrets", "List the containers' secrets",
    errors [],
    words |_| words(&["secrets"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "name": "web-KEY" }]
}

verb! {
    /// `containers checkpoints`: the files in the checkpoints folder.
    Checkpoints(Nothing): Read "checkpoints" at "/checkpoints", "List the checkpoint files",
    errors ["CTR-111"],
    words |_| words(&["checkpoints"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "name": "web" }]
}

verb! {
    /// `containers trust`: the signatures an image must have.
    Trust(Nothing): Read "trust" at "/trust", "Show the images' signature rules",
    errors [],
    words |_| words(&["trust"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "scope": "docker.io" }]
}

verb! {
    /// `containers usage`: what images, containers and volumes take on the
    /// disk.
    Usage(Nothing): Read "usage" at "/usage", "Show what containers take on the disk",
    errors [],
    words |_| words(&["usage"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "all": true }]
}

verb! {
    /// `containers start NAME`. `stop` puts back what its example did.
    Start(Named): Change "start" at "/container/{name}/start", "Start a container",
    errors ["CTR-107"],
    words |args| words(&["start", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }, { "name": "web", "attach": true }],
    undo Stop { "name": WEB }
}

verb! {
    /// `containers stop NAME`: up to 10 seconds, or what the container
    /// asks for, before it is ended.
    Stop(Named): Task "stop" at "/container/{name}/stop", "Stop a container",
    errors [],
    words |args| words(&["stop", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }],
    undo Start { "name": WEB }
}

verb! {
    /// `containers restart NAME`.
    Restart(Named): Task "restart" at "/container/{name}/restart", "Restart a container",
    errors ["CTR-107"],
    words |args| words(&["restart", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }]
}

verb! {
    /// `containers pause NAME`. `resume` puts back what its example did.
    Pause(Named): Change "pause" at "/container/{name}/pause", "Pause a container",
    errors [],
    words |args| words(&["pause", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }],
    undo Resume { "name": WEB }
}

verb! {
    /// `containers resume NAME`. `pause` puts back what its example did.
    Resume(Named): Change "resume" at "/container/{name}/resume", "Resume a container",
    errors [],
    words |args| words(&["resume", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }],
    undo Pause { "name": WEB }
}

verb! {
    /// `containers remove NAME`: with the secrets that were made for it.
    Remove(Removed): Task "remove" at "/container/{name}/remove", "Remove a container",
    errors [],
    words |args| flagged(
        &["remove", &args.name],
        &[("--force", args.force), ("--volumes", args.volumes)],
    ),
    subject |args| Some(&args.name),
    good [
        Removed { name: WEB.into(), force: None, volumes: None },
        Removed { name: WEB.into(), force: Some(true), volumes: Some(true) }
    ],
    bad [{ "name": "-web" }, { "name": "web", "force": "yes" }]
}

verb! {
    /// `containers health NAME`: runs a container's health check now.
    Health(Named): Task "health" at "/container/{name}/health", "Check a container's health",
    errors [],
    words |args| words(&["health", &args.name]),
    subject |args| Some(&args.name),
    good [web()], bad [{ "name": "-web" }]
}

verb! {
    /// `containers rename NAME NEW`.
    Rename(Renamed): Change "rename" at "/container/{name}/rename", "Rename a container",
    errors ["CTR-106"],
    words |args| words(&["rename", &args.name, &args.new]),
    subject |args| Some(&args.name),
    good [Renamed { name: WEB.into(), new: "site".into() }],
    bad [{ "name": "web", "new": "-x" }, { "name": "web" }],
    undo Rename { "name": "site", "new": WEB }
}

verb! {
    /// `containers connect NETWORK NAME`. `disconnect` puts back what its
    /// example did.
    Connect(Joined): Change "connect" at "/container/{name}/connect", "Connect a container to a network",
    errors [],
    words |args| words(&["connect", &args.network, &args.name]),
    subject |args| Some(&args.name),
    good [Joined { name: WEB.into(), network: "lan".into() }],
    bad [{ "name": "web", "network": "" }, { "name": "web" }],
    undo Disconnect { "name": WEB, "network": "lan" }
}

verb! {
    /// `containers disconnect NETWORK NAME`. `connect` puts back what its
    /// example did.
    Disconnect(Joined): Change "disconnect" at "/container/{name}/disconnect", "Disconnect a container from a network",
    errors [],
    words |args| words(&["disconnect", &args.network, &args.name]),
    subject |args| Some(&args.name),
    good [Joined { name: WEB.into(), network: "lan".into() }],
    bad [{ "name": "web", "network": "-l" }],
    undo Connect { "name": WEB, "network": "lan" }
}

verb! {
    /// `containers checkpoint NAME`: saves a running container's state,
    /// kept beside it or in a file.
    Checkpoint(Saved): Task "checkpoint" at "/container/{name}/checkpoint", "Checkpoint a container",
    errors ["CTR-111", "CTR-112"],
    words |args| flagged(
        &["checkpoint", &args.name],
        &[
            ("--leave-running", args.leave_running),
            ("--tcp-established", args.tcp_established),
            ("--to-file", args.to_file),
        ],
    ),
    subject |args| Some(&args.name),
    good [
        Saved { name: WEB.into(), leave_running: None, tcp_established: None, to_file: None },
        Saved {
            name: WEB.into(),
            leave_running: Some(true),
            tcp_established: Some(true),
            to_file: Some(true),
        }
    ],
    bad [{ "name": "-web" }, { "name": "web", "to_file": "/x" }]
}

verb! {
    /// `containers restore NAME`: goes on from the checkpoint kept beside
    /// the container.
    Restore(Restored): Task "restore" at "/container/{name}/restore", "Restore a container",
    errors ["CTR-107", "CTR-112"],
    words |args| flagged(
        &["restore", &args.name],
        &[("--tcp-established", args.tcp_established)],
    ),
    subject |args| Some(&args.name),
    good [Restored { name: WEB.into(), tcp_established: None }],
    bad [{ "name": "-web" }]
}

verb! {
    /// `containers restore --from-file FILE`: makes a container again from
    /// a checkpoint file.
    RestoreFile(RestoredFile): Task "restore-file" at "/checkpoints/restore", "Restore a container from a file",
    errors ["CTR-104", "CTR-106", "CTR-107", "CTR-108", "CTR-110", "CTR-111", "CTR-112"],
    words |args| {
        let mut words = words(&["restore", "--from-file", &args.file]);
        words.extend(args.name.iter().flat_map(|name| ["--name".to_string(), name.clone()]));
        words.extend(flagged(&[], &[("--tcp-established", args.tcp_established)]));
        words
    },
    subject |args| Some(&args.file),
    good [RestoredFile {
        file: "web-20260102-030405.tar.gz".into(),
        name: Some("site".into()),
        tcp_established: None,
    }],
    bad [{ "file": "" }, { "file": "a\nb" }, { "file": "web.tar.gz", "name": "-x" }]
}

verb! {
    /// `containers project start PROJECT`: every container of a Compose
    /// project. `project stop` puts back what its example did.
    ProjectStart(Project): Task "project-start" at "/project/{project}/start", "Start a project's containers",
    errors ["CTR-107"],
    words |args| words(&["project", "start", &args.project]),
    subject |args| Some(&args.project),
    good [Project { project: "shop".into() }], bad [{ "project": "-shop" }],
    undo ProjectStop { "project": "shop" }
}

verb! {
    /// `containers project stop PROJECT`. `project start` puts back what
    /// its example did.
    ProjectStop(Project): Task "project-stop" at "/project/{project}/stop", "Stop a project's containers",
    errors [],
    words |args| words(&["project", "stop", &args.project]),
    subject |args| Some(&args.project),
    good [Project { project: "shop".into() }], bad [{ "project": "-shop" }],
    undo ProjectStart { "project": "shop" }
}

verb! {
    /// `containers project restart PROJECT`.
    ProjectRestart(Project): Task "project-restart" at "/project/{project}/restart", "Restart a project's containers",
    errors ["CTR-107"],
    words |args| words(&["project", "restart", &args.project]),
    subject |args| Some(&args.project),
    good [Project { project: "shop".into() }], bad [{ "project": "-shop" }]
}

verb! {
    /// `containers run --spec JSON`: makes a container and starts it, its
    /// image fetched if it is not here. The secrets go to its input.
    Run(Asked): Task "run" at "/run", "Run a container",
    errors ["CTR-104", "CTR-105", "CTR-106", "CTR-107", "CTR-108", "CTR-110"],
    words |args| words(&["run", "--spec", &args.spec]),
    subject |_| None,
    good [Asked {
        spec: r#"{"image":"docker.io/library/nginx:1.29.3","name":"web"}"#.into(),
        secrets: None,
    }],
    bad [{ "spec": "{" }, { "spec": "{\"image\":\"nginx\"}" }, {}],
    undo Remove { "name": WEB, "force": true },
    {
        const INPUT_MAX: usize = DOCUMENT_MAX;
        const INPUT_WORDS: Option<&'static str> =
            Some("with each secret's name and value on its input, each ended by a NUL");

        fn input(args: &Asked) -> Option<Secret> {
            // Pairs, as `containers run` reads them. What does not read as
            // an object was refused by `check`.
            let secrets = args.secrets()?;
            Some(Secret::pairs(secrets.iter().map(|(name, value)| (name.as_str(), value))))
        }

        fn task(mut task: Ansible, args: &Asked) -> Ansible {
            if args.secrets.is_some() {
                task.params.insert("stdin".into(), PAIRS.into());
                task.params.insert("stdin_add_newline".into(), false.into());
            }
            task
        }
    }
}

/// The input of `containers run` in a playbook, from its variable
/// `secrets`, a dictionary of each name and its value.
const PAIRS: &str = "{% for name, value in secrets.items() %}{{ name }}{{ '\\0' }}{{ value }}\
                     {{ '\\0' }}{% endfor %}";

verb! {
    /// `containers pull IMAGE`: fetches an image.
    Pull(Pulled): Task "pull" at "/images/pull", "Pull an image",
    errors ["CTR-104", "CTR-108"],
    words |args| words(&["pull", &args.image]),
    subject |args| Some(&args.image),
    good [Pulled { image: "docker.io/library/nginx:1.29.3".into() }],
    bad [{ "image": "nginx" }, { "image": "" }, { "image": "--all" }]
}

verb! {
    /// `containers image flaws ID`, as a task: it fetches the advisories
    /// of the image's packages, up to about 1 GB the first time, which a
    /// read may not wait for. What it finds is read after by
    /// `image-flaws`.
    ImageCheck(Image): Task "image-check" at "/image/{id}/check", "Check an image for known flaws",
    errors [],
    words |args| words(&["image", "flaws", &args.id]),
    subject |args| Some(&args.id),
    good [Image { id: IMAGE_ID.into() }], bad [{ "id": "nginx" }],
    { const TELLS: bool = false; }
}

verb! {
    /// `containers image remove ID`, which with `force` waits for each of
    /// the image's containers to stop.
    ImageRemove(RemovedImage): Task "image-remove" at "/image/{id}/remove", "Remove an image",
    errors ["CTR-109"],
    words |args| flagged(&["image", "remove", &args.id], &[("--force", args.force)]),
    subject |args| Some(&args.id),
    good [RemovedImage { id: IMAGE_ID.into(), force: None }],
    bad [{ "id": "nginx" }, { "id": "0123456789ab", "force": 1 }]
}

verb! {
    /// `containers image prune`: the images no container uses.
    ImagePrune(Pruned): Task "image-prune" at "/images/prune", "Remove the unused images",
    errors ["CTR-109"],
    words |args| flagged(&["image", "prune"], &[("--all", args.all)]),
    subject |_| None,
    good [Pruned { all: None }, Pruned { all: Some(true) }], bad [{ "all": "yes" }]
}

verb! {
    /// `containers network create --spec JSON`. `network remove` puts back
    /// what its example did.
    NetworkCreate(Made): Change "network-create" at "/networks/create", "Make a network",
    errors ["CTR-106"],
    words |args| words(&["network", "create", "--spec", &args.spec]),
    subject |_| None,
    good [Made { spec: r#"{"name":"lan","subnet":"10.89.7.0/24"}"#.into() }],
    bad [{ "spec": "{}" }, { "spec": "{\"name\":\"lan\",\"options\":[]}" }],
    undo NetworkRemove { "network": "lan" }
}

verb! {
    /// `containers network remove NETWORK`.
    NetworkRemove(Network): Change "network-remove" at "/network/{network}/remove", "Remove a network",
    errors [],
    words |args| words(&["network", "remove", &args.network]),
    subject |args| Some(&args.network),
    good [Network { network: "lan".into() }], bad [{ "network": "-l" }]
}

verb! {
    /// `containers volume create VOLUME`. `volume remove` puts back what
    /// its example did.
    VolumeCreate(Volume): Change "volume-create" at "/volumes/create", "Make a volume",
    errors ["CTR-106"],
    words |args| words(&["volume", "create", &args.volume]),
    subject |args| Some(&args.volume),
    good [Volume { volume: "data".into() }], bad [{ "volume": "-d" }],
    undo VolumeRemove { "volume": "data" }
}

verb! {
    /// `containers volume remove VOLUME`: with the data in it.
    VolumeRemove(Volume): Change "volume-remove" at "/volume/{volume}/remove", "Remove a volume",
    errors [],
    words |args| words(&["volume", "remove", &args.volume]),
    subject |args| Some(&args.volume),
    good [Volume { volume: "data".into() }], bad [{ "volume": "-d" }]
}

verb! {
    /// `containers volume prune`: the volumes no container uses, with the
    /// data in them.
    VolumePrune(Nothing): Task "volume-prune" at "/volumes/prune", "Remove the unused volumes",
    errors [],
    words |_| words(&["volume", "prune"]),
    subject NO_ONE,
    good [Nothing {}], bad [{ "all": true }]
}

verb! {
    /// `containers secret remove SECRET`.
    SecretRemove(PodmanSecret): Change "secret-remove" at "/secret/{secret}/remove", "Remove a container's secret",
    errors [],
    words |args| words(&["secret", "remove", &args.secret]),
    subject |args| Some(&args.secret),
    good [PodmanSecret { secret: "web-API_KEY".into() }], bad [{ "secret": "-s" }]
}
