<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1035. Dates and times are instants, days and times of day in the person's zone, and a view that reads the day is built again when it changes

- Status: Accepted; built in part: `dukui::time`, `system::today()`, `system::now()`, `cx.today()` and `cx.now()` in `run`, the tests' clock, zone and hour cycle (Phase 23a, 3b), and the notices of a new day, a set clock and another zone (5b); the queries that follow the day belong to 6e, and each language's own types to Part C of the design
- Date: 2026-12-20

## Context

A reminder at 9:00, a due date, a calendar's today and a "3 minutes ago"
mean different things stored and shown. An instant is the same everywhere;
a day and a time of day are what a wall shows in a place. An app that
stores a day as an instant shows the wrong day after the person flies, and
one that keeps its own `today` shows yesterday after midnight. Tests that
read the machine's clock fail on the night the clocks change.

## Decision

- **Three kinds of value.** `DateTime` is an instant, a count of
  nanoseconds. `Date` is a day of the ISO calendar and `Time` a time of
  day. `date_in(zone)` and `time_in(zone)` read an instant in a zone, and
  `date()` and `time()` read it in the person's. All of them are `Copy`,
  `Ord` and `Hash`, are written as ISO 8601 by `Display` and `FromStr`,
  serialize as those strings in JSON and TOML and as counts in the value
  encoding (ADR 1023), and are `CommandArg`s. An instant is
  parsed only with an offset, since a time without one names no instant.
  The zone arithmetic is `jiff`'s, and nothing of it appears in the API.
- **A time a clock change skips moves forward, a repeated one is taken at
  its first.** `date.at(time)` gives the instant at which the person's
  clock shows that time on that day: 2:30 on the night the clocks go
  forward is 3:30, and a time that happens twice is the earlier.
- **A view reads the day from `system::today()`.** The runtime notes the
  instant each batch began and whether the local day or a setting (the
  zone, the hour cycle, the first day of the week, the measurement system,
  the temperature unit) differs from the batch before's; when it does,
  every view is built again. A view that reads `system::now()` is rebuilt
  at the same moments and not as the clock moves; a clock that ticks uses
  an `every` subscription. So an app keeps no `today` of its own.
- **The day changes at the instant.** The app's loop sleeps no later than
  the next midnight while a view reads the day, and it waits on an alarm
  of the wall clock that rings early when the clock is set, and on the
  link that names the zone. A model hears `SystemEvent::DayChanged` and
  `ClockChanged`.
- **`run` reads the same.** `cx.today()` and `cx.now()` give the instant
  and the day the batch began, the same as the views read.
- **The person's settings have defaults until the platform reports
  them.** The hour cycle is H23, the first day Monday, the system metric,
  the temperature Celsius, and the zone the one `/system/settings/localtime`
  links to, else UTC, read from `/system/resources/zoneinfo`.
- **Tests set the time.** `set_now`, `set_zone` and `set_hour_cycle` give
  a test one clock, so a clock, a calendar or a list that moves at
  midnight gives the same result on every machine, and advancing across
  midnight rebuilds the views that read the date.

## Alternatives

- **A date type that holds a zone.** Every comparison and every stored
  value would need the zone to mean anything.
- **A system event for the day and the clock.** Each model would keep a
  `today` and handle the event, and a model that forgot it would show
  yesterday. The runtime already starts every batch, so a check there
  costs two comparisons.
- **Reading the clock where it is needed.** A view that called the clock
  itself could not be tested or replayed.

## Consequences

- A view built from `system::today()` follows midnight and a change of
  zone with no timer of the app's.
- An app that slept past midnight hears of the new day once, as it wakes,
  and of none of the days between.
- Plural rules are Fluent's; the formatters of ADR 1026 show a `Date` and
  a `Time` in the person's language and hour cycle.
