<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1122. The front can be taken back and the secure key's hold passed on, and a model checks both

- Status: Accepted
- Date: 2026-12-12

## Context

ADR 0702 says the front is passed and never taken: a holder lends it, and
the borrower gives it back or ends. That is the right rule for a desktop
that borrows from a console, and not enough for a service that locks a
desktop. A window server that hangs keeps an unlocked desktop on the
screen for ever, and an idle lock would trust the program it locks. And
the secure key (ADR 0708) raises consoled, which can show only its own
menu, where a graphical session needs the system's secure screen, drawn by
sessiond (ADR 1120).

## Decision

- **RECALL** (`display.ridl`, 0x4453000f). A stacked holder with holders
  stacked over it takes the front back from all of them: they leave the
  stack, each reads `EVENT_RECALLED` (11), and the one that was in front
  reads `EVENT_BACK` first. The caller reads `EVENT_FRONT` unless it is
  raised and so in front already. A recalled holder keeps its state and
  pictures, as any holder that is not in front does, and comes to the front
  again only by a new LEND. What shows stays until the caller's next
  CHANGE, so sessiond draws its lock screen into its own state before it
  recalls. It fails with `busy` when nothing is stacked over the caller,
  and with `not_permitted` while another holder is raised. The layer works
  by position, so a consoled that stands under (ADR 0716) may recall too.
  ADR 0702's rule still holds for everyone but the lender: no program takes
  the front from a holder that did not lend to it.
- **ATTENTION_PASS** (0x44530010). The holder that the secure key raised
  passes the raise to the holder directly over it in the stack, named as
  LEND names a borrower. The kernel refuses with `invalid_argument` unless
  that holder is directly over the caller, so if sessiond ended between the
  press and the pass, the raise never reaches the window server. The
  receiver reads `EVENT_FRONT` and `EVENT_ATTENTION` with a `count` of 1,
  and ends the hold with `ATTENTION_END`. A holder that was passed a raise
  cannot pass it on (`not_permitted`), so a raise is passed once at most.
  While it holds a passed raise it may RECALL from its own borrower, which
  is the one exception to the rule that, while a holder is raised, nobody
  lends or gives back: Lock and Switch user on the secure screen never put
  the window server in front, even for a moment.
- **A press takes a passed raise back.** The secure key pressed while a
  passed raise stands gives the raise back to the attention file's holder,
  with `EVENT_ATTENTION`'s `cookie` set to `ATTENTION_TAKEN_BACK` (1).
  consoled passes again on a fresh press, and shows its own menu exactly
  when the cookie is set, so if sessiond hangs, a second Ctrl+Alt+Delete
  shows consoled's menu. Before it shows the menu consoled recalls the
  graphical console, so an unlocked desktop never waits one Escape away
  while sessiond's lock clock cannot run.
- **The input hub follows a passed hold.** The hub's description of the
  layer gains the raised holder: the hold's readers are those of the holder
  it was passed to, so that holder's tied input descriptions read again
  while every other description, tied or not, stays paused. The pause and
  resume go through the hub's existing pause path, in the order the secure
  key uses: pause first, then raise; on a pass, resume the receiver's
  descriptions after it is raised.
- **INPUT_LAST** (`input.ridl`, 0x494e0011). On `/devices/input/control`
  it fills a `u64`: the time of the last key, relative or absolute event
  that any device reported, whoever read it, in nanoseconds on the
  monotonic clock, 0 if none has since boot. Switches, such as a lid, do
  not count. The service that locks the session measures idleness by it
  instead of by what a program says. It is a relaxed atomic store in the
  report path, which may run in interrupt context, and a relaxed load for
  the read.
- **The lock order.** The display stack's lock is the outer one. The input
  hub's lock is taken inside it: `tell_input` runs with the display lock
  held, as it did before. RECALL and ATTENTION_PASS take the stack's lock
  as LEND does, set the front and queue events, and take nothing else under
  it, except that hub call.

## The model

`kernel/lib/display/tla/Front.tla` models who is in front. It has
consoled, sessiond, two window servers and the kernel's log. Every holder
may end and start again (consoled standing under), the secure key may be
pressed at any time, and the rules of sessiond and consoled are in it:
sessiond lends only to a session opened with a password since it started
and not being locked, locks a session only once that session is not
stacked, and on its secure screen recalls in the same step in which it
decides to lock; consoled recalls before it ends a raise it took back.

It checks that:

- a locked session's window server is never in front;
- a session that sessiond has decided to lock is never in front again, even
  for a moment;
- only a session opened with a password is ever stacked over sessiond;
- a window server is never raised;
- a press of the secure key always puts consoled in front;
- each holder is stacked once at most.

TLC, with a stack of at most 4, finds 1,744 distinct states (14,317
generated, depth 18) in under a second, so it runs in every pull request
(ADR 0024). Five mutants each break it, and are all caught: a key press
that leaves a passed raise where it is (a hung sessiond would keep the
screen), a pass to whoever is over consoled (after sessiond ends, the
window server would be raised), no RECALL by the raised holder (the window
server would be in front between Lock and the lock), sessiond lending to a
session it has not opened, and locking a session that is still stacked.

## Consequences

- `radix-display`(2) and `radix-input`(2) document the calls, and the
  display layer's tests cover them.
- Idle locking rests on a clock the kernel keeps, not on the program that
  is locked.
- The lock order is the one the hub had, so none of its existing paths
  move.

## Alternatives considered

- **A new holder rank for sessiond that always wins the front.** It would
  take the front from a holder that did not lend to it, which is ADR
  0702's rule and what every borrower relies on. RECALL is the lender's
  alone.
- **Passing the secure key by a message to sessiond.** The kernel's hold
  pauses every other reader of input while it stands. A message would leave
  that to a program, and a sessiond that hung would hold the screens until
  the next press with no way to take them back.
- **Idle time measured by sessiond from the keys it reads.** Only the
  holder in front reads keys (ADR 0707), and sessiond is not in front while
  a desktop is in use.
