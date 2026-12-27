The specification of the slice `{{ inputs.slice }}` was sent back. Repair it. Write no Rust yet.

The reason is above: either the output of the `spec_gate` stage, or the reviewer's `spec_findings`. Work on the most recent one.

1. Read `slices/{{ inputs.slice }}/slice.md`, then the current `tla/` and `veil/` files.
2. For a gate failure, read the log it names in `.csf/logs/{{ inputs.slice }}/`. If TLC gives a counterexample, decide which is wrong: the rule, the property or the model of the environment. Correct that one. Do not weaken a property that states a requirement.
3. For a review finding, check it against `slice.md`. If it is right, repair the model. If it is wrong, cite the relevant property in your report and explain why.
4. Keep `Spec.tla`, `Export.tla` and `Model.lean` in agreement.
5. Run `csf spec {{ inputs.slice }}` until it prints `ACCEPTED`.

{% include "rules.md" %}
