<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Signing in, locking and switching people

On a Desktop install the computer starts at a sign-in screen. It shows
who may sign in, lets a person lock their desktop and leave it running,
and lets another person sign in meanwhile. The full references are
sessiond(8), session(1), session.toml(5), prompt.toml(5) and ADRs 1123,
1124, 1125 and 1126.

## Signing in

The sign-in screen shows the time and date, a tile for each person, and
buttons for accessibility and for power. Choose your tile, type your
password and press Enter. A tile that says *Signed in* is a person who
has a desktop already: their password opens it as they left it.

A wrong password says *That password is not right.* After a few wrong
tries the field waits a few seconds before the next one. Nothing locks
the account.

An account that is turned off, has ended, or may not sign in now or here
says so after the right password and not before. If you see *Too many
people are signed in*, eight people have desktops open: someone has to
sign out (SES-101). If you see *Your desktop did not start*, try again,
or use a text console with Ctrl+Alt+F2 (SES-102).

On a text console, `desktop` takes you to this screen. `desktop --here
COMMAND` starts the old desktop in that console.

## Locking

Press Super+L, or run `session lock` in a terminal. Your desktop locks
when you do not touch the keyboard or the pointer for five minutes. You
can set the time in the `session` group of `windowd.json`
(windowd.json(5)), and an administrator can set a limit it may not
pass. Your programs keep running while the desktop is locked.

The lock screen shows your name and a password field. Type your password
to come back to the desktop as it was. A password typed after the
screen locked again is not used to open anything.

## The secure key

Press Ctrl+Alt+Delete before you type a password. The key is the
system's: no program can keep it from the computer or draw what shows
after it. In a session it opens the secure screen with Lock, Switch
user, Sign out, Change a password and Cancel. On the sign-in and lock
screens it clears the field and says *This is the system's own screen.*
An administrator can have the screens wait for the key before they take
a password (prompt.toml(5)).

A password is typed only on these screens. The screen reader says
*password, 9 characters*, and never what you type.

## Switching people

Choose Switch user on the lock screen or the secure screen, or run
`session switch`. Your desktop locks and keeps running, and the other
person signs in or opens theirs. Up to eight people may have a desktop
open at once. Sound from a desktop that is not in front is not muted.

## The guest

A visitor can use the computer without an account when an administrator
turns the guest on: `elevate session guest on`. It is off until then.
The sign-in screen then shows a Guest tile, last, with *No password.
Everything is erased at sign-out.* Choose it and Sign in: no password is
asked. One guest can be signed in at a time; a guest's desktop locks as
anyone's does, and opens again without a password.

When the guest signs out, the computer erases everything it left: its
home folder, its `/tmp`, its keyring, its sign-in records, the
permissions it gave apps and its shared memory. Every program it started
is stopped first, even one that tried to keep running. The next guest
gets a new user number and an empty home, so a file the last one left
anywhere else is not theirs to read. While this runs, for a few seconds,
the tile says *Guest: getting ready* (SES-103).

The guest signs in at this screen alone: not at a text console, over SSH,
at the shares or the web console. It cannot elevate, install apps for
itself, run jobs, or keep programs running after it signs out. A file it
saves on a USB stick stays on the stick, as any file does.

`elevate session guest off` turns the guest off again; if a guest is
signed in, `elevate session guest off --now` ends its session first, and
what it had not saved is lost. If an account or a group named `guest` is
there already, `session guest on` says so (SES-105).

## Signing out and shutting down

Choose Sign out on the secure screen, or run `session sign-out`. The
desktop's programs are asked to close first. If a window holds unsaved
work, a sheet lists it, and you choose Show to save it, Cancel to stay
signed in, or Sign out anyway to lose it ([The desktop](desktop.md#signing-out-with-work-unsaved)). The power button at the bottom right
of the sign-in, lock and secure screens shuts down or restarts the
computer, or puts it to sleep ([Laptops](laptops.md#sleep)). If other people are signed in, the screen says so and asks for
an administrator's password, since they may lose work that is not saved.

Work with files goes on after the window that started it is closed, but
not after you sign out. If some is left, Dukovo asks first: "Copying 214 files
is not finished". Choose to stop it, to stay signed in, or to sign out when it is
done; then you can lock the screen and leave. Shutting down and restarting ask the
same.

## When Dukovo asks for your password

Some work needs an administrator: changing a file under `/system/settings`, or
one that belongs to someone else. The screen dims and Dukovo itself asks for your
password, on a screen that no program can read or draw on. It says in its own
words what will be done, with which files and where, and what else that means,
such as that it changes the computer for everyone. Your password allows that one
piece of work and nothing after it. If a file changes while you read, it is left
alone, and you are told.

A drive that Windows locked with BitLocker asks for its password or its recovery
key in the same place. Tick "Keep it in my keyring" to have it open without a
question the next time you plug it in and open it; `keyring list` shows the keys
you keep, and `keyring remove` takes one out.

## Accessibility at the sign-in

The button at the bottom left offers the screen reader, the magnifier,
high contrast, larger text and sticky keys. Super+Ctrl+S turns the
screen reader on and off on any of these screens, and in the desktop. What
you turn on stays on for the next time the sign-in shows, and is on in the
desktop that opens.

A braille display that is plugged in shows these screens and types in
their fields ([Braille displays](braille-displays.md)). It shows how many
characters a password has, and not which.

## What an administrator sets

The file `/system/settings/session.toml` (session.toml(5)) says:

- whether the screen shows people's tiles (`show-people`), or asks for a
  name;
- whether anyone may shut down from the sign-in screen
  (`power-at-sign-in`);
- the longest a desktop may stay unlocked without input
  (`lock-after-most`);
- when the screens turn off (`screen-off`, `sign-in-screen-off`);
- when the computer sleeps, and what the lid, the power button and an
  almost empty battery do ([Laptops](laptops.md#sleep)).

`session settings` and the web console change most of these for you.
After a change with an editor, tell the service: `elevate service
sessiond restart`. It locks every desktop, and each person unlocks theirs
with a password.

As an administrator, `session list` shows who has a desktop open, and
`session end N` ends one. `session guest on` and `session guest off`
turn the guest on and off ([The guest](#the-guest)).
