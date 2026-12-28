// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Taking the pictures of an app's page from its previews.

use std::path::Path;

use app_build::bundle::Kind;
use app_build::project::Project;
use app_build::{Context, Error, Result};
use app_watch::previews::{self, Question, Stop};
use dukui_host::report::Variant;
use dukui_host::shown::{Clock, Shown};

use super::pictures::{self, PICTURES, Picture, SCALE};
use crate::packages::{self, Part};
use crate::preview::{programs, running, until_stopped};
use crate::say::{Tone, printable};
use crate::{Env, check, work};

/// The longest name of a preview that is told.
const NAME_MOST: usize = 100;

/// Takes a picture of each preview of `project`, the app at hand, that is
/// marked `page`, and leaves them in the folder [`PICTURES`] of `builds`,
/// which is made afresh. An app without a page has none.
///
/// # Errors
///
/// If the previews cannot be run, or one that is marked does not show or is
/// bigger than a page takes: the page is made later, in CI after the version
/// has its tag.
pub fn take(env: &Env, project: &Project, builds: &Path) -> Result<()> {
    let folder = builds.join(PICTURES);
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("removing {}", folder.display()))?;
    }
    let has_page = project.bundle.publish.as_ref().is_some_and(|publish| publish.page);
    if !has_page || project.bundle.kind != Kind::App {
        return Ok(());
    }
    packages::need(env, &project.bundle.sdk, &[Part::Rust, Part::Dev])?;
    let ready = work::ready(env)?;
    let resources = ready.kit.resources()?;
    let app = ready.followed();
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let taken = until_stopped(env, |stop| taken(env, &app, &resources, &folder, stop));
    // The line is gone before anything else is said.
    env.say.progress("");
    let pictures = taken?.ok_or_else(|| Error::new("taking the pictures was stopped"))?;
    if pictures.is_empty() {
        let text = "no preview is marked for the app's page, so it has no picture: \
                    #[dukui::preview(page)]";
        env.say.news(Tone::Notice, "note", text, &[]);
    }
    pictures::check(&folder, &pictures)?;
    pictures::list(&folder, &pictures)
}

/// The pictures of the previews of `app` that are marked, in `folder`. None
/// if it was stopped.
fn taken(
    env: &Env,
    app: &app_watch::Project,
    resources: &Path,
    folder: &Path,
    stop: &Stop,
) -> Result<Option<Vec<Picture>>> {
    let programs = match programs(env, app, resources, stop)? {
        Some(Ok(programs)) => programs,
        Some(Err(problems)) => {
            let why = problems.first().map_or_default(|problem| printable(&problem.message, 500));
            return Err(Error::new(format!("the previews do not build: {why}")));
        }
        None => return Ok(None),
    };
    let shown = Shown { scale: SCALE, clock: Clock::From(check::CLOCK.into()), ..Shown::default() };
    let question = Question {
        variants: vec![Variant { name: "page".into(), shown }],
        pictures: true,
        findings: false,
        in_turn: false,
    };
    let mut pictures = Vec::new();
    for (program, listed) in &programs {
        let marked: Vec<_> = listed.iter().filter(|preview| preview.page).cloned().collect();
        if marked.is_empty() {
            continue;
        }
        let answered =
            previews::ask(program, &marked, &question, stop, |_, _| {}).context(running)?;
        let Some(answered) = answered else { return Ok(None) };
        for answer in &answered.answers {
            let name = printable(&answer.preview.name, NAME_MOST);
            let Some(seen) = answer.seen.first() else { continue };
            let (Some(from), None) = (&seen.picture, &seen.failed) else {
                let why = seen.failed.as_deref().unwrap_or("it gave no picture");
                return Err(Error::new(format!(
                    "the preview \"{name}\" does not show: {}",
                    printable(why, 500)
                )));
            };
            let file = format!("{}.png", pictures.len() + 1);
            std::fs::copy(from, folder.join(&file))
                .context(|| format!("copying the picture of \"{name}\""))?;
            pictures.push(Picture { file, name });
        }
    }
    Ok(Some(pictures))
}
