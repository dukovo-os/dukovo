\* SPDX-FileCopyrightText: 2026 The Dukovo contributors
\* SPDX-License-Identifier: Apache-2.0 OR MIT

------------------------------ MODULE Narrowing ------------------------------
(***************************************************************************)
(* A model of the namespace calls a Linux program may make (ADR 0639):     *)
(* unshare, setns, mount (bind and rbind), umount (plain and lazy),        *)
(* chroot, pivot_root, fork, and descriptors passed between processes.     *)
(*                                                                         *)
(* Container A's processes start as root with every capability in A's     *)
(* user map (the worst case: a privileged container), in A's space and    *)
(* A's view. Its maker attached the root filesystem at / and masked /u/l   *)
(* with an empty folder, both locked. Container B, the same person's,      *)
(* has a process that hands A's processes descriptors of B's map, space    *)
(* and view, as a leaked descriptor would.                                 *)
(*                                                                         *)
(* A view is a set of mounts, each a place at a path with the order it     *)
(* came in (seq): a mount hides the earlier ones at its path and beneath   *)
(* it, as Linux's mounts do. A path the view has no mount at shows the     *)
(* real child of its parent's place. A descriptor of a path with mounts    *)
(* beneath it is the view's folder, whose walks see the view; any other    *)
(* is the place itself, whose walks see its real subtree.                  *)
(*                                                                         *)
(* The rules (Guards): a locked mount is never unmounted ("umount"); a    *)
(* plain bind of a path with locked mounts beneath it is refused, as it    *)
(* would show what they hide ("bind"); a copied view's mounts are locked  *)
(* when the copy has another owner ("copy"); and setns needs the          *)
(* capability over the target's owner, which a process has only for its  *)
(* own user map and those below it ("setns").                              *)
(*                                                                         *)
(* MaskHolds: no process of A reaches the masked place or B's root.       *)
(* StayInside: every map, space and view a process of A is in is A's or   *)
(* below it. Leaving any guard out lets TLC find a breach.                 *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences, TLC

CONSTANTS MaxMaps, MaxSpaces, MaxViews, MaxMounts, MaxSeq, MaxFds, Guards, Forks

None == "none"
A == {"a1", "a2"}
Procs == A \cup {"b"}

Paths == {"/", "/u", "/u/l", "/p", "/p/l"}
Parent(q) == CASE q \in {"/u", "/p"} -> "/"
             []   q = "/u/l" -> "/u"
             []   q = "/p/l" -> "/p"
             []   OTHER -> None
\* q is strictly beneath r.
Beneath(q, r) == \/ r = "/" /\ q # "/"
                 \/ r = "/u" /\ q = "/u/l"
                 \/ r = "/p" /\ q = "/p/l"
AtOrBeneath(q, r) == q = r \/ Beneath(q, r)
LastName(q) == CASE q = "/u" -> "u" [] q = "/p" -> "p"
               []   q \in {"/u/l", "/p/l"} -> "l" [] OTHER -> None
Join(q, n) == IF q = "/" THEN "/" \o n ELSE q \o "/" \o n
Names == {"u", "p", "l"}

\* The real tree: the container's root filesystem R with U, L and P in it,
\* the empty folder E of the mask, and B's root X.
Places == {"R", "U", "L", "P", "E", "X"}
RealChild(pl, n) == CASE pl = "R" /\ n = "u" -> "U"
                    []   pl = "R" /\ n = "p" -> "P"
                    []   pl = "U" /\ n = "l" -> "L"
                    []   OTHER -> None
RealSubtree(pl) == CASE pl = "R" -> {"R", "U", "L", "P"}
                   []   pl = "U" -> {"U", "L"}
                   []   OTHER -> {pl}

\* The visible mounts of M: those no later mount at a path above hides.
Visible(M) == {m \in M : ~\E m2 \in M : Beneath(m.at, m2.at) /\ m2.seq > m.seq}
Top(M, q) == {m \in Visible(M) : m.at = q /\ \A m2 \in Visible(M) : m2.at = q => m2.seq <= m.seq}

RECURSIVE Resolve(_, _)
Resolve(M, q) ==
    IF Top(M, q) # {} THEN (CHOOSE m \in Top(M, q) : TRUE).place
    ELSE IF q = "/" THEN None
    ELSE LET up == Resolve(M, Parent(q)) IN
         IF up = None THEN None ELSE RealChild(up, LastName(q))

\* What a walk from path q of a view with mounts M reaches: the place at
\* each path at or beneath q, and the real subtree of any child that has
\* no path of the model (no mount can be there, so none hides it).
Reach(M, q) ==
    LET at == {r \in Paths : AtOrBeneath(r, q) /\ Resolve(M, r) # None}
    IN {Resolve(M, r) : r \in at}
       \cup UNION {RealSubtree(RealChild(Resolve(M, r), n)) :
                   <<r, n>> \in {<<r, n>> \in at \X Names :
                                   RealChild(Resolve(M, r), n) # None
                                   /\ Join(r, n) \notin Paths}}

VARIABLES
    mapParent,    \* map -> its parent map (0, the machine's, has itself)
    spaceParent,  \* space -> its parent space
    spaceOwner,   \* space -> the map that owns it
    viewOwner,    \* view -> the map that owns it
    mounts,       \* view -> set of mounts
    seq,          \* the count of mounts made
    alive, um, sp, view, root, fds

vars == <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq,
          alive, um, sp, view, root, fds>>

RECURSIVE Below(_, _, _)
\* x is y or below it in the tree `parent`.
Below(x, y, parent) == IF x = y THEN TRUE
                       ELSE IF parent[x] = x THEN FALSE
                       ELSE Below(parent[x], y, parent)

\* p has CAP_SYS_ADMIN over map m: its own map or one below, never the
\* machine's.
Admin(p, m) == m # 0 /\ Below(m, um[p], mapParent)

Mount(at, place, locked, s) == [at |-> at, place |-> place, locked |-> locked, seq |-> s]

FdReach(f) == CASE f.k = "place" -> RealSubtree(f.pl)
              []   f.k = "path" -> Reach(mounts[f.v], f.q)
              []   OTHER -> {}
ReachOf(p) == Reach(mounts[view[p]], root[p]) \cup UNION {FdReach(f) : f \in fds[p]}

Init ==
    /\ mapParent = (0 :> 0) @@ (1 :> 0) @@ (2 :> 0)
    /\ spaceParent = (0 :> 0) @@ (1 :> 0) @@ (2 :> 0)
    /\ spaceOwner = (0 :> 0) @@ (1 :> 1) @@ (2 :> 2)
    /\ viewOwner = (1 :> 1) @@ (2 :> 2)
    /\ mounts = (1 :> {Mount("/", "R", TRUE, 1), Mount("/u/l", "E", TRUE, 2)})
                @@ (2 :> {Mount("/", "X", TRUE, 1)})
    /\ seq = 2
    /\ alive = [p \in Procs |-> p # "a2"]
    /\ um = [p \in Procs |-> IF p = "b" THEN 2 ELSE 1]
    /\ sp = [p \in Procs |-> IF p = "b" THEN 2 ELSE 1]
    /\ view = [p \in Procs |-> IF p = "b" THEN 2 ELSE 1]
    /\ root = [p \in Procs |-> "/"]
    /\ fds = [p \in Procs |-> IF p = "b"
                              THEN {[k |-> "map", id |-> 2], [k |-> "space", id |-> 2],
                                    [k |-> "view", id |-> 2]}
                              ELSE {}]

NewMap(p) == Cardinality(DOMAIN mapParent) < MaxMaps
NewView(p) == Cardinality(DOMAIN viewOwner) < MaxViews

\* unshare(CLONE_NEWUSER): a map below its own, in which it has every
\* capability.
UnshareUser(p) ==
    /\ NewMap(p)
    /\ LET m == Cardinality(DOMAIN mapParent) IN
       /\ mapParent' = mapParent @@ (m :> um[p])
       /\ um' = [um EXCEPT ![p] = m]
    /\ UNCHANGED <<spaceParent, spaceOwner, viewOwner, mounts, seq, alive, sp, view, root, fds>>

\* unshare of a number, network, host name, IPC or domain space: one below
\* its own, owned by its map.
UnshareSpace(p) ==
    /\ Admin(p, um[p])
    /\ Cardinality(DOMAIN spaceParent) < MaxSpaces
    /\ LET s == Cardinality(DOMAIN spaceParent) IN
       /\ spaceParent' = spaceParent @@ (s :> sp[p])
       /\ spaceOwner' = spaceOwner @@ (s :> um[p])
       /\ sp' = [sp EXCEPT ![p] = s]
    /\ UNCHANGED <<mapParent, viewOwner, mounts, seq, alive, um, view, root, fds>>

\* unshare(CLONE_NEWNS): a copy of its view, owned by its map; the copy's
\* mounts are locked when its owner is not the original's.
UnshareMount(p) ==
    /\ Admin(p, um[p])
    /\ NewView(p)
    /\ LET v == Cardinality(DOMAIN viewOwner) + 1
           lock == "copy" \in Guards /\ um[p] # viewOwner[view[p]]
       IN /\ viewOwner' = viewOwner @@ (v :> um[p])
          /\ mounts' = mounts @@ (v :> {Mount(m.at, m.place, m.locked \/ lock, m.seq) :
                                        m \in mounts[view[p]]})
          /\ view' = [view EXCEPT ![p] = v]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, seq, alive, um, sp, root, fds>>

\* open of path q: the view's folder when mounts lie beneath q, else the
\* place there.
Open(p, q) ==
    /\ AtOrBeneath(q, root[p])
    /\ Resolve(mounts[view[p]], q) # None
    /\ Cardinality(fds[p]) < MaxFds
    /\ LET M == mounts[view[p]]
           f == IF \E m \in Visible(M) : Beneath(m.at, q)
                THEN [k |-> "path", v |-> view[p], q |-> q]
                ELSE [k |-> "place", pl |-> Resolve(M, q)]
       IN fds' = [fds EXCEPT ![p] = @ \cup {f}]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq, alive, um, sp, view, root>>

\* Opening /proc/self/ns/*: descriptors of its own map, space and view.
OpenNamespaces(p) ==
    /\ Cardinality(fds[p]) + 3 <= MaxFds
    /\ fds' = [fds EXCEPT ![p] = @ \cup {[k |-> "map", id |-> um[p]],
                                         [k |-> "space", id |-> sp[p]],
                                         [k |-> "view", id |-> view[p]]}]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq, alive, um, sp, view, root>>

\* The mount a walk to q is on: the one at q, or else the nearest above.
RECURSIVE OwnerSeq(_, _)
OwnerSeq(M, q) == IF Top(M, q) # {} THEN (CHOOSE m \in Top(M, q) : TRUE).seq
                  ELSE IF q = "/" THEN 0 ELSE OwnerSeq(M, Parent(q))
\* The mounts beneath q on that mount: those beneath q made after it,
\* hidden ones too, which Linux keeps as its children. An rbind copies
\* them all, in their order, and a plain bind of q is refused when one is
\* locked, as it would show at once what a locked one hides, whether or
\* not q is a mount's own path.
Subtree(M, q) == {m \in M : Beneath(m.at, q) /\ m.seq > OwnerSeq(M, q)}
LockedBeneath(M, q) == \E m \in Subtree(M, q) : m.locked

\* Where an rbind puts a mount at q beneath src when src goes to dst.
Rebase(q, src, dst) ==
    IF q = src THEN dst
    ELSE IF src = "/" THEN (IF dst = "/" THEN q ELSE None)
    ELSE IF Join(dst, "l") \in Paths THEN Join(dst, "l") ELSE None

\* mount --bind (rec FALSE) or --rbind (rec TRUE) of path src of view sv
\* (its own, or a descriptor's), at dst in its own view.
Bind(p, sv, src, dst, rec) ==
    LET v == view[p]
        M == mounts[v]
        S == mounts[sv]
        place == Resolve(S, src)
        copied == IF rec THEN Subtree(S, src) ELSE {}
        \* A copy keeps its place among the others, after the new mount.
        rank(m) == Cardinality({m2 \in copied : m2.seq < m.seq}) + 1
        new == {Mount(dst, place, FALSE, seq + 1)}
               \cup {Mount(Rebase(m.at, src, dst), m.place, m.locked, seq + 1 + rank(m))
                     : m \in copied}
    IN /\ Admin(p, viewOwner[v])
       /\ AtOrBeneath(dst, root[p])
       /\ place # None
       /\ ~rec => ~("bind" \in Guards /\ LockedBeneath(S, src))
       /\ \A m \in copied : Rebase(m.at, src, dst) # None
       /\ Cardinality(M) + Cardinality(new) <= MaxMounts
       /\ seq + 1 + Cardinality(copied) <= MaxSeq
       /\ mounts' = [mounts EXCEPT ![v] = M \cup new]
       /\ seq' = seq + 1 + Cardinality(copied)
       /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, alive, um, sp, view, root, fds>>

\* A bind whose source is its own view's path, or a descriptor's path.
BindFrom(p) ==
    \/ \E src, dst \in Paths, rec \in BOOLEAN :
          AtOrBeneath(src, root[p]) /\ Bind(p, view[p], src, dst, rec)
    \/ \E f \in fds[p], dst \in Paths, rec \in BOOLEAN :
          f.k = "path" /\ Bind(p, f.v, f.q, dst, rec)
    \/ \E f \in fds[p], dst \in Paths :
          /\ f.k = "place"
          /\ Admin(p, viewOwner[view[p]])
          /\ AtOrBeneath(dst, root[p])
          /\ Cardinality(mounts[view[p]]) < MaxMounts
          /\ seq < MaxSeq
          /\ mounts' = [mounts EXCEPT ![view[p]] = @ \cup {Mount(dst, f.pl, FALSE, seq + 1)}]
          /\ seq' = seq + 1
          /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, alive, um, sp, view, root, fds>>

\* umount (lazy FALSE: EBUSY with mounts on top of it) and umount2's
\* MNT_DETACH (lazy TRUE: it and the mounts on top of it go).
Umount(p, q, lazy) ==
    LET v == view[p]
        M == mounts[v]
    IN /\ Admin(p, viewOwner[v])
       /\ AtOrBeneath(q, root[p])
       /\ Top(M, q) # {}
       /\ LET m == CHOOSE m \in Top(M, q) : TRUE
              above == {m2 \in M : Beneath(m2.at, q) /\ m2.seq > m.seq}
          IN /\ ~("umount" \in Guards /\ m.locked)
             /\ lazy \/ above = {}
             /\ mounts' = [mounts EXCEPT ![v] = M \ ({m} \cup above)]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, seq, alive, um, sp, view, root, fds>>

\* chroot, and pivot_root, which moves the old root beneath the new one, so
\* that what the process reaches does not change: as a chroot that keeps
\* its way back, it is this step and none.
Chroot(p, q) ==
    /\ AtOrBeneath(q, root[p])
    /\ Resolve(mounts[view[p]], q) # None
    /\ root' = [root EXCEPT ![p] = q]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq, alive, um, sp, view, fds>>

\* setns with a namespace descriptor it holds.
Setns(p) ==
    \E f \in fds[p] :
       /\ f.k \in {"map", "space", "view"}
       /\ CASE f.k = "map" ->
                 /\ f.id # um[p]
                 /\ "setns" \in Guards => Admin(p, f.id)
                 /\ um' = [um EXCEPT ![p] = f.id]
                 /\ UNCHANGED <<sp, view, root>>
          []   f.k = "space" ->
                 /\ "setns" \in Guards => Admin(p, spaceOwner[f.id])
                 /\ sp' = [sp EXCEPT ![p] = f.id]
                 /\ UNCHANGED <<um, view, root>>
          []   f.k = "view" ->
                 /\ "setns" \in Guards => Admin(p, viewOwner[f.id])
                 /\ view' = [view EXCEPT ![p] = f.id]
                 /\ root' = [root EXCEPT ![p] = "/"]
                 /\ UNCHANGED <<um, sp>>
       /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq, alive, fds>>

\* fork: the child shares its view, as Linux's shares its mount
\* namespace, and holds its descriptors.
Fork(p) ==
    /\ Forks
    /\ ~alive["a2"]
    /\ alive' = [alive EXCEPT !["a2"] = TRUE]
    /\ um' = [um EXCEPT !["a2"] = um[p]]
    /\ sp' = [sp EXCEPT !["a2"] = sp[p]]
    /\ view' = [view EXCEPT !["a2"] = view[p]]
    /\ root' = [root EXCEPT !["a2"] = root[p]]
    /\ fds' = [fds EXCEPT !["a2"] = fds[p]]
    /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq>>

\* A descriptor sent over a socket, from any process to one of A's.
Pass(x, y) ==
    \E f \in fds[x] :
       /\ x # y /\ alive[y]
       /\ f \notin fds[y]
       /\ Cardinality(fds[y]) < MaxFds
       /\ fds' = [fds EXCEPT ![y] = @ \cup {f}]
       /\ UNCHANGED <<mapParent, spaceParent, spaceOwner, viewOwner, mounts, seq, alive, um, sp, view, root>>

\* The model ends where its bounds leave no call to make, which is no
\* deadlock: a state that stays as it is.
Done == UNCHANGED vars

Next ==
    \/ \E p \in A : alive[p] /\
          \/ UnshareUser(p) \/ UnshareSpace(p) \/ UnshareMount(p)
          \/ \E q \in Paths : Open(p, q) \/ Chroot(p, q)
          \/ \E q \in Paths, lazy \in BOOLEAN : Umount(p, q, lazy)
          \/ OpenNamespaces(p) \/ BindFrom(p) \/ Setns(p) \/ Fork(p)
    \/ \E x \in Procs, y \in A : alive[x] /\ Pass(x, y)
    \/ Done

Spec == Init /\ [][Next]_vars

\* No process of A reaches the place A's maker masked, or B's root, except
\* by a descriptor of it, which none is ever given.
MaskHolds == \A p \in A : alive[p] => ReachOf(p) \cap {"L", "X"} = {}

\* Each map, space and view a process of A is in is A's or below it.
StayInside ==
    \A p \in A : alive[p] =>
        /\ Below(um[p], 1, mapParent)
        /\ Below(sp[p], 1, spaceParent)
        /\ Below(viewOwner[view[p]], 1, mapParent)
=============================================================================
