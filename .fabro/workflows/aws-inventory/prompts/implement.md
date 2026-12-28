The specification of AWS inventory v2 item `{{ inputs.bead }}` is approved and frozen. Implement it.

Read `.csf/brief/{{ inputs.bead }}.md`, then `specs/tla/assessment_{{ inputs.bead }}/`, then the production code and its callers. `specs/tla/assessment_{{ inputs.bead }}/` and `specs/veil/{{ inputs.bead }}/` are frozen: any change to them is rejected.

At verification and certification, Titania runs a fresh native `policy-scan` on both the pinned base and the sealed candidate and compares the results. Avoid policy regressions. Never suppress or approve findings. Preserve existing tests unchanged and add new tests separately.

1. Production code, in the crate that already owns this behaviour.
   - Put the decision in a small file with no I/O, clock, randomness or dependencies, so that the provers can include that same file by path. Callers gather the facts and act on the result.
   - Use types that make illegal states impossible to build: private fields, checked constructors, enums instead of flags. Keep unknown apart from zero and from absent.
   - No panics, no unchecked arithmetic, no `unwrap`.
   - Connect it to the real caller. A decision that nothing calls is not done.
2. Tests, beside the existing tests of that crate: each acceptance criterion, both sides of each boundary, and missing evidence. Mutation testing must find that every change to your code breaks a test.
3. Proofs of the production file. Each must include it with `#[path = "../../crates/..."]`. A copy proves nothing, and the `linked` gate rejects it.
   - `specs/verus/`: a file whose name contains `{{ inputs.bead }}`. Contracts for all inputs. See `specs/verus/proofwother01.rs`.
   - `specs/flux/`: a file whose name contains `{{ inputs.bead }}`, with a `should_fail` canary. Also add a call that Flux accepts only if the contract states the exact value, as `must_be_two` does in `{{ inputs.reference }}/slices/holds/flux/src/lib.rs`.
   - `verification/{{ inputs.bead }}-kani/`: a crate with its own `[workspace]`, like `verification/client-report-kani/`. Every harness needs, in its own body and after its last `kani::assume`, at least one `kani::cover!` that is reached.

For batch or classifier work, wire the production caller through the classifier and prove the aggregate rule, not just a row helper. Test the caller with a known row and a zero-value unknown row in both orders, each followed by a clean batch. Assert row classifications and full batch results separately.

Work in small steps: types, decision, tests, caller, then proofs. Run the quick gates often: `. .csf/env && csf repo gate {{ inputs.bead }} scope shortcuts lint linked`. Run the affected Rust tests and `flux verus kani`. Leave the full package test and mutation runs to the mandatory `verify` stage immediately after implementation. Never report a gate you did not run as passed.

{% include "rules.md" %}
