<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0676. An interface's MTU can be set, and those above it follow

- Status: Accepted
- Date: 2026-12-22

## Context

Every interface had an MTU of 1,500, or 1,420 for a tunnel, and nothing could
change it. Storage networks run at 9,000 (jumbo frames), some networks behind
a tunnel or in a cloud at less than 1,500, and a virtual machine's host can
say what its network takes.

On Linux an interface above another one gets the lower one's MTU as it is
made. If the lower one's gets shorter, a VLAN's does too, and stays so when
it gets longer again. A bridge follows the least of its ports until it is
told an MTU of its own, and from then on nothing: with a port of a shorter
one, long frames vanish.

## Decision

- **`set_mtu` sets an interface's MTU**, with the control right, from 1,280,
  the least that IPv6 works with, to what its card takes. `max_mtu` beside
  `mtu` says how much that is. 0 takes back what was told.
- **An interface above others never has more than they do.** It has what it
  was told, or as much as those beneath it take if it was told nothing: a
  VLAN what its parent has, a bridge the least of its ports. When theirs
  change, so does its. What it was told is remembered, so that it comes back
  with them.
- **Drivers take frames of up to 9,234 bytes on Intel's gigabit cards and
  9,728 on their 10 gigabit ones,** in as many of the ring's buffers of 2
  KiB as one needs, so an MTU of 9,216 or 9,710. The rings stay as they are,
  and so does the memory they take. The card itself drops frames longer than
  it was told. virtio-net takes 65,535, or what its host says; the host's
  word is its MTU until it is told another.
- **A stack gets longer buffers when it first needs them,** and keeps them.
- **An echo request may be as long as the MTU allows** (ADR 0336 had at most
  4,096 bytes), so that `ping -M do -s 8972` shows whether 9,000 bytes come
  through. Nothing is split on the way out, as before.
- **The cards that cannot have longer frames say so:** their `max_mtu` is
  1,500. `docs/deferred.md` has them.

## Consequences

- TCP asks for segments as long as the MTU allows, from the next connection
  on. A connection that is open goes on with shorter ones when the MTU gets
  shorter.
- A container on the machine's LAN keeps at most 1,500, and gets less with
  its parent.
- An MTU longer than the switch takes loses frames without a word, as on
  every system. netd(8) sets only what its configuration says.
- An MTU below 1,280 is not possible, not even for an interface without IPv6.
  No network that needs one is known.

## Alternatives considered

- **As Linux does it**, with a bridge that stops following once it is told.
  Nobody wants the frames that are lost then.
- **Buffers of 9 KiB or 16 KiB in the rings**, for a frame in one piece. A
  ring of 256 would take 4 MiB for each lane, of memory in long pieces that
  are hard to find later, for a copy that is as fast from 2 KiB pieces.
