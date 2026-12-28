<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1265. `share set` serves a folder to the networks the computer is on

- Status: Accepted
- Date: 2026-12-25

## Context

To share a folder on the network took three commands: `share add`, `share
on` for smbd, and `share nfs on` for nfsd (ADR 0228, 0343). Each needs an
administrator. The Share sheet of the file manager does all of it with one
button, so it would ask for an administrator three times, and a folder could
be left half shared between two of them.

A service that Spark runs is reached on its ports by every network (ADR
0334). That is right for a server whose administrator turned it on. Somebody
who shares holiday pictures at home with a laptop would share them with the
hotel's network a week later.

## Decision

- **`share set NAME FOLDER` does it all.** It takes the options of `share
  add`, replaces what the folder was shared as before, turns on the services
  that the share needs, and opens the firewall.
- **The firewall lets in the networks that the computer is on, and no
  others.** share(1) keeps a block of rules of its own in the firewall's file
  (ADR 0570), an `allow` for each network and a `deny` for the rest. A
  network is one of a card, a bond or a VLAN that is connected, or of a
  bridge that leads to a router: containers and tunnels are none. Nor are
  IPv6's link-local addresses, which are the same on every network there is.
  NFS is open to the networks that the shares name, which decide already.
- **It opens only what serves that share.** One for NFS alone opens nothing
  for the shares over SMB.
- **`share here` says which shares the network of the moment can open.** At
  another network the Share sheet says that computers there cannot open the
  folder, and opens it for them if somebody says so. SMB serves all of its
  shares on one port, so the sheet names those that open along with it.
- **What `share set` turned on is turned off with the last share that needs
  it**, and its rules go. The block says that share(1) turned it on.
- **What an administrator turned on by hand stays as they left it**, as open
  as `share on` makes it, also when no share is left. `share off` takes the
  rules away with it.
- **A share says whether SMB serves it**, by `smb = false` in shares.toml(5),
  for a folder that is only for Linux and Unix machines.
- **A share is the very folder that was shared.** share(1) notes the folder's
  inode number beside its path, and smbd and nfsd serve the share only while
  the folder at the path has it and no link leads there. A folder that is
  renamed, moved or thrown away is not served any more, and what gets its
  name later was not shared by anybody. `share` and the log say so. A share
  that has no number, as one written by hand, is served by its path alone and
  gets a number with the next `share set`.
- **Nobody signs in as a guest.** Windows refuses servers that take guests, and
  smbd knows none. Whoever opens a share has an account here and a sharing
  password, and sees what their own rights let them.

## Alternatives

- **One command that runs the three.** The firewall would still be open to
  every network, and there would be nothing that says who turned the service
  on, so nothing could turn it off.
- **Rules for each share.** The port is one for all of them, and smbd does not
  know a share before somebody asks for it.
- **Find the shared folder where it is by now.** Whoever may rename it could
  then take it anywhere, and the list of the shares would say a place where it
  is not.
- **Note the number of the filesystem too.** A drive gets one when it is
  attached, and may get another each time, so a share could end with any start
  of the computer.
- **Follow the computer from network to network.** A share would open itself
  in every place where the computer is used. Someone sets it again there if
  they want that.

## Consequences

- The Share sheet asks for an administrator once, and what it says of the
  firewall is what happens.
- An older Dukovo refuses a shares.toml that has `smb` or `inode`, as it does
  every key that it does not know.
- FAT and exFAT number a folder by its place, and the top of every Btrfs
  subvolume has the same number, so there another folder can have the number of
  the one that was shared. Then the path decides alone.
- smbd lets go of a share within a second. A worker of nfsd's holds the folder
  itself: until it is started again it goes on serving the one that was shared,
  under its new name too, and never another one.
- A rule of the administrator's that comes before the block decides first.
- A network is known by its addresses. Another one elsewhere with the same
  addresses, as many homes have them, is let in too, and the sheet says so.
  Who opens a share there still needs an account here and its password. Over
  NFS they need neither, which is why the sheet warns of that kind.
- A network that was let in for one share over SMB stays let in while any
  share is served over SMB, also once that one is gone.
- The networks are those of the moment when the folder is shared. An IPv6
  network that the same card gets later is not among them: computers there
  reach the share over IPv4 until it is shared again.
