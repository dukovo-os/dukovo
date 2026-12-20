<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1034. Text input comes through text-input-v3, and a composition is shown in place and never held in the text

- Status: Accepted; built in part: the editing core, the fields and editors, dead keys, composition in DukUI and windowd's side of `text-input-v3` with the test input method (Phase 23a, 3b); an input method of the person's own and the on-screen keyboard wait for Phases 27 and 43, and the spell service for Phase 28
- Date: 2026-12-20

## Context

A person types Chinese, Japanese or Korean through an input method, an
accent through a dead key, a name through a password manager, and an
emoji through a picker. In each case the text that reaches a field is not
the key's own character: it is a composition that may change or go away,
a commit that replaces it, or a request to delete text around the caret.
A field that took only key presses would serve none of them, and a field
that kept a composition in its text would put half-typed characters into
undo steps, into the app's model and into what a script reads.

The editing core must also be one piece of code for every text control,
since the cursor's movement through Arabic, Hebrew, Thai, Devanagari and
emoji, the undo runs and the reader's account of an edit are the same in a
one-line field and in a 10 MB document.

## Decision

- **Text input is `zwp_text_input_v3`.** An app tells the window server
  which control takes text and what is around the caret
  (`TextInputState`: the text around the caret, the selection, what the
  field holds, capitalization, correction, the Enter key's label and the
  caret's rectangle), and the input method answers with a preedit, a
  commit and a deletion around the caret. A window hands the state over
  after each turn that changed it and takes it back when no text control
  has the focus. windowd is the input method's side of the protocol and
  sends text only to the program whose window has the keyboard; no
  program of the person's is an input method. Smithay's own text-input
  module serves an input method client only, so windowd writes the
  protocol's server side itself, as it does for the clipboard.
- **A composition is shown in place and is never in the text.** The
  control lays out the paragraph with the composition spliced in at the
  caret and underlines it. The app's value holds nothing of it until a
  commit replaces it, so a composition is not in a command, an undo step or
  the model. When the focus leaves the control the composition is dropped,
  not committed: what the person had not confirmed does not become text.
- **One editing core.** `dukui_text::edit` owns the selections, the
  movement and the changes. A control hands it the person's intent (a
  key's text, a commit, a composition, a deletion, a paste, a move, a
  click) and the text through a `Source` read a paragraph at a time, and
  gets back the changes, each with its kind and whether it begins a step
  of undo. Offsets are bytes of the source on grapheme cluster
  boundaries; words and line breaks are ICU4X's, with its dictionary and
  model segmenters for Thai, Lao, Khmer, Burmese, Chinese and Japanese.
  Left and Right move visually in mixed text unless the person chose
  logical movement.
- **Dead keys are composed in DukUI.** The host shows a dead key's accent
  at the caret as a composition and commits it with the next letter, or
  both characters when they do not compose, using the `keymap` crate's
  `compose` that windowd's consoles use. Escape and Backspace take the
  accent back, and any other key that types nothing takes it back and
  goes on.
- **Undo runs end where the person would expect.** Typing merges into one
  step until the cursor or the selection is moved, the kind of change
  differs, a line break is typed, or a word ends after a pause of half a
  second; a paste, cut, drop, format change, replace and completion are
  each a step. The runtime's own pause of a second still ends a run. A
  step is named from its kind ("Undo Typing", "Undo Paste"), since an
  editor's command has no label of its own. An input method's commit
  continues a run of typing.
- **Editors send edits.** A `text_editor` shows a `TextDocument`, a rope
  with a revision and the edits of its recent revisions, and sends each
  change as an `Edit`. When the app gives the editor a document it did
  not make, the cursors move through the edits since the revision the
  editor showed, or stay on their line and column for a document made
  afresh. `Edit` is not a `CommandArg`: it names ranges only the person's
  typing makes sense of, so scripts and clients change a document with
  the app's own commands.
- **Content is declared.** `.content(Content::Email)` and the other kinds
  reach the input method as the protocol's purpose and hints, and the
  field's node tells the same to the reader. A password field is
  `Content::Password`; its text is a `Secret`, which prints nothing of
  itself, is overwritten when dropped and is never copied, announced
  letter by letter, placed in the primary selection or told to the input
  method as surrounding text.
- **The emoji and symbols picker commits through the same path.** What the
  person picks arrives as an input method commit.

## Alternatives

- **Key presses only.** Chinese, Japanese and Korean input, accents on
  layouts with dead keys, password managers and on-screen keyboards would
  all need a path of their own in each app.
- **The composition in the value.** A change of the preedit would be a
  change of the app's state, an undo step and a command for every
  keystroke of an input method.
- **A text-input module from the compositor library.** It serves an input
  method client that windowd does not have, and would have windowd hold
  the surrounding text of every program.
- **A separate core for each control.** Movement and undo would differ
  between a field and an editor, and each would need its own bidirectional
  and grapheme tests.

## Consequences

- An input method of the person's own will be an ordinary client of a
  protocol windowd already speaks; the test input method that tests use is
  a request set of `dukovo_test_input_v1`, present only in test images
  (ADR 1039).
- The control lays out only the paragraphs in view, a screen above and
  below, and those the cursors are in; every other paragraph counts as one
  line until it is laid out, and the view keeps its place as estimates
  turn into heights, so an editor's cost on a change does not grow with
  the length of the document.
- The password manager fills a field through the input method path, never
  through the clipboard, and the app sees the fill as the person's change.
- Spell checking is accepted as `.spell_check(bool)` and checks nothing
  until the spell service of Phase 28.
- The reader reads a character, a word or a line by the editing core's
  units.
