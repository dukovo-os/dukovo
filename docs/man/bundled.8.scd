bundled(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

bundled - install, seal, update and remove bundles, and keep what they may do

# SYNOPSIS

*bundled*

*bundled measure* _id_ _folder_ [_id_ _folder_]...

# DESCRIPTION

bundled installs bundles, seals them so that nothing changes them, and
removes them, for whoever asks with *bundle*(1) (ADR 0223), from files
or from the catalogs this computer trusts (ADR 0383), and updates them
from there, by themselves for those who turn that on (ADR 0384). It links the
commands of the bundles it installed where the shell finds them, and
tells *bundle run* which bundle to run and what it recorded of it (ADR
0225). It keeps what each person said of each bundle's permissions, and
asks them through the console's trusted prompt (ADR 0224). Spark runs it as the *bundled* service, after authd, whose
accounts say where each home is, and before the consoles. It acts for
root, past the owners and modes of files, since it seals each bundle as
root's in each person's home.

It answers on _/system/live/bundled/socket_, which anyone may connect to,
one request per connection, and knows who asks by the user the kernel
gives for the connection, never by what the request says. Each request
is a line of tab-separated words; *bundle*(1) speaks it, and for the
requests under LAUNCHERS and WHAT OPENS FILES AND LINKS, the desktop's
programs.

It answers 16 requests at once, and the next ones wait for their turn, for a
minute at most; one that waited longer is told that bundled is busy. So is one
of an account that has 256 requests there already, or one more than the 512 of
all accounts together. Root's requests are not counted, and wait for nobody's
(ADR 1453).

# PLACES

A bundle is installed for everyone, in _/applications/NAME_, or for one
person, in _NAME_ in the _applications_ folder of their home. Installing or
removing for everyone is an administrator's, through *elevate*(8); a
person installs and removes their own. bundled installs only in a place's
folder that is its owner's (root's for _/applications_), opens every name
there one part at a time and never through a link, so nothing a person
puts in their folder leads it elsewhere.

# FOLDER NAMES

A bundle's folders are named by the last dot-separated part of its ID, its
short name: _notes_ for _org.example.notes_, _ripgrep_ for
_io.github.burntsushi.ripgrep_. A line is kept as _NAME@LINE_, so
_org.python.python@3.15_ is _python@3.15_ (ADR 0930). When another ID has
the name, the ID gets _NAME-2_, then _NAME-3_ and on to _NAME-999_; _add-ons_,
_commands_ and _linux_ are bundled's own and never a name, so
_org.example.linux_ is _linux-2_. Names are one for the machine, not for
a place: a person's data of an app is one folder whether they run their
own copy or everyone's. An ID is given its name at its first install in
any place and keeps it for good, in _/system/state/bundled/names_, as
the key an ID is bound to stays after a purge.

The name is in these folders: _/applications/NAME_ and
_~/applications/NAME_, _.previous-NAME_ beside each,
_applications/add-ons/NAME@LINE_, the app's data
_/users/.app-data/NUMBER/NAME_, with NUMBER the person's, which the app
finds at _~/app-data/NAME_ as its *HOME* (APPS' DATA), the copies of that
data _.snapshots/NAME_ beside it, what is set aside of it,
_.set-aside/NAME-YYYY-MM-DD_, and the app's temporary folder
_/system/live/bundled/tmp/NUMBER/NAME_. The ID is still the name of
everything else: the records in _/system/state/bundled_, the grants, the
history, the holds, the keyring, the catalogs, a service bundle's data
_/shared/services/ID/ACCOUNT_ (which the service files bundled writes name),
what is set aside of a service's data, and the argument of every
*bundle*(1) subcommand.

Whatever finds an app's folder takes the entry named by its ID when that
is a folder and not a link, and the entry named by its name otherwise, so a
folder from before names stays found where it is.

bundled makes new folders by name only once the machine cannot start a
release that would not find them. That is so when the system has no slots
(the live system), or the slot that is not running holds no system, or holds
_/system/resources/bundled/folder-names_, a mark every release from this one
ships. A machine updated from 1.0.0-alpha.1 keeps its folders by ID until
its next update replaces alpha.1 in the other slot. Then, at each start and
before it answers anything, bundled renames what is still by ID: in each
place the bundles, the versions kept and the add-ons, each leaving a link
from the old name to the new (so a path written down elsewhere, such as a
Python environment, a script's *#!* line or an Ansible inventory, still
leads there); then the data still in each person's home and its copies,
with no links. A
bundle's services are stopped for the move, their service files written
again with the new folder, and those enabled started. A folder whose name
another has stays by its ID, where it is still found, and the next start
tries again. The audit log has a line for each move, "moved
PATH/FROM to PATH/TO".

Container services run _/applications/io.podman.podman/bin/podman_ (ADR
0641), so bundled keeps a link of that name to Podman's folder.

# INSTALLING

The archive comes with the request, as a descriptor. bundled takes a copy
of its own first, so that nothing written to the file meanwhile is
installed unseen; on the same drive the copy costs no room. It makes a
folder of its own, _.installing-RANDOM_, mode 0700, in the place's
folder, and unpacks the archive into it with the confined unpacker of
*bundle*(1), which holds only the archive and that folder. Then it checks
the folder again itself: the signature, the list, every file's SHA-256,
and that it holds only folders and regular files.

It decides whether to trust the bundle (ADR 0383). An ID bound to a
catalog installs only from a file that catalog lists, whatever key
signed it. Otherwise an ID bound to a key installs only as that key
signs, and any other key for that ID is refused. A file a catalog lists
is trusted as that catalog's (CATALOGS); the asker's developer key is
trusted for their own installs; any other key installs only after a
warning that this computer does not know it and that no catalog it
trusts lists the file, and from then on the ID is bound to it. A command named as one of _/system/commands_, or
as one another bundle in reach adds, is refused.

It answers with the install sheet: the name, ID, version and publisher,
the key and why it is trusted or not, the size, the permissions asked
for in the system's own words and how each is given, and the commands,
saying plainly which run with your access, outside the sandbox. bundle
asks, unless *--yes* answered. Then bundled seals the folder (each file
root's, mode 0444, or 0555 for a program; each folder root's, 0555),
renames it to its name in place of the same ID from the same key, records
it, binds the ID to its key, and to its catalog if it came from one, at
its first install there, links its commands and its fonts, and writes a
security event to the audit log. Anything that fails removes the folder it made, and nothing is recorded;
the log has the reason, unless it is that the person said no.

As no one may write a sealed file, the processes that run a bundle's
programs share one copy of their pages, and opening one of its files to
write fails with ETXTBSY while a program maps it (ADR 0658).

# WHAT COMES WITH THE SYSTEM

A release may come with bundles, such as the desktop's browser, that
*comes-with.toml*(5) lists. As it starts, bundled installs those that the
installer left in _/system/state/bundled/arriving_, for everyone, each only as
the listed key signs it. One that is listed and did not arrive so, as after
an update of the system, it fetches from its catalog, two minutes after it
starts and then each hour until it has it. Each is installed once: one that
was removed does not come back. It is updated and removed as any other
bundle, but that one the list says stays is not removed. The permissions the
list gives count as each person's grants, from when the bundle was installed,
until the person says otherwise.

# COMMANDS

Each place has a _commands_ folder of bundled's, root's, mode 0755:
_/applications/commands_ and each person's _applications/commands_. It
holds a symbolic link by each command of the place's bundles, to
_/system/commands/bundle_, which runs the command of the name it was
called by (*bundle*(1), RUNNING). A session's *PATH* names both folders
after _/system/commands_, so installing never edits *PATH* or a shell's
profile. bundled makes each folder again from what it recorded after
each install and removal, and at its start; a _commands_ there that is
not a folder of root's is not bundled's, and it links nothing in it.

Beside the links, _.arguments-reach-data_ lists the commands of the apps
whose manifest says *arguments_reach_data*, a name a line. *nukesh*(1) reads
it to know which lines it tells *actionsd*(8) of as typed (APPS' DATA), and
nothing else goes by it. There is no such file when no app says so.

# FONTS

A bundle whose manifest has *fonts* among its *entries*
(*bundle.toml*(5), FONTS) brings fonts for every program. bundled
installs one for everyone only, as each program of the computer reads the
same list of fonts, and refuses it for a person's own place with the
command that an administrator runs instead.

bundled opens no font. The confined unpacker, which holds only the
archive, the folder it fills and a pipe, parses each font file, makes
the index of the folder anew from what it unpacked, and refuses the
bundle unless the index it brought is the same, byte for byte (ADR 1313).
As a check of an installed bundle compares each file with the hash that
its key signed, a font or an index changed after the install is found
as any other changed file is.

_/applications/.fonts_, root's, mode 0755, holds a symbolic link by the ID
of each such bundle to its folder of fonts. bundled keeps it as it keeps
the commands: after each install and removal, and at its start. Programs
read these folders in the order of the IDs
(*dukovo-font-index*(5), FOLDERS), and a sandboxed app's view holds them
read-only, with nothing else of those bundles.

# RUNNING

Asked which bundle to run, by its ID or by a command it adds, bundled
answers with the asker's own bundle before everyone's: its place, ID and
key, and the SHA-256 of the signed list it recorded at install. *bundle
run* checks the folder against them before it runs anything.

A bundle with a line is kept by its full ID, _ID@LINE_ (ADR 0387), in a
folder _NAME@LINE_, and
the key and catalog its ID is bound to bind all its lines. Lines of one
ID may add the same commands, which no other two bundles may; each
line's commands are linked a second time as _NAME-LINE_. When the ID or
command asked for is several lines', bundled answers with the lines, the
files a project chooses them with, and the asker's default line and
everyone's, and *bundle*(1) chooses the line in the asker's working
folder, which bundled cannot read, and asks again for it.

A bundle installed with no line moves to its ID's newest line when its
catalog lists lines of the ID and no newer version with none (ADR 0917):
an update installs the line in the same place, switches its folder in
under the registry's lock, records the line and forgets the old bundle in
one write, then removes the old folders and gives the line the old
bundle's grants and data folder, renamed, never written over. A held
bundle, one that runs services and a move to an older version stay as
they are. A move is not undone by a rollback.

A line's add-ons (ADR 0388) are in _~/applications/add-ons/NAME@LINE_,
each person's own, and an administrator's in
_/applications/add-ons/NAME@LINE_. Asked by *bundle*(1) after a run that
changed them, and whenever it links a place's commands, bundled links
each command in the folder the manifest's *add_ons* names beside the
commands of the place, except one named as a system command, reading
only names, through folders each the place owner's and never through a
link. Asked for a command no bundle adds, it answers with the add-on of
that name of the asker's lines, their own before everyone's, and the
add-ons' path; a link to one that went goes then. Removing a line
with *--purge* removes its add-ons with its data.

# APPS IN FOLDERS

A person runs an app from the folder they build it in, without installing
it, with *bundle develop* (ADR 1244). bundled is sent the folder, open,
and its path, and goes on when the path leads there through no link. It
holds the folder to what an install holds an archive to, and to this: the
folder and all in it belong to the person, nobody else may change any of
it, and its list is signed by their developer key or by a key they added.
It keeps the folder's path, key, version and list, under the ID of the
manifest with _.dev_ behind it. By that ID the app's data, its answers and
its folder names are apart from those of the installed app; no bundle that
installs has such an ID. A package that somebody else made has
_.dev-package_ behind it, so it has nothing of the person's own build, and
bundled ends the last one and removes what it kept and was allowed before
another is there to start. From the folder of a package only the one with
the list that bundled keeps starts.

At each start bundled makes these checks again, and the app's runner makes
them once more against the key and the hash of the list that bundled
found. The folder is not sealed: a program with the person's access can
change a file of it after that, and so can an app that was given that
folder. What runs in the sandbox has the rights of the _.dev_ app all the
same; a command that runs with the person's access has theirs.

Asked to run another build of an app, or to remove one, bundled first has
what runs of it from the folder end, and waits five seconds at most. A
build that it refuses ends nothing. It follows no command that runs with the
person's access, which goes on.

Such an app is listed, found by its ID and removed as the person's bundles
are, and its folder stays when it is removed. No command is linked for it,
and updates, holds and rollbacks pass it by. For the files and links it
opens it is the last of the apps, and nobody can choose it to open them by
itself. When its folder is gone it is
listed as gone and not offered to start.

A key that a person adds, of another computer of theirs (ADR 1252), signs
apps in folders and nothing else: a bundle to install that is signed by it
is signed by a key this computer does not know. bundled takes one only
from a program of the person's outside every app's sandbox, tells them of
it in a notification, and ends the running apps a key signed when it is
removed.

An app runs under the ID of its release, with the installed app's data, on
a test machine alone, whose image has _/system/resources/test-machine_.

# SETTINGS

An administrator changes these in _/system/settings/bundled.toml_. bundled
reads the file each time it needs it.

*develop*
	Whether people run apps from folders of theirs: *true* unless it is
	*false*. With *false* no such app starts and no key is added, whoever
	asks. A file that does not read counts as *false*, since it may be the
	one that says so. *bundle develop --allow* sets it (*bundle*(1)), which
	*develop-allow* asks of bundled, of root alone. An app that runs then
	goes on until it ends.

# APPS' DATA

What an app keeps for a person is in _/users/.app-data/NUMBER/NAME_, with
NUMBER the person's and NAME the app's folder name (ADR 1099). That folder
is the person's, mode 0700. _/users/.app-data_ and _NUMBER_ are root's, mode
0700, so no program of the person's finds the way to it, whatever view it
runs in or makes: an app's data is reached by that app, by those the person
lets read it (*files.app-data*, *bundle*(1)), by a command that the person
allows on a card (*bundle data*), and by an administrator through
*elevate*(8). It is in the filesystem of the homes, so whatever
copies _/users_ whole, as *snap*(1) and *backup*(8) do, copies it with the
same modes.

An app's runner asks for the app's folder on the connection *authd*(8)
opened for the run (*started*), and once bundled has said which bundle to
run. authd sends the file tree as the person sees it with that connection,
since only it may open anything for an account. bundled makes the folder
when it is missing, keeps the copy a new version calls for or brings one
back, opens the folder through that tree and sends it on the
connection, with the folders of other apps the person allows, those to read
only. The runner puts the first at _~/app-data/NAME_ in the app's view and
each other beside it, so an app sees no difference between a folder it was
handed and one of the home. An app does not start when bundled cannot give
it its folder, and says why. A connection any program opened, rather than
authd, is given no folder.

Before an app runs in another version than ran last, a copy is kept of the
data as that one left it, for 30 days (*bundle*(1)). Before an older
version runs whose copy is there, the two change places. bundled notes that
exchange on the disk, in _.exchange_ beside the copies, before it renames
anything, so whenever the machine stops the data of both versions is whole,
and the next run of the app finishes the exchange, or takes it back when it
is of the version that ran last. An app does not start when the data its
version left cannot be brought back, as on a full disk, since it would
change the newer version's: make room and run it again, or go back to the
newer version. When there is no room for a copy alone, the app starts, and
its runner says that none was kept.

*bundle data* has a runner too, which authd starts for one command (*lend*
_ID_ _NUMBER_ _PROCESS_, tab-separated, with the process that asked). That
runner says first what the command is: whether it reads the data, changes it
or reads a snapshot, the folder it runs in, the program and its arguments.
An app whose manifest says *arguments_reach_data* has its runner say the
same of its arguments, when anyone but root runs it with some. bundled then
gives the run a number, says *asks* _N_, and holds it. The service that
shows the cards, on the connection that authd opened for the account, has
the words and the process that asked by that number (*asked* _N_), and says
the person's yes (*allow* _N_). Then bundled sends the folder on the run's
own connection, and to nobody else. Without a yes a run has nothing: bundled
forgets it when its runner ends, as it does once the program that asked
hears a no. At most 32 runs of an account wait at once.

What a command may do with the folder is in the descriptor that bundled
sends. One to read, or of a snapshot, is without the right to write, which
nobody who has it can add. The audit log says which app's data a command was
let read or change, and which app was let run with arguments; *actions log*
has the command (*actionsd*(8)).

An app of root's, or of a system account, runs without authd, and keeps its
data in _app-data/NAME_ in that account's home. So does a Linux program that
*linux*(1) runs, which no app is: its data is in _~/app-data/linux/NAME_.

Data that is in _~/app-data_ is moved: every person's as bundled starts,
an account's as its person signs in, whose home may be there only then, and
an app's as it runs, when it has no data out of the home. bundled moves the
folders that are an app's by their name, their copies and what was set
aside, and leaves the rest. It opens each one part at a time, never through
a link, and takes only folders of the person's own. It renames a folder to
_.arriving-NAME_, where no program of the person's reaches it. If none of
them runs then, which may have a file of it open since before, and no file
of it has another name elsewhere, the folder gets its name. Otherwise a copy
gets it, and the folder goes. A home on another disk has its folder copied,
and removed once the whole copy is on the disk. A copy has the owners, modes
and times of what it is of, its links as they are, its access lists and its
other extended attributes, but not *security.capability*. A machine that
stops meanwhile loses nothing, and the app's next run goes on with the move.

When the app has data out of its home already, that is kept, and what the
home had is set aside in _.set-aside/NAME-YYYY-MM-DD_. The audit log has a
line for each move, "moved HOME/app-data/NAME to
/users/.app-data/NUMBER/NAME". What cannot be moved stays, the log says why,
and the next start tries again. The sign-in waits for none of this, and an
app only for its own folder.

bundled moves data only once the machine cannot start a release that would
look for it in the homes, as it does with folders' names (FOLDER NAMES): the
mark is _/system/resources/bundled/app-data_. Until then it hands each app
its folder in the home, which the person's other programs reach. The first
bundled of each start of the machine decides which it is, and writes it to
_/system/live/bundled/app-data_: an app that runs keeps the folder it was
given while bundled is started again, so none may move then. An update that
ships the mark has the data move at the next start of the machine. When the
answer cannot be read or could not be written, nothing moves until then
either, and the log says so. Once an account's data is out of its home it
stays so.

# APPS THAT OFFER ACTIONS

The service that answers AI clients on a person's desktop speaks to bundled
on a connection that *authd*(8) opens for the account, on which it asks
which app a process is (*run-of*, which *notifyd*(8) asks too, and whose
answer ends in the word *critical* for an app that may send critical
notifications, and in *maker-*_N_ for one of a later maker of its ID,
_makers_ in FILES), for a connection to an app that runs
(*reach*), and what a run that reaches an app's data asks (*asked* and
*allow*, APPS' DATA). Asked *apps*, bundled answers with a line for each program
of the system that AI clients use, then one for each bundle the
account can run, the person's own of an ID before everyone's, then the
line *end*. Those whose manifest has no _actions_ (*manifest.json*(5)) are
listed too, since a client can be a program in one:

```
app\tID\tVERSION\tKEY\tsealed|dukovo|other\tFOLDER
```

The fields are tab-separated. _KEY_ is the key that signed the version
installed, and _FOLDER_ its folder. *dukovo* says that the ID is bound to
the catalog _dukovo_, and that the catalog of that name still starts from
the root the system came with; the manifest has no say in it. *sealed* says
that it is a program of the system: it has no _KEY_, and _FOLDER_ is in the
image. A bundle of such a program's ID is not listed. A stopped version is
not listed.

When a bundle of the account's, or of everyone's, is installed, updated,
rolled back, stopped or removed, or a catalog is added, the connection gets a
line *changed*, between two answers and never inside one, and the service
asks *apps* again. A connection that does not read is closed.

A program of the system runs in no sandbox, and any program of the person's
can put a socket where it listens. So *reach* sends it nothing (ADR 1266):
bundled connects to the socket and hangs up, and the program, which knows
root by that, connects to bundled and says *takes-calls* _ID_. That
connection is the one that *reach* hands over, after a line *ok*, if

- the process runs the file that the launcher of _ID_ names (_app_ in
  *launchers*(5)), as the person, and has run no other program;
- *authd*(8) started it, or Atlas or Settings did, which authd started
  itself or which such a one did.

bundled waits for it for 5 seconds. For a process that runs the right file and
that something else started, *reach* answers *refused* and why, and nothing is
gained by starting the program again. Any other is turned away, and the wait
goes on.

# LAUNCHERS

*launchers* _UID_ answers with the launchers (*launchers*(5)) of the
bundles the account _UID_ can run, their own of an ID before everyone's,
in the order of their IDs: for each, a line with its full ID, whether it
is the person's or everyone's, whether menus list it, whether it runs in
a terminal, whether an update of its bundle is listed and not installed,
the bundle's version and publisher, the icon's path in the bundle, its
name and its summary; then a line for each of its keywords and tasks; and
last the line *end*:

```
launcher\tID\tme|everyone\tlisted|unlisted\tterminal|window\tupdate|current\tVERSION\tPUBLISHER\tICON\tNAME\tSUMMARY
keyword\tWORD
task\tID\tNAME
folder\tFOLDER\tBUILD
adds
removed\tWORD
added
end
```

A launcher of an app that runs from its developer's folder has a line
*folder* too, with the folder's path and the SHA-256 of the signed list of
its files, which another build changes. The path is empty when it is longer
than 1024 bytes. The name is the app's own: who shows it puts *(developing)*
behind it.

A launcher of an app that may add others (*dukovo-launchers*(7)) has the line
*adds*, and the app's first one a line *removed* for each that it added and that
is gone, until *launcher-told* says that the app knows. One that an app added has
the line *added*. It is the person's, has no version, and its icon is a name that
*launcher-icon* takes.

The fields are tab-separated. A list holds at most 512 launchers. A
stopped version shows none. An account asks for its own, and root for
anyone's.

With *follow*, the connection stays, and the whole list comes again when
it changes: after an install, an update or a removal, and when an update
starts or stops waiting. The follower says nothing more; one that takes a
list too slowly is closed. Such connections are not among the requests
that bundled counts: an account has at most 8, and all of them
together at most 64.

*launcher-icon* _ID_ _FILE_ answers with an *ok* line that carries a
read-only descriptor to _FILE_ in the sealed bundle of the asker's or
everyone's launcher _ID_, which only recvmsg(2) receives. _FILE_ is the
icon the list gives that launcher, and no other file, and it is reached
without following a link.

*launcher-add* _ID_ _NAME_ _SUMMARY_, with a descriptor that the PNG of its
picture is read from, keeps a launcher that an app of the asker's added, or
changes it, and *launcher-remove* _ID_ removes one. *launcher-told* _ID_ has
bundled forget that it was removed. Only what runs outside every sandbox
reaches bundled: the window server asks for the app once the person agreed, and
the Super menu and *settings*(1) for the person. At most 64 launchers are of one
app and 128 of one account, with those that a removed app left with its data.

# WHAT APPS ADD, AND THEIR SETTINGS

*settings* answers with what each bundle the asker can run adds to the
system, as its signed manifest has it (*manifest.json*(5), ENTRIES): for each,
a line *document* _BYTES_ and as many bytes of JSON, then *ok*. A document has
the bundle's _id_, _name_ and _version_, its _entries_, and the _translations_ of
their words. A bundle that adds nothing Settings shows is not listed. A list
holds at most 512 documents of at most 1 MiB, and 16 MiB together.

*settings* _ID_ answers with the document of that bundle alone, which says
too what its settings are: _values_, by model and key, for each row that is
stored, or _fixed_, why nobody can change them now. A value that the row of
the installed version does not take, as one that an older version wrote, is
left out and counts as the row's default, with a line in the log. So is one that
the file does not have.

With *follow* after the ID the connection stays open, and the document comes
again each time that it is another: after an update, and after a change that
Settings or the bundle itself made. bundled watches the stored files that the
bundle's pages show, and looks at them once a second at most, however often the
bundle writes them. Each account can have eight such connections. A removal ends
with *error*.

*set-setting* _ID_ _MODEL_ _KEY_ _VALUE_ writes one value into the bundle's file
_MODEL_*.toml* in its data folder: *true* or *false* for a switch, a whole number
counted in the last of the row's places, a choice's ID, and a text as a
string of JSON.

bundled gives values to Settings alone and takes them from it alone: as
*authd*(8) started it, where no other program of the person's can signal it.
Nothing it says is believed. The row comes from the manifest of the version
that is installed as the value is written, and the value must be one it takes;
_MODEL_ and _KEY_ are one word each, and one that no page names is refused. The
file is reached beneath the data folder without following a link, and what is
no file of the person's is refused. The new file takes the old one's name
whole, under the lock _.dukui/stored.lock_ that the app holds as it writes, and
names the keys that were set in its extended attribute _user.dukui.set_ until the
app writes the file again: DukUI hears by it that the person made the change. It
is refused while the file has another form (_stored-version_) than the installed
version's: the app brings it forward as it starts.

*press-button* _ID_ _PAGE_ _ROW_ _COMMAND_ _SERIAL_ has a bundle's app run the
command of a button on one of its pages. It is Settings' alone too, and the
installed version has to have that button with that command, so that a press is
never for another than the person saw. Whether they pressed it is not for
Settings to say: bundled asks the window servers of the person's screen
sessions, and the one whose window the press was in, by the serial of its event,
tells the app or has it started (*windowd*(1), GLOBAL SHORTCUTS). Where none
says so within three seconds, the app runs nothing.

# WHAT OPENS FILES AND LINKS

*openers* _AT_ _KIND_ _NAME_ answers with the asker's apps that open _KIND_, a
media type or the scheme of a link (ADR 0760): the programs of the system's
that say so (*launchers*(5)), and the bundles the asker can run
(*manifest.json*(5), OPENING FILES AND LINKS). _AT_ is *desktop*, or *console*
for the programs of a terminal alone. By _NAME_, the file's name, a kind
that an app brings is found by its ending; it may be empty.
*openers* _AT_ answers with each kind that some app opens:

```
kind\tKIND\tWORDS
opener\tLAUNCHER\tKEY|-\tedit|view\tterminal|window\tSTEP|-\tNAME[\tRELATED...]
as\tKIND
end
```

In place of its *opener* lines a kind can have *as* and the kind before it that
the same apps open, for the same reasons.

*file-lines* answers in the same form with the lines that the asker's apps add
to the menu of files (*file_actions* in *manifest.json*(5)): the *opener*s of a
kind are the lines that its files have. The lines that are only in folders
holding an entry are also those of _inode/directory_, and each names the
entries after its _NAME_ as _holds:ENTRY_. What the app is called comes last, as
_app:NAME_. Each _LAUNCHER_ has *@file-*_ID_ behind
it, which *bundle run* takes as the _task_, and _NAME_ is what the line says.
Behind the request can stand up to 8 languages, each after a tab, such as
*pt-BR* and *de*, the one that the person likes best first: a line is called as
the manifest's *translations* have it in the first of them that has it, and
else in English.

The first *opener* of a kind opens it by itself if it has a _STEP_, the one
that chose it:

- *person*, the person's choice, which *everyone* and the rest come after;
- *everyone*, an administrator's choice for everyone;
- *system*, a program of the system's that opens it;
- *first*, of the apps that open it, the one installed first. No app that is
  installed later takes a kind over. Links go to a bundle by this step only
  if it is the one bundle that opens them and nothing was chosen for them,
  also when what was chosen is gone: whoever has a person's links learns where
  they go. Else no app has them by itself.

An app that opens the kind itself comes before one that opens what it is a
kind of, in each step. On the desktop, a program that runs in a terminal
opens a file by itself only if it was chosen. A choice counts while the app
is there, signed by the same key, and still says that it opens the kind.

*choose* *me*|*everyone* _LAUNCHER_ _KIND_... keeps a choice for up to 24
kinds, all of them or none, and *unchoose* *me*|*everyone* _KIND_... takes it
back. An administrator chooses for everyone.
No program chooses for a person: bundled takes the word of *atlas*(1) and of
Settings, where the person chose, if *authd*(8) started them, by the program
that the kernel says is at the other end. For links it takes the word of
*desktopd*(8) too, whose card asks the person, if the window server of their
session started it. For anyone else, *open*(1) among
them, it asks the person on the console's bottom line or the secure screen,
as it asks about a permission. Each choice is a security event of the audit
log.

*wish* _PROCESS_, on a connection that *authd*(8) opened for an account, says
that the app with that first process would open its kinds by itself. It is
answered at once. The person is asked once for each app, and never again
after a no.

# GRANTS

bundled keeps what each person said of each bundle's permissions, the
grants: for each, the bundle's ID and its publisher's key, the
permission, allow or never, since when, what it gives (each folder, read
or read-write, or app) and what the bundle asked for then. *bundle run*
gets those of the asker's, for the bundle's key only, and decides what
the program gets (*bundle*(1), PERMISSIONS).

Asked *ask* about a permission the asker has not answered for good,
bundled checks that the bundle is the one installed, reads the
permission from its sealed manifest itself, and words the question in
the system's own words. Of an app that runs from its developer's folder the
question also says which folder, by whose key it is signed, and how long
the answer holds, where all of that fits on a prompt: until the app is
removed, or, for the camera, the microphone, the location, the screen and
the control of other apps' input, for this run.
bundled finds the terminal of the process that asks,
its session's, from _/processes_, and asks *authd*(8) to have
*consoled*(8) ask it on that console's bottom line, where no program
draws, reads or answers. *bundle grant* asks the same way, *Y* or *N*.
An answer for good is recorded, and every answer is a security event of
the audit log. A terminal that is not a console's is answered
*elsewhere*, and nothing is given.

Several runs of an app that want the same permission at once, as a build
starts a compiler, are asked about one at a time in each terminal or screen
session (ADR 1451). When its turn comes, a run has what was answered for
good meanwhile, and is asked about only if nothing was. A question that the
person closes, or leaves for 5 minutes, is closed for the runs that waited
behind it. A run that waits is not among the 16 requests that bundled
answers at once.

The web console asks the same questions for a server without a screen
(ADR 1430). For it *authd*(8) starts, as root, a command that asks
bundled for the words of a question (*permission-words*), or one that
records a yes (*permission-give*). The words come from the sealed
manifest, with the SHA-256 of the app's signed list. bundled records a
yes only for the installed list with that SHA-256, and only once
*authd* has answered that the process that asks was started for a yes
that a person proved, for just that account, app, permission and list
(*permission-proven*, *authd*(8)). Run by hand, the command gives
nothing.

Taking a permission away needs no
question: bundled records it, and tells each run of the bundle that
watches, on the *watch* connection its runner keeps, at once. It follows
256 such connections of a person at most and drops the oldest past that, of
the bundle in question if it has any there; the runs *authd*(8) started are
counted apart from those any program opens, so that none of these pushes out
one of an app.

Asked *forget-person* _UID_ by root, bundled forgets every grant of that
account, in its memory and its file, the apps it ran from folders and the
keys it added for them: *authd*(8) asks it as it removes an account (ADR
1252), and as it erases the guest's last session (ADR 1126), so that the
next guest, who has another number, is asked again.

# PERMISSIONS AT USE

*screen.capture*, *input.control*, *git.settings* and *terminal* are asked
for while an app runs
(*manifest.json*(5), AT USE; ADR 1270). *windowd*(1) asks the person
and bundled keeps what they say, over a link that windowd opens with the
line *permissions*. bundled takes the link only from the window server of
a screen session, by what the kernel says of the process that connects and
of what started it. To any other program it answers *error*.

Each side then says lines, tab-separated. windowd says *follow* and the
number of a process, and bundled answers which app of the person's that
is (*run*, with its ID and name) and where it stands with each
permission, now and each time that changes (*state*, with the
permission and *undeclared*, *not-asked*, *granted*, *granted-once* or
*denied*), or *no-run* for a process that is no app that *authd*(8)
started. It says *answer* with what the person said, *used* as an app
uses what it may, and *locked* as the session locks. An answer counts
while the permission stands at *not-asked* and for nothing its question
does not offer. Each is a security event of the audit log.

A yes or a no that lasts is a grant as any other. "Only this time" is kept
in memory, with the run, and ends with the link too, as nobody would say
then that the session locks. *bundle revoke* takes either away at once, and the
app runs on. *bundle grant* of what is never given for good, as
*input.control*, takes back a no, so that the app may ask again.

*docd*(8) reads Git's settings for an app. Each time, it asks bundled which
app a process is, and the answer ends in the word *git-settings* while the
person lets that app read them. The answer about a run has the word *in-place*
while the app may ask for folders that it works in at their own paths
(*files.in-place*).

bundled notes the hour in which each app was last opened by the person,
and in which it last used the screen or the mouse and keys, and nothing else
of it. An app that
is open is opened anew each day. As an app
starts, each app that nobody has opened for 90 days loses what it was
allowed in this way, which is in the audit log, and keeps each no. A person
can keep that from happening to their apps, in Settings. Until a server gave
the time since the computer started (*timed*(8)), nothing is taken back: by a
clock that is wrong, any date is old.

bundled says *did* with a number, a process of Settings and the serial of an
event where Settings says that the person did something in its window, and
windowd answers *ran* where they did: a press that windowd saw there and that
nothing else counted yet. An AI client's press is none.

# WHAT SETTINGS SHOWS OF PERMISSIONS

Settings alone reads and changes what the person's apps may do, for the
person who runs it, by these requests. bundled knows it as it does for a
bundle's settings (WHAT APPS ADD, AND THEIR SETTINGS).

*app-permissions* answers with a line *document* _BYTES_, as many bytes of JSON
and *ok*. With *follow* behind it, the connection stays open and the document
comes again each time that it is another: as the person answers an app, as an
app uses what it may, as one is installed, removed, opened or closed. Each
account can have eight such connections. The document has at most 512 apps and
4 MiB:

```
{"takes-back-idle": true, "apps": [{
  "id": ID, "name": NAME, "runs": BOOL, "opened": DAY,
  "permissions": [{
    "name": KIND, "stands": STANDS, "words": [WORD...], "why": TEXT,
    "since": DAY, "used": DAY, "closes": BOOL, "keeps": BOOL, "fixed": TEXT
  }...]
}...]}
```

_STANDS_ is *installed*, for what the app has by being installed, *allowed*,
*once*, *refused* or *not-asked*. _WORD_ is a folder and how it is used, or
another app. A day is as _2026-12-29_, never the hour, and is *null* where
bundled knows none: *used* is known for what is asked at use alone. *closes*
says that the app runs and closes if this is taken back at once, and *keeps*
that it was taken back and the app has it until it closes. *fixed* says why
nobody can give it, or is *null*. A permission that an administrator alone
gives is not listed.

*give-permission* _ID_ _KIND_ _WORDS_ _SERIAL_ gives an app what the person had
refused it or taken back. _WORDS_ is what the document said it gives, with
commas between, or *-*: a version that asks for something else by now is
refused, so that a yes is for what the person saw. The press is their yes, and
windowd has to have seen it. What is never given for good may be asked for
again. What the person was never asked is refused: the app asks them.
_SERIAL_ is that of the event that Settings was told of the press by, or *0*
where it was told by none, as of a press through a screen reader.

*take-permission* _KIND_ *now*|*closes* _ID_|*-* takes a permission from an
app, or from every app that has it. With *now* it ends at once, which closes
an app that runs and has it from its start. With *closes*, such an app has it
until it closes. What is asked at use ends at once either way, and the app goes
on. It needs no press.

*take-back-idle* *on*|*off* _SERIAL_ says whether an app that nobody opens for
90 days loses what it was allowed at use. *off* needs the person's press.

*clear-app-data* _ID_ _SERIAL_ closes an app and deletes what it keeps for the
person: the files in its folder, the copies that its earlier versions left there
and its _/tmp_. It needs their press, as *give-permission* does. No run of the
app gets its folder until all is gone, and where the app does not close in 5
seconds nothing is deleted. The answer comes once it is done. What the app may
use stays, and so do its entries in the keyring, which Settings has *authd*(8)
remove where the person ticks that, and what its services keep for everyone. An
app that ran as bundled itself was started again cannot be told to close: the
person closes it first, and until then nothing is deleted.

Each of the four is answered with *ok*, or *error* and why, and is a security
event of the audit log.

# CATALOGS

bundled reads the catalogs set in _/system/settings/catalogs_ with
Dukovo's TUF client (ADR 0380), as root; no other program does. Each is
a folder by its name, which holds _url_, where its repository is, and
_root.json_, the root to start from; a file _off_ there turns it off.
Spark copies the catalogs the system comes with into it from
_/system/resources/default-settings/catalogs_, so bundled turns one of
those off rather than removing it.

For each catalog, bundled keeps the metadata it trusts, the root it
started from, and an index of the bundles the catalog's targets list:
each one's path, SHA-256, length, ID, version and name, with when it was
read and when the soonest of the metadata it came from expires. It reads
a catalog anew, from what it trusts, for *bundle search*, *bundle sheet*
and *bundle install* by ID, and writes the index only once every check has
passed.
It starts again from _root.json_ when that file changes.

Asked to install an ID, it reads the catalogs in order, those the system
comes with first, and fetches the newest version from the first that
lists it, or from the one asked for, through the client, which checks
its length and SHA-256 as it comes. The file is its own until the
install ends, and then removed. Asked to install a file, it sums the
archive and looks it up in each index that has not expired: a catalog
lists it if it has that ID with that SHA-256 and length.

An install by ID may name the file it is to install by its SHA-256,
which the client sends as the last word of its request, as 64
hexadecimal digits: if the catalog lists another file of that ID by then, a
newer version, bundled says so before it fetches anything, in words that
end in *APP-102*, and installs nothing. When no catalog lists the ID it
says so in words that end in *APP-101*, and when no catalog could be
read, in words that end in *APP-103*. An older *bundle*, which sends no
hash, installs the newest file, as it always did.

Asked for the sheet of an ID, bundled fetches the newest version as an
install does, checks the file as an install does, and answers with the
sheet an install for everyone shows, and then the same facts as one
document of JSON, with the catalog, the file's SHA-256 and size, the
version installed now, if there is one, and why the install would be
refused, if it would; each asker reads the one it asked for. It unpacks
the file in a folder of the asker's own, which it removes, installs
nothing and records nothing. Of the files it fetched for sheets it keeps
only the one read last, in its catalog's _downloads_, named by its
SHA-256, so that the install that follows finds it there and fetches
nothing again: another sheet's file takes its place, an install takes it
and removes it, and none outlasts bundled's start. Any person may ask
for a sheet or a search, as no one's bundles change; the file is checked
against its length and SHA-256 as it comes, whoever asks.

Asked to search with its JSON, bundled answers with one document: the
newest version of each bundle that the catalogs it could read list,
whose ID or name holds every word, each with its catalog, what the
catalog's list of known flaws says of it and the version the asker has
installed, or else everyone has; and each catalog it could not read,
with why. That no catalog could be read is an error after the document,
in words that end in *APP-103*.

Each time it reads a catalog, bundled also fetches the catalog's list
of known flaws (ADR 0389), which its targets delegate to the role
*flaws*, and keeps it beside the index while it was made less than
eight days ago; one it cannot fetch is not kept. *bundle search*,
*bundle list*, *bundle info* and the sheet read it.

A catalog may list Python packages too, in the role *python* that its
targets delegate (ADR 0916): the wheels built for Dukovo, each with its
project, version, tags and the versions of Python it takes. Each time
it reads such a catalog, bundled loads that role through the client,
which checks it as any role, and checks that each wheel is under a path
the delegation gives it and that what its target says agrees with its
name. Only then does it write an index of the wheels that pip reads, a
simple index (PEP 503), in
_/system/state/catalogs/NAME/python/simple/_, which everyone reads: a
page of every project, and one of each project's wheels, whose links
are the catalog's own address followed by _python/FILE_ and the
wheel's SHA-256, which pip checks the file it fetches against. The
pages are written whole in a new folder, which the link _simple_ is
pointed at with one rename, so pip reads the pages before or after,
never part of each; the same pages are not written again. A role that
fails a check, or a catalog that delegates none, takes the index away,
and the log says why; a catalog that cannot be read leaves it until the
metadata it was written from expires. bundled reads each catalog that
has an index daily, which keeps that metadata new, and takes away, as
it starts and daily, every index whose metadata has expired, read or
not. pip on Dukovo reads the index of the catalog *dukovo* beside PyPI
while that index is there, unless the person names an index of their
own. Only root, and so bundled, can write in _/system/state_.

Adding and removing a catalog are root's, and each is a security event
of the audit log. A catalog is kept only once bundled has read it from
the root it came with. Removing a catalog, or turning it off, removes
the index of its Python packages, and bundled removes, as it starts, the
index of every catalog that is not on.

# UPDATES

Asked to update, bundled reads anew the catalogs the place's bundles are
bound to and, for each bundle a catalog lists a newer version of, and
that is not held, fetches the newest and installs it as above, with one
difference: it shows the sheet and asks only when the new version asks
for more than the one it replaces, a permission or more of one, or a
command that runs with the person's access. Updating everyone's bundles
is an administrator's.

A catalog may also send the newest version of a bundle out in waves
(ADR 0544). Its snapshot then lists the delegated role *rollout*, the
online key's, whose targets _rollout/ID/VERSION.json_ say which wave is
open for that version: bundled reads it with the catalog's client, and
refuses one that does not name that ID and version, or a wave above 4.
An update of a bundle the request did not name waits until a wave that
reaches this computer is open, as *sysupdate*(8) does for the system:
by the number in _/system/state/sysupdate/wave_, which bundled draws
and keeps as sysupdate does, or *canary* in _updates.toml_
(*updates.toml*(5)). A bundle named in the request is taken at once, and
so is an update that fixes a known flaw: when the catalog's kept list
of flaws (below) names a high or critical flaw in the version installed
that it does not name in the newer one, which the list looked at, no
wave holds it back. A catalog that signs no rollout of that version has
it taken at once; one whose rollout cannot be read holds the update, with
why, unless it is a fix. What waits is not fetched, written to
_history_ or counted as failed: *bundle update --check* and the updater's
log, each day, say which version waits and why.

A bundle bound to no catalog updates from its own feed, when the
manifest of its installed version names one in *update* (ADR 0390): a
small TUF repository, which bundled reads with the client it reads the
catalogs with, one for each place and bundle. The client starts from
the feed's _metadata/1.root.json_, which must name *update.key* alone
for root and be signed by it, and starts over when a manifest names
another address, or a key the root it trusts does not name. bundled
fetches the newest version the feed lists of the bundle's ID and line,
by *https* or *http*, and installs it as any file is: its key must be
the one its ID is bound to. Its history says *from its feed*.

An update keeps the version it replaces as _.previous-NAME_ beside it,
sealed, in place of the one kept before, and moves its record to
_previous_. The switch is renames in the place's folder, made while
bundled holds the registry's lock. Asked to go back, bundled checks
that _.previous-NAME_ is its own, sealed, and the very version recorded,
by its key, list and version, then makes the two change places and
holds the bundle there.

A held bundle, in _held_, is left as it is by every update. Each place
may update by itself (_automatic_): bundled's updater does so ten
minutes after it starts, then daily, and at once when it is turned on,
unless *check = "off"* in *updates.toml*(5) says otherwise (below).
An update by itself that asks for more than the version it replaces is
not installed; it waits for a person, and bundled writes so once for
that version in the history and each time in its log.

The daily check runs with the updater, whether or not any place
updates by itself: it reads anew each catalog that installed bundles
are bound to, and writes the known flaws of each installed version to
its log and, once for each change, to _history_ as *flawed*. It changes
no bundle. The installed versions with known flaws are kept for the next
sign-in in _/system/live/sign-in/bundled_, which the sign-in screens show
under the issue text (*consoled*(8), ADR 0504), and when that list
changes, the consoles are told at once (*notifyd*(8)). A catalog that
could not be read leaves the list as it was.

*Off.* *check = "off"* in *updates.toml*(5) is the switch of all that looks
for updates by itself, *updated*(8)'s and bundled's alike: bundled then reads
no catalog and no feed by itself, and no place updates by itself. The daily
check goes by the lists of flaws that were read before, a version that was
withdrawn since is not known of, and an index of Python packages goes as its
metadata expires. A person's own *bundle search*, *install* and *update* ask
the servers as ever, and so do the updates that they asked for tonight. While
the file cannot be read, it is as if it said *off*, and the log says why.

Before bundled asks a server by itself, for the daily check, an update by
itself or *updated*(8)'s look at the apps, it notes that in
_/system/state/went-out/apps_, by the server's name.

Once a day, after the check, bundled measures what the data of the apps
installed for everyone takes, so that *bundle info* can say it. It
starts *bundled measure* for it, a process of its own that takes each
folder after its app's ID (bundled gives them; it is not for you to
run). The process runs at the lowest priority for the disk and the
processor, and walks nothing if it cannot be given that. It walks
_/shared/services/ID/ACCOUNT_ of each such app and each account its
services run as: it counts the blocks of each file (a file with two
names once), counts a symbolic link and does not follow it, never enters
another file system, and reads no content and keeps no name. The walk of
one app ends after 10 minutes or 5,000,000 entries, the whole after an
hour, and is then marked incomplete; bundled ends the process if it is
still there after 70 minutes. A person's own apps are not measured: their
data is in their home. Nothing measures when asked. The result is
_sizes.json_, which a later day replaces whole.

An app installed for everyone can also be asked to update tonight
(*bundle update --tonight*, *bundle*(1)). The request is kept in
_tonight.json_ and an update installs in the window: the hour that ends
at the time *restart* names in _updates.toml_ when *unattended* is on
(*updates.toml*(5)), else 02:00 to 03:00 by the local clock; the window
may cross midnight. The updater wakes when the window starts, and at
least hourly while requests wait. In the window it installs each app
asked for, one at a time, as an update by itself that nobody is there
for: it asks for more than the version it replaces only when the person
asked with *--yes*, else the update waits as an update by itself does,
and says so once for that version. A held app is left alone and the
history says "held". A request made inside the window runs at once,
and none starts in the last 5 minutes of it, so that the restart at its
end does not cut one off. When the computer was off or bundled was not
running through the window, nothing installs in the day after; the
request stays for the next window and *bundle list --json* says when a
window passed without it. Each request is taken away when its update is
installed, has failed, is held, or waits for a yes that was not given.

After it installs an update of a bundle that was installed, bundled
tells *sessiond*(8) *updated* _ID_ _VERSION_ on its socket, so that
the running copies of the app on the screens hear of the new version
(ADR 1128). It waits 1 second at most, says in its log when *sessiond*
did not take it, and says nothing when *sessiond* does not run. A first
install says nothing.

bundled writes each install, update, going back, removal, hold and
release, waiting update and failed one to _history_. A person is shown
their own bundles' events and everyone's; root is shown all.

# WITHDRAWALS

A catalog, or the feed of a bundle (ADR 0390), may withdraw a version it
listed (ADR 0593). The target stays listed, and its _custom_ holds
*withdrawn*: *kind*, *broken* or *malicious*, *reason* and *since*, the
time in seconds since 1970. For a catalog the targets role signs it, the
offline keys; for a feed the publisher's key; the catalog's list of
flaws, which the online key signs, never carries it. A field that does
not read withdraws the version as *broken*, with the reason "its
withdrawal does not read: why", and stops nothing that runs.

Each read of a catalog, by a search, a sheet, an install, an update or
the daily check, and each read of a feed, adds to _withdrawn_ the
withdrawals it has not got. A feed withdraws only versions of its own
bundle's ID. A line is never changed or removed by a later read: a
*malicious* line may be added beside a *broken* one, never the reverse.
The file holds at most 4,096 lines; past that, the oldest line of a
version installed nowhere and kept nowhere goes. When a catalog that
vouches for an ID's publisher takes the ID from it (ADR 0592), what that
publisher's feed withdrew is forgotten.

A line applies to an install of an ID at a version in a place when it
is the line of the catalog the ID is bound to there or for everyone, or
of a feed there or for everyone. It applies to a file offered for
install when it is any catalog's line, or the place's feed's, whose
SHA-256 is the file's. An install of such a file is refused: "ID
VERSION was withdrawn by catalog C on DATE: REASON". Searches, sheets
and updates never offer a withdrawn version, and going back refuses
one.

On its updater thread, at once after it learns a new line, when it
starts, and in the daily check, bundled acts on each installed version a
line applies to:

- *malicious*: it drops the version's services, keeping their accounts
  and data; it tells each run of it, on its *watch* connection, to end,
  with the answer *withdrawn* and the reason; and it makes the bundle's
  folder mode 0500, so that no person's or service's run can start. Its
  commands stay linked, and say why it does not run. It then goes back to the version kept
  beside it, with that version's data and without a hold, if that one is
  not withdrawn too. With no good version kept, the bundle stays
  installed and stopped until it is removed or a good version installs:
  *bundle update* _id_ takes one at once, ahead of the waves.
- *broken*: it goes back the same way. With no good version kept, the
  version keeps running, and the next good version is taken at once,
  ahead of the waves: by itself in a place that updates by itself, else
  when the person updates.

A held bundle goes back, or is stopped, all the same, and stays held:
the next good version waits for the person. Each new
withdrawal of an installed version is written to _history_ as
*withdrawn*, to the audit log, to a notice at the next sign-in, and to
*notifyd*(8). A run, or a command, of a stopped bundle fails with
"stopped by catalog C: reason; remove it, or `bundle update ID` takes a
fixed version", as *bundle*(1) does.

# SERVICES

A bundle whose manifest declares services installs only for everyone
(ADR 0385), as they run for no one. For each account its services name,
or each service's name, bundled asks *authd*(8) for an account of its
own: a number from 100, a group of its own, no password and no shell,
whose home is its data folder, _/shared/services/ID/ACCOUNT_, which
bundled makes, the account's alone. An account of that name with that
home is taken up again; another of that name stops the install.

Once the bundle is in place, bundled writes each service's file,
_/system/settings/spark/services/NAME.toml_ (*service.toml*(5)), checked
as Spark reads it: the program in the bundle's folder, run as its
account, its arguments, environment, restart, limits and secrets, order
70, and what it may do: read the bundle's folder, change its data
folder, and of what the bundle asks for and the program keeps, connect
out, listen on its ports and reach the folders of _/shared_ it names. A
folder of _/shared_ that its services only read, such as _/shared/www_,
is made empty, the root's, when it is not there, so that a service starts
before anything is put in it; it is no one bundle's, and stays when the
bundle is removed, even with *--purge*. A
person's permissions never reach a service. It tells *spark*(8) to
start each service that starts at boot; one that starts when enabled
waits for *service* _NAME_ *enable*. A service name that a file bundled
did not write has already, the system's or an administrator's, stops
the install.

Each service's environment holds *HOME*, *USER* and *LOGNAME*, its
account's, and *RUNTIME_DIRECTORY*, _/system/live/services/ACCOUNT_,
which Spark makes as it starts, the account's: the sockets it provides
go there.

# UPDATING SERVICES

An update or going back stops the services the version before ran, with
*stop NAME --keep-sockets*, so that Spark keeps their sockets open and
connections wait for the new version and none is refused (ADR 0477), and
waits until Spark says they have stopped (ADR 0386). A service that waits
for a connection, with its sockets held and no process, has stopped. The
wait is as long as the longest *stop.timeout* among the services it
stops (*service.toml*(5)), 5 seconds for one that says none, and 10 seconds
more, for Spark to end what is left of them and to say so (ADRs 0386
and 0477). It copies each
account's data folder to _/shared/services/ID/.snapshots/ACCOUNT/VERSION_
for the version that ran, keeping each file's owner, as *bundle run*
does for an app's data; going back to a version whose copy is there,
the two change places, so that what the newer one left is kept in turn,
and the data comes back at once. A copy goes once it is 30 days old, at
the next update.

It writes the service files again, keeping what an administrator
enabled or disabled; one an administrator changed in any other way
stays as it is, and the new one goes beside it as _NAME.toml.default_,
which *service check* compares with it. An administrator's changes
belong in an override file, _settings.d/NAME.toml_, which updates never
touch (*service.toml*(5)). It takes away the services the version
before ran that this one does not, and starts each enabled one; a new
service counts as asking for more.

After an update, each started service whose manifest names a *health*
socket must answer on it, in its _RUNTIME_DIRECTORY_, within 60 seconds.
One whose manifest has a *health* command and no socket must be running,
as *spark*(8) reports it, with its last health check passed, within the
same 60 seconds (ADR 0522); one that has stopped for good fails at once.
If one does not, bundled goes back by itself, as *bundle rollback*
does: the version before, its services' data as that version left it,
and a hold, so that no update tries the failed version again unasked.
The update fails with why, and the history keeps it.

# SOCKETS

A service of a bundle names its *sockets* in its manifest
(*manifest.json*(5)), and bundled writes them into its service file with
*start*, so that Spark holds them as it does a service file's, and a
service that starts *"on-connection"* waits for its first connection
(ADR 0477). It writes the service's *stop* and *backup* in the same way
as *[stop]* and *[backup]*.

A bundle offers a socket in *provides*. As it installs the provider,
bundled has *authd*(8) make the socket's group, _ACCOUNT-SOCKET_, for
*"publisher"* and *"approved"*, and removes it with the bundle. A bundle
that names the socket in *uses*, as _PROVIDER_ID/NAME_, is granted it as
it is installed when the provider's *to* allows: *"anyone"*; *"publisher"*
when both are signed by the same key; *"approved"* when the person who
installs it approves it, which the install's sheet asks ("uses the socket
_NAME_ of _PROVIDER_, which it offers to the programs you approve") and
the install's yes, or *--yes*, answers; *"system"* never. The provider
must be installed for everyone and offer the socket. A required socket
that is not given stops the install, with why and what to do; an
optional one is left out, and the install says so. A bundle that adds
such a socket to an update asks for more, as a new permission does. A
given socket's place is added to the *files.read-write* of every service
of the bundle, and the socket's group, when it has one, to its *groups*,
in the service file bundled writes. Without the grant a service has
neither. The provider's service file says who connects: *to = "anyone"*
or *to = "system"*, or *group = "ACCOUNT-socket"*, which *authd*(8)
makes (*SocketGroup*) and records as the bundle's, and removes with the
account.

# REMOVING

bundled removes the sealed folder, the version kept to go back to, and
the record, and with *--purge* the asker's data of the app
(_/users/.app-data/NUMBER/NAME_), its copies and what they said of its
permissions too, and unlinks its commands. The ID stays bound
to its key, so a later version from the same publisher picks kept data
up and one from anyone else is refused. At its start it forgets a
recorded bundle whose folder is gone, and removes the working folders
it left behind.

Removing a bundle installed for everyone stops its services, with a plain
*stop*, which closes their sockets, and removes
their files. authd removes their accounts, whose numbers are retired,
and bundled removes their folders in _/system/live/services_. Their data,
_/shared/services/ID_, stays, owned by the retired numbers, for a later
install to take up: authd gives each account its old number again when
its data folder is still owned by that number. With *--purge* bundled
removes the data too.

# FILES

_/system/state/bundled/installed_
	Each bundle installed: its place, ID, version, key, the SHA-256 of
	its signed list, and when.

_/system/state/bundled/added/UID/_
	The launchers that the apps of an account added: _list_, which also has
	those that are gone and that their app was not told of, and a picture
	for each, named by its SHA-256. A removal with *--purge* forgets the
	app's.

_/system/state/bundled/bound_
	Each ID's key, for everyone and for each person, since its first
	install there.

_/system/state/bundled/first_
	Since when each bundle is there, in its first version: what opens a
	kind that nobody chose an app for goes by it.

_/system/state/bundled/names_
	Each ID's folder name: a line of ID, name and since when, separated by
	tabs. It is kept after a purge, as _bound_ is.

_/system/state/bundled/makers_
	The makers that each ID had on this computer: a line of ID, number and
	key, separated by tabs, kept for good. The first is 0. What a person says
	of an app, such as that it starts at sign-in, the keys it has everywhere
	and which of its notifications come, is kept in their settings by the ID,
	and for a later maker with a number behind it, _~2_ for the second (ADR
	1291). So the app of another key with the ID of a removed one starts with
	nothing allowed, and the first maker's finds its own again. A key that the
	old one vouched for (*bundle*(1), *key rollover*) has the old one's number.

_/system/state/bundled/catalog-bound_
	Each ID installed from a catalog, and which, for everyone and for
	each person, since its first install from it.

_/system/state/bundled/previous_
	Each version an update replaced and kept to go back to, recorded as
	in _installed_.

_/system/state/bundled/held_
	Each bundle held at its version, and since when.

_/system/state/bundled/withdrawn_
	Each version a catalog or a bundle's feed withdrew and bundled
	learned of, a line each, tab-separated: source (*catalog:*_name_ or
	*feed:*_place_), ID, version, the SHA-256 of its file, *broken* or
	*malicious*, when, and why (WITHDRAWALS). Lines are only added.

_/system/state/bundled/automatic_
	Each place whose bundles update by themselves, and since when.

_/system/state/bundled/defaults_
	The default line of each ID with lines, for everyone and for each
	person (*bundle default*).

_/system/state/bundled/sizes.json_
	What the data of each app installed for everyone takes, per app and
	per folder, and when it was measured; mode 0600. Apps no longer
	installed are dropped when it is written.

_/system/state/bundled/tonight.json_
	The apps asked to update tonight: for each, the version asked
	for, whether *--yes* was said, who asked and when, and when a
	window first passed without it; mode 0600.

_/system/state/bundled/arriving_
	The files of bundles that came with the system, as the installer left
	them, until they are installed.

_/system/state/bundled/came-with_
	The IDs of the bundles that were installed because the system comes with
	them, a line each; mode 0600.

_/system/state/went-out/apps_
	The servers that bundled asked by itself for the apps: a line for each
	day and server, with the time when it was last asked in seconds since
	1970, the word _apps_, how often, and the server's name. 90 days are
	kept, in at most 450 lines. Everyone can read it, and Settings shows it
	(*settings*(1), *overview*).

_/system/state/went-out/apps-UID_
	The same, of the makers' servers for the apps that this person alone
	has. It is theirs, mode 0600, and goes with their account.

_/system/state/bundled/history_
	What bundled did to bundles, a line of tab-separated fields each,
	mode 0600; it keeps about the newest thousand.

_/system/state/bundled/catalogs/NAME_
	Each catalog's client: _tuf_, the metadata it trusts,
	_first-root.json_, the root it started from, _index_, _commands_,
	the commands of the bundles the index lists (ADR 0931),
	_flaws.json_, its list of known flaws, and _downloads_, the files
	being installed, and the one whose sheet was read last.

_/system/state/catalogs/NAME/python/simple_
	The index of the catalog's Python packages that pip reads, which
	everyone may read: a link to the folder of its pages (ADR 0916).

_/system/settings/catalogs/NAME_
	Each catalog: _url_, _root.json_ and _off_.

_/system/state/bundled/feeds/PLACE/ID_
	The client of each bundle's own feed, for everyone or a user
	number: _tuf_, the metadata it trusts, _key_ and _url_, what it
	started from, _index_, _commands_, and _downloads_, the files being
	installed.

_/system/state/bundled/developer-keys_
	Each person's developer key, which *bundle new* and *bundle key*
	tell bundled.

_/system/state/bundled/developed_
	The apps people run from folders: for each its person, ID, version,
	key, the SHA-256 of its signed list, when it last ran, and the folder;
	mode 0600. A person has at most 64. There is no such file before the
	first. One bundled cannot read is set aside as _developed.bad_, and its
	apps are run by their folders again.

_/system/state/bundled/develop-keys_
	The keys people added for apps in folders: for each its person, the
	key, when it was added, and the computer it came from; mode 0600. A
	person has at most 16. One bundled cannot read is set aside as
	_develop-keys.bad_, and its keys are added again.

_/system/settings/bundled.toml_
	What an administrator sets (SETTINGS).

_/system/resources/test-machine_
	The mark of a test machine's image, where an app may run from a folder
	under the ID of its release. No release has it.

_/system/state/grants/UID_
	Each person's grants, by their user number, mode 0600. One bundled
	cannot read is set aside as _UID.bad_, and its person is asked
	again.

_/system/state/permission-uses/UID.uses_
	When a person's apps were last opened, and last used what they are
	allowed at use, mode 0600: a line for each, with the app's ID, *opened*
	or the permission, and the hour in seconds since 1970. The line
	*keep-idle* says that an app which nobody opens keeps what it was
	allowed. A line that does not read is passed over.

_/system/state/defaults/UID_
	What each person chose to open files and links with, by their user
	number, mode 0600: a line for each kind with the launcher, the key
	of its bundle or *-*, and since when, and one for each app that
	asked, with *-* for the kind. One bundled cannot read is set aside as
	_UID.bad_.

_/system/settings/defaults_
	What an administrator chose for everyone, in the same form.

_/system/state/bundled/services/NAME_
	Each service file bundled wrote: the bundle's ID and the account.

_/system/settings/spark/services/NAME.toml_
	The service files it writes for bundles' services.

_/shared/services/ID/ACCOUNT_
	The data folder of each account of a bundle's services, its home.

_/shared/services/ID/.snapshots/ACCOUNT/VERSION_
	The data of an account as each version left it.

_/system/live/services/ACCOUNT_
	The sockets of an account's services.

_/system/resources/actions/apps/ID/manifest.json_
	What a program of the system offers AI clients (APPS THAT OFFER
	ACTIONS): a manifest as a bundle has one, made with the image. Beside
	it are the program's translations, _i18n_, from which *actionsd*(8) has
	the titles of its actions, and the list of these files,
	_files.sha256_.

_/system/live/bundled/socket_
	Where it answers.

_/system/live/bundled/app-data_
	Where people's apps' data is until the machine starts again: *out*,
	in _/users/.app-data_, or *homes* (APPS' DATA).

_/applications_, _~/applications_
	The bundles for everyone and each person's own, in folders by their
	names, the versions kept to go back to, _.previous-NAME_, and their
	_commands_ folders, each with its _.arguments-reach-data_ (COMMANDS).

_/users/.app-data/NUMBER/NAME_
	What an app keeps for the person of that number: its home when it
	runs, where it finds it at _~/app-data/NAME_ (APPS' DATA).

_/users/.app-data/NUMBER/.snapshots/NAME_
	The copies of it, _VERSION_ for each version that left one,
	_.ran_, the version that last ran, and _.exchange_, the version whose
	copy is being brought back, while it is.

_/users/.app-data/NUMBER/.arriving-NAME_, _/users/.app-data/NUMBER/.coming-NAME_
	What came out of the home and does not have its name yet, and a copy
	of it that is not whole yet. So in _.snapshots_ and _.set-aside_.

_/users/.app-data/NUMBER/.set-aside/NAME-YYYY-MM-DD_
	The data of an app whose ID another publisher took, or that was in
	the home when the app had data here, as _data_ and _snapshots_.

_/system/resources/bundled/app-data_, _/system/resources/bundled/folder-names_
	The marks of a release that finds apps' data and apps' folders where
	this one puts them.

# SEE ALSO

*bundle*(1), *open*(1), *launchers*(5), *dukovo-launchers*(7), *manifest.json*(5), *comes-with.toml*(5), *types*(5), *authd*(8), *consoled*(8), *docd*(8), *service*(8), *elevate*(8), *log*(1)
