\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

-------------------------- MODULE EventQueueNested --------------------------
(***************************************************************************)
(* A model of an event queue that other queues watch                       *)
(* (kernel/radix/src/user/queue.rs: `changed`, `Ready::wake`,              *)
(* `EventQueue::is_ready` and the `peeked` mark; ADR 1402). Inside one     *)
(* queue, EventQueue.tla shows that no change is lost.                     *)
(*                                                                         *)
(* The inner queue watches a few pipes, each with a writer of its own that *)
(* writes to it a few times. Each outer queue watches the inner one, with  *)
(* `clear`, and has a program of its own that waits on it. After a write,  *)
(* the writer marks the pipe's watch, puts it on the inner ring if it had  *)
(* no mark, and tells the outer queues if the ring was empty before, or if *)
(* `peeked` is set, which it clears.                                       *)
(*                                                                         *)
(* An outer program's wait takes its watch off its ring and looks at the   *)
(* inner queue, with that queue's lock held: it sets `peeked`, then looks  *)
(* at the watches on the ring, from the first. One that is ready stays,    *)
(* and the wait reports the inner queue. One that is not comes off, its    *)
(* mark goes, and it is looked at once more, and goes back if its pipe can *)
(* be read by then; that `changed` is one step here, as only the writers'  *)
(* run beside it. A program that has a report reads any of the pipes       *)
(* empty, or none; then it may wait on the inner queue itself, for one     *)
(* watch, which stays if it is level-triggered; and it waits again.        *)
(*                                                                         *)
(* Told says that when all has come to rest, no program sleeps with a      *)
(* write that can be read and that it was not told of: one made since its  *)
(* last look that reported began. It fails if `peeked` is set after the    *)
(* look, if a push on a ring that is not empty never tells, or if a change *)
(* that finds its watch on the ring never does.                            *)
(***************************************************************************)
EXTENDS FiniteSets, Naturals, Sequences, TLC

CONSTANTS
    Outers,     \* the queues that watch the inner one
    Pipes,      \* what the inner one watches
    Writes      \* how many times the pipes are written to in all

VARIABLES
    data,       \* for each pipe: it can be read
    news,       \* for each outer queue, the pipes with a write since its
                \* last look began, or one that no look reported
    before,     \* for each outer queue, `news` as its look began
    marked,     \* the pipes whose watches have the mark QUEUED
    ring,       \* the inner ring
    peeked,     \* `Ready::peeked` of the inner queue
    outerRing,  \* the outer queues whose watch is on their ring
    owner,      \* who holds the inner queue's lock, or "none"
    made,       \* how many writes were made
    first,      \* for each writer: its push was on an empty ring
    wpc,        \* where each writer is
    opc,        \* where each outer program is
    left,       \* for each outer program: how many watches it looks at yet
    hand        \* for each outer program: the watch it took off the ring

vars == <<data, news, before, marked, ring, peeked, outerRing, owner, made,
          first, wpc, opc, left, hand>>
inner == <<marked, ring, peeked, outerRing>>
program == <<opc, left, hand, before>>
writer == <<made, first, wpc>>

None == "none"

TypeOK ==
    /\ data \in [Pipes -> BOOLEAN]
    /\ news \in [Outers -> SUBSET Pipes]
    /\ before \in [Outers -> SUBSET Pipes]
    /\ marked \subseteq Pipes
    /\ ring \in UNION {[1..n -> Pipes] : n \in 0..Cardinality(Pipes)}
    /\ peeked \in BOOLEAN
    /\ outerRing \subseteq Outers
    /\ owner \in Outers \cup {None}
    /\ made \in 0..Writes
    /\ first \in [Pipes -> BOOLEAN]
    /\ wpc \in [Pipes -> {"write", "mark", "push", "wake", "tell"}]
    /\ opc \in [Outers -> {"wait", "lock", "peek", "count", "look", "pop",
                           "unmark", "again", "told", "take", "drop", "report"}]
    /\ hand \in [Outers -> Pipes \cup {None}]

\* Which queue and which pipe is which makes no difference.
Same == Permutations(Outers) \cup Permutations(Pipes)

Init ==
    /\ data = [p \in Pipes |-> FALSE]
    /\ news = [o \in Outers |-> {}]
    /\ before = [o \in Outers |-> {}]
    /\ marked = {}
    /\ ring = <<>>
    /\ peeked = FALSE
    /\ outerRing = {}
    /\ owner = None
    /\ made = 0
    /\ first = [p \in Pipes |-> FALSE]
    /\ wpc = [p \in Pipes |-> "write"]
    /\ opc = [o \in Outers |-> "wait"]
    /\ left = [o \in Outers |-> 0]
    /\ hand = [o \in Outers |-> None]

----------------------------------------------------------------------------
(* A writer: the write, then `changed`.                                    *)

GoW(p, to) == wpc' = [wpc EXCEPT ![p] = to]

Write(p) ==
    /\ wpc[p] = "write" /\ made < Writes
    /\ data' = [data EXCEPT ![p] = TRUE]
    /\ news' = [o \in Outers |-> news[o] \cup {p}]
    /\ made' = made + 1
    /\ GoW(p, "mark")
    /\ UNCHANGED <<inner, owner, first, program>>

Mark(p) ==
    /\ wpc[p] = "mark"
    /\ marked' = marked \cup {p}
    /\ first' = [first EXCEPT ![p] = FALSE]
    /\ GoW(p, IF p \in marked THEN "wake" ELSE "push")
    /\ UNCHANGED <<data, news, ring, peeked, outerRing, owner, made, program>>

Push(p) ==
    /\ wpc[p] = "push"
    /\ ring' = Append(ring, p)
    /\ first' = [first EXCEPT ![p] = ring = <<>>]
    /\ GoW(p, "wake")
    /\ UNCHANGED <<data, news, marked, peeked, outerRing, owner, made, program>>

\* `peeked`, read and cleared.
Wake(p) ==
    /\ wpc[p] = "wake"
    /\ peeked' = FALSE
    /\ GoW(p, IF first[p] \/ peeked THEN "tell" ELSE "write")
    /\ UNCHANGED <<data, news, marked, ring, outerRing, owner, made, first, program>>

Tell(p) ==
    /\ wpc[p] = "tell"
    /\ outerRing' = Outers
    /\ GoW(p, "write")
    /\ UNCHANGED <<data, news, marked, ring, peeked, owner, made, first, program>>

Writer(p) == Write(p) \/ Mark(p) \/ Push(p) \/ Wake(p) \/ Tell(p)

----------------------------------------------------------------------------
(* An outer program's wait, and `EventQueue::is_ready` in it.              *)

Go(o, to) == opc' = [opc EXCEPT ![o] = to]

\* Its watch off its ring; asleep until there is one.
Wait(o) ==
    /\ opc[o] = "wait" /\ o \in outerRing
    /\ outerRing' = outerRing \ {o}
    /\ Go(o, "lock")
    /\ UNCHANGED <<data, news, marked, ring, peeked, owner, writer, left, hand, before>>

\* `has_queued` without the lock, which finds an empty ring not ready.
Lock(o) ==
    /\ opc[o] = "lock"
    /\ IF ring # <<>>
       THEN /\ owner = None
            /\ owner' = o
            /\ Go(o, "peek")
       ELSE /\ Go(o, "wait")
            /\ UNCHANGED owner
    /\ UNCHANGED <<data, news, inner, writer, left, hand, before>>

Peek(o) ==
    /\ opc[o] = "peek"
    /\ peeked' = TRUE
    /\ before' = [before EXCEPT ![o] = news[o]]
    /\ news' = [news EXCEPT ![o] = {}]
    /\ Go(o, "count")
    /\ UNCHANGED <<data, marked, ring, outerRing, owner, writer, left, hand>>

Count(o) ==
    /\ opc[o] = "count"
    /\ left' = [left EXCEPT ![o] = Len(ring)]
    /\ Go(o, "look")
    /\ UNCHANGED <<data, news, inner, owner, writer, hand, before>>

\* The look is done: the inner queue is ready, or it is not and what was
\* news stays so.
Ready_(o) ==
    /\ before' = [before EXCEPT ![o] = {}]
    /\ owner' = None
    /\ Go(o, "told")
    /\ UNCHANGED news

NotReady(o) ==
    /\ news' = [news EXCEPT ![o] = @ \cup before[o]]
    /\ before' = [before EXCEPT ![o] = {}]
    /\ owner' = None
    /\ Go(o, "wait")

\* The first look at a watch, on the ring.
Look(o) ==
    /\ opc[o] = "look"
    /\ IF left[o] = 0 \/ ring = <<>>
       THEN NotReady(o)
       ELSE IF data[Head(ring)]
       THEN Ready_(o)
       ELSE /\ Go(o, "pop")
            /\ UNCHANGED <<news, before, owner>>
    /\ UNCHANGED <<data, inner, writer, left, hand>>

Pop(o) ==
    /\ opc[o] = "pop"
    /\ hand' = [hand EXCEPT ![o] = Head(ring)]
    /\ ring' = Tail(ring)
    /\ left' = [left EXCEPT ![o] = @ - 1]
    /\ Go(o, "unmark")
    /\ UNCHANGED <<data, news, marked, peeked, outerRing, owner, writer, before>>

Unmark(o) ==
    /\ opc[o] = "unmark"
    /\ marked' = marked \ {hand[o]}
    /\ Go(o, "again")
    /\ UNCHANGED <<data, news, ring, peeked, outerRing, owner, writer, left, hand, before>>

\* `changed` for the watch `p`, by the holder of the lock.
Changed(p) ==
    LET isNew == p \notin marked
        tells == (isNew /\ ring = <<>>) \/ peeked
    IN  /\ marked' = marked \cup {p}
        /\ ring' = IF isNew THEN Append(ring, p) ELSE ring
        /\ peeked' = FALSE
        /\ outerRing' = IF tells THEN Outers ELSE outerRing

\* The second look, with the mark gone.
Again(o) ==
    /\ opc[o] = "again"
    /\ hand' = [hand EXCEPT ![o] = None]
    /\ IF data[hand[o]]
       THEN Changed(hand[o]) /\ Ready_(o)
       ELSE Go(o, "look") /\ UNCHANGED <<inner, news, before, owner>>
    /\ UNCHANGED <<data, writer, left>>

----------------------------------------------------------------------------
(* What a program that was told does.                                      *)

Told_(o) ==
    /\ opc[o] = "told"
    /\ \E read \in SUBSET Pipes :
           data' = [p \in Pipes |-> data[p] /\ p \notin read]
    /\ \E to \in {"wait", "take"} : Go(o, to)
    /\ UNCHANGED <<news, inner, owner, writer, left, hand, before>>

\* A wait on the inner queue, for one event.
Take(o) ==
    /\ opc[o] = "take"
    /\ IF ring = <<>>
       THEN Go(o, "wait") /\ UNCHANGED <<ring, hand, owner>>
       ELSE /\ owner = None
            /\ owner' = o
            /\ hand' = [hand EXCEPT ![o] = Head(ring)]
            /\ ring' = Tail(ring)
            /\ Go(o, "drop")
    /\ UNCHANGED <<data, news, marked, peeked, outerRing, writer, left, before>>

Drop(o) ==
    /\ opc[o] = "drop"
    /\ marked' = marked \ {hand[o]}
    /\ Go(o, "report")
    /\ UNCHANGED <<data, news, ring, peeked, outerRing, owner, writer, left, hand, before>>

\* A level-triggered watch goes back; the event of one that is
\* edge-triggered has been taken, for every program.
Report(o) ==
    /\ opc[o] = "report"
    /\ owner' = None
    /\ hand' = [hand EXCEPT ![o] = None]
    /\ Go(o, "wait")
    /\ \/ /\ data[hand[o]]
          /\ Changed(hand[o])
          /\ UNCHANGED <<news, before>>
       \/ /\ news' = [q \in Outers |-> IF data[hand[o]] THEN news[q] \ {hand[o]} ELSE news[q]]
          /\ before' = [q \in Outers |->
                            IF data[hand[o]] THEN before[q] \ {hand[o]} ELSE before[q]]
          /\ UNCHANGED inner
    /\ UNCHANGED <<data, writer, left>>

Outer(o) ==
    \/ Wait(o) \/ Lock(o) \/ Peek(o) \/ Count(o) \/ Look(o) \/ Pop(o)
    \/ Unmark(o) \/ Again(o) \/ Told_(o) \/ Take(o) \/ Drop(o) \/ Report(o)

----------------------------------------------------------------------------

AtRest ==
    /\ \A p \in Pipes : wpc[p] = "write"
    /\ \A o \in Outers : opc[o] = "wait"
    /\ outerRing = {}

Done == AtRest /\ made = Writes

Next ==
    \/ \E p \in Pipes : Writer(p)
    \/ \E o \in Outers : Outer(o)
    \/ Done /\ UNCHANGED vars

Spec == Init /\ [][Next]_vars

Told == AtRest => \A o \in Outers : \A p \in news[o] : ~data[p]

=============================================================================
