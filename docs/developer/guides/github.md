<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Tests on GitHub

```sh
dukovo new notes --github
dukovo init --github
```

The first makes an app with a workflow, and the second gives one to an app that you
have. It is a file of your own, `.github/workflows/dukovo.yml`, and uses the Action
`dukovo-os/setup-dukovo`.

## What it does

| When | What |
| --- | --- |
| A push or a pull request | Checks the app, runs its tests, those on a Dukovo among them, and packs it |
| A tag such as `v1.3.0` | The same, and then publishes that version |
| Each Monday | Signs the app's feed again, which is good for 30 days |

The page of the run says what was found, line by line, with pictures of what looks
different and with the package to try:

```console
$ dukovo run notes-1.3.0-pr12.dkv
```

It runs apart from your own build, with nothing of its data. Try the app of somebody
you do not know on a test machine that holds nothing else, `dukovo run --name tried
FILE.dkv`, and remove that machine after with `dukovo machine remove tried`.

What `dukovo check` says shows at its line in the pull request too.

## Before the first tag

Publish the first version from your computer. Then give the repository the key, which
goes into the environment `release` and to no other job:

```sh
dukovo publish
dukovo key github
```

From then on, a tag is all:

```sh
git tag -a v1.3.0 -m "Notes can hold pictures"
git push origin v1.3.0
```

The words of the tag, or the version's section in `CHANGELOG.md`, are what people read
as new. [Publishing](../../handbook/src/publishing-an-app.md) says who can publish then
and how to limit it.

## What a job sees that you do not

- A golden picture that differs fails the job, and the page of the run shows both. If
  the new one is right, take it on your computer with `dukovo test --accept` and commit
  it.
- The folder `commands/` is compared with the code and is not written. Run `dukovo test`
  before you push, and commit what it changed.
- No key is there while your crates are built, so a crate cannot take it. The job that
  has the key runs no code of the app's.

## How long it takes

The first run fetches the SDK and builds DukUI. Later ones take both from the cache. A
tag's build takes nothing from a cache, so that what you publish is made of nothing that
another job left behind.

## Elsewhere

GitLab, Forgejo and others run the container `ghcr.io/dukovo-os/sdk`, which has `dukovo`,
the SDK and the test machine. A job in it is three lines:

```sh
dukovo check
dukovo test
dukovo pack
```

The tests that need a Dukovo want `/dev/kvm` in the container. Without it they run too,
only much slower.

## Troubleshooting

- **"the tag v1.3.0 is not at this commit".** The version in `Cargo.toml` and the tag are
  not the same, or the tag is at an older commit.
- **The feed was not signed for a while.** GitHub stops the schedule of a repository in
  which nothing happens for 60 days. The workflow turns it on again each week, so look
  whether somebody turned the workflow off.
- **A test passes on your computer and not there.** It depends on the time, the language
  or the order of files. `TestApp` sets the first two the same everywhere, so look for a
  call of your own to the clock or to `read_dir`.
