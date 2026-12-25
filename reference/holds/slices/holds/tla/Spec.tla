-------------------------------- MODULE Spec --------------------------------
(* Credit holds. `core` is the domain state. `sent` and `done` model a client  *)
(* whose request may be delivered any number of times: the network duplicates, *)
(* and the client retries after a lost reply or a crash.                       *)
EXTENDS Naturals, Sequences

CONSTANTS Total,      \* money in the account
          MaxRequests \* requests the client will issue

VARIABLES core,       \* [available, pending, posted]
          sent,       \* sequence of commands issued so far
          done        \* number of requests already committed

vars == <<core, sent, done>>

Ops == {"reserve", "post", "void"}
Cmds == [op : Ops, amount : 0..(Total + 1)]
Outcomes == {"applied", "zero_amount", "insufficient"}

(* The whole domain rule, as one total function. Rust and Veil must equal it. *)
Refuse(s, why) == [state |-> s, outcome |-> why]
Accept(s) == [state |-> s, outcome |-> "applied"]

Apply(s, c) ==
  LET n == c.amount IN
  CASE n = 0 -> Refuse(s, "zero_amount")
    [] n > 0 /\ c.op = "reserve" ->
         IF n <= s.available
         THEN Accept([s EXCEPT !.available = @ - n, !.pending = @ + n])
         ELSE Refuse(s, "insufficient")
    [] n > 0 /\ c.op = "post" ->
         IF n <= s.pending
         THEN Accept([s EXCEPT !.pending = @ - n, !.posted = @ + n])
         ELSE Refuse(s, "insufficient")
    [] n > 0 /\ c.op = "void" ->
         IF n <= s.pending
         THEN Accept([s EXCEPT !.pending = @ - n, !.available = @ + n])
         ELSE Refuse(s, "insufficient")

Genesis == [available |-> Total, pending |-> 0, posted |-> 0]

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
  /\ core \in [available : 0..Total, pending : 0..Total, posted : 0..Total]
  /\ done \in 0..MaxRequests
  /\ Len(sent) \in done..(done + 1)

(* R1 *)
Conservation == core.available + core.pending + core.posted = Total

(* R2 to R5, stated as effects rather than by repeating Apply. *)
Effects ==
  \A c \in Cmds :
    LET r == Apply(core, c)
        t == r.state
    IN /\ r.outcome \in Outcomes
       /\ (r.outcome = "zero_amount") <=> (c.amount = 0)
       /\ r.outcome = "applied" =>
            /\ c.op = "reserve" => /\ core.available - t.available = c.amount
                                   /\ t.pending - core.pending = c.amount
                                   /\ t.posted = core.posted
            /\ c.op = "post"    => /\ core.pending - t.pending = c.amount
                                   /\ t.posted - core.posted = c.amount
                                   /\ t.available = core.available
            /\ c.op = "void"    => /\ core.pending - t.pending = c.amount
                                   /\ t.available - core.available = c.amount
                                   /\ t.posted = core.posted
       /\ r.outcome = "insufficient" =>
            c.amount > (IF c.op = "reserve" THEN core.available ELSE core.pending)

(* R6 *)
RefusalChangesNothing ==
  \A c \in Cmds :
    Apply(core, c).outcome # "applied" => Apply(core, c).state = core

(* R8. Replaying each issued command exactly once explains the state. *)
RECURSIVE Fold(_, _)
Fold(s, cs) == IF cs = <<>> THEN s ELSE Fold(Apply(s, Head(cs)).state, Tail(cs))
AtMostOnce == core = Fold(Genesis, SubSeq(sent, 1, done))

(* R7 *)
PostedIsFinal == [][core'.posted >= core.posted]_vars

(* Every issued request is eventually answered. *)
Answered == \A n \in 1..MaxRequests : (Len(sent) = n) ~> (done >= n)
=============================================================================
