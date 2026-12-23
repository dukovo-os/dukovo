<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0750. A hardware profile is sent only as its owner read it, and nothing ties it to a person or another profile

- Status: Accepted
- Date: 2026-12-22

## Context

Which drivers to write next has been judged by public archives of Linux
probes. They say what Linux users run, not what Dukovo's users run, and
nothing says which of their devices have no driver here. Problem reports
(ADR 0531) carry a machine's PCI and USB IDs, but only from machines
whose owner hit a problem and wrote it up.

The usual answers send too much, or tie what is sent together. Debian's
popularity-contest sends every week by a timer, under a random ID kept on
the machine. Fedora's smolt kept a lasting ID for each machine.
linux-hardware.org publishes each probe whole, and a whole list of
devices is close to unique. A person who is asked to share has to be able
to read what goes, to know that no part of it names them, and to know
that it cannot be tied to what they sent before.

## Decision

- **A profile goes only when an administrator sends it.** No timer sends
  one, and no setting makes one be sent. It describes the whole machine,
  so only an administrator drafts, sends or deletes one. `profiles =
  false` in report.toml(5) takes the offer off every screen and refuses
  the rest (RPT-107).
- **It is built from a fixed list of fields**, never by cutting things
  out of a fuller record. The list is `dukovo-hardware-profile 1`, which
  reportd's `profile` module writes and dukovo-privacy(7) names in full:
  the system's version, channel and edition; the maker, model and family
  of the machine, and what kind it is; its board, its firmware, its
  processor and its memory; each device by its PCI or USB numbers, with
  its class, its driver and whether it works; each disk and monitor by
  its model. A new field takes a new number of the format and a change of
  this record.
- **A second check runs on what the list gives.** A text that holds one of
  the machine's serial numbers, MAC addresses or its machine ID, or has one
  of its host names, account names or Wi-Fi networks, or a word of an
  account's full name, in it as a word, is left out, and the person is told
  which field it was. A serial number of fewer than 5 characters is in too
  many texts to be looked for inside one, and leaves out a text that is it
  and nothing else. A name is found only as a word of its own: one written
  together with other letters, as in a script without spaces, is not found,
  and the person, who reads every byte, is the last check. Where one of
  those lists cannot be read, for any reason but that it is not there,
  nothing is drafted. The serial numbers are those of the firmware's tables
  (the machine's, its board's, its memory's, its power supplies' and
  batteries', with the asset tags), of the disks, of the USB devices and of
  the monitors. One that is a maker's name in the same tables, as some
  firmware gives for an asset tag, is none. The whole text is looked at,
  before it is cut to 64 characters.
- **How many, where and in which slot are not told.** Parts that are the
  same in every field are listed once, and the count is shown to the person
  only (two of one card, one of which failed, are two lines): the number of one card says much about which machine it is and
  nothing about its driver. The devices are sorted by their numbers, so
  that their order tells nothing about how the machine is cabled. PCI
  addresses, USB ports, the names a USB device gives itself, network
  names and a monitor's week of manufacture are nowhere in it.
- **Devices for personal health are never in it**, where they say that
  they are (USB class 0Fh); the person is told how many were left out. Many
  such devices declare another class, so every other part can be left out by
  its number, and the devices that are plugged in, or may be, are shown
  apart, with a sentence that says what they may tell.
- **The person reads the exact bytes.** reportd keeps the draft as it
  keeps a report's (ADR 0568): a send names the draft and the SHA-256 of
  the text that was read, and reportd sends those bytes. Nothing can be
  typed into a profile. The one thing a person adds is a tick on a device
  that has problems.
- **Nothing ties two profiles together.** A profile carries no machine ID
  and no lasting key. The server gives each a random 128-bit ID, and the
  machine makes a new 32-byte key for each, whose hash the server keeps
  and which deletes it. The one word about the past is `first_share`:
  whether this system never had a profile taken before. It lets the
  totals tell machines from profiles sent again.
- **The request says no more than the text.** Each profile goes over a
  TLS connection of its own, with session resumption off, one request on
  it, no cookie, and the `User-Agent` that every machine of that version
  sends. reportd sends it; a browser never talks to the reports server.
  The machine's log says that a profile was sent and never its ID, as a
  problem report takes lines of the log along.
- **The machine keeps what it sent**, under
  `/system/state/reports/profiles`, for root alone: the server's ID, the
  key and the text, so that the person can read it again and delete it.
  One the server did not take is tried for 30 days, with the waits of a
  report. When the answer to a try was lost, the server may have the
  profile: it is marked so before each try goes out, and kept, past the 30
  days too, until it is deleted. Deleting it sends it once more with the
  same key, which the server answers with the ID it has, and deletes that.
- **A profile that waited goes at a time of its own.** After an outage,
  everything that waits would else go out at once from one address, and tie
  the profile to a problem report and its number, and to the machine's
  other profiles. Each entry has a random time between 5 minutes and 3
  hours, chosen once, that every try after the first is held by; one look
  at the queue sends one profile at most, and none when it tried a report;
  and a try whose time passed while nothing looked, as on a machine that
  was off, is put off by 5 to 20 minutes. The first try, which the person asked for just now, is at once.
- **A new profile is asked for only when there is something new in it**:
  once on a system that never shared one, and after an update that
  changed whether one of the devices in the last one works. The machine
  compares by itself; nothing is sent for it.
- **The server keeps the fields and publishes totals.** It refuses what
  is not exactly the format, keeps the day a profile came and not the
  time, keeps no address, and deletes a profile after 365 days. Each row
  of the public totals counts one thing: a device, a machine's model, a
  processor. With a device it says in how many profiles it works and how
  it fails where it does not, how many of them run each release and how
  many of those say it works; with a machine's model, its kind. No row
  joins one part of a machine with another. The totals show nothing that
  fewer than 5 profiles share, are rounded down to a multiple of 5, and
  move only once 5 new profiles came, so that no one profile's arrival can
  be seen in them.
- **The project never tries to find out whose a profile is.** It does not
  tie one to a person, a machine, a problem report or the update server's
  records, and gives single profiles to nobody. dukovo-privacy(7), the
  reports server and the public page all promise that.

## Consequences

- The project gets a count of the hardware its users run and of how each
  device does under each release, without a way to follow one machine.
- Two profiles of one machine look alike, as those of two machines of one
  model do. The totals count profiles, and `first_share` estimates the
  machines.
- A machine that is installed anew says again that it is the first. So
  does one whose `/system/state` was put back from before it shared.
- A profile whose person deletes it here while the server cannot be
  reached stays there until they delete it again: the machine keeps the
  key until the server says that it is gone.
- A list of devices is still close to unique for someone who has the
  machine's list from elsewhere and could read single profiles. That is
  why they are never published.
- A machine with no way out can write its profile to a file, and nothing
  takes that file yet.

## Alternatives considered

- **A lasting ID for the machine**, by choice or not. It would show one
  machine's devices getting better over updates, and would tie every
  profile of the machine together.
- **Signing profiles** with a key of the machine's, against forged ones.
  The key is a lasting ID.
- **Sending again on a schedule** after one yes. Each of those is sent
  without a person having read it.
- **Publishing each profile.** A list can be matched to a machine that
  someone has seen.
- **Sending from the browser.** The reports server would see the
  browser's address and headers, and a page with a fault could send what
  nobody read.
- **Editing the text.** A person could write their name into it, and a
  text that reportd did not write would have to be checked as a
  stranger's.
