brightness(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

brightness - the laptop panel's brightness

# SYNOPSIS

*brightness* [*up* | *down* | _PERCENT_] [*--json*]

# DESCRIPTION

*brightness* says the brightness of the panel, or changes it. It asks
*sessiond*(8), which keeps the level, over _/system/live/sessiond/socket_
with one request line and reads one answer line, as *session*(1) does.

```
$ brightness
60%
$ brightness 30%
30%
```

*brightness*
	Says the level, in percent.

*brightness up*, *brightness down*
	Moves the level one step brighter or dimmer, and says the new level.

*brightness* _PERCENT_
	Sets the level to _PERCENT_, 0 to 100, with or without a *%*, and says
	the level it is at. The level is on the curve the brightness keys
	step along, which looks even to the eye, and the backlight has only
	its own levels, so the level said can differ a little from the one
	asked for. It is never below 1% of a
	firmware backlight's range (*acpi_video0*), or 5% of a raw (PWM)
	backlight's (*intel_backlight*), so that the panel is not set
	black.

sessiond restores the level at boot, and saves it 2 seconds after the
last change. The person in front of the screen, and root, may read and
set it; another person's request is refused.

*--json*
	Prints one line of JSON instead of the percent:

```
{"format":1,"percent":60,"backlight":"acpi_video0","type":"firmware"}
```

	_format_ is the version of the document, 1. _backlight_ is the
	backlight's name in _/kernel/class/backlight_ and _type_ what its
	_type_ file says, *firmware* or *raw* (*radix-sysfs*(5)).

# EXIT STATUS

0 when *sessiond* answered. Otherwise 1, with its words on the standard
error: that the machine has no backlight, that the person is not the one
in front of the screen, or that *sessiond* is not running (*service
status sessiond* says why). A mistake in the command line is also 1.

# FILES

_/system/live/sessiond/socket_
	*sessiond*'s socket.

_/kernel/class/backlight_
	The backlight and its levels (*radix-sysfs*(5)).

# SEE ALSO

*sessiond*(8), *session*(1), *battery*(1), *hardware*(8), *radix-sysfs*(5)
