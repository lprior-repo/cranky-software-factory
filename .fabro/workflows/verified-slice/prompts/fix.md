The implementation of the slice `{{ inputs.slice }}` was sent back. Repair it.

The reason is in the most recent stage above that reports a problem: a `FAIL` line from `verify` or `certify`, a `SEAL BROKEN` message, or findings from `red_team` and `judge` printed by `tally`.

1. Deal with every reported problem, not only the first. Keep the total change inside `slices/{{ inputs.slice }}/` to at most ten files, matching the `csf` gates; if the repair needs more, make the smallest correct subset and report the rest as a blocker.
2. For each failed gate, read its log in `.csf/logs/{{ inputs.slice }}/` before you edit. Say what the cause is, then repair the cause.
3. For `SEAL BROKEN`, restore the named files with the command it gives. `slice.md`, `tla/`, `veil/` and everything outside the slice are frozen.
4. For a review finding, first write a test or proof that fails because of it. Then repair the code. If you can show the finding is wrong, keep the test that shows it.
5. If Rust and the specification disagree, Rust is wrong.
6. A Verus or Kani proof that fails may have found a real bug. Check the code before you change the proof. Never remove or weaken a contract, harness, cover or test.
   A cover that is not reached means the assumptions are too strong or contradict each other: repair them, do not make the cover trivial.
7. A surviving mutant means a test is missing. Add the test.

Rerun the gates that failed, and `csf gate {{ inputs.slice }} trace shortcuts pure lint test`, until they pass. The next step runs all of them.

{% include "rules.md" %}
