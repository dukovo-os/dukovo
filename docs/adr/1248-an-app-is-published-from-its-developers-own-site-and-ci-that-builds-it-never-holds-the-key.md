<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1248. An app is published from its developer's own site, and the job that builds it never holds the key

- Status: Accepted
- Date: 2026-12-24

## Context

The catalog takes apps of other developers from Phase 27b on. Until then,
and for whoever wants it so after that, an app comes from its developer. A
bundle can already name an update feed of its own (ADR 0390), but making
one took a folder that had to be kept, an address to be typed into the
manifest, and a run each month.

Two more things made a release by hand a risk. The developer key signs
the app and its feed, and whoever has it can give everybody who has the
app another one. And each crate an app is built from runs code of its own
while it is built, so a build beside the key gives every one of them a
chance to read it.

## Decision

- **`dukovo publish` puts a version out in one step.** `[publish]` in
  `bundle.toml` says where to, at which address people reach it and which
  key signs. The first run asks and proposes these lines. The manifest's
  `update` is made from them, so that every computer packs the same bytes,
  and no key but that one signs.
- **It goes to a folder that a web server serves, or to GitHub:** the
  branch `gh-pages` for the page and the feed, and a release for each
  version. `dukovo` writes the branch with `git` and asks the rest of
  `gh`, so it holds no account's token. There is no service of Dukovo's
  in between, no account and no count of downloads.
- **What is served is all there is to know.** The feed holds each version
  with its day, what is new in it and why it was withdrawn. `publish` reads
  it back, checks every signature, and signs what comes next. It goes on
  from any computer that has the project and the key. The library
  `bundle-feed` does it, for `bundle feed` too.
- **An old feed is never signed again as the newest.** Each computer notes
  how new the feed was when it last signed it, and refuses to go on from
  an older one. It also compares the folder with what the address serves.
  For `gh-pages` it asks GitHub for the pushes since the feed was signed
  and reads the feed of each commit that was there: one that is newer, and
  that the app's key signed, was taken away. A job of CI, which has no
  notes, knows it from this alone.
- **Only a person begins an app's feed.** An address that has none may be
  that of a new app, or one whose feed was lost with its withdrawals. So
  the first version comes from the developer's computer and never from a
  job. Where the address cannot be reached to see, and where the pages on
  GitHub have no feed and the repository has versions of the app in its
  releases, `publish` asks, which `--yes` does not answer and `--first`
  does.
- **A version is final.** `publish` wants everything committed, what the
  program is built from among it, the same commit once the app is built, no
  file of the program's written meanwhile, and a higher version than the last
  one. It says what the version asks
  people for that the last one did not, and asks before anything is public.
  A version can be withdrawn (ADR 0593) and is never replaced.
- **A feed is good for 30 days**, and each `publish` and `publish --renew`
  begins them anew. `dukovo doctor` says so a week before the end.
- **Test versions are a feed of their own,** below `test/`: the same app,
  key and data, with versions such as `1.3.0-test.2`, which are lower than
  1.3.0. Nobody gets one who did not install one.
- **In CI, one job builds and another signs.** The first checks, tests and
  packs the app, which runs its code, and has no key: it signs with one it
  makes and throws away. It builds from the crates that the commit's
  `Cargo.lock` names and fails where the lock does not fit the app. The
  second has the key and runs nothing of the app's. It takes the package
  apart, holds everything in it that the commit can vouch for to the
  commit, signs it and puts it out. `publish` refuses to build where it was
  given a key by the environment. What no commit can vouch for is the building job's word: the program, an icon
  that comes from Dukovo's own set, the licenses and the list of the crates
  it is made of, and the pictures on the page. An install shuts the program
  into the permissions of the manifest, which the commit does vouch for.
- **The key of the job is a secret of the environment `release`,** which
  GitHub gives to jobs of version tags and of the main branch alone.
  `dukovo key github` sets it up, and refuses where the environment is open
  to other branches. It says first that whoever may push those can publish.
- **A job without the key fails only when something is left to do.** Who
  publishes from their own computer keeps the same workflow and gets no
  mail about it.
- **A key can move while it is still there.** `dukovo key move` signs a
  link from the old key to the new one (ADR 0592), kept in the file
  `rollover` beside `bundle.toml`, which each later bundle holds. The next
  root of the feed is signed by both. A client starts a feed from its
  first root that names the manifest's key, so a person who installs the
  app after the move never relies on the old key.
- **The app's page is one file, made from the bundle and the feed.** What
  the app may do is read from the bundle that the button hands over, so
  the page cannot promise less than the app asks for. It has no script and
  fetches nothing, and its policy forbids both. The developer's words are
  shown as text: HTML in them is not run, and a picture from elsewhere is
  not loaded. Its pictures are the app's previews marked
  `#[dukui::preview(page)]`, taken anew with each version. The page
  itself is light or dark as the reader has it.
- **An update says what is new** where the person sees it, from the signed
  feed: in `bundle update --check` and in the updater's JSON.
- **`bundle install` takes the address of the app's file,** which the page
  has, over https alone. The key is new to the computer then, so only TLS
  says that the file is from the address that the person typed. Each
  update after that is held to the key. The file is fetched by the
  person's own program, and bundled gets it as it gets any file.

This record amends ADR 0390 in two points: a feed's client may start from
a later root than the first, as above, and the feed has the words on what
is new and the day of each version, signed with the rest.

## Alternatives

- **A service that hosts apps until the catalog opens.** It would need
  accounts, moderation and rules for taking an app down, all of which the
  catalog brings in Phase 27b.
- **The feed's state in a folder of the developer's.** It is lost with the
  computer, and two computers sign two histories.
- **Signing in the job that builds.** One job fewer, and any crate of the
  app can take the key with it.
- **Signing without a long-lived key, by the identity GitHub gives a job.**
  Every computer that installs the app would have to trust GitHub's word
  for it, and an app could not leave GitHub.
- **A longer feed, so that nobody has to renew it.** A copy of the feed
  that somebody holds back hides an update for as long as it is good.

## Consequences

- An app has a page, a file to install and updates by itself from the
  first `dukovo publish`, wherever files can be served.
- A person who loses the key can publish nothing more for the people who
  have the app. `dukovo` says so when the key is made, and before the
  first publish it offers to write a copy to be kept elsewhere.
- GitHub stops scheduled jobs of a repository in which nothing happened
  for 60 days. The renewing job enables itself again at each run.
- Whoever may push to the repository can hold updates back by putting
  `gh-pages` back or removing it, though not have an old feed signed. A
  ruleset for `gh-pages`, the tags `v*` and the main branch says who may.
- GitHub's Pages take up to 1 GB. Only the newest three versions stay in
  the branch; the others are in their releases.
- The commit a publish makes on `gh-pages` replaces the one before, so
  that old versions do not pile up in each clone. Other people's commits
  on the branch stay.
