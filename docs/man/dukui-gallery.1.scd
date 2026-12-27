dukui-gallery(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-gallery - see every widget of DukUI in its states

# SYNOPSIS

*dukui-gallery* [*--page* _name_]++
*dukui-gallery* *--pages*

# DESCRIPTION

*dukui-gallery* opens a window with a sidebar of pages and the chosen page
beside it. The pages show the widgets and containers of DukUI at rest,
turned on or filled, and unavailable. The controls work, and a page keeps
what was done on it while another page shows.

*Code* under a control shows the code that makes it, which is the code that
runs. The field above the pages finds controls by the words of their captions
or by their names in code, such as *range_slider*, and shows those alone.

*dukovo gallery* opens the same pages on a computer without Dukovo.

The app has no switches of its own. Press Ctrl+Shift+I for the inspector,
whose Switches panel changes the scheme, text size, direction and motion.

# OPTIONS

*--page* _name_
	Open at the page _name_.

*--pages*
	Print the names of the pages, one a line, and exit.

# EXIT STATUS

0 when the window closes or the names are printed, 1 when the app cannot
start or go on, and 2 when _name_ is no page's name.

# SEE ALSO

*dukovo*(1), *dukui*(1), *dukui*(7)
