<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1173. Golden images take the screen's color filters from the window server's own matrices

- Status: Accepted
- Date: 2026-12-20

## Context

A color filter changes every color a person sees on the screen
(ADR 0887), so an app's window must stay readable through each of
them: text on its ground, a disabled control beside an enabled one, a
focus ring on a button. DukUI's golden images take a window in each of
its looks (section 23.3 of the design) and could not take it through a
filter, because the matrices were windowd's own.

A golden image is compared byte for byte, so the filtered picture must
be made with the matrices the screen uses, in the same whole numbers
(ADR 0887), and not with ones that are close.

## Decision

- **The matrices live in the crate `screen-colors`,** where the tint
  is too (ADR 1171), and windowd, its tests and DukUI's headless test
  platform all depend on that one copy. A change to a filter is then a
  change to every golden image through it, which a review sees.
- **Four filters are taken:** grayscale, red-green, red-green-weak-red
  and blue-yellow, as `Variants::COLOR_FILTERS`, each at strength 100
  and in the default look: dark, 100 percent text, left to right. The
  images are named `<name>-grayscale`, `<name>-red-green`,
  `<name>-red-green-weak-red` and `<name>-blue-yellow`.
- **The filter is applied after drawing,** to the picture the renderer
  made, as windowd applies it to the rectangles it just drew, and
  after the crop of an element, so that the draws on one thread and on
  two compare the same way. The window is drawn as for the default
  variant. The picture's colors are premultiplied by alpha, so they
  are filtered as a pointer's picture is, with `Filter::rgba`.

## Alternatives

- **A copy of the matrices in DukUI.** It needs no new dependency, and
  it lets the two copies differ without any test failing, so a golden
  image would show a filter the screen does not have.
- **Every strength.** Each filter at 0, 25, 50, 75 and 100 makes
  twenty images of a window for what strength 100 shows already:
  strength only scales what the matrix adds, and a test of the matrices
  holds that. The images take the strongest, where a failure of
  contrast shows first.
- **The inverted filters.** A person chooses them for contrast, which
  DukUI's high-contrast scheme already covers and its images already
  take; an inverted window is not a look an app designs for.

## Consequences

- `Variants::COLOR_FILTERS` adds four images to a test that takes it,
  and `Variants::ALL` is still the twelve of the schemes, text sizes
  and directions.
- DukUI's `testing` feature depends on `screen-colors`, which has no
  dependencies of its own.
- Whoever changes a matrix writes the golden images again with
  `DUKUI_BLESS=1`.
