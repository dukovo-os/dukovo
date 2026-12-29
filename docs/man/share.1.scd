share(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

share - share folders with Windows PCs and other computers

# SYNOPSIS

*share* [*list*]

*share here*

*share add* [*--read-only*] [*--comment* _text_] [*--nfs* _network_]... [*--nfs-sec* _flavors_] _name_ _folder_

*share set* [*--no-smb*] [the options of *add*] _name_ _folder_

*share remove* _name_

*share on*

*share off*

*share nfs* *on* | *off*

*share password* [*--clear*] [_name_]

# DESCRIPTION

share shares folders with Windows PCs, Macs and Linux machines on the
network, which *smbd*(8) serves over SMB 3, signed and encrypted (ADR
0228). A PC opens a share as _\\\\machine\\name_, or _smb://machine/name_,
and signs in with the name of a person's account here and their sharing
password; it then sees the share as that person would, with what their
own permissions let them read and change. A share may also be served
to Linux and other Unix machines over NFS 4.2, by *nfsd*(8), to the
networks it names.

*list*, or no command, says whether sharing is on and lists the shares:
each one's name, folder, whether it is read-write or read-only, and
comment, and the networks it is served to over NFS; and whether NFS is
on. It says of a share when the folder that was shared is not there any
more, as after it was renamed or moved: nothing is served in its place
then, whatever has its name, until the folder is back or shared again.

*here* writes the names of the shares that computers on the network this
one is on now can open, a line each. At another network than where
*share set* opened a share, it has none.

*add* shares _folder_ as _name_, to read and write, or only to read with
*--read-only*, with *--comment*'s _text_ shown beside it in the PC's
list. A share's name is what the PC asks for, in any case: up to 80
characters, none of *\\ / : \* ? " < > | [ ] ; = + ,*, not starting or
ending with a space, and not *IPC$*. A folder may be shared under more
than one name. Each person has a _/tmp_ of their own, so a PC does not
find a folder that is shared from there; *share* then says so.

*--nfs* serves the share over NFS to the machines on _network_, as
_192.168.1.0/24_ or _fd00::/64_, or to one machine by its address: once
for each network. NFS with AUTH_SYS takes a machine at its word for who
calls, so name only networks whose machines and their administrators
you trust; root on them is served as no one (*nfsd*(8)). A share that
names no network is not served over NFS.

*--nfs-sec* names how NFS clients must say who calls, one or more of
*sys*, *krb5*, *krb5i* and *krb5p* joined by *:*, the first preferred,
as Linux's exports name them: *sys* takes the client's word, and the
three Kerberos flavors take each person's ticket, signing and sealing
the calls with *krb5i* and *krb5p* (*nfsd*(8)). *sys* unless given.
Kerberos needs the machine's keytab, with the key of _nfs/name_; *add*
says so when there is none.

*set* shares _folder_ as _name_ in place of how it was shared before, and
sees to the rest: it turns on what serves the share, *smbd*(8) or
*nfsd*(8), if that is off, and has the firewall let in only the networks
that the computer is on (ADR 1265). It takes the options of *add*, and
_here_ as _network_ stands for the networks that the computer is on.
*--no-smb* keeps the share from Windows PCs, for a folder that is shared
over NFS alone. The file manager's Share sheet runs it. A service that
was turned on with *share on* stays open to every network, as an
administrator has left it. Set on a second network, a share is reached
from both.

*remove* stops sharing _name_. A PC connected to it is told the share is
gone at its next request. Once no share needs a service that *set* turned
on, it is turned off again.

*on* starts *smbd*(8) and has Spark start it at each boot: it listens on
port 445 from then on. *off* stops it, which ends every share session,
and has Spark leave it off; port 445 is then closed. Sharing is off
until *share on* or *share set*. *share on* opens the port to every
network.

*nfs on* starts *nfsd*(8) and has Spark start it at each boot: it
listens on port 2049 and serves the shares that name networks. *nfs
off* stops it, and the clients' mounts stop answering. NFS is off until
*share nfs on*, and is apart from *share on*: either may be on alone.

*password* sets the sharing password of _name_, by default your own,
after asking for your login password: the password PCs sign in to the
shares with. It is kept apart from your login password, and only as
the NT hash that NTLMv2 needs, which *authd*(8) alone reads; a PC that
learned it would still not sign in to Dukovo. An empty one is refused.
*--clear* removes it, which ends your share sessions: no PC signs in as
you until it is set again. Root sets and clears anyone's without
theirs.

*add*, *set*, *remove*, *on*, *off* and *nfs* change the system's settings,
and need the administrator: run them with *elevate*(8). Anyone lists
the shares, and sets their own sharing password.

The new password is read from the terminal without showing it, twice,
or from the standard input, a line each.

# EXIT STATUS

0 when share did what was asked; 1 when it could not, or for a mistake
in the command line, with why on the standard error.

# EXAMPLES

Share the Public folder of Ann's home with the network, and turn sharing
on:

```
$ elevate share add --comment "Ann's things" Public /users/ann/Public
Shared /users/ann/Public as Public, read-write.
Sharing is off; `share on` turns it on.
$ elevate share on
Sharing is on: smbd(8) serves the shares on port 445, and starts at each boot.
Each person signs in with their sharing password: `share password`.
$ share password
Setting the sharing password of ann, which PCs sign in to the shares with.
Your login password:
New password:
The same again:
The sharing password of ann is set.
```

The same in one command, for the network that the computer is on alone:

```
$ elevate share set Public /users/ann/Public
Shared /users/ann/Public as Public, read-write.
Port 445 is open to 192.168.1.0/24.
```

On a Windows PC, open _\\\\dukovo\\Public_ in Explorer, or map it:

```
C:\> net use P: \\dukovo\Public /user:ann
```

From Linux:

```
$ sudo mount -t cifs -o user=ann,seal //dukovo/Public /mnt/public
```

Or over NFS, from the Linux machines of the network 192.168.1.0/24,
where Ann's number is the same as on Dukovo:

```
$ elevate share add --nfs 192.168.1.0/24 Music /users/ann/Music
Shared /users/ann/Music as Music, read-write.
NFS clients on 192.168.1.0/24 mount it as :/Music.
NFS is off; `share nfs on` turns it on.
$ elevate share nfs on
NFS is on: nfsd(8) serves on port 2049, and starts at each boot.
```

and on the Linux machine:

```
$ sudo mount -t nfs4 dukovo:/Music /mnt/music
```

# FILES

_/system/settings/shares.toml_
	The shares (*shares.toml*(5)).

# SEE ALSO

*smbd*(8), *nfsd*(8), *shares.toml*(5), *smb*(1), *authd*(8), *elevate*(8)
