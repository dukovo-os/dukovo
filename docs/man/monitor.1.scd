monitor(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

monitor - see why the computer is slow, and what uses most

# SYNOPSIS

*monitor*

# DESCRIPTION

System monitor says in a sentence what slows this computer: a disk, a
processor or a connection that is busy, memory that runs short, heat, or a
drive that is full. Where one program is the cause, the sentence names it.
When nothing is wrong, it says so.

Below it, a tile for the processor, the memory, the disk, the network and the
heat has the number of now and a line of the last minute. The list has the ten
programs that use most, each with its share of what it uses most of, its
processor time and its memory. The numbers of a program are the middle of the
last five seconds. Two different programs of the same name have the folder of
each beside it. All programs of other people are one row.

A look is taken once a second while the window can be seen, and none while it
cannot. A number that the computer does not give is said to be missing, and is
never shown as zero.

*Pause it* has a program of your own stand still, with all its processes. It
keeps its memory and its open files, and stays paused when the window closes.
What waits for the program, such as another program that needs a file it has
locked, waits until it goes on. *Go on* lets it go on, as undo does. The
desktop, your session, the system's services, what runs as the administrator
and the programs of other people cannot be paused.

*Show it* brings the program's window to the front.

# WHAT IT CALLS SLOW

The sentence is made from the last half minute, or from the seconds since the
window opened, three at least. What comes first in this list is said first. A
program is named when it used over a third of the part.

[[ *What*
:- *When it is said*
|  Memory
:  Less than 5 percent is left, and the kernel swaps
|  Disk
:  It works 90 percent of the time
|  Processor
:  90 percent of all cores is in use
|  Heat
:  A sensor is within 5 degrees of its limit
|  Network
:  90 percent of the connection's speed is in use
|  Drive
:  97 percent is full
|  One program
:  It has 90 percent of a whole core or more

# KEYS

[[ *Keys*
:- *What they do*
|  _Tab_
:  Go from button to button, and to the list
|  _Up_, _Down_
:  Go through the list
|  _Menu_
:  What can be done with the program
|  _Ctrl+Z_
:  Undo a pause
|  _F1_
:  This page

# FILES

_/processes_
	What each program uses.

_/kernel/block_, _/kernel/class_
	What the disks, the network and the sensors do.

_/system/live/metrics/now_
	The power that the processor takes, as *metricsd*(8) measures it.

# FOR AI CLIENTS

A client that you let look can ask *monitor.summary* for the sentence and the
tiles, which name no program. *monitor.programs* has the names of the ten
programs and what each uses, and no command lines: it is asked for as reading
is. *monitor.pause* and *monitor.go-on* take a number from that list, and a
pause can be undone.

# SEE ALSO

*help*(1), *launchers*(5), *metricsd*(8), *ps*(1), *top*(1)
