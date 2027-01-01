// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo permissions`: what the app asks people for, what it was refused
//! and what it has not used.
//!
//! The app asks in the `[permissions]` table of its `bundle.toml`, each
//! permission with the reason people read under the system's own words for
//! it. A permission that takes more than a reason, such as ports, is a
//! table with `why` beside the rest. The file is read and changed with its
//! comments and order kept. What runs have shown is in [`crate::advice`].

use std::path::{Path, PathBuf};

use app_build::bundle;
use app_build::{Error, Result};
use manifest::bundle::permissions::{self, Permission, Takes};
use serde_json::json;
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

use crate::Env;
use crate::advice::{Advice, Place, Refusal};
use crate::cli::{Command, Given, Group, flag, nearest};
use crate::outside;
use crate::project::init::with_line_ends_of;
use crate::say::{Say, Tone, printable, wrap};
use crate::work;

/// `dukovo permissions`.
pub const PERMISSIONS: Command = Command {
    name: "permissions",
    group: Some(Group::Write),
    operands: "",
    brief: "what it asks for, uses and was refused",
    help: "Lists what bundle.toml asks for, each with what people read, and what the\n\
           app's last runs were refused without asking and have not used.",
    flags: &[],
    words: &[ADD, REMOVE],
    run: Some(list),
};

const ADD: Command = Command {
    name: "add",
    group: None,
    operands: "NAME",
    brief: "ask for one more, with its reason",
    help: "Writes the permission NAME into bundle.toml. People read the reason when the\n\
           app asks, so it says what the app does with it. Without --why, the reason is\n\
           asked for.",
    flags: &[flag("why", Some("WORDS"), "the reason people will read")],
    words: &[],
    run: Some(add),
};

const REMOVE: Command = Command {
    name: "remove",
    group: None,
    operands: "NAME",
    brief: "stop asking for one",
    help: "Takes the permission NAME out of bundle.toml.",
    flags: &[],
    words: &[],
    run: Some(remove),
};

/// Far more than a `bundle.toml` written by a person holds.
pub const BUNDLE_MOST: u64 = 1 << 16;

/// More than there are permissions; a file that asks for more is cut.
const ASKED_MOST: usize = 128;

/// A reason is one line of a manifest, which takes this many characters.
const WHY_MOST: usize = 200;

/// A name of a permission or an app is shorter than this.
const NAME_MOST: usize = 100;

/// The column a permission's name takes, with the space after it.
const NAME_COLUMN: usize = 18;

/// The width of what stands beside a name, so that a line fits 80 columns.
const TEXT_WIDTH: usize = 80 - 2 - NAME_COLUMN;

/// A permission `bundle.toml` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Its name.
    pub name: String,
    /// The reason people read.
    pub why: Option<String>,
    /// What else it takes, a line each: `ports = [80]`.
    pub takes: Vec<String>,
}

/// The `bundle.toml` of the app in `folder`, as it is written.
///
/// # Errors
///
/// If it cannot be read, or is no TOML.
pub fn read_bundle(folder: &Path) -> Result<DocumentMut> {
    let path = folder.join(bundle::FILE);
    outside::read(&path, BUNDLE_MOST)?
        .parse()
        .map_err(|why| Error::new(format!("{}: {why}", path.display())))
}

/// The text of the top key `name` of a `bundle.toml`.
#[must_use]
pub fn text_of(document: &DocumentMut, name: &str) -> Option<String> {
    Some(printable(document.get(name)?.as_str()?, NAME_MOST))
}

/// What `document` asks for, in the order written.
#[must_use]
pub fn asked(document: &DocumentMut) -> Vec<Asked> {
    let mut all = Vec::new();
    if let Some(table) = document.get("permissions").and_then(Item::as_table_like) {
        collect(table, "", &mut all);
    }
    all.truncate(ASKED_MOST);
    all
}

/// Puts the permissions of `table` into `all`. TOML reads an unquoted
/// `network.outbound = ...` as a table `network` with a key `outbound`, so
/// a table that is no permission's own is looked into.
fn collect(table: &dyn TableLike, prefix: &str, all: &mut Vec<Asked>) {
    for (key, item) in table.iter() {
        let name = format!("{prefix}{}", printable(key, NAME_MOST));
        match item.as_table_like() {
            Some(inner) if is_namespace(&name, inner) => {
                collect(inner, &format!("{name}."), all);
            }
            Some(inner) => {
                let why = inner.get("why").and_then(Item::as_str);
                let takes = inner
                    .iter()
                    .filter(|(key, _)| !matches!(*key, "why" | "need"))
                    .map(|(key, value)| {
                        let value = value.clone().into_value().map(|value| value.to_string());
                        let line = format!("{key} = {}", value.unwrap_or_default().trim());
                        printable(&line, WHY_MOST)
                    })
                    .collect();
                all.push(Asked { name, why: why.map(|why| printable(why, WHY_MOST)), takes });
            }
            None => {
                let why = item.as_str().map(|why| printable(why, WHY_MOST));
                all.push(Asked { name, why, takes: Vec::new() });
            }
        }
    }
}

/// Whether the table at `name` only groups names, such as `network`, and
/// is not what one permission takes. A name has at most three parts.
fn is_namespace(name: &str, table: &dyn TableLike) -> bool {
    permissions::find(name).is_none() && !table.contains_key("why") && name.split('.').count() < 3
}

/// The keys that lead from `table` to the permission `name`, whichever way
/// it is written.
fn keys_of(table: &dyn TableLike, name: &str) -> Option<Vec<String>> {
    if table.contains_key(name) {
        return Some(vec![name.to_string()]);
    }
    name.match_indices('.').find_map(|(at, _)| {
        let (first, rest) = (&name[..at], &name[at + 1..]);
        let mut keys = keys_of(table.get(first)?.as_table_like()?, rest)?;
        keys.insert(0, first.to_string());
        Some(keys)
    })
}

/// What writing a permission did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Added,
    Changed,
    Kept,
}

/// Writes `name` with the reason `why` into `document`.
fn write(document: &mut DocumentMut, name: &str, why: &str) -> Result<Change> {
    if !document.contains_key("permissions") {
        let mut table = Table::new();
        table.decor_mut().set_prefix("\n");
        document.insert("permissions", Item::Table(table));
    }
    let not_a_table = || {
        Error::new(format!("`permissions` in {} is not a table", bundle::FILE))
            .hint("It is written `[permissions]`, with a line for each below.")
    };
    let item = document.get_mut("permissions").ok_or_else(not_a_table)?;
    // A table that only subtables have made gets a header of its own.
    if let Item::Table(table) = item {
        table.set_implicit(false);
    }
    let mut table = item.as_table_like_mut().ok_or_else(not_a_table)?;
    let Some(keys) = keys_of(table, name) else {
        table.insert(name, toml_edit::value(why));
        return Ok(Change::Added);
    };
    let (last, above) = keys.split_last().ok_or_else(not_a_table)?;
    for key in above {
        table = table.get_mut(key).and_then(Item::as_table_like_mut).ok_or_else(not_a_table)?;
    }
    let entry = table.get_mut(last).ok_or_else(not_a_table)?;
    let slot = match entry.as_table_like_mut() {
        Some(more) => {
            if !more.contains_key("why") {
                more.insert("why", toml_edit::value(why));
                return Ok(Change::Changed);
            }
            more.get_mut("why").ok_or_else(not_a_table)?
        }
        None => entry,
    };
    if slot.as_str() == Some(why) {
        return Ok(Change::Kept);
    }
    let mut value = Value::from(why);
    if let Some(old) = slot.as_value() {
        // The spaces and the comment around the old reason stay.
        *value.decor_mut() = old.decor().clone();
    }
    *slot = Item::Value(value);
    Ok(Change::Changed)
}

/// Takes `name` out of `table`, and the tables of a dotted name that it
/// leaves empty. Whether it was there.
fn take(table: &mut dyn TableLike, name: &str) -> bool {
    if table.remove(name).is_some() {
        return true;
    }
    for (at, _) in name.match_indices('.') {
        let (first, rest) = (&name[..at], &name[at + 1..]);
        let Some(inner) = table.get_mut(first).and_then(Item::as_table_like_mut) else { continue };
        if take(inner, rest) {
            if inner.is_empty() {
                table.remove(first);
            }
            return true;
        }
    }
    false
}

/// The permission `name`, one that this Dukovo gives.
fn known(name: &str) -> Result<&'static Permission> {
    let shown = printable(name, NAME_MOST);
    if let Some(permission) = permissions::find(name) {
        return match permission.reserved_until {
            None => Ok(permission),
            Some(release) => Err(Error::new(format!(
                "`{shown}` comes with Dukovo {release}, and no app can ask for it yet"
            ))),
        };
    }
    let names = || {
        permissions::LIST
            .iter()
            .filter(|permission| permission.reserved_until.is_none())
            .map(|permission| permission.name)
    };
    // A part of a name, such as `clipboard`, is nearer than any typing
    // slip.
    let near = nearest(name, names())
        .or_else(|| names().find(|known| name.len() > 2 && known.contains(name)));
    let hint = match near {
        Some(near) => format!("Is it `{near}`?"),
        None => format!(
            "There are these:\n{}",
            wrap(&names().collect::<Vec<_>>().join(", "), 76).join("\n")
        ),
    };
    Err(Error::new(format!("there is no permission `{shown}`")).hint(hint))
}

/// The line a permission that takes more than a reason is written as.
fn takes_more(name: &str, takes: Takes) -> Option<(&'static str, String)> {
    let (key, example) = match takes {
        Takes::Nothing => return None,
        Takes::PersonalFolders => ("folders", "{ documents = \"read\" }"),
        Takes::SharedFolders => ("folders", "{ projects = \"read\" }"),
        Takes::Ports => ("ports", "[8080]"),
        Takes::Apps => ("apps", "[\"org.example.other\"]"),
    };
    Some((key, format!("\"{name}\" = {{ why = \"...\", {key} = {example} }}")))
}

/// The reason to write: that of `--why`, or what the person answers.
fn reason(say: Say, name: &str, given: Option<&str>) -> Result<String> {
    let typed = match given {
        Some(why) => Some(why.to_string()),
        None => say.ask("Why does it need this? People see your words when the app asks."),
    };
    let missing = || {
        Error::new("the reason is missing")
            .hint(format!("dukovo permissions add {name} --why \"What the app does with it.\""))
    };
    let why = typed.ok_or_else(missing)?;
    let why = why.trim();
    if why.is_empty() {
        return Err(missing());
    }
    if why.chars().any(char::is_control) || why.chars().count() > WHY_MOST {
        return Err(Error::new(format!("the reason is one line of at most {WHY_MOST} characters")));
    }
    Ok(why.to_string())
}

/// What people read when the app asks: the system's words for the
/// permission, then the app's.
fn people_read(permission: &Permission, why: &str) -> String {
    format!("{}. {why}", permission.lets)
}

fn save(folder: &Path, document: &DocumentMut) -> Result<()> {
    let path = folder.join(bundle::FILE);
    let old = outside::read(&path, BUNDLE_MOST)?;
    outside::replace(&path, with_line_ends_of(&old, document.to_string()).as_bytes())
}

fn add(env: &Env, given: &Given) -> Result<()> {
    let name = given.only_operand("the permission's name")?;
    let permission = known(name)?;
    let folder = work::app_folder(env)?;
    let why = reason(env.say, permission.name, given.value("why"))?;
    add_to(env.say, &folder, permission, &why)
}

fn add_to(say: Say, folder: &Path, permission: &Permission, why: &str) -> Result<()> {
    let name = permission.name;
    let mut document = read_bundle(folder)?;
    let change = write(&mut document, name, why)?;
    if change != Change::Kept {
        save(folder, &document)?;
    }
    let (state, text) = match change {
        Change::Added => ("added", format!("{name} to {}. People will read:", bundle::FILE)),
        Change::Changed => ("changed", format!("{name} in {}. People will read:", bundle::FILE)),
        Change::Kept => ("kept", format!("{name} is there already. People will read:")),
    };
    let read = people_read(permission, why);
    say.news(
        Tone::Good,
        state,
        &text,
        &[("permission", name.into()), ("why", why.into()), ("read", read.clone().into())],
    );
    say.lines(&format!("  \"{read}\""));
    let has = asked(&document).into_iter().find(|asked| asked.name == name);
    if let Some((key, line)) = takes_more(name, permission.takes)
        && !has.is_some_and(|asked| asked.takes.iter().any(|takes| takes.starts_with(key)))
    {
        say.news(
            Tone::Notice,
            "missing",
            &format!("{name} also names its {key}. Write it so in {}:", bundle::FILE),
            &[("permission", name.into()), ("needs", key.into())],
        );
        say.lines(&format!("  {line}"));
    }
    Ok(())
}

fn remove(env: &Env, given: &Given) -> Result<()> {
    let name = given.only_operand("the permission's name")?;
    let folder = work::app_folder(env)?;
    remove_from(env.say, &folder, name)
}

fn remove_from(say: Say, folder: &Path, name: &str) -> Result<()> {
    let mut document = read_bundle(folder)?;
    let taken = document
        .get_mut("permissions")
        .and_then(Item::as_table_like_mut)
        .is_some_and(|table| take(table, name));
    if !taken {
        // A name that is no permission is a slip worth its own words.
        let permission = known(name)?;
        return Err(Error::new(format!("{} does not ask for {}", bundle::FILE, permission.name))
            .hint("`dukovo permissions` lists what it asks for."));
    }
    save(folder, &document)?;
    let text = format!("{} from {}", printable(name, NAME_MOST), bundle::FILE);
    say.news(Tone::Good, "removed", &text, &[("permission", name.into())]);
    Ok(())
}

fn list(env: &Env, _given: &Given) -> Result<()> {
    let folder = work::app_folder(env)?;
    let document = read_bundle(&folder)?;
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    let advice = Advice::read(&folder, target.as_deref())?;
    let app = text_of(&document, "name").unwrap_or_else(|| "The app".to_string());
    let asked = asked(&document);
    env.say.lines(&asked_report(env.say, &app, &asked));
    for one in &asked {
        let lets = permissions::find(&one.name).map(|permission| permission.lets);
        env.say.object(&json!({
            "kind": "asks", "permission": one.name, "words": lets,
            "why": one.why, "takes": one.takes,
        }));
    }
    if let Some(advice) = advice {
        report_advice(env.say, &app, &asked, &advice);
    }
    Ok(())
}

/// `1 thing`, `2 things`.
fn things(count: usize) -> String {
    format!("{count} {}", if count == 1 { "thing" } else { "things" })
}

/// A permission's name in its column, then `lines` beside and below it.
fn entry(say: Say, name: &str, lines: &[String]) -> String {
    let below = " ".repeat(2 + NAME_COLUMN);
    let mut text = format!("  {}", say.tone(Tone::Notice, name));
    let mut lines = lines.iter();
    // A name as wide as its column leaves the line to itself.
    if name.len() < NAME_COLUMN
        && let Some(first) = lines.next()
    {
        text.push_str(&" ".repeat(NAME_COLUMN - name.len()));
        text.push_str(first);
    }
    for line in lines {
        text.push('\n');
        text.push_str(&below);
        text.push_str(line);
    }
    text
}

/// What `bundle.toml` asks for, for a person.
fn asked_report(say: Say, app: &str, asked: &[Asked]) -> String {
    if asked.is_empty() {
        return format!("{app} asks for nothing.");
    }
    let mut text = format!("{app} asks for {}:\n", say.tone(Tone::Strong, &things(asked.len())));
    for one in asked {
        let mut lines = match permissions::find(&one.name) {
            Some(permission) if permission.reserved_until.is_none() => {
                wrap(&format!("{}.", permission.lets), TEXT_WIDTH)
            }
            _ => vec![say.tone(Tone::Bad, "not a permission of this Dukovo")],
        };
        match &one.why {
            Some(why) => lines.extend(wrap(why, TEXT_WIDTH)),
            None => lines.push(say.tone(Tone::Notice, "no reason is written")),
        }
        lines.extend(one.takes.iter().cloned());
        text.push('\n');
        text.push_str(&entry(say, &one.name, &lines));
    }
    text
}

/// Says what runs of the app `app` showed: what it was refused without
/// asking for it, and what it asks for and has not used. A refusal of what
/// it asks for is a person who said no, which an app lives with, unless the
/// permission is of certain ports, folders or apps: then another of them
/// may be what was refused.
pub fn report_advice(say: Say, app: &str, asked: &[Asked], advice: &Advice) {
    let names = || asked.iter().map(|one| one.name.as_str());
    let refused: Vec<&Refusal> = advice
        .refusals
        .iter()
        .filter(|refusal| asked_of(asked, refusal).is_none_or(|asked| !asked.takes.is_empty()))
        .collect();
    let unused = advice.unused(names());
    if !refused.is_empty() {
        say.lines(&refused_report(say, app, asked, &refused));
    }
    for refusal in refused {
        let Refusal { permission, words, count, place } = refusal;
        say.object(&json!({
            "kind": "refused", "permission": permission, "words": words, "count": count,
            "file": place.as_ref().map(|place| &place.file),
            "line": place.as_ref().map(|place| place.line),
        }));
    }
    if !unused.is_empty() {
        say.lines(&unused_report(say, app, &unused));
    }
    for (name, runs) in unused {
        say.object(&json!({"kind": "unused", "permission": name, "runs": runs}));
    }
}

/// The permission of `asked` that `refusal` was of, if the app asks for it.
fn asked_of<'a>(asked: &'a [Asked], refusal: &Refusal) -> Option<&'a Asked> {
    asked.iter().find(|asked| asked.name == refusal.permission)
}

fn refused_report(say: Say, app: &str, asked: &[Asked], refused: &[&Refusal]) -> String {
    let mut text = format!(
        "\n{app} was refused {} it did not ask for:\n",
        say.tone(Tone::Strong, &things(refused.len()))
    );
    for refusal in refused {
        let mut lines = vec![match refusal.count {
            0 | 1 => refusal.words.clone(),
            count => format!("{} ({count} times)", refusal.words),
        }];
        if let Some(Place { file, line }) = &refusal.place {
            lines.push(say.tone(Tone::Place, &format!("{file}:{line}")));
        }
        if let Some(asked) = asked_of(asked, refusal) {
            lines.push("bundle.toml asks for only this, so add what is missing:".into());
            lines.extend(asked.takes.iter().cloned());
        } else {
            lines.push(format!("dukovo permissions add {} --why \"...\"", refusal.permission));
        }
        text.push('\n');
        text.push_str(&entry(say, &refusal.permission, &lines));
    }
    text
}

fn unused_report(say: Say, app: &str, unused: &[(&str, usize)]) -> String {
    // What is said of all of them is true of the one asked for last.
    let runs = unused.iter().map(|(_, runs)| *runs).min().unwrap_or_default();
    let runs = if runs == 1 { "run".to_string() } else { format!("{runs} runs") };
    let mut text = format!(
        "\n{app} asks for {} it has not used in its last {runs}:\n",
        say.tone(Tone::Strong, &things(unused.len()))
    );
    for (name, _) in unused {
        text.push('\n');
        text.push_str(&entry(say, name, &[format!("dukovo permissions remove {name}")]));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;
    use crate::say::{Form, hold};

    const BUNDLE: &str = "\
# The app's ID.
id = \"org.example.notes\"
name = \"Notes\"

[permissions]
# Kept notes go to the server.
\"network.outbound\" = \"Syncs your notes with your own server.\" # mine

[permissions.\"network.listen\"]
why = \"Lets your phone send a note.\"
ports = [8080]

[files]
extra = \"data\"
";

    fn document(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    fn names(text: &str) -> Vec<String> {
        asked(&document(text)).into_iter().map(|asked| asked.name).collect()
    }

    fn plain() -> Say {
        Say::new(Form::Quiet, false)
    }

    #[test]
    fn both_forms_of_a_permission_and_unquoted_names_are_read() {
        let all = asked(&document(BUNDLE));
        assert_eq!(all[0].name, "network.outbound");
        assert_eq!(all[0].why.as_deref(), Some("Syncs your notes with your own server."));
        assert_eq!(all[1].takes, ["ports = [8080]"]);
        assert_eq!(
            names(
                "[permissions]\nnetwork.outbound = \"a\"\nnotifications = \"b\"\n\
                 files.folder = { why = \"c\", folders = { documents = \"read\" } }\n"
            ),
            ["network.outbound", "notifications", "files.folder"]
        );
        assert!(asked(&document("name = \"x\"\n")).is_empty());
    }

    #[test]
    fn adding_keeps_every_comment_and_the_order() {
        let mut changed = document(BUNDLE);
        assert_eq!(write(&mut changed, "notifications", "Reminds you.").unwrap(), Change::Added);
        assert_eq!(
            changed.to_string(),
            BUNDLE.replace("# mine\n", "# mine\nnotifications = \"Reminds you.\"\n")
        );
    }

    #[test]
    fn a_reason_is_changed_in_place_in_either_form() {
        let mut changed = document(BUNDLE);
        assert_eq!(write(&mut changed, "network.outbound", "Syncs.").unwrap(), Change::Changed);
        assert_eq!(write(&mut changed, "network.listen", "Listens.").unwrap(), Change::Changed);
        assert_eq!(write(&mut changed, "network.listen", "Listens.").unwrap(), Change::Kept);
        assert_eq!(
            changed.to_string(),
            BUNDLE
                .replace("\"Syncs your notes with your own server.\"", "\"Syncs.\"")
                .replace("\"Lets your phone send a note.\"", "\"Listens.\"")
        );
        let mut dotted = document("[permissions]\nnetwork.outbound = \"a\"\n");
        assert_eq!(write(&mut dotted, "network.outbound", "b").unwrap(), Change::Changed);
        assert_eq!(dotted.to_string(), "[permissions]\nnetwork.outbound = \"b\"\n");
    }

    #[test]
    fn a_name_with_a_dot_is_written_as_one_key_under_a_new_header() {
        let mut changed = document("id = \"a.b\"\n");
        write(&mut changed, "network.outbound", "Syncs.").unwrap();
        assert_eq!(
            changed.to_string(),
            "id = \"a.b\"\n\n[permissions]\n\"network.outbound\" = \"Syncs.\"\n"
        );
        let why = write(&mut document("permissions = 3\n"), "display", "x").unwrap_err();
        assert!(why.message.contains("is not a table"), "{why}");
    }

    #[test]
    fn removing_takes_the_one_permission_in_every_way_of_writing_it() {
        let folder = Scratch::new("permissions-remove");
        folder.write("bundle.toml", BUNDLE);
        remove_from(plain(), &folder.0, "network.listen").unwrap();
        let left = folder.text("bundle.toml");
        assert!(!left.contains("8080") && left.contains("# mine") && left.contains("[files]"));
        folder.write(
            "bundle.toml",
            "[permissions]\nnetwork.outbound = \"a\"\nnotifications = \"b\"\n",
        );
        remove_from(plain(), &folder.0, "network.outbound").unwrap();
        assert_eq!(folder.text("bundle.toml"), "[permissions]\nnotifications = \"b\"\n");
        let why = remove_from(plain(), &folder.0, "display").unwrap_err();
        assert_eq!(why.message, "bundle.toml does not ask for display");
    }

    #[test]
    fn adding_writes_the_file() {
        let folder = Scratch::new("permissions-add");
        folder.write("bundle.toml", "name = \"Notes\"\n\n[permissions]\n");
        add_to(plain(), &folder.0, known("notifications").unwrap(), "Reminds you.").unwrap();
        assert_eq!(
            folder.text("bundle.toml"),
            "name = \"Notes\"\n\n[permissions]\nnotifications = \"Reminds you.\"\n"
        );
    }

    #[test]
    fn an_unknown_name_gives_the_nearest_and_a_later_one_its_release() {
        for (name, near) in [
            ("notification", "notifications"),
            ("network.outbond", "network.outbound"),
            ("clipboard", "clipboard.read"),
        ] {
            let why = known(name).unwrap_err();
            assert_eq!(why.hint.unwrap(), format!("Is it `{near}`?"));
        }
        let all = known("zzz").unwrap_err().hint.unwrap();
        assert!(all.starts_with("There are these:\n") && all.contains("notifications,"));
        assert!(known("devices.camera").unwrap_err().message.contains("comes with Dukovo"));
    }

    #[test]
    fn a_reason_is_asked_of_nobody_when_nobody_is_there() {
        let why = reason(plain(), "notifications", None).unwrap_err();
        assert!(why.hint.unwrap().contains("dukovo permissions add notifications --why"));
        assert!(reason(plain(), "display", Some("  ")).is_err());
        assert!(reason(plain(), "display", Some("a\nb")).is_err());
        assert!(reason(plain(), "display", Some(&"a".repeat(201))).is_err());
        assert_eq!(reason(plain(), "display", Some(" Shows. ")).unwrap(), "Shows.");
    }

    #[test]
    fn a_permission_that_takes_more_says_how_it_is_written() {
        let (key, line) = takes_more("network.listen", Takes::Ports).unwrap();
        assert_eq!(key, "ports");
        let written = asked(&document(&format!("[permissions]\n{line}\n")));
        assert_eq!(written[0].name, "network.listen");
        assert!(takes_more("notifications", Takes::Nothing).is_none());
    }

    #[test]
    fn a_no_is_left_out_and_a_port_not_asked_for_is_told() {
        let refusal = |permission: &str| Refusal {
            permission: permission.into(),
            words: "listen on port 9090".into(),
            count: 1,
            place: None,
        };
        let advice = Advice {
            refusals: vec![refusal("network.outbound"), refusal("network.listen")],
            ..Advice::default()
        };
        let asked = asked(&document(BUNDLE));
        let ((), said) = hold(|| {
            report_advice(Say::uncolored(Form::Lines), "Notes", &asked, &advice);
        });
        let said = said.join("\n");
        assert!(said.contains("network.listen") && said.contains("ports = [8080]"), "{said}");
        assert!(!said.contains("network.outbound"), "{said}");
    }

    #[test]
    fn a_change_takes_the_place_of_the_file_and_is_never_written_into_it() {
        let folder = Scratch::new("permissions-whole");
        folder.write(bundle::FILE, BUNDLE);
        let before = folder.0.join("before");
        std::fs::hard_link(folder.0.join(bundle::FILE), &before).unwrap();
        save(&folder.0, &document("id = \"org.example.notes\"\n")).unwrap();
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(&folder.0.join(bundle::FILE)), "id = \"org.example.notes\"\n");
        assert_eq!(read(&before), BUNDLE);
    }

    #[test]
    fn the_list_shows_what_people_read_what_was_refused_and_what_is_unused() {
        let say = plain();
        let all = asked(&document(
            "[permissions]\nnotifications = \"Reminds you of a note.\"\n\
             \"clipboard.read\" = \"Pastes.\"\n",
        ));
        assert_eq!(
            asked_report(say, "Notes", &all),
            "Notes asks for 2 things:\n\n\
             \x20 notifications     Show notifications.\n\
             \x20                   Reminds you of a note.\n\
             \x20 clipboard.read    Read the clipboard while not in front.\n\
             \x20                   Pastes."
        );
        let refusal = Refusal {
            permission: "network.outbound".into(),
            words: "connect to sync.example.org, port 443".into(),
            count: 1,
            place: Some(Place { file: "src/sync.rs".into(), line: 41 }),
        };
        assert_eq!(
            refused_report(say, "Notes", &[], &[&refusal]),
            "\nNotes was refused 1 thing it did not ask for:\n\n\
             \x20 network.outbound  connect to sync.example.org, port 443\n\
             \x20                   src/sync.rs:41\n\
             \x20                   dukovo permissions add network.outbound --why \"...\""
        );
        let listen = Refusal {
            permission: "network.listen".into(),
            words: "listen on port 9090".into(),
            count: 2,
            place: None,
        };
        assert_eq!(
            refused_report(say, "Notes", &asked(&document(BUNDLE)), &[&listen]),
            "\nNotes was refused 1 thing it did not ask for:\n\n\
             \x20 network.listen    listen on port 9090 (2 times)\n\
             \x20                   bundle.toml asks for only this, so add what is missing:\n\
             \x20                   ports = [8080]"
        );
        assert_eq!(
            unused_report(say, "Notes", &[("clipboard.read", 5)]),
            "\nNotes asks for 1 thing it has not used in its last 5 runs:\n\n\
             \x20 clipboard.read    dukovo permissions remove clipboard.read"
        );
    }

    #[test]
    fn a_bundle_toml_with_crlf_line_ends_keeps_them() {
        let folder = Scratch::new("permissions-crlf");
        folder.write("bundle.toml", &BUNDLE.replace('\n', "\r\n"));
        let mut changed = document(BUNDLE);
        changed["name"] = toml_edit::value("Other");
        save(&folder.0, &changed).unwrap();
        let text = folder.text("bundle.toml");
        assert_eq!(text.matches("\r\n").count(), text.matches('\n').count(), "{text:?}");
    }
}
