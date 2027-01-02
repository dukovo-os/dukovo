updates.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

updates.toml - which channel of updates the system follows, from where, and what the updater does

# SYNOPSIS

_/system/settings/sysupdate/updates.toml_

# DESCRIPTION

*sysupdate check*, *download* and *stage* read the update server's
repository of releases through one of its channels (*sysupdate*(8), ADR
0466). This file says which, and from which server, and what
*updated*(8) does with what it finds (ADR 0502). Without it, the
defaults hold: the stable channel of Dukovo's update server, checked
once a day, with whoever is signed in told of each update. *sysupdate
channel* _name_, *update hold* and *update set* write it, and keep the
comments and the order of what is there. It is TOML:

```
channel = "beta"
server = "https://mirror.example.org/dukovo/system/"
apps = "auto"

[hold]
system = "2026.3.1"
```

# SETTINGS

*check*
	What *updated*(8) does when it finds an update: *"notify"*, the
	default, tells whoever is signed in; *"download"* fetches the
	system update's files too, then tells; *"off"* checks nothing, and
	*bundled*(8) then asks no catalog and no app's maker by itself
	either, whatever *apps* says. What you run yourself, as *update*(8)
	and *bundle update*, still asks. *update set --check* writes it.

*apps*
	*"notify"*, the default, tells of app updates; *"auto"* has
	*updated*(8) update the apps installed for everyone itself. It is
	one of two settings that say so: *bundled*(8) keeps whether it
	updates them by itself (*bundle update --automatic*), and
	*update set --apps* writes both, so that they agree. *update settings* says when
	they do not.

*metered*
	*"wait"*, the default, downloads nothing while the connection is
	metered; *"download"* takes it as any other.
	*update set --metered* writes it.

*channel*
	*stable*, the default, the releases most people run; *beta*, each
	release two weeks before it is stable; or *nightly*, a build of
	every change, for testing. A system never goes back to an older
	version through a channel: after a move from beta to stable it
	waits until stable passes the version it runs.

*server*
	The repository's address, an _https://_ one, or an _http://_ one
	on a network the owner trusts, by default
	_https://updates.dukovo.org/system/_. A mirror serves the same
	files: everything a server sends is checked against the root this
	system trusts, so a mirror can withhold an update for a while but
	cannot change one, or offer an older one as new.

*canary*
	*true* for a machine that takes each release on the day its
	channel offers it, before the waves reach the rest (ADR 0469), and
	each update of a bundle from a catalog on the day its server first
	sees that version (ADR 0544); *false*, the default. The project's
	own canaries say *true*. Every other machine takes a release when
	its wave opens, from day 1 to day 7, by the number it keeps in
	_/system/state/sysupdate/wave_. A canary also checks for updates
	every hour, and with *canary_name* and its key it reports how it
	does to the update server each hour, which holds the waves of a
	release while a canary is not green (ADR 0533). *sysupdate canary
	enrol* sets it, and *canary_name*, together.

*canary_name*
	The name under which a canary reports, and under which the update
	server lists it: 1 to 32 characters of *a* to *z*, *0* to *9* and
	*-*, the first not *-*. It is the name that *./ob release canary
	add* takes. *sysupdate canary enrol* writes it, by default the
	host name. With *canary = true*, a name and the key in
	_/system/settings/sysupdate/canary.key_ a machine reports; without
	either it takes each release first and reports nothing. A name that
	does not fit is refused when the file is read.

*check*
	What *updated*(8) does once a day, or each hour on a canary:
	*notify*, the default, tells whoever is signed in that an update
	is ready, and changes nothing; *download* fetches the system
	update as well, so that staging it needs no network; *off* checks
	nothing, and keeps *bundled*(8) from looking by itself too.

*apps*
	*notify*, the default, tells of the apps' updates; *auto* updates
	the apps installed for everyone by itself.

*metered*
	What *updated*(8) does while the connection is metered, which
	*netd*(8) says (a card's *metered* setting in *network*(5), or the
	DHCP server's): *wait*, the default, still fetches the channel's
	few small signed files to find out what is on offer and tells
	whoever is signed in, but downloads and stages nothing, of the
	system, its firmware or the apps, until a check finds the
	connection not metered; *download* takes a metered connection as
	any other. *elevate update apply* and *update apply* go ahead
	whatever the connection.

*unattended*
	*true* for a machine nobody watches: *updated*(8) stages each
	system or firmware update by itself, and goes back to the version
	before when the one it runs is withdrawn with that advice.
	*false*, the default.

*restart*
	With *unattended*, the time of day, _HH:MM_ in local time, at
	which *updated*(8) restarts the machine into an update it staged.
	Without it, the update waits for a restart. Only an unattended
	machine takes one: a file with *restart* and without *unattended*
	is refused. *update set --unattended on --restart* _HH:MM_ writes
	both, and *--unattended off* takes the time away with the setting.
	The hour before it is also the window in which *bundled*(8)
	installs the apps asked for with *bundle update --tonight*; without
	it that window is 02:00 to 03:00. *update apply --tonight* restarts
	the computer at its end, on any machine.

*[hold]*
	The versions held back, as *update hold* writes them: *system*,
	a Dukovo version, and *firmware*, a firmware set. A release or set
	no newer than the one held is not taken, nor told of as ready; a
	newer one is taken as usual. A held version gets no security
	fixes. *update unhold* removes the line.

	This file keeps no reason for a hold: *update hold --why* keeps it in
	_/system/state/sysupdate/hold-reasons.json_, with the version it was
	given for, and *update settings --json* says it as *hold_reasons*
	while the hold names that version. Settings put back from before an
	update, with an older hold, bring it back without the reason.

	When the health check falls back from a release, it holds that
	release here too, so that an unattended machine does not stage it
	again at its next check, and keeps why in
	_/system/state/sysupdate/held.json_, which *update settings* and
	*update check --json* read. *update unhold system* takes both away.

	An update put off with *update later* is not here either: it is
	kept in _/system/state/sysupdate/later.json_, which
	*update settings --json* says as *later*. It is not a hold: the
	update is told of again once its day or week is over.

# EXAMPLES

Follow the beta channel:

```
# sysupdate channel beta
sysupdate: this system follows the beta channel from now on; it never goes back to an older version: it waits until the channel passes the one it runs
```

A laptop that takes its updates only when it is not on a phone's
hotspot is as the defaults have it. A machine whose metered uplink
is the only one it has and that must stay current:

```
metered = "download"
```

A server that restarts itself into each update at 04:00:

```
unattended = true
restart = "04:00"
```

A canary named ref-box, as *sysupdate canary enrol ref-box* writes it:

```
canary = true
canary_name = "ref-box"
```

# SEE ALSO

*sysupdate*(8), *update*(8), *updated*(8), *system-release*(8),
*network*(5), *netd*(8)
