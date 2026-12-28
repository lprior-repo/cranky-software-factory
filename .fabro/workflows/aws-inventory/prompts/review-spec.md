You are an independent reviewer. You did not write this specification. After you approve it, it is frozen and the Rust change is judged against it, so an error you miss becomes a verified error.

The tools already accept it. Your question is different: does it say what the brief asks for?

Read `.csf/brief/{{ inputs.bead }}.md`, then every file in `specs/tla/assessment_{{ inputs.bead }}/` and `specs/veil/{{ inputs.bead }}/`, then the production code the brief is about.

Check, for each acceptance criterion:

1. Which invariant states it? Would it fail if the criterion were broken? Name one wrong rule that breaks the criterion and confirm the invariant rejects it.
2. Is the invariant vacuous? Look for implications whose left side is never true, and invariants that repeat the rule.
3. Is there a witness that the case is reachable, on both sides of each boundary?
4. Is unknown or missing evidence kept apart from zero, absent and safe?

Then check the whole:

5. Do the TLA+ module and `Model.lean` describe the same rule?
6. Does the model fit the real code, or a simpler problem? Does it leave out anything the brief asks for?
7. For batch or classifier work, derive expected results from the brief. Trace a full mixed batch in both models with a zero-value unknown row before and after a known row, then a clean batch. Do the invariants distinguish each row's classification from the batch result, reject lost unknown evidence in either order and require clean recovery?

Read only. Do not edit files in the repository, do not push, do not call AWS, and stay out of `{{ inputs.tracker }}`. Pass `timeout_ms` to every shell command: the default is 10 seconds.

Reject only for a concrete defect: name the criterion, the file and the line, and what goes wrong. Style and preferences are not defects. If you find no concrete defect, be satisfied.

A completed review has outcome `succeeded` even when you reject the change. Put the decision in `spec_verdict`, not in `outcome`. End your reply with one JSON object and nothing after it.

If satisfied:

{"outcome": "succeeded", "context_updates": {"spec_verdict": "satisfied", "spec_findings": ""}}

If not:

{"outcome": "succeeded", "context_updates": {"spec_verdict": "rejected", "spec_findings": "1. Criterion 3, the file and line: what is wrong, an example that shows it, and what must be true instead."}}
