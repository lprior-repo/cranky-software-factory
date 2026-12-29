Write the formal specification for AWS inventory v2 item `{{ inputs.bead }}`. Write no Rust yet.

1. Read `.csf/brief/{{ inputs.bead }}.md`. List for yourself every acceptance criterion and every rule it states.
2. Read the production code the brief is about, in `crates/` or `src/`. The specification must describe the decision that code has to make, in the terms the code uses.
3. Read `{{ inputs.reference }}/slices/holds/veil/Model.lean`, but add no comments.

Create only `specs/veil/{{ inputs.bead }}/Model.lean`, modeling the decision for unbounded values. Give every acceptance criterion a named invariant. Include acceptance, refusal, both sides of each boundary, and recovery after bad evidence. Keep `set_option veil.smt.trust false` and `#check_invariants`.

Model unknown and missing evidence as its own case. Unknown must never be treated as zero, as absent or as safe. If the brief is unclear, choose the strictest reading and give the property a name that says so.

{% include "batch.md" %}

Then run `. .csf/env && csf repo spec {{ inputs.bead }}` and repair until it prints `ACCEPTED`.

{% include "rules.md" %}
