// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo key move`, which gives an app another key while the old one is
//! still there, and `dukovo key github`, which gives the key to the
//! repository's release job.
//!
//! A computer takes an update only from the key the app came with. A link
//! that the old key signs leads it to the new one ([`dkv::rollover`], ADR
//! 0592). The links are a file beside `bundle.toml` that each later bundle
//! holds, and the feed's next root is signed by both keys.

use app_build::bundle::FILE;
use app_build::{Context, Error, Result};
use dkv::minisign::PublicKey;
use dkv::rollover;
use serde_json::json;
use toml_edit::{Item, value};

use super::git::Git;
use super::site::Site;
use super::{github, published, sign_again};
use crate::Env;
use crate::cli::Given;
use crate::say::Tone;
use crate::{key, outside, permissions, times, work};

/// `dukovo key move`.
pub fn move_key(env: &Env, _: &Given) -> Result<()> {
    let folder = work::app_folder(env)?;
    let (project, publish) = published(&folder)?;
    let old = PublicKey::decode(&publish.key).map_err(Error::new)?;
    let secret = key::find(env, |public| *public == old)?.ok_or_else(|| {
        Error::new(format!("the app's key, {}, is not on this computer", old.encoded())).hint(
            "Only that key can say which one follows it. `dukovo key use FILE` takes it from a copy.",
        )
    })?;
    let path = folder.join(rollover::FILE);
    let links = outside::read_if_there(&path, rollover::FILE_MAX)?.unwrap_or_default();
    let read = if links.is_empty() { Ok(Vec::new()) } else { rollover::read(&links) };
    let read = read.map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    // A move that ended before `bundle.toml` was written goes on.
    let begun = read.last().filter(|last| last.from == old).map(|last| last.to);
    if begun.is_none() && read.len() == rollover::LINKS_MAX {
        return Err(Error::new(format!(
            "the app moved {} times already, which is the most a computer follows",
            read.len()
        )));
    }

    let name = &project.bundle.name;
    let new = match begun {
        Some(to) => Some(key::kept(env, |public| *public == to)?.ok_or_else(|| {
            Error::new(format!(
                "{} moves the app to the key {}, which is not on this computer",
                path.display(),
                to.encoded()
            ))
            .hint("`dukovo key use FILE` takes it from a copy.")
        })?),
        None => key::on_this_computer(env)?.filter(|key| key.public != old),
    };
    let question = match &new {
        Some(new) => {
            format!("Move {name} from the key {} to {}?", key::short(&old), key::short(&new.public))
        }
        None => format!(
            "Move {name} from the key {} to a new one, which signs your next apps too? The old one \
             is kept beside it.",
            key::short(&old)
        ),
    };
    if !env.say.confirm(&question)? {
        env.say.news(Tone::Faint, "left", "the app keeps its key", &[]);
        return Ok(());
    }
    let new = match new {
        Some(new) => new,
        None => key::make_another(env)?,
    };
    key::offer_copy(env, &new)?;

    // Each link is later than the one before, whatever this clock says.
    let now = i64::try_from(times::now()).unwrap_or(i64::MAX);
    let since = read.last().map_or(now, |last| now.max(last.since + 1));
    let link = rollover::link(&secret, &project.bundle.id, &new.public, since);
    let text = match (begun, links.is_empty()) {
        (Some(_), _) => links,
        (None, true) => link,
        (None, false) => format!("{links}\n{link}"),
    };
    let first = read.first().map_or(old, |first| first.from);
    let all = rollover::read(&text).map_err(Error::new)?;
    rollover::chain(&all, &project.bundle.id, &first, &new.public, None)
        .map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    let mut document = permissions::read_bundle(&folder)?;
    let table = document.get_mut("publish").and_then(Item::as_table_like_mut);
    let table = table.ok_or_else(|| Error::new(format!("{FILE} has no [publish]")))?;
    table.insert("key", value(new.public.encoded()));
    outside::replace(&path, text.as_bytes())?;
    outside::replace(&folder.join(FILE), document.to_string().as_bytes())?;
    env.say.news(
        Tone::Good,
        "moved",
        &format!("{name} to the key {}: commit bundle.toml and rollover", key::short(&new.public)),
        &[("key", json!(new.public.encoded()))],
    );

    // Computers read the feed before they see a new bundle.
    let (project, publish) = published(&folder)?;
    let git = Git::of(&folder)?;
    let site = Site::open(env, None, project, publish, git.as_ref(), "")
        .and_then(|site| if site.feed.is_some() { sign_again(env, site) } else { Ok(()) });
    site.map_err(|error| {
        Error::new(format!("the feed could not be signed with the new key: {}", error.message))
            .hint("Run `dukovo publish --renew` on this computer before anybody publishes.")
    })?;
    if publish_is_on_github(&folder)? {
        env.say.lines(
            "If the repository has your key as a secret, give it the new one: dukovo key github",
        );
    }
    Ok(())
}

fn publish_is_on_github(folder: &std::path::Path) -> Result<bool> {
    Ok(published(folder)?.1.to == app_build::bundle::GITHUB)
}

/// `dukovo key github`.
pub fn to_github(env: &Env, _: &Given) -> Result<()> {
    let folder = work::app_folder(env)?;
    let (_, publish) = published(&folder)?;
    let public = PublicKey::decode(&publish.key).map_err(Error::new)?;
    let git = Git::of(&folder)?;
    let remote = git.as_ref().map(github::remote_of).transpose()?.flatten();
    let (Some(git), Some((_, repository))) = (git, remote) else {
        return Err(Error::new("this clone has no remote on GitHub"));
    };
    let secret = key::to_publish(env, None, &public)?;
    let shown = key::short(&public);
    env.say.lines(&format!(
        "The key {shown} becomes a secret of {repository}, in its environment `{}`.\n\
         The jobs of a version's tag and of the weekly renewal can sign with it, and whoever may\n\
         push a tag or to the main branch can publish.",
        github::ENVIRONMENT
    ));
    if !env.say.confirm("Give it to GitHub?")? {
        env.say.news(Tone::Faint, "left", "GitHub does not have the key", &[]);
        return Ok(());
    }
    let mut salt = [0; 32];
    getrandom::fill(&mut salt)
        .map_err(|why| Error::new(format!("the system gives no random bytes: {why}")))?;
    let text = secret.file("Dukovo developer key, for the release job", &salt);
    github::give_key(&git, "gh".as_ref(), &repository, text.as_bytes())
        .context(|| format!("giving {repository} the key"))?;
    env.say.news(
        Tone::Good,
        "given",
        &format!("the key to {repository}: a tag such as v1.0.0 publishes from now on"),
        &[("repository", json!(repository))],
    );
    Ok(())
}
