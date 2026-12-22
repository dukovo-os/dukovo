\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

----------------------------- MODULE Standstill -----------------------------
(***************************************************************************)
(* A model of how the CPUs of a sleeping machine stop the kernel's clock  *)
(* and start it again (kernel/hal/src/standstill.rs `Rounds`, with        *)
(* kernel/arch/x86_64/src/standstill.rs `ask`, `join`, `give_up` and      *)
(* `leave`, ADR 1181).                                                     *)
(*                                                                         *)
(* The word is a record: the round's number, its phase, how many CPUs      *)
(* have joined and how often one has. Each step below is one atomic       *)
(* access to it, or work on one CPU between two of them. All accesses are  *)
(* sequentially consistent, so the interleaving covers every execution.   *)
(*                                                                         *)
(* A CPU `runs` until its idle loop finds a round that gathers. Then it   *)
(* disarms its timer, and a follower joins with a compare-and-swap, of     *)
(* which reading the word is left out: one that fails reads it again. The *)
(* leader reads the word, notes the counter if all others have joined, and *)
(* changes the word if it is still the one it read. A CPU that fails to    *)
(* join arms its timer and runs. One that joined `rests` until it is       *)
(* interrupted, and then leaves the round before anything else runs on it: *)
(* the first to find the clock standing starts it, and the others wait.    *)
(*                                                                         *)
(* The thread that asks for the rounds runs on the leader, and asks again  *)
(* once the round before is over, up to `MaxRounds` times; it, or the      *)
(* leader once the time to gather is up, gives a round up at any moment    *)
(* while the leader runs. In the kernel the thread may do so from another  *)
(* CPU too, which is one that runs all the same: `giver` is any CPU.       *)
(*                                                                         *)
(* An interrupt reaches a CPU that rests at any moment, `Interrupts` times *)
(* in all, which bounds how often one joins; the interrupts the CPUs send  *)
(* one another as the clock starts and as a round is given up are          *)
(* `called`.                                                               *)
(*                                                                         *)
(* StandsAtRest says no CPU runs while the clock stands. NothingMissed    *)
(* says none has run since the counter was noted, so that no reading of    *)
(* the clock was later than where it stands. Armed says a CPU that runs    *)
(* has its timer. AllLeave and RoundsEnd say that once an interrupt comes, *)
(* every CPU runs again and the round is over. NothingMissed fails if the *)
(* leader notes the counter after it changes the word, and if the word     *)
(* does not count the joins (JoinsCounted = FALSE): a CPU can then leave,  *)
(* read the clock and join again between the leader's two accesses.        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    CPUs,
    Leader,
    MaxRounds,
    Interrupts,
    JoinsCounted

Followers == CPUs \ {Leader}

VARIABLES
    word,       \* round, phase, joined, joins
    pc,         \* what each CPU does
    mine,       \* the round each CPU is in, 0 for none
    armed,      \* the CPUs whose timer is armed
    called,     \* the CPUs with an interrupt from another CPU on its way
    left,       \* how many interrupts of devices are left
    seen,       \* the word the leader read
    ranSince    \* whether a CPU ran since the leader noted the counter

vars == <<word, pc, mine, armed, called, left, seen, ranSince>>

Phases == {"runs", "gathers", "stands", "starts"}
States == {"runs", "joins", "reads", "notes", "stops", "fails", "rests", "leaves", "starts"}

Word == [round : 0..MaxRounds, phase : Phases, joined : Nat, joins : Nat]

TypeOK ==
    /\ word \in Word
    /\ word.joined <= Cardinality(Followers)
    /\ pc \in [CPUs -> States]
    /\ mine \in [CPUs -> 0..MaxRounds]
    /\ armed \subseteq CPUs
    /\ called \subseteq CPUs
    /\ left \in 0..Interrupts
    /\ ranSince \in BOOLEAN

Init ==
    /\ word = [round |-> 0, phase |-> "runs", joined |-> 0, joins |-> 0]
    /\ pc = [c \in CPUs |-> "runs"]
    /\ mine = [c \in CPUs |-> 0]
    /\ armed = CPUs
    /\ called = {}
    /\ left = Interrupts
    /\ seen = word
    /\ ranSince = FALSE

\* The leader's thread asks for a round, once the one before is over.
Ask ==
    /\ pc[Leader] = "runs"
    /\ word.phase = "runs"
    /\ word.round < MaxRounds
    /\ word' = [round |-> word.round + 1, phase |-> "gathers", joined |-> 0, joins |-> 0]
    /\ called' = called \cup Followers
    /\ UNCHANGED <<pc, mine, armed, left, seen, ranSince>>

\* A CPU that runs gives the round up.
GiveUp(giver) ==
    /\ pc[giver] = "runs"
    /\ word.phase = "gathers"
    /\ word' = [word EXCEPT !.phase = "runs", !.joined = 0]
    /\ called' = called \cup (CPUs \ {giver})
    /\ UNCHANGED <<pc, mine, armed, left, seen, ranSince>>

\* The idle loop of CPU c finds a round that gathers: the timer goes.
Begin(c) ==
    /\ pc[c] = "runs"
    /\ word.phase = "gathers"
    /\ mine' = [mine EXCEPT ![c] = word.round]
    /\ armed' = armed \ {c}
    /\ pc' = [pc EXCEPT ![c] = IF c = Leader THEN "reads" ELSE "joins"]
    /\ UNCHANGED <<word, called, left, seen, ranSince>>

\* A follower joins, if its round still gathers. The last calls the leader.
Join(c) ==
    /\ pc[c] = "joins"
    /\ IF word.round = mine[c] /\ word.phase = "gathers"
       THEN /\ word' = [word EXCEPT !.joined = @ + 1,
                                    !.joins = IF JoinsCounted THEN @ + 1 ELSE @]
            /\ called' = IF word'.joined = Cardinality(Followers)
                         THEN called \cup {Leader} ELSE called
            /\ pc' = [pc EXCEPT ![c] = "rests"]
       ELSE /\ pc' = [pc EXCEPT ![c] = "fails"]
            /\ UNCHANGED <<word, called>>
    /\ UNCHANGED <<mine, armed, left, seen, ranSince>>

\* The leader reads the word.
Read ==
    /\ pc[Leader] = "reads"
    /\ seen' = word
    /\ pc' = [pc EXCEPT ![Leader] =
                IF /\ word.round = mine[Leader]
                   /\ word.phase = "gathers"
                   /\ word.joined = Cardinality(Followers)
                THEN "notes" ELSE "fails"]
    /\ UNCHANGED <<word, mine, armed, called, left, ranSince>>

\* It notes the counter: whoever runs now may read the clock later on.
Note ==
    /\ pc[Leader] = "notes"
    /\ ranSince' = \E c \in Followers : pc[c] /= "rests" /\ pc[c] /= "leaves"
    /\ pc' = [pc EXCEPT ![Leader] = "stops"]
    /\ UNCHANGED <<word, mine, armed, called, left, seen>>

\* It makes the clock stand, unless the word has changed.
Stop ==
    /\ pc[Leader] = "stops"
    /\ IF word = seen
       THEN /\ word' = [word EXCEPT !.phase = "stands"]
            /\ pc' = [pc EXCEPT ![Leader] = "rests"]
       ELSE /\ pc' = [pc EXCEPT ![Leader] = "fails"]
            /\ UNCHANGED word
    /\ UNCHANGED <<mine, armed, called, left, seen, ranSince>>

\* A CPU that did not join arms its timer and runs on.
Fail(c) ==
    /\ pc[c] = "fails"
    /\ armed' = armed \cup {c}
    /\ mine' = [mine EXCEPT ![c] = 0]
    /\ pc' = [pc EXCEPT ![c] = "runs"]
    /\ ranSince' = TRUE
    /\ UNCHANGED <<word, called, left, seen>>

\* An interrupt of a device, or from another CPU, wakes a CPU.
Interrupt(c) ==
    /\ pc[c] = "rests"
    /\ left > 0
    /\ left' = left - 1
    /\ pc' = [pc EXCEPT ![c] = "leaves"]
    /\ UNCHANGED <<word, mine, armed, called, seen, ranSince>>

Called(c) ==
    /\ c \in called
    /\ pc[c] \in {"rests", "runs"}
    /\ called' = called \ {c}
    /\ pc' = [pc EXCEPT ![c] = IF @ = "rests" THEN "leaves" ELSE @]
    /\ UNCHANGED <<word, mine, armed, left, seen, ranSince>>

\* CPU c is out of the round, and the clock runs.
Runs(c) ==
    /\ armed' = armed \cup {c}
    /\ mine' = [mine EXCEPT ![c] = 0]
    /\ pc' = [pc EXCEPT ![c] = "runs"]
    /\ ranSince' = TRUE

\* A CPU that woke leaves its round. It waits while another starts the
\* clock.
Leave(c) ==
    /\ pc[c] = "leaves"
    /\ \/ /\ word.round /= mine[c] \/ word.phase = "runs"
          /\ Runs(c)
          /\ UNCHANGED word
       \/ /\ word.round = mine[c] /\ word.phase = "gathers"
          /\ word' = [word EXCEPT !.joined = @ - 1]
          /\ Runs(c)
       \/ /\ word.round = mine[c] /\ word.phase = "stands"
          /\ word' = [word EXCEPT !.phase = "starts"]
          /\ pc' = [pc EXCEPT ![c] = "starts"]
          /\ UNCHANGED <<armed, mine, ranSince>>
    /\ UNCHANGED <<called, left, seen>>

\* It starts the clock, and interrupts the others.
Start(c) ==
    /\ pc[c] = "starts"
    /\ word' = [word EXCEPT !.phase = "runs", !.joined = 0, !.joins = 0]
    /\ called' = called \cup (CPUs \ {c})
    /\ Runs(c)
    /\ UNCHANGED <<left, seen>>

Next ==
    \/ Ask
    \/ Read
    \/ Note
    \/ Stop
    \/ \E c \in CPUs :
        \/ GiveUp(c) \/ Begin(c) \/ Fail(c)
        \/ Interrupt(c) \/ Called(c) \/ Leave(c) \/ Start(c)
    \/ \E c \in Followers : Join(c)

\* Every CPU goes on, and an interrupt sent arrives. Interrupts of devices
\* come or do not: `Interrupt` has no fairness but for RoundsEnd's sake,
\* which says what happens once one has come.
Fairness ==
    /\ WF_vars(Read) /\ WF_vars(Note) /\ WF_vars(Stop)
    /\ \A c \in CPUs :
        /\ WF_vars(Fail(c)) /\ WF_vars(Called(c)) /\ WF_vars(Leave(c)) /\ WF_vars(Start(c))
    /\ \A c \in Followers : WF_vars(Join(c))

Spec == Init /\ [][Next]_vars /\ Fairness

Standing == word.phase \in {"stands", "starts"}

StandsAtRest == Standing => \A c \in CPUs : pc[c] \in {"rests", "leaves", "starts"}
NothingMissed == Standing => ~ranSince
Armed == \A c \in CPUs : pc[c] = "runs" => c \in armed
OneStarts == Cardinality({c \in CPUs : pc[c] = "starts"}) <= 1

\* A CPU that wakes runs again, whatever the others do.
AllLeave == \A c \in CPUs : pc[c] = "leaves" ~> pc[c] = "runs"
\* Once a CPU is awake while the clock stands, the round ends, and every
\* other CPU leaves it.
RoundsEnd ==
    \A c \in CPUs :
        (Standing /\ pc[c] \in {"leaves", "starts"})
            ~> (\A d \in CPUs : pc[d] /= "rests" \/ word.phase /= "stands")
=============================================================================
