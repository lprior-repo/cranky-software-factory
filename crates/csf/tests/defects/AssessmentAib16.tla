---- MODULE AssessmentAib16 ----
EXTENDS Naturals, Sequences, TLC

VARIABLES phase, input, accepted, rejected
vars == <<phase, input, accepted, rejected>>
Known == [environment |-> "prod", classification |-> "deployed", amount |-> 10]
Unknown(kind) == [environment |-> "prod", classification |-> kind, amount |-> 0]
Kinds == {"unknown", "unreadable"}
Batches == {<<Known>>} \cup {<<Known, Unknown(k)>> : k \in Kinds}
                      \cup {<<Unknown(k), Known>> : k \in Kinds}
Bad(rows) == \E i \in 1..Len(rows) : rows[i].classification \in Kinds
output == [keys |-> {<<"prod">>, <<"unknown-environment">>},
           counts |-> (<<"unknown-environment">> :> 1),
           totals |-> (<<"prod">> :> 10 @@ <<"unknown-environment">> :> 0)]
Init == phase = "ready" /\ input = <<>> /\ accepted = FALSE /\ rejected = FALSE
Next ==
    \/ /\ phase # "done"
       /\ input' \in Batches
       /\ phase' = IF phase = "ready" THEN "intermediate" ELSE "done"
       /\ rejected' = Bad(input')
       /\ accepted' = ~rejected'
    \/ /\ phase = "done"
       /\ UNCHANGED vars
Spec == Init /\ [][Next]_vars
====
