The specification of AWS inventory v2 item `{{ inputs.bead }}` was sent back. Repair it. Write no Rust yet.

The reason is above: either the output of the `spec_gate` stage, or the reviewer's `spec_findings`. Check the whole stage. A factory contract can reject the sealed tree after `csf repo spec` prints `ACCEPTED`. Read its `batch.*.log` and retain earlier counterexamples as regression cases. An unreachable required witness is a failure, not a reason to remove that case.

{% include "batch.md" %}

1. Read `.csf/brief/{{ inputs.bead }}.md`, then `specs/tla/assessment_{{ inputs.bead }}/` and `specs/veil/{{ inputs.bead }}/`. Only these two directories may change now.
2. For a gate failure, read the log it names. If TLC gives a counterexample, decide which is wrong: the rule, the property or the model of the evidence. Correct that one. Do not weaken a property that states a criterion.
3. For a review finding, check it against the brief. If it is right, repair the model. If it is wrong, add a property or a witness that shows why.
4. Keep the TLA+ module, its configs, `witnesses.tsv` and `Model.lean` in agreement.
5. Run `. .csf/env && csf repo spec {{ inputs.bead }}` until it prints `ACCEPTED`.

{% include "rules.md" %}
