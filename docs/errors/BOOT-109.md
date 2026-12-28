<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# BOOT-109: Nobody can sign in

As the system starts, authd, the service that signs people in, starts a session that belongs to nobody and ends at once, to see whether a person could sign in. It could not be started after a few tries, or authd did not say in time, or the health check could not see what authd said, because the service file of sysupdate lacks /system/live/authd in `files.read`. During an update's try, the update fails and the computer goes back to the version before it.

## What to do

1. Read what the message says after the colon: it names the step that failed and why.
2. Run `service check authd`. It says what is wrong with authd's service file, and which settings differ from the ones the system ships if the file was edited.
3. If the file was edited, compare it with /system/resources/default-settings/spark/services/authd.toml. A permission that is missing there keeps sessions from starting.
4. Run `service authd logs` to see what authd wrote.
5. If an update caused it, the computer is back on the version before it, and the update is not installed again by itself. Wait for the next release, or report it with the log.

## See also

sysupdate(8), authd(8), service.toml(5), service(8), changes(1).
