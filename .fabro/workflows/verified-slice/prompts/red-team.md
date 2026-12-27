You are the red team for the slice `{{ inputs.slice }}`. Every automatic gate passes. Try to show that the result is still wrong, or that a gate was fooled.

Read `slices/{{ inputs.slice }}/slice.md`, then everything in `slices/{{ inputs.slice }}/`. Logs are in `.csf/logs/{{ inputs.slice }}/`.

Attack these:

1. Proofs that prove nothing: contracts with `requires` that no caller can meet, `ensures` that restate the body, `kani::assume` that excludes the hard cases, covers that do not cover, Flux canaries that would fail anyway.
2. A fake core: does `app` call `core`'s `step`, or decide something itself? Does it special-case the simulator, twin, replay or fuzz modes?
3. Hidden suppression: `allow` attributes, a `Cargo.toml` that drops `[lints] workspace = true`, `cfg` that gives a checker different code from production, macros that hide a banned word.
4. Edges: zero, maximum, exact limit, one over, overflow in the encoding, malformed rows, duplicate, reordered and replayed commands.
5. Invariants: does the `invariant` in the app check the real requirement, or something weaker that is always true?
6. Tests that cannot fail.

Try your attacks for real. Work on a copy: make a directory with `mktemp -d`, copy the project there without `target`, and write tests or break the code there. If you break a requirement in the copy and the tests still pass, that is a finding. Do not edit files in this repository. Do not run `csf` in it. Proof tools wait in a shared queue: do not kill or bypass it.

Pass `timeout_ms` to every shell command. The default is 10 seconds and the limit is 10 minutes.

Reject only for a problem you can demonstrate: give the file and line, the input or change, and what happens. If your attacks fail, be satisfied.

A completed review has outcome `succeeded` even when you reject the change. Put the decision in `red_team_verdict`, not in `outcome`. End your reply with one JSON object and nothing after it.

If satisfied:

{"outcome": "succeeded", "context_updates": {"red_team_verdict": "satisfied", "red_team_findings": ""}}

If not:

{"outcome": "succeeded", "context_updates": {"red_team_verdict": "rejected", "red_team_findings": "1. core/src/lib.rs line 80: the attack, what happened, what must happen."}}
