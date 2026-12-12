prompt.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

prompt.toml - whether a password is typed only after Ctrl+Alt+Delete

# SYNOPSIS

_/system/settings/console/prompt.toml_

# DESCRIPTION

*consoled*(8) asks for the passwords *elevate*(8) needs, on the bottom
line of a console (ADR 0251). No program is given *Ctrl+Alt+Delete*,
the secure attention key, and none can keep it from consoled (ADR
0708): what shows after that key is consoled's own line, never a
program's picture of it.

This file says whether a password prompt waits for the key (ADR 0846).
Where it does, a person who types a password only after pressing the
key themselves never types one into a line a program drew to look like
the prompt, at a console or over the desktop.

consoled reads the file when it starts and when it is sent SIGHUP,
which *service consoled reload* does. The file does not have to be
there.

# KEYS

*secure-key =* *"optional"* | *"required"*
	With *"required"*, a password prompt takes no character until
	Ctrl+Alt+Delete was pressed while it showed. Its line says what is
	asked for and then _Ctrl+Alt+Delete: type it    Esc: close_ where
	the password is typed otherwise, and the screen reader says the
	same. The key clears the line for typing, and the prompt is then as
	any other. *Esc* and *Ctrl+C* close a prompt before the key too.

	The setting covers the sign-in and lock screens of *sessiond*(8)
	too: they say _Press Ctrl+Alt+Delete to sign in_ (or _to unlock_)
	and take no character of a password until the key was pressed
	while they showed.

	With *"optional"*, a password is typed as soon as its prompt shows.
	The key still clears what was typed and shows the prompt as
	consoled's own. *"optional"* is the default, and what holds with no
	file.

A question about an app's permission waits for no key under either
value: its answer is one letter and no secret.

The setting holds for the prompts asked from then on. One that waited
when the file was read stays as it was asked.

A value that is neither, a key consoled does not know, and a file that
is not TOML are logged by consoled with the file's name, and leave the
key optional.

# EXAMPLES

Have every password wait for the secure key:

```
secure-key = "required"
```

and tell consoled:

```
elevate service consoled reload
```

# FILES

_/system/settings/console/prompt.toml_
	The setting, an administrator's to write.

# SEE ALSO

*consoled*(8), *sessiond*(8), *elevate*(8), *authd*(8), *desktop*(1),
*accessibility.toml*(5)
