// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The first publish of an app: where to, and with which key. The answers
//! are `[publish]` in `bundle.toml`, which the developer sees before they
//! are written.

use app_build::bundle::{FILE, GITHUB};
use app_build::project::Project;
use app_build::{Error, Result};
use serde_json::json;
use toml_edit::{Item, Table, value};

use super::git::Git;
use super::github;
use crate::Env;
use crate::say::Tone;
use crate::{key, outside, permissions};

/// Asks where the app of `project` is published, writes `[publish]` into its
/// `bundle.toml` and offers to commit that.
///
/// # Errors
///
/// If nobody is there to answer what cannot be guessed, or the file cannot
/// be written.
pub fn set_up(env: &Env, project: &Project, git: &Git) -> Result<()> {
    let lines = |to: &str, address: &str| {
        format!(
            "[publish]\nto = \"{to}\"\naddress = \"{address}\"\nkey = \"THE PUBLIC HALF OF YOUR KEY\""
        )
    };
    let missing = || {
        Error::new("bundle.toml does not say where the app is published").hint(format!(
            "Add lines such as these, with the key that `dukovo key` shows:\n{}",
            lines(GITHUB, "https://YOU.github.io/APP/")
        ))
    };
    if super::is_a_job() {
        return Err(missing());
    }
    let key = key::get(env)?;
    key::offer_copy(env, &key)?;
    let (to, address) = match github::remote_of(git)? {
        Some((_, repository)) => (GITHUB.to_string(), address_on_github(env, &repository)?),
        None => {
            let folder = env.say.ask(
                "Which folder does your web server serve, or is copied there? Its path counts \
                 from bundle.toml's folder, such as ../site/app.",
            );
            let address = env.say.ask("At which address do people reach what is in it?");
            match (folder, address) {
                (Some(folder), Some(address)) if !folder.is_empty() && !address.is_empty() => {
                    (folder, address)
                }
                _ => return Err(missing()),
            }
        }
    };
    let address = format!("{}/", address.trim_end_matches('/'));

    let mut table = Table::new();
    table.decor_mut().set_prefix("\n");
    table.insert("to", value(&to));
    table.insert("address", value(&address));
    table.insert("key", value(key.public.encoded()));
    env.say.lines("These lines of bundle.toml say where the app is published:\n");
    env.say.lines(&format!("  [publish]\n{}", super::indented(&table.to_string())));
    if !env.say.agree("\nWrite them?")? {
        return Err(missing());
    }
    let mut document = permissions::read_bundle(&project.folder)?;
    document.insert("publish", Item::Table(table));
    let text = document.to_string();
    // What the file's own reader refuses is said before it is written.
    let path = project.folder.join(FILE);
    app_build::bundle::Bundle::parse(&text).map_err(|problem| problem.error(&path))?;
    outside::replace(&path, text.as_bytes())?;
    env.say.news(
        Tone::Good,
        "written",
        "[publish] in bundle.toml",
        &[("to", json!(to)), ("address", json!(address))],
    );
    if env.say.agree("Commit it?")? {
        git.commit(&path, &format!("Say where {} is published", project.bundle.name))?;
    }
    Ok(())
}

/// The address of the pages of `repository`, which the developer may have a
/// domain for.
fn address_on_github(env: &Env, repository: &str) -> Result<String> {
    let usual = github::usual_address(repository);
    env.say.lines(&format!(
        "The app gets a page on GitHub, and a release for each version, from {repository}:"
    ));
    env.say.lines(&format!("  {}", env.say.tone(Tone::Place, &usual)));
    if env.say.agree("Is that the address people come to?")? {
        return Ok(usual);
    }
    let own = env.say.ask("Which is it? An own domain, for example, which you gave the pages.");
    own.filter(|own| !own.is_empty()).ok_or_else(|| Error::new("the app needs an address"))
}
