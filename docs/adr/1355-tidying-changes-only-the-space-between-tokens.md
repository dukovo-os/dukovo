<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1355. Tidying changes only the space between tokens

- Status: Accepted
- Date: 2026-12-27

## Context

Most tools tidy JSON by reading it into values and writing the values out. `1.0`
becomes `1`, a number of twenty digits becomes another number, comments go, and
keys change their order.

## Decision

- **Tidy up goes over the tokens** and changes the spaces and line breaks between them. No
  token is written anew, so numbers, escapes, comments and the order stay.
- **A text with a mistake is not tidied.** The editor says where the mistake is.
- **It works on JSON and TOML.** In YAML space has a meaning, and there is no Tidy up.
- **It is one step of undo**, and works on the selection too.
- **A test compares the tokens** before and after, for texts that were made at random.

## Consequences

- It never sorts keys and never changes quotes. That would be another command.
