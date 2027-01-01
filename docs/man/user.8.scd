user(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

user - make, list, disable, remove, rename and change accounts

# SYNOPSIS

*user add* [*--admin* | *--managed* [*--manager* _name_]... [*--preset* _preset_]] [*--full-name* _name_] [*--expires* _date_] [*--change-password*] _name_

*user list* [*--json*]

*user show* [*--json*] [_name_]

*user disable* [*--yes*] _name_

*user enable* _name_

*user remove* [*--keep-home* | *--archive-home* | *--delete-home*] [*--yes*] _name_

*user rename* _name_ _new-name_

*user set* [*--full-name* _name_] [*--admin* | *--no-admin*] [*--elevate-without-password* | *--elevate-with-password*] [*--console* | *--no-console*] [*--jobs-signed-out* *never* | *allowed*] [*--managers* _names_ [*--preset* _preset_] | *--not-managed*] [*--expires* _date_ | *--expires* *never*] [*--change-password* | *--no-change-password*] [*--yes*] _name_

*user set* *--full-name* _name_

*user policy* [*--json*]

*user policy on* [*--least* _n_] [*--allow-common*] [*--allow-name*]

*user policy off*

*user rules* [*--json*] [_name_]

*user rules* [*--preset* _preset_] [*--installs* *allowed* | *ask* | *never*] [*--ai-actions* *allowed* | *ask* | *never*] [*--connecting* *allowed* | *never*] [*--sharing* *allowed* | *never*] [*--places* _places_] [*--hours* _window_]... [*--no-hours*] [*--more* _minutes_] _name_

*user rules* _name_ *ai-actions* *allowed* | *ask* | *never*

*user rules* _name_ *connecting*|*sharing* *allowed* | *never*

*user picture* _name_ _file_

*user picture* _name_ *--remove*

*user ask time* _minutes_

*user asks* [*--json*]

*user answer* _ask_ *yes* | *no*

*user key add* [_name_] _line_

*user key add* *--security-key* | *--card* [*--label* _label_] [*--for* *sign-in*|*elevate*|*sign-in,elevate*] [*--json*] [_name_]

*user key list* [*--json*] [_name_]

*user key remove* [_name_] _fingerprint_ | _number_

*user end* _name_ _session_

*user steps reset* _name_

*user token remove* _name_ _token_

# DESCRIPTION

*user* makes, lists and changes Dukovo's accounts, through *authd*(8),
which alone changes the account files (ADR 0218, ADR 0220). Only root
changes an account, which an administrator is inside *elevate*(8),
except that anyone may change their own full name and their own keys.

A command that names an account there is none called is refused with
*ACC-101*, and *user add* and *user rename* for a name an account has
already with *ACC-105*.

*user add* makes the account _name_: its user and group, its password
and its home, _/users/_*name*, with the lowest number from 1000 that is
free, below 59000: 59000 to 59999 are the guest's (*authd*(8), GUEST).
It asks for the password twice, unseen,
at the terminal; with no terminal, as in a script, the password is the
first line of the standard input, asked once. No rules are forced on it:
an empty password, or one shorter than 8 characters, or one of the
passwords people use most, gets a warning, and at a terminal the
question whether to keep it, unless an administrator turned the password
policy on, which refuses such a password instead (*user policy*). Only root may make
an account, which an administrator is inside *elevate*(8): *elevate
user add bob*.

A name is 1 to 32 lowercase letters, digits, *\_*, *-* and *.*, starting
with a letter or *\_*, and one no user or group has. The names
*console*, *display*, *elevate-without-password*, *session*, *nobody* and
*nogroup* are kept for the system's groups, and an account is not given
one of them. *authd*(8)
says what an account gets.

*user list* lists the people's accounts, those numbered from 1000, with
their numbers, whether each is an administrator's, whether it is
enabled, disabled or ended, which only root reads (*-* to others), their
homes and full names. An account that is disabled and has ended shows
as disabled.

With *--json* it writes one JSON array on the standard output instead,
which the web console reads (*admind*(8)): an object for each of those
accounts, in the order of the account file, with *name*, *uid*,
*full\_name*, *home*, *shell*, *admin* (whether it is in *admins*),
*console* (whether it may sign in to the web console), *groups* (every
group it is in, its own too), and *disabled* (true or false) and
*password* (*set* or *none*), *managed* (true or false) and *managers*
(the names of its managers, empty when it is not managed). *disabled*,
*password*, *managed* and *managers* are root's to read, as above, and
null to anyone else, so that the list is the same for every person.
*user show* gives *managed* and *managers* to root, and to a manager whose
terminal typed their password for *elevate* or *user* in the last 15
minutes; to anyone else, the account's own person too, they are null.

*user show* shows one account whole. Root shows any; anyone else shows
their own, with no _name_. With *--json* it writes one JSON object:

```
{"format": 1,
 "account": {"name": "alice", "uid": 1000, "full_name": "Alice Liddell",
             "home": "/users/alice", "shell": "/system/commands/nukesh",
             "admin": true, "console": true, "groups": ["admins", "alice"],
             "disabled": null, "password": null,
             "managed": null, "managers": null,
             "since_ms": 1760900000000, "expires": "2027-06-30",
             "change_password": false, "password_changed_ms": 1764000000000},
 "keys": [{"type": "ssh-ed25519", "comment": "laptop",
           "fingerprint": "SHA256:...", "line": 3, "options": false}],
 "security_keys": [{"number": 1, "kind": "security-key", "label": "Blue key",
           "for": ["sign-in", "elevate"], "added_ms": 1764000000000,
           "used_ms": null}],
 "steps": {"app": true, "passkeys": [{"name": "Security key", "id": "..."}],
           "recovery_left": 8, "trusted_browsers": 2},
 "tokens": [{"name": "ansible", "scopes": ["*"], "until_ms": 1765600000000}],
 "sessions": [{"id": "4123-1763110000", "kind": "ssh", "terminal": "pts/3",
               "from": "10.8.0.2", "since_ms": 1763110000000, "processes": 5}]}
```

*account* has the fields of *user list --json* and two more: *since\_ms*,
when the account's home folder was made, null where its filesystem keeps
no such time; *expires*, the last day the account is usable, as
_2027-06-30_, which is null when it has no end date; *change\_password*,
whether its password is to be changed at its next sign-in; and
*password\_changed\_ms*, when its password was last set, null for a
password set before *authd*(8) kept the time. They are what *authd*(8)
tells root and the account itself, so *change\_password* is null where it
gave none, and *expires* and *password\_changed\_ms* are then null too.
*keys* are those
of _~/.ssh/authorized\_keys_, each with its _line_ in the file and
*options* true for a line that has options before its key, which *authd*(8)
passes over; it is null where the file cannot be read safely (not the
person's, or reached through a link). *security\_keys* are the security keys
and cards of SECURITY KEYS AND CARDS, null where *authd*(8) gives none.
*steps* and *tokens* are what
*authd*(8) keeps: for one's own, as the web console asks it; for another
account, as root. *recovery\_left* is null while the account has no
recovery codes, and *until\_ms* of a token is when it ends. Both are null
where *authd*(8) gives none, which it does not for an account that no one
signs in to the console with. *sessions* are the account's sessions at
the machine, as *who*(1) finds them, with *kind* *ssh* for a terminal
someone came to from an address, which the web console's terminals are
too, *serial* for a serial line, *screen* for the machine's own screen,
and *other* where the terminal says no more; and *id* the number of the
session's leader and the second it began, the one *user end* takes.
*from* is null where the sign-in was at the machine itself or no record
of it is kept; *sessions* is null where the processes cannot be read. Without *--json* the same is written for a person to read. A
field the machine does not say is null, never a value made up for it. The
text has the lines *Ends* (the last day, or *never*), *Password changed*
(in the machine's time zone) and *Must change password* (*yes* or *no*)
where *authd*(8) gave them.

*user key add* adds a public key to an account's _~/.ssh/authorized\_keys_,
and *user key remove* takes one away, by the fingerprint that *user show*
and *ssh-keygen -l* give: *SHA256:* and 43 characters. Root changes any
account's keys. With no _name_, the one operand is the line or the
fingerprint, and the keys are the caller's own, which anyone may change.
The line is one line as *ssh-keygen* writes it in a _.pub_ file, of a kind
Dukovo signs in with (Ed25519, or ECDSA with P-256 or P-384, or the kinds
that a security key holds, *ed25519-sk* and *ecdsa-sk*), with no
options before the key, and no longer than 16 KiB; the parser is the one
*authd*(8) reads the file with, so a line is taken only if authd would take
the key from it. Any other is refused with *ACC-103*. A key already there
is not added twice, and that is no error. A fingerprint none of the
account's keys has is *ACC-104*. The folder _.ssh_ is made 0700 and the
file 0600, the account's, as *sshd*(8) needs them, and the file is written
whole into a new one beside it and renamed over the old, so nothing in the
account's home leads root elsewhere.

*user key add --security-key* and *--card* add a security key (FIDO2) or a
smart card (PIV) that stands in for the password at the computer itself
(SECURITY KEYS AND CARDS). *user key list* lists them, each with its number,
and then the SSH keys with their fingerprints; *user key remove* with a
number takes one away.

*user end* ends a session of the account _name_ at the machine, as *user
show* lists it, for a person whose session was left open, or whose phone
or laptop is lost. It checks that the leader of _session_ is a process of
that account, and was made at the second the session says, before it
sends anything, so a number that now belongs to another process is never
ended. *authd*(8) sends the signals, as the session is one it started and
its processes are below it, which the kernel lets no other process
signal, root's neither: SIGHUP to each process of the session that acts
for the account, and SIGKILL to each that is still there 5 seconds
later. It says how many hung up and how many were killed, and the person
is told at their next sign-in. A session that is not there, whose number
is another account's or another process's, or that authd did not start,
is *ACC-104*. It refuses to end the session it is run in.

*user disable* disables the account _name_ at once: nothing signs in to
it, and everything it runs ends, its sessions, the programs it left
running and the commands it runs through *elevate*(8), however many it
starts meanwhile. A folder it handed to another program opens nothing
more. Its password is kept: *user enable* enables it again, as it was.
Someone who knows the password of a disabled account is told it is
disabled when they sign in; anyone else is told the password is wrong.

*user remove* removes the account _name_: it disables it and ends what
it runs, then takes it out of the account files, with its own group, and
removes its own _/tmp_ (*authd*(8)); its sign-in records stay, for root
to read. Its number is never given to an account again, so the files it
leaves are no one else's. At a terminal it asks what becomes of the
account's home, _/users/_*name*: whether to keep it, archive it or
delete it; a script says so with an option. What the account's apps kept,
in _/users/.app-data/_*number*, and their Trash for shared files,
_/shared/.Trash-_*number*, go with the home. A home elsewhere is kept.

*user rename* gives the account _name_ the name _new-name_, and its own
group too, and moves its home if it is _/users/_*name*. It waits until
nothing runs for the account: until its person has signed out and what
they left running has ended, or the account is disabled.

*user set* changes the account's full name, whether it is an
administrator's, whether it elevates without a password, whether it
signs in to the web console without being an administrator
(*dukovo-admin*(7)), or whether its jobs may run while its person is
signed out. Someone who is no longer an administrator keeps
nothing of the admin set: their elevated commands end, and elevate
asks them nothing more. With no _name_, and *--full-name* alone, it
changes the caller's own full name, which *authd*(8) lets anyone do; the
other options need a _name_ and root.

The groups an account is in besides its own are *group*(8)'s to make.
A line of the group file that is longer than the C library reads whole,
510 bytes without its newline, is refused: *--admin*, *--console* and
*--elevate-without-password* put the account's name in the line of
*admins*, *console* or *elevate-without-password*, and are refused with
*ACC-113* when the line would pass it. Give the group fewer members, or
members with shorter names.

An account signs in to the web console if it is an administrator's, or
a member of the group *console*, which *--console* puts it in and
*--no-console* takes it out of; authd makes the group, number 12, the
first time. An administrator signs in either way, and root never does.
An account that is no longer allowed is signed out of the console at
once.

*user steps reset* removes the second steps of the account _name_, for
a person who lost the phone or key that holds them: the authenticator
app, the passkeys, the recovery codes and the browsers they trusted. It
says what went. They sign in with their password alone, and are told
why at their next sign-in; when the sign-in rules ask them for a second
step (*admin.toml*(5)), they add a new one before anything else. Their
API tokens stay.

*user token remove* removes the API token named _token_ of the account
_name_ (*admin*(8)), and whatever uses it stops working; *ACC-104* when
the account has no such token. A person removes their own with *admin
token remove*.

# SECURITY KEYS AND CARDS

A person may have up to 16 security keys and smart cards that prove who
they are in place of their password: on the consoles, the sign-in and lock
screens, and to *elevate*(8). Each always takes two things: the key or card,
and its PIN. A security key with a fingerprint reader of its own may be asked
with no PIN, by Enter alone. A key that has neither a PIN nor a fingerprint is
not added: *security-key pin* sets a PIN.

The password goes on working, so a lost key locks nobody out, and it is
still what changes the password, adds a key and opens the keyring: after a
sign-in with a key the keyring stays locked until *keyring unlock*. A key
works only for somebody at the computer: over SSH and in the web console it
is not asked, and nothing far away makes it blink.

*user key add --security-key* asks for the account's password, as root it
does not, and for the PIN of the key, and then the key is to be touched when
it blinks. It makes a new pair of keys inside the security key, of which
Dukovo keeps the public half. *--card* takes the key that the card in the
reader has for signing in (slot 9a), or else the one for signatures (slot
9c); *user* makes none on the card. The person is told of each new key at their next
sign-in, and of one that an administrator took away.

*user key list --json* writes one object:

```
{"format":1,"ssh":[{"type":"ssh-ed25519","comment":"laptop",
 "fingerprint":"SHA256:...","line":1,"options":false}],
 "security_keys":[{"number":1,"kind":"security-key","label":"Blue key",
 "for":["sign-in","elevate"],"added_ms":1798761600000,"used_ms":null}]}
```

*kind* is *security-key* or *card*, and *used\_ms* is null until the key
first proves something. *ssh* or *security\_keys* is null where it cannot be
read, and the command then says why and exits with 1. *user key add --json*
writes the new key's number: *{"format":1,"number":1}*.

# ACCOUNTS THAT END

*user set --expires* _date_ gives the account an end date, _YYYY-MM-DD_
(ADR 1115). The account is usable through that day, and ends at the
midnight after it, in the machine's time zone, which is read each time
it matters: a change of the zone moves the end with it. From then on
nothing signs in to it, as to a disabled account, and everything it runs
ends. A person who is signed in is told by a notification 10 minutes and
2 minutes before, and in the last 7 days is told when it ends as they
sign in. Someone who knows the password of an ended account is told so
(*ACC-114*); anyone else is told the password is wrong.

*user set --expires never* takes the end date away, which opens an
account that ended. *user enable* does not: an account that is disabled
and ended is enabled and still ended, and says so. A _date_ before today
ends the account at once, so *user set* asks first at a terminal, and
with no terminal needs *--yes*. *user add --expires* makes an account
that ends on its date. An account that is the only enabled administrator
without an end date is not given one: Rescue and recovery need one
(*ACC-102*).

*user set --change-password* marks the account: at its next sign-in with
a terminal, *login*(1) asks for a new password before anything runs, and
the web console asks for it after the password and the second step.
Sessions without a terminal, a command run with *ssh*(1) without *-t*,
SFTP, and a passkey alone at the web console, are refused until it is
changed (*ACC-115*).
Its person changing their own password takes the mark away, and so does
*user set --no-change-password*; an administrator setting the password
with *passwd*(1) does not, which is how an administrator gives a person
a first password to change. The startup-trouble menu's reset of a
password clears the end date and the mark both.

# THE PASSWORD POLICY

*user policy* shows the password policy (ADR 1116), which anyone may
read, and says whether it is on or off. It is off unless an administrator
turned it on, and Dukovo then forces nothing on a password (ADR 0218):
an empty, short or common one gets a warning, and its person decides.
With *--json* it writes _{"format": 1, "on": true, "least": 15,
"common": true, "name": true}_, or _{"format": 1, "on": false}_.

*user policy on* turns it on, and *user policy off* turns it off, which
only root does, as an administrator inside *elevate*(8). On, *authd*(8)
refuses every new password, in *user add*, *passwd*(1) and the login
that asks for one, that has fewer characters than the least length
(15 by default), that is one of the passwords people use most
(_/system/resources/passwords/common_), or that holds the account's
name. It asks for nothing else: no mix of kinds of characters, and no
change after a time, as NIST SP 800-63B-4 advises. A refusal is
*ACC-116*. A password already set is not checked again.

# PICTURE

*user picture* sets a person's picture (ADR 1127), which the sign-in
screen shows on their tile, on their panel and on their lock screen. The
person sets their own; root, as an administrator inside *elevate*(8),
sets anyone's. The guest and the system's accounts have none. _file_ is
a PNG or a JPEG of at most 512 KiB and at most 4096 by 4096 pixels: the
command opens it as the person who runs it, and *authd*(8) checks the
kind, the size and the size the file says its picture is, and does not
decode it; a refusal says which. *user picture* _name_ *--remove* takes
the picture away, and none is no error. A picture is shown to anyone at
the machine, as the person's name is. Removing an account removes its
picture.

# MANAGED ACCOUNTS

An account is an administrator's, a Standard one, or a managed one
(ADR 1110). A managed account is a Standard account with one to eight
managers, people whose accounts are not managed, and rules they set:

- what its person installs for themselves: *allowed*, *ask* a manager
  first, or *never*;
- where they sign in: at this machine (*screen*), over SSH (*ssh*), to the
  shared folders (*shares*), or a list of them;
- when: their sign-in hours, windows of the week in the machine's time
  zone, or any time;
- whether an AI client may take actions on their behalf: *allowed*, *ask*
  a manager first, or *never*.

Root makes an account managed with *user add --managed*, or with
*user set --managers*, and names its managers; *user set --not-managed*
makes it Standard again. With *--managed* and no *--manager*, the administrator
who runs it inside *elevate*(8) manages it. A managed account is never an
administrator and never signs in to the web console, and an account that
is the only manager of another is not removed (*ACC-106* to *ACC-108*).
Nothing asks for or keeps a person's age.

A preset sets the rules by what a person needs:

*strict*
	Installs: ask a manager. Signs in: at this machine. Hours: daily
	07:00-20:00. AI actions: never. Connecting: never. Sharing: never.

*balanced*
	Installs: ask a manager. Signs in: at this machine. Hours: any time.
	AI actions: ask a manager. Connecting: allowed. Sharing: allowed.

*light*
	Installs: allowed. Signs in: at this machine and over SSH. Hours:
	any time. AI actions: allowed. Connecting: allowed. Sharing:
	allowed.

*user rules* shows an account's rules, and how long its person may stay
signed in now. With a change it sets them. Root does both, and so do the
account's managers, who type their own password unless their terminal
typed it for *elevate* or *user* in the last 15 minutes. Anyone else, the
account's own person too, is refused with the same words whether or not
the account is managed, so that no program learns whether it is. Each
change goes in the audit log, and the person is told of it.

A person signs in within their hours only, and only where their rules
let them; a refusal says when they may sign in next (*ACC-109*). Ten and
two minutes before their hours end, a notification says so. Then their
programs are told, as before the machine sleeps, and two seconds later
are paused, not closed: nothing is lost, and they go on when a
manager gives more time with *--more* or *user answer*, or when their next
window starts. Their jobs (*crontab*(1)) run within their hours only.

*user ask time* asks one's managers for more minutes, and prints *Sent.*
on every account, managed or not. An ask for more minutes than the one
that waits takes its place under a number of its own; one for fewer
changes nothing. *bundle install* (*bundle*(1)) asks them
for an app, when the rule is *ask* and no manager allowed it before; an
update that asks for more than the version before asks again. *user asks*
lists the asks of the accounts one manages, after one's password as above,
or for root every one; anyone else, the person who asked too, is refused.
*user answer* says yes or no to one, with the manager's password; a yes to
an app lets its person install it, and a yes to an AI client marks the
ask. An ask waits seven days, and is kept 30.

Each ask also reaches the managers as a notification from "Family" with
*Allow* and *Not now*. *Allow* is *user answer* with *yes*: the secure
screen asks for the manager's password, for that ask alone. After a
wrong one, or none, the notification comes again and says why. *Not now*
leaves the ask waiting. Asked again while it waits, it reaches the
managers again once an hour at most. The notification goes once the ask
is answered, wherever that was, or lapses, and the answer reaches the
person who asked as a notification to them alone.

An administrator does not disable, remove or rename the account they
are signed in with: another administrator does. Nothing disables or
removes the last administrator whose account is enabled, or makes them
no longer one: *authd*(8) refuses it, at a terminal as from the web
console, since Rescue and recovery need one (*ACC-102*). Make another
account an administrator first. The startup-trouble menu (*login*(1))
resets a disabled administrator's password and enables the account.

# OPTIONS

*--admin*
	Make an administrator's account: one in the *admins* group, which
	may run commands as root with *elevate*(8).

*--full-name* _name_
	The account's full name, which the passwd file keeps after its
	number, as Linux's GECOS field; it may hold no colon or line break,
	and has at most 256 bytes.

*--json*
	With *user list*, *user show*, *user key list* and *user key add* of a
	security key or card: write JSON, as above.

*--security-key*
	With *user key add*: add the security key that is plugged in.

*--card*
	With *user key add*: add the smart card that is in the reader. Only
	one card may be in.

*--label* _label_
	With *--security-key* and *--card*: what the key is called, one line of
	at most 64 characters; *Security key* or *Card* when not given.

*--for* *sign-in*|*elevate*|*sign-in,elevate*
	With *--security-key* and *--card*: what it stands in for the password
	at: *sign-in*, which is unlocking the screen too, *elevate*, or both,
	which is the default.

*--no-admin*
	With *user set*: the account is no longer an administrator's.

*--expires* _date_
	With *user add* and *user set*: the last day the account is usable,
	as _2027-06-30_: a real day from 2000 to 9999. With *user set*,
	*never* takes the end date away.

*--change-password*
	With *user add* and *user set*: the account's password is to be
	changed at its next sign-in with a terminal.

*--no-change-password*
	With *user set*: takes that mark away. It does not go with
	*--change-password*.

*--least* _n_
	With *user policy on*: the least length of a password, from 8 to
	64 characters; 15 when not given.

*--allow-common*
	With *user policy on*: a password that is one of the common ones
	is let through.

*--allow-name*
	With *user policy on*: a password that holds the account's name
	is let through.

*--jobs-signed-out* *never* | *allowed*
	Whether the account's person may have their jobs run while they
	are signed out (ADR 0478). The person chooses with
	*crontab --keep-running* (*crontab*(1)); *never* bars it, whatever
	they chose, and their jobs wait for them to sign in, which tells
	them how many did not run; *allowed* takes the bar away. An
	account is allowed unless it was barred. *authd*(8) keeps it.

*--managed*
	With *user add*: make a managed account, with the managers that
	*--manager* names.

*--manager* _name_
	With *user add --managed*: a manager of the account. Give it once
	for each, up to eight.

*--managers* _names_
	With *user set*: make the account managed by the people _names_
	lists, with commas between them, in place of its managers before.
	It leaves the *console* group.

*--not-managed*
	With *user set*: make a managed account a Standard one again. Its
	rules go, and its asks that wait lapse.

*--preset* *strict* | *balanced* | *light*
	The rules of the preset, as above. With *user rules*, the options
	beside it set what they name in its place.

*--installs* *allowed* | *ask* | *never*
	With *user rules*: what the person installs for themselves.

*--ai-actions* *allowed* | *ask* | *never*
	With *user rules*: whether an AI client may take actions on the
	person's behalf; *ask* until it is set. *user rules* _name_
	*ai-actions* _rule_ sets the same.

*--connecting* *allowed* | *never*
	With *user rules*: whether the person connects to other computers in
	Atlas, through the folder _/network_; *allowed* until it is set. A
	change counts from their next sign-in. *user rules* _name_
	*connecting* _rule_ sets the same.

*--sharing* *allowed* | *never*
	With *user rules*: whether the person shares folders of theirs with
	other people here (*Shared with me*); *allowed* until it is set. It is
	about what Atlas offers and lists: a person with a terminal can still
	change a folder's access list with *setfacl*(1). *user rules* _name_
	*sharing* _rule_ sets the same.

*--places* _places_
	With *user rules*: where the person signs in, from *screen*, *ssh*
	and *shares*, with commas between them.

*--hours* _window_
	With *user rules*: a window of the sign-in hours, as
	_mon-fri 07:00-20:00_, _daily 09:00-21:00_ or _sat,sun 08:00-12:00_.
	Give it once for each window, up to 14; they take the place of the
	hours before. A window ends by midnight: _24:00_ is its end.

*--no-hours*
	With *user rules*: the person signs in at any time.

*--more* _minutes_
	With *user rules*: more time, up to 240 minutes, from the end of the
	hours the person is in, or from now; *0* takes it away.

*--elevate-without-password*
	With *user set*: the administrator elevates without typing a
	password, as a *NOPASSWD* rule of sudo's lets one on Linux: the
	account goes in the *elevate-without-password* group (ADR 0328).
	A cloud machine's account is made so by *cloud-setup*(8), as it
	signs in with an SSH key and has a password no one knows. Anyone
	who signs in as it, or runs a program as it, can then do anything
	as root: give it to an account whose password, keys and sessions
	are safe.

*--elevate-with-password*
	With *user set*: the administrator types their password to
	elevate again, as by default.

*--console*
	With *user set*: the account signs in to the web console without
	being an administrator: it goes in the *console* group. It may look
	at the console and change its own second steps there; it makes no
	change as an administrator.

*--no-console*
	With *user set*: the account is no longer in the *console* group. An
	administrator still signs in to the console.

*--keep-home*
	With *user remove*: keep the home where it is. Its files stay
	those of the removed account's number, which no account gets
	again, so only administrators reach them; a new account of the
	same name is told so, and how to give it the files. What its apps
	kept and its Trash for shared files stay where they are too.

*--archive-home*
	With *user remove*: pack the home with *tar*(1) and zstd into a
	file in _/users/.removed_, root's alone, named for the account and
	the day, as _bob-2026-10-31.tar.zst_, then delete it. What its apps
	kept is in the file as _.app-data/NUMBER_, and its Trash for shared
	files as _.Trash-NUMBER_.

*--delete-home*
	With *user remove*: delete the home and every file in it, what the
	account's apps kept, and its Trash for shared files. At a terminal it
	asks first.

*-y*, *--yes*
	Go on without asking before deleting a home, or before ending an
	account at once with *user set --expires* and a day that is past.
	*user disable* takes it and asks nothing.

# EXAMPLES

Make an administrator's account for Alice:

```
# user add --admin --full-name "Alice Liddell" alice
Making an administrator's account for alice.
New password:
The same again:
Made alice, number 1000, home /users/alice
```

List the accounts:

```
$ elevate user list
NAME             NUMBER  KIND           STATE     HOME                 FULL NAME
alice              1000  administrator  enabled   /users/alice         Alice Liddell
bob                1001  user           disabled  /users/bob
```

Disable Bob's account, which ends his sessions at once, then enable it
again:

```
$ elevate user disable bob
bob is disabled: 3 of its processes ended. user enable bob enables it again.
$ elevate user enable bob
bob is enabled again.
```

Remove Bob's account, archiving his home:

```
$ elevate user remove --archive-home bob
bob is removed: its home is archived in /users/.removed/bob-2026-10-31.tar.zst,
for administrators only.
```

Let Bob, who is no administrator, sign in to the web console:

```
$ elevate user set --console bob
bob is changed: signs in to the web console.
```

Change your own full name:

```
$ user set --full-name "Alice P. Liddell"
alice is changed: full name "Alice P. Liddell".
```

Add a key to your own account, then take it away by its fingerprint:

```
$ user key add "$(cat ~/.ssh/id_ed25519.pub)"
$ user show | grep -A3 Keys
$ user key remove SHA256:Zk...
```

Add a security key to your own account, see it, and take it away again:

```
$ user key add --security-key --label "Blue key"
Password of alice:
Security key PIN, or only Enter for a key that reads your finger:
Plug in your security key if it is not, and touch it when it blinks.
Added “Blue key” as key 1 of alice: with it they can sign in, unlock the screen and elevate.
Their password goes on working. Add a second key too, in case this one is lost.
$ user key list
1  Blue key (security key), for sign-in and elevate; added 2027-01-01, never used
alice has no SSH keys.
$ user key remove 1
Removed “Blue key”, key 1, from alice's keys.
```

Make a managed account for Sam, managed by Alice, with the balanced
rules, and give Sam school-night hours:

```
$ elevate user add --managed --manager alice --preset balanced sam
Making a managed account, managed by alice, for sam.
New password:
The same again:
Made sam, number 1002, home /users/sam
sam has the balanced rules.
$ user rules --hours "sun-thu 07:00-21:00" --hours "fri,sat 08:00-22:30" sam
Password for alice:
The rules of sam are changed: hours any time -> sun-thu 07:00-21:00; fri-sat 08:00-22:30.
```

Answer what Sam asked for:

```
$ user asks
   7  19:42 today  sam: 30 more minutes  (waiting)
$ user answer 7 yes
Said yes to ask 7.
```

End a session of Bob's that was left open:

```
$ elevate user show bob
$ elevate user end bob 4123-1763110000
```

Give Bob's account an end date, then take it away:

```
$ elevate user set --expires 2027-06-30 bob
bob is changed: ends after 2027-06-30.
$ elevate user set --expires never bob
```

Have Bob choose a new password at his next sign-in:

```
$ elevate passwd bob
$ elevate user set --change-password bob
```

Turn the password policy on, with the default rules, and see it:

```
$ elevate user policy on
The password policy is on: a new password has 15 characters at least, and is refused if it is one of the passwords people use most or holds the account's name.
$ user policy
The password policy is on: a new password has 15 characters at least, and is refused if it is one of the passwords people use most or holds the account's name.
```

# FILES

_/system/settings/password-policy_
	The password policy, when it is on; absent, it is off. *authd*(8)
	writes it, and anyone reads it.

_/system/resources/passwords/common_
	The passwords people use most, one a line, lowercase.

_/system/state/authd/lifecycle_
	The accounts' end dates and marks, root's alone (ADR 1115).

_/system/state/authd/security-keys/_*number*
	The security keys and cards of the account with that number, root's
	alone (ADR 0990). No secret is in it.

_/system/state/authd/retired_
	The numbers of removed accounts, which no account gets again: a
	line _number_:_name_:_date_ each, root's alone.

_/users/.removed_
	The archives of removed accounts' homes, root's alone.

_/users/.app-data/NUMBER_
	What the apps of the account of that number keep (*bundled*(8)).

_/system/state/authd/managed_
	The managed accounts' managers and rules, root's alone (ADR 1110).

_/system/state/authd/asks_
	The asks of managed people, root's alone (ADR 1111).

_/system/state/pictures/_number
	The picture of the account with that number, as it was sent, root's,
	mode 0644 (ADR 1127).

# EXIT STATUS

0 when the account was made, listed, shown or changed, or the policy shown
or set; 1 when it was not, saying why.

# SEE ALSO

*group*(8), *passwd*(1), *login*(1), *keyring*(1), *dukovo-check*(8), *authd*(8), *sshd*(8), *admind*(8), *dukovo-admin*(7), *crontab*(1),
*bundle*(1), *elevate*(8), *id*(1), *tar*(1), *systools*(1)
