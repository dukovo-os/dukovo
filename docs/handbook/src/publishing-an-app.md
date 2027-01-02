<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Publishing an app

`dukovo publish` puts a version of your app where people get it. It needs a
folder that a web server serves, or a repository on GitHub, and no account
with anybody else. People open the app's page, press **Get it for Dukovo** and
have it. From then on their computers find each new version by themselves.

```
$ dukovo publish
```

## The first time

`dukovo` asks where the app goes, and shows the lines it writes into
`bundle.toml`:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/published.toml:publish}}
```

With `to = "../site/notes"` it writes to a folder, and how that reaches your
web server is up to you. On GitHub it uses the pages of the repository, and
each version gets a release. For that, sign in with GitHub's own command,
`gh auth login`.

`key` is the public half of the key that signs the app. **Keep a copy of the
key itself.** A computer takes an update only from the key the app came with,
so without it nobody who has your app ever gets a new version from you.
`dukovo key copy FILE` writes one, locked with a password. To have a password
on the key itself, type `dukovo key password`; each command that signs then
asks for it.

## A version

Raise `version` in `Cargo.toml`, write what is new, commit, publish. What is
new comes from the version's section of `CHANGELOG.md`, or from the words of
its tag, or `dukovo` opens your editor. People read it on the page and in
the updater before they take the version.

`dukovo` then checks the app, runs its tests and packs it. When the version
asks people for a permission that the last one did not, it says so, and it
asks you once more before anything is public. A version is final. When one
turns out bad, take it back and publish the next:

```
$ dukovo publish --withdraw 1.3.0 --because "Notes with a picture did not open"
```

People who have it read those words, and their computers go on to a newer
version or back to the last good one. `--harmful` also stops the app at once,
for a version that loses people's work.

## The page

The page is made anew with each version. Its name, summary, icon and
permissions come from the very file its button installs, so it says all that
the app asks for. Two things on it are yours to write:

- **Words.** `page.md` beside `bundle.toml`, in Markdown. Without it the page
  has the first paragraph of `README.md`.
- **Pictures.** Mark up to four [previews](dukui-previews.md), and the page
  has them, taken anew with each version.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/coming_from.rs:page}}
```

The page has no script and fetches nothing from elsewhere, so nobody learns
who looked at it. `page = false` in `[publish]` makes none.

## For a few people first

```
$ dukovo publish --test
```

puts out `1.3.0-test.1`, then `1.3.0-test.2`, at `test/` below the app's
address. Whoever installs the app from there gets each later test version,
and nobody else gets any. It is the same app with the same data. To go back,
they install it from its own page.

## From GitHub

`dukovo new --github` gives a new app a workflow, and `dukovo init --github`
an app you have. Each push is checked, tested and packed, and the page of the
run says what was found, with the package there to try:

```
$ dukovo run notes-1.3.0-pr12.dkv
```

It runs apart from your own build, with nothing of its data. Try the app of
somebody you do not know on a test machine that holds nothing else,
`dukovo run --name tried FILE.dkv`, and remove that machine after with
`dukovo machine remove tried`.

Publish the first version from your computer, since only you know that there
was none before. Then the repository can do it as well. Give it the key once:

```
$ dukovo key github
```

After that, a tag publishes:

```
$ git tag -a v1.3.0 -m "Notes can hold pictures" && git push origin v1.3.0
```

Two jobs share the work, for the sake of the key. Each crate your app is
built from runs code while it is built and tested, and could read what the
job holds. So one job builds and has no key. Another has the key, runs
nothing of the app's, holds the package it was given to the commit that is
tagged, and signs it.

Whoever may push to the main branch or push a tag can publish, and whoever may
push to `gh-pages` can keep an update from people. Say who that is with
[rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets)
in the repository's settings: one for the branches `main` and `gh-pages`, and
one for the tags `v*`.

## In another CI system

The container `ghcr.io/dukovo-os/sdk` has `dukovo`, one SDK, its Rust and the
test machine. A job there does what the Action's does:

```sh
dukovo check
dukovo test
dukovo pack
```

`dukovo pack` writes three files: the `.dkv`, which people install; its
`.label`, which is the package without its files, for a store to read first;
and its `.symbols`, by which you read a crash report's addresses. Keep the
symbols of every version you hand out. They are in no package.

A store shows your app from the folder `page/`: `page.toml` with its
categories and the words to find it by, `en/about.md` and `en/new.md` (and the
same for each other language), and `pictures/NAME-light.png` with
`NAME-dark.png`. `dukovo check` says what is missing or too large, and
`dukovo preview --page` shows the page in light and dark. dukovo(1) has the
bounds.

```toml
{{#include ../../../userspace/programs/sdk/dukovo/src/check/page/page.toml:page}}
```

`dukovo report` prints what the three found as Markdown when `DUKOVO_REPORT`
named a folder for them. To publish, a second job gets the key in
`DUKOVO_KEY`, its password in `DUKOVO_KEY_PASSWORD`, and the first one's
package, and runs `dukovo publish --built FOLDER`.

## A package that others can make again

The same project packs to the same file, byte for byte, on every computer
with Linux or Windows. Whoever doubts a package can build it from its source
and compare. On macOS the compiler can choose other instructions for a
function, which do the same, and then the file is another one. This makes the
same file on all three:

```sh
dukovo pack --reproducible
```

Say so beside your source, since a package made with it is compared with
one that is made with it too. Such an app works a little harder: a frame of
its window costs the processor about 1 % more, and reading a picture 3 % to
30 %, by its format.

## Every 30 days

A computer has to be able to tell the newest version from an old one that
somebody serves again. The app's feed is therefore signed for 30 days, and
each publish begins them anew. Between versions, sign it again:

```
$ dukovo publish --renew
```

The workflow does so each week. `dukovo doctor` warns a week before the end.
After it, people keep the version they have and get no other until you renew.

## Another key

To change the key while you still have the old one, for example since a
laptop was lost that had a copy:

```
$ dukovo key move
```

The old key signs that the new one takes its place. Commit the file
`rollover` that this leaves beside `bundle.toml`: each later version holds
it, and computers follow it. When the old key is gone for good, there is no
way to do this, and the app has to begin again with a new ID.

## Fonts for every program

An app that only wants a font for itself carries it in its own `[files]`. A
bundle that brings fonts for the whole computer, such as the letters of a script
that Dukovo has no font of, or signs of mathematics, is a project of its own with
no code:

```
id = "org.example.fonts"
name = "Example Fonts"
summary = "Fonts for Arabic and Hebrew."
kind = "files"
version = "1.0.0"
license = "OFL-1.1"
sdk = "1.1"

[fonts]
folder = "fonts"
```

Put the font files (`.ttf`, `.otf`, `.ttc`) and their licenses (`.txt`) in the
folder. `dukovo check` says of each file what is wrong with it, and
`dukovo pack` writes the index that programs find the fonts by. Give each
weight a file of its own: a variable font counts as its plain weight alone.
Arrows and signs need no word from you: a program takes those that its letters'
font lacks from a font that has the common ones. Dukovo has a font for emoji.
Try it with `elevate bundle install --for-everyone FILE.dkv` on a Dukovo of your
own, and start a program again to see the fonts in it. bundle.toml(5) has the
bounds.

## Troubleshooting

- **"… is older than the one this computer signed last".** The
  folder or the branch was put back to an earlier state. Bring the newest
  one back. Signing the old one again would hide the versions after it from
  everybody.
- **"gh-pages … had a newer feed than it has now".** Somebody put an older
  commit on the branch. The commands below the error bring the newest back.
- **"… whether … serves one could not be seen".** The folder has no feed, and
  the app's address did not answer. If no version was ever published there, say
  so with `dukovo publish --first`. If one was, bring its files into the folder
  first: a feed that begins anew says nothing of the versions and withdrawals
  before it.
- **"… has a page that `dukovo` did not write".** `index.html` there is yours.
  `page = false` in `[publish]` keeps it. Or give the app a folder of its own
  at the end of `address`.
- **The page is there and people get no update.** Computers look once a day.
  `bundle update --check` on one of them says what it finds and why it takes
  nothing.
- **"… this job lacks the app's key".** The workflow has a version to publish
  or a feed to renew and was given no key: `dukovo key github` gives it one.
