------------------------------- MODULE Export -------------------------------
EXTENDS Spec, TLC

OpCode == [reserve |-> 0, post |-> 1, void |-> 2]
OutcomeCode == [applied |-> 0, zero_amount |-> 1, insufficient |-> 2]
Row(s) == <<s.available, s.pending, s.posted>>

Emit ==
  \A c \in Cmds :
    LET r == Apply(core, c)
    IN PrintT(<<"CSF", Row(core), <<OpCode[c.op], c.amount>>, Row(r.state), OutcomeCode[r.outcome]>>)
=============================================================================
