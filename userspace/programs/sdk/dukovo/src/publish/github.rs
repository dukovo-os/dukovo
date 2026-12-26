// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Publishing to GitHub: the page, the feed and the newest versions on the
//! repository's Pages, which its branch `gh-pages` holds, and each version
//! in a release of its own.
//!
//! The branch is read and written through Git alone, and the rest through
//! `gh`, GitHub's own command, so `dukovo` never sees an account's token.
//!
//! The branch takes one commit at a time: a publish puts its commit in the
//! place of the last one's, so that the files of old versions, which are in
//! their releases, do not pile up in every clone of the repository. What
//! others put in the branch, such as `CNAME`, stays, and so do their
//! commits.
//!
//! Whoever may push can also put an old commit back. GitHub's own list of
//! the repository's pushes tells ([`GitHub::check_is_newest`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

use app_build::{Error, Result};
use bundle_feed::{Feed, Served, TIMESTAMP, is_a_feeds};

use serde_json::Value;

use super::git::{self, Blob, Git};
use super::place::Change;
use crate::times;

/// The branch the pages are in.
pub const BRANCH: &str = "gh-pages";
/// Where this clone keeps it.
const HERE: &str = "refs/dukovo/pages";
/// The line of a commit that the next one takes the place of.
const REPLACED: &str = "The next `dukovo publish` takes the place of this commit.";
/// What stands between a version's tag and its commit in a line of the
/// branch's last commit. A release that has yet to be made needs it.
const MADE_OF: &str = " is made of ";
/// The commit in a push that made or removed a branch.
const NO_COMMIT: &str = "0000000000000000000000000000000000000000";
/// How far the clocks of those who sign and GitHub's may be apart, in
/// seconds.
const APART: u64 = 24 * 60 * 60;
/// The times GitHub gives its pushes for, each with the days it surely has.
const PERIODS: [(u64, &str); 4] = [(6, "week"), (27, "month"), (88, "quarter"), (360, "year")];
/// The longest file that a timestamp of a feed is taken for.
const FORMER_FILE_MOST: u64 = 1 << 20;
/// How many commits of the pages that this clone does not have are looked at
/// for a newer feed.
const FORMER_MOST: usize = 200;
/// The biggest file that GitHub takes in a branch.
const FILE_MOST: u64 = 100 << 20;
/// The file that names the domain of the pages, and the one that has GitHub
/// serve each file as it is.
const CNAME: &str = "CNAME";
const AS_IT_IS: &str = ".nojekyll";

/// The environment of the repository whose jobs get the key.
pub const ENVIRONMENT: &str = "release";
/// What GitHub is asked to say of it: a line for each rule but that on
/// branches, and [`SHUT`] when it is for chosen branches alone.
const ENVIRONMENT_IN_WORDS: &str = "(.protection_rules[].type | select(. != \"branch_policy\")), \
     (select(.deployment_branch_policy.custom_branch_policies == true) | \"shut\")";
const SHUT: &str = "shut";
/// The tags of versions, whose jobs publish.
const TAGS: &str = "v*";

/// The pages of a repository on GitHub.
#[derive(Debug)]
pub struct GitHub {
    git: Git,
    /// GitHub's own command.
    gh: OsString,
    /// The remote of the clone that is the repository.
    remote: String,
    /// The repository, such as `alex/notes`.
    pub repository: String,
    /// The folder of the pages that the app's address is: empty, or with a
    /// `/` at its end.
    below: String,
    /// The branch's last commit, and what it holds.
    tip: Option<String>,
    files: BTreeMap<String, Blob>,
}

/// A version's release.
pub struct Release<'a> {
    /// Its tag, such as `v1.3.0`.
    pub tag: &'a str,
    /// The commit it was made of.
    pub commit: &'a str,
    /// Its title.
    pub title: &'a str,
    /// What is new in it.
    pub notes: &'a str,
    /// The version's file.
    pub file: &'a Path,
}

/// A commit that the pages were at.
struct Former<'a> {
    pages: &'a GitHub,
    commit: &'a str,
    /// The folder of the pages that is read.
    below: String,
    /// Its files, where this clone has them. GitHub has the others for long
    /// after nothing leads to them any more.
    here: Option<BTreeMap<String, Blob>>,
    /// Why GitHub did not give a file that it may well have.
    failed: RefCell<Option<Error>>,
}

impl Former<'_> {
    /// The version of the feed that is there, if there is one.
    fn version(&self) -> Result<Option<u64>> {
        let stamp = self.read(TIMESTAMP, FORMER_FILE_MOST);
        if let Some(error) = self.failed.take() {
            return Err(error);
        }
        // What does not read is no feed of anybody's.
        let stamp = stamp.ok().flatten();
        let stamp = stamp.and_then(|stamp| serde_json::from_slice::<Value>(&stamp).ok());
        Ok(stamp.and_then(|stamp| stamp["signed"]["version"].as_u64()))
    }

    /// The feed that is there, if all of it is right.
    fn feed(&self) -> Result<Option<Feed>> {
        let feed = Feed::read(self);
        match self.failed.take() {
            Some(error) => Err(error),
            None => Ok(feed.ok().flatten()),
        }
    }
}

impl Served for Former<'_> {
    fn read(&self, path: &str, most: u64) -> std::result::Result<Option<Vec<u8>>, String> {
        let path = format!("{}{path}", self.below);
        let too_long = || format!("{path}: longer than the {most} bytes it may be");
        if let Some(files) = &self.here {
            let Some(blob) = files.get(&path) else { return Ok(None) };
            if blob.length > most {
                return Err(too_long());
            }
            return self.pages.git.read(&blob.object).map(Some).map_err(|error| error.message);
        }
        let read = self.pages.file_at(self.commit, &path).map_err(|error| {
            let why = error.message.clone();
            self.failed.replace(Some(error));
            why
        })?;
        match read {
            Some(bytes) if bytes.len() as u64 > most => Err(too_long()),
            read => Ok(read),
        }
    }
}

/// The repository on GitHub that `address`, a remote's, is of.
#[must_use]
pub fn repository_of(address: &str) -> Option<String> {
    let address = address.trim();
    let rest = match address.split_once("://") {
        Some((_, rest)) => {
            let (host, path) = rest.split_once('/')?;
            let host = host.rsplit('@').next()?;
            (host.split(':').next()? == "github.com").then_some(path)?
        }
        // `git@github.com:alex/notes.git`
        None => address.split_once('@')?.1.strip_prefix("github.com:")?,
    };
    let rest = rest.trim_matches('/');
    let (owner, name) = rest.strip_suffix(".git").unwrap_or(rest).split_once('/')?;
    let is_name = |name: &str| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !name.starts_with('.')
    };
    (is_name(owner) && is_name(name)).then(|| format!("{owner}/{name}"))
}

/// The remote of `git` that is on GitHub, and its repository.
///
/// # Errors
///
/// If Git fails.
pub fn remote_of(git: &Git) -> Result<Option<(String, String)>> {
    let mut remotes = git.remotes()?.into_iter();
    Ok(remotes.find_map(|(name, address)| Some((name, repository_of(&address)?))))
}

/// The address GitHub serves the pages of `repository` at, unless its owner
/// has a domain for them.
#[must_use]
pub fn usual_address(repository: &str) -> String {
    let (owner, name) = repository.split_once('/').unwrap_or((repository, ""));
    let host = format!("{}.github.io", owner.to_lowercase());
    if name.eq_ignore_ascii_case(&host) {
        format!("https://{host}/")
    } else {
        format!("https://{host}/{name}/")
    }
}

/// The folder of the pages of `repository` that `address` is. `domain` is
/// the one the pages have for themselves, which `CNAME` names.
fn below(repository: &str, address: &str, domain: Option<&str>) -> Result<String> {
    let (_, rest) = address.split_once("://").unwrap_or(("", address));
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (owner, name) = repository.split_once('/').unwrap_or((repository, ""));
    let path = path.trim_matches('/');
    let own = format!("{}.github.io", owner.to_lowercase());
    let is_at_top = match domain {
        Some(domain) => host.eq_ignore_ascii_case(domain),
        None => name.eq_ignore_ascii_case(&own),
    };
    let folder = if is_at_top {
        Some(path)
    } else if domain.is_some() {
        None
    } else {
        // Of a project, at the owner's address or at a domain of the owner's.
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        (first == name).then_some(rest)
    };
    match folder {
        Some("") => Ok(String::new()),
        Some(folder) => Ok(format!("{folder}/")),
        None => {
            let served = domain
                .map_or_else(|| usual_address(repository), |domain| format!("https://{domain}/"));
            Err(Error::new(format!("{address} is not where GitHub serves {repository}"))
                .hint(format!("Its pages are at {served}: say so as `address` in bundle.toml.")))
        }
    }
}

/// Gives `repository` the developer's key, whose file's text is `key`, as a
/// secret of [`ENVIRONMENT`], which only version tags and the main branch
/// get. `git` is a clone of it, and `gh` GitHub's own command.
///
/// # Errors
///
/// If GitHub refuses, as when the account may not change the repository.
pub fn give_key(git: &Git, gh: &OsStr, repository: &str, key: &[u8]) -> Result<()> {
    let gh = |arguments: &[&str]| {
        let mut command = git::command(gh);
        command.current_dir(&git.top).args(arguments);
        command.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
        command
    };
    let failed = "GitHub refused";
    let said = git::output(
        "gh",
        &mut gh(&["api", &format!("repos/{repository}"), "--jq", ".default_branch"]),
        None,
    )?;
    if !said.status.success() {
        return Err(Error::new(format!("{failed}: {}", git::why(&said)))
            .hint("`gh auth status` says whether you are signed in."));
    }
    let main = String::from_utf8_lossy(&said.stdout).trim().to_string();
    // First the environment is shut to every other branch, then it gets the
    // key.
    let environment = format!("repos/{repository}/environments/{ENVIRONMENT}");
    let settings = format!("https://github.com/{repository}/settings/environments");
    let said =
        git::output("gh", &mut gh(&["api", &environment, "--jq", ENVIRONMENT_IN_WORDS]), None)?;
    let there = said.status.success().then(|| String::from_utf8_lossy(&said.stdout).into_owned());
    let is_shut = there.as_deref().is_some_and(|there| there.lines().any(|line| line == SHUT));
    if !is_shut {
        // What GitHub is told of an environment takes the place of all of its
        // rules, so one that has some is for its owner to change.
        if there.is_some_and(|there| !there.trim().is_empty()) {
            return Err(Error::new(format!(
                "the environment `{ENVIRONMENT}` of {repository} has rules of its own, and none on \
                 which branches and tags it is for"
            ))
            .hint(format!(
                "Set its \"Deployment branches and tags\" to \"Selected branches and tags\" at\n\
                 {settings}, and run this again."
            )));
        }
        let policy = r#"{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}"#;
        let mut put = gh(&["api", "--silent", "--method", "PUT", &environment, "--input", "-"]);
        GitHub::done(&mut put, Some(policy.as_bytes()), failed)?;
    }
    let policies = format!("{environment}/deployment-branch-policies");
    let line = ".branch_policies[] | .type + \" \" + .name";
    let said = git::output("gh", &mut gh(&["api", &policies, "--jq", line]), None)?;
    if !said.status.success() {
        return Err(Error::new(format!("{failed}: {}", git::why(&said))));
    }
    let there = String::from_utf8_lossy(&said.stdout).into_owned();
    let wanted = [("tag", TAGS), ("branch", main.as_str())];
    let is_wanted = |line: &str| wanted.iter().any(|(kind, name)| line == format!("{kind} {name}"));
    let others: Vec<String> =
        there.lines().filter(|line| !is_wanted(line)).map(str::to_string).collect();
    if !others.is_empty() {
        return Err(Error::new(format!(
            "the environment `{ENVIRONMENT}` of {repository} is open to more than version tags and \
             {main}: {}",
            git::named(&others)
        ))
        .hint(format!(
            "Whoever may push there could publish with your key. Remove these rules at\n\
             {settings}, and run this again."
        )));
    }
    for (kind, name) in wanted {
        if there.lines().any(|line| line == format!("{kind} {name}")) {
            continue;
        }
        let (kind, name) = (format!("type={kind}"), format!("name={name}"));
        let mut add = gh(&["api", "--silent", "--method", "POST", &policies]);
        add.args(["--raw-field", &name, "--raw-field", &kind]);
        GitHub::done(&mut add, None, failed)?;
    }
    let mut set = gh(&["secret", "set", crate::key::KEY_VARIABLE, "--repo", repository]);
    set.args(["--env", ENVIRONMENT]);
    GitHub::done(&mut set, Some(key), failed)
}

impl GitHub {
    /// The pages of the repository that `git` has as a remote, as they are
    /// now, for an app at `address`. `gh` is GitHub's own command.
    ///
    /// # Errors
    ///
    /// If no remote is on GitHub, it cannot be reached, or it does not serve
    /// `address`.
    pub fn open(git: &Git, gh: &OsStr, address: &str) -> Result<GitHub> {
        let Some((remote, repository)) = remote_of(git)? else {
            return Err(Error::new("this clone has no remote on GitHub").hint(
                "Make a repository of it: gh repo create --source . --push\n\
                 Or name a folder as `to` in bundle.toml.",
            ));
        };
        let mut pages = GitHub {
            git: git.clone(),
            gh: gh.to_owned(),
            remote,
            repository,
            below: String::new(),
            tip: None,
            files: BTreeMap::new(),
        };
        pages.tip = pages.git.fetch(&pages.remote, BRANCH, HERE)?;
        if let Some(tip) = &pages.tip {
            pages.files = pages.git.files(tip)?;
        }
        let domain = match pages.files.get(CNAME).filter(|blob| blob.length < 1024) {
            Some(blob) => Some(pages.git.read(&blob.object)?),
            None => None,
        };
        let domain = domain.map(|name| String::from_utf8_lossy(&name).trim().to_string());
        pages.below = below(&pages.repository, address, domain.as_deref()).map_err(|error| {
            if pages.tip.is_some() {
                return error;
            }
            // Which domain the pages have is lost with them.
            let hint = error.hint.unwrap_or_default();
            Error::new(format!("{}, which has no branch {BRANCH}", error.message)).hint(format!(
                "{hint}\nA domain of your own is named in the file {CNAME} of the branch."
            ))
        })?;
        Ok(pages)
    }

    /// Puts the files of `change` on the pages, in one commit.
    ///
    /// # Errors
    ///
    /// If a file is too big for GitHub, or it refuses the commit.
    pub fn put(&mut self, change: &Change<'_>) -> Result<()> {
        let below = format!("{}{}", self.below, change.below);
        let mut files = self.files.clone();
        // What the feed no longer needs goes, and nothing else.
        files.retain(|path, _| {
            path.strip_prefix(&below).is_none_or(|path| {
                (!is_a_feeds(path) || change.made.keep.contains(path))
                    && !change.beside.gone.iter().any(|gone| gone == path)
            })
        });
        for (path, bytes) in change.beside.files.iter().chain(&change.made.put) {
            if bytes.len() as u64 > FILE_MOST {
                let size = crate::say::size_in_words(bytes.len() as u64);
                return Err(Error::new(format!(
                    "{path} is {size}, and GitHub's pages take no file above 100 MB"
                ))
                .hint("Name a folder of your own web server as `to` in bundle.toml."));
            }
            files.insert(format!("{below}{path}"), self.git.keep(bytes)?);
        }
        if !files.contains_key(AS_IT_IS) {
            files.insert(AS_IT_IS.to_string(), self.git.keep(b"")?);
        }
        let tree = self.git.write_tree(&files)?;
        let (parents, last) = match &self.tip {
            None => (Vec::new(), String::new()),
            Some(tip) => match self.git.about(tip)? {
                (parents, last) if last.lines().any(|line| line == REPLACED) => (parents, last),
                _ => (vec![tip.clone()], String::new()),
            },
        };
        // The line stays until the next version, whatever is done before.
        let made_of = match &change.made_of {
            Some((tag, commit)) => Some(format!("{tag}{MADE_OF}{commit}")),
            None => last.lines().find(|line| line.contains(MADE_OF)).map(str::to_string),
        };
        let made_of = made_of.map_or_default(|line| format!("{line}\n\n"));
        let message = format!("{}\n\n{made_of}{REPLACED}\n", change.why);
        let commit = self.git.commit_tree(&tree, &parents, &message)?;
        self.git.replace(&self.remote, BRANCH, self.tip.as_deref(), &commit).map_err(|error| {
            error.hint(
                "If somebody published at the same moment, run it again. Nothing was changed.",
            )
        })?;
        self.tip = Some(commit);
        self.files = files;
        Ok(())
    }

    /// The commit that the version of the tag `tag` is made of, as the last
    /// commit of the pages says; none when that is of another version.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn commit_of(&self, tag: &str) -> Result<Option<String>> {
        let Some(tip) = &self.tip else { return Ok(None) };
        let (_, message) = self.git.about(tip)?;
        let commit = message.lines().find_map(|line| line.strip_prefix(tag)?.strip_prefix(MADE_OF));
        Ok(commit.map(str::to_string))
    }

    /// Checks that the pages never had a newer feed below `below` than
    /// `feed`, the one they have now, among those that `is_ours` knows as
    /// the app's. What a feed made from an old one lacks, such as a
    /// withdrawal, would be lost.
    ///
    /// # Errors
    ///
    /// If they had one, or GitHub does not tell.
    pub fn check_is_newest(
        &self,
        below: &str,
        feed: &Feed,
        is_ours: impl Fn(&Feed) -> bool,
    ) -> Result<()> {
        // A feed's version is the time it was signed, and it is pushed then.
        let since = feed.version().min(times::now()).saturating_sub(APART);
        let mut asked = 0;
        for commit in self.pushed_since(since)? {
            let here = if self.git.has(&commit)? { Some(self.git.files(&commit)?) } else { None };
            asked += usize::from(here.is_none());
            if asked > FORMER_MOST {
                return Err(Error::new(format!(
                    "{BRANCH} of {} was pushed too often to look for a newer feed in all of it",
                    self.repository
                ))
                .hint("Sign it on the computer that published last, which knows how new it is."));
            }
            let below = format!("{}{below}", self.below);
            let former =
                Former { pages: self, commit: &commit, below, here, failed: RefCell::new(None) };
            if former.version()?.is_none_or(|version| version <= feed.version()) {
                continue;
            }
            // Anybody who may push can write a number: only the app's own key
            // says that there was such a feed.
            if former.feed()?.is_some_and(|former| is_ours(&former)) {
                return Err(Error::new(format!(
                    "{BRANCH} of {} had a newer feed than it has now",
                    self.repository
                ))
                .hint(format!(
                    "An old commit was put back. This puts back the newest, if nothing else came \
                     since:\n  git fetch {remote} {commit}\n  \
                     git push --force {remote} {commit}:refs/heads/{BRANCH}",
                    remote = self.remote
                )));
            }
        }
        Ok(())
    }

    /// The commits that the pages were at since `since`, a time in seconds
    /// since 1970, the newest first, without the one they are at.
    fn pushed_since(&self, since: u64) -> Result<Vec<String>> {
        let days = times::now().saturating_sub(since) / (24 * 60 * 60);
        let period = PERIODS.iter().find(|(surely, _)| days < *surely);
        let period = period.map_or_default(|(_, name)| format!("&time_period={name}"));
        let path = format!(
            "repos/{}/activity?ref=refs/heads/{BRANCH}&per_page=100{period}",
            self.repository
        );
        let line = ".[] | [.timestamp, .before, .after] | join(\" \")";
        let mut gh = self.gh(["api", "--paginate", path.as_str(), "--jq", line]);
        let said = git::output("gh", &mut gh, None)?;
        if !said.status.success() {
            return Err(GitHub::said(&git::why(&said)));
        }
        let since = times::rfc3339(since);
        let mut seen = BTreeSet::from([NO_COMMIT]);
        seen.extend(self.tip.as_deref());
        let said = String::from_utf8_lossy(&said.stdout);
        let mut commits = Vec::new();
        for line in said.lines() {
            // Times of one form are in order as text.
            let mut words = line.split(' ');
            if words.next().is_none_or(|time| time < since.as_str()) {
                continue;
            }
            // What came after, and then what was there before it.
            for commit in words.rev() {
                if seen.insert(commit) {
                    commits.push(commit.to_string());
                }
            }
        }
        Ok(commits)
    }

    /// The file `path` of `commit`, as GitHub has it.
    fn file_at(&self, commit: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let path = format!("repos/{}/contents/{path}?ref={commit}", self.repository);
        let raw = "Accept: application/vnd.github.raw+json";
        let said = git::output("gh", &mut self.gh(["api", "--header", raw, &path]), None)?;
        if said.status.success() {
            return Ok(Some(said.stdout));
        }
        let why = git::why(&said);
        // It says 404 too of a commit that it no longer has.
        if why.contains("HTTP 404") && !why.contains("No commit found") {
            return Ok(None);
        }
        Err(GitHub::said(&why))
    }

    /// Whether a release of the repository has a package of `program`.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn has_released(&self, program: &str) -> Result<bool> {
        let path = format!("repos/{}/releases?per_page=100", self.repository);
        let mut gh = self.gh(["api", path.as_str(), "--jq", ".[].assets[].name"]);
        let said = git::output("gh", &mut gh, None)?;
        if !said.status.success() {
            return Err(GitHub::said(&git::why(&said)));
        }
        let is_a_version = |name: &str| {
            let version = name.strip_prefix(program).and_then(|rest| rest.strip_prefix('-'));
            version.is_some_and(|version| {
                version.starts_with(|first: char| first.is_ascii_digit())
                    && version.ends_with(&format!(".{}", dkv::EXTENSION))
            })
        };
        Ok(String::from_utf8_lossy(&said.stdout).lines().any(is_a_version))
    }

    fn gh<S: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> Command {
        let mut gh = git::command(&self.gh);
        gh.current_dir(&self.git.top).args(arguments);
        gh.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
        gh
    }

    /// Runs `gh`, and says whether what it asked for is there. GitHub says
    /// 404 of what is not, and 422 of a commit it has never seen.
    fn there(gh: &mut Command) -> Result<bool> {
        let said = git::output("gh", gh, None)?;
        if said.status.success() {
            return Ok(true);
        }
        let why = git::why(&said);
        if ["HTTP 404", "HTTP 422"].iter().any(|word| why.contains(word)) {
            return Ok(false);
        }
        Err(GitHub::said(&why))
    }

    /// The error of a call that GitHub answered with `why`.
    fn said(why: &str) -> Error {
        Error::new(format!("GitHub said: {why}"))
            .hint("`gh auth status` says whether you are signed in.")
    }

    /// Runs `gh`, and gives an error that begins with `failed` if it does.
    fn done(gh: &mut Command, input: Option<&[u8]>, failed: &str) -> Result<()> {
        let said = git::output("gh", gh, input)?;
        if said.status.success() {
            return Ok(());
        }
        Err(Error::new(format!("{failed}: {}", git::why(&said))))
    }

    /// Whether GitHub has `commit`.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn has_commit(&self, commit: &str) -> Result<bool> {
        let path = format!("repos/{}/commits/{commit}", self.repository);
        GitHub::there(&mut self.gh(["api", "--silent", &path]))
    }

    /// Pushes what the work tree is at to the repository.
    ///
    /// # Errors
    ///
    /// If it is on no branch, or GitHub refuses it.
    pub fn push(&self) -> Result<()> {
        let branch = self.git.branch()?.ok_or_else(|| {
            Error::new("this commit is on no branch, and GitHub does not have it")
                .hint("Push it, and publish then.")
        })?;
        self.git.push(&self.remote, &branch)
    }

    /// Whether the repository has its pages turned on.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn has_pages(&self) -> Result<bool> {
        let path = format!("repos/{}/pages", self.repository);
        GitHub::there(&mut self.gh(["api", "--silent", &path]))
    }

    /// Turns the repository's pages on, from the branch [`BRANCH`].
    ///
    /// # Errors
    ///
    /// If GitHub refuses, as for a private repository of a free account.
    pub fn turn_on_pages(&self) -> Result<()> {
        let path = format!("repos/{}/pages", self.repository);
        let branch = format!("source[branch]={BRANCH}");
        let mut gh = self.gh(["api", "--silent", "--method", "POST", &path, "--field", &branch]);
        gh.args(["--field", "source[path]=/"]);
        GitHub::done(&mut gh, None, "GitHub did not turn the pages on")
    }

    /// Has GitHub take in the branch, which it does by itself for a push of
    /// a person's and not for one of a job's.
    ///
    /// # Errors
    ///
    /// If GitHub refuses.
    pub fn build_pages(&self) -> Result<()> {
        let path = format!("repos/{}/pages/builds", self.repository);
        let mut gh = self.gh(["api", "--silent", "--method", "POST", &path]);
        GitHub::done(&mut gh, None, "GitHub did not take in the pages").map_err(|error| {
            error.hint(format!(
                "A job may not turn the pages on. If they are off, choose the branch {BRANCH} for \
                 them in the settings of {}, or publish once from your own computer.",
                self.repository
            ))
        })
    }

    /// The names of the files of the release `tag`; none when there is no
    /// such release.
    fn in_release(&self, tag: &str) -> Result<Option<Vec<String>>> {
        let mut view = self.gh(["release", "view", tag, "--repo", &self.repository]);
        view.args(["--json", "assets", "--jq", ".assets[].name"]);
        let said = git::output("gh", &mut view, None)?;
        if said.status.success() {
            let names = String::from_utf8_lossy(&said.stdout);
            return Ok(Some(names.lines().map(str::to_string).collect()));
        }
        let why = git::why(&said);
        if why.contains("release not found") {
            return Ok(None);
        }
        Err(GitHub::said(&why))
    }

    /// Whether the release `tag` is there with the file `name`.
    ///
    /// # Errors
    ///
    /// If GitHub cannot be asked.
    pub fn has_release(&self, tag: &str, name: &str) -> Result<bool> {
        let files = self.in_release(tag)?;
        Ok(files.is_some_and(|files| files.iter().any(|file| file == name)))
    }

    /// Makes the release of a version, or adds its file to the one there is.
    /// One that has a file of that name keeps it.
    ///
    /// # Errors
    ///
    /// If GitHub refuses.
    pub fn release(&self, release: &Release<'_>) -> Result<()> {
        let name = release.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let word = match self.in_release(release.tag)? {
            Some(files) if files.contains(&name) => return Ok(()),
            Some(_) => "upload",
            None => "create",
        };
        let mut gh = self.gh(["release", word, release.tag, "--repo", &self.repository]);
        if word == "create" {
            gh.args(["--target", release.commit, "--title", release.title, "--notes-file", "-"]);
        }
        gh.arg(release.file);
        let notes = (word == "create").then_some(release.notes.as_bytes());
        GitHub::done(&mut gh, notes, "GitHub did not make the release")
    }

    /// Reads the file `name` of the release `tag` into `folder`.
    ///
    /// # Errors
    ///
    /// If it is not there.
    pub fn fetch_released(&self, tag: &str, name: &str, folder: &Path) -> Result<()> {
        let repository = self.repository.as_str();
        let mut gh = self.gh(["release", "download", tag, "--repo", repository]);
        gh.args(["--pattern", name, "--clobber", "--dir"]).arg(folder);
        GitHub::done(&mut gh, None, &format!("the release {tag} has no {name}"))
    }
}

impl Served for GitHub {
    fn read(&self, path: &str, most: u64) -> std::result::Result<Option<Vec<u8>>, String> {
        let Some(blob) = self.files.get(&format!("{}{path}", self.below)) else {
            return Ok(None);
        };
        if blob.length > most {
            return Err(format!("{path}: longer than the {most} bytes it may be"));
        }
        self.git.read(&blob.object).map(Some).map_err(|error| error.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_on_github_names_its_repository() {
        for address in [
            "https://github.com/alex/notes",
            "https://github.com/alex/notes.git",
            "https://alex@github.com/alex/notes.git/",
            "ssh://git@github.com/alex/notes.git",
            "ssh://git@github.com:22/alex/notes.git",
            "git@github.com:alex/notes.git",
        ] {
            assert_eq!(repository_of(address).as_deref(), Some("alex/notes"), "{address}");
        }
        for address in [
            "https://gitlab.com/alex/notes",
            "https://github.com.example.org/alex/notes",
            "https://example.org/github.com/alex/notes",
            "git@example.org:alex/notes.git",
            "https://github.com/alex",
            "https://github.com/alex/../notes",
            "../notes.git",
        ] {
            assert_eq!(repository_of(address), None, "{address}");
        }
    }

    #[test]
    fn the_address_says_which_folder_of_the_pages_the_app_has() {
        let folder = |repository, address, domain| below(repository, address, domain);
        assert_eq!(usual_address("Alex/notes"), "https://alex.github.io/notes/");
        assert_eq!(usual_address("alex/alex.github.io"), "https://alex.github.io/");
        for (repository, address, domain, wanted) in [
            ("alex/notes", "https://alex.github.io/notes/", None, ""),
            ("alex/notes", "https://alex.github.io/notes", None, ""),
            ("alex/apps", "https://alex.github.io/apps/notes/", None, "notes/"),
            ("alex/alex.github.io", "https://alex.github.io/notes/", None, "notes/"),
            // The owner's domain serves each project's pages below its name.
            ("alex/notes", "https://alex.example.org/notes/", None, ""),
            ("alex/notes", "https://notes.example.org/", Some("notes.example.org"), ""),
            ("alex/notes", "https://notes.example.org/a/b/", Some("notes.example.org"), "a/b/"),
        ] {
            assert_eq!(folder(repository, address, domain).unwrap(), wanted, "{address}");
        }
        let said = folder("alex/notes", "https://alex.github.io/other/", None).unwrap_err();
        assert!(said.hint.unwrap().contains("https://alex.github.io/notes/"));
        assert!(folder("alex/notes", "https://a.example.org/", Some("b.example.org")).is_err());
    }
}
