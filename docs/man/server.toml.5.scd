server.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

server.toml - where a server stands and what its electricity costs

# SYNOPSIS

_/system/settings/server.toml_

# DESCRIPTION

A rack machine is told apart from its neighbors by where it stands, and
its running cost is what its power draw costs. Neither is something the
machine can tell of itself, so this file holds them: the rack location
the console's Server page shows under the machine's name, and the price
of a kilowatt hour with which the page turns the machine's draw into
money (ADR 0666).

Anyone reads the file, through *hardware server* (*hardware*(8)) and the
Server page. Only root writes it: *hardware server set rack* and
*hardware server set rate* change it, as does the page for an
administrator who has unlocked it. A machine with no file has no rack
location and no rate: the page says the location is not set and shows no
cost. The file is TOML:

```
rack = "Rack B4, U12"
rate = 0.25
currency = "EUR"
```

*rack*
	Where the machine is, as a person would say it: 1 to 64 characters
	with no control character. It is shown as it is written. There is
	no default.

*rate*
	What a kilowatt hour costs, from 0.001 to 100, as a number. The
	command writes a whole number with a point and a 0, *100.0*. There
	is no default: with no rate, or with a rate and no *currency*, the
	page shows the draw and no cost.

*currency*
	The money *rate* is in, as three capital letters of ISO 4217 (*EUR*,
	*USD*, *GBP*). There is no default.

A key that is not one of these is ignored, a file that is not TOML or has
a value of the wrong kind is read as saying nothing, and *hardware server
set* refuses to write over it and says what is wrong, so that a mistake of
a person's is mended by the person.

*hardware server set* writes the file whole, to a file beside it that is
renamed over it, with mode 0644, so that a reader finds the old text or
the new. It writes the three keys and nothing else: a comment, or a key of
another kind, is not kept.

# FILES

_/system/settings/server.toml_
	These settings. Mode 0644, root's.

# EXAMPLES

Say where the machine stands, and what the electricity costs:

```
elevate hardware server set rack "Rack B4, U12"
elevate hardware server set rate 0.25 EUR
```

Take the location away:

```
elevate hardware server set rack --none
```

# SEE ALSO

*hardware*(8), *bmc*(8), *metricsd*(8), *dukovo-admin*(7)
