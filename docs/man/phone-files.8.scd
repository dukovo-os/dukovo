phone-files(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

phone-files - the files of a person's phones and cameras

# SYNOPSIS

*phone-files --serve* _N_

# DESCRIPTION

phone-files shows the files of a phone, a camera or a music player that is
plugged in as folders in _/phones_ (ADR 1232). It speaks MTP and PTP, the
protocols that they have for it, over the device that *radix-image*(4)
describes, and is the one program that reads what they answer.

*authd*(8) starts it as the person at the screen when one is plugged in, or
when a program of theirs first looks into _/phones_, and hands it the devices.
It has nothing else: no home, no network and no way to another device. Each
person has a _/phones_ of their own, and sees only their own phones there. It
is not started by hand, and ends by itself ten minutes after nobody needed it.

# WHAT IS SHOWN

Each phone is a folder with the name its owner gave it, or its maker's, and in
it is a folder for each storage: the phone's own, and its card. A phone that is
locked, or that was not told to transfer files, is an empty folder until it is.
On Android that is chosen in the notice about USB; an iPhone asks whether to
trust the computer. An iPhone and most cameras show their photos and nothing
else.

Files are read as they are needed, so a video plays without being copied. What
the phone itself adds, removes or changes shows by itself, where the phone
tells of it. A file that the phone does not describe when it is asked is not in
its folder's list, and is asked for again at the next look. Atlas says how many
photos could not be read.

# WRITING

Files can be put on an Android phone, renamed and deleted. A file is written
from its start to its end, and is on the phone when it is closed: programs
that change a file in the middle are told that they cannot. Dates and
permissions stay as the phone sets them, and there are no links. A folder is
deleted only when the phone, asked right before, says that nothing is in it. A
phone does one thing at a time, so nothing is renamed while a file is being
copied to it.

From a camera, an iPhone or a music player, files are copied and, where it
allows that, deleted. What it refuses to do fails as on a drive that is
write-protected.

# UNPLUGGING

When nothing is being copied a phone can be unplugged at any time. When it is
unplugged in the middle of a copy the copy fails, and the job waits for the
phone (*file-job*(8)).

When somebody else signs in at the screen the phone becomes theirs, once
nothing on it is in use any more.

# FILES

_/phones/_
	The phones and cameras of the person who looks.

_/system/live/authd/files/NUMBER/phones_
	The socket where the programs of the person with this account number ask
	what no file says: whether a phone is locked, which of its files are
	photos, and the small pictures of them; and where they let go of one.

# EXIT STATUS

0 when nobody needed it any more or authd told it to end, 1 when it cannot
serve, with the reason in the log, and 2 for a mistake in the command line.

# SEE ALSO

*authd*(8), *file-job*(8), *radix-image*(4), *volumed*(8)
