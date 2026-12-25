<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1039. The test driver and windowd's test input exist only in test images

- Status: Accepted
- Date: 2026-12-12

## Context

A test of an app has to do what a person does: press keys, move the
pointer, click, and see which windows there are and which has the
keyboard. DukUI's own tests drive an app through its platform without a
window server. The boot tests and the lab's tests drive the whole
system, an app in a window of the real desktop, and need input that
arrives the way a keyboard's and a mouse's do, so that the desktop's
shortcuts, its choice of the window that has the keyboard and its rules
for the pointer apply to it.

A way to send input to the desktop is a way for a program to press
keys for the person. ADR 0843 rules that no program reaches another
program's windows or sends them input, and ADR 0881 gives the reader
a protocol that no other program is offered. A test path that a release
image had, even one that only the person's own programs could bind,
would be a keystroke injector in every desktop, and every other path to
one of those is closed.

## Decision

- **The input and the list of windows are a protocol,
  `dukovo_test_input_v1`.** A test binds it and presses and releases
  keys by their evdev codes, types text with the person's layout,
  moves the pointer to a place of the desktop, presses and releases
  buttons, turns a wheel and scrolls by distances as two fingers on a
  touchpad do. It also says what powers the machine and whether it
  saves power, which the programs then hear. It may ask how the screens'
  frames came: how many were drawn, how many came late and how long the
  longest took. It is told of
  each toplevel window by a number, with its app ID and title, of each
  window that closes and of the window that has the keyboard, each batch
  ending in `done`. The window server does the input through the calls a
  device's input makes, so nothing about it is special to the desktop's
  rules.
- **windowd has the protocol only when it is built with the feature
  `test-input`.** The feature is off by default and no release image
  turns it on. Without it the crate has no code for the global, its
  requests or the queue of input, and nothing in a release windowd
  offers or binds them. A windowd of a test image is built apart from
  the one the image installs, and carried to the test.
- **The same feature has `desktop` start the window server that is
  running.** A test windowd that runs from a disk the test carries
  starts itself as the desktop's window server, with the sockets it was
  given, and not the windowd of the image. With `WINDOWD_TEST_DESKTOPD`
  in its environment it has desktopd too (ADR 1201), as only a screen
  session's window server has otherwise: no signal reaches a program of
  a screen session, so a test ends desktopd at a console. The variable is
  `1` for the installed desktopd or holds the path of another, which the
  speed gate brings (ADR 1050).
- **Only the person's own programs are offered it.** A program in a
  bundle's sandbox is offered what any app is, and no way to press keys
  for the person.
- **`dukui-driver` is the test program.** It connects as any program
  does, binds the test input and does what its command line says, one
  line of output for each thing a test can wait for. `dukui-test` is a
  DukUI window that says what it hears. Neither is in an image's
  program lists: a test carries them on a disk.

## Alternatives

- **Input through inputd as a device.** A virtual keyboard handed out
  by inputd would need no window server code, and every desktop would
  have a way to make one. It also gives no list of windows, so a test
  would still need a second way in, and the person's own programs could
  press keys for them on release images.
- **The test input as a permission an app asks for.** A permission is the
  person's to grant, and a person who is asked will grant it. A release
  image has no use for the protocol at all.
- **A runtime switch, such as an environment variable or a setting.**
  Code that exists in a release image is code that can be turned on,
  by a mistake or by a program that sets the variable first.
- **Driving the desktop with QEMU's keyboard and mouse alone.** The
  boot tests do, and keep doing so where the point of the test is the
  device. Typing text a key at a time takes seconds for each line, and
  the window list is not on the screen as text.

## Consequences

- A boot test starts the desktop with a test windowd, an app, and the
  driver from one disk, and checks what the app hears and shows without
  a person's keys and without a screenshot.
- A test image's windowd differs from a release image's by the code of
  the feature, so a test that passes proves the desktop's behavior and
  not that the release image has no way in. The release image's
  absence of the global is checked by a unit test of windowd, which
  lists every global each kind of program is offered.
- The SDK's test machine is the one other image with the test input and
  the driver (ADR 1243). It is no release: the file
  `/system/resources/test-machine` marks it, and it has a person,
  `developer`, who is signed in with no password. No release image may have
  the mark, the person or the driver. A unit test of `ob` checks the lists
  a release is made from for all three, and the boot test `sdk-machine`
  looks for them, and for the test input, on a release's system.
- The `test-input` build of windowd is one more build in a test run:
  windowd, the driver and the test window, with their crates, in a
  target directory of their own, so that the image's windowd is never
  the one with test input. Its host tests and Clippy run with the
  feature on as well, so the code no release image holds is checked.
- What the driver later does beyond input, such as reading a window's
  tree to find a control by its role and name as the screen reader does,
  is served by the same feature, and ADR 0881 says that a release
  windowd has none of it.
