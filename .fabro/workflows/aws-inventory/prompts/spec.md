Write the formal specification for AWS inventory v2 item `{{ inputs.bead }}`. Write no Rust yet.

1. Read `.csf/brief/{{ inputs.bead }}.md`. List for yourself every acceptance criterion and every rule it states.
2. Read the production code the brief is about, in `crates/` or `src/`. The specification must describe the decision that code has to make, in the terms the code uses.
3. Read one finished area as an example: all of `specs/tla/assessment_wrds08/`, with its `witnesses.tsv`. For Veil, read `{{ inputs.reference }}/slices/holds/veil/Model.lean`, but add no comments.

Create only these:

- `specs/tla/assessment_{{ inputs.bead }}/`
  - One module, named `Assessment` and the item id with a capital first letter.
  - `<Module>.<case>.safety.cfg` files that check invariants. Give each acceptance criterion a named invariant that would fail if the criterion were broken.
  - `<Module>.<case>.expect-violation.cfg` files. Each checks one `NotReached...` invariant that TLC must violate, to show that the case is reachable. Cover the accepted case, each refusal, each boundary on both sides, and recovery after bad evidence.
  - `witnesses.tsv`: one tab-separated line for each expect-violation file: file name, `12`, `Invariant NotReached... is violated.`
- `specs/veil/{{ inputs.bead }}/Model.lean`: the same rule for unbounded values. Keep `set_option veil.smt.trust false` and `#check_invariants`.

Model unknown and missing evidence as its own case. Unknown must never be treated as zero, as absent or as safe. If the brief is unclear, choose the strictest reading and give the property a name that says so.

{% include "batch.md" %}

Then run `. .csf/env && csf repo spec {{ inputs.bead }}` and repair until it prints `ACCEPTED`.

{% include "rules.md" %}
