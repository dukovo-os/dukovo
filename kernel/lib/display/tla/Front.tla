\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

---------------------------- MODULE Front ----------------------------
(* Who is in front, with Phase 22a's two moves (ADR 1122): RECALL, by which a
   holder takes back the front it lent, and ATTENTION_PASS, by which the
   holder the secure key raised passes the raise to its borrower.

   Holders: consoled (the attention file's holder), sessiond, and two
   window servers. The kernel's log is under the stack and is in front
   while the stack is empty. Each holder may end at any time and come back
   (a service started again). sessiond's own rule is modelled too: it lends
   to a window server only while that session is unlocked, and it locks a
   session only once the session is not in front. The model checks that the
   kernel's rules let it keep that promise whatever ends or is pressed. *)
EXTENDS Naturals, Sequences

CONSTANTS C, S, W1, W2, Log, MaxDepth
Ws == {W1, W2}
Holders == {C, S} \cup Ws

VARIABLES stack,    \* the holders stacked over the log, the one in front last
          raised,   \* the holder the secure key raised (or passed to), or Log for none
          alive,    \* the holders whose process runs
          locked,   \* the sessions this sessiond locked (it shows their lock screen)
          open,     \* the sessions this sessiond unlocked with a password and may lend to
          deciding, \* the sessions sessiond has decided to lock (secure screen, idle, lid) but not yet locked
          pressed,  \* the last move was a press of the secure key
          takenBack \* consoled's raise took the raise back from sessiond (EVENT_ATTENTION's flag)

vars == <<stack, raised, alive, locked, open, deciding, pressed, takenBack>>

Stacked(h) == \E i \in 1..Len(stack) : stack[i] = h
Pos(h) == CHOOSE i \in 1..Len(stack) : stack[i] = h
Top == stack[Len(stack)]
Front == IF raised # Log THEN raised
         ELSE IF stack = << >> THEN Log ELSE Top
Remove(s, h) == [i \in 1..(Len(s) - 1) |->
                   IF i < CHOOSE j \in 1..Len(s) : s[j] = h THEN s[i] ELSE s[i + 1]]
Upto(s, n) == [i \in 1..n |-> s[i]]

Init == /\ stack = << >>
        /\ raised = Log
        /\ alive = Holders
        /\ locked = {}
        /\ open = {}
        /\ deciding = {}
        /\ pressed = FALSE
        /\ takenBack = FALSE

(* The log gives way only while nothing is stacked and nothing raised; only
   the system's services draw unlent (a window server draws only when lent). *)
LeaveLog(h) == /\ h \in {C, S} /\ h \in alive
               /\ stack = << >> /\ raised = Log
               /\ stack' = <<h>>
               /\ UNCHANGED <<raised, alive, locked, open, deciding>>

(* LEND: the holder in front lends to one that is not stacked. consoled
   lends only to sessiond; sessiond only to an unlocked session's server. *)
Lend(h, b) == /\ raised = Log /\ stack # << >> /\ Top = h
              /\ b \in alive /\ ~Stacked(b) /\ Len(stack) < MaxDepth
              /\ \/ h = C /\ b = S
                 \/ h = S /\ b \in open /\ b \notin deciding
              /\ stack' = Append(stack, b)
              /\ UNCHANGED <<raised, alive, locked, open, deciding>>

(* RETURN: the borrower in front gives it back. *)
GiveBack(h) == /\ raised = Log /\ stack # << >> /\ Top = h /\ Len(stack) > 1
               /\ stack' = Upto(stack, Len(stack) - 1)
               /\ UNCHANGED <<raised, alive, locked, open, deciding>>

(* RECALL (new): a stacked holder with something over it takes the front
   back from all of them. Nothing moves while another holder is raised;
   the raised holder itself may recall (the secure screen's Lock). *)
MayRecall(h) == raised \in {Log, h}
Recall(h) == /\ Stacked(h) /\ Pos(h) < Len(stack)
             /\ MayRecall(h)
             /\ stack' = Upto(stack, Pos(h))
             /\ UNCHANGED <<raised, alive, locked, open, deciding>>

(* The secure key: raises consoled; while the raise is passed, gives it
   back to consoled (a hung sessiond cannot keep it). *)
Key == /\ C \in alive
       /\ raised' = C
       /\ UNCHANGED <<stack, alive, locked, open, deciding>>

(* ATTENTION_PASS (new): consoled, raised by the key, passes the raise to
   the holder it names, sessiond, which must be directly over it. A raise
   that was passed is not passed again. *)
Pass(h) == /\ h = C /\ raised = C /\ Stacked(C) /\ Pos(C) < Len(stack)
           /\ stack[Pos(C) + 1] = S
           /\ raised' = S
           /\ UNCHANGED <<stack, alive, locked, open, deciding>>

(* ATTENTION_END: the raised holder is done. sessiond, having decided to
   lock a session that is still stacked, recalls before it lowers whenever
   the kernel lets it; it lowers first only if it may not recall. *)
Lower(h) == /\ raised = h
            /\ h = S => \/ ~\E w \in deciding : Stacked(w)
                        \/ ~MayRecall(S)
            \* consoled, raised by a press that took the raise back from
            \* sessiond, recalls console 7 before its menu can end.
            /\ h = C => \/ ~takenBack
                        \/ ~(Stacked(C) /\ Pos(C) < Len(stack))
            /\ raised' = Log
            /\ UNCHANGED <<stack, alive, locked, open, deciding>>

(* sessiond decides, on its secure screen (a passed raise), to lock an open
   session: Lock or Switch user. In the same step it recalls the session's
   server if the kernel lets it (idle and the lid recall at once too). *)
Decide(w) == /\ S \in alive /\ raised = S /\ w \in open /\ w \notin deciding
             /\ deciding' = deciding \cup {w}
             /\ stack' = IF Stacked(w) /\ MayRecall(S) /\ Pos(S) < Len(stack)
                         THEN Upto(stack, Pos(S)) ELSE stack
             /\ UNCHANGED <<raised, alive, locked, open>>

(* sessiond locks a session only once that session's server is not
   stacked: it recalls first, or waits while another holder is raised. *)
Lock(w) == /\ S \in alive /\ w \notin locked /\ ~Stacked(w)
           /\ locked' = locked \cup {w}
           /\ open' = open \ {w}
           /\ deciding' = deciding \ {w}
           /\ UNCHANGED <<stack, raised, alive>>

(* The person's right password (a sign-in or an unlock), typed on
   sessiond's own screen while sessiond is in front. *)
Unlock(w) == /\ S \in alive /\ Front = S /\ w \notin open
             /\ open' = open \cup {w}
             /\ locked' = locked \ {w}
             /\ UNCHANGED <<stack, raised, alive, deciding>>

(* A holder ends: it leaves the stack wherever it is, and a raise it held
   ends. A sessiond that ends forgets nothing that matters: the new one
   locks every session (section 4.16). *)
End(h) == /\ h \in alive
          /\ alive' = alive \ {h}
          /\ stack' = IF Stacked(h) THEN Remove(stack, h) ELSE stack
          /\ raised' = IF raised = h THEN Log ELSE raised
          /\ locked' = IF h = S THEN {} ELSE locked
          /\ open' = IF h = S THEN {} ELSE open
          /\ deciding' = IF h = S THEN {} ELSE deciding

(* A service started again. A new consoled stands under (ADR 0716). *)
Start(h) == /\ h \notin alive
            /\ alive' = alive \cup {h}
            /\ stack' = IF h = C /\ stack # << >> /\ Len(stack) < MaxDepth
                        THEN <<C>> \o stack ELSE stack
            /\ UNCHANGED <<raised, locked, open, deciding>>

Next == \/ /\ Key /\ pressed' = TRUE
           /\ takenBack' = (raised = S \/ (raised = C /\ takenBack))
        \/ /\ \E h \in Holders :
                 \/ /\ Recall(h) /\ takenBack' = (takenBack /\ h # C)
                 \/ /\ Lower(h) \/ End(h)
                    /\ takenBack' = (takenBack /\ h # C)
                 \/ /\ LeaveLog(h) \/ GiveBack(h) \/ Pass(h) \/ Start(h)
                    /\ UNCHANGED takenBack
           /\ pressed' = FALSE
        \/ /\ \/ \E h, b \in Holders : Lend(h, b)
              \/ \E w \in Ws : Decide(w) \/ Lock(w) \/ Unlock(w)
           /\ pressed' = FALSE /\ UNCHANGED takenBack

Spec == Init /\ [][Next]_vars

TypeOK == /\ \A i \in 1..Len(stack) : stack[i] \in Holders
          /\ raised \in Holders \cup {Log}
          /\ locked \subseteq Ws /\ open \subseteq Ws
          /\ locked \cap open = {}

(* Each holder is stacked once at most. *)
OnceEach == \A i, j \in 1..Len(stack) : i # j => stack[i] # stack[j]

(* A locked session's window server is never in front. *)
LockedHidden == \A w \in locked : Front # w

(* A press of the secure key always puts consoled in front. *)
KeyReachesConsoled == pressed => Front = C

(* A window server is never raised: the raise goes to consoled, or by a
   pass to sessiond. *)
RaiseSafe == raised \in {Log, C, S}

(* A session sessiond has decided to lock is never in front again, not even
   for a moment between the decision and the lock. *)
DecidedHidden == Front \notin deciding

(* Only a session opened with a password is ever stacked over sessiond. *)
StackedOpen == \A w \in Ws : (Stacked(w) /\ Stacked(S) /\ Pos(S) < Pos(w)) => w \in open \/ ~(S \in alive)

(* Only the holder in front reads input: a window server reads only when
   it is the front, so a locked session's programs hear nothing. *)
Invariants == TypeOK /\ OnceEach /\ LockedHidden /\ KeyReachesConsoled /\ RaiseSafe /\ StackedOpen /\ DecidedHidden
=============================================================================
