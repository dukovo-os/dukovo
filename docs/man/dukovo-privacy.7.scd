dukovo-privacy(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-privacy - what Dukovo keeps and what it sends

# DESCRIPTION

Dukovo's privacy promise (ADR 0212):

- *No telemetry.* Dukovo collects nothing about how it is used. No part
  of it sends usage figures, crashes, identifiers or anything else about
  its user or the machine to anyone on its own. A crash is reported only
  when a person chooses to, reads the whole report and sends it (*SENT
  WHEN THE USER SENDS IT*).
- *Nothing leaves the machine unless the user starts it*, but for what a
  network needs to work and the update checks, each listed below. A
  program the user runs sends what it is asked to; Dukovo itself sends
  nothing on its own.
- *No account and no ads.* Dukovo needs no online account, and shows no
  ads.

Each service that sends something on its own is listed here, with what
it sends, where and how to turn it off, before it ships. Anything sent
that is not listed is a bug.

# KEPT ON THE MACHINE

*The log and the audit log*
	In _/system/state/log_, by *logd*(8): 90 days of the log and a year
	of the audit log, in at most 4 GiB or a tenth of their file system
	(*log*(5)).

*When Dukovo went to the internet*
	In _/system/state/timed/went-out_,
	_/system/state/sysupdate/went-out_ and
	_/system/state/went-out/apps_, by *timed*(8), *updated*(8) and
	*bundled*(8): for each day the server, how often, and when last. Not
	what was asked or answered. The first two have each server that
	answered, and the third each that was asked, also as updated looks
	for app updates. 90 days, in at most 450 lines each, which everyone
	on the computer can read. The maker's server of an app that one
	person installed for themself is in a file of its own,
	_/system/state/went-out/apps-UID_, which only they and root read.
	Where a server sent Dukovo on to another, the first alone is there.
	Settings shows them on its page Overview (*settings*(1)). The
	services under *SENT ON ITS OWN* that say so are not in them, nor is
	what a person asks for.

*The crash log*
	In reserved memory, shown at the next boot and kept in the log
	(*radix-debug*(7)). It goes into a report only if the user copies
	it there.

*Crash dumps*
	When the kernel panics, a text dump of its state, in reserved memory
	until the next boot and then in _/system/state/crash_: the ten
	newest, in at most 64 MiB, readable by root alone (*dumps*(8),
	*radix-debug*(7)). It holds what the kernel held, including the
	contents of its stacks. A report of the panic holds the dump's
	*Panic* section alone, which is what the screen showed; it holds
	none of the stacks' words. Any more of the dump goes into a report
	only if the user copies it there.

*Crash records*
	When a signal ends a program, as SIGSEGV does, the kernel keeps a
	record of how, in its memory, until *reportd*(8) reads it: three
	of its registers and up to 64 KiB of the program's stack, which can
	hold secrets. Only root can read the records, and they are never
	written to a disk (*radix-crashes*(4)). *crashrecords=off* on the
	kernel's command line (*dukovo-boot*(7)) makes none.

*Crashes*
	In _/system/state/reports/crashes_, by *reportd*(8), in files that
	root alone reads: for each crash of a program, a service or the
	kernel, the program's name and version, the service, the user, the
	time, the signal, the frames of the stack as module and function
	names and offsets, and a signature of them. Not the registers, not
	the bytes of the stack, and not the program's environment. At most
	100 crashes, within 8 MiB, each for 30 days or until *report
	forget* puts it away.

*Reports*
	The reports that were sent, in _/system/state/reports/sent_: the
	number the server gave each, a key that asks the server about it,
	and its title and time; and the reports that wait for the network, in
	_/system/state/reports/queue_, with their text, until they are sent
	or 30 days have passed. The person's reports are theirs: *report
	list* shows a user only their own.

*Hardware profiles*
	In _/system/state/reports/profiles_, by *reportd*(8), in files that
	root alone reads: for each profile an administrator sent, its text,
	the ID the server gave it, the day it counts from and the key that
	deletes it, until *hardware share delete* (*hardware*(8)) deletes it;
	and those that wait for the network, for 30 days at most. One that
	the server may have all the same, as the answer to a try was lost,
	is kept past that, with its text and key, until it is deleted. A
	file with nothing in it says that a profile was sent once, and stays.

*Notifications*
	In _/system/state/notifyd_, by *notifyd*(8), in files that root
	alone reads: the last 200 of each account, for 14 days at most, or
	until you clear them. *notifications set history session* keeps none
	on the disk, and *off* none at all (*notifications*(1)). Your own
	programs outside a sandbox and root's read yours, and no other
	account's.

*Metrics*
	In _/system/state/metrics_, by *metricsd*(8): a row of the
	processors, load, memory, disks, filesystems, network cards,
	temperatures and services for each minute of the last two weeks, and
	each hour's average, least and greatest for 13 months
	(*metrics*(1)). It says how much the machine does, never what is
	in a file or what anyone does with it. The newest row is also in
	_/system/live/metrics_, which a boot starts without.

*Alerts*
	The active alerts and the newest 1000 to 2000 changes, the
	messages not yet delivered for 24 hours at most, and for each
	browser that asked for alerts its name, its push service's address
	for it and the key to encrypt for, in files of _/system/state/alerts_
	that root alone reads (*alertd*(8)).

*Websites*
	For each website of *website*(8), a file in nginx's data folder, in
	which nginx writes each request's time, status and number of bytes
	sent, and no address, no path and no agent. *logturn*(8) turns it
	over each day and keeps two copies, so a request is kept for about
	two days, in files that root and nginx read. *website count* counts
	the files once a day and keeps in
	_/system/state/websites/counts.json_, which anyone can read, each
	site's visits, errors and bytes sent for each day, for 400 days, and
	the size of its folder; what is kept of a site that is gone goes
	after 30 days (*website*(8)). It says how many and how big, never
	who or what.

*Database copies*
	Before each backup, a copy of each PostgreSQL database, with all
	that the database holds, as *pg\_dump* writes it, in
	_/shared/services/org.postgresql.postgresql/postgres/dumps_, in
	files that the account *postgres* and root read alone. A copy
	is in each snapshot of _/shared_ and in each backup of it, for as
	long as those are kept; a machine with no backup set up makes none
	(*database*(8)).

# SENT ON ITS OWN

*netd*
	A DHCP request on each network card, from boot, asking for an
	address, router and DNS servers, and carrying the card's hardware
	(MAC) address as its client identifier, and no host name; then a
	renewal at half the lease's time (*netd*(8)). None for a card with
	addresses of its own, or that *network*(5) has netd leave alone.

*resolved*
	Only the names programs ask for, to the DNS servers that
	*resolved*(5) names or else DHCP gave, over DNS over TLS when they
	take it, so that the network on the way does not read them
	(*resolved*(8)); _localhost_, _.local_ and _invalid_ names never
	leave the machine. It sends nothing on its own, and what it looks up
	is not noted among *When Dukovo went to the internet*.

*timed*
	A request for the time, over Network Time Security, to
	_time.cloudflare.com_, _nts.netnod.se_ or _ptbtime1.ptb.de_, the
	first that answers, every 64 seconds to 17 minutes: a TLS
	connection, then NTP packets with random numbers and the cookies
	the server gave, which say nothing of the machine; and to
	_pool.ntp.org_ over plain NTP only while none of them answers
	(*timed*(8)). Another server is named, or none, in *timed*(5);
	*enabled = false* in its service file, *service edit timed*
	(*service*(8)), turns it off.

*discoverd*
	The machine's name and addresses, by multicast DNS, and probes for
	what is there, on the local networks only (*discoverd*(8)). *enabled =
	false* in its service file turns it off.

*certd*
	Nothing, but for a certificate that an administrator got from an
	authority with *cert get* (*cert*(8)): a request to that authority to
	renew it, before it runs out, with the machine's names on it
	(*certd*(8)). *cert remove* ends it.

*backup*
	Nothing, but for a backup that an administrator set up in
	_/system/settings/backup_: the files, encrypted, to the disk or the
	server it names, when it is due (*backup*(8)). Taking the
	destination away ends it.

*encryption*
	Nothing, but for a key server that an administrator bound a disk to
	with *encrypt key-server add* (*encrypt*(8)). The start asks that
	server to open the disk, before any service runs (*unlock-root*(8)),
	and this service asks it after a start and once a day for newer
	keys. Each goes over plain HTTP and carries at the most a random
	number made for that one question, from which neither the server nor
	the network learns what opens the disk. *encrypt key-server remove*
	ends it.

*wgd*
	Nothing, but for a tunnel that an administrator set up: what goes
	through it, encrypted, and what keeps it open, to the peers that
	*wireguard.conf*(5) names (*wgd*(8)).

*cloud-setup*
	Nothing on a computer: it is off there. In the images for a cloud it
	asks the cloud's own service, on the machine's link, what the
	machine is to be (*cloud-setup*(8)).

*netlog*
	The log, to a computer the user names, only when *netlog*(5) or
	the *netlog=* flag (*dukovo-boot*(7)) names one, to debug a
	machine; by default it sends nothing (*netlog*(8)).

*logforward*
	The log, as logd keeps it, to the syslog servers the user names in
	*logforward.toml*(5), over TLS, TCP or UDP, from the moment each is
	named, and again to a server that missed some of it; by default it
	sends nothing (*logforward*(8)). Taking the destination out of the
	file, or *enabled = false* in its service file, *service edit
	logforward* (*service*(8)), stops it.

*metricsd*
	Nothing on its own. Where *metrics.toml*(5) names an address and
	the networks that may ask, a Prometheus server of those networks
	gets the machine's figures when it asks, in plain HTTP; by
	default it listens nowhere (*metricsd*(8)). *enabled = false* in
	its service file, *service edit metricsd* (*service*(8)), turns the
	service off.

*alertd*
	The title and detail of each alert, with the machine's name and the
	time, to the email account and the webhook addresses the user names
	in *alerts.toml*(5), over TLS only. An alert can name a disk's
	model and serial number, a mount point or a service. To a browser
	that asked for alerts, the same goes through the push service its
	maker runs, encrypted for that browser alone (RFC 8291), so that
	the push service sees only when a message is sent and its size. By
	default it sends nothing; taking the channel out of the file, then
	*service alertd reload* (*service*(8)), *alerts push remove*
	(*alerts*(8)) for a browser, or *enabled = false* in its service
	file stops it (*alertd*(8)).

*updated*
	Ten minutes after each start, then once a day, a read of the
	update channel the machine follows, at _updates.dukovo.org_ or the
	server *updates.toml*(5) names, for a newer system and firmware set,
	and of the app catalogs for app updates, through *bundled*; the
	requests carry nothing about the machine. *check = "off"* in
	*updates.toml*(5) turns it off, as does *enabled = false* in its
	service file (*updated*(8)).

*bundled*
	Ten minutes after each start, then once a day, a read of each app
	catalog that an installed app came from, and of the own feed of each
	app that came from none and names one (*bundle*(1)), for the versions
	that have known flaws or were withdrawn, and of each catalog that has
	Python packages for pip. Where apps update by themselves (*bundle
	update --automatic*), it fetches their updates there too. A catalog
	is read from its own server, and a feed from its maker's. The requests carry nothing
	about the machine, but a maker's server sees that somebody at the
	machine's address has the app. A catalog that was removed is not read
	(*bundle catalog remove*, *bundle*(1)), nor is the feed of an app that
	was. *check = "off"* in *updates.toml*(5) turns all of it off, and
	then nobody tells of a flaw that became known since; *bundle update*
	and *bundle search* still ask, as you run them (*bundled*(8)).

*dukovo-canary-report*
	Nothing on a machine that is not a canary. A canary is a machine
	whose owner ran *sysupdate canary enrol* (*sysupdate*(8)): it sends
	each hour a report, signed with the machine's own key, to the
	update server named in *updates.toml*(5). The report holds the
	machine's name on the server's list, the system version it runs
	and the one staged, its channel, the result of its last health
	check, how many checks of *dukovo-check*(8) failed or warned and
	up to 32 failures in words, whether the last update fell back,
	and up to 32 services that failed. The words of a failure are the
	check's own and can name a service, a file or a setting. No log
	line, address or file content is in it. Taking *canary* out of
	*updates.toml*(5), or *enabled = false* in the service file of
	*dukovo-canary-report*, stops it.

*authd*, *consoled*, *serial-console*, *timerd* and *sysupdate-stage* may
reach the network for the programs that people run in them, their crontabs
and an update that is asked for. They send nothing on their own.

# SENT WHEN THE USER SENDS IT

*reportd*
	A problem report, only when a person sends it with *report*(1)
	after the preview shows every byte of it, and the report goes to
	_reports.dukovo.org_ or the server *report.toml*(5) names, over TLS.
	It holds

	- what the person wrote in answer to three questions: what
	  happened, what was expected, and how to make it happen again;
	- facts about the machine: the Dukovo version, channel and
	  edition, the maker and model the firmware gives, the processor's
	  name, the amount of memory, the vendor and device IDs of the
	  PCI and USB devices without any serial number, and the language;
	- for a crash, the program and its version, the signal, and the
	  frames of the stack as names and offsets;
	- for a service, up to its last 200 lines of the log, which only
	  an administrator may add and which every report can leave out
	  (*L* at the preview);
	- for a failed start, the failure notice, the changes between the
	  starts and the failed start's warnings and errors.

	Before the preview, reportd cuts out of every line, the person's
	words too, and marks each cut: the names of the accounts, the paths of
	their home folders, the host name and the names in the hosts file,
	IPv4 and IPv6 addresses (not the loopback address), MAC addresses,
	email addresses, the names of the Wi-Fi networks the machine knows, the
	serial numbers the machine has, and the machine's ID. The person
	may edit the text before it is sent, and what is sent is exactly the
	text they saw last. Nothing else goes: no registers, no bytes of the
	stack, no environment, no files, no account, no cookie and no
	identifier of the machine. The request carries a hash of a key that
	is made for the report, which lets only the sender ask the server
	where the report stands and delete it.

	_reports.dukovo.org_ keeps no sender's address, of a report or of a
	hardware profile. Its web server
	writes no access log and leaves addresses out of its other logs, and
	the limit on how often one sender may send knows a sender only as a
	keyed hash of the address, under a key made at random every 10
	minutes and forgotten with the counts. It keeps a report 365 days,
	then deletes it, and the sender may delete it sooner with *report
	delete*. Its database is copied each night, the copies encrypted
	to the security team's keys before they leave the server: a deleted
	report is gone from the server's copies after 7 days, from the
	hosting provider's weekly copies of the whole server after 4 weeks,
	and from the security team's offline copies after 30 days.

	*report --security* encrypts the report to the keys of the security
	team, with age, before it is queued, so that only they can read it;
	the server stores it as it came and cannot open it.
	*report --save* writes the text to a file, or offers it once to a
	phone on the local network, and sends nothing to a server. The web
	console's Report a problem page does the same through the console's
	own port: its link works once, for 10 minutes. A draft the page
	makes is kept in memory for an hour at most, for its own user, and
	its sender may cut any line the system gathered, or a part of one,
	before it is sent (ADR 0568). A report
	that cannot be sent waits in a queue on the machine and is tried
	again for 30 days (*reportd*(8)).

	A *hardware profile*, only when an administrator sends it, with
	*hardware share* (*hardware*(8)) or from the web console's Hardware
	page, after the preview shows every byte of it (ADR 0750). It goes to
	the same server over a connection of its own. It tells the project
	which parts the machine has and whether each one works, and holds

	- whether this system shared a profile before;
	- the Dukovo version, channel and edition;
	- the maker, model and family of the machine, what kind it is (a
	  desktop, a laptop, a server) and, in a virtual machine, which
	  hypervisor runs it; the maker and name of its board;
	- the firmware's maker, version and year, whether it starts the
	  system by UEFI, whether Secure Boot is on, and the version of
	  its TPM;
	- the processor's vendor, family, model, stepping, microcode and
	  name, and how many sockets, cores and threads there are;
	- how much memory there is, its kind and speed, in how many
	  modules, and whether it corrects errors;
	- for each PCI and USB device, its vendor and device IDs, its
	  class, for a USB device whether it is built in, its driver,
	  whether it works, and a mark if the person ticked that it has
	  problems;
	- for each disk that is not plugged in by USB, how it is connected,
	  its model, its firmware's version, its size and whether it is a
	  solid state disk;
	- for each monitor, its maker, product code, model name and the
	  mode it prefers.

	It never holds the name of the machine or of an account, an address
	of the network or of a card, a Wi-Fi network, a serial number, the
	machine's ID, where a device is plugged in, how many there are of
	devices that are the same in all of the above, the time zone, the
	language, what is installed, a line of the log or anything typed. A
	text that has one of the names, or a word of an account's full name,
	as a word in it, or a serial number, is left out, and the preview
	says which. This has limits: a name written together with other
	letters, as in a script without spaces, is not found, and a serial
	number of fewer than 5 characters leaves out only a text that is it
	and nothing else. Read the preview. USB
	devices that declare the class for personal health are always left
	out. Many devices for health or for a disability declare another
	class, so the person may leave out any other part.

	Nothing ties a profile to the machine or to another profile: the
	server gives each a random ID, and the machine makes a new key for
	each, which only deletes that one. The server refuses anything else
	in a profile, and keeps the day it came, not the time, and no
	address, for 365 days or until it is deleted, with the
	copies described above. One that waited for the network is sent
	later by a random time of its own, apart from problem reports and
	other profiles. _https://dukovo.org/hardware/_ shows totals that at
	least 5 profiles share, in multiples of 5, and never a profile. Each
	row counts one thing: a device (with whether it works, and under
	which release), a machine's model (with its kind) or a processor,
	and none joins one part of a machine with another. The project gives single profiles to nobody and does not
	try to find out whose one is, nor tie one to a problem report.
	*profiles = false* in *report.toml*(5) takes the offer away and
	refuses to draft or send one.

	reportd sends nothing else. *report forget* puts a crash away, and
	*enabled = false* in its service file, *service edit reportd*
	(*service*(8)), turns the service off.

# REPORTING A SECURITY PROBLEM

Privately, through the repository's GitHub Security tab (*Report a
vulnerability*), as _SECURITY.md_ in the source tree says; never in a
public issue.

# SEE ALSO

*alertd*(8), *alerts.toml*(5), *backup*(8), *bundled*(8), *certd*(8),
*database*(8), *discoverd*(8), *hardware*(8), *logd*(8), *log*(5),
*logforward*(8), *metrics*(1), *metricsd*(8), *metrics.toml*(5),
*netd*(8), *netlog*(8), *notifyd*(8), *radix-crashes*(4),
*radix-debug*(7), *report*(1), *report.toml*(5), *reportd*(8),
*resolved*(8), *timed*(8), *website*(8)
