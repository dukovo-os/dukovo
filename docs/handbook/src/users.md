<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Users and administration

This chapter describes accounts, signing in and administering. The full
references are login(1), authd(8), user(8), group(8), passwd(1), elevate(8) and,
for building an image with an account in it, ob(1).

## Accounts

An account on Dukovo is a name you choose and a password, which may be
empty. Nothing else is asked: never an age, a birth date or an identity.
Each account has a number from 1000, a group of its own, and a home in
`/users/NAME` that only it can open, with `documents`, `downloads`,
`desktop`, `development`, `music`, `pictures`, `videos` and
`applications` in it. What your apps keep for you is outside it, where
only each app reaches its own ([What an app
keeps](bundles.md#what-an-app-keeps)).

An administrator's account is also in the `admins` group, which only
means they may run a command as root with `elevate` (see below).

## Signing in

Each console, Alt+F1 to Alt+F6, asks for a name and a password:

```
Dukovo Server 1.0.0-alpha.2 (tty1)

Name: alice
Password:
$
```

Your session runs as you, in your home, until you leave it with `exit`
or Ctrl+D; the console then asks again. Each console signs in on its
own, so two people can work side by side, one on Alt+F1 and one on
Alt+F2, and `who` lists them. A wrong name or password gets the same
answer, after a wait.

Your `/tmp` is your own: what you leave there, nobody else sees, and
nobody can take a name there before your programs do. Your sessions
share it, so `tmux attach` on a second console finds the server you
started on the first. It is cleared when the computer stops, as `/tmp`
always is. An administrator finds it at
`/system/live/authd/tmp/NUMBER`; `elevate` itself sees the system's
`/tmp`.

Your session uses the network as anyone may on Linux: it connects
out, and its programs listen on the ports from 1024, such as a web
server you try out on port 8080. Ports below 1024, and setting up the
network cards with `ip`, are an administrator's, through `elevate`
(below); binding a low port otherwise fails with "Permission denied",
as on Linux.

Ctrl+Alt+Delete is the secure attention key: no program ever gets it,
so whatever it shows is the system's own. With no password prompt on
the console it shows a menu on the bottom line, where Enter takes you
to a real sign-in, on a console where nobody is signed in, R restarts
and P powers off.

### Signing in with a security key

A security key, such as a YubiKey or a Nitrokey, or a smart card can stand
in for your password at the computer itself. It is asked together with its
PIN, so nobody who finds it gets in with it alone. Plug it in and add it:

```
$ user key add --security-key --label "Blue key"
Password of alice:
Security key PIN, or only Enter for a key that reads your finger:
Plug in your security key if it is not, and touch it when it blinks.
Added “Blue key” as key 1 of alice: with it they can sign in, unlock the screen and elevate.
Their password goes on working. Add a second key too, in case this one is lost.
```

A new key may have no PIN yet: `security-key pin` sets one. A smart card
goes into its reader and is added with `user key add --card`; the key and
certificate on it come from its maker's tool. `--for sign-in` or `--for
elevate` has a key do only one of the two.

Then, on the sign-in and lock screens, choose **Use a security key** under the
password, type the key's PIN and touch the key when it blinks. The prompts
that ask for an administrator's password have the same link. On a console,
press Enter at the password:

```
Name: alice
Password, or Enter to use your security key:
Security key PIN, or only Enter for a key that reads your finger:
Plug in your security key if it is not, and touch it when it blinks.
```

At the prompt for `elevate` on the bottom line of a console, press Tab.

- **Your password always works.** If the key is lost, or its PIN is locked
  after too many wrong ones, sign in with the password.
- **If you lose a key, take it away.** `user key list` shows your keys with
  their numbers, and `user key remove 1` takes one away. Whoever finds the
  key still lacks its PIN.
  The web console does the same, under **Accounts** or on your own account,
  from any computer.
- **Two keys are better than one.** Add a second one and keep it somewhere
  else. You may have up to 16.
- **The keyring stays locked.** It is sealed with your password, which a key
  does not know. After you sign in with a key, `keyring unlock` opens it
  ([Your keyring](keyring.md)).
- **Only at the computer.** A key does not sign you in over SSH this way or in
  the web console, and never blinks because somebody far away asked. For SSH,
  a security key on the computer that you come from can hold an SSH key
  ([SSH](ssh.md)).

You are told at your next sign-in when a key was added to your account. If it
was not you, remove it and change your password.

### The first boot

A machine made without an account in its image has none, and no
password anyone knows: Dukovo ships none. Its first console asks you to
make the owner's account, an administrator's, and then signs you in:

```
Welcome to Dukovo. This computer has no account yet: make yours, the owner's,
which administers it. Nothing but a name and a password is needed, and the
password may be empty.

Name: alice
Full name (may be empty): Alice Liddell
New password:
The same again:
Made alice, number 1000, home /users/alice
```

### Root's shell without signing in

Someone who can change the kernel's command line at the boot menu can
already run anything as root, so `console-sign-in=off` there gives
each console root's shell with no sign-in, as Linux's `init=/bin/sh`
does: a way back in when no password works. See dukovo-boot(7).

## Administering with elevate

Dukovo has no setuid program and no root account to sign in to. An
administrator runs one command as root with `elevate`, or with `sudo`,
which is the same command by the name scripts and habits use:

```
$ elevate user add bob
Making a user's account for bob.
...
$ sudo dmesg
```

On a console the password is asked on the bottom line, by the consoles
themselves, with the command it is for:

```
 [elevate] Password for alice, to run /system/commands/user add bob:
```

No program draws that line or sees what you type there, and
Ctrl+Alt+Delete, which no program receives, brings it back empty: press
it first if a prompt looks wrong, and type your password only into what
comes up. Esc closes it. Over SSH elevate asks on the terminal, as sudo
does.

The password is asked once in each terminal pane, and that pane stays
unlocked for 15 minutes from its last elevated command; another pane,
or another console, asks again. `elevate -k` locks the pane at once,
and `elevate -s` gives root's own shell, whose prompt ends in `#`, for
a run of work. `elevate ip link set net0 up` sets a network card up,
and an elevated server listens on port 80.

An elevated command runs with root's environment, not yours: `PATH` is
always `/system/commands:/applications/commands`, so a command of your
own named like a system one never runs as root by accident, and only
the terminal's type and the language settings pass from yours. Ctrl+C
and Ctrl+Z reach it as they would any command. Each use, and each
refusal, is in the audit log, and someone who is not an administrator
cannot elevate at all.

## Making accounts

An administrator, through elevate:

```
$ elevate user add --admin --full-name "Alice Liddell" alice
Making an administrator's account for alice.
New password:
The same again:
Made alice, number 1000, home /users/alice
$ elevate user add bob
```

`user list` lists them. A password is typed twice and never shown. No
rules are forced on it: an empty one, or one shorter than 8 characters,
gets a warning and the question whether to keep it, and you decide.

To have an installed system's disk start with an account, make it in
the image:

```
./ob image --installed --user alice --full-name "Alice Liddell"
```

`ob` asks for the password, and the image's root holds the account and
the password's hash, never the password; the home is made at the first
boot. The install stick runs the live system, which keeps no accounts,
so `--user` needs `--installed`. `--password-file` takes the password from a file instead, for
scripts.

## Managed accounts

A managed account is one whose person installs, signs in and stays as far
as the people who manage it allow: a child's in a family, a pupil's at
school, or anyone's who wants the help. It is a Standard account with
managers and rules, and nothing about it asks for an age.

```
$ elevate user add --managed --manager alice --preset balanced sam
$ user rules --hours "sun-thu 07:00-21:00" --hours "fri,sat 08:00-22:30" sam
$ user rules sam
$ user rules sam ai-actions never
$ user rules sam connecting never
```

The rules say whether Sam installs apps freely, asks a manager first, or
installs none; where Sam signs in (at the machine, over SSH, to the shared
folders); when; whether an AI client may take actions for Sam; whether Sam
connects to other computers in Atlas, which counts from Sam's next
sign-in; and whether Sam shares folders with other people here. The last is
about what Atlas offers and lists: with a terminal, Sam can still change a
folder's access list with `setfacl`. When
Sam's time is up, Sam's programs pause where they are, and go on when a
manager gives more time or the next day's hours start: nothing is closed
or lost. Sam asks for more with `user ask time 30`, and asks for an app by
installing it; the managers see the asks with `user asks` and answer with
`user answer 7 yes`.

No app or AI client can learn that Sam's account is managed. Only root, the
system's own services and Sam's managers, after their password, read the
rules and the asks, so Sam's own `user rules` is refused as it is for any
account. Sam is told until when Sam may stay, and of each change and each
answer. user(8) has the rest.

## Disabling, removing and renaming accounts

Disabling an account ends everything it runs at once, its sessions on
every console, what it left running and the commands it runs through
elevate, and nobody signs in to it until it is enabled again, with the
password it had:

```
$ elevate user disable bob
bob is disabled: 3 of its processes ended. user enable bob enables it again.
$ elevate user enable bob
bob is enabled again.
```

A folder the account handed to another program opens nothing more
either, since the system itself takes the account's access away, not a
command that hunts down its programs one by one. Someone who knows the
password of a disabled account is told it is disabled when they sign
in; anyone else is told the password is wrong.

Removing an account disables it the same way and takes it out of the
account files. `user` asks what becomes of its home:

- **keep** leaves it where it is, for an administrator to see to;
- **archive** packs it into one compressed file in `/users/.removed`,
  which only administrators open, and deletes it;
- **delete** deletes it, after asking again.

What the account's apps kept goes with the home: it stays, is packed into
the same file, or is deleted.

In a script, `--keep-home`, `--archive-home` or `--delete-home` says
which. A removed account's number is never given to another account, so
the files it left anywhere stay out of everyone else's reach.

```
$ elevate user remove --archive-home bob
bob is removed: its home is archived in /users/.removed/bob-2026-10-31.tar.zst,
for administrators only.
```

`elevate user rename bob robert` renames an account, with its group and
its home, once it runs nothing: after bob signs out and what he left
running ends, or once it is disabled. `user set` changes an account's
full name, which anyone changes for themselves, or whether it is an
administrator's: `elevate user set --admin bob`. Someone who is no
longer an administrator keeps nothing of it, not an elevated shell they
left open. `elevate user set --console bob` lets bob sign in to the web
console without being an administrator (see [The Dukovo Admin web
console](web-console.md)).

You do not disable, remove or rename the account you are signed in
with: another administrator does, so that your own session does not end
under you. Disabling or removing the last administrator who can sign
in, or making them no longer one, asks first, since nobody could
elevate afterwards; the startup-trouble menu (below) enables a disabled
administrator again.

## Who signed in, and when

As you sign in, Dukovo says when you last did, and whether anyone typed
a wrong password for your account since:

```
Last sign-in: Sat Oct 31 12:40 2026 on pts/0
Since then, 1 wrong password was typed for bob, the last on Sat Oct 31 12:44 2026 on pts/1.
```

`last` lists your sign-ins, newest first, with how long each lasted,
and when the computer started; `lastb` lists the wrong passwords typed
for your account, and `lastlog` your last sign-in. They are Linux's
commands, with their options:

```
$ last
bob      pts/1                         Sat Oct 31 12:46   still logged in
bob      pts/1                         Sat Oct 31 12:41 - 12:45  (00:04)
reboot   system boot  1.0.0-alpha.2    Sat Oct 31 12:39   still running

sign-in records begin Sat Oct 31 12:39:01 2026
```

Your sign-ins are yours: on Linux anyone reads everyone's, but here each
person sees only their own, and an administrator sees everyone's, with
`elevate last`, `elevate lastb` and `elevate lastlog`. The wrong
passwords typed for names that are no account's are for administrators
alone.

## Sharing files with each other

Each home is its owner's alone. To share a folder with someone, without
an administrator making a group for the two of you, choose **Share** in
its menu in Atlas and name them ([Your files](your-files.md)). In a
terminal, give them an entry in its access list with `setfacl`, as on
Linux. Alice lets bob through
her home, but not list it, then lets him read `shared` and gives him a
default entry there, which everything made in it later takes:

```
$ setfacl -m u:bob:x .
$ mkdir shared
$ setfacl -m u:bob:rx shared
$ setfacl -d -m u:bob:rw shared
$ echo icing > shared/cake
$ getfacl shared/cake
# file: shared/cake
# owner: alice
# group: alice
user::rw-
user:bob:rw-
group::r-x                      #effective:r--
mask::rw-
other::r--
```

Bob now reads and changes `/users/alice/shared/cake`, and nothing else of
hers. `setfacl -x u:bob shared` takes his entry away, and `setfacl -b`
the whole list. A default list decides the permissions of what is made
under it, in place of your umask. The lists are kept on the disk as
Linux keeps them, so they go with a Btrfs or ext4 disk moved between the
two; FAT, exFAT and NTFS keep none (an NTFS keeps a file's streams as
its `user.` attributes instead). See setfacl(1) and getfacl(1).

`/shared/everyone`, **For everyone** in Atlas, needs no sharing: all who
have an account here may add to it, change what is there and delete it,
whoever put it there. Its group is `everyone`, which every person's account
is in from the start, and the guest is not. An administrator who wants no
such folder closes it with `elevate chmod 700 /shared/everyone`, which
stays so. A manager can keep a managed account from sharing folders and from
connecting to other computers (see user(8)).

## Groups

A group lets several people share files and folders. An administrator
makes one, with the accounts that belong in it, and Dukovo gives it the
lowest free number from 1000, as an account's:

```
$ elevate group add --members alice,bob family
Made the group family, number 1002.
Its members: alice, bob. Each has it from their next sign-in.
$ group list
NAME             NUMBER  MEMBERS
family             1002  alice, bob
$ group show family
Name:     family
Number:   1002
Kind:     custom
Members:  alice, bob
```

`elevate group members --add carol family` puts carol in it,
`--remove bob` takes bob out, and `--set alice,carol` names them all.
`elevate group rename family household` renames it, and its files keep
it, since the number stays. Anyone may `group list` and `group show`.
Only the groups made with `group add` are changed with `group`: an
account's own group goes with the account, and the system's groups,
`admins`, `console` and `elevate-without-password`, are changed with
`user set --admin`, `--console` and `--elevate-without-password`.

To share a folder with the group, give the folder to it, and let the
group write in it. The `2` in `2770` makes what is made in the folder
belong to the group too:

```
$ chgrp family /shared/photos
$ chmod 2770 /shared/photos
```

Everyone in `family` now reads and changes what is in `/shared/photos`,
and nobody else opens it. See chgrp(1) and chmod(1).

A change counts from each member's next sign-in, as on Linux: a session
takes its groups when it starts, and what is already running keeps the
groups it had. When access must end at once, `elevate user end NAME
SESSION` ends the person's session (see `user show NAME` for its
number), and they have the new groups when they sign in again.

A person's account is in at most 32 groups besides its own, and the
group file's line for a group is at most 510 bytes, which the C library
reads whole: a group with many members, or with long names, is refused
(ACC-113). A managed account may be in a group like any other. A
service is not given a group here: its service file names the groups it
has.

`elevate group remove family` removes a group, with its members. Its
number is retired, as a removed account's is, so that no account or group
gets it again, and files of the group keep it until `chgrp` gives them
another group. See group(8).

## Changing a password

`passwd` changes yours, given the one you have; an administrator,
`elevate passwd bob`, changes bob's without his. A wrong password is answered only after a
wait of two seconds, and a longer one after each wrong one in a row, up
to a minute, so a password cannot be guessed quickly.

A new password seals your keyring under it; one an administrator sets
without your old password empties the keyring unless it is open
([Your keyring](keyring.md)).

## An account that ends

An account can end on a date: for a guest, a contractor, a child's account
for a school term. `elevate user set --expires 2027-06-30 bob` makes the
30th of June the last day bob can use it. The account works through that
day and ends at midnight after it, by the machine's clock and time zone.
From then on nothing signs in to it, at the machine, over SSH or in the
web console, its jobs do not run, and what it was running ends. Its files,
keys and password stay. Ten minutes and two minutes before the end, bob is
told by a notification to save his work, and in the last seven days each
sign-in says when the account ends.

`user add --expires DATE` makes an account with an end date. `user show
bob` says when it ends, and `elevate user list` shows `ended` in the
state of an account that has. To open it again, give it a later date, or
none: `elevate user set --expires never bob`. A date that is past ends the
account at once, so `user set` asks first, and a script says `--yes`.

`user enable` does not give an account a new end date: an account that is
both disabled and ended is enabled, is told it has ended, and signs in
only after its end date is changed. An administrator's account that has
an end date does not count as one that is left: the computer always keeps
one administrator whose account is enabled and does not end, since Rescue
and recovery need one (ACC-102).

## A new password at the next sign-in

When you give someone an account, or set their password for them, they
should choose their own. `elevate user set --change-password bob` marks
the account: at bob's next sign-in, before anything else runs, the
sign-in asks for his password and a new one, twice. Changing it takes the
mark away; `user set --no-change-password bob` takes it away without.
`user add --change-password bob` marks a new account.

This works where the sign-in can ask: at the machine's screen, with
`ssh -t`, and at the web console, which asks after the password and the
second step. An SSH command run without a terminal, and a passkey alone
at the web console, refuse the account until the password is changed,
and say why (ACC-115).
Resetting a password from the startup-trouble menu takes away the mark and
the end date both, since whoever resets it is at the machine.

## The password policy

Dukovo forces nothing on a password unless you ask: a short, empty or
common password gets a warning, and its person decides. An administrator
can turn on a password policy for every new password on the machine:

```
$ user policy
The password policy is off: a new password gets a warning if it is empty, short or common, and its person decides.
$ elevate user policy on
The password policy is on: a new password has 15 characters at least, and is refused if it is one of the passwords people use most or holds the account's name.
```

The rules are those of NIST SP 800-63B-4: at least 15 characters (`--least
N` asks for 8 to 64), no password from a list of the ones people use most
(`--allow-common` lets them through), and none that holds the account's
name (`--allow-name`). There is no rule about capital letters, digits or
symbols, and no password is asked to change after a time: both make
people choose passwords that are easier to guess. `elevate user policy
off` turns it off. A refusal says which rule it broke (ACC-116) and
changes nothing; a password already set is not checked again.

## A lost administrator's password

If you lose the password of the only administrator, hold Shift as the
computer starts, to show the boot menu, and choose **Dukovo Server:
startup trouble**. The sign-in then first shows the startup-trouble
menu:

```
  1  Reset an administrator's password
  2  Sign in
  3  Restart
  4  Power off
```

Choose 1, name the administrator, and type the new password twice; then
choose 2 and sign in with it. A disabled administrator is enabled too. Nobody resets a password unseen: the audit
log keeps each reset, and every administrator is told at their next
sign-in, before their shell starts. The menu gives nothing that the boot
menu did not give already, since anyone at it can start root's shell; a
server is reached through its own console or its cloud provider's.
Once disks are encrypted, a reset will need the
recovery key.

## Where accounts are kept

| File | What it holds |
| --- | --- |
| `/system/settings/passwd` | The users, in Linux's format, without passwords |
| `/system/settings/group` | The groups, in Linux's format |
| `/system/state/authd/passwords` | The passwords' Argon2id hashes, which only the authd service reads |
| `/system/state/authd/notices` | What each person is told at their next sign-in, such as a password reset |
| `/system/state/authd/retired` | The numbers of removed accounts and groups, which no account or group gets again |
| `/system/state/sign-ins` | Who signed in, when, and the wrong passwords typed: a file for each account, which that person reads, and one of the computer's starts and stops |
| `/system/live/authd/tmp` | Each person's own `/tmp`, a folder named by their account's number |
| `/users/.removed` | The archived homes of removed accounts |
| `/users/.app-data` | What each person's apps keep, a folder for each account, named by its number |

`/etc/passwd` and `/etc/group` lead to the first two, so programs from
Linux find them where they look. Only authd changes these files, and it
keeps any line it does not read, so a comment an administrator adds by
hand stays. A hash is in the format Linux's libxcrypt reads, so a
password hash can move between Dukovo and Linux.

Making, disabling, enabling, removing, renaming and changing an
account, making, removing, renaming and changing the members of a
group, changing a password and each wrong password are security
events in the audit log: `log --audit` shows them (see
[Logs, monitoring and troubleshooting](logs.md)).
