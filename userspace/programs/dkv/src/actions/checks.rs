// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the build checks of a folder that the derive cannot see: a derive
//! reads one group at a time, and the folder of another language may have
//! been written by a tool that checks less.
//!
//! [`marks`] holds each entry of a file to the format's own words, internal
//! commands included. [`offers`] holds what a client is offered to the
//! rules of its marks.

use std::collections::BTreeSet;

use manifest::bundle::actions::{
    ALWAYS_ASKED, ActionKind, DESCRIPTION_MAX, NameClash, OWN_TOOLS, SENDING, TOOL_NAME_MAX,
    is_kebab, name_clashes,
};
use manifest::unseen::hides_characters;

use super::folder::{Entry, Folder, Group, Type};
use super::offered::{Offered, always_ask, listed, reserved};
use super::schema::{Schemas, one_line};
use super::shortcut::{self, Shortcut};
use super::{Finding, Findings};

/// The flags the format has.
const FLAGS: [&str; 12] = [
    "destructive",
    "confirm",
    "always-ask",
    "view",
    "local",
    "long",
    "not-scriptable",
    "no-merge",
    "sensitive",
    "private",
    "bridge",
    "while-locked",
];

/// Every entry of a group with its ID, internal commands included.
pub(super) fn entries(group: &Group) -> impl Iterator<Item = (String, &Entry)> {
    let internal = group.internal.iter();
    let internal = internal.map(|(name, entry)| (format!("{}.{name}", group.prefix), entry));
    offered(group).chain(internal)
}

/// Every entry of a group that is not internal, with its ID.
fn offered(group: &Group) -> impl Iterator<Item = (String, &Entry)> {
    [&group.commands, &group.queries, &group.prompts]
        .into_iter()
        .flatten()
        .map(|(name, entry)| (format!("{}.{name}", group.prefix), entry))
}

/// Checks the words of every entry, and what the groups have together.
/// `released` holds the prefixes of the last release.
pub(super) fn marks(
    folders: &[Folder],
    schemas: Schemas<'_>,
    released: &BTreeSet<&str>,
    findings: &mut Findings,
) {
    prefixes(folders, released, findings);
    for folder in folders {
        for group in &folder.groups {
            for (id, entry) in entries(group) {
                words(&id, entry, findings);
            }
            for (name, entry) in &group.internal {
                arguments(&format!("{}.{name}", group.prefix), entry, true, findings);
            }
            for (id, entry) in offered(group) {
                arguments(&id, entry, false, findings);
            }
            events(group, schemas, findings);
        }
    }
    shortcuts(folders, findings);
}

/// Refuses a prefix DukUI keeps, and one that two groups have. A prefix the
/// last release had before DukUI kept it is only warned about, so that an
/// update of DukUI stops no app.
fn prefixes(folders: &[Folder], released: &BTreeSet<&str>, findings: &mut Findings) {
    let mut seen = BTreeSet::new();
    for group in folders.iter().flat_map(|folder| &folder.groups) {
        let prefix = group.prefix.as_str();
        let kept = reserved();
        if kept.prefixes.iter().any(|name| name == prefix) || prefix.starts_with(&kept.message_ids)
        {
            let message = format!(
                "The command group `{prefix}` has a prefix DukUI keeps for its own commands \
                 (dukui-reserved(7)). Give the group another with `#[commands(prefix = \"..\")]`."
            );
            findings.push(if released.contains(prefix) {
                Finding::warns("prefix-reserved", message)
            } else {
                Finding::refuses("prefix-reserved", message)
            });
        }
        if !seen.insert(prefix) {
            findings.push(Finding::refuses(
                "prefix-twice",
                format!(
                    "Two command groups of the app and its libraries have the prefix `{prefix}`, so \
                     an ID that begins with it could mean either. Give the app's group another \
                     with `#[commands(prefix = \"..\")]`."
                ),
            ));
        }
    }
}

/// Checks an entry's flags, `uses`, `standard` and `local`.
fn words(id: &str, entry: &Entry, findings: &mut Findings) {
    for flag in entry.flags.iter().filter(|flag| !FLAGS.contains(&flag.as_str())) {
        findings.push(Finding::refuses(
            "flag-unknown",
            format!(
                "{id} has the flag `{}`, which the commands folder does not have. The flags are \
                 {}.",
                flag.escape_debug(),
                FLAGS.join(", ")
            ),
        ));
    }
    let known =
        |used: &&String| SENDING.contains(&used.as_str()) || ALWAYS_ASKED.contains(&used.as_str());
    for used in entry.uses.iter().filter(|used| !known(used)) {
        findings.push(Finding::refuses(
            "uses-unknown",
            format!(
                "{id} names `{}` in its `uses`, which is no permission there. Name one of {}, {}.",
                used.escape_debug(),
                SENDING.join(", "),
                ALWAYS_ASKED.join(", ")
            ),
        ));
    }
    if let Some(name) = entry.standard.as_ref().filter(|name| reserved().group_of(name).is_none()) {
        findings.push(Finding::refuses(
            "standard-unknown",
            format!(
                "{id} handles the standard command `{}`, which DukUI does not have. Name one of \
                 dukui-reserved(7), or leave `standard` out.",
                name.escape_debug()
            ),
        ));
    }
    if entry.has("local") && entry.uses_any(&SENDING) {
        let sending = entry.uses.iter().filter(|used| SENDING.contains(&used.as_str()));
        findings.push(Finding::refuses(
            "local-sends",
            format!(
                "{id} is `local`, which promises that its work sends nothing out, and its `uses` \
                 names {}. Remove one of the two.",
                listed(sending.map(String::as_str))
            ),
        ));
    }
}

/// Checks the names of an entry's arguments. An `internal` command may have
/// fields with no name, whose places are their names there: nobody writes
/// them.
fn arguments(id: &str, entry: &Entry, internal: bool, findings: &mut Findings) {
    let is_place = |name: &str| internal && name.bytes().all(|b| b.is_ascii_digit());
    let wrong = |name: &str| !is_kebab(name) && !is_place(name);
    for arg in entry.args.iter().filter(|arg| wrong(&arg.name)) {
        findings.push(Finding::refuses(
            "argument-name",
            format!(
                "{id} has an argument named `{}`. A name that begins with `_` is DukUI's, and any \
                 other is in kebab case, so name the argument's field, such as `note: NoteId`.",
                arg.name.escape_debug()
            ),
        ));
    }
}

/// Refuses an event's field that is no ID: a client is told that something
/// happened to an item, never what the item holds.
fn events(group: &Group, schemas: Schemas<'_>, findings: &mut Findings) {
    let ids = schemas.ids();
    for (name, event) in &group.events {
        for field in &event.fields {
            if !matches!(&field.ty, Type::Named(ty) if ids.contains(ty)) {
                findings.push(Finding::refuses(
                    "event-field",
                    format!(
                        "The event {}.{name} has the field `{}`, which is no ID. A client is told \
                         which item an event is about and nothing the item holds: make the field \
                         an ID, or leave it out.",
                        group.prefix,
                        field.name.escape_debug()
                    ),
                ));
            }
        }
    }
}

/// Warns about keys that commands of two groups share: in a window that
/// has both, one of them runs for the other's keys. Escape is each window's
/// and each pane's own way out, and the innermost that has one takes it.
fn shortcuts(folders: &[Folder], findings: &mut Findings) {
    let way_out = shortcut::parse_sequence("Escape").ok();
    let mut taken: Vec<(Vec<Shortcut>, &str, String)> = Vec::new();
    for group in folders.iter().flat_map(|folder| &folder.groups) {
        let prefix = group.prefix.as_str();
        for (name, entry) in &group.commands {
            let id = format!("{prefix}.{name}");
            for keys in entry.shortcut.iter().chain(entry.bind.keys()) {
                let Ok(chords) = shortcut::parse_sequence(keys) else {
                    findings.push(Finding::refuses(
                        "shortcut-unread",
                        format!(
                            "{id} has the shortcut `{}`, which does not read. Write one such as \
                             `Ctrl+Shift+P`.",
                            keys.escape_debug()
                        ),
                    ));
                    continue;
                };
                if way_out.as_ref() == Some(&chords) {
                    continue;
                }
                match taken.iter().find(|(held, _, _)| *held == chords) {
                    Some((_, other, by)) if *other != prefix => findings.push(Finding::warns(
                        "shortcut-shared",
                        format!(
                            "{by} and {id} both have the shortcut {keys}. In a window that shows \
                             both, only one of them runs: give one of them other keys."
                        ),
                    )),
                    Some(_) => {}
                    None => taken.push((chords, prefix, id.clone())),
                }
            }
        }
    }
}

/// Checks each of `offered`, and their names together. `short` is the
/// app's short name.
pub(super) fn offers(offered: &[Offered<'_>], short: &str, findings: &mut Findings) {
    let queries: BTreeSet<&str> = offered
        .iter()
        .filter(|action| action.kind == ActionKind::Query)
        .map(|action| action.id.as_str())
        .collect();
    for action in offered {
        descriptions(action, findings);
        choices(action, &queries, findings);
        sending(action, findings);
        card(action, findings);
    }
    names(offered, short, findings);
    schedule_send(offered, findings);
}

fn names(offered: &[Offered<'_>], short: &str, findings: &mut Findings) {
    let rename = "Rename it, or keep its variant and name it with `id = \"..\"`.";
    for Offered { id, name, .. } in offered {
        let whole = format!("{short}_{name}");
        if OWN_TOOLS.contains(&whole.as_str()) {
            findings.push(Finding::refuses(
                "name-shared",
                format!(
                    "{id} is `{whole}` to a client, which is the name of a tool of actionsd's \
                     own. {rename}"
                ),
            ));
        }
        let length = whole.len();
        if length > TOOL_NAME_MAX {
            findings.push(Finding::refuses(
                "name-too-long",
                format!(
                    "{id} is `{whole}` to a client, which has {length} characters, and \
                     {TOOL_NAME_MAX} fit in the names that clients take. {rename}"
                ),
            ));
        }
    }
    let written: Vec<&str> = offered.iter().map(|action| action.name.as_str()).collect();
    for clash in name_clashes(short, &written) {
        let id = |i: usize| offered.get(i).map_or("", |action| action.id.as_str());
        findings.push(match clash {
            NameClash::Same(a, b) => Finding::refuses(
                "name-shared",
                format!(
                    "{} and {} are both `{short}_{}` to a client, since `.` and `-` turn into `_` \
                     there. Give one of them another name with `id = \"..\"`.",
                    id(a),
                    id(b),
                    written.get(a).copied().unwrap_or_default()
                ),
            ),
            NameClash::TwoWays(a, b) => Finding::refuses(
                "name-read-two-ways",
                format!(
                    "{} is `{}` to a client, which is also {} with the app's short name `{short}` \
                     in front, so a call could mean either. Give one of them another name with \
                     `id = \"..\"`.",
                    id(a),
                    written.get(a).copied().unwrap_or_default(),
                    id(b)
                ),
            ),
        });
    }
}

/// Holds a description, and those of the arguments, to what a client's
/// model may be handed.
fn descriptions(action: &Offered<'_>, findings: &mut Findings) {
    let id = &action.id;
    let of_arguments = action.entry.args.iter().filter_map(|arg| {
        Some((format!("The argument `{}` of {id}", arg.name), arg.description.as_ref()?))
    });
    let own = action.entry.description.as_ref().map(|text| (id.clone(), text));
    for (whose, text) in own.into_iter().chain(of_arguments) {
        description(&whose, text, DESCRIPTION_MAX, "doc comment", findings);
    }
}

/// Checks one description of `whose`, written in its `place`.
pub(super) fn description(
    whose: &str,
    text: &str,
    max: usize,
    place: &str,
    findings: &mut Findings,
) {
    let text = one_line(text);
    let count = text.chars().count();
    if count > max {
        findings.push(Finding::refuses(
            "description-too-long",
            format!(
                "{whose} has a description of {count} characters, and {max} fit. Shorten its \
                 {place}: a client's model reads every one it is offered."
            ),
        ));
    }
    if hides_characters(&text) {
        findings.push(Finding::refuses(
            "description-characters",
            format!(
                "{whose} has a description with a character that does not show, such as a control \
                 character or one that turns the text's direction. Take it out of its {place}: \
                 a client's model would read what the person cannot see."
            ),
        ));
    }
}

/// Refuses `choices` that names no query a client could ask.
fn choices(action: &Offered<'_>, queries: &BTreeSet<&str>, findings: &mut Findings) {
    for arg in &action.entry.args {
        let Some(query) = &arg.choices else { continue };
        let query = format!("{}.{query}", action.group.prefix);
        if !queries.contains(query.as_str()) {
            findings.push(Finding::refuses(
                "choices-query",
                format!(
                    "The argument `{}` of {} takes its choices from {query}, which is no query a \
                     client may ask. Name one of the owner's queries that is not `private`.",
                    arg.name, action.id
                ),
            ));
        }
    }
}

/// The rules of a command that sends, or could.
fn sending(action: &Offered<'_>, findings: &mut Findings) {
    let (id, entry) = (&action.id, action.entry);
    if action.kind != ActionKind::Command {
        return;
    }
    if entry.has("view") && !entry.has("local") && action.input.takes_link() {
        findings.push(Finding::refuses(
            "view-takes-link",
            format!(
                "{id} is `view` and takes a link, and opening one tells its site what the link \
                 holds. Remove `view`, or mark it `local` if its work opens nothing outside the \
                 app."
            ),
        ));
    }
    let asks = entry.has("confirm") || always_ask(entry) || action.destructive();
    if action.scriptable && action.sends() && !asks {
        findings.push(Finding::suggests(
            "sends-unasked",
            format!(
                "{id} sends data out: its `uses` names {}. Mark it `confirm`, so that the person \
                 sees what leaves before it does.",
                action.sending()
            ),
        ));
    }
}

/// The card a client's call shows places every argument, since what it
/// leaves out the person reads only on a line below it.
fn card(action: &Offered<'_>, findings: &mut Findings) {
    let left_out = &action.entry.card_leaves_out;
    if left_out.is_empty() || !action.scriptable {
        return;
    }
    let message = format!(
        "The `.card` text of {} leaves out {}, which a client may fill. Place it in the text in \
         i18n/en-US",
        action.id,
        listed(left_out.iter().map(String::as_str))
    );
    findings.push(if action.sends() {
        Finding::refuses(
            "card-leaves-out",
            format!("{message}: the command sends data out, so its card has to say all of it."),
        )
    } else {
        Finding::warns("card-leaves-out", format!("{message}, so that the card says all of it."))
    });
}

/// Warns of the shape that lets a client send without being asked about: a
/// command that is always asked about sends, and beside it, in what it
/// sends from, is one a client may call that is not. What that one leaves
/// there waits for the app's own later send.
fn schedule_send(offered: &[Offered<'_>], findings: &mut Findings) {
    let commands = || offered.iter().filter(|action| action.kind == ActionKind::Command);
    for send in commands().filter(|action| action.always_ask() && action.sends()) {
        let beside: Vec<&str> = commands()
            .filter(|other| {
                other.group.prefix == send.group.prefix
                    && other.scriptable
                    && !other.always_ask()
                    && !other.entry.has("view")
            })
            .map(|other| other.id.as_str())
            .collect();
        if !beside.is_empty() {
            findings.push(Finding::warns(
                "schedule-send",
                format!(
                    "{} is always asked about and sends data out, and a client may call {} beside \
                     it with no such card. If what one of these changes is sent later, as a \
                     message in an outbox is, mark it `always_ask` too.",
                    send.id,
                    listed(beside)
                ),
            ));
        }
    }
}
