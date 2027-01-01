<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0989. keysd alone speaks to security keys and smart cards

- Status: Accepted
- Date: 2027-01-01

## Context

The kernel passes the packets of card readers and security keys on and knows
nothing of them (ADR 0988). Signing in, encrypted disks, SSH and programs
that know PKCS#11 all want to use them, at the same time and for different
people.

On Linux any program of the person at the screen opens a security key's
hidraw file, and pcscd hands a card to every program that asks, with raw
commands. Such a program can spend the tries of a PIN, three for a card and
eight for a key, after which a card is locked and a key has to be erased. A
card that took its PIN from one program works for all others.

What comes from a device is chosen by a stranger. What a program asks may
be, too.

## Decision

- **One service, keysd, opens the files of `/devices/keys`.** It has a view
  of that folder, of who is at the computer, and of nothing else: no network
  and no disk. It is Rust, with the protocols of the crates `security-key`
  (CTAP2), and `smart-card` (CCID and PIV).
- **It is asked for a task, never for raw messages.** What it does is a list
  of ten requests: what is plugged in, register, prove, unlock a card, sign,
  decrypt, set a PIN. No request passes a command of the caller's to a device.
- **The system asks for the proofs that open something; people ask for the
  rest.** Registering a key and proving that one is there, by key or card,
  are root's to ask: authd and what opens the disks. They decide what a proof
  is worth, and keysd keeps no account and no list of keys.
- **Only the person at this computer uses a card or sets a PIN.** That is the
  person whose session has the screen, or who is signed in at a console, as
  the kernel's record of each process's session says. A session over SSH, a
  job, the web console or a help session of the same person does not: the
  person may be elsewhere, and the card is not theirs to reach from there.
  Anyone may ask what is plugged in.
- **A card unlocked by one person works for that person alone**, until it is
  taken out, locked, or the person leaves the computer. Then keysd takes its
  power, which makes the card forget the PIN. Nobody else can even try a PIN
  on it meanwhile.
- **keysd keeps no PIN.** A PIN is in memory for the one request it came
  with. A card's key that wants the PIN for each signature is asked for it
  each time.
- **The last try of a PIN is spent only by who was told that it is the
  last.** The first request that would spend it is answered with that
  instead.
- **A PIN that was given before does not stand in for one that is wrong.** To
  prove that the person knows the PIN, the card takes it anew. A wrong one
  then locks the card for everybody.
- **One thread a device, and one a connection, both bounded.** A key that
  waits to be touched holds up nobody who asks for another device. A program
  that ends takes back what it asked, so the key stops blinking.
- **A security key is open only while it is used; a card has power from the
  first request until it is taken out.** Reading the keys of a card takes
  seconds on some, and its PIN is forgotten with its power.
- **The SSH agent offers a card's keys after those of the keyring**, to
  programs at the computer, and signs with them while the card is unlocked.
  They are in the list while the card is locked too, so that ssh says which
  key it wanted and the log how to unlock it.

## Alternatives

- **pcscd with libccid, and libfido2.** They are C, they parse what devices
  say with the rights of root, and give each program the raw commands.
- **The files of `/devices/keys` for the person at the screen**, as Linux's
  udev rules do. Each program of the person's could then lock the card, and
  sign with it once the PIN was given to another.
- **A question on the screen at each use of a card.** Without a trusted
  place to ask, a program could show the same question. A touch of the key,
  which some want for each signature, does this better.
- **keysd decides who a proof signs in.** Then it would hold accounts, and a
  fault in the code that reads a stranger's bytes would be a way to sign in.

## Consequences

- While a card is unlocked, every program of its person at the computer can
  sign with it, as with a key in the SSH agent. `security-key lock` ends that.
- Two security keys at once cannot register, and of two locked cards none is
  unlocked: the PIN would go to one that was not meant. keysd says to leave
  one in.
- A program that needs its own commands to a card, such as one that loads
  keys onto it, does not work with keysd. Keys are made on another computer
  for now.
- Security keys from before FIDO2 (U2F alone) have no PIN and are not used.
