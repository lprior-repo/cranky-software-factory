------------------------------- MODULE Export -------------------------------
EXTENDS Spec, TLC

OpCode == [change |-> 0]
OutcomeCode == [applied |-> 0, refused |-> 1]
Row(s) == <<s.value>>

Emit ==
  \A c \in Cmds :
    LET r == Apply(core, c)
    IN PrintT(<<"CSF", Row(core), <<OpCode[c.op], c.amount>>, Row(r.state), OutcomeCode[r.outcome]>>)
=============================================================================
