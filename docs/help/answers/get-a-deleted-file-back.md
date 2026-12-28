<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

topic: files
do-it: settings://storage
icon: user-trash
says: See what the Trash holds and for how long it keeps it.
asks: undelete restore recover lost missing removed accident trash bin

# Get a deleted file back

A file that you deleted is in the **Trash** for 30 days. After that, or when it was changed, an earlier version may still be there.

## Step by step

1. Open Atlas and press **Trash** in the sidebar.
2. Choose the file.
3. Choose **Put back**. It goes to the folder it was in.

## When it is not there

1. Open the folder that the file was in.
2. Choose **Previous versions** in the folder's menu.
3. Look at each with **Preview**, then choose **Put this one back**.

Earlier versions help with mistakes, not with a broken disk. For that, make a backup: see [Updates, snapshots, backups and recovery](<page:updates>).

## From the terminal

`trash --list` shows what is in the Trash, and `trash --put-back notes.txt` brings a file back: see [trash(1)](<page:trash(1)>).
