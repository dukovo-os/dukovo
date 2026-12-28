remote-files(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

remote-files - the folders of other computers, for one person

# SYNOPSIS

*remote-files --serve* _N_++
*remote-files --keys*

# DESCRIPTION

remote-files serves _/network_: the shared folders of other computers, as one
person sees them (ADR 1231). A share of a Windows computer, a Mac or a NAS is
_/network/nas/media_, what a Linux computer shares by NFS is _/network/nas:_,
and the files of a computer that one signs in to over SSH are
_/network/dana@nas:_. Each is an ordinary path: the terminal, *cp*(1) and every
program of the person's can use it, but for apps in a sandbox.

*authd*(8) starts it as the person when something of theirs first looks into
_/network_, with the network, and without their home. It takes no
administrator. Nobody else sees that person's _/network_, not even the names in
it: each account has its own. It is not started by hand, and ends by itself ten
minutes after nobody needed it.

What is mounted for everyone on this computer is *smb*(1)'s and *nfs*(1)'s.

# CONNECTING

Atlas connects: Network in its sidebar lists the computers that say they are
there (*discoverd*(8)), and Connect takes an address: _smb://nas/media_,
_\\\\nas\\media_, _nfs://nas/srv/music_, _sftp://dana@nas/srv_, or just _nas_.
A name without a dot is also looked for as _nas.local_.

A place that is kept is there again after the next sign-in, and is connected to
when somebody looks into it, never before, so a laptop away from home waits for
nothing. A computer that does not answer is left alone for five seconds before
it is tried again. To reach one takes 20 seconds at most and each call to it
after that as long, and never longer than it takes to stop the program that
waits.

Names, dates and lists are kept for 5 seconds, so what somebody else changes on
the other computer shows after that. A file that is opened is asked for anew,
and what a program asks of an open file is what the other computer says of it.

# WRITING

What a program writes is sent to the other computer on the way and is on its
disk once *fsync*(2) says so. An error of an earlier write can come as late as
that, so a program that has to know asks. An SSH server without the extension
_fsync@openssh.com_ cannot be asked for its disk: there *fsync* says that the
server has all that was written.

A connection that is lost comes back by itself, and open files with it. If a
file there is another one by then, or if what was written before may be lost,
the program is told so (ESTALE or EIO), and opens it again. A computer that does
not let the person in again, as with a password that was changed, waits in Atlas
for them to sign in. One that came back with another key is not connected to
(see *SSH*).

# WINDOWS FILE SHARING

SMB 2 and 3, never version 1, which protects nothing. Everything is signed,
except for a guest, whom nobody can tell from another, and with SMB 3 encrypted
where the other computer can, whether it asks for that or not. SMB 2 cannot
encrypt. If what the two computers agreed on was changed on the way, nothing is
connected. A name may be with its domain, _HOME\\dana_ or _dana@home.example_.

Whether a computer lets guests in is asked only when it wants to know who comes.
Some take whoever they do not know for a guest, and Settings says so of the
place then. What a guest reads and writes can be read and changed on the way.

# NFS

NFS 4.2, 4.1 and 4.0. The other computer believes what this one says of who
asks: the number of the person's account. So the numbers have to be the same on
both, and nothing is encrypted: it is for a network one trusts.

Many servers let only programs of an administrator in, those that ask from a
port below 1024: the option *secure* of _/etc/exports_ on Linux, which is on
unless *insecure* is written there. An administrator reaches those with
*nfs mount*.

# SSH

The files of a computer that runs an SSH server with SFTP, as most Linux
computers and Macs can. The person signs in with their keys, those of
_~/.ssh/id_ed25519_ and _~/.ssh/id_ecdsa_, or with their password there. RSA keys
are not used, and _~/.ssh/config_ is not read.

A computer that the person meets for the first time shows the fingerprint of its
key and waits for them to say that it is right. Then it is written to
_~/.ssh/known_hosts_, which *ssh*(1) shares. A computer whose key is another one
than is written there is not connected to, whatever the person says: they take
the line out first.

The keys are read by a process of its own, *remote-files --keys*, which authd
starts beside the server with _~/.ssh_ and without the network. It gives
signatures and never a key, so whoever could take over the server by what they
send it would not have one. A link in _~/.ssh_ that leads out of it is not
followed.

# PASSWORDS

A password that the person wants kept is in their keyring (*keyring*(1)), as
*network* and the address of the computer, *network smb://dana@nas*, and the
passphrase of an SSH key as *ssh* and its file, where *ssh*(1) finds it too.
authd gives the server these entries and no others. A password that is not kept
is forgotten when the person signs out. None is ever on a command line, in a
file or in a name in _/network_.

# FILES

_/network/_
	The places on other computers of the person who looks.

_~/.local/state/remote-files/places.json_
	The places that are kept: their addresses and names, and no password.

_~/.ssh/known_hosts_, _/system/settings/ssh/ssh_known_hosts_
	The keys of the computers that were met.

_/system/live/authd/files/NUMBER/network_
	The socket where the programs of the person with this account number ask
	for what no file says: which places there are, and to connect to one.

# EXIT STATUS

0 when nobody needed it any more or authd told it to end, 1 when it cannot
serve, with the reason in the log, and 2 for a mistake in the command line.

# SEE ALSO

*authd*(8), *discoverd*(8), *keyring*(1), *nfs*(1), *phone-files*(8), *share*(1),
*smb*(1), *ssh*(1)
