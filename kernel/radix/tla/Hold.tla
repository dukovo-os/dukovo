\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

------------------------------- MODULE Hold -------------------------------
(***************************************************************************)
(* A model of how the Radix kernel holds a resource domain's threads at    *)
(* the way back to user mode (ADR 0941): a domain frozen by `set_frozen`   *)
(* (Hull's `pause`) or throttled by its CPU quota.                         *)
(*                                                                         *)
(* A thread runs in user mode, runs in the kernel, waits in a kernel wait, *)
(* or is parked. Every way back to user mode reads the thread's flags with *)
(* interrupts masked (`user::on_return`); with HELD set it parks: it       *)
(* waits on its domain's key while a domain at or above its own holds it,  *)
(* until it is asked to stop, clears HELD, looks at the domains again, and *)
(* sets HELD and parks once more if one holds it now. Only then does it    *)
(* read its flags again on the way out. A thread a freeze holds waits      *)
(* with no deadline until no domain at or above its own is frozen; one     *)
(* only a throttle holds waits until the marks go or its period ends, its  *)
(* wait's deadline.                                                        *)
(*                                                                         *)
(* A freeze marks the domain frozen, then sets HELD on each of its threads *)
(* and those below it and interrupts the ones that run, and waits until    *)
(* each is parked, waiting in the kernel or gone; then it reports the      *)
(* domain frozen. A thaw clears the mark and wakes the parked threads of   *)
(* the domain and those below it that no other freeze keeps: waking those  *)
(* a frozen domain above still holds would let a child's freeze and thaw,  *)
(* repeated, starve the parent's report. One a throttle still holds looks  *)
(* again and waits with its period's end as the deadline, which it had     *)
(* none of while frozen. A thread made in the domain checks the domains    *)
(* above it once it is in the thread registry, which the freeze walks. A   *)
(* throttle (the quota ran out) marks the domain; the thread that ran it   *)
(* out is marked as it is charged, and the others as a CPU switches to     *)
(* them; at the period's end the mark goes and the waits with a deadline   *)
(* time out. `set_cpu` may take the mark away sooner, and wakes the        *)
(* threads no freeze holds, as a thaw does.                                *)
(*                                                                         *)
(* FrozenStill: while a freeze is reported, no thread of the domain or     *)
(* below it runs in user mode. FreezeEnds: a freeze that stays is          *)
(* reported. NoneLeftParked: a thread that nothing holds does not stay     *)
(* parked. StopEnds: a thread asked to stop ends, frozen or not.           *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS
    InChild,    \* threads of the child domain, running from the start
    InParent,   \* threads of the parent domain, running from the start
    Unborn,     \* threads of the child domain that its threads may make
    Throttles   \* whether the model throttles at all

Threads == InChild \cup InParent \cup Unborn
Domains == {"parent", "child"}

\* The domain a thread is charged to.
Dom(t) == IF t \in InParent THEN "parent" ELSE "child"

\* The domains whose holds apply to a domain's threads: its own and those
\* above it.
Above(d) == IF d = "child" THEN {"child", "parent"} ELSE {"parent"}

\* The threads a hold of `d` applies to.
Under(d) == {t \in Threads : d \in Above(Dom(t))}

Positions == {"unborn", "registered", "user", "kernel", "boundary", "waiting",
              "woken", "parking", "parked", "recheck", "dead"}

\* Where a thread runs code on a CPU, which an interrupt reaches.
Running == {"registered", "user", "kernel", "boundary", "woken", "parking",
            "recheck"}

FreezerStates == {"idle", "marking", "waiting", "reported"}

VARIABLES
    pos,        \* where each thread is
    held,       \* each thread's HELD flag
    stop,       \* each thread's stop flag (should_stop)
    ipi,        \* an interrupt on its way to the thread's CPU
    frozen,     \* each domain's frozen mark
    throttled,  \* each domain's throttle mark
    fpc,        \* each domain's freezer: where it is
    todo,       \* each domain's freezer: the threads it has yet to mark
    timed       \* whether the thread's park waits with a deadline

vars == <<pos, held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* Whether a domain at or above the thread's holds it, with the domains'
\* marks `fz` and `th`.
HoldsWith(t, fz, th) == \E d \in Above(Dom(t)) : fz[d] \/ th[d]

\* Whether a domain at or above the thread's holds it.
Holds(t) == HoldsWith(t, frozen, throttled)

\* Whether a domain at or above the thread's is frozen, with the marks `fz`.
FrozenWith(t, fz) == \E d \in Above(Dom(t)) : fz[d]

\* `release`: the parked threads of `d` and below that no freeze holds
\* with the marks `fz` are woken, and each wait looks at its condition
\* again; those a frozen domain still holds sleep on.
WakeUnfrozen(d, fz) ==
    pos' = [t \in Threads |-> IF t \in Under(d) /\ pos[t] = "parked" /\ ~FrozenWith(t, fz)
                              THEN "parking" ELSE pos[t]]

TypeOK ==
    /\ pos \in [Threads -> Positions]
    /\ held \in [Threads -> BOOLEAN]
    /\ stop \in [Threads -> BOOLEAN]
    /\ ipi \in [Threads -> BOOLEAN]
    /\ frozen \in [Domains -> BOOLEAN]
    /\ throttled \in [Domains -> BOOLEAN]
    /\ fpc \in [Domains -> FreezerStates]
    /\ todo \in [Domains -> SUBSET Threads]
    /\ timed \in [Threads -> BOOLEAN]

Init ==
    /\ pos = [t \in Threads |-> IF t \in Unborn THEN "unborn" ELSE "user"]
    /\ held = [t \in Threads |-> FALSE]
    /\ stop = [t \in Threads |-> FALSE]
    /\ ipi = [t \in Threads |-> FALSE]
    /\ frozen = [d \in Domains |-> FALSE]
    /\ throttled = [d \in Domains |-> FALSE]
    /\ fpc = [d \in Domains |-> "idle"]
    /\ todo = [d \in Domains |-> {}]
    /\ timed = [t \in Threads |-> FALSE]

----------------------------------------------------------------------------
(* A thread.                                                               *)

\* A system call, a fault or an interrupt: an interrupt on its way to the
\* thread's CPU brings it into the kernel at once.
Enter(t) ==
    /\ pos[t] = "user"
    /\ pos' = [pos EXCEPT ![t] = "kernel"]
    /\ ipi' = [ipi EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<held, stop, frozen, throttled, fpc, todo, timed>>

\* The kernel's work: it waits for something, or heads back.
Work(t) ==
    /\ pos[t] = "kernel"
    /\ \/ /\ ~stop[t]
          /\ pos' = [pos EXCEPT ![t] = "waiting"]
       \/ pos' = [pos EXCEPT ![t] = "boundary"]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* What it waited for came, or a stop woke it: the call ends, as every
\* call that is woken for what it waits for does.
WaitEnds(t) ==
    /\ pos[t] = "waiting"
    /\ pos' = [pos EXCEPT ![t] = "boundary"]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* `on_return`: the last look at the flags, with interrupts masked.
Return(t) ==
    /\ pos[t] = "boundary"
    /\ pos' = [pos EXCEPT ![t] = CASE stop[t] -> "dead"
                                   [] held[t] -> "woken"
                                   [] OTHER -> "user"]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* `park`'s look: a stop ends it; a thread no domain holds goes on to
\* clear HELD; one a domain holds reads its wait's deadline, which it has
\* only while no freeze holds it.
Look(t) ==
    /\ pos[t] = "woken"
    /\ CASE stop[t] -> pos' = [pos EXCEPT ![t] = "dead"] /\ UNCHANGED timed
         [] ~Holds(t) -> pos' = [pos EXCEPT ![t] = "recheck"] /\ UNCHANGED timed
         [] OTHER -> /\ pos' = [pos EXCEPT ![t] = "parking"]
                     /\ timed' = [timed EXCEPT ![t] = ~FrozenWith(t, frozen)]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo>>

\* `wait_until(key, cond)`: under the wait table's lock the condition is
\* looked at, a read alone, and the thread queues itself if it does not
\* hold. With a deadline the condition is that no domain marks it held;
\* with none, that no domain is frozen. A thread whose condition holds
\* goes back to `park`'s look.
Park(t) ==
    /\ pos[t] = "parking"
    /\ pos' = [pos EXCEPT ![t] =
                  IF stop[t] \/ (IF timed[t] THEN ~Holds(t) ELSE ~FrozenWith(t, frozen))
                  THEN "woken" ELSE "parked"]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* HELD is cleared, then the domains are looked at again: a hold that
\* came since sets it back, and the thread parks again.
Recheck(t) ==
    /\ pos[t] = "recheck"
    /\ IF Holds(t)
       THEN /\ held' = [held EXCEPT ![t] = TRUE]
            /\ pos' = [pos EXCEPT ![t] = "woken"]
       ELSE /\ held' = [held EXCEPT ![t] = FALSE]
            /\ pos' = [pos EXCEPT ![t] = "boundary"]
    /\ UNCHANGED <<stop, ipi, frozen, throttled, fpc, todo, timed>>

\* A thread of the child domain makes one: the new thread is in the
\* registry before it looks at the domains above it.
Make(t) ==
    /\ pos[t] = "unborn"
    /\ \E maker \in InChild : pos[maker] = "kernel"
    /\ pos' = [pos EXCEPT ![t] = "registered"]
    /\ UNCHANGED <<held, stop, ipi, frozen, throttled, fpc, todo, timed>>

\* `make_thread`: HELD from the start if a domain holds it; it first
\* runs in the kernel, and goes back to user mode as every thread does.
Start(t) ==
    /\ pos[t] = "registered"
    /\ held' = [held EXCEPT ![t] = held[t] \/ Holds(t)]
    /\ pos' = [pos EXCEPT ![t] = "kernel"]
    /\ UNCHANGED <<stop, ipi, frozen, throttled, fpc, todo, timed>>

\* A CPU switches to a running thread of a throttled domain, or charges
\* it, and marks it.
SwitchIn(t) ==
    /\ pos[t] \in {"user", "kernel"}
    /\ \E d \in Above(Dom(t)) : throttled[d]
    /\ ~held[t]
    /\ held' = [held EXCEPT ![t] = TRUE]
    /\ ipi' = [ipi EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<pos, stop, frozen, throttled, fpc, todo, timed>>

Thread(t) ==
    \/ Enter(t) \/ Work(t) \/ WaitEnds(t) \/ Return(t) \/ Look(t) \/ Park(t)
    \/ Recheck(t) \/ Make(t) \/ Start(t) \/ SwitchIn(t)

----------------------------------------------------------------------------
(* The freezer (`set_frozen`), one for each domain.                        *)

Freeze(d) ==
    /\ fpc[d] = "idle"
    /\ frozen' = [frozen EXCEPT ![d] = TRUE]
    /\ fpc' = [fpc EXCEPT ![d] = "marking"]
    /\ todo' = [todo EXCEPT ![d] = {t \in Under(d) : pos[t] # "unborn"}]
    /\ UNCHANGED <<pos, held, stop, ipi, throttled, timed>>

\* HELD, then an interrupt to a thread that runs.
Mark(d) ==
    /\ fpc[d] = "marking"
    /\ IF todo[d] = {}
       THEN /\ fpc' = [fpc EXCEPT ![d] = "waiting"]
            /\ UNCHANGED <<held, ipi, todo>>
       ELSE \E t \in todo[d] :
                /\ held' = [held EXCEPT ![t] = TRUE]
                /\ ipi' = [ipi EXCEPT ![t] = pos[t] \in Running]
                /\ todo' = [todo EXCEPT ![d] = @ \ {t}]
                /\ UNCHANGED fpc
    /\ UNCHANGED <<pos, stop, frozen, throttled, timed>>

\* Every thread of the domain is parked, waiting in the kernel, or gone.
Report(d) ==
    /\ fpc[d] = "waiting"
    /\ \A t \in Under(d) : pos[t] \in {"unborn", "parked", "waiting", "dead"}
    /\ fpc' = [fpc EXCEPT ![d] = "reported"]
    /\ UNCHANGED <<pos, held, stop, ipi, frozen, throttled, todo, timed>>

\* The mark goes, and the parked threads of the domain and below it that
\* no other freeze holds are woken: each looks again, and one a throttle
\* holds waits on with a deadline. One that a frozen domain above still
\* holds is not woken, so that thawing a child does not keep its parent's
\* freeze from being reported.
Thaw(d) ==
    /\ fpc[d] \in {"waiting", "reported"}
    /\ frozen' = [frozen EXCEPT ![d] = FALSE]
    /\ fpc' = [fpc EXCEPT ![d] = "idle"]
    /\ WakeUnfrozen(d, frozen')
    /\ UNCHANGED <<held, stop, ipi, throttled, todo, timed>>

----------------------------------------------------------------------------
(* The CPU quota.                                                          *)

\* A thread of the domain, or of one below it, ran the quota out as it
\* was charged: the domain is throttled and that thread marked.
Exhaust(d) ==
    /\ Throttles
    /\ ~throttled[d]
    /\ \E t \in Under(d) :
        /\ pos[t] \in {"user", "kernel"}
        /\ throttled' = [throttled EXCEPT ![d] = TRUE]
        /\ held' = [held EXCEPT ![t] = TRUE]
        /\ ipi' = [ipi EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<pos, stop, frozen, fpc, todo, timed>>

\* The next period: the mark goes, and the waits with a deadline time out:
\* each such thread of the domain and below it looks again. A thread that
\* parked while a freeze held it waits with no deadline and sleeps on;
\* the thaw wakes it.
Refill(d) ==
    /\ throttled[d]
    /\ throttled' = [throttled EXCEPT ![d] = FALSE]
    /\ pos' = [t \in Threads |-> IF t \in Under(d) /\ pos[t] = "parked" /\ timed[t]
                                THEN "woken" ELSE pos[t]]
    /\ UNCHANGED <<held, stop, ipi, frozen, fpc, todo, timed>>

\* `set_cpu` gives the domain a larger quota or none, so it has time
\* left in its period: the mark goes, and the threads of the domain and
\* below it that no freeze holds are woken (`release`), as by a thaw.
Raise(d) ==
    /\ throttled[d]
    /\ throttled' = [throttled EXCEPT ![d] = FALSE]
    /\ WakeUnfrozen(d, frozen)
    /\ UNCHANGED <<held, stop, ipi, frozen, fpc, todo, timed>>

----------------------------------------------------------------------------
(* A stop: `kill -9`, the domain's `stop`, or the out-of-memory policy.    *)

\* The flag, then a wake: a parked thread or one waiting in the kernel
\* goes on, and one in user mode is interrupted.
Stop(t) ==
    /\ ~stop[t]
    /\ pos[t] \notin {"unborn", "dead"}
    /\ stop' = [stop EXCEPT ![t] = TRUE]
    /\ pos' = [pos EXCEPT ![t] = CASE pos[t] = "parked" -> "woken"
                                   [] pos[t] = "waiting" -> "boundary"
                                   [] OTHER -> pos[t]]
    /\ ipi' = [ipi EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<held, frozen, throttled, fpc, todo, timed>>

----------------------------------------------------------------------------

Next ==
    \/ \E t \in Threads : Thread(t) \/ Stop(t)
    \/ \E d \in Domains : Freeze(d) \/ Mark(d) \/ Report(d) \/ Thaw(d)
                          \/ Exhaust(d) \/ Refill(d) \/ Raise(d)

\* An interrupt reaches the thread; the kernel's work ends; marking ends;
\* a period ends; a CPU charges or switches to a running thread. A thread
\* in user mode with no interrupt on its way may stay there, and a wait in
\* the kernel may never end: only a stop ends it for sure. The freezer
\* looks every millisecond, so it reports a freeze that is ready to be
\* reported again and again (strong fairness): a thread that keeps waking
\* in the kernel and waiting again is caught waiting.
Fairness ==
    /\ \A t \in Threads :
        /\ WF_vars(Enter(t) /\ ipi[t])
        /\ WF_vars(Work(t) /\ pos'[t] = "boundary")
        /\ WF_vars(WaitEnds(t) /\ stop[t])
        /\ WF_vars(Return(t)) /\ WF_vars(Look(t)) /\ WF_vars(Park(t))
        /\ WF_vars(Recheck(t))
        /\ WF_vars(Start(t)) /\ WF_vars(SwitchIn(t))
    /\ \A d \in Domains : WF_vars(Mark(d)) /\ SF_vars(Report(d)) /\ WF_vars(Refill(d))

Spec == Init /\ [][Next]_vars /\ Fairness

----------------------------------------------------------------------------
(* Properties.                                                             *)

\* While a freeze is reported, no thread it holds runs in user mode.
FrozenStill ==
    \A d \in Domains : fpc[d] = "reported" => \A t \in Under(d) : pos[t] # "user"

\* A parked thread is held by a domain, or has been woken to look again.
ParkedIsHeld == \A t \in Threads : pos[t] = "parked" => Holds(t) /\ held[t]

\* A freeze that stays is reported.
FreezeEnds ==
    \A d \in Domains : (fpc[d] = "waiting") ~> (fpc[d] # "waiting")

\* A thread that nothing holds does not stay parked.
NoneLeftParked ==
    \A t \in Threads : (pos[t] = "parked" /\ ~Holds(t)) ~> (pos[t] # "parked")

\* A thread asked to stop ends.
StopEnds == \A t \in Threads : stop[t] ~> (pos[t] = "dead")
=============================================================================
