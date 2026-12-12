<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI behavior changes

This page is generated from the switches in `gates.rs`; do not edit it by
hand. Each row is a change in what an existing app shows or does, such as a
default, a layout rule, a key's meaning in a widget, or the order in which
something happens. Apps built against an older DukUI keep the old behavior
until they are built again, and a test shows it with
`set_built_against("<version>")`.

Not gated: a fix that makes DukUI do what the design says it does, a
security fix, an accessibility fix, and the system's look, which the
theme's tokens carry. Each still gets a line in the change log.

| Version | Change | Seen by | How to test it | Why |
| --- | --- | --- | --- | --- |
