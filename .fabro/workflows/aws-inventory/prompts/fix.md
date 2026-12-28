The change for AWS inventory v2 item `{{ inputs.bead }}` was sent back. Repair it.

The reason is in the most recent stage above that reports a problem: a `FAIL` line from `verify` or `certify`, a `SEAL BROKEN` or `COMMENTS` message, or findings from `red_team` and `judge` printed by `tally`.

1. Deal with every reported problem, not only the first.
2. For each failed gate, read its log in `.csf/logs/{{ inputs.bead }}/` before you edit. Say what the cause is, then repair the cause.
3. For `SEAL BROKEN`, restore the named files with the command it gives.
4. For a review finding, first write a test or proof that fails because of it. Then repair the code. If you can show the finding is wrong, keep the test that shows it.
5. If Rust and the specification disagree, check both against the brief. Repair Rust when it is wrong. If the frozen specification contradicts the brief, report the concrete counterexample as a blocker. Never copy the defect into Rust or change the frozen files.
6. A proof that fails may have found a real bug. Check the code before you change the proof. Never remove or weaken a contract, harness, cover, assertion or test.
   A cover that is not reached means the assumptions are too strong or contradict each other: repair them, do not make the cover trivial.
7. A surviving mutant means a test is missing. Add the test.

Rerun the gates that failed, and `. .csf/env && csf repo gate {{ inputs.bead }} scope shortcuts lint linked`, until they pass. The next step runs all of them.

{% include "rules.md" %}
