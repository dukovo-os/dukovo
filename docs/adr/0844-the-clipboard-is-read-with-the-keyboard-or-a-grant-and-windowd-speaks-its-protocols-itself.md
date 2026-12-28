<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0844. The clipboard is read with the keyboard or a grant, and windowd speaks its protocols itself

- Status: Accepted; the desktop keeps the last copy when its program ends, and a history of copies, since [1206](1206-the-desktop-keeps-the-last-copy-and-a-history-that-the-person-turns-on.md)
- Date: 2026-11-28

## Context

Programs in the desktop could not copy to one another. Wayland's
answer is the selection of `wl_data_device`: a program that has the
keyboard says what it can offer, the program that next has the
keyboard is told, and when it pastes, the compositor hands a pipe
from the one to the other. A program without the keyboard is told
nothing, which is the privacy the design promises: a program in the
background does not read what the person copies.

Some programs must read it anyway: a clipboard manager, a remote
desktop, a password manager that clears what it copied. They use
`ext_data_control_v1`, which tells its devices of every selection and
lets them set one at any time. Offered to every program it undoes the
rule above.

Smithay serves both protocols. Its data device keeps the selection's
source and the list of devices to itself, sends a selection to every
device of the focused client without asking, and carries out drags.
Its data control sends every selection to every device. Neither has a
place to leave one program out, and windowd has to: what an elevated
program copies must not reach an ordinary one (ADR 0843).

## Decision

- **windowd speaks `wl_data_device_manager` (version 3) and
  `ext_data_control_manager_v1` itself**, over one clipboard of its
  own (`clipboard`): the source that was last set, the kind of the
  program that set it (ADR 0840), and the devices to tell.
- **Writing needs the keyboard, or the right to watch.** A selection
  set through a data device is taken from the program whose window has
  the keyboard; any other program's source is cancelled. One set
  through a control device is taken at any time.
- **Reading needs the keyboard, or the right to watch.** The program
  with the keyboard is told the selection when it gets the keyboard
  and at each change while it has it. A control device is told of
  every change.
- **Who may watch.** The control global shows to the person's own
  programs, to elevated ones, and to an app whose bundle holds
  `clipboard.read` (ADRs 0841 and 0842). The person's own programs
  need no grant: they run with all the person can reach, the
  clipboard's owner among it.
- **One rule says who may read a selection**: every program may read
  what a program that is not elevated copied, and elevated programs
  alone what an elevated one did. A device whose program may not read
  is told that the clipboard is empty, so that it keeps no offer of
  what was there before.
- **No byte of a copy passes through windowd.** A paste hands the
  reader's pipe to the source that is the clipboard's at that moment,
  if it offered that type. An offer of a selection that has been
  replaced reads nothing.
- **The clipboard is empty when its source is.** When the source is
  destroyed or its program ends, every device is told.
- **A drag goes between one program's windows.** A drag starts only
  from a pointer button press of the program's that still holds the
  pointer, by that press's serial, from one of its windows; any other,
  and one while a drag runs, has its source canceled at once. The drag
  holds the pointer: the program's windows under it are entered with
  an offer of the source's types and actions, and every other
  program's window hears nothing. No window has the pointer, so
  windowd sets its shape by what a drop would do: a copy's (also for
  asking), a move's, or that of no drop. It is dropped on a window of
  the program's whose offer accepted a type and an action, and canceled
  when let go elsewhere (its source is
  told first that it was let go), at Escape, or when its window, its source or
  its program goes. Its offer is never a selection.
- **Left out**, each a row of `docs/deferred.md`:
  - the primary selection, pasted with the middle button. There is one
    clipboard, as on Windows and macOS;
  - drags into another program's windows. A drag reaches only the
    windows of the program that started it;
  - a copy that outlives its program. The data is the program's own
    until something asks; the history that keeps copies is the desktop
    shell's.

## Alternatives

- **Smithay's selection, with a filter in front.** The filter would
  have to sit where Smithay sends offers, which is inside it. Keeping
  a second record beside Smithay's, to correct what it sent, tells a
  program a selection and then takes it back: the offer has been made
  by then.
- **Data control for every program.** Simple, and what most small
  compositors do. A background program then reads every password the
  person copies.
- **Ask the person at each read from the background.** A clipboard
  manager reads at every copy; the question would be asked all day and
  answered without reading.
- **Copy the data into windowd at each copy**, so that it outlives its
  program. windowd would then hold every copied password in its
  memory, and read from a program that may never write.

## Consequences

- Copy and paste work between windows, between an app and the
  person's programs, and from the person's programs into an elevated
  one.
- A bundle's clipboard manager needs `clipboard.read`, and says so on
  its install sheet; the person's own tools need nothing.
- About 670 lines of protocol code are windowd's own to keep to the
  protocols' rules: a source used twice and an offer finished without
  a drop are protocol errors, as is a type added to a control source
  after it was set. Rig tests hold the clipboard's rules, and the test
  that pins which globals each kind of program is offered holds the
  control global to the three kinds above.
- Drags reach only the source program's windows, so no program reads
  or sees what another drags, and the rule for who may read is not
  asked of a drag. A toolkit drags between its own windows under the
  pointer's grab, which only windowd can see across. Drags into other
  programs come into the same module, where that rule already is.
