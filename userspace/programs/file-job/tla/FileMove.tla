\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

------------------------------- MODULE FileMove -------------------------------
(***************************************************************************)
(* A model of a move of files from one drive to another, with power cuts,  *)
(* Stop, going on and undo anywhere (ADR 1224; userspace/programs/file-job,*)
(* its copy and move modules).                                             *)
(*                                                                         *)
(* The job copies each file under a part name beside its place, gives it   *)
(* its real name, writes the target drive out, and only then removes the   *)
(* originals, each only if it is as it was when it was copied. A file that *)
(* was at the real name goes to the target's Trash first. On a drive that  *)
(* can be taken out (`Batch`), a copy gets its real name only once it is   *)
(* written out.                                                            *)
(*                                                                         *)
(* A drive keeps names and data in memory until it is written out. A power *)
(* cut leaves the names as they were at some moment since the last time    *)
(* (a filesystem writes its names in order), and of each file's data that  *)
(* was not written out either all or a torn part.                          *)
(*                                                                         *)
(* After a cut or a Stop the person goes on, which is the same job again.  *)
(* It takes nothing for granted of what it finds: a file at the target     *)
(* that holds the same bytes is left there and not copied, and any other   *)
(* goes to the Trash. After a Stop or the end the person may undo: a job   *)
(* the other way about, of what the job did as it noted it step by step,   *)
(* and never of what else has the same name. A copy it made is moved back; *)
(* a file it found there already is copied back and stays; and what it put *)
(* in the Trash comes out of it again.                                     *)
(*                                                                         *)
(* The person's programs write new versions of a file meanwhile, on either *)
(* drive, and are taken to write them out. The look at an original and its *)
(* removal are one step here: they are two calls one after the other in    *)
(* the code, and no call does both.                                        *)
(*                                                                         *)
(* The checks, in every state: the newest version of each file is whole in *)
(* a place the person can reach, under its name or in a Trash; so is a     *)
(* file that was at the target before; and until the power is cut no torn  *)
(* file has a real name, on a drive that can be taken out never. A job     *)
(* that is not stopped, cut or met by a new version ends with every file   *)
(* at the target alone, and its undo with both drives as they were.        *)
(*                                                                         *)
(* With `SyncFirst` FALSE the originals go before the target is written    *)
(* out, with `LookAgain` FALSE an original is removed though it changed,   *)
(* and with `Compare` FALSE a job that goes on takes a file at the target  *)
(* for its copy without reading it: TLC finds a lost file in each. With    *)
(* `ByNotes` FALSE an undo moves back whatever has a file's name, and TLC   *)
(* finds one that was at the target before, moved away (configurations     *)
(* `ob test tla` does not run).                                            *)
(*                                                                         *)
(* Not in it, and held by the program's own tests alone: a drive that      *)
(* cannot be written out, after which every original of it has to stay; a  *)
(* name that is taken and waits for the person's answer while others go    *)
(* on, and what comes to that name meanwhile; a copy that takes several    *)
(* steps, with the original changed between two of them; and a drive of    *)
(* another computer, which gives files other numbers and leads to one      *)
(* folder by two ways.                                                     *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS
    N,          \* how many files are moved
    MaxEdits,   \* new versions the person's programs write
    MaxCuts,    \* power cuts
    MaxAgain,   \* times the person undoes
    Batch,      \* whether a copy is written out before it gets its name
    SyncFirst,  \* whether the target is written out before originals go
    LookAgain,  \* whether an original that changed is kept
    Compare,    \* whether a file that is there is read before it is taken
    ByNotes,    \* whether an undo goes by what the job noted
    None,       \* nothing (a model value)
    Torn,       \* the bytes of a file a power cut tore (a model value)
    Old         \* the bytes of a file that was at the target (a model value)

Files == 1..N
Drives == {1, 2}
Versions == 0..MaxEdits
Contents == Versions \cup {Torn, Old}

\* A file on a drive: what it holds and whether that is written out.
Held == [holds : Contents, out : BOOLEAN]
Written(v) == [holds |-> v, out |-> TRUE]
InMemory(v) == [holds |-> v, out |-> FALSE]

\* The names of a drive: each file's own, the part's beside it, and what
\* its Trash has of it.
Names == [real : [Files -> Held \cup {None}], part : [Files -> Held \cup {None}],
          trash : [Files -> SUBSET Held]]

VARIABLES
    names,   \* the names of each drive, as the running system sees them
    past,    \* each drive's names at every moment since it was written out
    newest,  \* the newest version of each file
    from,    \* the drive the job moves files from
    pc,      \* "copy", "written", "name", "sync", "remove", "back", "done",
             \* "stopped" or "cut"
    at,      \* the file the job is at
    seen,    \* the version of each original as the job copied it, or None
    task,    \* what the job does with each file: "move", "copy" or "none"
    did,     \* what it noted of each: "nothing", "made" its copy, "found" it
    trashed, \* whether it put a file that had the name in the Trash
    whole,   \* whether an undo ran without a Stop
    edits, cuts, again,
    wascut,  \* whether the power was ever cut
    had      \* the files that had another in their place at the start

notes == <<task, did, trashed, whole>>
vars == <<names, past, newest, from, pc, at, seen, notes, edits, cuts, again, wascut, had>>
to == 3 - from

Empty == [f \in Files |-> None]

Init ==
    /\ had \in SUBSET Files
    /\ names = [d \in Drives |->
          [real |-> IF d = 1 THEN [f \in Files |-> Written(0)]
                    ELSE [f \in Files |-> IF f \in had THEN Written(Old) ELSE None],
           part |-> Empty, trash |-> [f \in Files |-> {}]]]
    /\ past = [d \in Drives |-> {names[d]}]
    /\ newest = [f \in Files |-> 0]
    /\ from = 1 /\ pc = "copy" /\ at = 1 /\ seen = Empty
    /\ task = [f \in Files |-> "move"] /\ did = [f \in Files |-> "nothing"]
    /\ trashed = [f \in Files |-> FALSE] /\ whole = TRUE
    /\ edits = 0 /\ cuts = 0 /\ again = 0 /\ wascut = FALSE

\* The drive `d` has the names `n` from here on, not yet written out.
Changes(d, n) ==
    /\ names' = [names EXCEPT ![d] = n]
    /\ past' = [past EXCEPT ![d] = @ \cup {n}]

\* What is on drive `d`, all of it written out.
Out(n) ==
    LET safe(h) == IF h = None THEN None ELSE [h EXCEPT !.out = TRUE]
    IN [real |-> [f \in Files |-> safe(n.real[f])],
        part |-> [f \in Files |-> safe(n.part[f])],
        trash |-> [f \in Files |-> {safe(h) : h \in n.trash[f]}]]

WritesOut(d) ==
    /\ names' = [names EXCEPT ![d] = Out(@)]
    /\ past' = [past EXCEPT ![d] = {Out(names[d])}]

-----------------------------------------------------------------------------
\* The job's steps.

\* The job is done with file `f`: the next, or the next part of its work.
Next1(f) == IF f < N THEN /\ at' = f + 1 /\ pc' = pc
            ELSE /\ at' = 1
                 /\ pc' = CASE pc = "copy" -> (IF Batch THEN "written" ELSE "name")
                            [] pc = "name" -> (IF SyncFirst THEN "sync" ELSE "remove")
                            [] pc = "remove" -> (IF again > 0 THEN "back" ELSE "done")
                            [] pc = "back" -> "done"

\* What stands at the target is the copy already.
There(f) ==
    LET mine == names[from].real[f] there == names[to].real[f]
    IN /\ mine # None /\ there # None
       /\ (there.holds = mine.holds \/ (~Compare /\ there.holds # Old))

\* Copies the original beside its place.
Copy ==
    /\ pc = "copy"
    /\ LET original == names[from].real[at] IN
       CASE original = None \/ task[at] = "none" -> UNCHANGED <<names, past, seen, did>>
         [] original # None /\ task[at] # "none" /\ There(at) ->
              /\ seen' = [seen EXCEPT ![at] = original.holds]
              /\ did' = [did EXCEPT ![at] = IF @ = "nothing" THEN "found" ELSE @]
              /\ UNCHANGED <<names, past>>
         [] OTHER ->
              /\ Changes(to, [names[to] EXCEPT !.part[at] = InMemory(original.holds)])
              /\ seen' = [seen EXCEPT ![at] = original.holds]
              /\ did' = did
    /\ Next1(at)
    /\ UNCHANGED <<newest, from, task, trashed, whole, edits, cuts, again, wascut, had>>

\* On a drive that can be taken out the copies are written out first.
WriteBatch ==
    /\ pc = "written"
    /\ WritesOut(to)
    /\ pc' = "name"
    /\ UNCHANGED <<newest, from, at, seen, notes, edits, cuts, again, wascut, had>>

\* What is at the real name goes to the Trash, and then the copy takes the
\* name; the second is a rename that replaces nothing.
Name ==
    /\ pc = "name"
    /\ LET n == names[to] IN
       CASE n.part[at] = None -> Next1(at) /\ UNCHANGED <<names, past, did, trashed>>
         [] n.part[at] # None /\ n.real[at] # None ->
              /\ Changes(to, [n EXCEPT !.real[at] = None, !.trash[at] = @ \cup {n.real[at]}])
              /\ trashed' = [trashed EXCEPT ![at] = TRUE]
              /\ UNCHANGED <<at, pc, did>>
         [] OTHER ->
              /\ Changes(to, [n EXCEPT !.real[at] = n.part[at], !.part[at] = None])
              /\ did' = [did EXCEPT ![at] = "made"]
              /\ trashed' = trashed
              /\ Next1(at)
    /\ UNCHANGED <<newest, from, seen, task, whole, edits, cuts, again, wascut, had>>

Sync ==
    /\ pc = "sync"
    /\ WritesOut(to)
    /\ pc' = "remove"
    /\ UNCHANGED <<newest, from, at, seen, notes, edits, cuts, again, wascut, had>>

\* Removes the original, if it is as it was copied.
Remove ==
    /\ pc = "remove"
    /\ LET original == names[from].real[at] IN
       IF \/ original = None \/ seen[at] = None \/ task[at] # "move"
          \/ (LookAgain /\ original.holds # seen[at])
       THEN UNCHANGED <<names, past>>
       ELSE Changes(from, [names[from] EXCEPT !.real[at] = None])
    /\ Next1(at)
    /\ UNCHANGED <<newest, from, seen, notes, edits, cuts, again, wascut, had>>

\* The end of an undo: what the job had put in the Trash comes back, if
\* nothing has its name.
PutBack ==
    /\ pc = "back"
    /\ LET n == names[from]
           olds == {h \in n.trash[at] : h.holds = Old} IN
       IF trashed[at] /\ n.real[at] = None /\ olds # {}
       THEN \E h \in olds :
                Changes(from, [n EXCEPT !.real[at] = h, !.trash[at] = @ \ {h}])
       ELSE UNCHANGED <<names, past>>
    /\ Next1(at)
    /\ UNCHANGED <<newest, from, seen, notes, edits, cuts, again, wascut, had>>

Works == Copy \/ WriteBatch \/ Name \/ Sync \/ Remove \/ PutBack
Working == pc \in {"copy", "written", "name", "sync", "remove", "back"}

-----------------------------------------------------------------------------
\* What happens to it.

\* The person presses Stop: the parts go.
Stop ==
    /\ Working
    /\ Changes(to, [names[to] EXCEPT !.part = Empty])
    /\ pc' = "stopped"
    /\ whole' = (again = 0)
    /\ UNCHANGED <<newest, from, at, seen, task, did, trashed, edits, cuts, again, wascut, had>>

\* A program of the person's writes a new version, and writes it out with
\* its name, as fsync(2) does, and so with every name made before it: of
\* the moments a cut may leave, those with the file under that name stay.
Edit ==
    /\ edits < MaxEdits
    /\ \E d \in Drives, f \in Files :
        /\ names[d].real[f] # None
        /\ names[d].real[f].holds = newest[f]
        /\ LET new(n) == [n EXCEPT !.real[f] = Written(newest[f] + 1)]
               named(n) == n.real[f] # None /\ n.real[f].holds = newest[f]
           IN /\ names' = [names EXCEPT ![d] = new(@)]
              /\ past' = [past EXCEPT ![d] = {new(n) : n \in {m \in @ : named(m)}}]
        /\ newest' = [newest EXCEPT ![f] = @ + 1]
    /\ edits' = edits + 1
    /\ UNCHANGED <<from, pc, at, seen, notes, cuts, again, wascut, had>>

\* What a cut leaves of the names `n`: each file's data that was not
\* written out is whole or torn.
Left(n) ==
    LET ends(h) == IF h = None THEN {None}
                   ELSE IF h.out THEN {h} ELSE {Written(h.holds), Written(Torn)}
        every(g) == {k \in [Files -> UNION {ends(g[f]) : f \in Files}] :
                        \A f \in Files : k[f] \in ends(g[f])}
        \* What is in a Trash was there before the job, or a version that
        \* the job found: the data of both is on the disk or, at worst, torn.
        kept(s) == {{Written(h.holds) : h \in {x \in s : x.out}} \cup t :
                        t \in SUBSET {Written(h.holds) : h \in {x \in s : ~x.out}}}
        trashes == {k \in [Files -> UNION {kept(n.trash[f]) : f \in Files}] :
                        \A f \in Files : k[f] \in kept(n.trash[f])}
    IN {[real |-> r, part |-> p, trash |-> t] :
            r \in every(n.real), p \in every(n.part), t \in trashes}

Cut ==
    /\ cuts < MaxCuts
    /\ \E one \in UNION {Left(n) : n \in past[1]}, two \in UNION {Left(n) : n \in past[2]} :
        /\ names' = [names EXCEPT ![1] = one, ![2] = two]
        /\ past' = [past EXCEPT ![1] = {one}, ![2] = {two}]
    /\ cuts' = cuts + 1 /\ wascut' = TRUE
    /\ pc' = "cut"
    \* What the job noted is gone with it.
    /\ did' = [f \in Files |-> "nothing"] /\ trashed' = [f \in Files |-> FALSE]
    /\ UNCHANGED <<newest, from, at, seen, task, whole, edits, again, had>>

\* The person goes on: the parts of the record go, and the job starts anew.
GoOn ==
    /\ pc \in {"cut", "stopped"}
    /\ Changes(to, [names[to] EXCEPT !.part = Empty])
    /\ pc' = "copy" /\ at' = 1 /\ seen' = Empty
    /\ UNCHANGED <<newest, from, notes, edits, cuts, again, wascut, had>>

\* The person undoes: a job back, of what this one noted.
Undo ==
    /\ pc \in {"done", "stopped"}
    /\ again < MaxAgain
    /\ Changes(to, [names[to] EXCEPT !.part = Empty])
    /\ from' = to /\ again' = again + 1
    /\ task' = [f \in Files |->
          IF ~ByNotes THEN "move"
          ELSE CASE did[f] = "made" -> "move" [] did[f] = "found" -> "copy" [] OTHER -> "none"]
    /\ did' = [f \in Files |-> "nothing"]
    /\ pc' = "copy" /\ at' = 1 /\ seen' = Empty
    /\ UNCHANGED <<newest, trashed, whole, edits, cuts, wascut, had>>

Next == Works \/ Stop \/ Edit \/ Cut \/ GoOn \/ Undo

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
TypeOK ==
    /\ names \in [Drives -> Names]
    /\ newest \in [Files -> Versions]
    /\ pc \in {"copy", "written", "name", "sync", "remove", "back", "done", "stopped", "cut"}
    /\ at \in Files
    /\ task \in [Files -> {"move", "copy", "none"}]
    /\ did \in [Files -> {"nothing", "made", "found"}]

\* Whether `v` is whole for the person on some drive, under file `f`'s name
\* or in a Trash.
Reached(f, v) ==
    \E d \in Drives :
        \/ names[d].real[f] # None /\ names[d].real[f].holds = v
        \/ \E h \in names[d].trash[f] : h.holds = v

NothingLost == \A f \in Files : Reached(f, newest[f])
OldKept == \A f \in had : Reached(f, Old)

NoHalfFile ==
    (Batch \/ ~wascut) =>
        \A d \in Drives, f \in Files :
            names[d].real[f] # None => names[d].real[f].holds # Torn

\* A job nobody met ends with every file at the target alone, and its undo
\* with everything where it was.
Moves ==
    (pc = "done" /\ edits = 0 /\ ~wascut) =>
        IF again = 0
        THEN \A f \in Files :
                /\ names[from].real[f] = None
                /\ names[to].real[f].holds = newest[f]
        ELSE whole =>
             \A f \in Files :
                /\ names[1].real[f] # None /\ names[1].real[f].holds = newest[f]
                /\ IF f \in had THEN names[2].real[f] # None /\ names[2].real[f].holds = Old
                                ELSE names[2].real[f] = None

===============================================================================
