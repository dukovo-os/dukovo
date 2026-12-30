\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

-------------------------- MODULE EventQueueBehind --------------------------
(***************************************************************************)
(* A model of three event queues, one above the other                      *)
(* (kernel/radix/src/user/queue.rs: `Ready::wake`, `EventQueue::is_ready`  *)
(* and `EventQueue::note_look`; ADR 1402). EventQueueNested.tla has two,   *)
(* with more ways to use them.                                             *)
(*                                                                         *)
(* The low queue watches two pipes. The middle one watches the low one and *)
(* a pipe of its own. A program waits on the top one, which watches the    *)
(* middle one with `clear`. What is new against two queues is a look that  *)
(* ends early: the middle queue is ready by its own pipe, and the low one, *)
(* behind that on the ring, is not looked at, but the program has been     *)
(* told of all there is and must hear of what the low one gets next.       *)
(*                                                                         *)
(* Each pipe has a writer. A look holds the locks of the queues that it    *)
(* looks at, and only it takes a watch off a ring, so a look at the low    *)
(* queue, with nothing beside it but the writers, is a few steps: the note *)
(* on it, and one for each watch. A watch off its ring has lost its mark   *)
(* in the same step.                                                       *)
(*                                                                         *)
(* Told says that when all has come to rest, the program does not sleep    *)
(* with a write that can be read, made since its last look that reported   *)
(* began. It fails if a look notes only the queue that it is at, or notes  *)
(* the low one before the middle one.                                      *)
(***************************************************************************)
EXTENDS FiniteSets, Naturals, Sequences

CONSTANTS
    Low,        \* the pipes that the low queue watches
    Own,        \* the middle queue's own pipe
    Under,      \* the middle queue's watch of the low one
    Writes      \* how many times the pipes are written to in all

Pipes == Low \cup {Own}

VARIABLES
    data,       \* the pipes that can be read
    news,       \* the pipes with a write since the last look began, or one
                \* that no look reported
    before,     \* `news` as the look began
    low,        \* the low queue's ring
    middle,     \* the middle queue's ring
    lowPeeked,  \* `Ready::peeked` of each
    middlePeeked,
    top,        \* the top queue's watch is on its ring
    made,       \* how many writes were made
    wpc,        \* where each writer is
    pc,         \* where the program is
    left        \* how many watches on the middle ring it looks at yet

vars == <<data, news, before, low, middle, lowPeeked, middlePeeked, top, made,
          wpc, pc, left>>
queues == <<low, middle, lowPeeked, middlePeeked, top>>

On(ring, w) == \E i \in 1..Len(ring) : ring[i] = w

TypeOK ==
    /\ data \subseteq Pipes /\ news \subseteq Pipes /\ before \subseteq Pipes
    /\ \A i \in 1..Len(low) : low[i] \in Low
    /\ \A i \in 1..Len(middle) : middle[i] \in {Own, Under}
    /\ Len(low) <= Cardinality(Low) /\ Len(middle) <= 2
    /\ made \in 0..Writes

Init ==
    /\ data = {} /\ news = {} /\ before = {}
    /\ low = <<>> /\ middle = <<>>
    /\ lowPeeked = FALSE /\ middlePeeked = FALSE /\ top = FALSE
    /\ made = 0
    /\ wpc = [p \in Pipes |-> "write"]
    /\ pc = "wait"
    /\ left = 0

----------------------------------------------------------------------------
(* A writer: the write, then `changed` up through the queues.              *)

GoW(p, to) == wpc' = [wpc EXCEPT ![p] = to]
program == <<before, pc, left>>

Write(p) ==
    /\ wpc[p] = "write" /\ made < Writes
    /\ data' = data \cup {p}
    /\ news' = news \cup {p}
    /\ made' = made + 1
    /\ GoW(p, IF p = Own THEN "middle" ELSE "low")
    /\ UNCHANGED <<queues, program>>

\* The push on the low ring, if the pipe's watch is not on it.
AtLow(p) ==
    /\ wpc[p] = "low"
    /\ low' = IF On(low, p) THEN low ELSE Append(low, p)
    /\ GoW(p, IF low = <<>> THEN "lowFirst" ELSE "lowNote")
    /\ UNCHANGED <<data, news, middle, lowPeeked, middlePeeked, top, made, program>>

\* The note, read and cleared: on to the middle queue if there was one.
LowNote(p) ==
    /\ wpc[p] \in {"lowFirst", "lowNote"}
    /\ lowPeeked' = FALSE
    /\ GoW(p, IF wpc[p] = "lowFirst" \/ lowPeeked THEN "middle" ELSE "write")
    /\ UNCHANGED <<data, news, low, middle, middlePeeked, top, made, program>>

AtMiddle(p) ==
    LET w == IF p = Own THEN Own ELSE Under
    IN  /\ wpc[p] = "middle"
        /\ middle' = IF On(middle, w) THEN middle ELSE Append(middle, w)
        /\ GoW(p, IF middle = <<>> THEN "middleFirst" ELSE "middleNote")
        /\ UNCHANGED <<data, news, low, lowPeeked, middlePeeked, top, made, program>>

MiddleNote(p) ==
    /\ wpc[p] \in {"middleFirst", "middleNote"}
    /\ middlePeeked' = FALSE
    /\ GoW(p, IF wpc[p] = "middleFirst" \/ middlePeeked THEN "top" ELSE "write")
    /\ UNCHANGED <<data, news, low, middle, lowPeeked, top, made, program>>

AtTop(p) ==
    /\ wpc[p] = "top"
    /\ top' = TRUE
    /\ GoW(p, "write")
    /\ UNCHANGED <<data, news, low, middle, lowPeeked, middlePeeked, made, program>>

Writer(p) ==
    Write(p) \/ AtLow(p) \/ LowNote(p) \/ AtMiddle(p) \/ MiddleNote(p) \/ AtTop(p)

----------------------------------------------------------------------------
(* The program's wait on the top queue: a look at the middle one.          *)

Go(to) == pc' = to
writers == <<made, wpc>>

Wait ==
    /\ pc = "wait" /\ top
    /\ top' = FALSE
    /\ Go(IF middle = <<>> THEN "wait" ELSE "note")
    /\ UNCHANGED <<data, news, before, low, middle, lowPeeked, middlePeeked, writers, left>>

\* The middle queue's note, before those of the queues on its ring.
Note ==
    /\ pc = "note"
    /\ middlePeeked' = TRUE
    /\ Go("noteLow")
    /\ UNCHANGED <<data, news, before, low, middle, lowPeeked, top, writers, left>>

NoteLow ==
    /\ pc = "noteLow"
    /\ lowPeeked' = (lowPeeked \/ On(middle, Under))
    /\ Go("begin")
    /\ UNCHANGED <<data, news, before, low, middle, middlePeeked, top, writers, left>>

\* The barrier: the look begins.
Begin ==
    /\ pc = "begin"
    /\ before' = news
    /\ news' = {}
    /\ left' = Len(middle)
    /\ Go("look")
    /\ UNCHANGED <<data, queues, writers>>

Report ==
    /\ before' = {}
    /\ Go("told")
    /\ UNCHANGED news

Nothing ==
    /\ news' = news \cup before
    /\ before' = {}
    /\ Go("wait")

\* The first watch on the middle ring.
Look ==
    /\ pc = "look"
    /\ IF left = 0
       THEN Nothing /\ UNCHANGED <<middle, left>>
       ELSE IF Head(middle) = Under
       THEN Go("lookLow") /\ UNCHANGED <<news, before, middle, left>>
       ELSE IF Own \in data
       THEN Report /\ UNCHANGED <<middle, left>>
       ELSE Go("offOwn") /\ UNCHANGED <<news, before, middle, left>>
    /\ UNCHANGED <<data, low, lowPeeked, middlePeeked, top, writers>>

\* A watch that is not ready comes off, and is looked at once more.
OffOwn ==
    /\ pc = "offOwn"
    /\ middle' = Tail(middle)
    /\ left' = left - 1
    /\ Go("againOwn")
    /\ UNCHANGED <<data, news, before, low, lowPeeked, middlePeeked, top, writers>>

\* `changed` for the watch `w` of the middle queue, in one step.
Back(w) ==
    LET tells == middle = <<>> \/ middlePeeked
    IN  /\ middle' = IF On(middle, w) THEN middle ELSE Append(middle, w)
        /\ middlePeeked' = FALSE
        /\ top' = (top \/ tells)

AgainOwn ==
    /\ pc = "againOwn"
    /\ IF Own \in data
       THEN Back(Own) /\ Report
       ELSE Go("look") /\ UNCHANGED <<middle, middlePeeked, top, news, before>>
    /\ UNCHANGED <<data, low, lowPeeked, writers, left>>

\* The look at the low queue: its note, then its watches from the first.
LookLow ==
    /\ pc = "lookLow"
    /\ lowPeeked' = (lowPeeked \/ low # <<>>)
    /\ Go("inLow")
    /\ UNCHANGED <<data, news, before, low, middle, middlePeeked, top, writers, left>>

InLow ==
    /\ pc = "inLow"
    /\ IF low = <<>>
       THEN Go("offUnder") /\ UNCHANGED <<low, news, before>>
       ELSE IF Head(low) \in data
       THEN Report /\ UNCHANGED low
       ELSE /\ low' = Tail(low)
            /\ UNCHANGED <<pc, news, before>>
    /\ UNCHANGED <<data, middle, lowPeeked, middlePeeked, top, writers, left>>

OffUnder ==
    /\ pc = "offUnder"
    /\ middle' = Tail(middle)
    /\ left' = left - 1
    /\ Go("againUnder")
    /\ UNCHANGED <<data, news, before, low, lowPeeked, middlePeeked, top, writers>>

\* Once more, in one step: ready if a pipe on the low ring can be read.
AgainUnder ==
    /\ pc = "againUnder"
    /\ lowPeeked' = (lowPeeked \/ low # <<>>)
    /\ IF \E p \in data : On(low, p)
       THEN Back(Under) /\ Report
       ELSE Go("look") /\ UNCHANGED <<middle, middlePeeked, top, news, before>>
    /\ UNCHANGED <<data, low, writers, left>>

\* It reads any of the pipes empty, or none, and waits again.
Read ==
    /\ pc = "told"
    /\ \E some \in SUBSET data : data' = data \ some
    /\ Go("wait")
    /\ UNCHANGED <<news, before, queues, writers, left>>

Program ==
    \/ Wait \/ Note \/ NoteLow \/ Begin \/ Look \/ OffOwn \/ AgainOwn
    \/ LookLow \/ InLow \/ OffUnder \/ AgainUnder \/ Read

----------------------------------------------------------------------------

AtRest == pc = "wait" /\ ~top /\ \A p \in Pipes : wpc[p] = "write"

Next ==
    \/ \E p \in Pipes : Writer(p)
    \/ Program
    \/ AtRest /\ made = Writes /\ UNCHANGED vars

Spec == Init /\ [][Next]_vars

Told == AtRest => news \cap data = {}

=============================================================================
