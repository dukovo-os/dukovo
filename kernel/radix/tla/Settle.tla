\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

------------------------------ MODULE Settle ------------------------------
(***************************************************************************)
(* A model of how the Radix kernel settles a frozen resource domain for a  *)
(* checkpoint (ADR 0953): every thread of the domain must come to rest at  *)
(* the way back to user mode, with nothing half done in the kernel, so     *)
(* that its registers and the call it will run again say all there is.     *)
(*                                                                         *)
(* A thread runs in user mode, runs in the kernel, sleeps in an            *)
(* interruptible wait (a futex, a read with nothing to read), waits in a   *)
(* wait that always ends soon (a page read back from swap), waits for the  *)
(* domain's server (linuxd) to answer a forwarded call, or is parked. The  *)
(* freeze (ADR 0941, modelled in Hold.tla) sets HELD on each thread and    *)
(* interrupts those in user mode; a thread with HELD parks on its way      *)
(* back. The server is a process of the domain that the freeze leaves      *)
(* running, so that it answers the calls the threads wait on.              *)
(*                                                                         *)
(* `settle` is asked once the domain is frozen. It interrupts each         *)
(* interruptible sleep as a signal would: the call ends Interrupted, keeps *)
(* what it needs to run again, and the thread parks. A forwarded call the  *)
(* server has not taken yet is taken back the same way. One the server has *)
(* taken runs to its answer, which comes at once: linuxd never waits, and  *)
(* answers a call that would wait as a non-blocking one. Settle reports    *)
(* the domain settled when every thread is parked or gone. A thaw wakes    *)
(* the parked threads; one whose call ended Interrupted runs it again. A   *)
(* signal sent to a parked thread has it look whether it may go on, and is *)
(* no step here: the thread keeps its PARKED mark, by which it counts.     *)
(*                                                                         *)
(* SettledStill: while settled is reported, every thread is parked or      *)
(* gone. RunAgainDidNothing: a call that will run again had no effect, so  *)
(* running it again cannot do the work twice. SettleEnds: settle asked of  *)
(* a frozen domain is reported, as long as the domain stays frozen.        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS
    Threads,    \* the domain's threads, the server's left out
    MaxCalls    \* forwarded calls each thread may make, to bound the model

Places == {"user", "kernel", "sleep", "brief", "call", "parked", "gone"}
Calls == {"none", "queued", "taken", "cut"}

VARIABLES
    where,      \* where each thread is
    held,       \* each thread's HELD flag
    frozen,     \* the domain is frozen
    settle,     \* "off", "asked" or "done"
    call,       \* each thread's forwarded call, as the server sees it
    effects,    \* what the server did for the thread's call in flight
    again,      \* the thread's last call ended Interrupted, to run again
    made,       \* forwarded calls each thread made
    waited      \* the thread's call has waited briefly once already

vars == <<where, held, frozen, settle, call, effects, again, made, waited>>

TypeOK ==
    /\ where \in [Threads -> Places]
    /\ held \in [Threads -> BOOLEAN]
    /\ frozen \in BOOLEAN
    /\ settle \in {"off", "asked", "done"}
    /\ call \in [Threads -> Calls]
    /\ effects \in [Threads -> 0..1]
    /\ again \in [Threads -> BOOLEAN]
    /\ made \in [Threads -> 0..MaxCalls]
    /\ waited \in [Threads -> BOOLEAN]

Init ==
    /\ where = [t \in Threads |-> "user"]
    /\ held = [t \in Threads |-> FALSE]
    /\ frozen = FALSE
    /\ settle = "off"
    /\ call = [t \in Threads |-> "none"]
    /\ effects = [t \in Threads |-> 0]
    /\ again = [t \in Threads |-> FALSE]
    /\ made = [t \in Threads |-> 0]
    /\ waited = [t \in Threads |-> FALSE]

-----------------------------------------------------------------------------
(* The threads. *)

\* A system call, or a trap: the thread is in the kernel.
Enter(t) ==
    /\ where[t] = "user"
    /\ ~held[t]
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ waited' = [waited EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<held, frozen, settle, call, effects, again, made>>

\* The freeze's interrupt of a thread it marked while in user mode.
Kicked(t) ==
    /\ where[t] = "user"
    /\ held[t]
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ UNCHANGED <<held, frozen, settle, call, effects, again, made, waited>>

\* A thread settle is asked of: as with a signal pending, a call of its that
\* would sleep, or go to the server, ends Interrupted at once instead, until
\* the thaw takes the mark away.
Settling(t) == held[t] /\ settle # "off"

Refused(t) ==
    /\ where[t] = "kernel"
    /\ ~again[t]
    /\ Settling(t)
    /\ again' = [again EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<where, held, frozen, settle, call, effects, made, waited>>

\* The call waits: until an event, or briefly (no interrupt ends it).
Sleep(t) ==
    /\ where[t] = "kernel"
    /\ ~again[t]
    /\ ~Settling(t)
    /\ where' = [where EXCEPT ![t] = "sleep"]
    /\ UNCHANGED <<held, frozen, settle, call, effects, again, made, waited>>

\* (A call waits briefly a bounded number of times; the model allows once.)
Brief(t) ==
    /\ where[t] = "kernel"
    /\ ~again[t]
    /\ ~waited[t]
    /\ where' = [where EXCEPT ![t] = "brief"]
    /\ waited' = [waited EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<held, frozen, settle, call, effects, again, made>>

\* The call goes to the server.
Forward(t) ==
    /\ where[t] = "kernel"
    /\ ~again[t]
    /\ ~Settling(t)
    /\ made[t] < MaxCalls
    /\ where' = [where EXCEPT ![t] = "call"]
    /\ call' = [call EXCEPT ![t] = "queued"]
    /\ effects' = [effects EXCEPT ![t] = 0]
    /\ made' = [made EXCEPT ![t] = @ + 1]
    /\ UNCHANGED <<held, frozen, settle, again, waited>>

\* The event the sleep waited for comes; a brief wait ends.
Wake(t) ==
    /\ where[t] \in {"sleep", "brief"}
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ UNCHANGED <<held, frozen, settle, call, effects, again, made, waited>>

\* The way back to user mode: a thread with HELD parks; another leaves,
\* running its call again first if it ended Interrupted.
Return(t) ==
    /\ where[t] = "kernel"
    /\ IF held[t]
       THEN /\ where' = [where EXCEPT ![t] = "parked"]
            /\ UNCHANGED again
       ELSE /\ where' = [where EXCEPT ![t] = IF again[t] THEN "kernel" ELSE "user"]
            /\ again' = [again EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<held, frozen, settle, call, effects, made, waited>>

\* The thread ends (its process exits, or it exits alone).
End(t) ==
    /\ where[t] = "kernel"
    /\ where' = [where EXCEPT ![t] = "gone"]
    /\ again' = [again EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<held, frozen, settle, call, effects, made, waited>>

-----------------------------------------------------------------------------
(* The server: never frozen, never waits; it answers each call it takes.   *)

Take(t) ==
    /\ call[t] = "queued"
    /\ call' = [call EXCEPT ![t] = "taken"]
    /\ UNCHANGED <<where, held, frozen, settle, effects, again, made, waited>>

\* The server does the call's work (a write, a bind).
Work(t) ==
    /\ call[t] = "taken"
    /\ effects[t] = 0
    /\ effects' = [effects EXCEPT ![t] = 1]
    /\ UNCHANGED <<where, held, frozen, settle, call, again, made, waited>>

\* The server answers with the call's result.
Answer(t) ==
    /\ call[t] = "taken"
    /\ call' = [call EXCEPT ![t] = "none"]
    /\ effects' = [effects EXCEPT ![t] = 0]
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ UNCHANGED <<held, frozen, settle, again, made, waited>>

-----------------------------------------------------------------------------
(* The freezer, settle and thaw. *)

Freeze ==
    /\ ~frozen
    /\ frozen' = TRUE
    /\ held' = [t \in Threads |-> where[t] # "gone"]
    /\ UNCHANGED <<where, settle, call, effects, again, made, waited>>

Ask ==
    /\ frozen
    /\ settle = "off"
    /\ settle' = "asked"
    /\ UNCHANGED <<where, held, frozen, call, effects, again, made, waited>>

\* Settle ends an interruptible sleep as a signal would.
Interrupt(t) ==
    /\ settle = "asked"
    /\ where[t] = "sleep"
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ again' = [again EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<held, frozen, settle, call, effects, made, waited>>

\* Settle takes back a call the server has not taken.
TakeBack(t) ==
    /\ settle = "asked"
    /\ call[t] = "queued"
    /\ call' = [call EXCEPT ![t] = "none"]
    /\ where' = [where EXCEPT ![t] = "kernel"]
    /\ again' = [again EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<held, frozen, settle, effects, made, waited>>

Report ==
    /\ settle = "asked"
    /\ \A t \in Threads : where[t] \in {"parked", "gone"}
    /\ settle' = "done"
    /\ UNCHANGED <<where, held, frozen, call, effects, again, made, waited>>

\* The checkpoint is written (or given up); the domain thaws.
Thaw ==
    /\ frozen
    /\ settle # "asked"
    /\ frozen' = FALSE
    /\ settle' = "off"
    /\ held' = [t \in Threads |-> FALSE]
    /\ where' = [t \in Threads |-> IF where[t] = "parked" THEN "kernel" ELSE where[t]]
    /\ UNCHANGED <<call, effects, again, made, waited>>

-----------------------------------------------------------------------------

Thread(t) ==
    \/ Enter(t) \/ Kicked(t) \/ Refused(t) \/ Sleep(t) \/ Brief(t)
    \/ Forward(t) \/ Wake(t) \/ Return(t) \/ End(t)

Server(t) == Take(t) \/ Work(t) \/ Answer(t)

Settler(t) == Interrupt(t) \/ TakeBack(t)

Next ==
    \/ \E t \in Threads : Thread(t) \/ Server(t) \/ Settler(t)
    \/ Freeze \/ Ask \/ Report \/ Thaw

\* The freeze's interrupt, a brief wait, the way back, the server's taking
\* and answering, and settle's own steps each happen; an event a sleep
\* waits for may never come.
Fairness ==
    /\ \A t \in Threads :
        /\ WF_vars(Kicked(t))
        /\ WF_vars(Wake(t) /\ where[t] = "brief")
        /\ WF_vars(Return(t))
        /\ WF_vars(Take(t))
        /\ WF_vars(Answer(t))
        /\ WF_vars(Interrupt(t))
        /\ WF_vars(TakeBack(t))
    /\ WF_vars(Report)

Spec == Init /\ [][Next]_vars /\ Fairness

\* SettleEnds asks about a freeze that stays: the liveness check leaves the
\* thaw out.
SpecFrozen == Init /\ [][Next /\ ~Thaw]_vars /\ Fairness

-----------------------------------------------------------------------------

SettledStill ==
    settle = "done" => \A t \in Threads : where[t] \in {"parked", "gone"}

RunAgainDidNothing ==
    \A t \in Threads : again[t] => effects[t] = 0

\* A parked thread holds no call in flight: what it will do is in its
\* registers and its `again`, which the checkpoint writes.
ParkedIsWhole ==
    \A t \in Threads : where[t] = "parked" => call[t] = "none"

SettleEnds == (settle = "asked") ~> (settle = "done")

=============================================================================
