\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

-------------------------- MODULE EventQueueNested --------------------------
(***************************************************************************)
(* A model of an event queue that other queues watch                       *)
(* (kernel/radix/src/user/queue.rs: `changed`, `EventQueue::is_ready` and  *)
(* the `peeked` mark; ADR 1402). Inside one queue, EventQueue.tla shows    *)
(* that no change is lost; here a push on a ring and the wake of whoever   *)
(* waits for it are one step.                                              *)
(*                                                                         *)
(* The inner queue has one watch, of a pipe. Each outer queue has one      *)
(* watch, of the inner queue, with `clear`, and a program of its own that  *)
(* waits on it. A writer writes to the pipe a few times: each write is     *)
(* followed by `changed` for the pipe's watch. If the watch is not on the  *)
(* inner ring, it goes there, and the outer watches go on their rings. If  *)
(* it is there, they do so only if `peeked` is set, which this clears.     *)
(*                                                                         *)
(* An outer program's wait takes its watch off its ring and looks at the   *)
(* inner queue, with that queue's lock held: it sets `peeked`, then looks  *)
(* at the pipe. If the pipe can be read, the watch stays on the inner      *)
(* ring, and the wait reports it. If not, the watch comes off, its mark    *)
(* goes, and it is looked at once more, and goes back if the pipe can be   *)
(* read by then. A program that has a report reads the pipe empty, or does *)
(* not, and waits again; it never waits on the inner queue.                *)
(*                                                                         *)
(* Told says that no program sleeps with a write that it was not told of:  *)
(* a write since its last look began, with the writer done with it. It     *)
(* fails if `changed` leaves a watch that is on the ring alone, or if a    *)
(* look sets `peeked` after it has read the pipe.                          *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
    Outers,     \* the queues that watch the inner one
    Writes      \* how many times the pipe is written to

VARIABLES
    data,       \* the pipe can be read
    news,       \* for each outer queue: a write its program was not told of
    onRing,     \* the pipe's watch is on the inner ring, and marked so
    peeked,     \* `Ready::peeked` of the inner queue
    outerRing,  \* for each outer queue: its watch is on its ring
    owner,      \* who holds the inner queue's lock, or "none"
    made,       \* how many writes were made
    wpc,        \* where the writer is
    opc         \* where each outer program is

vars == <<data, news, onRing, peeked, outerRing, owner, made, wpc, opc>>

None == "none"

TypeOK ==
    /\ data \in BOOLEAN
    /\ news \in [Outers -> BOOLEAN]
    /\ onRing \in BOOLEAN
    /\ peeked \in BOOLEAN
    /\ outerRing \in [Outers -> BOOLEAN]
    /\ owner \in Outers \cup {None}
    /\ made \in 0..Writes
    /\ wpc \in {"write", "mark", "peeked", "wake"}
    /\ opc \in [Outers -> {"wait", "lock", "peek", "look", "pop", "again", "told"}]

Init ==
    /\ data = FALSE
    /\ news = [o \in Outers |-> FALSE]
    /\ onRing = FALSE
    /\ peeked = FALSE
    /\ outerRing = [o \in Outers |-> FALSE]
    /\ owner = None
    /\ made = 0
    /\ wpc = "write"
    /\ opc = [o \in Outers |-> "wait"]

----------------------------------------------------------------------------
(* The writer: the write, then `changed`.                                  *)

Write ==
    /\ wpc = "write" /\ made < Writes
    /\ data' = TRUE
    /\ news' = [o \in Outers |-> TRUE]
    /\ made' = made + 1
    /\ wpc' = "mark"
    /\ UNCHANGED <<onRing, peeked, outerRing, owner, opc>>

\* The mark, and the push with it.
Mark ==
    /\ wpc = "mark"
    /\ onRing' = TRUE
    /\ wpc' = IF onRing THEN "peeked" ELSE "wake"
    /\ UNCHANGED <<data, news, peeked, outerRing, owner, made, opc>>

Peeked ==
    /\ wpc = "peeked"
    /\ peeked' = FALSE
    /\ wpc' = IF peeked THEN "wake" ELSE "write"
    /\ UNCHANGED <<data, news, onRing, outerRing, owner, made, opc>>

\* `Ready::wake`: the outer watches go on their rings.
Wake ==
    /\ wpc = "wake"
    /\ outerRing' = [o \in Outers |-> TRUE]
    /\ wpc' = "write"
    /\ UNCHANGED <<data, news, onRing, peeked, owner, made, opc>>

Writer == Write \/ Mark \/ Peeked \/ Wake

----------------------------------------------------------------------------
(* An outer program's wait, and `EventQueue::is_ready` in it.              *)

\* Its watch off its ring; asleep until there is one.
Wait(o) ==
    /\ opc[o] = "wait" /\ outerRing[o]
    /\ outerRing' = [outerRing EXCEPT ![o] = FALSE]
    /\ opc' = [opc EXCEPT ![o] = "lock"]
    /\ UNCHANGED <<data, news, onRing, peeked, owner, made, wpc>>

\* `has_queued` without the lock, which finds an empty ring not ready.
Lock(o) ==
    /\ opc[o] = "lock"
    /\ IF onRing
       THEN /\ owner = None
            /\ owner' = o
            /\ opc' = [opc EXCEPT ![o] = "peek"]
       ELSE /\ opc' = [opc EXCEPT ![o] = "wait"]
            /\ UNCHANGED owner
    /\ UNCHANGED <<data, news, onRing, peeked, outerRing, made, wpc>>

Peek(o) ==
    /\ opc[o] = "peek"
    /\ peeked' = TRUE
    /\ opc' = [opc EXCEPT ![o] = "look"]
    /\ UNCHANGED <<data, news, onRing, outerRing, owner, made, wpc>>

\* The first look, with the watch on the ring: another look may have taken
\* it off before this one had the lock.
Look(o) ==
    /\ opc[o] = "look"
    /\ IF onRing /\ ~data
       THEN /\ opc' = [opc EXCEPT ![o] = "pop"]
            /\ UNCHANGED <<news, owner>>
       ELSE /\ owner' = None
            /\ news' = [news EXCEPT ![o] = IF data /\ onRing THEN FALSE ELSE @]
            /\ opc' = [opc EXCEPT ![o] = IF onRing THEN "told" ELSE "wait"]
    /\ UNCHANGED <<data, onRing, peeked, outerRing, made, wpc>>

Pop(o) ==
    /\ opc[o] = "pop"
    /\ onRing' = FALSE
    /\ opc' = [opc EXCEPT ![o] = "again"]
    /\ UNCHANGED <<data, news, peeked, outerRing, owner, made, wpc>>

\* The second look, and `changed` if it finds the pipe ready: a push, if
\* the writer's has not come first, wakes all.
Again(o) ==
    /\ opc[o] = "again"
    /\ owner' = None
    /\ IF data
       THEN /\ news' = [news EXCEPT ![o] = FALSE]
            /\ onRing' = TRUE
            /\ outerRing' = IF onRing THEN outerRing ELSE [q \in Outers |-> TRUE]
            /\ opc' = [opc EXCEPT ![o] = "told"]
       ELSE /\ opc' = [opc EXCEPT ![o] = "wait"]
            /\ UNCHANGED <<news, onRing, outerRing>>
    /\ UNCHANGED <<data, peeked, made, wpc>>

\* The program was told: it reads the pipe empty, or leaves it.
Told_(o) ==
    /\ opc[o] = "told"
    /\ data' \in {data, FALSE}
    /\ opc' = [opc EXCEPT ![o] = "wait"]
    /\ UNCHANGED <<news, onRing, peeked, outerRing, owner, made, wpc>>

Outer(o) ==
    Wait(o) \/ Lock(o) \/ Peek(o) \/ Look(o) \/ Pop(o) \/ Again(o) \/ Told_(o)

----------------------------------------------------------------------------

Done == wpc = "write" /\ made = Writes /\ \A o \in Outers : opc[o] = "wait" /\ ~outerRing[o]

Next == Writer \/ (\E o \in Outers : Outer(o)) \/ (Done /\ UNCHANGED vars)

Spec == Init /\ [][Next]_vars /\ WF_vars(Writer) /\ \A o \in Outers : WF_vars(Outer(o))

\* A program asleep was told of each write that is still there to read, if
\* its writer is done with it, or will be by the look that has the watch
\* off the inner ring: a program that found the ring empty meanwhile.
Told ==
    \A o \in Outers :
        (opc[o] = "wait" /\ ~outerRing[o] /\ news[o] /\ data) =>
            \/ wpc # "write"
            \/ ~onRing /\ \E q \in Outers : opc[q] = "again"

\* Every program comes to rest.
Rests == <>[](\A o \in Outers : opc[o] = "wait")

=============================================================================
