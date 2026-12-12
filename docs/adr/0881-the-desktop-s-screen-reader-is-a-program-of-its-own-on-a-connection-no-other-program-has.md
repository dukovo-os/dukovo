<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0881. The desktop's screen reader is a program of its own, on a connection no other program has

- Status: Accepted
- Date: 2026-11-29

## Context

Programs say what their windows hold in updates they push (ADR 0880).
Something has to read them, keep each window's tree, decide what to
say, and take the reader's keys.

That something reads every window, an elevated program's too, and is
told which keys the person presses with the reader key held. ADR 0843
rules that what the accessibility interface tells of an elevated
window is no ordinary program's: on a desktop where any program can
register as a reader, any program reads the administrator's windows.
The systems that let any program be an assistive technology have spent
years fencing that in afterwards.

The window server holds the screens and the keys of everything the
person does. What it parses, it parses for all of that.

## Decision

- **The reader is `desktop-reader(8)`, a program of its own.** It is
  the person's process, with no rights beyond theirs, and has no
  unsafe code. It keeps a copy of every window's tree, reads by the
  rules the consoles read by (ADR 0884), and says what ADR 0883 lists.
- **The window server starts it, and only it.** windowd starts the
  reader when consoled says that something reads the screens to the
  person (ADR 0882) and ends it when nothing does. It is started with
  one end of a pair of sockets as its connection to the desktop,
  whose number is its one argument.
- **The reader's protocol shows on that connection alone.**
  `dukovo_reader_v1` is a global only the reader's connection is
  offered. A program that connects to the desktop's socket does not
  see it, and one that binds it by a guessed number is ended with a
  protocol error. There is nothing to register and no setting that
  names another reader.
- **Through it the reader is told** of each window, by a number that
  is not used again while it runs, with its title, its program and
  whose it is; which window has the keyboard; each update of a
  window's tree, as a descriptor it answers with `read`; the keys
  pressed with the reader key held; and whether the desktop is in
  front. The window server's own lists, menus and notices are the
  tree of window 0, which the reader reads as any other.
- **It is never told what a person types.** Of a key that goes to a
  program it hears one of four words: that speech should stop, that
  the cursor may have moved along its line or to another line, or
  that some other key was pressed. That is what the consoles' reader
  makes of a key, and no more.
- **It asks the window server** to have words said and a text screen
  shown on a braille display, both of which go through consoled; to
  pass an action on to a window's program; and to draw the mark
  around what it reads.
- **A reader that ends is started again,** three times in a minute at
  the most, and the person is told by a notification and in words
  that it started again. One that cannot run is not started over and
  over.

## Alternatives

- **The reader inside the window server.** It saves a process and a
  protocol. The window server would then parse JSON from every
  program, and a fault in the reader's rules would take the desktop
  down with it.
- **Any program may be the reader, with a permission.** A bundle's
  permission is the person's to grant, and a reader with it reads
  the password an administrator types into a window that is not
  protected. Third-party assistive programs are a real need; they
  get an interface of their own when one is designed with them, and
  not this one by a checkbox.
- **The consoles' reader, readerd, reads the desktop too.** readerd
  is the voice. It runs as a service of the system's and knows
  nothing of windows; giving it the desktop's trees would put every
  person's windows in one process of the system's.

## Consequences

- The accessibility part of ADR 0843 is kept by construction: the
  only reader of an elevated window is the one the window server
  started.
- The window server reads no tree. What it adds to the reader's
  protocol is counting and passing on.
- The reader can be replaced, restarted and tested by itself: its
  unit tests drive it with updates and keys, and windowd's tests run
  the real reader against the real window server over a pair of
  sockets.
- A person who wants another screen reader than Dukovo's cannot
  choose one yet. That is a cost, logged in `docs/deferred.md` with
  the interface it waits for.
- A windowd built for test images, with the feature `test-input`, also
  serves the test driver, and a release windowd has no code for it
  ([1039](1039-the-test-driver-and-windowd-s-test-input-exist-only-in-test-images.md)).
