dukui-reserved(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-reserved - the names DukUI keeps for itself

# DESCRIPTION

DukUI keeps some names so that a group, a scheme or a message it adds
later never clashes with an app's. They are listed in one file beside
*dukui.wit*, *interface/reserved.toml*, which the derives, *dukui check*
and the runtime read. An app does not take one.

# GROUP PREFIXES

The prefixes of the standard groups and of the groups planned for later:
*app*, *code*, *dukui*, *edit*, *file*, *format*, *game*, *media*,
*navigate*, *object*, *share*, *view*, *voice*, *web* and *window*. The
derive refuses an app's group that takes one, and so does the check of
the commands folder, which also refuses any prefix that begins with
*dukui-*.

# STANDARD COMMANDS

Each standard command is *<group>.<name>* in kebab case, and
*#[command(standard = <Name>)]* names one. The groups and their commands
are in the file's *[standard]* table.

# URI SCHEMES

actionsd serves *dukovo://<prefix>/*, *skill://<prefix>/* and
*ui://<prefix>/* for an app, where _<prefix>_ is the app's prefix. *ui*
is for MCP Apps and is kept before it is used.

# BEGINNINGS OF NAMES

*dukui-*
	Fluent message IDs, which *dukui check* refuses in an app's files, and
	the names of stored models and of files in the app's data folder, where
	DukUI keeps what it saves.

*dukovo_*
	Protocol interfaces.

*DUKUI_*
	Environment variables.

*dukovo:dukui*
	The package of *dukui.wit*.

The names of element kinds and modifiers in the element stream are kept
as well.

# LATER RESERVATIONS

Every group planned today is reserved, so a later reservation is rare. A
name reserved in a later minor version never breaks an app that has it:
the check only warns, DukUI's new group stays off in that app, and the app
renames its group at its own next major version, when its IDs may change.

# FILES

_interface/reserved.toml_
	The file the names are read from.

# SEE ALSO

*dukui-commands*(5)
