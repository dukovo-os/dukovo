// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The install sheet (ADR 0223): what bundled tells about a bundle before
//! it is installed, and `bundle info` after. The permissions are in the
//! system's own words, which a bundle cannot reword; what the bundle says
//! of itself (its name, its publisher, why it asks) is shown as its own,
//! with any control character taken out, so it draws nothing on the
//! terminal.
//!
//! `bundle info --json` says the same facts as one typed document
//! ([`details`]), in the manifest's own words, which serde escapes.

use std::fmt::Write as _;

use manifest::bundle::adds::{FileAction, Shortcut};
use manifest::bundle::launchers::Entries;
use manifest::bundle::permissions;
use manifest::bundle::{Manifest, Need, RunsWith};

use dkv::flaws::List;
pub use dkv::size;
use serde::Serialize;

use super::documents::{InFolder, Withdrawn};
use super::grants::Grant;
use super::minisign::PublicKey;
use super::protocol::{DevelopedIn, WithdrawnBy};
use super::registry::{Place, Trust};
use super::run::asks_a_person;
use super::sizes::DataSize;
use crate::reach::unprintable;
use crate::{json, util};

/// What [`Facts::replaces`] names when a version runs a service the one
/// it replaces did not.
pub const SERVICES: &str = "services";

/// What the sheet tells of a bundle besides its manifest.
pub struct Facts<'a> {
    pub manifest: &'a Manifest,
    pub key: &'a PublicKey,
    pub trust: &'a Trust,
    pub place: Place,
    /// Its files, and the bytes they take.
    pub files: usize,
    pub bytes: u64,
    /// The version it would replace, and the permissions it asks for
    /// that that version did not (ADR 0384).
    pub replaces: Option<(&'a str, &'a [String])>,
    /// The list of known flaws of the catalog it is from, if one is kept
    /// (ADR 0389).
    pub flaws: Option<&'a List>,
    /// Whether to name every flaw, as `bundle info` does, or the worst
    /// few, as the install sheet does.
    pub all_flaws: bool,
}

/// The most flaws the sheet names; `bundle info` names them all.
const FLAWS_SHOWN: usize = 5;

/// `text` as the bundle wrote it, on one line, without control characters
/// and those that turn its direction, at most `max` characters.
pub fn shown(text: &str, max: usize) -> String {
    let mut out: String =
        text.chars().map(|c| if unprintable(c) { ' ' } else { c }).take(max + 1).collect();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(3)).collect::<String>() + "...";
    }
    out
}

fn day(seconds: u64) -> String {
    util::time_text(i64::try_from(seconds).unwrap_or(i64::MAX), "%Y-%m-%d", true)
}

/// Whose a place is, for the sheet's first line.
fn for_whom(place: Place) -> &'static str {
    match place {
        Place::Everyone => "for everyone",
        Place::User(_) => "for yourself",
    }
}

/// What catalog `catalog`'s list of flaws says of version `version` of
/// bundle `id`: every flaw when `all`, else the worst few.
fn flaws(o: &mut String, catalog: &str, list: Option<&List>, id: &str, version: &str, all: bool) {
    let Some(list) = list.filter(|l| l.checked(id, version)) else {
        let _ = writeln!(o, "  Known flaws: catalog {catalog} does not say.");
        return;
    };
    let made = list.made.get(..10).unwrap_or(&list.made);
    let found: Vec<_> = list.of(id, version).collect();
    if found.is_empty() {
        let _ = writeln!(o, "  Known flaws: none, by catalog {catalog}'s list of {made}.");
        return;
    }
    let count = found.len();
    let flaws = if count == 1 { "flaw" } else { "flaws" };
    let _ = writeln!(
        o,
        "  Warning: catalog {catalog}'s list of {made} knows of {count} {flaws}\n  in the \
         components it holds:"
    );
    let shown_count = if all { count } else { count.min(FLAWS_SHOWN) };
    for flaw in &found[..shown_count] {
        let fixed = flaw.fixed.as_ref().map_or_else(
            || ", which no version fixes yet".to_string(),
            |f| format!(", fixed in {}", shown(f, 20)),
        );
        let _ = writeln!(
            o,
            "    {} ({}) in {}{fixed}",
            shown(&flaw.id, 30),
            flaw.severity.word(),
            shown(&flaw.component, 40)
        );
        if !flaw.summary.is_empty() {
            let _ = writeln!(o, "      {}", shown(&flaw.summary, 70));
        }
    }
    if shown_count < count {
        let _ = writeln!(o, "    and {} more, which bundle info names", count - shown_count);
    }
}

/// The sheet: lines, each ending in a newline.
pub fn write(facts: &Facts<'_>) -> String {
    let m = facts.manifest;
    let mut o = String::new();
    let over = facts.replaces.map_or_default(|(version, _)| format!(", in place of {version}"));
    let new: &[String] = facts.replaces.map_or(&[], |(_, new)| new);
    let _ = writeln!(o, "{} {}, {}{over}", shown(&m.name.0, 60), m.version, for_whom(facts.place));
    let _ = writeln!(o, "  {}, by {}", m.id, shown(&m.publisher.name.0, 60));
    let _ = writeln!(o, "  {}", shown(&m.summary.0, 100));
    let _ = writeln!(o, "  Signed by key {}", facts.key.encoded());
    match facts.trust {
        Trust::Catalog { name, since: None } => {
            let _ = writeln!(
                o,
                "  From catalog {name}, which this computer trusts: it lists this very file."
            );
        }
        Trust::Catalog { name, since: Some(since) } => {
            let _ = writeln!(
                o,
                "  From catalog {name}, which this computer trusts: it lists this very file.\n  \
                 The bundle has come from there since {}.",
                day(*since)
            );
        }
        Trust::System { catalog } => {
            let _ = writeln!(
                o,
                "  It comes with Dukovo, which lists this key. Its updates come from\n  catalog \
                 {catalog}."
            );
        }
        Trust::Developer => {
            let _ = writeln!(o, "  Your developer key, which this computer trusts for you alone.");
        }
        Trust::Added { from, since } => {
            let _ = writeln!(
                o,
                "  The key of {}, which you added on {}: it signs apps you\n  run from folders, \
                 and installs nothing.",
                shown(from, 40),
                day(*since)
            );
        }
        Trust::Bound { since } => {
            let _ = writeln!(o, "  Its key since its first install here, on {}.", day(*since));
        }
        Trust::BoundForEveryone { since } => {
            let _ = writeln!(o, "  Its key for everyone, since {}.", day(*since));
        }
        Trust::NewKey { old, since, moved, catalog } => {
            if let Some(name) = catalog {
                let _ = writeln!(
                    o,
                    "  From catalog {name}, which this computer trusts: it lists this very file."
                );
            }
            let _ = writeln!(
                o,
                "  A new key for {}: its key since {} was {},\n  which signed that it \
                 moved to this one on {}. From now on only\n  this key may install it.",
                m.id,
                day(*since),
                old.encoded(),
                day(*moved)
            );
        }
        Trust::Takes { catalog, old, since } => {
            let _ = writeln!(
                o,
                "  From catalog {catalog}, which this computer trusts: it lists this very\n  \
                 file and vouches for the publisher of {}.\n  Warning: {} has been the app of \
                 key {}\n  here since {}, a key the catalog does not vouch for.\n  Installing \
                 this replaces that app: it is removed, and its data\n  is set aside, not \
                 deleted. From now on only catalog {catalog}\n  may install {}.",
                m.id,
                m.id,
                old.encoded(),
                day(*since),
                m.id
            );
        }
        Trust::Unknown => {
            let _ = writeln!(
                o,
                "  Warning: this computer does not know this key.\n  No catalog it trusts lists \
                 this file. That the bundle comes from\n  {} is its own word, which nothing has \
                 checked: install it\n  only if you trust where you got it. From now on only \
                 this key\n  may install {}.",
                shown(&m.publisher.name.0, 40),
                m.id
            );
        }
    }
    let _ = writeln!(o, "  {} files, {}", facts.files, size(facts.bytes));
    if m.fonts().is_some() {
        let _ = writeln!(o, "  It brings fonts, which every program on this computer can use.");
    }
    if let Some(support) = &m.support {
        let _ = writeln!(o, "  Its publisher takes problem reports at {}", shown(&support.0, 100));
    }
    if let Some(update) = &m.update
        && facts.trust.catalog().is_none()
    {
        let _ = writeln!(o, "  It updates from its own feed at {}", shown(&update.feed.0, 100));
    }
    if let Some(name) = facts.trust.catalog() {
        flaws(&mut o, name, facts.flaws, &m.full_id(), &m.version.0, facts.all_flaws);
    }
    if m.permissions.0.is_empty() {
        let _ = writeln!(o, "  It asks for no permission.");
    } else {
        let _ = writeln!(o, "  It asks for:");
        for (name, request) in m.permissions.iter() {
            let Some(permission) = permissions::find(name) else { continue };
            let mut what = lets(m, permission, request.need);
            let objects: Vec<String> = request
                .folders
                .iter()
                .map(|(folder, access)| format!("{} ({access})", shown(folder, 40)))
                .chain(request.ports.iter().map(ToString::to_string))
                .chain(request.apps.iter().map(ToString::to_string))
                .collect();
            if !objects.is_empty() {
                let _ = write!(what, ": {}", objects.join(", "));
            }
            let need = if request.need.word() == "optional" { ", optional" } else { "" };
            let fresh = if new.iter().any(|n| n == name) { ", new in this version" } else { "" };
            let _ = writeln!(o, "    {what} ({}{need}){fresh}", permission.tier.words());
            if let Some(why) = &request.why {
                let _ = writeln!(o, "      In its words: \"{}\"", shown(&why.0, 100));
            }
        }
    }
    let commands = |runs_with: RunsWith| -> Vec<String> {
        m.commands.iter().filter(|c| c.runs_with == runs_with).map(|c| c.name.to_string()).collect()
    };
    let sandboxed = commands(RunsWith::Sandbox);
    if !sandboxed.is_empty() {
        let _ = writeln!(o, "  Commands: {}", sandboxed.join(", "));
    }
    // Plainly, as the security design asks: these are not confined.
    let yours = commands(RunsWith::YourAccess);
    if !yours.is_empty() {
        let _ = writeln!(
            o,
            "  Commands that run with your access, outside its sandbox: {}",
            yours.join(", ")
        );
        if new.iter().any(|n| n == super::grants::YOUR_ACCESS) {
            let _ = writeln!(o, "  New in this version: a command that runs with your access.");
        }
    }
    // Each runs for no one, as an account of its own (ADR 0385).
    let services = super::services::sheet_lines(m);
    if !services.is_empty() {
        let _ = writeln!(o, "  Services, which Spark runs, each as an account of its own:");
        for line in services {
            let _ = writeln!(o, "    {line}");
        }
        if new.iter().any(|n| n == SERVICES) {
            let _ = writeln!(o, "  New in this version: a service.");
        }
    }
    let added = added_lines(m);
    if !added.is_empty() {
        let _ = writeln!(o, "  What it adds:");
        for line in added {
            let _ = writeln!(o, "    {line}");
        }
    }
    o
}

/// What `m` adds to the system that a person learns before installing it
/// (ADR 1291), a line each. The manifest's reader has bounded the counts
/// and refused what does not show in each text.
fn added_lines(m: &Manifest) -> Vec<String> {
    let Some(entries) = &m.entries else { return Vec::new() };
    let mut lines: Vec<String> = entries
        .file_actions
        .iter()
        .map(|action| {
            let types: Vec<&str> = action.types.iter().map(|t| t.0.as_str()).collect();
            let types = shown(&types.join(", "), 100);
            format!("A line in the menu of files ({types}): \"{}\"", action.name)
        })
        .collect();
    let schemes = schemes(entries);
    if !schemes.is_empty() {
        lines.push(format!("Can open links of: {}", shown(&schemes.join(", "), 200)));
    }
    if entries.start.is_some() {
        lines.push("Can start when you sign in, if you allow it".into());
    }
    if let Some(search) = &entries.search {
        lines.push(format!("Can answer in search, after the word \"{}\"", search.word));
    }
    let keys: Vec<&str> = entries.shortcuts.iter().map(|s| s.keys.0.as_str()).collect();
    if !keys.is_empty() {
        lines.push(format!("Keys that work everywhere, if you allow them: {}", keys.join(", ")));
    }
    let names = |names: Vec<&str>| shown(&names.join(", "), 200);
    let notices: Vec<&str> = entries.notices.iter().map(|n| n.name.0.as_str()).collect();
    if !notices.is_empty() {
        let kinds = names(notices);
        lines.push(format!("Kinds of notices, each of which you can turn off: {kinds}"));
    }
    let pages: Vec<&str> = entries.settings.iter().map(|page| page.title.0.as_str()).collect();
    if !pages.is_empty() {
        lines.push(format!("Pages of its own in Settings: {}", names(pages)));
    }
    lines
}

/// The schemes of the links that `entries` open, each once.
fn schemes(entries: &Entries) -> Vec<&str> {
    let mut schemes: Vec<&str> = Vec::new();
    for scheme in entries.opens.iter().flat_map(|opens| &opens.schemes) {
        if !schemes.contains(&scheme.0.as_str()) {
            schemes.push(&scheme.0);
        }
    }
    schemes
}

/// What a bundle adds to the system (ADR 1291), with the names that its
/// manifest has in English.
#[derive(Serialize)]
struct AddsDetails {
    /// The titles of its pages in Settings.
    settings: Vec<String>,
    file_actions: Vec<FileActionDetails>,
    /// The schemes of the links it opens.
    links: Vec<String>,
    /// Whether it can start at sign-in.
    start: bool,
    /// The word after which it answers in the search.
    search: Option<String>,
    /// The names of its kinds of notices.
    notices: Vec<String>,
    shortcuts: Vec<ShortcutDetails>,
}

/// A line in the menu of files, and the types of the files that have it.
#[derive(Serialize)]
struct FileActionDetails {
    name: String,
    types: Vec<String>,
}

/// Keys that work everywhere, and what they do.
#[derive(Serialize)]
struct ShortcutDetails {
    name: String,
    keys: String,
}

/// What `m` adds to the system.
fn adds_details(m: &Manifest) -> AddsDetails {
    let none = Entries::default();
    let entries = m.entries.as_ref().unwrap_or(&none);
    let action = |action: &FileAction| FileActionDetails {
        name: action.name.0.clone(),
        types: action.types.iter().map(|its| its.0.clone()).collect(),
    };
    let shortcut = |shortcut: &Shortcut| ShortcutDetails {
        name: shortcut.name.0.clone(),
        keys: shortcut.keys.0.clone(),
    };
    AddsDetails {
        settings: entries.settings.iter().map(|page| page.title.0.clone()).collect(),
        file_actions: entries.file_actions.iter().map(action).collect(),
        links: schemes(entries).into_iter().map(str::to_owned).collect(),
        start: entries.start.is_some(),
        search: entries.search.as_ref().map(|search| search.word.0.clone()),
        notices: entries.notices.iter().map(|notice| notice.name.0.clone()).collect(),
        shortcuts: entries.shortcuts.iter().map(shortcut).collect(),
    }
}

/// Where an installed bundle is and what is known of how it got there,
/// which `bundle info` adds to the sheet's facts.
pub struct Installation<'a> {
    /// When it was installed, in seconds since 1970.
    pub installed: u64,
    /// Its folder.
    pub folder: &'a str,
    /// Where its data is, in words.
    pub data: &'a str,
    /// What its data takes, as the last walk found, if one did.
    pub data_size: Option<DataSize>,
    /// The version it replaced, if it is kept.
    pub previous: Option<&'a str>,
    /// Whether it is held at its version.
    pub held: bool,
    /// Whether the person who asks runs it now.
    pub running: bool,
    /// The withdrawal that applies to its version, if one does (ADR 0593).
    pub withdrawn: Option<WithdrawnBy>,
    /// The names of its services that Spark starts at each boot.
    pub started: &'a [String],
    /// The bundles of the same place that use what it provides.
    pub used_by: &'a [Dependent],
    /// The folder of its developer's it runs from, if it is not installed
    /// (ADR 1244): `installed` is then when it last ran.
    pub developed: Option<DevelopedIn>,
}

/// A bundle that uses an interface or a socket another provides: its full
/// ID and name, and what it uses, as its manifest names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dependent {
    id: String,
    name: String,
    what: String,
}

/// The bundles among `others`, other than `provider`, whose manifests
/// `uses` name an interface or a socket that `provider` `provides`: a row
/// for each use, by ID and then by what it uses. A socket is named by its
/// provider's ID and its own name, as the provider's ID is written with
/// or without its line.
pub fn dependents<'m>(
    provider: &Manifest,
    others: impl IntoIterator<Item = &'m Manifest>,
) -> Vec<Dependent> {
    let interfaces: Vec<&str> = provider
        .provides
        .iter()
        .filter_map(|p| p.interface.as_ref().map(|i| i.0.as_str()))
        .collect();
    let mut sockets = Vec::new();
    for socket in provider.provides.iter().filter_map(|p| p.socket.as_ref()) {
        sockets.push(format!("{}/{}", provider.id.0, socket.0));
        if provider.full_id() != provider.id.0 {
            sockets.push(format!("{}/{}", provider.full_id(), socket.0));
        }
    }
    let mut found = Vec::new();
    for other in others {
        if other.full_id() == provider.full_id() {
            continue;
        }
        for used in &other.uses {
            let named = match (&used.interface, &used.socket) {
                (Some(interface), _) => interfaces.contains(&interface.0.as_str()),
                (None, Some(socket)) => sockets.contains(&socket.0),
                (None, None) => false,
            };
            if named {
                found.push(Dependent {
                    id: other.full_id(),
                    name: other.name.0.clone(),
                    what: used.what(),
                });
            }
        }
    }
    found.sort_by(|a, b| (&a.id, &a.what).cmp(&(&b.id, &b.what)));
    found.dedup();
    found
}

/// What `bundle info --json` says of an installed bundle: what
/// [`write`] shows of it, and what the person said of its permissions.
#[derive(Serialize)]
pub struct Details {
    id: String,
    name: String,
    version: String,
    publisher: String,
    summary: String,
    for_everyone: bool,
    key: String,
    trust: TrustDetails,
    files: usize,
    bytes: u64,
    support: Option<String>,
    update_feed: Option<String>,
    flaws: FlawsDetails,
    permissions: Vec<PermissionDetails>,
    commands: Vec<String>,
    commands_with_your_access: Vec<String>,
    services: Vec<String>,
    grants: Vec<GrantDetails>,
    installed: String,
    folder: String,
    data: String,
    data_size: Option<DataSize>,
    previous: Option<String>,
    held: bool,
    running: bool,
    withdrawn: Option<Withdrawn>,
    license: String,
    service_list: Vec<ServiceDetails>,
    provides: Vec<Offered>,
    uses: Vec<Offered>,
    adds: AddsDetails,
    used_by: Vec<Dependent>,
    developed: Option<InFolder>,
}

/// A service of the bundle: its name, the account it runs as, and whether
/// Spark starts it at each boot (`on`) or not (`off`).
#[derive(Serialize)]
struct ServiceDetails {
    name: String,
    account: String,
    start: &'static str,
}

/// An interface or a socket, as the manifest names it: one of the two, the
/// other `null`.
#[derive(Serialize)]
struct Offered {
    interface: Option<String>,
    socket: Option<String>,
}

/// Why the bundle's key is trusted: `catalog`, `developer`, `added` (the
/// person added it, for apps in folders), `bound`, `bound_for_everyone`,
/// `new_key`, `takes` or `unknown`, with the catalog and since when where
/// there are any. `new_key` and `takes` also name the key they replace, as
/// `old`; `new_key` says when the publisher moved the app to its new key,
/// as `moved`.
#[derive(Serialize)]
struct TrustDetails {
    kind: &'static str,
    catalog: Option<String>,
    since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    old: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moved: Option<String>,
}

/// What the catalog's list of flaws says: `unknown` when it says nothing
/// of this version, `none`, or `listed` with each flaw in `known`.
#[derive(Serialize)]
struct FlawsDetails {
    state: &'static str,
    list_made: Option<String>,
    known: Vec<FlawDetails>,
}

#[derive(Serialize)]
struct FlawDetails {
    id: String,
    severity: &'static str,
    component: String,
    fixed: Option<String>,
    summary: String,
}

/// A permission the bundle asks for.
#[derive(Serialize)]
struct PermissionDetails {
    name: String,
    lets: String,
    tier: String,
    /// Whether a person who runs the app is asked for it.
    asked: bool,
    need: String,
    folders: Vec<FolderDetails>,
    ports: Vec<String>,
    apps: Vec<String>,
    why: Option<String>,
}

#[derive(Serialize)]
struct FolderDetails {
    folder: String,
    access: String,
}

/// What the person said of a permission: `allow` or `never`.
#[derive(Serialize)]
struct GrantDetails {
    permission: String,
    said: &'static str,
    since: String,
    given: Vec<String>,
}

/// `seconds` since 1970 as RFC 3339.
fn at(seconds: u64) -> String {
    json::time(i64::try_from(seconds).unwrap_or(i64::MAX))
}

fn trust_details(trust: &Trust) -> TrustDetails {
    let (kind, catalog, since) = match trust {
        Trust::Catalog { name, since } => ("catalog", Some(name.clone()), *since),
        Trust::System { catalog } => ("system", Some(catalog.clone()), None),
        Trust::Developer => ("developer", None, None),
        Trust::Added { since, .. } => ("added", None, Some(*since)),
        Trust::Bound { since } => ("bound", None, Some(*since)),
        Trust::BoundForEveryone { since } => ("bound_for_everyone", None, Some(*since)),
        Trust::Unknown => ("unknown", None, None),
        Trust::NewKey { moved, catalog, .. } => ("new_key", catalog.clone(), Some(*moved)),
        Trust::Takes { catalog, since, .. } => ("takes", Some(catalog.clone()), Some(*since)),
    };
    let old = match trust {
        Trust::NewKey { old, .. } | Trust::Takes { old, .. } => Some(old.encoded()),
        _ => None,
    };
    let moved = match trust {
        Trust::NewKey { moved, .. } => Some(at(*moved)),
        _ => None,
    };
    TrustDetails { kind, catalog, since: since.map(at), old, moved }
}

/// The flaws the catalog's list knows of the bundle, as [`flaws`] tells
/// them.
fn flaws_details(facts: &Facts<'_>) -> FlawsDetails {
    let m = facts.manifest;
    let unknown = FlawsDetails { state: "unknown", list_made: None, known: Vec::new() };
    let (Some(_), Some(list)) = (facts.trust.catalog(), facts.flaws) else {
        return unknown;
    };
    if !list.checked(&m.full_id(), &m.version.0) {
        return unknown;
    }
    let known: Vec<FlawDetails> = list
        .of(&m.full_id(), &m.version.0)
        .map(|flaw| FlawDetails {
            id: flaw.id.clone(),
            severity: flaw.severity.word(),
            component: flaw.component.clone(),
            fixed: flaw.fixed.clone(),
            summary: flaw.summary.clone(),
        })
        .collect();
    let state = if known.is_empty() { "none" } else { "listed" };
    FlawsDetails { state, list_made: Some(list.made.clone()), known }
}

/// The system's words for `permission`, as the bundle of `manifest` asks
/// for it, `need`ing it or not: an app that works in a terminal is told of
/// where it can do without the display.
fn lets(manifest: &Manifest, permission: &permissions::Permission, need: Need) -> String {
    if manifest.terminal && permission.name == "display" && need == Need::Optional {
        return format!("{}, though it also works in a terminal without them", permission.lets);
    }
    permission.lets.to_string()
}

fn permission_details(manifest: &Manifest) -> Vec<PermissionDetails> {
    manifest
        .permissions
        .iter()
        .filter_map(|(name, request)| {
            let permission = permissions::find(name)?;
            Some(PermissionDetails {
                name: name.to_string(),
                lets: lets(manifest, permission, request.need),
                tier: permission.tier.words().to_string(),
                asked: asks_a_person(manifest, name),
                need: request.need.word().to_string(),
                folders: request
                    .folders
                    .iter()
                    .map(|(folder, access)| FolderDetails {
                        folder: folder.clone(),
                        access: access.to_string(),
                    })
                    .collect(),
                ports: request.ports.iter().map(ToString::to_string).collect(),
                apps: request.apps.iter().map(ToString::to_string).collect(),
                why: request.why.as_ref().map(|why| why.0.clone()),
            })
        })
        .collect()
}

/// The names of `m`'s commands that run `runs_with`.
fn commands_of(m: &Manifest, runs_with: RunsWith) -> Vec<String> {
    m.commands.iter().filter(|c| c.runs_with == runs_with).map(|c| c.name.to_string()).collect()
}

/// What `m` provides.
fn provides_of(m: &Manifest) -> Vec<Offered> {
    m.provides
        .iter()
        .map(|provide| Offered {
            interface: provide.interface.as_ref().map(|interface| interface.0.clone()),
            socket: provide.socket.as_ref().map(|socket| socket.0.clone()),
        })
        .collect()
}

/// What `m` uses.
fn uses_of(m: &Manifest) -> Vec<Offered> {
    m.uses
        .iter()
        .map(|used| Offered {
            interface: used.interface.as_ref().map(|interface| interface.0.clone()),
            socket: used.socket.as_ref().map(|socket| socket.0.clone()),
        })
        .collect()
}

/// The facts of an installed bundle as `bundle info --json` says them:
/// [`write`]'s, the person's `grants` and where the bundle is.
pub fn details(facts: &Facts<'_>, grants: &[Grant], installation: &Installation<'_>) -> Details {
    let m = facts.manifest;
    let mut grants: Vec<&Grant> = grants.iter().collect();
    grants.sort_by(|a, b| a.permission.cmp(&b.permission));
    Details {
        id: m.full_id(),
        name: m.name.0.clone(),
        version: m.version.0.clone(),
        publisher: m.publisher.name.0.clone(),
        summary: m.summary.0.clone(),
        for_everyone: facts.place == Place::Everyone,
        key: facts.key.encoded(),
        trust: trust_details(facts.trust),
        files: facts.files,
        bytes: facts.bytes,
        support: m.support.as_ref().map(|support| support.0.clone()),
        update_feed: m
            .update
            .as_ref()
            .filter(|_| !matches!(facts.trust, Trust::Catalog { .. }))
            .map(|update| update.feed.0.clone()),
        flaws: flaws_details(facts),
        permissions: permission_details(m),
        commands: commands_of(m, RunsWith::Sandbox),
        commands_with_your_access: commands_of(m, RunsWith::YourAccess),
        services: super::services::sheet_lines(m),
        grants: grants
            .into_iter()
            .map(|grant| GrantDetails {
                permission: grant.permission.clone(),
                said: grant.said.word(),
                since: at(grant.since),
                given: grant.given.clone(),
            })
            .collect(),
        installed: at(installation.installed),
        folder: installation.folder.to_string(),
        data: installation.data.to_string(),
        data_size: installation.data_size,
        previous: installation.previous.map(String::from),
        held: installation.held,
        running: installation.running,
        withdrawn: installation.withdrawn.clone().map(Withdrawn::of),
        license: m.license.0.clone(),
        service_list: m
            .services
            .iter()
            .map(|service| ServiceDetails {
                name: service.name.0.clone(),
                account: super::services::account(service),
                start: if installation.started.contains(&service.name.0) { "on" } else { "off" },
            })
            .collect(),
        provides: provides_of(m),
        uses: uses_of(m),
        adds: adds_details(m),
        used_by: installation.used_by.to_vec(),
        developed: installation.developed.clone().map(InFolder::of),
    }
}

/// What `bundle sheet --json` says of the file a catalog offers, before
/// it is installed: the facts of [`Details`] that need no install, and
/// which file it is.
#[derive(Serialize)]
pub struct Offer {
    id: String,
    name: String,
    version: String,
    publisher: String,
    summary: String,
    key: String,
    trust: TrustDetails,
    files: usize,
    bytes: u64,
    support: Option<String>,
    update_feed: Option<String>,
    flaws: FlawsDetails,
    permissions: Vec<PermissionDetails>,
    commands: Vec<String>,
    commands_with_your_access: Vec<String>,
    services: Vec<String>,
    license: String,
    service_list: Vec<ServiceDetails>,
    provides: Vec<Offered>,
    uses: Vec<Offered>,
    adds: AddsDetails,
    /// The catalog it comes from.
    catalog: String,
    /// The SHA-256 of the file, in lowercase hex, which an install may
    /// name to take no other.
    sha256: String,
    /// The file's size, in bytes.
    download_bytes: u64,
    /// Whether it runs services, which run for everyone: only an
    /// administrator installs it.
    services_need_everyone: bool,
    /// The folder of each of its services' accounts, where its data is.
    data: Vec<String>,
    /// The version installed now, if one is.
    installed: Option<String>,
    /// Why it would not install, in bundled's words, if it would not.
    refusal: Option<String>,
}

/// The file a catalog offered, and what is known of installing it.
pub struct Download<'a> {
    /// The catalog's name.
    pub catalog: &'a str,
    /// The file's SHA-256, in hex, and its length.
    pub sha256: &'a str,
    pub bytes: u64,
    /// The version installed for the asker or for everyone, if one is.
    pub installed: Option<&'a str>,
    /// What stops the install, if something does.
    pub refusal: Option<&'a str>,
}

/// The facts of a bundle a catalog offers, as `bundle sheet --json` says
/// them: [`write`]'s, and which file it is.
pub fn offer(facts: &Facts<'_>, download: &Download<'_>) -> Offer {
    let m = facts.manifest;
    Offer {
        id: m.full_id(),
        name: m.name.0.clone(),
        version: m.version.0.clone(),
        publisher: m.publisher.name.0.clone(),
        summary: m.summary.0.clone(),
        key: facts.key.encoded(),
        trust: trust_details(facts.trust),
        files: facts.files,
        bytes: facts.bytes,
        support: m.support.as_ref().map(|support| support.0.clone()),
        update_feed: m
            .update
            .as_ref()
            .filter(|_| !matches!(facts.trust, Trust::Catalog { .. }))
            .map(|update| update.feed.0.clone()),
        flaws: flaws_details(facts),
        permissions: permission_details(m),
        commands: commands_of(m, RunsWith::Sandbox),
        commands_with_your_access: commands_of(m, RunsWith::YourAccess),
        services: super::services::sheet_lines(m),
        license: m.license.0.clone(),
        service_list: m
            .services
            .iter()
            .map(|service| ServiceDetails {
                name: service.name.0.clone(),
                account: super::services::account(service),
                start: if super::services::starts_enabled(service) { "on" } else { "off" },
            })
            .collect(),
        provides: provides_of(m),
        uses: uses_of(m),
        adds: adds_details(m),
        catalog: download.catalog.to_string(),
        sha256: download.sha256.to_string(),
        download_bytes: download.bytes,
        services_need_everyone: !m.services.is_empty(),
        data: super::services::accounts(m)
            .iter()
            .map(|account| super::services::data_folder(&m.id.0, account))
            .collect(),
        installed: download.installed.map(String::from),
        refusal: download.refusal.map(String::from),
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalogs::Kind;
    use super::super::grants::Said;
    use super::super::registry::Source;
    use super::*;
    use crate::bundles::minisign::SecretKey;
    use dkv::flaws::Severity;

    #[test]
    fn what_an_app_adds_to_the_system_is_said_before_the_install() {
        let text = manifest::bundle::template("org.example.wc", "Words", "Example", "MIT");
        let mut manifest = manifest::bundle::from_json(&text).unwrap();
        assert!(added_lines(&manifest).is_empty());
        let entries = "\"permissions\": {\"display\": {\"need\": \"required\"}},\n  \"entries\": {\
            \"file_actions\": [{\"id\": \"count\", \"name\": \"Count words\", \"types\": [\"text/*\"]}],\
            \"start\": {}, \"search\": {\"word\": \"wc\", \"query\": \"text.count\"},\
            \"opens\": [{\"schemes\": [\"words\", \"mailto\"]}],\
            \"notices\": [{\"id\": \"done\", \"name\": \"A count is done\"},\
            {\"id\": \"new\", \"name\": \"A new list\"}],\
            \"settings\": [{\"id\": \"general\", \"title\": \"General\", \"model\": \"day\", \"rows\":\
            [{\"kind\": \"heading\", \"id\": \"day\", \"title\": \"Each day\"}]}],\
            \"shortcuts\": [{\"command\": \"text.count\", \"name\": \"Count\", \"keys\": \"Ctrl+Alt+C\"}]}";
        let text = text.replace("\"permissions\": {}", entries);
        manifest = manifest::bundle::from_json(&text).unwrap();
        assert_eq!(
            added_lines(&manifest),
            [
                "A line in the menu of files (text/*): \"Count words\"",
                "Can open links of: words, mailto",
                "Can start when you sign in, if you allow it",
                "Can answer in search, after the word \"wc\"",
                "Keys that work everywhere, if you allow them: Ctrl+Alt+C",
                "Kinds of notices, each of which you can turn off: A count is done, A new list",
                "Pages of its own in Settings: General",
            ]
        );
        let said = serde_json::to_value(adds_details(&manifest)).unwrap();
        let expected = serde_json::json!({
            "settings": ["General"],
            "file_actions": [{"name": "Count words", "types": ["text/*"]}],
            "links": ["words", "mailto"],
            "start": true,
            "search": "wc",
            "notices": ["A count is done", "A new list"],
            "shortcuts": [{"name": "Count", "keys": "Ctrl+Alt+C"}],
        });
        assert_eq!(said, expected);
    }

    #[test]
    fn a_terminal_app_is_said_to_work_without_windows() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example", "MIT");
        let text = text.replace(
            "\"permissions\": {}",
            "\"permissions\": {\"display\": {\"need\": \"optional\"}}",
        );
        let mut manifest = manifest::bundle::from_json(&text).unwrap();
        let said = |manifest: &Manifest| permission_details(manifest)[0].lets.clone();
        assert_eq!(said(&manifest), "Show windows");
        manifest.terminal = true;
        assert_eq!(
            said(&manifest),
            "Show windows, though it also works in a terminal without them"
        );
        let required = text.replace("\"optional\"", "\"required\"");
        let mut manifest = manifest::bundle::from_json(&required).unwrap();
        manifest.terminal = true;
        assert_eq!(said(&manifest), "Show windows");
    }

    #[test]
    fn the_sheet_says_that_a_bundle_brings_fonts_for_every_program() {
        let manifest = manifest::bundle::from_json(
            r#"{"manifest_version": 2, "id": "org.example.fonts", "name": "Fonts",
                "summary": "Letters", "version": "1.0.0", "publisher": {"name": "Example"},
                "license": "OFL-1.1", "requires_os": "1.0", "architectures": ["x86_64"],
                "programs": {}, "commands": [], "permissions": {},
                "entries": {"fonts": {"folder": "fonts"}}}"#,
        )
        .unwrap();
        let mut random = [3u8; 40];
        random[0] = 4;
        let sheet = write(&Facts {
            manifest: &manifest,
            key: &SecretKey::generate(&random).unwrap().public(),
            trust: &Trust::Unknown,
            place: Place::Everyone,
            files: 3,
            bytes: 12_345,
            replaces: None,
            flaws: None,
            all_flaws: false,
        });
        let line = "\n  It brings fonts, which every program on this computer can use.\n";
        assert!(sheet.contains(line), "{sheet}");
        assert!(!sheet.contains("Commands:"), "{sheet}");
    }

    #[test]
    fn the_sheet_says_what_it_asks_for() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example, Inc.", "MIT")
            .replace(
                "\"permissions\": {}",
                "\"permissions\": {\"network.outbound\": {\"need\": \"required\", \"why\": \"To \
             sync.\"}, \"network.listen\": {\"need\": \"optional\", \"ports\": [8080]}}",
            );
        let mut random = [3u8; 40];
        random[0] = 4;
        let key = SecretKey::generate(&random).unwrap().public();
        let text = text.replace(
            "\"permissions\":",
            &format!(
                "\"update\": {{\"feed\": \"https://example.org/notes/feed.json\", \"key\": \"{}\"}}, \
                 \"permissions\":",
                key.encoded()
            ),
        );
        let manifest = manifest::bundle::from_json(&text).unwrap();
        let sheet = |trust| {
            write(&Facts {
                manifest: &manifest,
                key: &key,
                trust: &trust,
                place: Place::User(1000),
                files: 3,
                bytes: 12_345,
                replaces: None,
                flaws: None,
                all_flaws: false,
            })
        };
        let unknown = sheet(Trust::Unknown);
        for line in [
            "Notes 0.1.0, for yourself\n",
            "  org.example.notes, by Example, Inc.\n",
            &format!("  Signed by key {}\n", key.encoded()),
            "  Warning: this computer does not know this key.",
            "  3 files, 12.3 KB\n",
            "    Connect to the internet and to services on this computer (at install)\n",
            "      In its words: \"To sync.\"\n",
            "    Accept connections on these ports: 8080 (at install, optional)\n",
        ] {
            assert!(unknown.contains(line), "{line}\n{unknown}");
        }
        assert!(unknown.contains("  Commands: notes\n"), "{unknown}");
        assert!(!unknown.contains("your access"), "{unknown}");
        assert!(sheet(Trust::Developer).contains("Your developer key"));
        assert!(!sheet(Trust::Developer).contains("Warning"));
        assert!(sheet(Trust::Bound { since: 1_793_000_000 }).contains("here, on 2026-10-26."));
        assert!(unknown.contains("  No catalog it trusts lists this file."), "{unknown}");
        let listed = sheet(Trust::Catalog { name: "dukovo".into(), since: None });
        assert!(listed.contains("  From catalog dukovo, which this computer trusts: it lists"));
        assert!(!listed.contains("Warning"));
        // Its own feed, where no catalog lists it.
        let feed = "  It updates from its own feed at https://example.org/notes/feed.json\n";
        assert!(unknown.contains(feed), "{unknown}");
        assert!(!listed.contains("its own feed"), "{listed}");
        let bound = sheet(Trust::Catalog { name: "dukovo".into(), since: Some(1_793_000_000) });
        assert!(
            bound.contains("this very file.\n  The bundle has come from there since 2026-10-26.\n"),
            "{bound}"
        );
        // An update: what it replaces, and what it asks for anew.
        let new = ["network.listen".to_string()];
        let update = write(&Facts {
            manifest: &manifest,
            key: &key,
            trust: &Trust::Developer,
            place: Place::Everyone,
            files: 3,
            bytes: 12_345,
            replaces: Some(("0.0.9", &new)),
            flaws: None,
            all_flaws: false,
        });
        assert!(update.starts_with("Notes 0.1.0, for everyone, in place of 0.0.9\n"), "{update}");
        assert!(update.contains("(at install, optional), new in this version\n"), "{update}");
        assert!(update.contains("this computer (at install)\n"), "{update}");
        assert!(!update.contains("Known flaws"), "{update}");
        assert!(!update.contains("problem reports"), "{update}");
    }

    #[test]
    fn the_sheet_tells_of_known_flaws() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example, Inc.", "MIT")
            .replace(
                "\"permissions\": {}",
                "\"permissions\": {}, \"support\": \"bugs@example.org\"",
            );
        let manifest = manifest::bundle::from_json(&text).unwrap();
        let key = SecretKey::generate(&[5u8; 40]).unwrap().public();
        let trust = Trust::Catalog { name: "dukovo".into(), since: None };
        let flaw = |id: &str, severity, fixed: Option<&str>| dkv::flaws::Flaw {
            bundle: "org.example.notes".into(),
            version: "0.1.0".into(),
            id: id.into(),
            aliases: Vec::new(),
            component: "regex 1.10.2".into(),
            severity,
            summary: format!("{id}'s summary"),
            fixed: fixed.map(String::from),
        };
        let checked = vec![("org.example.notes".to_string(), "0.1.0".to_string())];
        let none = List { made: "2026-11-03T03:00:00Z".into(), checked, flaws: Vec::new() };
        let mut some = none.clone();
        some.flaws = (1..=7)
            .map(|n| flaw(&format!("RUSTSEC-2026-000{n}"), Severity::High, Some("1.10.3")))
            .collect();
        some.flaws[0] = flaw("RUSTSEC-2026-0001", Severity::Critical, None);
        let sheet = |flaws: Option<&List>, all_flaws| {
            write(&Facts {
                manifest: &manifest,
                key: &key,
                trust: &trust,
                place: Place::User(1000),
                files: 3,
                bytes: 12_345,
                replaces: None,
                flaws,
                all_flaws,
            })
        };
        assert!(
            sheet(None, false)
                .contains("  Its publisher takes problem reports at bugs@example.org\n")
        );
        assert!(sheet(None, false).contains("  Known flaws: catalog dukovo does not say.\n"));
        let mut other = none.clone();
        other.checked[0].1 = "0.0.9".into();
        assert!(sheet(Some(&other), false).contains("does not say"));
        assert!(
            sheet(Some(&none), false)
                .contains("  Known flaws: none, by catalog dukovo's list of 2026-11-03.\n")
        );
        let few = sheet(Some(&some), false);
        for line in [
            "  Warning: catalog dukovo's list of 2026-11-03 knows of 7 flaws\n",
            "    RUSTSEC-2026-0001 (critical) in regex 1.10.2, which no version fixes yet\n",
            "      RUSTSEC-2026-0001's summary\n",
            "    RUSTSEC-2026-0005 (high) in regex 1.10.2, fixed in 1.10.3\n",
            "    and 2 more, which bundle info names\n",
        ] {
            assert!(few.contains(line), "{line}\n{few}");
        }
        assert!(!few.contains("RUSTSEC-2026-0006"), "{few}");
        let all = sheet(Some(&some), true);
        assert!(all.contains("RUSTSEC-2026-0007 (high)") && !all.contains("more"), "{all}");
        assert!(few.lines().all(|l| l.chars().count() <= 80), "{few}");
        // A bundle from no catalog: its flaws are not the sheet's to say.
        let developer = write(&Facts {
            manifest: &manifest,
            key: &key,
            trust: &Trust::Developer,
            place: Place::User(1000),
            files: 3,
            bytes: 12_345,
            replaces: None,
            flaws: Some(&some),
            all_flaws: true,
        });
        assert!(!developer.contains("flaws"), "{developer}");
    }

    #[test]
    fn the_details_say_the_sheets_facts_as_a_document() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example, Inc.", "MIT")
            .replace(
                "\"permissions\": {}",
                "\"services\": [{\"name\": \"notes-sync\", \"program\": \"notes\", \"account\": \
             \"notes\", \"sockets\": [{\"path\": \"api\"}]}, {\"name\": \"notes-mail\", \
             \"program\": \"notes\"}], \"provides\": [{\"socket\": \"api\", \"to\": \"anyone\"}, \
             {\"interface\": \"org.example.notes/1\", \"to\": \"anyone\"}], \"uses\": \
             [{\"interface\": \"dukovo.certificates/1\", \"need\": \"optional\"}, {\"socket\": \
             \"org.example.mail/smtp\", \"need\": \"optional\"}], \"permissions\": \
             {\"network.outbound\": {\"need\": \"required\", \"why\": \"To sync.\"}, \
             \"network.listen\": {\"need\": \"optional\", \"ports\": [8080]}}, \"support\": \
             \"bugs@example.org\"",
            );
        let manifest = manifest::bundle::from_json(&text).unwrap();
        let key = SecretKey::generate(&[5u8; 40]).unwrap().public();
        let trust = Trust::Catalog { name: "dukovo".into(), since: Some(1_793_000_000) };
        let flaw = dkv::flaws::Flaw {
            bundle: "org.example.notes".into(),
            version: "0.1.0".into(),
            id: "RUSTSEC-2026-0001".into(),
            aliases: Vec::new(),
            component: "regex 1.10.2".into(),
            severity: Severity::High,
            summary: "a summary".into(),
            fixed: Some("1.10.3".into()),
        };
        let checked = vec![("org.example.notes".to_string(), "0.1.0".to_string())];
        let list = List { made: "2026-11-03T03:00:00Z".into(), checked, flaws: vec![flaw] };
        let facts = Facts {
            manifest: &manifest,
            key: &key,
            trust: &trust,
            place: Place::Everyone,
            files: 3,
            bytes: 12_345,
            replaces: None,
            flaws: Some(&list),
            all_flaws: true,
        };
        let grants = [
            Grant {
                permission: "network.outbound".into(),
                said: Said::Allow,
                since: 1_793_000_000,
                given: Vec::new(),
                asked: Vec::new(),
            },
            Grant {
                permission: "network.listen".into(),
                said: Said::Never,
                since: 1_793_100_000,
                given: Vec::new(),
                asked: Vec::new(),
            },
        ];
        let user = user_of("org.example.reader", "org.example.notes/api", None);
        let used_by = dependents(&manifest, [&user]);
        let installation = Installation {
            installed: 1_793_000_000,
            folder: "/applications/org.example.notes",
            data: "each person's data",
            data_size: Some(DataSize {
                bytes: 1_234_567_890,
                files: 3412,
                complete: true,
                measured_ms: 1_793_000_100_000,
            }),
            previous: Some("0.0.9"),
            held: true,
            running: true,
            withdrawn: Some(WithdrawnBy {
                source: Source::Catalog("dukovo".into()),
                kind: Kind::Broken,
                since: 1_793_400_000,
                reason: "it crashes at start".into(),
                stopped: false,
            }),
            started: &["notes-sync".to_string()],
            used_by: &used_by,
            developed: None,
        };
        let line = json::line(&details(&facts, &grants, &installation)).unwrap();
        json::assert_golden(&line, include_str!("../../tests/json/bundle-info.json"));
    }

    #[test]
    fn an_offer_says_the_facts_of_a_file_before_it_is_installed() {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example, Inc.", "MIT")
            .replace(
                "\"permissions\": {}",
                "\"services\": [{\"name\": \"notes-sync\", \"program\": \"notes\", \"account\": \
             \"notes\", \"start\": \"at-boot\"}, {\"name\": \"notes-mail\", \"program\": \
             \"notes\"}], \"provides\": [{\"interface\": \"org.example.notes/1\", \"to\": \
             \"anyone\"}], \"uses\": [{\"socket\": \"org.example.mail/smtp\", \"need\": \
             \"optional\"}], \"permissions\": {\"network.outbound\": {\"need\": \"required\", \
             \"why\": \"To sync.\"}}, \"support\": \"bugs@example.org\"",
            );
        let manifest = manifest::bundle::from_json(&text).unwrap();
        let key = SecretKey::generate(&[5u8; 40]).unwrap().public();
        let trust = Trust::Catalog { name: "dukovo".into(), since: None };
        let checked = vec![("org.example.notes".to_string(), "0.1.0".to_string())];
        let list = List { made: "2026-11-03T03:00:00Z".into(), checked, flaws: Vec::new() };
        let facts = Facts {
            manifest: &manifest,
            key: &key,
            trust: &trust,
            place: Place::Everyone,
            files: 3,
            bytes: 12_345,
            replaces: None,
            flaws: Some(&list),
            all_flaws: false,
        };
        let sha256 = "ab".repeat(32);
        let said = |installed, refusal| {
            let download =
                Download { catalog: "dukovo", sha256: &sha256, bytes: 4_567, installed, refusal };
            json::line(&offer(&facts, &download)).unwrap()
        };
        json::assert_golden(&said(None, None), include_str!("../../tests/json/bundle-sheet.json"));
        // What differs when a version is installed and the install would be refused.
        let refused = serde_json::from_str::<serde_json::Value>(&said(
            Some("0.0.9"),
            Some("its service notes-sync is another bundle's"),
        ))
        .unwrap();
        assert_eq!(refused["installed"], "0.0.9");
        assert_eq!(refused["refusal"], "its service notes-sync is another bundle's");
        // The members the sheet leaves to an installed bundle are not there.
        for member in ["for_everyone", "grants", "folder", "data_size", "previous", "used_by"] {
            assert!(refused.get(member).is_none(), "{member}");
        }
    }

    #[test]
    fn a_new_key_and_a_take_over_name_the_key_they_replace() {
        let old = SecretKey::generate(&[6u8; 40]).unwrap().public();
        let new_key = trust_details(&Trust::NewKey {
            old,
            since: 1_790_000_000,
            moved: 1_793_000_000,
            catalog: Some("dukovo".into()),
        });
        let seen = serde_json::to_value(&new_key).unwrap();
        assert_eq!(seen["kind"], "new_key");
        assert_eq!(seen["catalog"], "dukovo");
        assert_eq!(seen["old"], old.encoded());
        assert_eq!(seen["moved"], "2026-10-26T07:33:20Z");
        assert_eq!(seen["since"], seen["moved"]);
        let takes =
            trust_details(&Trust::Takes { catalog: "dukovo".into(), old, since: 1_790_000_000 });
        let seen = serde_json::to_value(&takes).unwrap();
        assert_eq!(seen["kind"], "takes");
        assert_eq!(seen["catalog"], "dukovo");
        assert_eq!(seen["old"], old.encoded());
        assert_eq!(seen["since"], at(1_790_000_000));
        assert!(seen.get("moved").is_none());
        // The kinds that replace nothing carry neither member.
        let plain = serde_json::to_value(trust_details(&Trust::Unknown)).unwrap();
        assert!(plain.get("old").is_none() && plain.get("moved").is_none());
    }

    /// A bundle called `id` that uses the socket `socket`, or the interface
    /// `interface`.
    fn user_of(id: &str, socket: &str, interface: Option<&str>) -> Manifest {
        let uses = match interface {
            Some(interface) => {
                format!("{{\"interface\": \"{interface}\", \"need\": \"optional\"}}")
            }
            None => format!("{{\"socket\": \"{socket}\", \"need\": \"optional\"}}"),
        };
        // The template's one program is named for the last part of the id.
        let program = id.rsplit('.').next().unwrap_or(id);
        let text = manifest::bundle::template(id, "A user", "Example, Inc.", "MIT").replace(
            "\"permissions\": {}",
            &format!(
                "\"services\": [{{\"name\": \"{program}\", \"program\": \"{program}\"}}], \
                 \"uses\": [{uses}], \"permissions\": {{}}"
            ),
        );
        manifest::bundle::from_json(&text).unwrap()
    }

    /// A provider of the socket `api` and the interface
    /// `org.example.notes/1`.
    fn provider() -> Manifest {
        let text = manifest::bundle::template("org.example.notes", "Notes", "Example, Inc.", "MIT")
            .replace(
                "\"permissions\": {}",
                "\"services\": [{\"name\": \"notes\", \"program\": \"notes\", \"sockets\": \
                 [{\"path\": \"api\"}]}], \"provides\": [{\"socket\": \"api\", \"to\": \"anyone\"}, \
                 {\"interface\": \"org.example.notes/1\", \"to\": \"anyone\"}], \"permissions\": {}",
            );
        manifest::bundle::from_json(&text).unwrap()
    }

    #[test]
    fn a_provider_is_used_by_the_bundles_of_its_place_that_name_what_it_provides() {
        let provider = provider();
        let by_socket = user_of("org.example.reader", "org.example.notes/api", None);
        let by_interface = user_of("org.example.writer", "", Some("org.example.notes/1"));
        let other_socket = user_of("org.example.other", "org.example.notes/web", None);
        let other_interface = user_of("org.example.newer", "", Some("org.example.notes/2"));
        let unrelated = user_of("org.example.mail", "org.example.smtp/out", None);
        let all = [&by_socket, &by_interface, &other_socket, &other_interface, &unrelated];
        let rows: Vec<(String, String)> =
            dependents(&provider, all).into_iter().map(|d| (d.id, d.what)).collect();
        assert_eq!(
            rows,
            [
                ("org.example.reader".to_string(), "org.example.notes/api".to_string()),
                ("org.example.writer".to_string(), "org.example.notes/1".to_string()),
            ]
        );
        // None of the others use it, and it does not use itself.
        assert!(dependents(&provider, [&other_socket, &unrelated, &provider]).is_empty());
        assert!(dependents(&provider, std::iter::empty()).is_empty());
        // A bundle that names two things it provides has a row for each.
        let both = user_of("org.example.reader", "org.example.notes/api", None);
        let again = user_of("org.example.reader", "", Some("org.example.notes/1"));
        let mut twice = both.clone();
        twice.uses.extend(again.uses.clone());
        let rows = dependents(&provider, [&twice]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].what, "org.example.notes/1");
        assert_eq!(rows[1].what, "org.example.notes/api");
        assert_eq!(rows[1].name, "A user");
    }

    #[test]
    fn a_service_starts_when_its_file_says_so_and_a_bundle_with_none_has_none() {
        let provider = provider();
        let say = |started: &[String]| {
            let installation = Installation {
                installed: 1,
                folder: "/applications/org.example.notes",
                data: "data",
                data_size: None,
                previous: None,
                held: false,
                running: false,
                withdrawn: None,
                started,
                used_by: &[],
                developed: Some(DevelopedIn { path: "/users/alex/notes".into(), there: true }),
            };
            let facts = Facts {
                manifest: &provider,
                key: &SecretKey::generate(&[5u8; 40]).unwrap().public(),
                trust: &Trust::Unknown,
                place: Place::Everyone,
                files: 1,
                bytes: 1,
                replaces: None,
                flaws: None,
                all_flaws: true,
            };
            serde_json::to_value(details(&facts, &[], &installation)).unwrap()
        };
        let off = say(&[]);
        assert_eq!(
            off["service_list"][0],
            serde_json::json!({"name": "notes", "account": "notes", "start": "off"})
        );
        let on = say(&["notes".to_string()]);
        assert_eq!(on["service_list"][0]["start"], "on");
        assert_eq!(on["license"], "MIT");
        assert_eq!(on["provides"][0], serde_json::json!({"interface": null, "socket": "api"}));
        assert_eq!(on["used_by"], serde_json::json!([]));
    }

    #[test]
    fn a_text_is_shown_on_one_line_as_far_as_it_fits() {
        assert_eq!(shown("a\tb\u{7}c", 10), "a b c");
        assert_eq!(shown("a\u{202e}b\u{200b}c", 10), "a b c");
        assert_eq!(shown("abcdefghijk", 8), "abcde...");
        assert_eq!(shown("abcdefgh", 8), "abcdefgh");
    }
}
