sign-in-window(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

sign-in-window - sign in with an account elsewhere, for an app that asks

# SYNOPSIS

*sign-in-window* dukovo://sign-in/_number_

# DESCRIPTION

An app that works with an account of yours at another company, such as a
calendar or a photo service, does not ask for that password itself. It asks
the system, and this window opens over the app's. It says which app asks and
whose page it is, shows the page, and closes when you are done.

The app gets the address at which the page sends you back to it, which
tells it that you signed in. It does not see the page, what you type or the
cookies. Closing the window, or the app, signs you in nowhere.

You do not start this program yourself. docd(8) keeps the _number_ of each
sign-in and has the desktop start the window. An app has one such window at a
time.

The name of the site is the one that the connection was checked for, and is
always shown whole. Read it before you type a password. A page that is not
at an _https_ address, or whose certificate does not hold, is not shown, and
there is no way around that. A site may send you on to another to sign in; the
name in the window changes with it.

Next to the name are the buttons Back and Refresh, and one that copies the
address. The address cannot be typed.

The window is left out of screenshots, recordings and previews, and AI
clients can neither see nor use it.

# WHAT SITES KEEP

The sites' cookies are in a store of this window's own, which all apps' sign-ins
share, so a site that knows you from one app knows you for the next. No app
can read it. An app can ask for a window that knows nobody and keeps nothing,
to sign in with another account.

The pages run in the web engine _org.dukovo.web-engine_, in a sandbox that
holds this store and the network, and none of your files.

# FILES

_~/.local/share/sign-in/web_
	What the sites keep. Delete the folder while no such window is open to
	be signed out of all of them.

# EXIT STATUS

*0*
	The window was closed, however the sign-in went.

*1*
	There is no desktop to open a window on.

*2*
	It was started without the address of a sign-in.

# SEE ALSO

*bundle*(1), *desktop*(1), *docd*(8), *launchers*(5)
