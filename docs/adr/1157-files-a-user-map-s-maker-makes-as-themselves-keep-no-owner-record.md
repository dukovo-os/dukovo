<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1157. Files a user map's maker makes as themselves keep no owner record

- Status: Accepted; amends [0632](0632-a-user-map-shows-a-container-s-owners-and-modes-from-the-records-its-files-keep.md)
- Date: 2026-12-21

## Context

A node made through a capability with a user map gets an owner record, and
its real mode is forced to 0600 or 0700 (ADR 0632), so that the person can
always read and write what a container made. Under Podman's keep-id
(ADR 1153) the person runs inside as their own id and writes into their own
home folder. A file they made from a devbox would then be 0600 outside,
whatever their umask, and carry a record, so that the same file made
outside and inside would differ to every program outside.

## Decision

- **The maker standing as themselves.** A caller through a mapped
  capability is the map's maker standing as themselves when its
  file-system user and group are the inside ids the map gives the maker's
  real user and group, that user is not 0, and it acts from no map below
  the capability's.
- **What it makes keeps no record** and gets the mode asked for, after the
  umask, with default access lists and set-group-ID folders as outside. A
  file with no record already shows as the maker inside.
- **Its chmod of a node with no record sets the real mode,** and the
  access list's entries follow it, as a chmod outside does.
- **A chown still writes a record,** as does everything another inside id
  makes, the container's root among them.

## Consequences

- A file a person makes in their home folder from a devbox is the same file
  outside as one made outside.
- A rootless container in its default map is unchanged: the maker there is
  the container's root, whose files are the container's and keep their
  records.
- A file the maker made as themselves has its real mode, which may give
  others no access, or only read: a container's other users see it by that
  mode.
