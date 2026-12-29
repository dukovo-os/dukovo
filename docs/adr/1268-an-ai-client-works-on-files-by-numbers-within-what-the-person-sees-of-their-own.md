<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1268. An AI client works on files by numbers, within what the person sees of their own

- Status: Accepted
- Date: 2026-12-25

## Context

A person who lets an AI client use an app allows each look at their things and
each change on a card (actionsd(8)). For the file manager that is not enough
of a rule. Atlas shows everything that the person may read: keys in hidden
folders, what other programs keep, other people's shares on other computers,
the system. A client that may list folders would reach all of it, and a
client's model does what a text that it read tells it to do.

A path is also a poor name for a file. Between the list that a client read and
the yes of the person, another file can take the path, or a folder on the way
can become a link. And a path is long: a card with ten of them is read by
nobody.

## Decision

- **Sixteen actions, all under `files.`.** Seven look: the places, the drives,
  what is at a path, a folder, a file's details, a search, the Trash. Nine do
  something: show, open, new folder, rename, copy, move, to the Trash, back
  from it, and pack into a ZIP. The build of the image holds Atlas to exactly
  this list. A command of any other window of Atlas is for the person alone.
- **What is final or gives rights is not there**: to empty the Trash or delete
  for good, to change who may use a file, to share, to eject or unlock a drive.
- **Of what is in a file, a client gets the lines that it searched for.** The
  title of the search, the description of Atlas and the handbook say so. The app
  that opens the file may offer the rest, with cards that name the app.
- **A file has a number.** Atlas gives it out in an answer, and no action takes
  a path but the one that asks what is at one that the person said. With the
  number Atlas keeps the path and what tells the file from another there: docd's
  `Seen`, and when it was made, since some drives give the number of a file that
  is gone to the next one. Work on a file that was replaced is refused, and a
  number follows its file through each change that a client asked for. The
  numbers are kept in the person's runtime folder, 20,000 at the most, and end
  with the session.
- **A client reaches what a person sees of their own**: the home, the folder
  For everyone and the drives. Nothing that begins with a dot or that a
  `.hidden` names, and nothing in it. Nothing of another computer or a phone.
  Each path is followed link by link before it is used, the given ones and the
  found ones, and never into a place on the network, which could hold up the
  answer. Each step goes by the name that the folder lists. A drive may find a
  file by other names too, in other capitals or by a short one, and Atlas takes
  none of those. What is put back from the Trash goes only where it was, by the
  same rules.
- **What the person shares, other computers see.** A client can put something
  into a folder that is shared on the network, and the card says that other
  computers see what is there.
- **A link is not worked on.** Its details say where it leads, if that is a
  place that a client reaches. The number is then asked for there, so that the
  card names the file that the work is done to. One in the Trash goes back as
  the link that it was.
- **What an app does through another program is held to what is in its own
  hands.** A client may be an app in a sandbox, which has the files that the
  person gave it and no others (ADR 1221). actionsd says which app it is (ADR
  1266), Atlas says it on to docd, and docd holds the work to that: a file is
  not opened with the app that asks unless it has it, and nothing is made, put
  or renamed into what it has, which would hand it over. The whole of such work
  is refused.
- **The card says which app a file opens with.** The name of the file tells it,
  and what is in the file has the last word. Where the two differ, nothing is
  opened, and the next card names the app that it is.
- **What is hidden goes along with its folder**, as it does when the person
  copies, moves or packs one, since a copy without it would be no copy. The card
  says so. What of it is left out is told by the name of the folder. The home
  itself is not copied, moved or packed: that would take all the hidden files of
  the person at once. Neither are a folder and something in it in one call.
- **docd(8) does the work**, as it does the person's own: the same jobs, which
  show in the window with the work and can be stopped there, the same Undo and
  the same Trash. Each act has the client's name with it, which Undo and the
  list of jobs say. A call that is given up stops its job, and so does the end
  of Atlas: nobody could tell the client what became of it, and it would ask
  for the same once more.
- **No question comes up.** Where a name is taken the new one gets a number
  behind it, and the answer says so. Where only an administrator may, the
  client hears that, and no prompt opens: a password would be typed for a
  request that the person did not make.
- **Bounds**: 200 files in a call, 200 rows in an answer, 100 files found, four
  calls that look and ten that change something at once, and ten windows that
  a client had shown. An answer that leaves something out says how much, or
  where to go on.
- **Cards name files, folders and where they are.** The sentence of a card says
  what is done, and to which file or to how many. Lines under it have the names
  of several, the first 64 and then how many more, and the first 20 folders in
  full from the home on, since two folders can have the same name, and then how
  many more. A folder of the home that apps look for is renamed after the same
  warning as in Atlas.
- **What became of each file is told by its old path**, as docd did it, and not
  by its place in the list, since work may be done in another order than it
  was asked for.

## Alternatives

- **Paths in place of numbers.** A client could name a file that no answer gave
  it, and each action would need the checks that are now in one place. What a
  path meant when it was read would be lost.
- **To hide only a list of known secrets**, such as `.ssh`. The list would never
  be whole, and what starts at sign-in is as dangerous to write as a key is to
  read.
- **To let the person choose folders for a client.** It is a good addition, and
  it needs a page of its own in Settings. The rules here would hold beneath it.
- **A program of its own for clients.** The person would have to let a client
  use a thing that they never saw, and the window that shows the work would
  belong to another program.

## Consequences

- A folder that another person of this computer shared is not reached, but the
  one for everyone is. Neither is the top of the main disk.
- A program of the person's can change a folder into a link between the check
  and the work. docd refuses a file that is not the one that was seen; a folder
  that something new goes into is held to its identity too. Such a program has
  the person's rights already and gains nothing.
- A client that lists a very long folder needs many calls. Each is answered
  from the folder as it is then, so a row can be missed or come twice.
- A new command in any window of Atlas breaks the build until somebody marks it
  as the person's or adds it to the list.
