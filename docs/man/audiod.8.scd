audiod(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

audiod - keep the sound outputs as the settings say

# SYNOPSIS

*audiod*

# DESCRIPTION

audiod keeps the sound outputs of _/devices/audio_ as *audio.toml*(5)
says (ADR 0320). Spark runs it as the *audiod* service.

It gives every output the volume, or none while muted, and points
_/devices/audio/default_ at the output the settings name. With none
named, or the one named not there, it is the output plugged in last
while audiod ran (a USB headset), or else the first. It does the same
when an output comes or goes, which the kernel tells it
(_/kernel/device_changes_, *radix-sysfs*(5), ADR 0821), and does nothing
between.

audiod reads the file each time it uses it, so what *audio*(1) changed
is what the volume keys change next. After changing the file by hand,
have audiod give the outputs what it says:
```
# service audiod reload
```

audiod reads the keyboard, _/devices/kbd_, beside the consoles: the
volume keys change the volume by 5 and unmute, and the mute key mutes or
unmutes. Each change is saved to the file and given to the outputs at
once, and logged:
```
audiod: volume 55%, muted
```

While a graphical session is in front, the volume keys are *sessiond*(8)'s,
which its window server tells of each press, so that the level shows on
the screen. sessiond says *keys mine* on audiod's socket, and audiod
leaves the keys alone while that connection lives: one press is one
step. On sessiond's own screens and on the text consoles audiod reads
them as above, and so it does again when sessiond ends.

At each change of the volume, the mute or the outputs, *audio*(1)'s among
them, audiod writes what the sound is to
_/system/live/audio/state.json_: *percent*, *muted* and *outputs*, each
with its *name*, a *label* a person knows it by (*Speakers*, or a USB
device's product name) and *plays* for the one in use. A new file takes
the old one's place, and audiod removes it when it ends.

audiod plays nothing itself, and holds no output: programs play on the
outputs directly, one at a time (*audio*(1)).

# THE SOCKET

audiod listens at _/system/live/audio/socket_ for root and for the account
*session*, as the kernel says who connected (ADR 1209). A connection says
one line and gets one, *ok* or *no* _words_:

*volume* _N_*%*, *volume up*, *volume down*
	Sets the volume, or steps it by 5, and unmutes.

*mute*, *unmute*, *mute toggle*
	Mutes or unmutes.

*output* _NAME_
	Has the output _NAME_ play, and keeps it in the settings.

*keys mine*
	The volume keys are the caller's for as long as the connection lives.

A change is answered *ok* _N_, the volume it left, followed by *muted*
while muted. At most 8 connections are held, and one has 2 seconds to
say its line.

# FILES

_/system/live/audio/state.json_, _/system/live/audio/socket_
	What the sound is, and the socket of *THE SOCKET*.

_/system/settings/passwd_
	Which user the account *session* is.

_/system/state/audio/audio.toml_
	The settings, which audiod writes when a key changes them; Spark
	makes the folder for it.

_/devices/audio_, _/devices/kbd_
	The outputs and the keyboard, which its service file grants.

# SEE ALSO

*audio*(1), *audio.toml*(5), *sessiond*(8), *radix-files*(7), *service.toml*(5), *spark*(8)
