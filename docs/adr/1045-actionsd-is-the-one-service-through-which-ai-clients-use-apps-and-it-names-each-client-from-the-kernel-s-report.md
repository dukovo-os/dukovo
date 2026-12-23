<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1045. actionsd is the one service through which AI clients use apps, and it names each client from the kernel's report

- Status: Accepted; built in part: the list of the system's own client
  programs comes with the first such program
- Date: 2026-12-22

## Context

Apps say what they can do in the _actions_ of their manifests (ADR 1044).
AI clients speak the Model Context Protocol. Were each app a server of its
own, each would have to ask the person, name the client, keep a log and
hold the pace, and a client would be only as limited as the weakest app.

A client also says who it is, in words of its own choosing. A card that
repeated them would let any program pose as one the person trusts.

## Decision

- **One service for each screen session**, actionsd, speaks MCP to
  clients and *dukui-actions-protocol* to apps, and holds every rule.
  windowd starts it when a client first connects, or an app that holds a
  client's work asks for it (ADR 1048).
- **One program connects.** Clients run *actions*, which passes bytes
  between its standard streams and the socket. actionsd takes a
  connection only from that file of the sealed image. The first line says
  what the connection is for: *mcp*, *plugin* _NAME_, *call*, *typed*
  _PROCESS_ (nukesh, vouching for a line) or *manage* (the person's own
  requests).
- **A client is named from the kernel's report** of the connection (ADR
  1097): the processes above *actions* as they stood when it connected.
  Nothing the client says names it.
- **A process is trusted for who started it, never for the file it
  runs.** A name that lasts has no program of the person's between it and
  the system: an app that authd started (ADR 1098), running a program its
  manifest declares a client, or a line the person typed in a shell that a
  terminal of the system's started, with the Enter to back it. Every other
  client is one process, shown under the app or terminal it came from.
- **The terminal's own command is the person**, for *manage* alone: the
  window of the actions log runs *actions* with no shell and no typed line.
- **A prompt for an administrator's password says who had the app ask.**
  The prompt of a screen session is sessiond's (ADR 1123). The window
  server asks actionsd with the event *who_asks*, and actionsd answers
  which client had this app ask, if one did.
- **A client outside the desktop's login session** is refused until the
  person turns such clients on, on a card.
- **What outlasts the service is in the person's store**: grants, kept
  noes, the log, and the marks on what clients changed, which are kept
  across restarts so that what the person refused stays refused. A client's
  marks in an app end when the person takes that app back from it, and the
  app is told so.
- **The system's commands that an administrator can also set** are a list
  in the sealed image, _/system/resources/actions/managed_, which actionsd
  reads as it starts.
- **The service is plain state.** It reads no clock and waits on nothing
  but in its one loop, so a test plays the desktop, the apps, the clients
  and the clock.

## Alternatives

- **A server in each app.** Every app would repeat the rules, and one
  that got them wrong would be the way in.
- **Tokens that a client keeps.** A token in a file is for whoever reads
  the file, which every program of the person's can.
- **Trusting a program by its path or signature.** Whoever starts a
  program chooses its environment and may write its memory.

## Consequences

- A client that the system did not start is asked about again for each
  process, so a script asks more often than an app does.
- A program in a multiplexer has nothing the system started above it, and
  is refused.
- A desktop that *desktop*(1) starts has no actionsd.
