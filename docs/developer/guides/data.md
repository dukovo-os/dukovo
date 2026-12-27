<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Keeping data

Most of what an app keeps falls in one of five:

| What | Keep it with |
| --- | --- |
| The person's own work, which they want to find again and send to others | a [file that they choose](../../handbook/src/dukui-files.md), or a [document](../../handbook/src/dukui-documents.md) |
| What they chose once: units, a font size, a side pane that is hidden | [settings](../../handbook/src/dukui-settings.md) |
| What is in the app and nowhere else, such as notes or a play count | the app's data folder |
| What can be fetched or made again | the cache folder |
| A password or a token | the person's keyring |

The first belongs to the person, and the others to the app. Nobody else reads those:
each app has a folder of its own that other apps cannot open. It is in the computer's
backups, and it is gone when the person removes the app with its data.

## Values that keep themselves

Derive `Stored` for a model, name its file, and register it with `.stored::<..>()`. It
is read before the first window, and written half a second after a command changed it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/settings.rs:model}}
```

That is right for up to some thousand values. It is one file, and each change writes
all of it.

## Files of the app's own

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:own_file}}
```

`FileRef::write` makes a new copy and puts it in the old one's place, so a file is
never half written, not even when the power goes. Read and write in a
[task](../../handbook/src/dukui-subscriptions.md), and never in `view`.

For thousands of things to search through, take a database such as SQLite with the
crate [`rusqlite`](https://docs.rs/rusqlite), in a file of the data folder and in
`cx.spawn_blocking`.

## A new form for old data

A field that you add needs nothing: an older file lacks it, and it takes its value
from `Default`. When the meaning of what is stored changes, count the version up and
say how the old becomes the new. Keep the old type for it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:older}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:newer}}
```

A file of version 1 goes through version 2 to version 3, so each step is written
once and stays as it is. Test every one, because you will not see it go wrong
yourself:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:test}}
```

People also go back to the version before. A file that a newer version wrote is left
alone by the older one, which starts from its defaults and says so in its log. In
files of your own, write a version number in the first line, and refuse what is newer
in words that a person understands.

## What can be made again

`app::cache_folder()` is for thumbnails, downloads and results that took long. The
system may empty it, so look before you read. What is only in memory goes when
`trim` asks for it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/app/settings.rs:cache_folder}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/app/settings.rs:TrimLevel}}
```

## Secrets

The program `keyring` keeps a secret in the person's keyring, locked with their
password. An app reads its own entries there and needs no permission for it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:secret}}
```

Call these in `cx.spawn_blocking`. A [`Secret`](reference:Secret) is left out of
recordings, of the inspector and of what an AI client is shown. Give the secret on
the program's input as here, never as an argument: arguments can be read by others.

## Write failures

A disk can be full. DukUI tries a stored model again by itself, and the app shows it
where the person would look:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/app/settings.rs:stored_status}}
```

## In a test

Each `TestApp` has a data folder of its own that is empty at first. `set_stored` puts a
value there before the app starts, `stored` reads what the app kept, and
`fail_stored_writes` has the disk refuse.

## Troubleshooting

- **A setting is lost between runs.** The app lacks `.stored::<..>()`, or the type has
  `#[stored(skip)]` on that field.
- **All settings are gone after an update.** The old file could not be read and was set
  aside beside the new one. The app's log says which field was wrong: its type changed
  with no new version.
- **Data of the app from its folder is not in the installed one.** `dukovo run` gives
  the app data of its own, so that you never harm yours.
- **`data_folder` panics.** It was called in `main`, before the app runs. Make the
  model with `App::model_with`.
