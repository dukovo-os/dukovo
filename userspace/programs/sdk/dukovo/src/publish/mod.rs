// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo publish`: a version of an app that people can install and that
//! updates itself, from the developer's own site (ADR 1248).
//!
//! `[publish]` in `bundle.toml` says where. There is the app's page, its
//! newest version as one file, and its update feed ([`bundle_feed`]), which
//! holds every version with its day, its news and why it was withdrawn.
//! Everything but the project and the key is read from there, so a publish
//! goes on from any computer.
//!
//! Publishing has two halves. The first checks, tests and packs the app,
//! which runs its code. The second signs the bundle and the feed and puts
//! them out. On a developer's computer one command does both. In CI, where
//! each crate the app is built from could read what the job holds, a job
//! without the key does the first and leaves the package, and one that has
//! it does the second with `--built`, and runs nothing of the app's.

pub mod committed;
mod first;
mod git;
mod github;
mod job;
pub mod moved;
mod news;
pub mod note;
pub mod page;
mod parcel;
mod place;
mod site;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use app_build::bundle::{Kind, Publish};
use app_build::cargo::Profile;
use app_build::project::Project;
use app_build::stage;
use app_build::{Context, Error, Result};
use bundle_feed::{Changes, Parcel, Withdrawal};
use manifest::bundle::compare_versions;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::pack::{self, For, Staged};
use crate::say::{Held, Tone, printable, size_in_words};
use crate::{check, key, test, times, work};

use git::Git;
use job::is_a_job;
use place::Place;
use site::{New, Site};

/// The folder of the test versions, below the app's address.
const TEST: &str = "test/";
/// How an address begins that `bundle install` takes a file from.
const INSTALLED_FROM: &str = "https://";
/// The option that says the app has no feed yet.
const FIRST: &str = "first";
/// The options of which a line has one at most: each is a way of its own.
const WAYS: [&str; 4] = ["withdraw", "renew", "test", "built"];

/// `dukovo publish`.
pub const PUBLISH: Command = Command {
    name: "publish",
    group: Some(Group::HandItOut),
    operands: "",
    brief: "a page with updates, from your own site",
    help: "Puts out the version Cargo.toml names, where [publish] in bundle.toml says: a\n\
           folder of a web server, or the pages of the repository on GitHub. It checks,\n\
           tests and packs the app, says what it asks people for that the last version did\n\
           not, and asks before anything is public. The first time it asks where to.\n\
           \n\
           A version can be withdrawn, and never replaced. Computers that have the app look\n\
           once a day. The feed they read is good for 30 days: publish or --renew before.",
    flags: &[
        flag(
            "notes",
            Some("FILE"),
            "what is new, instead of CHANGELOG.md's section or the tag's words",
        ),
        flag("test", None, "a version for a few people to try, at test/ below the address"),
        flag("withdraw", Some("VERSION"), "take a version back"),
        flag("because", Some("WORDS"), "why it is withdrawn, for the people who have it"),
        flag("harmful", None, "the withdrawn version does harm: computers stop it at once"),
        flag("renew", None, "sign the feed again, for the next 30 days"),
        flag("reproducible", None, "the same file on every system; the app is a little slower"),
        flag(
            "built",
            Some("FOLDER"),
            "publish the package another job of CI built, tested and packed",
        ),
        flag(FIRST, None, "it is the app's first version, where there is a reason to doubt it"),
        flag("key", Some("FILE"), "sign with the key in this file"),
    ],
    words: &[],
    run: Some(publish),
};

fn publish(env: &Env, given: &Given) -> Result<()> {
    let ways: Vec<_> = WAYS.into_iter().filter(|way| given.has(way)).collect();
    // A test version may be one that another job built.
    if ways.len() > 1 && ways != ["test", "built"] {
        return Err(Error::new(format!("--{} and --{} do not go together", ways[0], ways[1])));
    }
    if !given.has("withdraw")
        && let Some(option) = ["because", "harmful"].iter().find(|option| given.has(option))
    {
        return Err(Error::new(format!("--{option} is for --withdraw VERSION")));
    }
    if given.has("reproducible")
        && let Some(way) = ways.iter().find(|way| **way != "test")
    {
        return Err(Error::new("--reproducible is for a version that is built here")
            .hint(format!("With --{way} nothing is built. `dukovo pack` takes the option too.")));
    }
    let folder = work::app_folder(env)?;
    if let Some(version) = given.value("withdraw") {
        return withdraw(env, given, &folder, version);
    }
    if job::is_done(env, given, &Project::read(&folder)?)? {
        return Ok(());
    }
    if given.has("renew") {
        return renew(env, given, &folder);
    }
    if !given.has("built") && key::is_in_the_environment() {
        return Err(Error::new(format!(
            "{} is set, and building the app would let the code of each of its crates read it",
            key::KEY_VARIABLE
        ))
        .hint(
            "Pack in a job without the key, and publish with `--built FOLDER` in one that has it.\n\
             `dukovo new --github` writes both.",
        ));
    }
    put_out(env, given, &folder)
}

/// The project in `folder` with its `[publish]`.
fn published(folder: &Path) -> Result<(Project, Publish)> {
    let project = Project::read(folder)?;
    let publish = project.bundle.publish.clone().ok_or_else(|| {
        Error::new("bundle.toml does not say where the app is published")
            .hint("`dukovo publish` asks, and writes it there.")
    })?;
    Ok((project, publish))
}

/// Publishes the version of the project in `folder`.
fn put_out(env: &Env, given: &Given, folder: &Path) -> Result<()> {
    let git = Git::of(folder)?.ok_or_else(|| {
        Error::new("the project is in no Git repository").hint(
            "A version that is out is made of a commit, so that it can be found again: git init",
        )
    })?;
    let mut project = Project::read(folder)?;
    if project.bundle.publish.is_none() {
        first::set_up(env, &project, &git)?;
        project = Project::read(folder)?;
    }
    let (_, publish) = published(folder)?;
    let built = given.value("built").map(|built| env.here.join(built));
    let is_test = given.has("test");
    let version = project.version()?.to_string();
    // Before the look at the files, so that none is changed between the two.
    let began = SystemTime::now();
    let commit = commit_of(&git, &project, &publish, built.as_deref())?;
    if is_a_job() && !is_test && !git.has_tag_here(&tag_of(&version))? {
        return Err(Error::new(format!("the tag {} is not at this commit", tag_of(&version)))
            .hint(
                "The tag says which version is published, and bundle.toml or Cargo.toml has the \
                   same: git tag it once both agree.",
            ));
    }

    let mut site = Site::open(env, Some(given), project, publish, Some(&git), "")?;
    match site.listed(&version) {
        Some(_) if is_test => {
            return Err(Error::new(format!("{version} is out already"))
                .hint("A test version is one of the next: give the app a higher version."));
        }
        Some(out) => return is_out(env, &site, &version, out.withdrawn.as_deref(), &commit),
        None => {}
    }
    if is_test {
        site = site.of_tests(env)?;
        site.take_next_test()?;
    } else if is_a_job() && site.feed.is_none() {
        // A job cannot tell an app that is new from one whose feed somebody
        // removed, with its versions and withdrawals.
        return Err(Error::new(format!("{} has no feed at {} yet", version, site.address())).hint(
            "The first version comes from the computer with the key: `dukovo publish`. If \
                 there was a feed, it is gone, and the last one has to be put back.",
        ));
    }
    site.check_begins(env)?;
    site.check_page()?;
    let last = site.highest();
    if let Some(last) = &last
        && compare_versions(site.version()?, &last.version).is_le()
    {
        return Err(Error::new(format!(
            "{version} is not higher than {}, the last one",
            last.version
        ))
        .hint("Give the app a higher version."));
    }
    let compared = match &last {
        Some(last) => format!("{} is higher than {}", site.version()?, last.version),
        None => format!("{} is its first version", site.version()?),
    };
    good(env, "git", &format!("clean copy in Git, {compared}"));
    if !is_test
        && let Place::GitHub(pages) = &site.place
        && !pages.has_commit(&commit)?
    {
        if !env
            .say
            .agree(&format!("{} does not have this commit yet. Push it?", pages.repository))?
        {
            return Err(Error::new("GitHub makes a release of a commit it has").hint("git push"));
        }
        pages.push()?;
    }

    let before = site.newest_manifest(env)?;
    // The folder of the package that is made, and that of its pictures.
    let (bundle, work, pictures) = match &built {
        Some(built) => {
            let work = site.project.folder.join("target").join("dukovo");
            let bundle = work.join("publish");
            parcel::open(built, &published(folder)?.0, &bundle)?;
            good(env, "built", "the package is of this commit");
            let left = if built.is_file() { built.parent().unwrap_or(folder) } else { built };
            (bundle, work, left.join(page::PICTURES))
        }
        None => {
            let staged = made(env, &site, before.as_deref(), pack::profile(given))?;
            check_made_of(&git, folder, (&commit, began), &staged)?;
            let pictures = staged.builds.join(page::PICTURES);
            (staged.folder, staged.builds, pictures)
        }
    };
    if is_test {
        parcel::make_of(&site.project, &bundle)?;
    }
    let version = site.version()?.to_string();
    let file = work.join(pack::file_name(&site.project, &version));
    pack::sign_and_pack(&bundle, &site.project.bundle, &site.key, &file)?;
    let bytes = std::fs::read(&file).context(|| format!("reading {}", file.display()))?;
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !is_test {
        // Its number may have been out before the feed that there is.
        let sha256 = crate::hash::hex(&dkv::sums::sha256(&bytes));
        site.is_released(&version, bytes.len() as u64, &sha256)?;
    }
    let size = size_in_words(bytes.len() as u64);
    let signer = key::short(&site.key.public());
    good(env, "pack", &format!("pack: {name}, {size}, signed by {signer}"));

    let now = std::fs::read_to_string(bundle.join(dkv::MANIFEST))
        .context(|| "reading the manifest".to_string())?;
    asks(
        env,
        &site.project,
        last.as_ref().map(|last| last.version.as_str()),
        before.as_deref(),
        &now,
    )?;
    let notes = news::of_version(
        env,
        &site.project.folder,
        Some(&git),
        published(folder)?.0.version()?,
        given.value("notes"),
        last.is_none(),
    )?;
    if let Some(notes) = &notes {
        env.say.lines("\nWhat is new, for the page and the update");
        env.say.lines(&indented(notes));
    }

    let address = site.address();
    env.say.lines(&format!("\nVersion {version} will be public at"));
    env.say.lines(&format!("  {}", env.say.tone(Tone::Place, &address)));
    if !env.say.confirm("A version can be withdrawn, never replaced. Publish it?")? {
        env.say.news(Tone::Faint, "left", "nothing was published", &[]);
        return Ok(());
    }
    let program = site.project.program().to_string();
    let add = vec![Parcel { bytes, notes: notes.clone(), rebuild: None }];
    let changes = Changes { add, withdraw: Vec::new() };
    let made_of = (!is_test).then(|| (tag_of(&version), commit.clone()));
    let new = New { pictures: &pictures, made_of };
    site.put(env, changes, Some(new), &format!("Publish {program} {version}"))?;
    if !is_test {
        site.release(&version, &commit, notes.as_deref(), &file)?;
    }
    let served = site.serve(env)?;
    let name = &site.project.bundle.name;
    let text = if is_test {
        format!("{program} {version}, for those who have its test versions")
    } else if last.is_none() {
        format!("{program} {version}. This is the first version of {name}")
    } else {
        format!("{program} {version}. Computers that have it look once a day")
    };
    let installed = format!("{address}{program}.{}", dkv::EXTENSION);
    env.say.news(
        Tone::Good,
        "out",
        &format!("{text}."),
        &[
            ("version", json!(version)),
            ("address", json!(address)),
            ("install", json!(installed)),
            ("served", json!(served)),
        ],
    );
    if installed.starts_with(INSTALLED_FROM) {
        env.say.lines(&format!("\nPeople install it with\n  bundle install {installed}"));
    } else {
        let text = format!(
            "`bundle install` takes an address that begins with {INSTALLED_FROM} alone, as only \
             that says who sends the file"
        );
        env.say.news(Tone::Notice, "note", &text, &[]);
    }
    Ok(())
}

/// The tag a version's commit has.
fn tag_of(version: &str) -> String {
    format!("v{version}")
}

/// A step that went well.
fn good(env: &Env, step: &str, text: &str) {
    env.say.news(Tone::Good, "good", text, &[("step", json!(step))]);
}

/// `text` as it stands below a line that says what it is.
fn indented(text: &str) -> String {
    text.lines().map(|line| format!("  {}", printable(line, 1000))).collect::<Vec<_>>().join("\n")
}

/// The commit the project is at, which has all of it: each file that the
/// bundle takes from the project too. What publishing itself writes, and the
/// package of another job, are no part of it.
fn commit_of(
    git: &Git,
    project: &Project,
    publish: &Publish,
    built: Option<&Path>,
) -> Result<String> {
    let mut besides: Vec<PathBuf> = built.map(Path::to_path_buf).into_iter().collect();
    if publish.to != app_build::bundle::GITHUB {
        besides.push(place::folder_of(project, publish));
    }
    let changed = git.changed(&besides)?;
    if !changed.is_empty() {
        return Err(Error::new(format!("not committed: {}", git::named(&changed))).hint(
            "A version that is out is made of a commit, so that it can be found again.\n\
             Commit them, or put them aside with `git stash --include-untracked`.",
        ));
    }
    let unknown = git.unknown(&project.folder, &committed::files_of(project)?)?;
    if !unknown.is_empty() {
        return Err(committed::ignored(&unknown));
    }
    git.head()?.ok_or_else(|| {
        Error::new("the repository has no commit yet").hint("git add . && git commit")
    })
}

/// Checks that the project in `folder` is at `commit` still, as it was when
/// this `began`, and that `staged` was made of it. A build takes minutes, in
/// which the developer goes on working, and packing itself brings `commands/`
/// up to date with the code.
fn check_made_of(
    git: &Git,
    folder: &Path,
    (commit, began): (&str, SystemTime),
    staged: &Staged,
) -> Result<()> {
    let (project, publish) = published(folder)?;
    let again = "A version is made of one commit. Nothing was published: run the command again.";
    if commit_of(git, &project, &publish, None)? != commit {
        let error = "the project is at another commit than when this began";
        return Err(Error::new(error).hint(again));
    }
    if let Some(program) = &staged.program {
        committed::check_sources(git, folder, (program, &staged.builds), began)?;
    }
    parcel::hold_to(&project, &staged.folder)
        .map_err(|why| Error::new(format!("what was packed {why}")).hint(again))
}

/// Says that `version` is out already. What of it is not done, as when the
/// line to GitHub broke, is done.
fn is_out(
    env: &Env,
    site: &Site,
    version: &str,
    withdrawn: Option<&str>,
    commit: &str,
) -> Result<()> {
    if let Some(why) = withdrawn {
        return Err(Error::new(format!("{version} was withdrawn: {}", printable(why, 300)))
            .hint("Give the app a higher version."));
    }
    let is_released = site.repair(version, commit)?;
    let was_served = site.is_served();
    let is_served = was_served || site.serve(env)?;
    let text = match (is_released, is_served && !was_served) {
        (true, _) => "is out, and has its release now",
        (false, true) => "is out, and served now",
        (false, false) if is_a_job() => "is out already",
        (false, false) => {
            let error = format!("{version} is out already, and a version never changes");
            return Err(Error::new(error).hint("Give the app a higher version."));
        }
    };
    env.say.news(Tone::Notice, "out", &format!("{version} {text}"), &[("version", json!(version))]);
    Ok(())
}

/// Checks, builds with `profile` and tests the app, and gives what was made.
/// `before` is the manifest of the version that is out, which it is compared
/// with.
fn made(env: &Env, site: &Site, before: Option<&str>, profile: Profile) -> Result<Staged> {
    if let Some(before) = before {
        // What people have is what counts, whatever was packed here since.
        let builds = pack::builds_of(env, &site.project)?;
        pack::keep(&check::packed(&builds, &site.project.bundle.id), before)?;
    }
    let staged = pack::stage_app(env, profile, For::Pack)?;
    let previews = match staged.previews {
        0 => String::new(),
        1 => " in 1 preview".to_string(),
        many => format!(" in {many} previews"),
    };
    good(env, "check", &format!("check: no errors{previews}"));
    if site.project.bundle.kind != Kind::Files {
        // Each test's line is for who looks for a fault, so they are shown
        // only if there is one.
        let held = Held::new();
        match held.during(|| test::all(env)) {
            Ok(ran) => good(env, "test", &format!("test: {}", ran.in_words())),
            Err(error) => {
                held.release();
                return Err(error);
            }
        }
    }
    let weight = staged.weigh(env)?;
    staged.remember(&weight)?;
    page::take(env, &site.project, &staged.builds)?;
    Ok(staged)
}

/// Says what the version asks people for: all of it for a first one, or what
/// the last one did not.
fn asks(
    env: &Env,
    project: &Project,
    last: Option<&str>,
    before: Option<&str>,
    now: &str,
) -> Result<()> {
    let asked = &project.bundle.permissions;
    let names: Vec<String> = match before {
        Some(before) => stage::asks_more(before, now)?,
        None => asked.keys().filter(|name| *name != "display").cloned().collect(),
    };
    if names.is_empty() {
        return Ok(());
    }
    let heading = match (last, names.len()) {
        (Some(last), 1) => format!("Since {last} it asks for one thing more:"),
        (Some(last), many) => format!("Since {last} it asks for {many} things more:"),
        (None, _) => "It asks people for".to_string(),
    };
    env.say.lines(&format!("\n{heading}"));
    let width = names.iter().map(String::len).max().unwrap_or_default();
    for name in &names {
        let why = asked.get(name).and_then(|permission| permission.why.as_deref());
        let space = " ".repeat(width - name.len());
        let why = why.map_or_default(|why| format!("  {space}\"{}\"", printable(why, 300)));
        env.say.lines(&format!("  {}{why}", env.say.tone(Tone::Notice, name)));
    }
    if before.is_some() {
        env.say.lines("  People who have it are asked before they get this version.");
    }
    env.say.object(&json!({ "kind": "asks", "permissions": names }));
    Ok(())
}

/// `dukovo publish --withdraw VERSION --because WORDS`.
fn withdraw(env: &Env, given: &Given, folder: &Path, version: &str) -> Result<()> {
    let reason = given.value("because").ok_or_else(|| {
        Error::new("the people who have it are told why, and --because is missing").hint(
            "dukovo publish --withdraw VERSION --because \"Loses a note when the disk is full.\"",
        )
    })?;
    let (project, publish) = published(folder)?;
    let git = Git::of(folder)?;
    let mut site = Site::open(env, Some(given), project, publish, git.as_ref(), "")?;
    if site.listed(version).is_none() && version.contains("test.") {
        site = site.of_tests(env)?;
    }
    if site.listed(version).is_none() {
        let known: Vec<_> = site.versions().into_iter().map(|version| version.version).collect();
        let error = Error::new(format!(
            "there is no version {} at {}",
            printable(version, 60),
            site.address()
        ));
        if known.is_empty() {
            return Err(error);
        }
        return Err(error.hint(format!("There is {}.", git::named(&known))));
    }
    let kind = if given.has("harmful") { "malicious" } else { "broken" };
    let withdrawal = Withdrawal {
        id: site.project.bundle.id.clone(),
        version: version.to_string(),
        kind: kind.to_string(),
        reason: reason.to_string(),
    };
    let changes = Changes { add: Vec::new(), withdraw: vec![withdrawal] };
    let why = format!("Withdraw {} {version}", site.project.program());
    let next = site.put(env, changes, None, &why)?;
    site.serve(env)?;
    let text = match &next {
        Some(next) if compare_versions(next, version).is_gt() => {
            format!("Who has it is told why, and gets {next}.")
        }
        Some(next) => format!("Who has it is told why, and new people get {next}."),
        None => "Who has it is told why. There is no other version to get.".to_string(),
    };
    env.say.news(
        Tone::Good,
        "out",
        &format!("{version} is withdrawn. {text}"),
        &[("withdrawn", json!(version)), ("version", json!(next))],
    );
    Ok(())
}

/// `dukovo publish --renew`: signs the app's feeds again.
fn renew(env: &Env, given: &Given, folder: &Path) -> Result<()> {
    let git = Git::of(folder)?;
    let (project, publish) = published(folder)?;
    let site = Site::open(env, Some(given), project, publish, git.as_ref(), "")?;
    if site.feed.is_none() {
        let text = format!("nothing is published at {} yet", site.address());
        if !is_a_job() {
            return Err(Error::new(text));
        }
        if site.was_released()? {
            let text = format!("the app was published, and its feed at {} is gone", site.address());
            return Err(Error::new(text).hint(
                "Its updates end with it. Put the last commit of the pages back, or publish from \
                 the computer that did last.",
            ));
        }
        env.say.news(Tone::Notice, "left", &text, &[]);
        return Ok(());
    }
    sign_again(env, site)
}

/// Signs the feed of `site` and that of its test versions, if it has any,
/// for as long as a new one is good.
fn sign_again(env: &Env, mut site: Site) -> Result<()> {
    let program = site.project.program().to_string();
    site.put(env, Changes::default(), None, &format!("Renew the feed of {program}"))?;
    let ends = site.feed.as_ref().map_or(0, bundle_feed::Feed::expires);
    site.serve(env)?;
    let mut tests = site.of_tests(env)?;
    if tests.feed.is_some() {
        let why = format!("Renew the feed of the test versions of {program}");
        tests.put(env, Changes::default(), None, &why)?;
        // A folder has that of the test versions in it, and is served whole.
        if matches!(tests.place, Place::GitHub(_)) {
            tests.serve(env)?;
        }
    }
    let day = times::day(ends.unsigned_abs());
    env.say.news(
        Tone::Good,
        "renewed",
        &format!("the feed of {program} is good until {day}"),
        &[("expires", json!(ends))],
    );
    Ok(())
}
