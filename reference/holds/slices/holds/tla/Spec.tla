-------------------------------- MODULE Spec --------------------------------
EXTENDS Naturals, Sequences

CONSTANTS Total,
          MaxRequests

VARIABLES core,
          sent,
          done

vars == <<core, sent, done>>

Ops == {"reserve", "post", "void"}
Cmds == [op : Ops, amount : 0..(Total + 1)]
Outcomes == {"applied", "zero_amount", "insufficient"}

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

Issue(c) ==
  /\ Len(sent) = done
  /\ done < MaxRequests
  /\ sent' = Append(sent, c)
  /\ UNCHANGED <<core, done>>

Commit ==
  /\ Len(sent) = done + 1
  /\ core' = Apply(core, sent[done + 1]).state
  /\ done' = done + 1
  /\ UNCHANGED sent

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

R1_Conservation == core.available + core.pending + core.posted = Total

R2_R3_R4_R5_Effects ==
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

R6_RefusalChangesNothing ==
  \A c \in Cmds :
    Apply(core, c).outcome # "applied" => Apply(core, c).state = core

RECURSIVE Fold(_, _)
Fold(s, cs) == IF cs = <<>> THEN s ELSE Fold(Apply(s, Head(cs)).state, Tail(cs))
R8_AtMostOnce == core = Fold(Genesis, SubSeq(sent, 1, done))

R7_PostedIsFinal == [][core'.posted >= core.posted]_vars

Answered == \A n \in 1..MaxRequests : (Len(sent) = n) ~> (done >= n)
=============================================================================
