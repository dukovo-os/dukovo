<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1150. The web console's Containers page changes a person's own containers in their resource domain, and the machine's as an administrator

- Status: Accepted
- Date: 2026-12-22

## Context

Phase 18 ends when Podman runs containers from the web console. The
`containers` command (ADR 1156) already does what a page needs: each read
prints one JSON value, each change says whether it changed something, and a
failure carries an error ID. A machine's containers are each person's own,
the machine's, which are root's, and those of the container services.

The console's actions (ADR 0515) run in one of two places. A read, and a
change to a person's own account or files, runs in the person's worker (ADR
0514). Anything else runs through authd as an administrator. Neither fits a
person's own containers. A container is a domain below the one its starter
holds (ADR 0635), and a person's programs run in the person's domain,
`people/NAME` (ADR 0630), which their worker runs in and does not hold, so
it cannot start one. Going through `console-elevate` would start the
container as root, in root's store, and only for an administrator.

What a person does with containers also differs from what the console has
shown so far. A command and its output may hold what is that person's
alone, such as a value of a container's environment, while every signed-in
person reads the tasks and the journal (ADR 0516). And the page shows
figures and a log that change all the time, which a read on a timer would
turn into a command, and for root's containers an audit line, every few
seconds.

## Decision

- **Two owners, two areas.** The page's actions come twice: `containers.VERB`
  for the person's own, under `/api/1/containers/mine`, in the area
  `containers`, and `containers-machine.VERB` for the machine's, under
  `/api/1/containers/machine`, in the area `containers-machine`. Every verb
  has the same arguments for both. An area is a token's scope, so a token may
  have one without the other.
- **A person's own changes run in their session** (`in-session`). authd runs
  the command as the person, in their resource domain, which the command
  holds with the read and write rights, as a shell of theirs does (ADR
  0630), by a new request, `console run`. Any signed-in person may, with no
  unlock: these are the person's own programs, which they
  start and stop at a terminal with no password. A token needs the scope
  `containers`. The command is found as an elevated one is, never by the
  person's `PATH`, and is never a shell; authd audits it. An AI client's
  token or pass is refused (ADM-144). It is the only way the console starts a
  person's programs, and only changes run so: a read of a person's own runs
  in their worker. While the person's password must be changed first (ADR
  1115), authd refuses the command (ACC-115), as it does an SSH command with
  no terminal: a session from before the mark, and a token, would otherwise
  go on starting programs with an account whose password may be known to
  someone else.
- **The machine's run as an administrator,** reads and changes alike,
  through `console-elevate` (ADRs 0514 and 0518): for an administrator's
  unlocked session (ADM-106 when it is locked, ADM-122 for anyone else), or
  a token of an administrator's whose scopes name `containers-machine` in
  full. The command runs in the asker's domain (ADR 0946), and `containers`
  records who asked, so that Hull holds the container's folders to the rule
  (ADR 1156) as for one made at a terminal.
- **Long changes are tasks** (ADR 0516), and a task may now run in a session
  as well as as an administrator: a pull, a run that pulls first, a
  checkpoint and a restore take minutes. A person has at most 8 commands of
  their own running at once and 16 tasks waiting, apart from the 32 places
  of the administrators' commands, so that neither holds up the other.
- **Everyone's own commands have 24 places together.** authd is one process
  that holds a connection for each command that runs, and signs everyone in:
  with 8 for each person and no bound for all, a few people could take every
  connection it has. It refuses a twenty-fifth, and admind asks for none: a
  task waits, and a short change is ADM-105. A free place goes to the task
  that has waited longest among those whose person has fewer than 8 running,
  so that no one's keep another person's from ever starting.
- **Who reads what was done.** A task and a journal row of a change run in a
  session, and of a change to a container, are shown to the person who asked
  and to administrators, and to their tokens, and to no one else: not in a
  list or an event, and not by the refusal to stop it or put it back, which
  is that of one that is not there. The rest of
  the journal stays everyone's to read. Each row keeps the number of the
  account that asked and whether its action was such a one. The number is
  the account's for good, where a name can go to another person, by a rename
  or a new account. These rows are kept apart from everyone's, the newest
  1,000 of each account, and an account keeps the last 200 of its tasks to
  end: anyone may add to them, as often as they like, and would otherwise
  fill the store and push out what administrators did.
- **AI clients are offered no change that runs in a session** (ADR 0690): an
  approved change runs as the administrator who approved it, and would act on
  that administrator's containers. They ask for the machine's changes as for
  any other, and the request shows the command, with the folders or the file
  it names. A `run` takes a secret field, so no client is offered it, nor the
  read of the environment's values, which answers with secrets.
- **`changed` is the command's own answer.** `containers` decides it from the
  state read before and after its change, so these actions have no probe, for
  a task too. A check (`?check=true`) cannot tell without running the change,
  and answers `"changed": null`. What the command printed is in the answer
  too, as `answer`, since it may say more than that something changed, such
  as what a new service may do; the Ansible task shown for such an action
  takes its `changed` from the same value.
- **Follows, not polling.** `GET /api/1/containers/follow` (server-sent
  events) is one `containers follow` for as long as the page follows: authd
  writes the command from fields it checks (the owner, a name, whether to
  give figures, the log and how many of its old lines), and admind sends it
  none, as for the log's follow (ADR 0518). The person's own runs as them;
  the machine's as root for an unlocked administrator, with one audit line,
  and ends at the lock. A session may hold one follow of the log, one of its
  own containers and one of the machine's, and another of a kind ends the
  older. admind runs 16 follows at once (ADM-134). Past 100 lines a second
  it sends a count in place of the lines, but the old lines a page asks for
  are all sent: they are bounded by their number, and come at the pace at
  which the page takes them.
- **Secrets are one text field,** `secrets`, a JSON object of names and
  values whose names are the spec's `secret_names`. It is write-only, is
  turned into the `NAME\0VALUE\0` pairs that `containers run` reads on its
  input, and is never shown or kept.
- **The environment's values are a read of their own, and it is a `POST`,**
  since its answer may hold secrets: the page asks for them when the person
  asks to see them.
- **No Podman API socket is opened for the page.** Every read and change is a
  `containers` command, as for the rest of the console.

## Consequences

- A button, a `curl` line, an Ansible task and a command typed at a terminal
  run the same `containers` command (ADR 0515), and a person's containers
  made from the page are in their own store, limited and counted in their
  own domain.
- A locked session can start and stop the person's own containers, as it can
  open their own terminal. A session that someone else holds can do what a
  terminal of that person's can.
- Seeing the machine's containers takes an unlock, and each command for them
  is a line of the audit log. A page holds one follow per owner it shows, so
  a visit is one command each, not one every few seconds.
- The tasks and the journal are not the same for everyone: a person who is
  not an administrator does not see another person's rows of these actions.
- A person who has not allowed Podman to run with their access at the
  machine's own console gets CTR-102 from the page (ADR 1156): the question
  cannot be asked in a browser.
- Changes to a container service are Spark's (ADR 1152): the page shows it
  with the services and uses the services' actions, which gain what a
  container service needs: its container, planning, making and removing one,
  and a check of its image for known flaws. The plan is a read, so that a
  page can ask for it as a form is filled in and leave nothing in the
  journal.
- A read of an image's known flaws uses the advisories the machine keeps,
  whatever their age, and says when they were fetched. Only the check, which
  is a task, fetches them: they may be 1 GB, and a read may not wait for that.

## Alternatives considered

- **Podman's API socket, and a page that speaks to it.** The socket is all
  that a person's Podman can do, with nothing between a request and it: no
  error IDs, no `changed`, no command to show, no line per change. The page
  would be a second way to run containers, beside the commands.
- **The person's worker starts the containers.** The worker holds no domain
  to divide, so the containers would not be counted or limited, and giving
  every worker one to start a few programs widens what a fault in a worker
  reaches.
- **A person's own changes through `console-elevate`, with the account
  dropped again.** authd would start the command as root and give up root's
  rights on the way, where it can start it as the person from the start.
- **An unlock for a person's own changes.** An unlock proves again who the
  person is before a change to the machine; these change nothing but what the
  person's own terminal changes without one, and someone who is not an
  administrator has no unlock.
- **One area with the owner as an argument.** A token for a script that
  restarts a person's own containers would then also restart root's.
- **A read every few seconds in place of a follow.** For the machine's
  containers each read is an elevated command and an audit line, and what
  happens between two reads is lost.
