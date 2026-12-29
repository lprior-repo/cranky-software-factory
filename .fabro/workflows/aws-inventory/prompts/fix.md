The change for AWS inventory v2 item `{{ inputs.bead }}` was sent back. Repair it.

{% include "resume.md" %}

The reason is in the most recent stage above that reports a problem: a `FAIL` line from `verify` or `certify`, a `SEAL BROKEN` or `COMMENTS` message, or findings from `red_team` and `judge` printed by `tally`.

1. Deal with every reported problem, not only the first. Keep the total change to at most 10 files, matching the gate; if the repair needs more, make the smallest correct subset and report the rest as a blocker.
2. For `FAIL titania`, read the log at the printed path. For other failed gates, read their logs in `.csf/logs/{{ inputs.bead }}/`. Say what the cause is before you edit, then repair the cause.
3. For `SEAL BROKEN`, restore the named files with the command it gives.
4. For a review finding, first write a test or proof that fails because of it. Then repair the code. If you can show the finding is wrong, keep the test that shows it.
5. If Rust and the Veil specification disagree, check both against the brief. Repair Rust when it is wrong. If the frozen specification contradicts the brief, report the concrete counterexample as a blocker. Never copy the defect into Rust or change the frozen files.
6. A proof that fails may have found a real bug. Check the code before you change the proof. Never remove or weaken a contract, harness, cover, assertion or test.
   A cover that is not reached means the assumptions are too strong or contradict each other: repair them, do not make the cover trivial.
7. Distinguish tool or environment failures from defects. Add focused regression coverage for each defect.

Titania freshly compares the sealed candidate against the pinned base at verification and certification. Fix regressions without suppressions or approvals. Preserve existing tests unchanged and add new tests separately.

Run `. .csf/env && csf repo gate {{ inputs.bead }} scope shortcuts lint linked`. Recheck the failures by reproducing the specific failed cases and running the new regression tests, not another full sweep. Rerun other failed gates until they pass. The next step reruns Titania and all verification gates, including full package tests.

{% include "rules.md" %}
