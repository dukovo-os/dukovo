<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The words of the kit

What we mean by the words that these pages use, with the page that says more.

**AI client**
: A program with a language model in it that a person runs, and that uses other apps for
  them. [For AI clients](../../handbook/src/dukui-ai-clients.md)

**App**
: To people, what they start from the Super menu. In code, the [`App`](reference:App) that
  `main` describes and launches.

**App ID**
: The name that is yours alone, such as `org.example.notes`: a domain that you hold,
  backward, and the app's name. It never changes, since updates and data hang on it.

**Bundle**
: An app as it is handed out and installed: one signed file, `.dkv`, with the program, its
  words and its icon. It leaves nothing behind when it is removed.

**Card**
: A question that the system shows in its own frame, such as whether an app may use the
  camera or a client may delete a note. An app can neither draw one nor press one.

**Catalog**
: A place that many bundles come from, with one signature over all. Dukovo's own is one.
  An app on a page of its own needs none.

**Chain**
: A command with all that came of it: the tasks that it began and the commands that those
  sent. It remembers who began it, a person or a client, to the end.

**Command**
: One thing that a person can do in an app, with its words, its key and its rules. In
  code, a variant of an enum. [Commands and menus](../../handbook/src/dukui-commands.md)

**Component**
: State with a `view` and a `run`: a window, or a part of one. [Components and
  models](../../handbook/src/dukui-components.md)

**Document**
: A window that is a file. It saves itself and keeps its earlier versions.
  [Documents](../../handbook/src/dukui-documents.md)

**DukUI**
: The kit that windows are made with: elements, layout, text, commands and tests.

**dukovo**
: The command that makes, runs, tests and publishes an app.
  [The SDK](../../handbook/src/sdk.md)

**Element**
: What `view` gives back: a button, a row of them, or the whole window.

**Feed**
: The signed list of your app's versions, which people's computers read for updates.

**Golden picture**
: A picture that a test compares with, so that a look changes only when you mean it to.

**Key**
: Three things. On the keyboard. What names a row of a list, `.key(..)`. And what signs an
  app, `dukovo key`.

**Manifest**
: `manifest.json` in a bundle, which says all that the system has to know of it. It is made
  for you from `bundle.toml`, `Cargo.toml` and your code.

**Message**
: A sentence of the app's in one language, in a Fluent file under `i18n/`. [Words and
  languages](../../handbook/src/dukui-words.md)

**Model**
: State and commands with no view, which several windows share.

**Permission**
: Leave to use something beyond the sandbox. Some are given at the install, and others are
  asked for as they are needed. [What an app can use](page:reference/services)

**Preview**
: A function that gives the app in a state worth seeing. `dukovo preview` shows it as you
  write. [Previews](../../handbook/src/dukui-previews.md)

**Query**
: A question that a script or an AI client may ask an app, and that changes nothing.

**Recording**
: What went into an app in a debug build, so that the same can be seen again.
  [Finding a fault](../guides/faults.md)

**Sandbox**
: The room that an app runs in, with what it was given and nothing else.
  [How an app is kept safe](../guides/safety.md)

**Scheme**
: Dark, light or high contrast.

**SDK**
: All that an app is built with, for one release of Dukovo and with its number.

**Subscription**
: Something that an app listens to for as long as its state says: a clock, a folder, a
  stream.

**Task**
: Work away from the window, which comes back as a command. [Tasks and
  subscriptions](../../handbook/src/dukui-subscriptions.md)

**Test machine**
: A Dukovo in a window on your computer, on which `dukovo run` tries your app.

**Token**
: The name of a color or a size by what it is for, such as the ground of a card. It has the
  right value in each scheme. [Colors and themes](../guides/colors.md)

**View**
: What a component looks like now, made from its state.
