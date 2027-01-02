# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### Why a server could not be asked or gave nothing, as apps show it. { $host }
### is the name of a server, such as "api.example.org".

web-client-no-network = This computer has no network.
web-client-name-not-found = There is no server called { $host }.
web-client-not-reached = { $host } cannot be reached.
web-client-too-slow = { $host } takes too long to answer.
web-client-broken-off = The connection to { $host } broke off.
web-client-busy = { $host } takes no more requests for now.
# { $time } is a length of time, such as "5 minutes".
web-client-busy-until = { $host } takes no more requests for now. Try again in { $time }.

## The server could not prove that it is who it says. Nothing was sent to it.

web-client-other-name = { $host } could not prove that it is { $host }: its certificate is for another name. Nothing was sent.
web-client-expired = { $host } could not prove who it is: its certificate is out of date. Nothing was sent.
web-client-not-yet = { $host } could not prove who it is: its certificate is not valid yet. Check this computer's date. Nothing was sent.
web-client-not-trusted = { $host } could not prove who it is: nobody that this computer trusts vouches for it. Nothing was sent.

## The server says no. { $status } is HTTP's number for why, such as 422.

web-client-refused = { $host } did not take the request (error { NUMBER($status, useGrouping: "false") }).
web-client-refused-sign-in = { $host } wants you to sign in again.
web-client-refused-right = { $host } does not let you do that.
web-client-refused-gone = { $host } has nothing at this address.
web-client-refused-trouble = { $host } has trouble of its own (error { NUMBER($status, useGrouping: "false") }). Try again later.
# { $why } is one of the sentences above, and { $says } what the server says
# about it, in its own language.
web-client-refused-says = { $why } It says: “{ $says }”

# { $most } is a size, such as "32 MB".
web-client-too-large = The answer of { $host } is larger than { $most }.
web-client-unreadable = The answer of { $host } cannot be read.
web-client-sent-on = { $host } sends the request on to an address that it may not go to.
web-client-in-the-clear = { $host } can only be talked to in a way that others can read along.
web-client-bad-address = This is not an address of a server.
web-client-unsendable = The request has something in it that cannot be sent.

## Signing in with a code.

web-client-sign-in-refused = The sign-in was refused in the browser.
web-client-sign-in-ran-out = The code ran out before it was entered. Get another one.
web-client-sign-in-over = The sign-in is no longer valid. Sign in again.
web-client-sign-in-unclear = The server's answer to the sign-in cannot be understood.
