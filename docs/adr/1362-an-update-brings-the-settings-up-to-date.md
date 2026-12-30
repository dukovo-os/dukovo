<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1362. An update brings the settings up to date, and keeps the edits

- Status: Accepted
- Date: 2026-12-28

## Context

Spark copies each default setting that `/system/settings` lacks into it,
and never touches one that is there. A machine that updates so keeps the
service files of the release it was installed from. ADR 0454 asks that
each release read the older formats, and they are read, but a service file
is more than a format: it says what a service may do. A service of a new
release that needs one more right does not get it, and fails in the place
where it uses it. On a machine installed from an older release, *authd*
could no longer start a session after the update, and nobody could sign
in.

The rule must hold for a release that knows nothing of it, since the
machines are out there: the older release stages the update, and the new
one can count on nothing but its own slot and what the older one left.

Three ways were weighed:

- **Read the release's file from the slot, and only edits from the
  settings,** as an override. It is the cleanest in the end, but every
  tool and every page that names `/system/settings/spark/services` means
  the whole file, and an administrator's file of today would have to
  become an override all the same.
- **Ask the administrator at the update.** The question comes from the
  older release, which does not know of it, and on a machine that updates
  by itself nobody is there.
- **Compare three texts and take what each side changed.** Taken.

## Decision

- **The first start of a release brings the settings up to date,** in
  Spark, before any service starts and after the missing ones are copied
  in. `/system/resources/default-settings.sum`, a checksum of the default
  settings, tells one release's from another's. A start in Rescue, or from
  a system that is not in a slot, leaves them alone.
- **A file nobody edited becomes the release's own.** It is one if it is
  what the last release shipped. From now on that is recorded in
  `/system/settings/spark/shipped`, and the record alone says what a file
  began as: an older release's text could pass a right taken away since for
  one that was never there. For a machine from before the record,
  the slot carries what each earlier release shipped, where it differs, in
  `/system/resources/earlier-settings`, and an edited file began as the one
  whose whole text, comments too, is nearest to it. `ob earlier-settings` makes those
  files from the tags of 0.15.0 to 1.0.0-alpha.1, and CI fails when one's are
  missing. 1.0.0-alpha.2 and every release after it keep the record, so they
  add none.
- **An edited service file is merged, key by key.** What the administrator
  changed stays: a value, a right taken away, a right added. Every other
  key says what the new release says. Lists of rights and of services are
  merged as sets. An override file (ADR 0386) is merged the same way.
  A right in the outcome is one that the new release ships for this
  service or one that the administrator's file had: the merge adds none of
  its own. A file that names another program, account or container is the
  administrator's own service, and is left whole. The outcome is read back
  with the checks of any service file before it is written; if it does not
  pass, the release's own file is taken, since the services must run, on or
  off as it was.
- **Any other edited setting stays as it is.** Its service reads the older
  format (ADR 0454).
- **The administrator is told.** Each edited file that the update touched
  or that differs is named at the next sign-in, on the screens, and in an
  alert once the update has proved itself. Beside the file, `NAME.before`
  is what it was and `NAME.default` is the release's.
- **A power cut does no harm.** Each file is replaced whole, a step that
  ran is recognized when it runs again, and the checksum is recorded last,
  after the disk has it all.
- **The way back.** A fallback takes the snapshot of the settings, the
  record with them (ADR 0454). A rollback by hand to a release without
  this mechanism puts back the service files that the update made and that
  nobody has edited since, from that snapshot; an edit made since is merged
  the other way. A later update then starts from the older release's files
  again. Until the restart, a service that starts again goes by those files
  too, so the command says to restart soon.

## Consequences

- A release may give a service of its own a new right, and machines get it
  with the update. ADR 0454's rule stays for what a service writes.
- A right that a release takes from a service is taken on every machine,
  unless the administrator had added it.
- Starting the older version once from the boot menu runs it with the new
  release's service files, so a service that is new to it, or that needs
  more than it gives, does not run in that start: with 1.0.0-alpha.1,
  *inputd* and *tune-battery*. Older versions run the last good copy of a file
  they cannot read; those copies have a new place,
  `/system/state/spark/last-good`, so that neither version reads the
  other's.
- The files of earlier releases take a few hundred KiB of the slot, and a
  release that can no longer be updated from can be left out.
- Unit tests stop the work at every single write, forward and back. The
  boot tests `update-from-VERSION` update from each release with one
  service file edited and one not.
