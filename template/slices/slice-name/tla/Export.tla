------------------------------- MODULE Export -------------------------------
(* Prints every transition TLC can reach, as <<"CSF", state, cmd, next, outcome>>. *)
(* The conformance gate replays each one against the compiled Rust. Field order    *)
(* and codes must match the encoding in app/src/lib.rs.                            *)
EXTENDS Spec, TLC

OpCode == [change |-> 0]
OutcomeCode == [applied |-> 0, refused |-> 1]
Row(s) == <<s.value>>

Emit ==
  \A c \in Cmds :
    LET r == Apply(core, c)
    IN PrintT(<<"CSF", Row(core), <<OpCode[c.op], c.amount>>, Row(r.state), OutcomeCode[r.outcome]>>)
=============================================================================
