<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0971. The boot menu speaks through the boot manager's own HD Audio output, with recordings kept in the tree

- Status: Accepted
- Date: 2026-12-04

## Context

The screen reader speaks from the install stick's first screen on
(ADR 0324), but only once the live system runs. Before it, a person who
cannot see the screen has the stick's menu, which plays a tune on the PC
speaker so that they know when to press S, and, on an installed system, a
start that went wrong: the menu that shows after a start that was not seen
through, and the screen that says a start failed (ADR 0964), say what
happened and what to try, to a person who sees them. Under UEFI the boot
manager draws both (ADR 0960), and every sentence it shows is one entry of
one table (ADR 0964), so speech can say the same words.

Firmware offers a boot program no sound. A UEFI program that wants to speak
has to drive the sound card itself, and has to have a voice to speak with.
eSpeak NG, the screen reader's voice (ADR 0324), is a C program under
GPL-3.0-or-later with 11 MiB of voice data, and its voices mix sampled
sounds from that data into what they say. The boot manager is a Rust
program under Apache-2.0 OR MIT that Secure Boot signs (ADR 0966), whose
`unsafe` code is confined to `efiapi` (ADR 0730) and whose size matters:
`boot.efi` is near 600 KB.

## Decision

- **The boot manager drives the machine's Intel HD Audio controller with
  the kernel's own driver.** `radix-hda` is `#![no_std]` and
  `#![forbid(unsafe_code)]`, and takes its PCI configuration space, its
  register window and its DMA memory from the program that uses it. The
  boot manager gives it those through `efiapi`, which wraps the firmware's
  PCI I/O protocol (configuration reads and writes, the register window,
  memory decoding and bus mastering) and its DMA mapping in safe
  functions, so the list of crates with `unsafe` is the same. One driver
  and one set of codec quirks serve the boot menu and the running system.
- **The sound card is opened only for speech, and given back before any
  start.** The first Ctrl+Alt+S, or `start_speech=on` in `start.env`, opens
  the first HD Audio controller that has an analog output and that no
  firmware driver has open. Before the boot manager starts an image,
  Windows, the firmware's settings or a restart, it stops the stream,
  holds the controller in reset, unmaps and frees its DMA memory and puts
  the device's PCI attributes back, so the kernel finds the controller as
  the firmware left it. A machine whose speech is off never touches its
  sound card. The level is fixed: there is no volume key.
- **The voice is a set of recordings of eSpeak NG, kept in the tree.**
  `ob boot speech` speaks each text of the boot manager's vocabulary
  (`boot/manager/src/speech/vocabulary.rs`) with the eSpeak NG that the
  `espeak-ng` port pins, in the screen reader's voice and rate (`en`, 175
  words a minute), as 22,050 Hz mono trimmed of the silence at each end,
  in IMA ADPCM, and writes one file for each text to `boot/speech/clips/`
  with `boot/speech/clips.toml`, which names each clip's text and file and
  their SHA-256. There is one clip for each fixed sentence and each word
  that a composed sentence (a name, a version, a date, a number) is made
  of, 278 in all, about 2.8 MB. The boot manager says a sentence by
  playing its clips, with 60 ms of silence between words and 250 ms
  between sentences. A host test, and the build, fail when a spoken
  sentence has no clip, or a clip's text or file differs from the
  manifest's, until `ob boot speech` is run again.
- **The recordings are a separate file, named by its hash.** `ob` joins
  the clips into `speech.dat` and writes the file's SHA-256 into the boot
  manager. The boot manager reads `EFI/Dukovo/speech-<first 16 hex digits
  of the hash>.dat` from the partition it started from, whichever path it
  started as, and checks the whole file against that hash before it reads
  one byte of the format. The system carries the file at
  `/system/boot/dukovo/speech-<hash>.dat` beside `boot.efi`, and whatever
  writes a boot manager to a partition writes its speech file first and
  removes the speech files that no boot manager there names afterwards. A
  boot manager and its speech file are one release's, so an older boot
  manager beside a newer file finds its own file until it is replaced.
- **What is said, and when, is the screen's sentences.** Ctrl+Alt+S turns
  speech on and off on every screen of the menu, the stick's included.
  With it on the boot manager says the screen when it appears, each entry
  as the choice moves, the countdown at 5 seconds, and what starts before
  it starts, and always shows the menu, with a countdown of at least 10
  seconds that begins when the first announcement ends. Each sentence's
  spoken form is beside its written form in `words.rs`. On an installed
  system Ctrl+Alt+S writes `start_speech=on` into `start.env`
  (`boot-setup settings --speech` does too), so that speech is on at each
  start; on a stick it lasts for that start, and the entries that start
  the live system add the kernel word `speech`.
- **A machine that cannot speak says so and starts as before.** With no HD
  Audio controller that plays, or with no speech file of this boot
  manager, Ctrl+Alt+S plays a low pair of tones on the PC speaker and
  writes `Speech cannot play:` and the reason below the menu. A controller
  that stops answering stops speech for that start with a line that says
  so.
- **The recordings are under GPL-3.0-or-later.** They are made with
  eSpeak NG and its voice data, so `REUSE.toml` gives them and their list
  that license, and their source is their text, the pinned eSpeak NG and
  `ob boot speech`. They are data the boot manager reads, not part of its
  binary, as the live system's screen reader runs eSpeak NG as a program
  of its own.
- **What is left out.** The boot manager's words are English (ADR 0964), so
  its speech is too. USB audio, Bluetooth and HDMI audio need a driver the
  firmware does not give and a USB stack in the boot manager. There is no
  volume key. Each has a row in `docs/deferred.md`.

## Consequences

- A person hears one voice from power-on to the desktop, and the menu,
  the start-trouble screen and the stick's menu are usable without sight.
  HD Audio covers the analog outputs of nearly every PC and laptop; a
  machine with only USB audio, and servers, which have no sound, get the
  tones and the line.
- A change to a sentence is a change to `words.rs` and a new recording, and
  a host test names the sentence that has none. The recordings are
  binary, so review reads the manifest's text, and the person who runs
  `ob boot speech` listens to what changed. Running it needs the
  `espeak-ng` port built for the build machine.
- The EFI system partition holds about 2.8 MB more for each boot manager
  on it, and the tree 2.8 MB.
- The release builds need no synthesizer: the recordings are the same
  bytes in every build.
- Secure Boot signs nothing new. The speech file is data and no firmware
  runs it, and the hash in the signed boot manager vouches for it: a file
  that is not the one the boot manager was built with is not read, and
  the menu says why.
- The boot tests `boot-manager-speech`, `boot-manager-speech-kept` and
  `boot-manager-speech-stick` record QEMU's HD Audio codec, and the kernel's
  `audio-hda` check plays after the first. What only hardware confirms is
  left to the lab: real codecs, the Realtek and Conexant ones of the lab's
  machines, through their speakers and headphone jacks; a firmware whose
  pre-boot DMA protection is on; and a maker's chime driver that owns the
  controller. The lab checks that the menu logs `speech: playing through`
  and starts; only a person hears it.
- Amends [0964](0964-the-boot-menu-s-look-keys-and-start-trouble-screen.md):
  speech is the third form of each sentence, after the screen's and the
  serial port's. Amends
  [0324](0324-the-screen-reader-speaks-with-espeak-ng-through-consoled.md):
  the screen reader's voice is heard from the boot menu on.

## Alternatives considered

- **A synthesizer in the boot manager.** eSpeak NG would put GPL code and
  11 MiB of data into a signed program that is under Apache-2.0 OR MIT,
  with a C library and its allocator in a program whose `unsafe` is
  confined to one crate. A synthesizer small enough to write in Rust
  would sound unlike the screen reader, so a person would hear two voices.
- **Recordings made when the system is built.** A release's builds must
  agree byte for byte (ADRs 0535 and 0966), and a synthesizer built by each
  build machine's compiler and math library need not give the same
  samples. Recordings kept in the tree are the same everywhere and change
  only when a sentence does, and no build needs a synthesizer.
- **The recordings inside `boot.efi`.** The program would grow from about
  600 KB to more than 3 MB, and GPL data would be part of a program under
  another license. A separate file keeps the data apart, and its hash in
  the program lets the boot manager trust it.
- **A speech file read without a check of its hash.** Any program that can
  write the partition could then change what the menu says, and the menu
  is what a person who cannot see it relies on to know what starts.
- **The PC speaker alone**, as the stick's tune does. A tune says that the
  menu is there, not what it holds, and the speaker plays no words.
