-------------------------------- MODULE Spec --------------------------------
EXTENDS Naturals, Sequences

CONSTANTS Limit,
          MaxRequests

VARIABLES core,
          sent,
          done

vars == <<core, sent, done>>

-----------------------------------------------------------------------------

States == [value : 0..Limit]
Cmds == [op : {"change"}, amount : 0..(Limit + 1)]
Outcomes == {"applied", "refused"}
Genesis == [value |-> 0]

Apply(s, c) == [state |-> s, outcome |-> "refused"]

-----------------------------------------------------------------------------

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
  /\ core \in States
  /\ \A c \in Cmds : Apply(core, c).outcome \in Outcomes
  /\ done \in 0..MaxRequests
  /\ Len(sent) \in done..(done + 1)

RECURSIVE Fold(_, _)
Fold(s, cs) == IF cs = <<>> THEN s ELSE Fold(Apply(s, Head(cs)).state, Tail(cs))
AtMostOnce == core = Fold(Genesis, SubSeq(sent, 1, done))

SpecIsWritten == FALSE

Answered == \A n \in 1..MaxRequests : (Len(sent) = n) ~> (done >= n)
=============================================================================
