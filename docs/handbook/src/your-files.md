<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Your files

Your letters, pictures and music are **files**, and they are kept in
**folders**. A folder can hold other folders. The program that shows them
is **Atlas**.

To start it, open the menu at the left of the taskbar (the **Super** key,
between Ctrl and Alt, opens it too) and choose **Atlas**. It opens at
your **home folder**, which is yours alone. In it are folders that every
home starts with, such as Desktop, Documents, Downloads, Pictures, Music
and Videos.

**Documents**, **Pictures**, **Downloads** and others stand at the left of
that menu too, and open there at once. To choose which ones, or to add a
folder of your own, open **Settings > Personalize > Super menu**.

## Going about

A window of Atlas has these parts:

- At the top, the **Back** and **Forward** arrows and the **address**: the
  folders you went through to get where you are. Press one of them to go
  back to it, or press the small arrow behind it to see the folders in it.
- Under it, a row of buttons for what you can do now.
- At the left, the **sidebar**: your favorite folders, your home, this
  computer and its drives, and the Trash. Drag a folder onto Favorites to
  keep it close.
- In the middle, the folder you are in.
- At the bottom, **details** of what is chosen. Pull their upper edge up
  to see more of them.

Press a folder twice to open it. **Alt+Up** goes to the folder it is in.
Press **Ctrl+L** to type where to go, such as `~/documents`, where `~`
stands for your home. Typing a few letters of a name moves to it.

The **Views** button changes how a folder looks: large pictures, a list,
one line for each file with its size and date, or **Columns**, where each
folder you open stands beside the last. Press the name of a column to sort
by it. A small mark beside a name says something about it, such as that a
link leads nowhere: hold the pointer over it to read what. Files whose
names begin with a full stop are hidden; **Ctrl+H** shows them.

**Ctrl+T** opens a **tab**, so that two folders are one press apart, and
**Ctrl+N** another window. **Ctrl+\\** shows two folders side by side,
which makes it easy to move things from one to the other; **F6** goes from
side to side.

Drag a tab to another place in the row, into another Atlas window, or out of
the window to give it one of its own; **Move to the left** and **Move to the
right** in a tab's menu do the first with the keyboard. Files dropped on a tab
go to its folder. Atlas comes back with its windows, tabs and halves after
you sign out.

## A quick look

Choose a file and press **Space** to see what is in it: a picture, a text, a
letter, a song with its cover, or what an archive holds. The arrow keys go on
to the next file, and **Space** closes the look again. Nothing is opened or
changed by it, so it is the way to look at a file that you do not know.
**Preview pane** under **Views** keeps such a look beside the files all the
time.

## Finding

Press **Ctrl+F** and type a part of a name, or words that are in the file:
texts, letters, tables and books are known by what is in them. PDFs are known
by their names alone. Files show from the first letter on. Under the field you
choose where to look: the folder that you came from, your home folder, or
everywhere.

Narrow it down with **Kind**, **Changed** and **Size**, or type the same among
your words:

| Typed | Finds |
| --- | --- |
| `rent kind:pdf` | PDFs with rent in the name |
| `kind:picture changed:week` | Pictures of the last seven days |
| `"due in april"` | These words, one after the other |
| `report -draft` | Reports without the word draft |
| `size:>1gb` | Files over a gigabyte |

**Keep it** keeps a search under Favorites. It looks anew each time you open
it.

What Atlas knows of your files stays on this computer, and no app can ask for
it. Sticks and other computers are not in it, so they are looked through when
you ask, which takes longer. **Settings > Search** says how far it is and
which folders it leaves out, and can turn it off. In a terminal, search(1)
finds the same.

## Choosing

Press a file once to choose it. To choose more than one:

- hold **Ctrl** and press each,
- or press the first, hold **Shift** and press the last,
- or drag a frame around them, starting on an empty place,
- or press **Ctrl+A** for all of them.

**Ctrl+Shift+S** chooses by name: type `*.jpg` and every file that ends
so is chosen. **Choose all of this kind**, in the menu of the button
**Organize**, adds every file of the kind that one you chose has.

## New, rename

**New** in the row of buttons makes a folder or a document.
**Ctrl+Shift+N** makes a folder; type its name and press Enter.

To give something another name, choose it and press **F2**. The part of
the name before the ending, the `.txt` or `.jpg`, is marked, so what you
type keeps the ending. With several files chosen, **F2** opens a sheet
that names them together: it can replace words, add words, or number them,
and it shows every old and new name before anything happens.

## Copying and moving

Files can be dragged between Atlas, the desktop and apps. Rest on a folder, a tab
or a button of the taskbar for a moment, and it opens to drop there. Drag with the
right button to be asked whether to copy, move or link. Dropped on the Terminal,
files are typed as their paths.

Choose what you want, press **Ctrl+C**, go to the folder where it should
be, and press **Ctrl+V**. With **Ctrl+X** in place of Ctrl+C it is moved
and not copied. You can also drag files onto a folder; words at the
pointer say whether they will be moved or copied.

Work that takes a while shows in a small window with how far it is, which
you may close: the work goes on. **Organize** has **Show running work** to
bring it back. When a file of the same name is already there, you are
asked what to do; nothing is replaced without your word.

## Archives

A file that ends in `.zip`, `.7z`, `.rar` or `.tar.gz` is an **archive**: many
files packed into one. Press it twice to see the list of what is in it.
**Extract here** in its menu takes everything out beside it, and **Extract
to...** asks where. The archive stays as it is.

To pack files yourself, choose them, and then **Compress...** in their menu. A
ZIP is right for sending, as every computer opens it, and it can have a
password.

## The Trash and Undo

**Delete** moves what is chosen to the **Trash**, where it stays. To get
something back, open the Trash in the sidebar, choose it and choose **Put
back**. Things that have been in the Trash for 30 days are deleted for
good. **Settings > System > Storage** changes how many days, shows how
full each drive is, and empties the Trash at once.

**Shift+Delete**, or **Delete** inside the Trash, deletes for good after
asking. That cannot be taken back. Where something cannot go to the Trash,
Atlas offers to delete it for good.

Before a folder that is shared on the network is renamed, moved or put in the
Trash, Atlas asks, because the sharing ends. A Linux or Unix machine that has
the folder open may go on with it until this computer is restarted.

**Ctrl+Z** undoes the last thing done: a copy, a move, a new name, a move
to the Trash. **Ctrl+Y** does it again. After most things a small box
over the files offers **Undo** for a few seconds too. While you type,
in the search or the address, both keys are about what you typed, and
the keys for files do nothing.

In a terminal, `trash notes.txt` moves a file to the same Trash,
`trash --list` shows what is there, and `trash --put-back notes.txt`
brings it back. `rm` deletes for good at once.

## As it was earlier

Dukovo keeps what your files were like each hour, for a day, then one a day for
a week and one a week for a month. When a file was overwritten, or a folder
lacks something that was there, choose **Previous versions** in its menu. Look
at each with **Preview**, then choose **Put this one back**, or **Copy to...** to
have both. What was there goes to the Trash. A folder's version opens as the
folder was then, so that one file can be taken from it.

This helps with mistakes, not with a broken disk. For that, make a backup: see
[Updates, snapshots, backups and recovery](updates.md).

## Drives

A stick or a card that you plug in shows in the sidebar under **This
computer**, by its name, with a bar that shows how full it is. Copy to it
as to any folder.

Before you pull it out, press the **Eject** button beside its name. A
notification says when it can be taken out. Atlas says what still uses it
if it cannot. If one is pulled out in the middle of a copy, the copy
waits: plug the drive in again, and it goes on.

A drive that is locked has **Unlock** in its menu, which asks for its
password or recovery key.

When a drive is nearly full, choose it in **This computer** and press **See
what uses space**: its folders show with the largest first. **Largest files**
above them then lists the files in all of them, the largest first.

## Phones and cameras

A phone or camera that you connect by its cable shows in the sidebar under
**This computer**. A phone has to be unlocked, and asks on its own screen:
choose **File transfer** on an Android phone, **Allow** or **Trust** on an
iPhone. Then **Bring in photos** shows the pictures that are not here yet and
copies the ones you want into your Pictures, in a folder for each day or
month. Once you ticked it, each is deleted from the phone after its copy was
checked.

An Android phone, a camera or a music player opens as a folder too, so you
can copy to it and from it. Press **Disconnect** before you pull out the
cable. **Settings > Devices > Drives and phones** says what happens when one
is plugged in.

## Other computers

**Network** in the sidebar shows the computers that share files. Open one,
type the name and the password that you have there, and its folders are
folders like any other, in the Terminal too: `/network/nas/media` is the
folder media on the computer nas.

**Connect to a computer...** in its menu takes an address, for a computer
that does not show by itself: `\\nas\media` or `smb://nas/media` for one that
shares files as Windows does, `nfs://nas/media` for NFS, and
`sftp://dana@nas` for one that you sign in to over SSH. A computer that you
meet for the first time over SSH shows its key. Compare it with the one that
the computer itself shows, and connect only if both are the same. **Open in
Terminal** in the menu of such a computer signs you in there.

A place that you keep is in the sidebar from then on, connects when you open
it, and shows only to you. Its password is in your keyring if you had it kept
there. When the other computer is off, Atlas says so and does not wait for
it.

## Sharing a folder

Choose a folder of yours and press **Share**.

**With people of this computer** lets the persons and groups you name see
what is in it, or change it too. They find it under **Shared with me**.
**Take away** ends it for one of them.

**With computers on this network** asks for an administrator and shares it
with other computers. Whoever opens it there signs in with their name on
this computer and a **sharing password**, which is another one than that
for signing in here: set yours once with **Set your sharing password...**.
The sheet shows the address that others type. The firewall lets in only the
network that this computer is on.

For what belongs to nobody in particular there is **For everyone** in the
sidebar, once the computer has more than one person's account. Everyone here
can add to it, change what is there and delete it.

**Settings > Network > Shared folders** lists all that you share and every
place you keep on other computers.

## Opening files with apps

A double click opens a file with the app that is chosen for its kind. Until you
choose one, pictures, texts and archives open in **Preview**, a part of Atlas:
the arrow keys go on to the next file. **Open
with** in its menu lists the other apps that open it, and **Choose another
app...** all of them; tick **Always open .txt files with it** there to have it open
every such file from then on. **Settings**, **Apps**, **Default apps** shows what opens
what, by kind and by app.

When a link is to open and you have several apps for such links, a card asks
once which one opens them. It asks again when that app is gone. An app that you
install never takes links from the one that you use.

An app from the catalog cannot look around in your files. It gets the ones
that you open with it, drop on it, or choose in the window it shows for opening and
saving, which is a small Atlas. It keeps them until you press **Take back...**
beside its name in **Default apps**.

A program or a script never starts by a double click. A window says what it is
and which website it came from, and lets you look at it or run it in the
Terminal. A file that ends in `.dkv` is an app: opening it shows who made it and
what it may do, and installs it.

**Applications** in your home folder has the apps that you installed. To
remove one, choose **Uninstall** in its menu. You are asked first, and can
say what becomes of its data. The files of an app are not moved or renamed
by hand, as it would not start any more.

## What you make in an app

A letter, a drawing or a list has a window with its name in the title. Apps
made with Dukovo's toolkit save it for you two seconds after you stop typing.
A dot before the name says that something is not in the file yet.

Press the name to give it another, to move it to another folder, or to see
when it was saved. What you have not named yet is kept as well: close the
lid, sign out or lose power, and it is there when you open the app again.
**Settings**, **Apps**, **Documents** lists what was never saved, with
**Open** and **Delete**.

To go back to how it was, choose **File**, **Revert to...**. The document as
it is now stands at the left, an earlier version at the right, and the line
below has a mark for each. **Restore this one** takes it back, and **Undo**
undoes that. Apps keep all versions of the last day, one an hour for a week,
one a day for a month, and one a week after that. The same page of Settings
says how much room they take, and clears them.

If you would rather say yourself when a document is saved, choose **When I
press Save** there. You are then asked when you close a window with changes.

**File**, **Print or save as PDF...** makes a PDF of it. Dukovo drives no
printer yet.

## Who may use it

Choose a file or folder and press **Alt+Enter** for its **Properties**.
**Who may use it** says in plain words who can read it and who can change
it, and lets you change that for what is yours. Changing what is not yours
asks for an administrator. See [Users and administration](users.md).

## Atlas as you like it

**Settings > Apps > Atlas** has the choices, among them:

- which folder a new window shows, and whether one press opens things or
  two;
- one view for every folder, or a view of its own for each;
- whether the endings of names, such as `.txt`, and hidden files show;
- whether a folder that Git keeps the history of has its branch beside its
  name;
- what the sidebar has, in the order that you drag it into;
- which lines the menus have. The tick beside a line takes it out or puts
  it back.

A change shows at once in every window.

## Every key

Press **Ctrl+?** in Atlas for a window with every key, and type in its
field to find one. These are worth knowing first:

| Keys | What they do |
| --- | --- |
| Alt+Left, Alt+Right, Alt+Up | Back, forward, the folder above |
| Ctrl+X, Ctrl+C, Ctrl+V | Cut, copy, paste |
| F2 | Rename |
| Delete | To the Trash |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+T, Ctrl+W | A new tab, close it |
| Alt+Enter | Properties |

The same things are in the menu of the right mouse button and, for the
keyboard, **Shift+F10**.

In the sidebar the arrows move from place to place, and **Enter** or
**Space** opens one. There **F2** renames a favorite and **Delete** takes
it out of the sidebar; its folder stays.

## Troubleshooting

- **"The file service does not answer".** The service that copies and
  moves, docd(8), is not running. Sign out and in again; `log` shows what
  it said (log(1)).
- **A file cannot be put on a drive.** Sticks often come in a form that
  Windows reads too, which takes no `:` or `?` in a name and, on some, no
  file over 4 GB. Atlas says which it is.
- **A drive cannot be ejected.** Something still has a file on it open.
  Atlas names the program; close it there and eject again.
- **A computer lets only administrators in by NFS.** Many NFS servers do, as
  long as `insecure` is not among the options of the folder there. An
  administrator connects this computer to it for everyone with `nfs mount`
  (nfs(1)).
- **A computer shows another key than before.** It may be another one that
  pretends to be it. If it was set up anew, take the line that Atlas names out
  of the file `.ssh/known_hosts` in your home and connect again.
- **You may not look into a folder.** It belongs to another person. If you
  are an administrator, press **Look as administrator** and give your
  password. You can then see what is in it for five minutes, or until you
  press **End now**, and change nothing.

atlas(1) and files.json(5) say more.
