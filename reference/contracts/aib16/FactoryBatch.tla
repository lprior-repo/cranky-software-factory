---- MODULE FactoryBatch ----
EXTENDS AssessmentAib16

FactoryAdverse(row) == row.classification \in {"unknown", "unreadable"}
FactoryBad == \E i \in 1..Len(input) : FactoryAdverse(input[i])
FactoryPublished == phase \in {"intermediate", "done"}

FactoryBatchVerdict ==
    FactoryPublished => (rejected = FactoryBad /\ accepted = ~FactoryBad)

FactoryZeroPair(first, second, kind) ==
    /\ FactoryPublished
    /\ Len(input) = 2
    /\ input[first].classification = "deployed"
    /\ input[first].environment = "prod"
    /\ input[first].amount = 10
    /\ input[second].classification = kind
    /\ input[second].amount = 0

FactoryMixed ==
    \E kind \in {"unknown", "unreadable"} :
        FactoryZeroPair(1, 2, kind) \/ FactoryZeroPair(2, 1, kind)

FactoryZeroBucket ==
    FactoryMixed =>
        /\ <<"unknown-environment">> \in output.keys
        /\ output.counts[<<"unknown-environment">>] = 1
        /\ output.totals[<<"unknown-environment">>] = 0
        /\ <<"prod">> \in output.keys
        /\ output.totals[<<"prod">>] = 10

NoKnownThenUnknown == ~FactoryZeroPair(1, 2, "unknown")
NoUnknownThenKnown == ~FactoryZeroPair(2, 1, "unknown")
NoKnownThenUnreadable == ~FactoryZeroPair(1, 2, "unreadable")
NoUnreadableThenKnown == ~FactoryZeroPair(2, 1, "unreadable")

VARIABLE factoryPrior
FactoryVars == <<vars, factoryPrior>>
FactoryInit == Init /\ factoryPrior = "none"
FactoryClean == FactoryPublished /\ Len(input) > 0 /\ accepted /\ ~rejected /\ ~FactoryBad
FactoryRefused == FactoryPublished /\ rejected /\ ~accepted /\ FactoryBad
FactoryNext ==
    /\ Next
    /\ factoryPrior' = IF FactoryClean THEN "clean" ELSE IF FactoryRefused THEN "refused" ELSE "none"
FactoryHistory == FactoryInit /\ [][FactoryNext]_FactoryVars
NoRejectionAfterSuccess == ~(factoryPrior = "clean" /\ FactoryRefused)
NoRecovery == ~(factoryPrior = "refused" /\ FactoryClean)
====
