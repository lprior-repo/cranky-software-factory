Write the formal specification for the slice `{{ inputs.slice }}`. Write no Rust yet.

Read `slices/{{ inputs.slice }}/slice.md` first. Then read `tla/` and `veil/` in the worked example.

Write these files in `slices/{{ inputs.slice }}/`. If they exist, they are placeholders that fail on purpose: replace the domain part and keep the delivery part.

1. `tla/Spec.tla` and `tla/Spec.cfg`
   - Put the whole domain rule in one total function, `Apply(state, command)`, that returns the next state and an outcome. The Rust `step` must equal it later.
   - Model what goes wrong around it: duplicate delivery, retries, lost replies, crashes.
   - Name each property with its requirement ID, for example `R3_PostMovesFunds`. Use the same name in the TLC configuration. State what must be true. Do not repeat `Apply`.
   - `Spec.cfg` must check invariants and temporal properties. Choose constants large enough to reach every branch and every edge (zero, exactly enough, one too many), and small enough to finish in minutes.
2. `tla/Export.tla` and `tla/Export.cfg`
   - Print every transition as `<<"CSF", <<state>>, <<command>>, <<next>>, outcome>>`, integers only. State, command and outcome codes become the row format of the Rust app.
3. `veil/Model.lean`
   - The same rule for unbounded state. Each action mirrors a branch of `Apply`. Keep `set_option veil.smt.trust false` and `#check_invariants`.

Every requirement ID in `slice.md` must appear in the name of a property that would fail if the requirement were broken. If a requirement is unclear, choose the strictest reading and explain it in your report.

Then run `csf spec {{ inputs.slice }}` and repair until it prints `ACCEPTED`.

{% include "rules.md" %}
