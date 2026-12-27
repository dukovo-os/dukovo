group(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

group - make groups of people's accounts, list them and set their members

# SYNOPSIS

*group list* [*--json*]

*group show* [*--json*] _name_

*group add* [*--members* _names_]... _name_

*group remove* [*--yes*] _name_

*group rename* _name_ _new-name_

*group members* _name_

*group members* _name_ [*--add* _names_]... [*--remove* _names_]...

*group members* _name_ *--set* _names_

# DESCRIPTION

*group* makes the groups that people share files through, and says who
is in them (ADR 1114). An administrator makes a group, puts the
accounts of the people who belong in it, and gives a folder to it with
*chgrp*(1) and *chmod*(1): everyone in the group then reads and changes
what is in the folder, and nobody else does.

*group list* and *group show* read the account files, so anyone runs
them. The others ask *authd*(8), which alone changes the group file and
refuses everyone but root, which an administrator is inside
*elevate*(8): *elevate group add family*. Anyone else is told that only
an administrator, inside elevate, changes groups.

_names_ is a list of accounts' names with commas between them; spaces
around a name are dropped. An option that takes one may be given more
than once, and the lists are joined. A _name_ is as an account's:
1 to 32 lowercase letters, digits, *\_*, *-* and *.*, starting with a
letter or *\_*.

# KINDS OF GROUP

Every group in _/system/settings/group_ is of one kind, which *group
show* says.

*custom*
	A group made with *group add*, or by hand, with a number from 1000
	to 59999 that no account's own group has. These are the groups
	that *group* changes and *group list* lists. *group add* gives the
	lowest number free below 59000, as 59000 to 59999 are the guest's
	(*authd*(8), GUEST).

*account*
	The own group of a person's account, which comes and goes with the
	account. *group* does not change it.

*system*
	Every other: root's, *admins*, *elevate-without-password*,
	*console*, the groups of services and of their sockets, and any
	number below 1000 or above 59999. *user set --admin*, *--console*
	and *--elevate-without-password* put an account in the first
	three; what installs an app makes the others. *group* does not
	change them.

	One of them, *everyone*, has every person's account in it, but not
	the guest's (ADR 1234). The group file names no members for it:
	*authd*(8) puts each session of a person in it, and *group show
	everyone* lists them all. The folder _/shared/everyone_ is this
	group's, for what everyone here may change.

# COMMANDS

*group list* lists the custom groups, with their numbers and members, in
the order of the group file. With *--json* it writes one JSON object on
the standard output, which the web console reads (*admind*(8)):

```
{"groups": [{"name": "family", "number": 1002, "members": ["alice", "bob"]}]}
```

*group show* shows any group, by its name: its name, number, kind and
members. With *--json* it writes one JSON object:

```
{"name": "family", "number": 1002, "kind": "custom", "members": ["alice", "bob"]}
```

*kind* is *custom*, *account* or *system*. Neither command says
anything of a member's kind of account.

*group add* makes the group _name_ with the members *--members* names,
if any. Its number is the lowest from 1000 that no account and no group
has and no removed account or group had, so a group's number is never an
account's.

*group remove* removes the group _name_, with its members: no file is
deleted. Its number is retired, in _/system/state/authd/retired_, before
the group file is written, and is never given again to an account or a
group, so files of the group keep it until *chgrp*(1) gives them another
group. *--yes* is taken and asks nothing.

*group rename* gives the group _name_ the name _new-name_. Its number
stays, so its files keep their group.

*group members* with no option says who the group's members are. With
*--add* it puts the accounts in, after those already there, and with
*--remove* it takes them out; *--set* gives all the members, and *--set
''* empties the group. *--set* cannot go with *--add* or *--remove*: that is a
mistake in the command line, which exits with 2. An account put in that
is a member already, and one taken out that is not, change nothing and
are no error; a change that changes nothing writes nothing. It says the
members after the change.

# MEMBERS

A member is an account of a person, with a number from 1000 to 59999,
and may be a managed account (ADR 1110): nothing in the system puts a
managed account in a group, or names one by its kind, and *group* offers
no shortcut for them. Root, a service's account and a system account are
refused (*ACC-113*), and a name no account has is *ACC-101*. Each name is
kept once, in the order given, new ones at the end.

An account is in at most 32 groups besides its own, as a session takes
no more (*radix-names*(2)); a change that would put it in more is
refused (*ACC-113*).

# NAMES

A group's name is one that no group and no account has (*ACC-111*), and
is none of *root*, *admins*, *elevate-without-password*, *console*,
*display*, *session*, *nobody* and *nogroup*, which the system keeps for
its own groups, nor ends in *-socket*, which apps' socket groups take
(*ACC-111*). The system makes *admins*, *elevate-without-password*,
*console* and *display* when it first needs them, and would find a
person's group in their place.

# THE LENGTH OF A LINE

The C library reads _/system/settings/group_ in lines of at most 511
bytes with the newline (mlibc, *fgets* into 512 bytes). A longer line is
read in two: the first part as a group whose last member's name is cut
short, which may be another account's name, and the rest is skipped as a
broken line. *getgrnam*(3), *id*(1), *ls*(1) and every program from
Linux read the file so. A group's line is therefore at most 510 bytes
without its newline, and a change that would pass it is refused with
*ACC-113*, naming the group and how long its line would be: give the
group fewer members, or members with shorter names. The same holds for
*user set --admin*, *--console* and *--elevate-without-password*, whose
groups are lines of the same file (*user*(8)). A line that is longer
already, written by hand, may lose members.

# WHEN A CHANGE COUNTS

A session takes its groups as it starts, as on Linux, so a change counts
from each member's next sign-in; what a member has running keeps the
groups it had. When access must end at once, *user end* (*user*(8)) ends
a session, and the person has the new groups when they sign in again.

# SHARING A FOLDER

Give the folder to the group, and let the group write in it. Mode *2770*
lets the group and the owner read, write and search, no one else, and
makes what is made in the folder belong to the group:

```
$ elevate group add --members alice,bob family
Made the group family, number 1002.
Its members: alice, bob. Each has it from their next sign-in.
$ chgrp family /shared/photos
$ chmod 2770 /shared/photos
```

# ERRORS

*ACC-110*
	There is no group of that name. The command finds it in the group
	file itself, before it asks *authd*(8).

*ACC-111*
	A new group's name is a group's or an account's already, or one the
	system keeps.

*ACC-112*
	A group that *group* does not change: *remove*, *rename* or *members*
	for an account's own group or a system group. The message says
	which command changes *admins*, *console* and
	*elevate-without-password*.

*ACC-113*
	A member that cannot be one (a service's account, or one that is not
	a person's), an account that would be in more than 32 groups, or a
	line of the group file that would be too long.

*ACC-101*
	A member is no account.

The ID ends the line as those of *user*(8) do. A mistake in the command
line, as an option that does not go with another or a name with a
character no name has, has no ID.

# OPTIONS

*--json*
	With *group list* and *group show*: write JSON, as above.

*--members* _names_
	With *group add*: the accounts that are the group's members.

*--add* _names_
	With *group members*: put these accounts in.

*--remove* _names_
	With *group members*: take these accounts out.

*--set* _names_
	With *group members*: these are all the members.

*-y*, *--yes*
	With *group remove*: go on without asking. Nothing asks.

# EXAMPLES

Make a group and see it:

```
$ elevate group add --members alice,bob family
Made the group family, number 1002.
Its members: alice, bob. Each has it from their next sign-in.
$ group list
NAME             NUMBER  MEMBERS
family             1002  alice, bob
```

Take Alice out and put Carol in, then rename the group:

```
$ elevate group members family --remove alice --add carol
family's members: bob, carol. A change counts from each person's next sign-in.
$ elevate group rename family household
Renamed the group family to household.
```

Remove it:

```
$ elevate group remove household
Removed the group household. Its number, 1002, is never given again: files of the group keep it until chgrp gives them another.
```

# FILES

_/system/settings/group_
	The groups, in Linux's format. Only *authd*(8) changes it.

_/system/state/authd/retired_
	The numbers of removed accounts and groups, which no account or
	group gets again.

# EXIT STATUS

0 when the command did what it says; 1 when it did not, saying why; 2
for a mistake in the command line.

# SEE ALSO

*user*(8), *authd*(8), *chgrp*(1), *chmod*(1), *elevate*(8),
*radix-names*(2), *systools*(1)
