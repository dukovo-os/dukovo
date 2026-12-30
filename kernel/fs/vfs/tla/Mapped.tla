\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

-------------------------------- MODULE Mapped --------------------------------
(***************************************************************************)
(* A model of how programs map a file's page shared while the kernel       *)
(* writes the page to its disk, takes it out of memory and cuts the file   *)
(* (ADR 1420 and 1421; kernel/fs/vfs/src/cache/windows.rs and              *)
(* kernel/radix/src/user/memory/file.rs).                                  *)
(*                                                                         *)
(* One page of one file, and places where programs may map it: each an     *)
(* address of a space, with its own regions' lock, page tables' lock and   *)
(* entry. Each CPU runs a program that stores to any place, and may hold   *)
(* any place's entry in its TLB. What a program stores is the number of    *)
(* the store, so the page's bytes only ever go up.                         *)
(*                                                                         *)
(* A fault locks its place's regions, then the file's cache, which it does *)
(* not wait for with the regions locked. It reads the page into the cache  *)
(* if it is not there. For a store it marks the page dirty and puts the    *)
(* file in the list of those to write back, and only then writes the       *)
(* entry. Mapping adds the place's window to the file's list of windows;   *)
(* unmapping clears the entry, has every CPU drop it, and takes the window *)
(* away.                                                                   *)
(*                                                                         *)
(* The kernel's thread syncs, reclaims or cuts, with the cache locked. For *)
(* each it first walks the windows, whose list it holds for the whole      *)
(* walk: a sync takes write access away, the others the entry. It has the  *)
(* CPUs drop what they hold of an entry only where it changed one, and     *)
(* before it lets go of the page tables' lock. A sync then reads the page  *)
(* twice, for its checksum and for the disk; the others drop the page.     *)
(* A sync looks only at a file in the list.                                *)
(*                                                                         *)
(* NoStaleEntry says that nothing points at a page that has left the       *)
(* cache. WritableIsDirty says that a page that could be stored to is      *)
(* marked dirty. NothingLost says that a clean page is as the disk has it. *)
(* StableBytes says that the page does not change between its checksum and *)
(* its write. SyncKeeps says that what was stored before a sync began is   *)
(* on the disk when it ends. FaultsEnd says that every fault, unmapping    *)
(* and piece of the kernel's work ends.                                    *)
(*                                                                         *)
(* Each of these breaks one of them: a checksum before the walk            *)
(* (StableBytes); a page dropped before the walk, a place mapped without a *)
(* window, or an unmap that lets go of the page tables' lock before the    *)
(* CPUs have dropped the entry (NoStaleEntry or WritableIsDirty); a fork   *)
(* that gives the child its parent's entry (WritableIsDirty); an entry     *)
(* written before the file is in the list (SyncKeeps).                     *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
    CPUs,       \* the CPUs, each running a program
    K,          \* the kernel's thread
    Places,     \* where the page may be mapped
    Stores,     \* how many stores there are
    None        \* no thread, no place

VARIABLES
    inFile,     \* whether the page lies before the file's end
    cached,     \* whether the page is in memory
    dirty,      \* whether it is marked dirty
    listed,     \* whether the file is in the list of those to write back
    mem,        \* what the page holds: the number of the last store
    disk,       \* what the disk holds
    cacheLock,  \* the thread that holds the file's cache
    windowLock, \* whether the kernel's thread holds the windows' list
    region,     \* for each place, whether it is mapped
    window,     \* for each place, whether the list has its window
    entry,      \* for each place, its entry: "no", "read" or "write"
    regions,    \* for each place, the CPU that holds its regions
    table,      \* for each place, the thread that holds its page tables
    tlb,        \* for each CPU and place, what the CPU holds of the entry
    pc,         \* for each CPU, where it is
    at,         \* for each CPU, the place its fault or unmapping is at
    job,        \* what the kernel's thread does
    step,       \* where it is
    left,       \* the windows its walk has yet to look at
    here,       \* the place its walk is at
    sum,        \* the page as its checksum was made
    want        \* the last store that had ended when the sync began

file == <<inFile, cached, dirty, listed, mem, disk>>
locks == <<cacheLock, windowLock, regions, table>>
places == <<region, window, entry, tlb>>
kernel == <<job, step, left, here, sum, want>>
vars == <<file, locks, places, pc, at, kernel>>

Access == {"no", "read", "write"}

TypeOK ==
    /\ inFile \in BOOLEAN /\ cached \in BOOLEAN /\ dirty \in BOOLEAN
    /\ listed \in BOOLEAN
    /\ mem \in 0..Stores /\ disk \in 0..Stores
    /\ cacheLock \in CPUs \cup {K, None}
    /\ windowLock \in BOOLEAN
    /\ region \in [Places -> BOOLEAN] /\ window \in [Places -> BOOLEAN]
    /\ entry \in [Places -> Access]
    /\ regions \in [Places -> CPUs \cup {None}]
    /\ table \in [Places -> CPUs \cup {K, None}]
    /\ tlb \in [CPUs -> [Places -> Access]]
    /\ pc \in [CPUs -> {"run", "load", "store", "read", "enter", "unmap", "drop", "forget"}]
    /\ at \in [CPUs -> Places \cup {None}]
    /\ job \in {"none", "sync", "reclaim", "cut"}
    /\ step \in {"idle", "lock", "walk", "drop", "act", "write", "end"}
    /\ left \subseteq Places
    /\ here \in Places \cup {None}
    /\ sum \in 0..Stores /\ want \in 0..Stores

Init ==
    /\ inFile = TRUE /\ cached = FALSE /\ dirty = FALSE /\ listed = FALSE
    /\ mem = 0 /\ disk = 0
    /\ cacheLock = None /\ windowLock = FALSE
    /\ region = [p \in Places |-> FALSE] /\ window = [p \in Places |-> FALSE]
    /\ entry = [p \in Places |-> "no"]
    /\ regions = [p \in Places |-> None] /\ table = [p \in Places |-> None]
    /\ tlb = [c \in CPUs |-> [p \in Places |-> "no"]]
    /\ pc = [c \in CPUs |-> "run"] /\ at = [c \in CPUs |-> None]
    /\ job = "none" /\ step = "idle" /\ left = {} /\ here = None
    /\ sum = 0 /\ want = 0

-----------------------------------------------------------------------------
(* The programs.                                                           *)

\* A CPU reads an entry into its TLB, whatever locks are held.
Fill(c, p) ==
    /\ entry[p] # "no" /\ tlb[c][p] # entry[p]
    /\ tlb' = [tlb EXCEPT ![c][p] = entry[p]]
    /\ UNCHANGED <<file, locks, region, window, entry, pc, at, kernel>>

Store(c, p) ==
    /\ pc[c] = "run" /\ tlb[c][p] = "write" /\ mem < Stores
    /\ mem' = mem + 1
    /\ UNCHANGED <<inFile, cached, dirty, listed, disk, locks, places, pc, at, kernel>>

Map(c, p) ==
    /\ pc[c] = "run" /\ regions[p] = None /\ ~region[p] /\ ~windowLock
    /\ region' = [region EXCEPT ![p] = TRUE]
    /\ window' = [window EXCEPT ![p] = TRUE]
    /\ UNCHANGED <<file, locks, entry, tlb, pc, at, kernel>>

\* A fault at a mapped place, by a load or a store.
Fault(c, p, kind) ==
    /\ pc[c] = "run" /\ regions[p] = None /\ region[p]
    /\ IF kind = "load" THEN entry[p] = "no" ELSE entry[p] # "write"
    /\ regions' = [regions EXCEPT ![p] = c]
    /\ pc' = [pc EXCEPT ![c] = kind] /\ at' = [at EXCEPT ![c] = p]
    /\ UNCHANGED <<file, cacheLock, windowLock, table, places, kernel>>

\* It lets go of the regions, to begin again or to end.
LetGo(c) ==
    /\ regions' = [regions EXCEPT ![at[c]] = None]
    /\ pc' = [pc EXCEPT ![c] = "run"] /\ at' = [at EXCEPT ![c] = None]

\* The cache is in use: it does not wait with the regions locked.
Busy(c) ==
    /\ pc[c] \in {"load", "store"} /\ cacheLock # None
    /\ LetGo(c)
    /\ UNCHANGED <<file, cacheLock, windowLock, table, places, kernel>>

\* The page is past the end: SIGBUS.
Past(c) ==
    /\ pc[c] \in {"load", "store"} /\ cacheLock = None /\ ~inFile
    /\ LetGo(c)
    /\ UNCHANGED <<file, cacheLock, windowLock, table, places, kernel>>

\* The page is read into the cache, and the fault begins again.
Fetch(c) ==
    /\ pc[c] \in {"load", "store"} /\ cacheLock = None /\ inFile /\ ~cached
    /\ cached' = TRUE /\ mem' = disk
    /\ LetGo(c)
    /\ UNCHANGED <<inFile, dirty, listed, disk, cacheLock, windowLock, table, places, kernel>>

\* The page is there. A store marks it, and the file is listed.
Ready(c) ==
    /\ pc[c] \in {"load", "store"} /\ cacheLock = None /\ inFile /\ cached
    /\ cacheLock' = c
    /\ IF pc[c] = "store" THEN dirty' = TRUE /\ listed' = TRUE ELSE UNCHANGED <<dirty, listed>>
    /\ pc' = [pc EXCEPT ![c] = IF @ = "store" THEN "enter" ELSE "read"]
    /\ UNCHANGED <<inFile, cached, mem, disk, windowLock, regions, table, places, at, kernel>>

\* The entry is written, and every lock let go of. The CPU drops what it
\* held of the entry that had less access.
Enter(c) ==
    LET p == at[c] IN
    /\ pc[c] \in {"read", "enter"} /\ table[p] = None
    /\ entry' = [entry EXCEPT ![p] =
            IF pc[c] = "enter" THEN "write" ELSE IF @ = "no" THEN "read" ELSE @]
    /\ tlb' = [tlb EXCEPT ![c][p] = "no"]
    /\ cacheLock' = None
    /\ LetGo(c)
    /\ UNCHANGED <<file, windowLock, table, region, window, kernel>>

\* Unmapping: the entry goes, then what every CPU holds of it, with the
\* page tables locked over both; then the window.
Unmap(c, p) ==
    /\ pc[c] = "run" /\ regions[p] = None /\ region[p]
    /\ regions' = [regions EXCEPT ![p] = c]
    /\ pc' = [pc EXCEPT ![c] = "unmap"] /\ at' = [at EXCEPT ![c] = p]
    /\ UNCHANGED <<file, cacheLock, windowLock, table, places, kernel>>

UnmapEntry(c) ==
    LET p == at[c] IN
    /\ pc[c] = "unmap" /\ table[p] = None
    /\ table' = [table EXCEPT ![p] = c]
    /\ entry' = [entry EXCEPT ![p] = "no"]
    /\ pc' = [pc EXCEPT ![c] = "drop"]
    /\ UNCHANGED <<file, cacheLock, windowLock, regions, region, window, tlb, at, kernel>>

UnmapDrop(c) ==
    LET p == at[c] IN
    /\ pc[c] = "drop"
    /\ tlb' = [d \in CPUs |-> [tlb[d] EXCEPT ![p] = "no"]]
    /\ table' = [table EXCEPT ![p] = None]
    /\ pc' = [pc EXCEPT ![c] = "forget"]
    /\ UNCHANGED <<file, cacheLock, windowLock, regions, region, window, entry, at, kernel>>

UnmapWindow(c) ==
    /\ pc[c] = "forget" /\ ~windowLock
    /\ region' = [region EXCEPT ![at[c]] = FALSE]
    /\ window' = [window EXCEPT ![at[c]] = FALSE]
    /\ LetGo(c)
    /\ UNCHANGED <<file, cacheLock, windowLock, table, entry, tlb, kernel>>

-----------------------------------------------------------------------------
(* The kernel's thread.                                                    *)

\* A sync takes the file off the list, or finds nothing to do.
Sync ==
    /\ step = "idle"
    /\ job' = "sync" /\ listed' = FALSE
    /\ step' = IF listed THEN "lock" ELSE "end"
    /\ want' = IF cached THEN mem ELSE disk
    /\ UNCHANGED <<inFile, cached, dirty, mem, disk, locks, places, pc, at, left, here, sum>>

Begin(what) ==
    /\ step = "idle"
    /\ job' = what /\ step' = "lock"
    /\ UNCHANGED <<file, locks, places, pc, at, left, here, sum, want>>

\* With the cache locked: a sync has nothing to do for a clean page, nor a
\* reclaim for one that is dirty or gone.
Lock ==
    /\ step = "lock" /\ cacheLock = None
    /\ IF \/ job = "sync" /\ ~dirty
          \/ job = "reclaim" /\ (dirty \/ ~cached)
       THEN /\ step' = "end"
            /\ UNCHANGED <<cacheLock, windowLock, left>>
       ELSE /\ ~windowLock
            /\ cacheLock' = K /\ windowLock' = TRUE
            /\ left' = {p \in Places : window[p]}
            /\ step' = "walk"
    /\ UNCHANGED <<file, regions, table, places, pc, at, job, here, sum, want>>

\* What the walk leaves of an entry.
After(access) ==
    IF job = "sync" THEN (IF access = "write" THEN "read" ELSE access) ELSE "no"

\* One window: an entry that changes is dropped by the CPUs before the page
\* tables are let go of, and one that does not change is passed over.
Walk(p) ==
    /\ step = "walk" /\ p \in left /\ table[p] = None
    /\ IF After(entry[p]) = entry[p]
       THEN /\ left' = left \ {p}
            /\ UNCHANGED <<table, entry, step, here>>
       ELSE /\ table' = [table EXCEPT ![p] = K]
            /\ entry' = [entry EXCEPT ![p] = After(@)]
            /\ step' = "drop" /\ here' = p
            /\ UNCHANGED left
    /\ UNCHANGED <<file, cacheLock, windowLock, regions, region, window, tlb, pc, at, job, sum, want>>

WalkDrop ==
    /\ step = "drop"
    /\ tlb' = [c \in CPUs |-> [tlb[c] EXCEPT ![here] = "no"]]
    /\ table' = [table EXCEPT ![here] = None]
    /\ left' = left \ {here} /\ here' = None /\ step' = "walk"
    /\ UNCHANGED <<file, cacheLock, windowLock, regions, region, window, entry, pc, at, job, sum, want>>

Walked ==
    /\ step = "walk" /\ left = {}
    /\ windowLock' = FALSE /\ step' = "act"
    /\ UNCHANGED <<file, cacheLock, regions, table, places, pc, at, job, left, here, sum, want>>

Checksum ==
    /\ step = "act" /\ job = "sync"
    /\ sum' = mem /\ step' = "write"
    /\ UNCHANGED <<file, locks, places, pc, at, job, left, here, want>>

Write ==
    /\ step = "write"
    /\ disk' = mem /\ dirty' = FALSE
    /\ cacheLock' = None /\ step' = "end"
    /\ UNCHANGED <<inFile, cached, listed, mem, windowLock, regions, table, places, pc, at, job,
                   left, here, sum, want>>

\* The page goes, and with a cut its place in the file.
Drop ==
    /\ step = "act" /\ job \in {"reclaim", "cut"}
    /\ cached' = FALSE
    /\ IF job = "cut" THEN inFile' = FALSE /\ dirty' = FALSE ELSE UNCHANGED <<inFile, dirty>>
    /\ cacheLock' = None /\ step' = "end"
    /\ UNCHANGED <<listed, mem, disk, windowLock, regions, table, places, pc, at, job, left, here,
                   sum, want>>

End ==
    /\ step = "end"
    /\ step' = "idle" /\ job' = "none" /\ want' = 0 /\ sum' = 0
    /\ UNCHANGED <<file, locks, places, pc, at, left, here>>

-----------------------------------------------------------------------------

FaultStep(c) == Busy(c) \/ Past(c) \/ Fetch(c) \/ Ready(c) \/ Enter(c)
UnmapStep(c) == UnmapEntry(c) \/ UnmapDrop(c) \/ UnmapWindow(c)
KernelStep ==
    \/ Lock \/ \E p \in Places : Walk(p)
    \/ WalkDrop \/ Walked \/ Checksum \/ Write \/ Drop \/ End

Next ==
    \/ \E c \in CPUs :
        \/ \E p \in Places :
            \/ Fill(c, p) \/ Store(c, p) \/ Map(c, p) \/ Unmap(c, p)
            \/ Fault(c, p, "load") \/ Fault(c, p, "store")
        \/ FaultStep(c) \/ UnmapStep(c)
    \/ Sync \/ Begin("reclaim") \/ Begin("cut") \/ KernelStep

\* A thread that waits for a lock gets it in the end, however often others
\* take it first.
Spec ==
    /\ Init /\ [][Next]_vars
    /\ \A c \in CPUs : SF_vars(FaultStep(c)) /\ SF_vars(UnmapStep(c))
    /\ SF_vars(KernelStep)

-----------------------------------------------------------------------------

Held(p) == entry[p] # "no" \/ \E c \in CPUs : tlb[c][p] # "no"
CanStore(p) == entry[p] = "write" \/ \E c \in CPUs : tlb[c][p] = "write"

NoStaleEntry == \A p \in Places : Held(p) => cached
WritableIsDirty == \A p \in Places : CanStore(p) => dirty
NothingLost == cached /\ ~dirty => mem = disk
StableBytes == step = "write" => sum = mem
SyncKeeps == step = "end" /\ job = "sync" /\ inFile => disk >= want

FaultsEnd ==
    /\ \A c \in CPUs : pc[c] # "run" ~> pc[c] = "run"
    /\ step # "idle" ~> step = "idle"
=============================================================================
