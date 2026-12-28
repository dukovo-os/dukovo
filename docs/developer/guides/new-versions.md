<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# A new version

```sh
git commit -am "Version 1.3.0"
dukovo publish
```

Raise `version` in `Cargo.toml` first, and write what is new. `dukovo publish` checks,
tests, packs and signs the app, and asks you once more before anything is public.

## Which number

A version has three numbers, `1.3.0`, and each new one is higher than the last. What
they mean to people:

| Raise | When |
| --- | --- |
| the last, 1.3.0 to 1.3.1 | something works now that did not |
| the middle, 1.3.1 to 1.4.0 | something new is there, and all that they know is where it was |
| the first, 1.4.0 to 2.0.0 | something that they rely on is gone or works in another way |

The third is also right when a command's ID or what it takes changes, since scripts of
theirs call it. The folder `commands/` shows it: a line that goes away in a review is
something that others may use.

## What is new

`dukovo` takes the words from the version's section of `CHANGELOG.md`:

```text
## 1.3.0

- Notes can hold pictures. Drag one in.
- The search finds words with accents without typing them.
- Fixed: a note with an empty title could not be opened.
```

Write what a person can do now, with the best first. Leave out what they cannot see.

## People's data

A new version finds what the old one kept. It reads it, or it loses it:

- A new field in a stored type needs nothing. A new meaning needs a new version of the
  type and a function that brings the old one forward. [Keeping
  data](data.md#a-new-form-for-old-data) shows both.
- Keep a file of each old version beside your tests, and open them all in one.
- People also go back: `bundle rollback` brings the version before, and it finds data
  that the new one wrote. So do not rewrite everything at the first start when it can be
  done as each thing is changed.

## What it may do

A version that asks for a permission which the last one did not have waits on each
computer until its person has seen the new sheet and said yes. Those who do not stay
with the old one. So ask for something new together with what it is for, and never in a
version that mends a fault.

## While the app runs

A computer can take the new version while the app is open. DukUI then offers to start
the app again, and brings back the windows that [`Restore`](reference:Restore) kept. An app
that is in the middle of something hears `SystemEvent::Updated` and may choose the
moment itself.

A program that was started before goes on with its own files, so nothing under it
changes.

## Some people first

`dukovo publish --test` puts out `1.3.0-test.1` for those who installed the app from its
test page. It is the same app with the same data, so ask people who can stand a loss.

## When it was a mistake

A version that is out cannot be replaced. Take it back and publish the next:

```sh
dukovo publish --withdraw 1.3.0 --because "Notes with a picture did not open"
```

People read those words. Their computers go on to a newer version, or back to the last
good one. `--harmful` also stops the app at once, for a version that loses people's work.

## A new SDK

An app that is built with SDK 1.0 runs on Dukovo 1.0 and on every later one, so nothing
is urgent. To use something newer, name the newer SDK:

```sh
dukovo sdk use 1.1
dukovo test
```

From then on the app needs that Dukovo, and people with an older one keep the version
they have. [News](page:news) says what each SDK brings and what to change.

## Troubleshooting

- **"1.3.0 is not higher than 1.3.0, the last one".** A version is final once it is out,
  so raise the number.
- **People do not get it.** Computers look once a day. `bundle update --check` on one of
  them says what it found, and whether a new permission waits for a yes.
- **Settings are at their defaults after the update.** The stored type changed with no
  new version. See [Keeping data](data.md).
