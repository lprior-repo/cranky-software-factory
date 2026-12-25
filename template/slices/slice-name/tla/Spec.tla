-------------------------------- MODULE Spec --------------------------------
(* `core` is the domain state. `sent` and `done` model a client whose request *)
(* may be delivered any number of times: the network duplicates, and the      *)
(* client retries after a lost reply or a crash. Replace the domain part and  *)
(* keep the delivery part. Name the requirement each property covers.         *)
EXTENDS Naturals, Sequences

CONSTANTS Limit,      \* bound on domain values
          MaxRequests \* requests the client will issue

VARIABLES core,       \* domain state
          sent,       \* sequence of commands issued so far
          done        \* number of requests already committed

vars == <<core, sent, done>>

-----------------------------------------------------------------------------
(* Domain. All of this is a placeholder. *)

States == [value : 0..Limit]
Cmds == [op : {"change"}, amount : 0..(Limit + 1)]
Outcomes == {"applied", "refused"}
Genesis == [value |-> 0]

(* The whole domain rule, as one total function. Rust and Veil must equal it. *)
Apply(s, c) == [state |-> s, outcome |-> "refused"]

-----------------------------------------------------------------------------
(* Delivery. *)

Init == core = Genesis /\ sent = <<>> /\ done = 0

(* The client issues its next command only after the last one committed. *)
Issue(c) ==
  /\ Len(sent) = done
  /\ done < MaxRequests
  /\ sent' = Append(sent, c)
  /\ UNCHANGED <<core, done>>

(* First delivery of the request in flight: it commits. *)
Commit ==
  /\ Len(sent) = done + 1
  /\ core' = Apply(core, sent[done + 1]).state
  /\ done' = done + 1
  /\ UNCHANGED sent

(* Any later delivery is recognised by its number and changes nothing. *)
Redeliver ==
  /\ done > 0
  /\ UNCHANGED vars

Next == (\E c \in Cmds : Issue(c)) \/ Commit \/ Redeliver

Spec == Init /\ [][Next]_vars /\ WF_vars(Commit)

-----------------------------------------------------------------------------
TypeOK ==
  /\ core \in States
  /\ \A c \in Cmds : Apply(core, c).outcome \in Outcomes
  /\ done \in 0..MaxRequests
  /\ Len(sent) \in done..(done + 1)

(* Replaying each issued command exactly once explains the state. *)
RECURSIVE Fold(_, _)
Fold(s, cs) == IF cs = <<>> THEN s ELSE Fold(Apply(s, Head(cs)).state, Tail(cs))
AtMostOnce == core = Fold(Genesis, SubSeq(sent, 1, done))

(* Fails on purpose. Replace it with the invariants from slice.md. *)
SpecIsWritten == FALSE

(* Every issued request is eventually answered. *)
Answered == \A n \in 1..MaxRequests : (Len(sent) = n) ~> (done >= n)
=============================================================================
