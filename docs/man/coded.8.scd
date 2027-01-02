coded(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

coded - start a parser for each app that shows code

# SYNOPSIS

*coded*

# DESCRIPTION

coded gives an app that shows code a process that reads the text: which word is
a key, a comment or a number, what can be folded, and which bracket belongs to
which (ADR 1358). An app cannot start a process that holds less than itself, so
it asks coded.

An app connects to _/system/live/coded/socket_ and writes the byte *?*. coded
makes a pair of sockets, starts *code-parser*(8) with one end and answers with
the byte *+* and the other end beside it (SCM_RIGHTS). From there on the two
talk alone. No text ever comes to coded, and it does not hear what is said of
one.

The answer *-* means that the app gets no parser now. A program is given at most
4 a minute, and one person's programs 60 a minute and 32 at a time. So a text
that ends each parser that reads it costs no more than that.

One program has at most 4 connections at a time, and one person's programs 64.
coded closes one that is more.

An app keeps the connection for as long as it wants the parser. When it closes,
because the app ended or needs none any more, coded ends the parser. An app
whose parser ended can ask again on the same connection.

An app that needs its parser no more keeps it for 20 seconds. So a person who
brings many files together one after the other has one parser for all of them,
and does not come to the 4 a minute.

Apps built with DukUI do all of this through the crate *dukui-code*, and show the
text without colors where there is no parser.

# THE SERVICE

*spark*(8) holds the socket and starts coded at the first connection. With
nobody connected, coded ends after a minute. When it is told to end, the parsers
end with it, and the apps ask for new ones. While apps are connected it waits
without waking up.

It runs with a capability to its own resource domain and none to anybody's files
or to the network. Each parser runs in a domain below it, *parser-*_n_, with a
limit of 1.5 GiB of memory, and is stopped as an app is when the computer's
memory runs out (*radix-resource-domain*(2)).

# FILES

_/system/live/coded/socket_
	Where an app asks. Anyone may connect, and the sandbox of every app has
	it.

_/system/settings/spark/services/coded.toml_
	The service's file. *service coded disable* turns the colors off for
	every app.

# EXIT STATUS

0 after a minute with nobody connected, 1 when it was started without its
socket or cannot go on, with the reason in the log, and 2 for arguments.

# SEE ALSO

*code-parser*(8), *service*(8), *service.toml*(5), *spark*(8)
