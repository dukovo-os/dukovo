// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A job of a CI system that has nothing to publish, or lacks the app's key.
//!
//! `dukovo new --github` writes the jobs that publish and renew on a
//! project's first day. They run for a developer too who publishes from a
//! computer and keeps the key there. A job that fails sends a mail, so such
//! a one fails only when something is left to do.

use app_build::bundle::{GITHUB, Publish};
use app_build::project::Project;
use app_build::{Error, Result};
use bundle_feed::{Address, Feed};
use dkv::minisign::PublicKey;
use serde_json::json;

use super::note::TOLD_BEFORE;
use crate::cli::Given;
use crate::say::Tone;
use crate::{Env, key, times};

/// What gives a repository the key.
const GIVE: &str = "`dukovo key github` gives the repository's release job the key.";

/// Whether this is a job of a CI system, where nobody can be asked.
pub fn is_a_job() -> bool {
    std::env::var_os("CI").is_some_and(|set| !set.is_empty())
}

/// Whether the job is done before it began: it says why. The line is
/// `given`, and `project` is the app.
///
/// # Errors
///
/// If the job lacks the key and something is left to do, which only the key
/// can.
pub fn is_done(env: &Env, given: &Given, project: &Project) -> Result<bool> {
    if !is_a_job() {
        return Ok(false);
    }
    let renews = given.has("renew");
    let left = match &project.bundle.publish {
        // The feed of a folder is renewed where the folder is.
        Some(publish) if renews && publish.to != GITHUB => None,
        Some(publish) if has_key(env, given, publish)? => return Ok(false),
        Some(publish) => Some(without_key(publish, (!renews).then_some(project.version()?))?),
        None => None,
    };
    let text = left.unwrap_or_else(|| "the app is not published from this repository".into());
    env.say.news(Tone::Notice, "left", &text, &[("id", json!(project.bundle.id))]);
    Ok(true)
}

/// Whether the job has a key to sign with, right or wrong.
fn has_key(env: &Env, given: &Given, publish: &Publish) -> Result<bool> {
    if given.has("key") || key::is_in_the_environment() {
        return Ok(true);
    }
    let public = PublicKey::decode(&publish.key).map_err(Error::new)?;
    Ok(key::find(env, |found| *found == public)?.is_some())
}

/// Why a job without the key is done: `version` is out, or the feed is good
/// for longer than until the job's next turn.
fn without_key(publish: &Publish, version: Option<&str>) -> Result<String> {
    let feed = Address::new(&publish.address)
        .and_then(|address| Feed::read(&address))
        .map_err(|why| Error::new(format!("the feed at {}: {why}", publish.address)))?;
    let key = PublicKey::decode(&publish.key).map_err(Error::new)?;
    if feed.as_ref().is_some_and(|feed| !feed.was_signed_by(&key)) {
        return Err(Error::new(format!(
            "the feed at {} is signed with another key than the one bundle.toml names",
            publish.address
        )));
    }
    let Some(version) = version else {
        let Some(feed) = feed else {
            return Ok(format!("nothing is published at {} yet", publish.address));
        };
        let day = times::day(feed.expires().unsigned_abs());
        let now = i64::try_from(times::now()).unwrap_or(i64::MAX);
        if feed.expires() < now.saturating_add(TOLD_BEFORE) {
            return Err(Error::new(format!("the app's feed is good until {day} only")).hint(
                format!("Run `dukovo publish --renew` on the computer with the key.\n{GIVE}"),
            ));
        }
        return Ok(format!("the feed is good until {day}, and this job lacks the key to renew it"));
    };
    if feed.is_some_and(|feed| feed.versions().iter().any(|out| out.version == version)) {
        return Ok(format!("{version} is out already"));
    }
    Err(Error::new(format!("{version} is not published: this job lacks the app's key"))
        .hint(format!("Run `dukovo publish` on the computer with the key.\n{GIVE}")))
}
