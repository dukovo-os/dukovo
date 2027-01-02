// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "What an app can use of the system": a table made of
//! `docs/developer/services.toml` and of the list of permissions that the
//! system itself reads (`manifest::bundle::permissions`). A permission
//! without a row is an error, and so is a row whose code no sample or
//! example uses.

use std::path::Path;

use manifest::bundle::permissions::{LIST, Permission, Tier, find};
use serde::Deserialize;

use super::{Page, contents};
use crate::site;
use crate::{Ctx, Error, Result};

/// Where the page is.
pub const PATH: &str = "reference/services";

const FILE: &str = "services.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Services {
    /// What stands before and after the table.
    before: String,
    after: String,
    service: Vec<Service>,
}

/// One thing an app can use, or cannot yet.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Service {
    what: String,
    /// What it is called in an app's code.
    #[serde(default)]
    code: Vec<String>,
    /// The permissions it needs, by their names in the manifest.
    #[serde(default)]
    permission: Vec<String>,
    /// What people are asked, when their permission does not say it.
    asked: Option<String>,
    /// The SDK that brought it. Without one it is not there yet.
    since: Option<String>,
    /// More about it, or what an app does until it is there.
    note: Option<String>,
    /// Its page, as a link of the reference page would give it.
    page: Option<String>,
    /// A sample or an example that uses it, from the top of the tree.
    used_by: Option<String>,
}

/// Reads the table, and says where it and the permissions or the code
/// differ.
pub fn page(ctx: &Ctx) -> Result<(Page, Vec<String>)> {
    let path = Path::new(contents::FOLDER).join(FILE);
    let text = site::read(ctx, &path)?;
    let services: Services = toml::from_str(&text)
        .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
    let code = |file: &str| site::read(ctx, Path::new(file));
    let mut problems = missing(&services.service, LIST);
    for service in &services.service {
        problems.extend(service.problems(&code));
    }
    let mut page = Page::new(
        PATH.to_string(),
        "What an app can use of the system".to_string(),
        "Reference",
        "Reference",
    );
    page.look = super::Look::Wide;
    page.source = Some(path.to_string_lossy().into_owned());
    page.from = contents::FOLDER.into();
    page.names = vec!["services".into(), "permissions".into()];
    let rows: Vec<String> = services.service.iter().map(Service::row).collect();
    page.text = format!(
        "{}\n\n| What | In code | People are asked | Since, and until then |\n|---|---|---|---|\n{}\n\n{}\n",
        services.before.trim(),
        rows.join("\n"),
        services.after.trim()
    );
    let problems = problems.iter().map(|problem| format!("{FILE}: {problem}")).collect();
    Ok((page, problems))
}

/// The permissions that no row is about.
fn missing(services: &[Service], permissions: &[Permission]) -> Vec<String> {
    permissions
        .iter()
        .filter(|permission| {
            !services
                .iter()
                .any(|service| service.permission.iter().any(|name| name == permission.name))
        })
        .map(|permission| {
            format!("the permission {} ({}) has no row", permission.name, permission.lets)
        })
        .collect()
}

impl Service {
    fn problems(&self, code: &dyn Fn(&str) -> Result<String>) -> Vec<String> {
        let mut problems = Vec::new();
        let mut wrong = |what: String| problems.push(format!("{}: {what}", self.what));
        for name in &self.permission {
            match find(name) {
                None => wrong(format!("there is no permission {name}")),
                Some(permission) if permission.reserved_until.is_some() == self.since.is_some() => {
                    wrong(format!(
                        "the row and the permission {name} differ on whether it is there"
                    ));
                }
                Some(_) => {}
            }
        }
        if self.since.is_none() {
            if self.note.is_none() {
                wrong("say in `note` what an app does until it is there".to_string());
            }
            return problems;
        }
        if self.page.is_none() {
            wrong("what is there needs its `page`".to_string());
        }
        let Some(file) = &self.used_by else {
            // A permission alone, such as that of a folder, has no name in
            // an app's code that a sample could show.
            if !self.code.is_empty() {
                wrong("what is there needs a sample or an example in `used-by`".to_string());
            }
            return problems;
        };
        match code(file) {
            Err(error) => wrong(error.to_string()),
            Ok(text) => {
                for name in &self.code {
                    let word = last_name(name);
                    if !text.contains(word) {
                        wrong(format!("{file} does not use {word}"));
                    }
                }
            }
        }
        problems
    }

    fn row(&self) -> String {
        let what = match &self.page {
            Some(page) => format!("[{}]({page})", self.what),
            None => self.what.clone(),
        };
        let code: Vec<String> = self.code.iter().map(|name| format!("`{name}`")).collect();
        let asked = self.asked.clone().unwrap_or_else(|| {
            let tier = self.permission.first().and_then(|name| find(name)).map(|found| found.tier);
            tier.map_or("No", asked).to_string()
        });
        let note = self.note.as_deref().unwrap_or_default();
        let since = match &self.since {
            Some(since) if note.is_empty() => since.clone(),
            Some(since) => format!("{since}. {note}"),
            None => format!("*Not yet.* {note}"),
        };
        format!("| {what} | {} | {asked} | {since} |", code.join(", "))
    }
}

/// What a permission of a tier means for the person, in the table's words.
fn asked(tier: Tier) -> &'static str {
    match tier {
        Tier::AtInstall => "At installing",
        Tier::FirstUse => "Each app, once",
        Tier::Warning => "Each app, once, with a warning",
        Tier::Admin => "An administrator",
        Tier::Always => "No, and each person can turn it off",
        Tier::AtUse => "Each app, as it wants to use it",
    }
}

/// The word of `Cx::notify`, `cx.notify` or `#[command]` that a use of it
/// has in it.
fn last_name(code: &str) -> &str {
    let name = code.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
    name.rsplit(['.', ':']).next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(text: &str) -> Service {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn a_row_says_what_people_are_asked_and_since_when() {
        let row = service(
            "what = \"Network\"\ncode = [\"std::net\"]\npermission = [\"network.outbound\"]\n\
             since = \"1.0\"\npage = \"a.md\"\nused-by = \"a.rs\"\n",
        );
        assert_eq!(row.row(), "| [Network](a.md) | `std::net` | At installing | 1.0 |");
        assert!(row.problems(&|_| Ok("use std::net;".into())).is_empty());
        let unused = row.problems(&|_| Ok("nothing".into()));
        assert_eq!(unused, ["Network: a.rs does not use net"]);
        let camera = service(
            "what = \"Camera\"\npermission = [\"devices.camera\"]\nnote = \"Take a picture file.\"\n",
        );
        assert_eq!(
            camera.row(),
            "| Camera |  | Each app, once | *Not yet.* Take a picture file. |"
        );
        assert!(camera.problems(&|_| Ok(String::new())).is_empty());
    }

    #[test]
    fn a_row_cannot_promise_what_is_not_there() {
        let camera = service(
            "what = \"Camera\"\npermission = [\"devices.camera\"]\nsince = \"1.0\"\npage = \"a\"\n\
             used-by = \"a\"\n",
        );
        assert_eq!(camera.problems(&|_| Ok(String::new())).len(), 1);
        let empty = service("what = \"Camera\"\npermission = [\"devices.lamp\"]\n");
        assert_eq!(empty.problems(&|_| Ok(String::new())).len(), 2);
        let there = "what = \"Folders\"\npermission = [\"files.folder\"]\nsince = \"1.0\"\n";
        let bare = service(there);
        assert_eq!(
            bare.problems(&|_| Ok(String::new())),
            ["Folders: what is there needs its `page`"]
        );
        let named = service(&format!("{there}page = \"a\"\ncode = [\"Cx::x\"]\n"));
        assert_eq!(named.problems(&|_| Ok(String::new())).len(), 1, "no sample");
    }

    #[test]
    fn every_permission_needs_a_row() {
        let only = [service("what = \"A\"\npermission = [\"display\"]\n")];
        assert_eq!(missing(&only, LIST).len(), LIST.len() - 1);
        assert_eq!(last_name("#[command]"), "command");
        assert_eq!(last_name("Cx::notify"), "notify");
    }
}
