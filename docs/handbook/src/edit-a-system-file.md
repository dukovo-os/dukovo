<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Edit a system file

The settings of Dukovo and its services are text files, most of them in
`/system/settings`. The [Text editor](text-editor.md) opens them like any other,
and an administrator can save them from it. You do not have to start the editor
as the administrator, and it is better not to: then only the one save has those
rights.

## Step by step

1. Open the file, from Atlas or in a terminal:

   ```
   $ text-editor /system/settings/alerts.toml
   ```

   A bar says that the file belongs to the system.
2. Change what you want. A name that the file cannot hold, or a value that does
   not fit, is underlined at once. Rest on a name to read what it does; its
   manual page says the rest.
3. Press **Ctrl+S**. Dukovo asks for an administrator, on a screen of its own
   that no app can draw or read.
4. Many programs read their settings only when they start. The bar then says
   what is still to do, with the command to copy.

If you are no administrator, the file is open for reading. **Save as** makes a
copy that you can change and hand to one.

## When the file would not work

The files of services and of the SSH server are looked at by the very programs
that read them, before they are saved. When such a program could not start with
the file, the editor says so in the program's own words and offers to go to the
line. You can save all the same.

Take care with `/system/settings/ssh/sshd_config` when you sign in to the
computer from afar: with a file that does not work, you could lose the way in.
Keep the connection you have open until a second one works.

## Taking it back

**Undo** in the bar after a save puts back what was in the file, and asks for an
administrator again. For what is older, a [snapshot](updates.md) has the file as
it was.

## Without the desktop

In a terminal, on a server or over SSH, `nano` does the same work:

```
$ elevate nano /system/settings/alerts.toml
```
