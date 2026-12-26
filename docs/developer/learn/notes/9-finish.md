<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 9. Finishing

After this step you have looked at the app in every theme, language and size,
and have a file to hand out. No code changes.

## Look at it

```sh
$ dukovo preview
```

The window shows your preview alive: press and type in it. It also shows it in
other themes, languages and sizes, and as a screen reader says it. To get the
same as picture files, run `dukovo preview --png pictures`.

Look for words that are cut off, a pane too narrow to use, and places that do
not make sense when read from right to left.

![The finished app, with one note open](picture:docs/developer/learn/notes/step-8/src/main.rs#library)

## Check it

```sh
$ dukovo check
```

It looks for what the compiler cannot see, such as a word that no message file
holds or a permission that `bundle.toml` does not ask for. Then it shows every
preview in each theme, size and language, and reports what a person could not
read, reach or make out. `dukovo check --fix` corrects what has one right
answer and says each change before it makes it.

## Run it

```sh
$ dukovo test
$ dukovo run
```

`dukovo run` starts a test machine and runs the app on a Dukovo. Try it with the
keyboard alone: Ctrl+N, type, Ctrl+Z.

## Pack it

```sh
$ dukovo pack
```

It writes the signed `.dkv` file that you hand out. The signature is made with
your developer key. Save a copy with `dukovo key copy`, because people who have
your app can get no updates from you without it.

## Where to go from here

- To translate the app, add a file of messages in `i18n/<language>/`.
- [Accessibility](../../../handbook/src/dukui-accessibility.md) says what
  DukUI does by itself and what an app adds.
- [Windows](../../../handbook/src/dukui-windows.md) covers more than one window.
- [Files](../../../handbook/src/dukui-files.md) covers documents that the
  person chooses, in place of the app's own folder.
