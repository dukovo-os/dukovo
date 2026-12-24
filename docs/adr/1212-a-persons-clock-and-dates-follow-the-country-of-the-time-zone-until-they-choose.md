<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1212. A person's clock and dates follow the country of the time zone until they choose

- Status: Accepted
- Date: 2026-12-23

## Context

Whether a clock reads 9:41 PM or 21:41, whether a week begins on Sunday or
Monday and whether 9/12 is in September or December are habits of a country
more than of a language. The window server tells every program the person's
languages, the locale of their formats and their units (dukovo-look(7)), and
DukUI has the settings its clocks and calendars read. Nothing filled them: a
sign-in has the C locale, which names no country, so every clock had 24 hours
and every week began on Monday.

The machine is asked one thing at its installation that says where it is: its
time zone.

## Decision

- **The country is the time zone's.** `/system/settings/localtime` names the
  zone and `zone1970.tab` of the time zone database its countries, the first
  of which has the zone's largest city. A name that table does not have is
  looked for in `zone.tab`, which has each country's own names, and an old
  name counts as the one it leads to.
- **A computer on UTC has the formats of ISO 8601:** 24 hours, the week from
  Monday, and 2026-12-09.
- **The person's choices go before it,** each by itself: `region` in
  windowd.json(5) with `formats`, a locale, `hours`, `date` and `first_day`. A
  locale that they, or the sign-in's environment, name brings its own
  country's habits and its own dates.
- **The habits are the Unicode CLDR's,** in short lists in the crate
  `settings-file` of the countries that differ from the most: the hours, the
  first day, and the order of a date in digits in the official language most
  of the country speaks. ICU's own data has them by locale, in tables of a
  size the window server has no other use for.
- **The look protocol carries them in the tag it has,** as the extensions
  Unicode defines for a locale: `en-US-u-hc-h12-fw-sun`. No event is added, and
  a program that reads tags has them from its own library. Unicode has no
  extension for the order of a date, so an order that is not the locale's own
  follows for private use: `-x-mdy`, `-x-dmy` or `-x-ymd`.
- **DukUI reads the tag** into `system::time_settings()` and draws every view
  again when it changes. A sandboxed app has it as any other, since it comes
  by the window server's connection. A date in digits takes the person's order;
  one with the month's name keeps that of its language, in which no other
  reads right.
- **The window server watches the link** beside its settings files (ADR 1207),
  says when the zone changed, and tells the formats of the new country. DukUI
  watches the same link for the zone itself, which the protocol does not
  carry.

## Alternatives

- **Asking the person.** The installer's and the first sign-in's questions are
  few on purpose, and a person who is shown a clock they do not expect has one
  switch to set it.
- **The language's most likely country.** English would mean the United States
  for everyone who reads English, and most people read a computer in a language
  whose country they are not in.
- **A new event for each habit.** A second version of the protocol for what the
  tag can hold.
- **The keyboard's layout.** Many people outside the United States type on its
  layout.

## Consequences

- A zone that several countries share gives the habits of the largest city's.
  Where the installer lists the zones of `zone1970.tab` alone, a machine in
  Sweden is in Europe/Berlin and has Germany's order of dates until its zone is
  set to Europe/Stockholm or the person chooses.
- A machine in one country whose person is used to another's clock changes
  once, by one key.
- A program on the C library alone keeps the zone it read first
  (timedatectl(1)). The hours of the screen tint and of a theme that goes by
  the time of day, which the window server works out from the zone's own file,
  follow a new zone at once.
- The lists are of CLDR 49 and change with a country's habits, seldom. A test
  holds that they exclude each other.
